//! Asks a task list for tasks as they are now, on the EDS thread and without blocking it. Two things need it:
//! a snooze of a shown reminder that EDS no longer holds, and a snooze that ends, as EDS keeps the task as it
//! was when it was snoozed. In both the reminder counts only while the task is open and due as it was shown.

use std::ffi::{CString, c_uint, c_void};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::asker::{self, Asker};
use crate::eds;
use crate::ffi::*;
use crate::reminder::{Identity, Reminder};
use cosmic_ext_log::{debug, warning};

/// How long a reminder that returns waits for its task. After that it is shown as EDS holds it.
const SHOW_WITHIN: Duration = Duration::from_secs(5);
/// How long a snooze from a card waits for its list to open; EDS itself gives up after 30 s.
const SNOOZE_WITHIN: Duration = Duration::from_secs(45);
const POLL_MS: c_uint = 200;

/// A task reminder that was shown, for when EDS has dropped it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub id: Identity,
    /// The task's due date, as `Reminder::due`.
    pub due: String,
    pub occur_start: i64,
    pub occur_end: i64,
}

/// A component of ours.
struct Component(*mut ECalComponent);

impl Drop for Component {
    fn drop(&mut self) {
        // SAFETY: made by `answered_cb` and unreferenced once.
        unsafe { g_object_unref(self.0.cast()) };
    }
}

enum Found {
    Task(Box<Reminder>, Component),
    Gone,
    /// The list did not say.
    Unknown,
}

impl Found {
    /// The task, if it is still to be reminded of as when it was due at `due`.
    fn unchanged(&self, due: &str) -> Option<(&Reminder, &Component)> {
        match self {
            Found::Task(r, c) if r.due == due && !r.canceled => Some((r, c)),
            _ => None,
        }
    }
}

enum Then {
    /// Stores them in EDS as snoozed until the time.
    Snooze(Vec<Shown>, i64, Option<Asker>),
    /// Shows them.
    Show(Vec<Reminder>),
}

struct Job {
    id: usize,
    deadline: Instant,
    /// One for each reminder of `then`, in its order: whether the list was asked, and its answer.
    answers: Vec<(bool, Option<Found>)>,
    then: Then,
}

impl Job {
    fn task(&self, i: usize) -> &Identity {
        match &self.then {
            Then::Snooze(shown, ..) => &shown[i].id,
            Then::Show(reminders) => &reminders[i].id,
        }
    }
}

struct Jobs {
    all: Vec<Job>,
    next: usize,
    polling: bool,
}

// SAFETY: the pointers in it are only used on the GLib thread.
unsafe impl Send for Jobs {}

static JOBS: Mutex<Jobs> = Mutex::new(Jobs {
    all: Vec::new(),
    next: 0,
    polling: false,
});

fn with_jobs<T>(f: impl FnOnce(&mut Jobs) -> T) -> T {
    f(&mut JOBS.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Snoozes reminders EDS no longer holds. The app hears how many could be.
pub fn snooze(shown: Vec<Shown>, until: i64, asker: Option<Asker>) {
    let deadline = asker
        .as_ref()
        .map_or_else(|| Instant::now() + SNOOZE_WITHIN, |a| a.answer_by);
    add(shown.len(), deadline, Then::Snooze(shown, until, asker));
}

/// Shows task reminders whose snooze has ended.
pub fn show(reminders: Vec<Reminder>) {
    let deadline = Instant::now() + SHOW_WITHIN;
    add(reminders.len(), deadline, Then::Show(reminders));
}

fn add(n: usize, deadline: Instant, then: Then) {
    let start = with_jobs(|j| {
        j.next += 1;
        j.all.push(Job {
            id: j.next,
            deadline,
            answers: (0..n).map(|_| (false, None)).collect(),
            then,
        });
        !std::mem::replace(&mut j.polling, true)
    });
    ask();
    if start {
        // SAFETY: called on the GLib thread; the callback takes no data.
        unsafe { g_timeout_add(POLL_MS, poll_cb, std::ptr::null_mut()) };
    }
}

unsafe extern "C" fn poll_cb(_: *mut c_void) -> gboolean {
    ask();
    settle();
    with_jobs(|j| {
        j.polling = !j.all.is_empty();
        gboolean::from(j.polling)
    })
}

/// Asks each list that is open for the tasks it was not asked for yet.
fn ask() {
    let Some(w) = eds::watcher() else {
        return;
    };
    let waiting: Vec<(usize, usize, Identity)> = with_jobs(|j| {
        let waiting = j.all.iter().flat_map(|job| {
            let open = job.answers.iter().enumerate().filter(|(_, a)| !a.0);
            open.map(|(i, _)| (job.id, i, job.task(i).clone()))
        });
        waiting.collect()
    });
    for (job, i, id) in waiting {
        let (Ok(source), Ok(uid)) = (CString::new(id.source), CString::new(id.uid)) else {
            continue;
        };
        // SAFETY: the watcher is live. The call holds the client until it has ended, and `answered_cb`
        // takes the box back.
        unsafe {
            let client = e_reminder_watcher_ref_opened_client(w, source.as_ptr());
            if client.is_null() {
                continue;
            }
            e_cal_client_get_object(
                client,
                uid.as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut(),
                answered_cb,
                Box::into_raw(Box::new((job, i))).cast(),
            );
            g_object_unref(client.cast());
        }
        with_jobs(|j| {
            if let Some(job) = j.all.iter_mut().find(|x| x.id == job) {
                job.answers[i].0 = true;
            }
        });
    }
}

unsafe extern "C" fn answered_cb(client: *mut c_void, result: *mut c_void, data: *mut c_void) {
    // SAFETY: `ask` made the box; GLib calls this once, with the client and the task's result. The
    // component is ours, and `e_cal_component_new_from_icalcomponent` takes it over.
    let (job, i, found) = unsafe {
        let (job, i) = *Box::from_raw(data.cast::<(usize, usize)>());
        let mut out: *mut ICalComponent = std::ptr::null_mut();
        let mut err: *mut GError = std::ptr::null_mut();
        let ok = e_cal_client_get_object_finish(client.cast(), result, &mut out, &mut err);
        let found = if ok != 0 && !out.is_null() {
            let component = e_cal_component_new_from_icalcomponent(out);
            if component.is_null() {
                Found::Unknown
            } else {
                let component = Component(component);
                match Reminder::from_component(&eds::component_text(component.0)) {
                    Some(r) => Found::Task(Box::new(r), component),
                    None => Found::Unknown,
                }
            }
        } else if !err.is_null()
            && (*err).domain == e_cal_client_error_quark()
            && (*err).code == OBJECT_NOT_FOUND
        {
            g_error_free(err);
            Found::Gone
        } else {
            warning!(
                "task-unreadable",
                "A task could not be read: {}",
                eds::error_code(err)
            );
            Found::Unknown
        };
        (job, i, found)
    };
    with_jobs(|j| {
        if let Some(job) = j.all.iter_mut().find(|x| x.id == job) {
            job.answers[i].1 = Some(found);
        }
    });
    settle();
}

/// Finishes the jobs that have every answer or no more time. Without a watcher nothing can be stored or shown.
fn settle() {
    let on = eds::watcher().is_some();
    let done: Vec<Job> = with_jobs(|j| {
        let now = Instant::now();
        j.all
            .extract_if(.., |job| {
                !on || job.deadline <= now || job.answers.iter().all(|a| a.1.is_some())
            })
            .collect()
    });
    for job in done {
        let answers = job
            .answers
            .into_iter()
            .map(|(_, a)| a.unwrap_or(Found::Unknown));
        match job.then {
            Then::Snooze(shown, until, asker) => {
                finish_snooze(shown.into_iter().zip(answers), until, asker, on);
            }
            Then::Show(reminders) if on => finish_show(reminders.into_iter().zip(answers)),
            Then::Show(_) => {}
        }
    }
}

fn finish_snooze(
    shown: impl Iterator<Item = (Shown, Found)>,
    until: i64,
    asker: Option<Asker>,
    on: bool,
) {
    let (mut n, mut gone, mut unknown) = (0, 0, 0);
    let done = asker::step(asker.as_ref(), || {
        for (s, found) in shown {
            match found.unchanged(&s.due) {
                Some((r, component)) if !r.completed && on => {
                    eds::restore(&s, component.0, until);
                    n += 1;
                }
                None if matches!(found, Found::Unknown) => unknown += 1,
                _ if !on => unknown += 1,
                _ => gone += 1,
            }
        }
        n
    });
    if !done {
        return;
    }
    let line =
        format!("snoozed {n} that EDS had dropped, {gone} finished or changed, {unknown} not read");
    if unknown > 0 {
        warning!("snooze-incomplete", "{line}");
    } else {
        debug!("snoozed", "{line}");
    }
    if let Some(a) = asker {
        a.answer(unknown == 0);
    }
}

fn finish_show(reminders: impl Iterator<Item = (Reminder, Found)>) {
    let (mut show, mut stale) = (Vec::new(), Vec::new());
    for (mut r, found) in reminders {
        if matches!(found, Found::Unknown) {
            show.push(r);
        } else if let Some((now, _)) = found
            .unchanged(&r.due)
            // One already finished when it was shown is up to EDS's `notify-completed-tasks`.
            .filter(|(now, _)| r.completed || !now.completed)
        {
            r.summary = now.summary.clone();
            show.push(r);
        } else {
            stale.push(r);
        }
    }
    if !stale.is_empty() {
        debug!(
            "stale",
            "{} snoozed task(s) finished or changed: not shown",
            stale.len()
        );
        eds::forget(&stale);
    }
    eds::present(show, true);
}
