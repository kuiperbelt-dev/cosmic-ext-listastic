//! The EDS side: libecal's EReminderWatcher on a thread of its own that runs GLib's default main loop.
//! Every GLib and EDS call of the process happens on that thread.
//!
//! The watcher reads the alarms of every calendar and task list, keeps the time each one last notified
//! in its source, and keeps the past (shown, not dismissed) and snoozed reminders in the GSettings keys
//! that evolution-alarm-notify and Evolution share. This thread hands triggered reminders to the control
//! thread and carries out snooze and dismiss.
//!
//! A new watcher has read the snoozed reminders only once the main loop has been idle. Until then it finds
//! none of them, and a snooze would overwrite the stored list with its own reminder alone. Commands that
//! arrive before that are held and carried out right after it, in order.

use std::collections::HashSet;
use std::ffi::{CStr, CString, c_uint, c_void};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::ffi::*;
use crate::log;
use crate::lookup::{self, Shown};
use crate::reminder::{Filters, Identity, Kind, RawReminder, Reminder, Verdict, verdict};

mod held;

use held::{
    dismiss_matching, dismiss_unopened, dismiss_unopened_and_store, each_reminder, snooze_matching,
};
pub use held::{forget, restore};

/// What the control thread asks of this thread.
#[derive(Debug)]
pub enum Command {
    Enable(Alerting),
    Snooze(Which, i64, Option<Asker>),
    Dismiss(Which, Option<Asker>),
    /// Snoozes shown reminders that EDS has dropped.
    Restore(Vec<Shown>, i64, Option<Asker>),
    /// Reminders timed by this service, each with whether it was snoozed: those that pass the same filters
    /// as EDS's are reported back as triggered.
    Due(Vec<(Reminder, bool)>),
}

/// Whether this service alerts, and with it whether the watcher runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alerting {
    /// No watcher; a snooze or dismiss matches nothing.
    Off,
    /// No watcher yet, but one is expected; a snooze or dismiss waits for it.
    Soon,
    On,
}

/// The held reminders a snooze or dismiss is about.
#[derive(Debug)]
pub enum Which {
    /// Those on a card.
    Reminders(Vec<Identity>),
    /// Every alarm and occurrence of these tasks, as (source UID, task UID).
    Tasks(Vec<(String, String)>),
}

impl Which {
    fn is_empty(&self) -> bool {
        match self {
            Which::Reminders(ids) => ids.is_empty(),
            Which::Tasks(tasks) => tasks.is_empty(),
        }
    }

    pub fn holds(&self, id: &Identity) -> bool {
        match self {
            Which::Reminders(ids) => ids.contains(id),
            Which::Tasks(_) => self.names(&id.source, &id.uid),
        }
    }

    /// Whether it is about this task, whatever the alarm and occurrence.
    pub fn names(&self, list: &str, uid: &str) -> bool {
        match self {
            Which::Reminders(ids) => ids.iter().any(|i| i.source == list && i.uid == uid),
            Which::Tasks(tasks) => tasks.iter().any(|(l, u)| l == list && u == uid),
        }
    }
}

/// An app that waits for the number of matched reminders.
#[derive(Debug)]
pub struct Asker {
    /// Takes the number; none when the reminders could not be read by `answer_by`.
    pub reply: async_channel::Sender<Option<u32>>,
    /// How many matched so far, outside EDS or in it.
    pub elsewhere: u32,
    pub answer_by: Instant,
}

/// What this thread reports.
#[derive(Debug)]
pub enum Report {
    /// Reminders to show.
    Triggered(Vec<Reminder>),
    /// The past reminders as EDS held them before its watcher read them, which drops some.
    Past(Vec<Reminder>),
    /// A snooze (until the time) or a dismissal was carried out in EDS for the tasks and events `matched`,
    /// as (source UID, UID). Who asked is still to be answered.
    Carried {
        which: Which,
        until: Option<i64>,
        matched: HashSet<(String, String)>,
        asker: Option<Asker>,
    },
    /// The source registry could not be reached; the control thread asks again later.
    NoRegistry,
    /// SIGTERM or SIGINT: the service ends.
    Quit,
}

/// How long a dismissed or snoozed reminder is kept from being shown. The watcher reports a reminder as
/// triggered a moment after it fell due, and it can be dealt with in between.
const HANDLED_FOR: Duration = Duration::from_secs(60);

/// A calendar opens within 30 s, as EDS then stops waiting for its server.
const OPENS_WITHIN: Duration = Duration::from_secs(45);
const OPEN_CHECK_MS: c_uint = 200;

/// A dismissed reminder whose calendar is not open yet. The watcher would open it with its own lock held, and
/// no reminder could be shown or dealt with until that ends, 30 s later at worst.
struct Dismissal {
    /// Ours to free.
    rd: *mut EReminderData,
    id: Identity,
    trigger: i64,
    since: Instant,
}

struct State {
    registry: *mut ESourceRegistry,
    watcher: *mut EReminderWatcher,
    /// Whether snooze and dismiss are carried out, or held until the watcher has read its lists.
    ready: bool,
    /// The idle source that sets `ready`, else 0.
    ready_id: c_uint,
    held: Vec<Command>,
    /// Reminders dismissed or snoozed of late, with the time they were due and when that was.
    handled: Vec<(Identity, i64, Instant)>,
    dismissing: Vec<Dismissal>,
    /// Whether `open_check_cb` runs.
    open_check: bool,
    /// A canceled GCancellable, with which a dismissal does not open the calendar.
    canceled: *mut c_void,
    settings: *mut GSettings,
    main_loop: *mut GMainLoop,
    reports: Sender<Report>,
    commands: Receiver<Command>,
}

// SAFETY: the pointers are only used on the GLib thread; the struct sits in a Mutex so the other
// thread can reach the channel ends, never the pointers.
unsafe impl Send for State {}

static STATE: OnceLock<Mutex<State>> = OnceLock::new();

/// The control thread's end: sends a command and wakes the GLib loop to run it.
#[derive(Clone)]
pub struct Handle(Sender<Command>);

impl Handle {
    pub fn send(&self, c: Command) {
        if self.0.send(c).is_ok() {
            // SAFETY: g_main_context_invoke is thread-safe; NULL is the default context the loop runs.
            unsafe { g_main_context_invoke(std::ptr::null_mut(), drain_cb, std::ptr::null_mut()) };
        }
    }
}

/// Starts the GLib thread. Reports go to `reports`.
pub fn start(reports: Sender<Report>) -> Handle {
    let (tx, commands) = std::sync::mpsc::channel();
    let handle = Handle(tx);
    std::thread::Builder::new()
        .name("eds".into())
        .spawn(move || run(reports, commands))
        .expect("the EDS thread starts");
    handle
}

fn run(reports: Sender<Report>, commands: Receiver<Command>) {
    // SAFETY: plain GLib constructors; the loop runs on this thread for the life of the process.
    unsafe {
        let schema = CString::new("org.gnome.evolution-data-server.calendar").unwrap();
        let state = State {
            registry: std::ptr::null_mut(),
            watcher: std::ptr::null_mut(),
            ready: true,
            ready_id: 0,
            held: Vec::new(),
            handled: Vec::new(),
            dismissing: Vec::new(),
            open_check: false,
            canceled: g_cancellable_new(),
            settings: g_settings_new(schema.as_ptr()),
            main_loop: g_main_loop_new(std::ptr::null_mut(), 0),
            reports,
            commands,
        };
        g_cancellable_cancel(state.canceled);
        let main_loop = state.main_loop;
        if STATE.set(Mutex::new(state)).is_err() {
            return;
        }
        g_unix_signal_add(libc::SIGTERM, quit_cb, std::ptr::null_mut());
        g_unix_signal_add(libc::SIGINT, quit_cb, std::ptr::null_mut());
        // Commands sent before the loop ran.
        g_main_context_invoke(std::ptr::null_mut(), drain_cb, std::ptr::null_mut());
        g_main_loop_run(main_loop);
    }
}

fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> Option<T> {
    let mut guard = STATE.get()?.lock().ok()?;
    Some(f(&mut guard))
}

unsafe extern "C" fn quit_cb(_: *mut c_void) -> gboolean {
    with_state(|s| {
        dismiss_unopened_and_store(s);
        let _ = s.reports.send(Report::Quit);
        // SAFETY: the loop pointer is valid for the life of the process.
        unsafe { g_main_loop_quit(s.main_loop) };
    });
    1
}

unsafe extern "C" fn drain_cb(_: *mut c_void) -> gboolean {
    while let Some(Some(cmd)) = with_state(|s| s.commands.try_recv().ok()) {
        #[cfg(feature = "rig")]
        let made_watcher = matches!(cmd, Command::Enable(Alerting::On));
        run_command(cmd);
        // For the tests of the order: the watcher reads nothing until another command has arrived.
        #[cfg(feature = "rig")]
        if made_watcher && std::env::var_os("COSMIC_EXT_ALERTS_COMMAND_FIRST").is_some() {
            let limit = Duration::from_secs(20);
            if let Some(Some(cmd)) = with_state(|s| s.commands.recv_timeout(limit).ok()) {
                run_command(cmd);
            }
        }
    }
    0
}

/// Holds a snooze or dismiss while the watcher has not read its lists; carries out everything else.
fn run_command(cmd: Command) {
    let asker = match &cmd {
        Command::Snooze(which, _, asker) | Command::Dismiss(which, asker) if !which.is_empty() => {
            asker
        }
        _ => return carry_out(cmd),
    };
    if with_state(|s| s.ready).unwrap_or(true) {
        return carry_out(cmd);
    }
    if let Some(a) = asker {
        let wait = a.answer_by.saturating_duration_since(Instant::now());
        // One more, so that the time has passed when the callback compares it.
        let ms = c_uint::try_from(wait.as_millis() + 1).unwrap_or(c_uint::MAX);
        // SAFETY: called on the GLib thread; the callback takes no data.
        unsafe { g_timeout_add(ms, expire_cb, std::ptr::null_mut()) };
    }
    log("a snooze or dismiss waits for the reminders to be read");
    with_state(|s| s.held.push(cmd));
}

/// Tells the apps whose time is up that their call was not carried out.
unsafe extern "C" fn expire_cb(_: *mut c_void) -> gboolean {
    let now = Instant::now();
    let expired = with_state(|s| {
        s.held
            .extract_if(.., |c| match c {
                Command::Snooze(_, _, Some(a)) | Command::Dismiss(_, Some(a)) => a.answer_by <= now,
                _ => false,
            })
            .collect::<Vec<_>>()
    });
    for cmd in expired.unwrap_or_default() {
        if let Command::Snooze(_, _, Some(a)) | Command::Dismiss(_, Some(a)) = cmd {
            log("a snooze or dismiss was given up: the reminders are not read");
            // What matched elsewhere has been carried out.
            let _ = a.reply.try_send((a.elsewhere > 0).then_some(a.elsewhere));
        }
    }
    0
}

/// The watcher has read its lists.
unsafe extern "C" fn ready_cb(_: *mut c_void) -> gboolean {
    with_state(|s| s.ready_id = 0);
    release();
    0
}

/// Carries out what was held, and from here on everything at once.
fn release() {
    let held = with_state(|s| {
        s.ready = true;
        std::mem::take(&mut s.held)
    });
    for cmd in held.unwrap_or_default() {
        carry_out(cmd);
    }
}

fn carry_out(cmd: Command) {
    match cmd {
        Command::Enable(alerting) => enable(alerting),
        Command::Snooze(which, until, asker) => {
            let (n, matched) = snooze_matching(&which, until);
            log(&format!("snoozed {n} until +{}s", until - now()));
            carried(which, Some(until), n, matched, asker);
        }
        Command::Dismiss(which, asker) => {
            let (n, matched) = dismiss_matching(&which);
            log(&format!("dismissed {n}"));
            carried(which, None, n, matched, asker);
        }
        Command::Restore(shown, until, asker) => lookup::snooze(shown, until, asker),
        Command::Due(reminders) => {
            let f = filters(with_state(|s| s.settings).unwrap_or(std::ptr::null_mut()));
            let t = now();
            let show: Vec<Reminder> = reminders
                .into_iter()
                .filter(|(r, snoozed)| verdict(r, *snoozed, f, t) == Verdict::Show)
                .map(|(r, _)| r)
                .collect();
            log(&format!("kept reminders: {} to show", show.len()));
            if !show.is_empty() {
                report(Report::Triggered(show));
            }
        }
    }
}

fn carried(
    which: Which,
    until: Option<i64>,
    n: u32,
    matched: HashSet<(String, String)>,
    mut asker: Option<Asker>,
) {
    if let Some(a) = &mut asker {
        a.elsewhere += n;
    }
    report(Report::Carried {
        which,
        until,
        matched,
        asker,
    });
}

fn report(r: Report) {
    with_state(|s| {
        let _ = s.reports.send(r);
    });
}

/// The watcher, while it is on.
pub fn watcher() -> Option<*mut EReminderWatcher> {
    with_state(|s| s.watcher).filter(|w| !w.is_null())
}

fn enable(alerting: Alerting) {
    let failed = with_state(|s| {
        // SAFETY: pointers made here, on this thread.
        unsafe {
            if alerting != Alerting::On {
                s.ready = false;
                if s.ready_id != 0 {
                    g_source_remove(s.ready_id);
                    s.ready_id = 0;
                }
                if !s.watcher.is_null() {
                    dismiss_unopened(s);
                    g_object_unref(s.watcher.cast());
                    s.watcher = std::ptr::null_mut();
                    log("watcher off");
                }
                return None;
            }
            if !s.watcher.is_null() {
                return None;
            }
            s.ready = false;
            if s.registry.is_null() {
                let mut err: *mut GError = std::ptr::null_mut();
                s.registry = e_source_registry_new_sync(std::ptr::null_mut(), &mut err);
                if s.registry.is_null() {
                    log(&format!("no source registry: {}", error_code(err)));
                    return Some(Report::NoRegistry);
                }
            }
            s.watcher = e_reminder_watcher_new(s.registry);
            let signal = CString::new("triggered").unwrap();
            let handler: unsafe extern "C" fn(*mut c_void, *const GSList, gboolean, *mut c_void) =
                triggered_cb;
            g_signal_connect_data(
                s.watcher.cast(),
                signal.as_ptr(),
                std::mem::transmute::<
                    unsafe extern "C" fn(*mut c_void, *const GSList, gboolean, *mut c_void),
                    GCallback,
                >(handler),
                std::ptr::null_mut(),
                None,
                0,
            );
            let mut past = Vec::new();
            each_reminder(e_reminder_watcher_dup_past(s.watcher), |_, r| past.push(r));
            let _ = s.reports.send(Report::Past(past));
            // The watcher reads its lists in an idle callback it added when it was made. Callbacks of one
            // priority run in the order they were added, so this one runs right after it.
            s.ready_id = g_idle_add(ready_cb, std::ptr::null_mut());
            log("watcher on");
            None
        }
    })
    .flatten();
    if alerting == Alerting::Off {
        release();
    }
    if let Some(r) = failed {
        report(r);
    }
}

/// The GError's domain and code, never its message (it can hold names).
///
/// # Safety
/// `err` is NULL or a GError this function may free.
pub unsafe fn error_code(err: *mut GError) -> String {
    if err.is_null() {
        return "unknown".into();
    }
    // SAFETY: a valid GError per the contract; freed once here.
    unsafe {
        let text = format!("domain {} code {}", (*err).domain, (*err).code);
        g_error_free(err);
        text
    }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn text(p: *const std::ffi::c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: EDS returns NUL-terminated strings that live as long as the reminder.
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

/// # Safety
/// `c` is a valid ECalComponent.
pub unsafe fn component_text(c: *mut ECalComponent) -> String {
    // SAFETY: per the contract; the string is ours to free.
    unsafe {
        let s = e_cal_component_get_as_string(c);
        let t = text(s);
        g_free(s.cast());
        t
    }
}

/// Reads one EReminderData.
///
/// # Safety
/// `rd` is a valid EReminderData.
unsafe fn raw_of(rd: *const EReminderData) -> RawReminder {
    // SAFETY: per the contract; the component string is ours to free.
    unsafe {
        let inst = e_reminder_data_get_instance(rd);
        let comp = e_reminder_data_get_component(rd);
        let component = if comp.is_null() {
            String::new()
        } else {
            component_text(comp)
        };
        RawReminder {
            source: text(e_reminder_data_get_source_uid(rd)),
            alarm_uid: if inst.is_null() {
                String::new()
            } else {
                text(e_cal_component_alarm_instance_get_uid(inst))
            },
            instance_rid: if inst.is_null() {
                String::new()
            } else {
                text(e_cal_component_alarm_instance_get_rid(inst))
            },
            trigger: if inst.is_null() {
                0
            } else {
                e_cal_component_alarm_instance_get_time(inst)
            },
            occur_start: if inst.is_null() {
                0
            } else {
                e_cal_component_alarm_instance_get_occur_start(inst)
            },
            occur_end: if inst.is_null() {
                0
            } else {
                e_cal_component_alarm_instance_get_occur_end(inst)
            },
            component,
        }
    }
}

fn filters(settings: *mut GSettings) -> Filters {
    if settings.is_null() {
        return Filters::default();
    }
    let get = |k: &str| {
        let k = CString::new(k).unwrap();
        // SAFETY: the schema has both keys (EDS 3.30 and later).
        unsafe { g_settings_get_boolean(settings, k.as_ptr()) != 0 }
    };
    Filters {
        completed_tasks: get("notify-completed-tasks"),
        past_events: get("notify-past-events"),
    }
}

unsafe extern "C" fn triggered_cb(
    _watcher: *mut c_void,
    reminders: *const GSList,
    snoozed: gboolean,
    _: *mut c_void,
) {
    let (mut batch, mut unreadable) = (Vec::new(), 0usize);
    let mut link = reminders;
    while !link.is_null() {
        // SAFETY: a GSList of EReminderData owned by the signal emission for this call.
        let (data, next) = unsafe { ((*link).data, (*link).next) };
        link = next;
        if data.is_null() {
            continue;
        }
        // SAFETY: see above.
        let raw = unsafe { raw_of(data as *const EReminderData) };
        match Reminder::from_raw(&raw) {
            Some(r) => batch.push(r),
            None => unreadable += 1,
        }
    }
    log(&format!(
        "triggered: {}, {unreadable} unreadable, snoozed={}",
        batch.len(),
        snoozed != 0
    ));
    if snoozed == 0 {
        return present(batch, false);
    }
    let (tasks, events): (Vec<_>, Vec<_>) = batch.into_iter().partition(|r| r.kind == Kind::Task);
    if !events.is_empty() {
        present(events, true);
    }
    if !tasks.is_empty() {
        lookup::show(tasks);
    }
}

/// Reports those of the reminders that get a card, and dismisses the others.
pub fn present(reminders: Vec<Reminder>, snoozed: bool) {
    let f = filters(with_state(|s| s.settings).unwrap_or(std::ptr::null_mut()));
    let t = now();
    let handled = with_state(|s| s.handled.clone()).unwrap_or_default();
    let (mut show, mut drop_ids) = (Vec::new(), Vec::new());
    for r in reminders {
        if handled
            .iter()
            .any(|(id, due, at)| *id == r.id && *due == r.trigger && at.elapsed() < HANDLED_FOR)
        {
            log("a triggered reminder was dealt with already");
            continue;
        }
        match verdict(&r, snoozed, f, t) {
            Verdict::Show => show.push(r),
            Verdict::Drop => drop_ids.push(r.id),
        }
    }
    log(&format!(
        "{} to show, {} dropped",
        show.len(),
        drop_ids.len()
    ));
    if !drop_ids.is_empty() {
        dismiss_matching(&Which::Reminders(drop_ids));
    }
    if !show.is_empty() {
        report(Report::Triggered(show));
    }
}
