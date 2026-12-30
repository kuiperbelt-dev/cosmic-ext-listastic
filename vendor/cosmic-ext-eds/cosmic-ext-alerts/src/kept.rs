//! Reminder times that Listastic and Calendar keep on this computer for lists that store none (Google
//! Tasks), and followed series. EDS has no alarm for them, so this service times them itself. This file
//! decides what is due and remembers what was shown; `kept_watch` feeds it.
//!
//! The rules are those of EDS's watcher for other alarms: an alarm fires once, at or after its time; a
//! list's alarms older than the newest one that fired never fire; a list seen for the first time starts at
//! local midnight. A shown reminder can be snoozed or dismissed until its task changes.
//!
//! It also remembers the task reminders EDS has shown, as EDS forgets them: those of a task without a start at
//! the next start or midnight, others when their task has been due for `reminders-past-days`. EDS stays the one
//! that times them; what is remembered lets a later snooze put one back.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::PathBuf;

use chrono::{Duration, NaiveDateTime, NaiveTime, TimeZone};
use reminders_core::{Caps, Due, Extras, Task, ical};

use crate::lookup::Shown;
use crate::reminder::{Action, Identity, Kind, Reminder};

/// The alarm id of these reminders, which tells them from EDS's on a card.
pub const ALARM: &str = "cosmic-ext-kept";
/// How long a reminder shown by EDS is remembered.
const REMEMBERED: i64 = 30 * 24 * 60 * 60;
const DAY_MINUTES: i32 = 24 * 60;

/// One reminder a list's tasks ask for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub uid: String,
    pub title: String,
    pub due: Due,
    /// Minutes before the due time.
    pub notify: i32,
}

/// A task as its text has it, with nothing kept here; `None` for a text that is not a task's own row.
pub fn parse<Z: TimeZone>(list: &str, uid: &str, text: &str, here: &Z) -> Option<Task> {
    let mut t = ical::parse_todo_in(text, here).ok()?;
    // A changed occurrence of a repeating task belongs to the series' own row.
    if t.extra_props.iter().any(|p| p.name == "RECURRENCE-ID") {
        return None;
    }
    t.list = list.to_string();
    if t.uid.is_empty() {
        t.uid = uid.to_string();
    }
    Some(t)
}

/// The reminders of one list, from the texts EDS holds and what is kept here: open tasks with a due date and
/// a kept notify time, and the entries of the list's followed series. A task whose own text has an alarm is
/// left to EDS's watcher.
pub fn items<Z: TimeZone>(
    list: &str,
    todos: &[(&str, &str)],
    caps: &Caps,
    extras: &Extras,
    here: &Z,
) -> Vec<Item> {
    let mut alarmed = BTreeSet::new();
    let mut tasks = Vec::new();
    for (uid, text) in todos {
        let Some(mut t) = parse(list, uid, text, here) else {
            continue;
        };
        if text.lines().any(|l| l.trim_end() == "BEGIN:VALARM") {
            alarmed.insert(t.uid.clone());
        }
        extras.apply(&mut t, caps);
        tasks.push(t);
    }
    extras.show(list, &mut tasks, here);
    tasks
        .into_iter()
        .filter(|t| t.is_open() && !alarmed.contains(&t.uid))
        .filter_map(|t| {
            Some(Item {
                due: t.due?,
                notify: t.notify?,
                uid: t.uid,
                title: t.title,
            })
        })
        .collect()
}

/// A wall time as a moment. A time the clocks skip counts as an hour later; one they repeat, as the first.
fn moment<Z: TimeZone>(wall: NaiveDateTime, here: &Z) -> Option<i64> {
    here.from_local_datetime(&wall)
        .earliest()
        .or_else(|| {
            here.from_local_datetime(&(wall + Duration::hours(1)))
                .earliest()
        })
        .map(|m| m.timestamp())
}

/// When the alarm fires. A date is due from its first moment. Whole days before are calendar days, at the
/// same time of day, as the `-P1D` trigger EDS gets for other lists; anything else is elapsed time.
pub fn trigger<Z: TimeZone>(due: Due, notify: i32, here: &Z) -> Option<i64> {
    let wall = match due {
        Due::Date(d) => d.and_time(NaiveTime::MIN),
        Due::DateTime(t) => t,
    };
    if notify % DAY_MINUTES == 0 {
        moment(wall - Duration::days(i64::from(notify / DAY_MINUTES)), here)
    } else {
        Some(moment(wall, here)? - i64::from(notify) * 60)
    }
}

/// The first and last moment of the due: the time itself, or the whole day of a date.
fn span<Z: TimeZone>(due: Due, here: &Z) -> Option<(i64, i64)> {
    match due {
        Due::DateTime(t) => moment(t, here).map(|m| (m, m)),
        Due::Date(d) => Some((
            moment(d.and_time(NaiveTime::MIN), here)?,
            moment((d + Duration::days(1)).and_time(NaiveTime::MIN), here)? - 1,
        )),
    }
}

/// A shown reminder that can still be acted on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Held {
    /// The alarm time it was shown for; another one means the task changed.
    trigger: i64,
    /// When it returns, after a snooze.
    snoozed: Option<i64>,
}

type Key = (String, String);

#[derive(Debug, Default)]
pub struct Book {
    /// Where `after`, `held` and `shown` are saved.
    path: PathBuf,
    /// The reminders of each list, as last read.
    lists: BTreeMap<String, Vec<Item>>,
    /// Alarms of a list at or before this moment do not fire.
    after: BTreeMap<String, i64>,
    held: BTreeMap<Key, Held>,
    /// The task reminders shown for EDS, each with when it was last seen.
    shown: BTreeMap<Key, (Shown, i64)>,
    changed: bool,
}

impl Book {
    /// What an earlier run saved at `path`; a file that is missing or unreadable gives nothing.
    pub fn load(path: PathBuf) -> Book {
        let mut book = Book {
            path,
            ..Book::default()
        };
        for line in std::fs::read_to_string(&book.path)
            .unwrap_or_default()
            .lines()
        {
            let f: Vec<&str> = line.split('\t').collect();
            match f.as_slice() {
                ["after", list, at] => {
                    if let Ok(at) = at.parse() {
                        book.after.insert(unescape(list), at);
                    }
                }
                ["held", list, uid, trigger, snoozed] => {
                    if let Ok(trigger) = trigger.parse() {
                        let held = Held {
                            trigger,
                            snoozed: snoozed.parse().ok(),
                        };
                        book.held.insert((unescape(list), unescape(uid)), held);
                    }
                }
                ["shown", list, uid, rid, alarm, due, start, end, at] => {
                    if let (Ok(occur_start), Ok(occur_end), Ok(at)) =
                        (start.parse(), end.parse(), at.parse())
                    {
                        let id = Identity {
                            source: unescape(list),
                            uid: unescape(uid),
                            rid: unescape(rid),
                            alarm: unescape(alarm),
                        };
                        let shown = Shown {
                            due: unescape(due),
                            occur_start,
                            occur_end,
                            id,
                        };
                        let key = (shown.id.source.clone(), shown.id.uid.clone());
                        book.shown.insert(key, (shown, at));
                    }
                }
                _ => {}
            }
        }
        book
    }

    /// Saves what changed since the last save.
    pub fn save(&mut self) -> io::Result<()> {
        if !self.changed {
            return Ok(());
        }
        let mut text = String::new();
        for (list, at) in &self.after {
            text.push_str(&format!("after\t{}\t{at}\n", escape(list)));
        }
        for ((list, uid), h) in &self.held {
            let snoozed = h.snoozed.map_or_else(|| "-".to_string(), |s| s.to_string());
            text.push_str(&format!(
                "held\t{}\t{}\t{}\t{snoozed}\n",
                escape(list),
                escape(uid),
                h.trigger
            ));
        }
        for (s, at) in self.shown.values() {
            text.push_str(&format!(
                "shown\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{at}\n",
                escape(&s.id.source),
                escape(&s.id.uid),
                escape(&s.id.rid),
                escape(&s.id.alarm),
                escape(&s.due),
                s.occur_start,
                s.occur_end,
            ));
        }
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let part = self.path.with_extension("part");
        std::fs::write(&part, text)?;
        std::fs::rename(part, &self.path)?;
        self.changed = false;
        Ok(())
    }

    /// Takes a fresh read of a list. A shown or snoozed reminder whose task is finished, gone or due at
    /// another time is forgotten.
    pub fn set_list<Z: TimeZone>(&mut self, list: &str, items: Vec<Item>, now: i64, here: &Z) {
        if !self.after.contains_key(list)
            && let Some(at) = here.timestamp_opt(now, 0).single()
            && let Some(midnight) = moment(at.naive_local().date().and_time(NaiveTime::MIN), here)
        {
            // Just before it: an alarm at midnight itself, as of a date, still fires.
            self.after.insert(list.to_string(), midnight - 1);
            self.changed = true;
        }
        let before = self.held.len();
        self.held.retain(|(l, uid), h| {
            l != list
                || items
                    .iter()
                    .any(|i| i.uid == *uid && trigger(i.due, i.notify, here) == Some(h.trigger))
        });
        self.changed |= self.held.len() != before;
        self.lists.insert(list.to_string(), items);
    }

    /// Stops timing every list not in `keep`. What was shown or snoozed stays for when it returns.
    pub fn keep_lists(&mut self, keep: &[&str]) {
        self.lists.retain(|l, _| keep.contains(&l.as_str()));
    }

    /// The moment the reminder of `item` is next to be shown, and whether that is the end of a snooze.
    fn upcoming<Z: TimeZone>(&self, list: &str, item: &Item, here: &Z) -> Option<(i64, bool)> {
        if let Some(h) = self.held.get(&(list.to_string(), item.uid.clone())) {
            return h.snoozed.map(|s| (s, true));
        }
        let at = trigger(item.due, item.notify, here)?;
        (at > *self.after.get(list)?).then_some((at, false))
    }

    /// The next moment something is to be shown.
    pub fn next<Z: TimeZone>(&self, here: &Z) -> Option<i64> {
        self.lists
            .iter()
            .flat_map(|(list, items)| items.iter().map(move |i| (list, i)))
            .filter_map(|(list, i)| Some(self.upcoming(list, i, here)?.0))
            .min()
    }

    /// The reminders due by `now`, each with whether it returns from a snooze. They are held from here on.
    pub fn fire<Z: TimeZone>(&mut self, now: i64, here: &Z) -> Vec<(Reminder, bool)> {
        let mut out = Vec::new();
        let mut shown: Vec<(Key, i64)> = Vec::new();
        for (list, items) in &self.lists {
            for item in items {
                let Some((at, snoozed)) = self.upcoming(list, item, here) else {
                    continue;
                };
                if at > now {
                    continue;
                }
                let (Some(own), Some((start, end))) =
                    (trigger(item.due, item.notify, here), span(item.due, here))
                else {
                    continue;
                };
                shown.push(((list.clone(), item.uid.clone()), own));
                out.push((
                    Reminder {
                        id: Identity {
                            source: list.clone(),
                            uid: item.uid.clone(),
                            rid: String::new(),
                            alarm: ALARM.to_string(),
                        },
                        kind: Kind::Task,
                        trigger: at,
                        occur_start: start,
                        occur_end: end,
                        summary: item.title.clone(),
                        location: String::new(),
                        all_day: matches!(item.due, Due::Date(_)),
                        completed: false,
                        canceled: false,
                        due: String::new(),
                        action: Action::Display,
                    },
                    snoozed,
                ));
            }
        }
        for (key, own) in shown {
            let after = self.after.entry(key.0.clone()).or_insert(own);
            *after = (*after).max(own);
            self.held.insert(
                key,
                Held {
                    trigger: own,
                    snoozed: None,
                },
            );
            self.changed = true;
        }
        out
    }

    /// Brings the held reminders of the tasks `which` names back at `until`; returns how many.
    pub fn snooze(&mut self, which: impl Fn(&str, &str) -> bool, until: i64) -> u32 {
        let mut n = 0;
        for ((list, uid), h) in &mut self.held {
            if which(list, uid) {
                h.snoozed = Some(until);
                n += 1;
            }
        }
        self.changed |= n > 0;
        n
    }

    /// The snoozed reminders, as (list, task, when each returns).
    pub fn snoozed(&self) -> Vec<(String, String, i64)> {
        self.held
            .iter()
            .filter_map(|((list, uid), h)| Some((list.clone(), uid.clone(), h.snoozed?)))
            .collect()
    }

    /// Forgets the held reminders of the tasks `which` names; returns how many.
    pub fn dismiss(&mut self, which: impl Fn(&str, &str) -> bool) -> u32 {
        let before = self.held.len();
        self.held.retain(|(list, uid), _| !which(list, uid));
        let n = before - self.held.len();
        self.changed |= n > 0;
        n as u32
    }

    /// Remembers the task reminders among those EDS has shown or still holds as shown.
    pub fn note_shown(&mut self, reminders: &[Reminder], now: i64) {
        for r in reminders {
            if r.kind != Kind::Task || r.id.alarm == ALARM {
                continue;
            }
            let shown = Shown {
                id: r.id.clone(),
                due: r.due.clone(),
                occur_start: r.occur_start,
                occur_end: r.occur_end,
            };
            let key = (r.id.source.clone(), r.id.uid.clone());
            self.shown.insert(key, (shown, now));
            self.changed = true;
        }
        let before = self.shown.len();
        self.shown.retain(|_, (_, at)| now - *at < REMEMBERED);
        self.changed |= self.shown.len() != before;
    }

    /// The remembered reminders of the tasks `which` names.
    pub fn shown(&self, which: impl Fn(&str, &str) -> bool) -> Vec<Shown> {
        self.shown
            .iter()
            .filter(|((list, uid), _)| which(list, uid))
            .map(|(_, (s, _))| s.clone())
            .collect()
    }

    /// Forgets the remembered reminders that `which` accepts, and returns their tasks.
    pub fn forget_shown(&mut self, which: impl Fn(&Identity) -> bool) -> Vec<Key> {
        let gone: Vec<Key> = self
            .shown
            .extract_if(.., |_, (s, _)| which(&s.id))
            .map(|(key, _)| key)
            .collect();
        self.changed |= !gone.is_empty();
        gone
    }
}

fn escape(s: &str) -> String {
    s.replace('%', "%25")
        .replace('\t', "%09")
        .replace('\n', "%0A")
        .replace('\r', "%0D")
}

fn unescape(s: &str) -> String {
    s.replace("%09", "\t")
        .replace("%0A", "\n")
        .replace("%0D", "\r")
        .replace("%25", "%")
}

#[cfg(test)]
#[path = "kept_tests.rs"]
mod tests;
