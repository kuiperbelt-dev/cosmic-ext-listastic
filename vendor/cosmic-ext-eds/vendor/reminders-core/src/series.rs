//! Followed series: a repeat kept on this computer for a list that stores none and whose service repeats
//! tasks itself without saying so (Google Tasks). Nothing of a series is ever written to the server.
//!
//! An open series shows as one task, its entry, due on its next date. The tasks the server hands out with the
//! series' list and title are its copies, and they win over the entry:
//! - a finished copy due on or after the next date moves the series past it;
//! - an open copy with a date, whatever the date, is shown in place of the entry.
//!
//! An open copy with no time of day or notify time of its own shows with the series', which are never its own
//! and never sent. Changing either on a copy changes the series.
//!
//! `follow` is the reading and changes nothing. `Extras::show` puts its result on the tasks read,
//! `Extras::catch_up` keeps the series it moved on, and `Extras::strip` takes the person's changes.

use std::io;
use std::path::Path;

use chrono::{NaiveDate, NaiveTime, TimeZone};

use crate::extras::Extras;
use crate::ical;
use crate::model::{Due, Task};
use crate::repeat::Repeat;
use crate::store::Caps;

/// What an entry's UID, the id of its series, starts with. No server or program makes such a UID.
const ENTRY_PREFIX: &str = "followed-series:";
/// More occurrences than any real walk needs; a bound for a rule with a distant date.
const MOST_STEPS: usize = 100_000;

/// Whether `uid` is a series' entry, which no list holds: it must not be saved to or removed from a server.
pub fn is_entry(uid: &str) -> bool {
    uid.starts_with(ENTRY_PREFIX)
}

/// The id of the series a repeat set on the task `uid` makes.
pub(crate) fn entry_id(uid: &str) -> String {
    format!("{ENTRY_PREFIX}{uid}")
}

/// The task as its list holds it, for a copy of what was read: `None` for an entry, which no list holds, and
/// a series' copy without what its series gave it.
pub fn as_stored(task: &Task) -> Option<Task> {
    if is_entry(&task.uid) {
        return None;
    }
    let mut t = task.clone();
    if let Some(mark) = t.followed.take() {
        mark.take_back(&mut t);
    }
    Some(t)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Series {
    /// Also the UID of its entry.
    pub id: String,
    pub list: String,
    pub title: String,
    pub repeat: Repeat,
    /// The date of the entry; with a time when one is kept.
    pub next: Due,
    /// Minutes before the due time to notify.
    pub notify: Option<i32>,
    /// See `Step::anchor_day`.
    pub anchor_day: Option<u32>,
}

/// What a task carries while its repeat comes from a series.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Followed {
    pub series: String,
    /// The rule as it was put on the task, to tell a changed choice from an unchanged one.
    pub rule: Repeat,
    pub next: Due,
    pub anchor_day: Option<u32>,
    /// The time of day and notify time the task shows, to tell a changed one from an unchanged one.
    pub time: Option<NaiveTime>,
    pub notify: Option<i32>,
    /// Which of the two the series gave the task; they are not its own.
    pub gave_time: bool,
    pub gave_notify: bool,
    /// Whether the series' later dates are drawn from this task. One task of a series has it.
    pub draws_later: bool,
}

impl Followed {
    /// Removes what the series gave `t` and has not been changed since.
    fn take_back(&self, t: &mut Task) {
        t.repeat = None;
        if self.gave_time
            && let Some(Due::DateTime(at)) = t.due
            && Some(at.time()) == self.time
        {
            t.due = Some(Due::Date(at.date()));
        }
        if self.gave_notify && t.notify == self.notify {
            t.notify = None;
        }
    }

    /// Gives an open, dated copy the series' time and notify time where it has none. The mark then holds
    /// what the copy shows.
    fn give(&mut self, t: &mut Task) {
        if t.is_open()
            && let Some(due) = t.due
        {
            if let (Due::Date(day), Some(time)) = (due, self.time) {
                t.due = Some(Due::DateTime(day.and_time(time)));
                self.gave_time = true;
            }
            if t.notify.is_none() && self.notify.is_some() {
                t.notify = self.notify;
                self.gave_notify = true;
            }
        }
        self.time = t.due.and_then(|d| d.time());
        self.notify = t.notify;
    }
}

/// What makes two titles the same: their words, whatever the case and the spaces.
pub(crate) fn title_key(title: &str) -> String {
    let words: Vec<&str> = title.split_whitespace().collect();
    words.join(" ").to_lowercase()
}

impl Series {
    fn same_tasks(&self, list: &str, title: &str) -> bool {
        self.list == list && title_key(&self.title) == title_key(title)
    }

    fn mark(&self, draws_later: bool) -> Followed {
        Followed {
            series: self.id.clone(),
            rule: self.repeat.clone(),
            next: self.next,
            anchor_day: self.anchor_day,
            time: self.next.time(),
            notify: self.notify,
            gave_time: false,
            gave_notify: false,
            draws_later,
        }
    }

    /// The task the series shows as.
    fn entry(&self) -> Task {
        let mut t = Task::new(&self.title);
        t.uid.clone_from(&self.id);
        t.list.clone_from(&self.list);
        t.due = Some(self.next);
        t.repeat = Some(self.repeat.clone());
        t.notify = self.notify;
        ical::set_anchor_day(&mut t.extra_props, self.anchor_day);
        t.followed = Some(self.mark(true));
        t
    }

    /// The series moved to the next date of its rule; `None` when there is none.
    fn step<Z: TimeZone>(&self, here: &Z) -> Option<Series> {
        let entry = self.entry();
        let (next, _, step) = entry.step_after(&self.repeat, self.next, self.anchor_day, here)?;
        Some(Series {
            next,
            repeat: step.repeat,
            anchor_day: step.anchor_day,
            ..self.clone()
        })
    }

    /// The series moved to the first date of its rule after `day`.
    fn past<Z: TimeZone>(&self, day: NaiveDate, here: &Z) -> Option<Series> {
        let mut s = self.clone();
        for _ in 0..MOST_STEPS {
            if s.next.date() > day {
                return Some(s);
            }
            s = s.step(here)?;
        }
        None
    }
}

/// What `follow` found for one list.
#[derive(Debug, Default)]
pub struct Follow {
    /// The entries to show beside the tasks read.
    pub entries: Vec<Task>,
    /// The copies among the tasks read, by their index. Each mark holds the series' time and notify time.
    pub copies: Vec<(usize, Followed)>,
    /// The series a finished copy moved on, by id; `None` for one that has ended.
    pub moved: Vec<(String, Option<Series>)>,
}

/// What to show for the series of `list`, given the tasks read from it. A task with a repeat of its own is no
/// copy. An undated copy counts only as the task its series was set on.
pub fn follow<Z: TimeZone>(extras: &Extras, list: &str, tasks: &[Task], here: &Z) -> Follow {
    let mut out = Follow::default();
    for series in extras.series.values().filter(|s| s.list == list) {
        let copies: Vec<(usize, &Task)> = tasks
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                !is_entry(&t.uid)
                    && series.same_tasks(&t.list, &t.title)
                    && !extras.repeats_itself(&t.uid)
                    && (t.due.is_some() || series.id == entry_id(&t.uid))
            })
            .collect();
        let day = |t: &Task| t.due.map(|d| d.date());
        let finished = copies
            .iter()
            .filter(|(_, t)| t.done)
            .filter_map(|(_, t)| day(t))
            .filter(|d| *d >= series.next.date())
            .max();
        let now = match finished {
            Some(d) => {
                let moved = series.past(d, here);
                out.moved.push((series.id.clone(), moved.clone()));
                moved
            }
            None => Some(series.clone()),
        };
        let Some(now) = now else {
            continue;
        };
        let stands_in = copies
            .iter()
            .filter(|(_, t)| t.is_open())
            .filter_map(|(i, t)| Some((day(t)?, *i)))
            .max()
            .map(|(_, i)| i);
        out.copies.extend(
            copies
                .iter()
                .map(|(i, _)| (*i, now.mark(stands_in == Some(*i)))),
        );
        if stands_in.is_none() {
            out.entries.push(now.entry());
        }
    }
    out
}

impl Extras {
    /// Puts the series of `list` on the tasks read from it: copies get the series' repeat and the entries are
    /// added. Returns whether `catch_up` has anything to keep. Running it again on its result changes nothing.
    pub fn show<Z: TimeZone>(&self, list: &str, tasks: &mut Vec<Task>, here: &Z) -> bool {
        tasks.retain(|t| !(t.list == list && is_entry(&t.uid)));
        for t in tasks.iter_mut().filter(|t| t.list == list) {
            if let Some(mark) = t.followed.take() {
                mark.take_back(t);
            }
        }
        let found = follow(self, list, tasks, here);
        for (i, mut mark) in found.copies {
            mark.give(&mut tasks[i]);
            tasks[i].repeat = Some(mark.rule.clone());
            tasks[i].followed = Some(mark);
        }
        tasks.extend(found.entries);
        !found.moved.is_empty()
    }

    /// Moves the series of `list` past the finished copies among `tasks`, as read from it. For use inside
    /// `Extras::update`: it works from what is kept now, so programs doing it at once move a series once.
    pub fn catch_up<Z: TimeZone>(&mut self, list: &str, tasks: &[Task], here: &Z) {
        for (id, series) in follow(self, list, tasks, here).moved {
            match series {
                Some(s) => self.series.insert(id, s),
                None => self.series.remove(&id),
            };
        }
    }

    /// Whether any series is of `list`.
    pub fn follows(&self, list: &str) -> bool {
        self.series.values().any(|s| s.list == list)
    }

    /// `show` on the tasks read from `list`, keeping in the file at `path` what `catch_up` has to keep.
    /// `self` is what the file holds, and is brought up to date. On an error the tasks are shown all the same.
    pub fn follow_in<Z: TimeZone>(
        &mut self,
        path: &Path,
        list: &str,
        tasks: &mut Vec<Task>,
        here: &Z,
    ) -> io::Result<()> {
        if self.show(list, tasks, here) {
            *self = Extras::update(path, |x| x.catch_up(list, tasks, here))?;
            self.show(list, tasks, here);
        }
        Ok(())
    }

    /// The series whose entry has this UID.
    pub fn series(&self, id: &str) -> Option<&Series> {
        self.series.get(id)
    }

    /// Keeps a series, in place of any other for the same list and title.
    fn put(&mut self, series: Series) {
        self.series
            .retain(|id, s| *id == series.id || !s.same_tasks(&series.list, &series.title));
        self.series.insert(series.id.clone(), series);
    }

    /// Takes a saved entry: its title, date, rule and notify time are the series'. One that is finished or
    /// no longer repeats ends it.
    pub(crate) fn save_entry(&mut self, entry: &Task) {
        let due = entry
            .due
            .or_else(|| self.series.get(&entry.uid).map(|s| s.next));
        match (&entry.repeat, due) {
            (Some(repeat), Some(next)) if !entry.done => self.put(Series {
                id: entry.uid.clone(),
                list: entry.list.clone(),
                title: entry.title.clone(),
                repeat: repeat.clone(),
                next,
                notify: entry.notify,
                anchor_day: ical::anchor_day(&entry.extra_props),
            }),
            _ => {
                self.series.remove(&entry.uid);
            }
        }
    }

    /// Takes the time and notify time of a saved copy, which `caps` says its list may not store. A changed
    /// one is the series' from now on. Returns the copy without what is not its own.
    pub(crate) fn follow_time(&mut self, task: &Task, mark: &Followed, caps: &Caps) -> Task {
        let mut own = task.clone();
        let time = task.due.and_then(|d| d.time());
        let open = task.is_open() && task.due.is_some();
        let new_time = open && time != mark.time;
        let new_notify = open && task.notify != mark.notify;
        if let Some(s) = self.series.get_mut(&mark.series)
            && s.list == task.list
        {
            if new_time {
                let day = s.next.date();
                s.next = time.map_or(Due::Date(day), |t| Due::DateTime(day.and_time(t)));
            }
            if new_notify {
                s.notify = task.notify;
            }
        }
        let drop_time = if new_time {
            !caps.due_time
        } else {
            mark.gave_time && time == mark.time
        };
        if drop_time && let Some(Due::DateTime(at)) = own.due {
            own.due = Some(Due::Date(at.date()));
        }
        let drop_notify = if new_notify {
            !caps.notify
        } else {
            mark.gave_notify && task.notify == mark.notify
        };
        if drop_notify {
            own.notify = None;
        }
        own
    }

    /// Takes the repeat choice of a real task that is not one made here: Never ends the series it belongs
    /// to, and a new rule makes a series of it.
    pub(crate) fn follow_repeat<Z: TimeZone>(&mut self, task: &Task, today: NaiveDate, here: &Z) {
        if let Some(mark) = &task.followed {
            if task.repeat.as_ref() == Some(&mark.rule) {
                return;
            }
            // A second save of the same change finds the series it made already there.
            if task.repeat.is_none() || mark.series != entry_id(&task.uid) {
                self.series.remove(&mark.series);
            }
        }
        let Some(repeat) = task.repeat.as_ref().filter(|r| r.is_supported()) else {
            return;
        };
        let id = entry_id(&task.uid);
        if self.series.get(&id).is_some_and(|s| s.repeat == *repeat) {
            return;
        }
        let series = Series {
            id,
            list: task.list.clone(),
            title: task.title.clone(),
            repeat: repeat.clone(),
            next: task.due.unwrap_or(Due::Date(today)),
            notify: task.notify,
            anchor_day: None,
        };
        let series = match task.due {
            Some(due) if task.done => series.past(due.date(), here),
            _ => Some(series),
        };
        if let Some(s) = series {
            self.put(s);
        }
    }
}

/// The dates of a repeating task after its due, within [from, to), at most `limit` of them: what a calendar
/// draws ahead. For a copy of a series they are the series' dates, its next one included when the copy is due
/// before it. Empty for a finished task, and for a copy its series does not draw from.
pub fn later_dates<Z: TimeZone>(
    task: &Task,
    from: NaiveDate,
    to: NaiveDate,
    limit: usize,
    here: &Z,
) -> Vec<Due> {
    let mut out = Vec::new();
    let (Some(repeat), Some(due), true) = (&task.repeat, task.due, task.is_open()) else {
        return out;
    };
    let mut walk = task.clone();
    let mut rule = repeat.clone();
    let mut at = due;
    let mut anchor = ical::anchor_day(&task.extra_props);
    if let Some(mark) = &task.followed {
        if !mark.draws_later {
            return out;
        }
        // The series' own dates, also when the copy shown is due between two of them.
        walk.due_zone = None;
        at = mark.next;
        anchor = mark.anchor_day;
    }
    let ahead = |d: Due| d.date() >= from && d.date() < to && d.date() > due.date();
    if ahead(at) && limit > 0 {
        out.push(at);
    }
    for _ in 0..MOST_STEPS {
        if out.len() >= limit {
            break;
        }
        let written = ical::written_due(&walk, at, here);
        let Some((next, zone, step)) = walk.step_after(&rule, written, anchor, here) else {
            break;
        };
        if next.date() >= to {
            break;
        }
        if ahead(next) {
            out.push(next);
        }
        at = next;
        walk.due_zone = zone;
        rule = step.repeat;
        anchor = step.anchor_day;
    }
    out
}

#[cfg(test)]
#[path = "series_tests.rs"]
mod tests;
