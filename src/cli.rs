//! Commands that run without a window, for other programs (Sextant's quick add) and scripts.
//!
//! Output is one reminder per line, fields separated by a tab: `title`, `list`, `due`, `priority`, `flag`.
//! `due` is `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM`, empty when there is none; `priority` is `none`, `low`,
//! `medium` or `high`; `flag` is `0` or `1`. `--today` adds `uid` first and `overdue` (`0` or `1`) last.
//! The exit status is 0 on success, 1 when nothing was done, with the reason on stderr. Without `--files` or
//! `--demo` the commands need Evolution Data Server and never fall back to another store.

use chrono::NaiveDateTime;
use reminders_core::plan;
use reminders_core::settings::Settings;
use reminders_core::smart::{self, SmartList};
use reminders_core::{Due, Priority, Task, TaskStore};

use crate::app::{Flags, open_store_strict};

/// A command the first argument asks for.
#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Add(String),
    Preview(String),
    Today,
    Done(String),
}

/// The window's `--quick TEXT` and the other options are not commands.
pub fn parse(args: &[String]) -> Option<Command> {
    let arg = |i: usize| args.get(i).cloned().unwrap_or_default();
    match args.first()?.as_str() {
        "--add" => Some(Command::Add(arg(1))),
        "--preview" => Some(Command::Preview(arg(1))),
        "--today" => Some(Command::Today),
        "--done" => Some(Command::Done(arg(1))),
        _ => None,
    }
}

fn due_text(d: Option<Due>) -> String {
    match d {
        Some(Due::Date(d)) => d.format("%Y-%m-%d").to_string(),
        Some(Due::DateTime(t)) => t.format("%Y-%m-%dT%H:%M").to_string(),
        None => String::new(),
    }
}

fn priority_text(p: Priority) -> &'static str {
    match p {
        Priority::None => "none",
        Priority::Low => "low",
        Priority::Medium => "medium",
        Priority::High => "high",
    }
}

/// A tab or line break in a title would break the line format.
fn clean(s: &str) -> String {
    s.replace(['\t', '\n', '\r'], " ")
}

pub fn line(t: &Task, list: &str) -> String {
    format!(
        "{}\t{}\t{}\t{}\t{}",
        clean(&t.title),
        clean(list),
        due_text(t.due),
        priority_text(t.priority),
        u8::from(t.flagged)
    )
}

fn settings() -> Settings {
    std::fs::read_to_string(crate::app::settings_path())
        .map(|t| Settings::from_text(&t))
        .unwrap_or_default()
}

fn fail(msg: &str) -> i32 {
    say!("{} {msg}", crate::clock());
    1
}

/// Runs the command and returns the exit status.
pub fn run(cmd: Command, flags: &Flags, now: NaiveDateTime, out: &mut dyn std::io::Write) -> i32 {
    let mut opened = match open_store_strict(flags, now) {
        Ok(o) => o,
        Err(e) => return fail(&e),
    };
    let store: &mut dyn TaskStore = opened.store.as_mut();
    let settings = settings();
    match cmd {
        Command::Add(text) => match plan::add(store, &text, now, &settings) {
            Ok(added) => {
                for a in &added {
                    let _ = writeln!(out, "{}", line(&a.task, &a.list));
                }
                0
            }
            Err(e) => fail(&e.0),
        },
        Command::Preview(text) => {
            let lists = store.lists();
            let planned = plan::plan(&text, now, &lists, &settings, None);
            if planned.is_empty() || planned.iter().any(|p| p.q.title.is_empty() || !p.found) {
                return fail("nothing to add");
            }
            for p in &planned {
                let t = &plan::reminders(&p.q, "", false)[0];
                let _ = writeln!(out, "{}", line(t, p.list.map_or("", |l| l.name.as_str())));
            }
            0
        }
        Command::Today => {
            let lists = store.lists();
            let mut tasks = store.all_tasks();
            tasks.retain(|t| smart::matches(SmartList::Today, t, now));
            tasks.sort_by_key(|t| (t.due.map(|d| d.date()), t.due.and_then(|d| d.time())));
            for t in &tasks {
                let name = lists
                    .iter()
                    .find(|l| l.id == t.list)
                    .map_or("", |l| l.name.as_str());
                let overdue = u8::from(t.due.is_some_and(|d| d.is_overdue(now)));
                let _ = writeln!(out, "{}\t{}\t{overdue}", t.uid, line(t, name));
            }
            0
        }
        Command::Done(uid) => {
            let Some(mut t) = store.all_tasks().into_iter().find(|t| t.uid == uid) else {
                return fail("no such reminder");
            };
            t.complete(chrono::Utc::now());
            match store.save(&t) {
                Ok(()) => 0,
                Err(e) => fail(&e.0),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn commands_are_read_from_the_first_argument() {
        assert_eq!(
            parse(&args(&["--add", "call mom"])),
            Some(Command::Add("call mom".into()))
        );
        assert_eq!(parse(&args(&["--today"])), Some(Command::Today));
        assert_eq!(parse(&args(&["--demo"])), None);
        assert_eq!(parse(&args(&["--quick", "x"])), None);
    }

    #[test]
    fn a_line_has_five_tab_separated_fields_whatever_the_title_holds() {
        let mut t = Task::new("a\tb\nc");
        t.due = Some(Due::DateTime(
            NaiveDate::from_ymd_opt(2026, 12, 22)
                .unwrap()
                .and_hms_opt(9, 0, 0)
                .unwrap(),
        ));
        t.priority = Priority::High;
        t.flagged = true;
        assert_eq!(line(&t, "Home"), "a b c\tHome\t2026-12-22T09:00\thigh\t1");
        let plain = Task::new("x");
        assert_eq!(line(&plain, "Home"), "x\tHome\t\tnone\t0");
    }
}
