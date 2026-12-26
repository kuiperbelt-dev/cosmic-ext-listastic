//! A change to a task, put on the task as its list holds it at the moment of the write.
//!
//! Between reading a task and writing it, another program or device may have changed it. A [`Change`] knows the task it
//! was made from: only the fields it is about go onto the task as it is now, and everything else stays as it is there.
//! A field that both changed is refused, and so is taking back a change to a task that someone has changed since.

use chrono::TimeZone;

use crate::Extras;
use crate::ical::{self, ANCHOR_DAY, Prop};
use crate::model::{Due, Priority, Task};
use crate::repeat::Repeat;
use crate::series::as_stored;
use crate::store::Caps;

/// Someone else's change is in the way; nothing is to be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refused;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Title,
    Notes,
    /// Finished, under way, canceled.
    State,
    /// The due, the start and the repeat: a check-off moves them together.
    When,
    Alert,
    Priority,
    Flag,
    Tags,
    Section,
    Parent,
    Order,
    Collapsed,
}

const FIELDS: [Field; 12] = [
    Field::Title,
    Field::Notes,
    Field::State,
    Field::When,
    Field::Alert,
    Field::Priority,
    Field::Flag,
    Field::Tags,
    Field::Section,
    Field::Parent,
    Field::Order,
    Field::Collapsed,
];

/// The properties that go with [`Field::When`] and have no field of their own in a task.
const WHEN_PROPS: [&str; 4] = ["DTSTART", "DURATION", "RRULE", ANCHOR_DAY];

fn same_text(a: &str, b: &str) -> bool {
    // A server may store other line ends, and drop blanks at the end.
    let lines = |t: &str| {
        let all = t.trim().lines().map(|l| l.trim_end().to_string());
        all.collect::<Vec<_>>()
    };
    lines(a) == lines(b)
}

/// The parts of a rule in one order and case: servers write them in their own.
fn rule(repeat: &Option<Repeat>) -> Option<Vec<String>> {
    let text = repeat.as_ref()?.rrule().to_ascii_uppercase();
    let parts = text.split(';').filter(|p| !p.is_empty());
    let mut parts: Vec<String> = parts
        .filter(|p| *p != "INTERVAL=1" && *p != "WKST=MO")
        .map(str::to_string)
        .collect();
    parts.sort();
    Some(parts)
}

fn props<'a>(t: &'a Task, name: &str) -> Vec<&'a Prop> {
    t.extra_props.iter().filter(|p| p.name == name).collect()
}

/// Whether the two are due at the same time and repeat alike.
fn same_due(a: &Task, b: &Task) -> bool {
    a.due == b.due && rule(&a.repeat) == rule(&b.repeat)
}

impl Field {
    /// Whether both tasks say the same in this field, however it is written.
    fn same(self, a: &Task, b: &Task) -> bool {
        match self {
            Field::Title => same_text(&a.title, &b.title),
            Field::Notes => same_text(&a.notes, &b.notes),
            Field::State => {
                let percent = |t: &Task| t.percent.filter(|n| *n > 0);
                a.done == b.done && (a.done || (a.status, percent(a)) == (b.status, percent(b)))
            }
            Field::When => {
                same_due(a, b)
                    && ["DTSTART", "DURATION"]
                        .iter()
                        .all(|n| props(a, n) == props(b, n))
            }
            Field::Alert => a.notify == b.notify,
            Field::Priority => a.priority == b.priority,
            Field::Flag => a.flagged == b.flagged,
            Field::Tags => {
                let sorted = |t: &Task| {
                    let mut tags = t.tags.clone();
                    tags.sort();
                    tags
                };
                sorted(a) == sorted(b)
            }
            Field::Section => a.section == b.section,
            Field::Parent => a.parent == b.parent,
            Field::Order => a.order == b.order,
            Field::Collapsed => a.collapsed == b.collapsed,
        }
    }

    /// Whether `now` is what a list that cannot store all of the field left of `t`.
    fn dropped(self, t: &Task, now: &Task) -> bool {
        match self {
            Field::Title | Field::State | Field::Notes => false,
            Field::When => {
                let day = |t: &Task| t.due.map(Due::date);
                let due = now.due == t.due || matches!(now.due, Some(Due::Date(_)));
                let repeat = now.repeat.is_none() || rule(&now.repeat) == rule(&t.repeat);
                day(now) == day(t) && due && repeat
            }
            Field::Alert => now.notify.is_none(),
            Field::Priority => now.priority == Priority::None,
            Field::Flag => !now.flagged,
            Field::Tags => now.tags.iter().all(|tag| t.tags.contains(tag)),
            Field::Section => now.section.is_none(),
            Field::Parent => now.parent.is_none(),
            Field::Order | Field::Collapsed => true,
        }
    }

    /// Whether someone who looks at the task sees the field. The order of a list is not a change to its tasks.
    fn is_seen(self) -> bool {
        !matches!(self, Field::Order | Field::Collapsed)
    }

    fn copy(self, from: &Task, to: &mut Task) {
        match self {
            Field::Title => to.title.clone_from(&from.title),
            Field::Notes => to.notes.clone_from(&from.notes),
            Field::State => {
                to.done = from.done;
                to.status = from.status;
                to.percent = from.percent;
                to.completed = from.completed;
            }
            Field::When => {
                to.due = from.due;
                to.due_zone.clone_from(&from.due_zone);
                to.repeat.clone_from(&from.repeat);
                to.starts_at_due = from.starts_at_due;
                for name in WHEN_PROPS {
                    copy_props(name, from, to);
                }
            }
            Field::Alert => {
                // The alarm that is there keeps what this program does not know of it.
                to.notify = from.notify;
                if to.alarm.is_none() {
                    to.alarm.clone_from(&from.alarm);
                }
            }
            Field::Priority => {
                to.priority = from.priority;
                to.priority_read = from.priority_read;
            }
            Field::Flag => to.flagged = from.flagged,
            Field::Tags => to.tags.clone_from(&from.tags),
            Field::Section => to.section.clone_from(&from.section),
            Field::Parent => to.parent.clone_from(&from.parent),
            Field::Order => to.order = from.order,
            Field::Collapsed => to.collapsed = from.collapsed,
        }
    }
}

fn copy_props(name: &str, from: &Task, to: &mut Task) {
    if props(from, name) == props(to, name) {
        return;
    }
    let new: Vec<Prop> = props(from, name).into_iter().cloned().collect();
    to.extra_props.retain(|p| p.name != name);
    to.extra_props.extend(new);
}

/// Whether nobody has changed what is seen of `t` since. A field that `set` names was just written, and its list may
/// have stored less of it.
fn untouched(t: &Task, now: &Task, set: impl Fn(Field) -> bool) -> bool {
    let mut seen = FIELDS.into_iter().filter(|f| f.is_seen());
    seen.all(|f| f.same(t, now) || set(f) && f.dropped(t, now))
}

/// The task in `text`, with what is kept for it on this computer.
fn read<Z: TimeZone>(
    text: &str,
    t: &Task,
    kept: &Extras,
    caps: &Caps,
    here: &Z,
) -> Option<(Task, Task)> {
    let mut held = ical::parse_todo_in(text, here).ok()?;
    held.list.clone_from(&t.list);
    let mut now = held.clone();
    kept.apply(&mut now, caps);
    Some((held, now))
}

/// Whether the list still holds `t`, as this program knows it: `text` is what it holds now, `kept` what is kept for it.
pub fn is_still<Z: TimeZone>(t: &Task, text: &str, kept: &Extras, caps: &Caps, here: &Z) -> bool {
    let Some(t) = as_stored(t) else {
        return false;
    };
    read(text, &t, kept, caps, here).is_some_and(|(_, now)| untouched(&t, &now, |_| true))
}

/// A change to a task of a list.
#[derive(Clone, Debug)]
pub struct Change {
    /// The task it was made from.
    base: Task,
    wanted: Task,
    /// `wanted` as [`Extras::strip`] left it for the list.
    sent: Task,
    /// What was kept for the task before `strip`.
    kept: Extras,
    caps: Caps,
    undo: bool,
    /// The series the task follows.
    series: Option<String>,
}

/// What a change makes of the task as it is now.
#[derive(Clone, Debug)]
pub struct Merged {
    /// The task as the list holds it after the write, without what is kept on this computer.
    pub task: Task,
    /// The text to write; `None` when the list says it already.
    pub ics: Option<String>,
    /// The task has something that the program which made the change has not seen.
    pub news: bool,
}

impl Change {
    /// The change from `base` to `wanted`, of which the list gets `sent`. `None` for a series' entry, which no list
    /// holds.
    pub fn new(base: &Task, wanted: &Task, sent: Task, kept: Extras, caps: Caps) -> Option<Change> {
        Some(Change {
            base: as_stored(base)?,
            wanted: as_stored(wanted)?,
            sent,
            kept,
            caps,
            undo: false,
            series: wanted.followed.as_ref().map(|mark| mark.series.clone()),
        })
    }

    /// The same as the taking back of an earlier change, which left `base`.
    pub fn undoing(self) -> Change {
        Change { undo: true, ..self }
    }

    pub fn is_undo(&self) -> bool {
        self.undo
    }

    pub fn uid(&self) -> &str {
        &self.base.uid
    }

    /// Puts back in `extras` what was kept for the task before the change, which was not written.
    pub fn restore_kept(&self, extras: &mut Extras) {
        extras.put_back(self.uid(), self.series.as_deref(), &self.kept);
    }

    /// The fields to put on `now`.
    fn fields(&self, now: &Task) -> Result<Vec<Field>, Refused> {
        let (base, wanted) = (&self.base, &self.wanted);
        let here = |f: Field| !f.same(base, wanted);
        let there = |f: Field| !f.same(base, now);
        let done = |f: Field| match f {
            Field::When => same_due(now, wanted),
            _ => f.same(now, wanted),
        };
        if self.undo && !untouched(base, now, here) {
            return Err(Refused);
        }
        // Checking a repeating task off is a change of its date, of its state, or of both.
        let repeats = [base, wanted, now].iter().any(|t| t.repeat.is_some());
        let pair = [Field::When, Field::State];
        let both = pair.into_iter().any(here) && pair.into_iter().any(there);
        if repeats && both && !pair.into_iter().all(done) {
            return Err(Refused);
        }
        let mut fields = Vec::new();
        for f in FIELDS.into_iter().filter(|f| here(*f) && !done(*f)) {
            // An undo has looked at what its list dropped.
            if there(f) && !self.undo {
                return Err(Refused);
            }
            fields.push(f);
        }
        Ok(fields)
    }

    /// Puts the change on `text`, the task as its list holds it now.
    pub fn onto<Z: TimeZone>(&self, text: &str, here: &Z) -> Result<Merged, Refused> {
        let (mut task, now) =
            read(text, &self.base, &self.kept, &self.caps, here).ok_or(Refused)?;
        let fields = self.fields(&now)?;
        let before = task.clone();
        for f in fields {
            f.copy(&self.sent, &mut task);
        }
        // This program's own marks.
        let marks = self.base.extra_props.iter().chain(&self.wanted.extra_props);
        for name in marks.map(|p| p.name.as_str()) {
            if !WHEN_PROPS.contains(&name) && props(&self.base, name) != props(&self.wanted, name) {
                copy_props(name, &self.sent, &mut task);
            }
        }
        let news = FIELDS
            .into_iter()
            .any(|f| f.same(&self.base, &self.wanted) && !f.same(&self.base, &now));
        let ics = (task != before).then(|| {
            task.created = task.created.or(self.sent.created);
            task.modified = self.sent.modified;
            ical::write_todo_in(&task, here)
        });
        Ok(Merged { task, ics, news })
    }
}

#[cfg(test)]
#[path = "change_tests.rs"]
mod tests;
