//! Reminders made here in a list that stores no repeat (Google Tasks) that may still get another UID.
//!
//! Created while Evolution Data Server is offline, a reminder keeps the UID these programs gave it until
//! EDS saves it to the server. The server then gives it its own, in one change or in two (first the new
//! task appears, then the old one goes), and nobody is told which became which. What is kept for it
//! (`extras`) has to follow. So while such a UID is in its list, the list, title, due date and the equal
//! tasks beside it are written down in a file next to the kept fields. Once the UID is gone, its block
//! goes to the one new task with that list, title and date; with none or more than one, nothing moves.
//!
//! A program calls [`follow`] with every full reading of such a list. One that creates a reminder calls
//! [`note`] too, as it may end before it reads the list again.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;

use chrono::NaiveDate;

use crate::extras::{Extras, esc, unesc};
use crate::model::{Task, UID_END};
use crate::store::replace_file;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Waiting {
    list: String,
    title: String,
    date: Option<NaiveDate>,
    /// Other tasks that had this title and date already, none of which it can turn into.
    others: BTreeSet<String>,
}

impl Waiting {
    fn is(&self, list: &str, t: &Task) -> bool {
        self.list == list && self.title == t.title && self.date == t.due.map(|d| d.date())
    }
}

type Records = BTreeMap<String, Waiting>;

/// Writes down the reminders of `tasks` that wait for their server's UID.
pub fn note(extras: &Path, list: &str, tasks: &[Task]) -> io::Result<()> {
    change(extras, tasks, |kept, records| {
        record(kept, records, list, tasks)
    })
}

/// Like `note`, for a full reading of `list`, and moves what is kept for a reminder that got another UID
/// there. Returns those, old UID and new.
pub fn follow(extras: &Path, list: &str, tasks: &[Task]) -> io::Result<Vec<(String, String)>> {
    let mut moved = Vec::new();
    change(extras, tasks, |kept, records| {
        record(kept, records, list, tasks);
        let gone: Vec<String> = records
            .iter()
            .filter(|(uid, w)| w.list == list && !tasks.iter().any(|t| t.uid == **uid))
            .map(|(uid, _)| uid.clone())
            .collect();
        let mut dropped = Vec::new();
        for uid in gone {
            // A moved or deleted reminder has no block left under its old UID.
            if !kept.made(&uid) {
                dropped.push(uid);
                continue;
            }
            let w = &records[&uid];
            let equals = records
                .iter()
                .filter(|(u, o)| {
                    kept.made(u) && o.list == w.list && o.title == w.title && o.date == w.date
                })
                .count();
            let new: Vec<&Task> = tasks
                .iter()
                .filter(|t| w.is(list, t) && !kept.holds(&t.uid) && !w.others.contains(&t.uid))
                .collect();
            match new.as_slice() {
                // The record goes at the next reading, so it is still there if saving the block fails.
                [t] if equals == 1 => {
                    kept.rename(&uid, &t.uid);
                    moved.push((uid, t.uid.clone()));
                }
                _ => dropped.push(uid),
            }
        }
        for uid in dropped {
            records.remove(&uid);
        }
    })?;
    Ok(moved)
}

fn record(kept: &Extras, records: &mut Records, list: &str, tasks: &[Task]) {
    for t in tasks {
        if !t.uid.ends_with(UID_END) || !kept.made(&t.uid) {
            continue;
        }
        if records.get(&t.uid).is_some_and(|w| w.is(list, t)) {
            continue;
        }
        let mut w = Waiting {
            list: list.to_string(),
            title: t.title.clone(),
            date: t.due.map(|d| d.date()),
            others: BTreeSet::new(),
        };
        w.others = tasks
            .iter()
            .filter(|o| o.uid != t.uid && w.is(list, o))
            .map(|o| o.uid.clone())
            .collect();
        records.insert(t.uid.clone(), w);
    }
}

/// Runs `f` on what is kept and written down, under the lock of the kept fields.
fn change(
    extras: &Path,
    tasks: &[Task],
    f: impl FnOnce(&mut Extras, &mut Records),
) -> io::Result<()> {
    let path = extras.with_extension("waiting");
    // Most readings have nothing to do with this: no lock is taken for them.
    if !path.exists() && !tasks.iter().any(|t| t.uid.ends_with(UID_END)) {
        return Ok(());
    }
    let mut saved = Ok(());
    Extras::update(extras, |kept| {
        saved = (|| {
            let old = match std::fs::read_to_string(&path) {
                Ok(text) => text,
                Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
                Err(e) => return Err(e),
            };
            let mut records = from_text(&old);
            f(kept, &mut records);
            let text = to_text(&records);
            if records.is_empty() {
                match std::fs::remove_file(&path) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                    _ => {}
                }
            } else if text != old {
                replace_file(&path, &text)?;
            }
            Ok(())
        })();
    })?;
    saved
}

fn to_text(records: &Records) -> String {
    let mut s = String::new();
    for (uid, w) in records {
        s.push_str(&format!(
            "uid={}\nlist={}\ntitle={}\n",
            esc(uid),
            esc(&w.list),
            esc(&w.title)
        ));
        if let Some(d) = w.date {
            s.push_str(&format!("date={}\n", d.format("%Y%m%d")));
        }
        for o in &w.others {
            s.push_str(&format!("other={}\n", esc(o)));
        }
        s.push('\n');
    }
    s
}

fn from_text(text: &str) -> Records {
    let mut records = Records::new();
    let mut uid = String::new();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            uid.clear();
            continue;
        };
        if key == "uid" {
            uid = unesc(value);
            records.insert(uid.clone(), Waiting::default());
        } else if let Some(w) = records.get_mut(&uid) {
            match key {
                "list" => w.list = unesc(value),
                "title" => w.title = unesc(value),
                "date" => w.date = NaiveDate::parse_from_str(value, "%Y%m%d").ok(),
                "other" => {
                    w.others.insert(unesc(value));
                }
                _ => {}
            }
        }
    }
    records
}
