//! cosmic-ext-alerts: the one notifier for calendar and task alarms on COSMIC. See docs/ALERTS.md.

#![cfg_attr(not(test), warn(clippy::print_stderr, clippy::print_stdout))]

#[macro_use]
mod say;
mod asker;
mod bus;
mod cards;
mod eds;
mod ffi;
mod fl;
mod handoff;
mod kept;
mod kept_watch;
mod login;
mod lookup;
mod reminder;
mod settings;
mod signin;
mod snoozed;
mod sync_extras;

use cosmic_ext_log::{debug, error, info, warning};
use eds::Alerting;
use eds_calendar::{clock, health};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use asker::Asker;
use bus::{Bus, Call, NOTIFICATIONS, Signal, error_code};
use cards::{Cards, Clock, Effect, Spec};
use handoff::{EAN_NAME, Paths, decide};
use reminder::Identity;
use settings::Settings;
use signin::SignIns;
use sync_extras::SyncExtras;

/// How often settings and the autostart override are read again.
const RECHECK: Duration = Duration::from_secs(30);
/// Cards waiting for a notification daemon, at most.
const MAX_PENDING: usize = 64;

/// Passes a line of `eds-calendar` to the system log.
pub fn library_line(level: eds_calendar::Level, kind: &'static str, text: &str) {
    use cosmic_ext_log::Level;
    let level = match level {
        eds_calendar::Level::Error => Level::Error,
        eds_calendar::Level::Warning => Level::Warning,
        eds_calendar::Level::Info => Level::Info,
        eds_calendar::Level::Debug => Level::Debug,
    };
    cosmic_ext_log::line(level, kind, format_args!("{text}"));
}

/// A fault that lasts, so that it is said when it begins and when it ends.
#[derive(Default)]
pub struct Spell(bool);

impl Spell {
    /// True when the fault begins here.
    pub fn begins(&mut self) -> bool {
        !std::mem::replace(&mut self.0, true)
    }

    /// True when the fault ends here.
    pub fn ends(&mut self) -> bool {
        std::mem::replace(&mut self.0, false)
    }
}

fn home_dir(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(fallback)
        })
}

enum Event {
    Eds(eds::Report),
    Bus(Signal),
    Call(Call),
    Accounts(Vec<health::Account>),
    /// From the lists whose reminder times are kept on this computer.
    Kept(eds_calendar::Reply),
    /// The file of kept fields changed.
    KeptFile,
}

struct Control {
    bus: Bus,
    eds: eds::Handle,
    cards: Cards,
    pending: Vec<Spec>,
    daemon: Option<String>,
    ean: Option<String>,
    ean_stopped: bool,
    override_failed: Spell,
    alerting: Alerting,
    config_home: PathBuf,
    paths: Paths,
    settings: Settings,
    sign_ins: SignIns,
    kept: kept_watch::Watch,
    replies: kept_watch::Replies,
    sync: SyncExtras,
}

impl Control {
    /// Decides who alerts and acts on it.
    fn evaluate(&mut self) {
        let chosen = self.settings.alerter;
        self.settings = Settings::load(&self.config_home, &clock::locale_from_env());
        // A new choice: a notifier started under the old one is not one somebody wants beside this service.
        if self.settings.alerter != chosen {
            self.ean_stopped = false;
        }
        let found = self.paths.found();
        let mut plan = decide(
            self.settings.alerter,
            found,
            self.paths.written_before(),
            self.ean.is_some(),
        );
        if plan.stop_ean && self.ean_stopped {
            // Stopped once already and back again: someone wants it. Stay quiet beside it.
            plan.stop_ean = false;
            plan.alert = false;
            // The apps say that Evolution alerts.
            plan.ask = true;
        }
        match self.paths.apply(&plan) {
            Err(e) => {
                if self.override_failed.begins() {
                    warning!(
                        "override-failed",
                        "The autostart override could not be changed: {:?}",
                        e.kind()
                    );
                }
            }
            Ok(()) => {
                if self.override_failed.ends() {
                    info!(
                        "override-recovered",
                        "The autostart override is as it should be"
                    );
                }
            }
        }
        if plan.write_override {
            debug!("override-written", "autostart override written");
        }
        if plan.remove_override {
            debug!("override-removed", "autostart override removed");
        }
        let mut next = if plan.alert {
            Alerting::On
        } else {
            Alerting::Off
        };
        if plan.stop_ean {
            self.ean_stopped = true;
            // Alerting starts once its name is gone.
            next = Alerting::Off;
            match self.bus.stop_ean() {
                Ok(pid) => {
                    next = Alerting::Soon;
                    debug!("ean-stopped", "stopped evolution-alarm-notify (pid {pid})");
                }
                Err(e) => warning!(
                    "ean-stop-failed",
                    "Evolution's notifier was not stopped: {e}"
                ),
            }
        }
        if next != self.alerting {
            self.alerting = next;
            self.eds.send(eds::Command::Enable(next));
            self.kept.enable(next == Alerting::On, &self.replies);
            debug!(
                "alerting",
                "alerting={next:?} (override {:?}, eds notifier running={})",
                found,
                self.ean.is_some()
            );
        }
    }

    fn clock(&self) -> Clock {
        Clock {
            zone: eds_calendar::local_zone(),
            twelve_hour: self.settings.twelve_hour,
        }
    }

    fn post(&mut self, spec: Spec) {
        if self.daemon.is_none() {
            self.wait(spec);
            return;
        }
        let replaces = self.cards.replaces(&spec);
        match self.bus.notify(replaces, &spec) {
            Ok(id) => {
                self.cards.record(id, &spec);
                debug!(
                    "card-posted",
                    "card {id} posted for {} reminder(s){}",
                    spec.members.len(),
                    if replaces != 0 { ", replacing" } else { "" }
                );
            }
            Err(e) => {
                warning!("card-failed", "A card was not shown: {}", error_code(&e));
                self.wait(spec);
            }
        }
    }

    fn wait(&mut self, spec: Spec) {
        if self.pending.len() >= MAX_PENDING {
            error!(
                "card-dropped",
                "A card was dropped: too many wait for a notification daemon"
            );
            return;
        }
        self.pending.push(spec);
    }

    fn flush(&mut self) {
        if self.daemon.is_none() || self.pending.is_empty() {
            return;
        }
        for spec in std::mem::take(&mut self.pending) {
            self.post(spec);
        }
    }

    fn handle(&mut self, event: Event) -> bool {
        match event {
            Event::Eds(eds::Report::Triggered(batch)) => {
                let now = chrono::Utc::now().timestamp();
                self.kept.book.note_shown(&batch, now);
                self.kept.save();
                let snooze = &self.settings.snooze_minutes;
                let calendar = eds_calendar::program_installed(cards::CALENDAR_BIN);
                for spec in cards::plan(&batch, snooze, self.clock(), calendar, now) {
                    self.post(spec);
                }
            }
            Event::Eds(eds::Report::Past(past)) => {
                let now = chrono::Utc::now().timestamp();
                self.kept.book.note_shown(&past, now);
                self.kept.save();
            }
            Event::Eds(eds::Report::Carried {
                which,
                until,
                matched,
                asker,
            }) => self.carried(which, until, matched, asker),
            Event::Eds(eds::Report::NoRegistry) => {
                // `evaluate` tries again at the next recheck.
                if self.alerting == Alerting::On {
                    self.alerting = Alerting::Soon;
                    self.kept.enable(false, &self.replies);
                }
            }
            Event::Eds(eds::Report::Quit) => return false,
            Event::Bus(Signal::Owner { name, owner }) if name == NOTIFICATIONS => {
                debug!(
                    "daemon-changed",
                    "notification daemon owner changed (present={})",
                    owner.is_some()
                );
                self.daemon = owner;
                self.cards.daemon_changed();
                self.flush();
            }
            Event::Bus(Signal::Owner { name, owner }) if name == EAN_NAME => {
                self.ean = owner;
                self.evaluate();
            }
            Event::Bus(Signal::Owner { .. }) => {}
            Event::Bus(Signal::Action { sender, id, key }) => {
                if self.daemon.as_deref() != Some(sender.as_str()) {
                    return true;
                }
                match self.cards.action(id, &key) {
                    Some(Effect::Open(cmd)) => open(&cmd),
                    Some(Effect::Snooze(ids, minutes)) => {
                        let until = chrono::Utc::now().timestamp() + i64::from(minutes) * 60;
                        let (kept, ids) = split_kept(ids);
                        self.kept.book.snooze(holds(&kept), until);
                        self.kept.save();
                        let which = eds::Which::Reminders(ids);
                        self.eds.send(eds::Command::Snooze(which, until, None));
                    }
                    Some(Effect::Dismiss(ids)) => {
                        let (kept, ids) = split_kept(ids);
                        self.kept.book.dismiss(holds(&kept));
                        self.kept.save();
                        let which = eds::Which::Reminders(ids);
                        self.eds.send(eds::Command::Dismiss(which, None));
                    }
                    None => {}
                }
            }
            Event::Bus(Signal::Closed { sender, id, reason }) => {
                if self.daemon.as_deref() == Some(sender.as_str()) {
                    self.cards.closed(id, reason);
                }
            }
            Event::Accounts(accounts) => {
                self.sign_ins.update(&accounts, Instant::now());
            }
            Event::Kept(reply) => {
                if matches!(&reply, eds_calendar::Reply::Changed(uid) if self.kept.follows(uid)) {
                    self.sync.soon();
                }
                self.kept.reply(reply);
            }
            Event::KeptFile => {
                self.kept.changed();
                self.sync.file_changed();
            }
            Event::Call(call) => {
                let named =
                    |list: &str, uid: &str| call.tasks.iter().any(|(l, u)| l == list && u == uid);
                let open = call.asker.step(|| {
                    // None are held here while this service is not the one alerting.
                    let kept = match call.until {
                        _ if self.alerting == Alerting::Off => 0,
                        Some(until) => self.kept.book.snooze(named, until),
                        None => self.kept.book.dismiss(named),
                    };
                    self.kept.save();
                    kept
                });
                if !open {
                    return true;
                }
                let which = eds::Which::Tasks(call.tasks);
                let reply = Some(call.asker);
                self.eds.send(match call.until {
                    Some(until) => eds::Command::Snooze(which, until, reply),
                    None => eds::Command::Dismiss(which, reply),
                });
            }
        }
        true
    }

    /// EDS has done its part of a snooze or dismissal: what it no longer holds is snoozed or forgotten here.
    fn carried(
        &mut self,
        which: eds::Which,
        until: Option<i64>,
        matched: HashSet<(String, String)>,
        asker: Option<Asker>,
    ) {
        let here = |list: &str, uid: &str| !matched.contains(&(list.to_string(), uid.to_string()));
        if self.alerting != Alerting::Off {
            if let Some(until) = until {
                let dropped = self
                    .kept
                    .book
                    .shown(|list, uid| which.names(list, uid) && here(list, uid));
                if !dropped.is_empty() {
                    self.eds.send(eds::Command::Restore(dropped, until, asker));
                    return;
                }
            } else {
                // Those EDS has dismissed are forgotten even when the app was answered in between.
                self.kept
                    .book
                    .forget_shown(|id| which.holds(id) && !here(&id.source, &id.uid));
                asker::step(asker.as_ref(), || {
                    self.kept.book.forget_shown(|id| which.holds(id)).len() as u32
                });
                self.kept.save();
            }
        }
        if let Some(a) = asker {
            a.answer(true);
        }
    }

    /// When `on_due` is next to be called.
    fn next_due(&self) -> Option<Instant> {
        [self.sign_ins.next(), self.kept.due(), self.sync.due()]
            .into_iter()
            .flatten()
            .min()
    }

    fn on_due(&mut self) {
        if self.sign_ins.next().is_some_and(|d| d <= Instant::now()) {
            self.sign_ins_due();
        }
        let due = self.kept.tick();
        if !due.is_empty() {
            // The EDS thread has the settings that say which of them get a card.
            self.eds.send(eds::Command::Due(due));
        }
        self.sync.tick();
    }

    /// Posts the cards of the sign-outs that have lasted.
    fn sign_ins_due(&mut self) {
        let (cards, saved) = self.sign_ins.due(Instant::now());
        if let Err(e) = saved {
            error!(
                "save-failed",
                "The signed-out accounts could not be saved: {:?}",
                e.kind()
            );
        }
        for spec in cards {
            info!("signed-out", "An account is signed out");
            self.post(spec);
        }
    }

    fn run(&mut self, events: Receiver<Event>) {
        let this = std::cell::RefCell::new(self);
        run_loop(
            &events,
            RECHECK,
            |e| {
                let mut this = this.borrow_mut();
                let go = this.handle(e);
                snoozed::KEPT.set(this.kept.book.snoozed());
                go
            },
            || {
                let mut me = this.borrow_mut();
                me.evaluate();
                me.kept.recheck();
                me.sync.recheck();
                me.on_due();
                me.flush();
            },
            || this.borrow().next_due(),
            || this.borrow_mut().on_due(),
        );
    }
}

/// Hands each event to `on_event` (which answers whether to go on) and calls `on_recheck` every `every`,
/// however many events arrive in between. `due` names a moment to call `on_due` at, asked for again after every
/// event. Ends when `on_event` says so or the channel closes.
fn run_loop<E>(
    events: &Receiver<E>,
    every: Duration,
    mut on_event: impl FnMut(E) -> bool,
    mut on_recheck: impl FnMut(),
    due: impl Fn() -> Option<Instant>,
    mut on_due: impl FnMut(),
) {
    let mut next = Instant::now() + every;
    loop {
        let wake = due().map_or(next, |d| d.min(next));
        match events.recv_timeout(wake.saturating_duration_since(Instant::now())) {
            Ok(e) => {
                if !on_event(e) {
                    return;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if due().is_some_and(|d| d <= Instant::now()) {
            on_due();
        }
        if Instant::now() >= next {
            on_recheck();
            next = Instant::now() + every;
        }
    }
}

/// The tasks of the reminders kept here among a card's, and the reminders EDS holds.
fn split_kept(ids: Vec<Identity>) -> (Vec<(String, String)>, Vec<Identity>) {
    let (kept, eds): (Vec<_>, Vec<_>) = ids.into_iter().partition(|i| i.alarm == kept::ALARM);
    (kept.into_iter().map(|i| (i.source, i.uid)).collect(), eds)
}

fn holds(tasks: &[(String, String)]) -> impl Fn(&str, &str) -> bool {
    |list, uid| tasks.iter().any(|(l, u)| l == list && u == uid)
}

/// Follows the online accounts on a thread of its own.
fn watch_accounts(tx: Sender<Event>) {
    let watch = health::watch(&eds_calendar::Config {
        log: std::sync::Arc::new(library_line),
        ..eds_calendar::Config::default()
    });
    std::thread::spawn(move || {
        while let Ok(accounts) = watch.reports().recv_blocking() {
            if tx.send(Event::Accounts(accounts)).is_err() {
                return;
            }
        }
    });
}

/// Starts the app the card belongs to; the child is reaped on a thread of its own.
fn open(cmd: &[String]) {
    let Some((program, args)) = cmd.split_first() else {
        return;
    };
    match std::process::Command::new(program).args(args).spawn() {
        Ok(mut child) => {
            debug!("app-opened", "opened {program}");
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(e) => error!("open-failed", "Could not open {program}: {:?}", e.kind()),
    }
}

fn main() {
    // The login item's run, a version request and a start on another desktop are brief.
    let arg = std::env::args().nth(1);
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").ok();
    let cosmic = handoff::is_cosmic(desktop.as_deref());
    let brief = matches!(arg.as_deref(), Some("--version" | login::ARG)) || !cosmic;
    let start = if brief {
        cosmic_ext_log::start_quietly
    } else {
        cosmic_ext_log::start
    };
    start("cosmic-ext-alerts", env!("CARGO_PKG_VERSION"));
    if arg.as_deref() == Some("--version") {
        answer!("cosmic-ext-alerts {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let config_home = home_dir("XDG_CONFIG_HOME", ".config");
    if arg.as_deref() == Some(login::ARG) {
        login::at_login(&config_home);
        return;
    }
    // Only COSMIC: elsewhere EDS's own notifier alerts, and the service touches nothing.
    if !cosmic {
        info!("not-cosmic", "Not a COSMIC session: exiting");
        return;
    }
    fl::init();
    // A start by an app or the bus runs whatever the login item says; this only gives the item its new name.
    let _ = login::carry(&config_home);
    let (call_tx, call_rx) = channel();
    let bus = match Bus::session(call_tx) {
        Ok(b) => b,
        Err(e) => {
            error!("bus-failed", "No session bus: {}", error_code(&e));
            std::process::exit(1);
        }
    };
    let (tx, events) = channel();
    let forward = tx.clone();
    std::thread::spawn(move || {
        for c in call_rx {
            if forward.send(Event::Call(c)).is_err() {
                return;
            }
        }
    });
    match bus.claim() {
        Ok(true) => {}
        Ok(false) => {
            debug!("already-running", "another copy is running");
            return;
        }
        Err(e) => {
            error!(
                "name-failed",
                "The service name cannot be taken: {}",
                error_code(&e)
            );
            std::process::exit(1);
        }
    }
    let (bus_tx, bus_rx) = channel();
    if let Err(e) = bus.listen(bus_tx) {
        error!(
            "bus-failed",
            "The bus cannot be listened to: {}",
            error_code(&e)
        );
        std::process::exit(1);
    }
    let forward = tx.clone();
    std::thread::spawn(move || {
        for s in bus_rx {
            if forward.send(Event::Bus(s)).is_err() {
                return;
            }
        }
    });
    watch_accounts(tx.clone());
    let data_home = home_dir("XDG_DATA_HOME", ".local/share");
    let extras_path = kept_watch::extras_path(&data_home);
    let forward = tx.clone();
    if let Err(e) = kept_watch::watch_file(extras_path.clone(), move || {
        let _ = forward.send(Event::KeptFile);
    }) {
        warning!(
            "watch-failed",
            "Changes to the reminder times kept here are not watched: {:?}",
            e.kind()
        );
    }
    let forward = tx.clone();
    let replies: kept_watch::Replies = std::sync::Arc::new(move |r| {
        let _ = forward.send(Event::Kept(r));
    });
    let (eds_tx, eds_rx) = channel();
    let eds = eds::start(eds_tx);
    std::thread::spawn(move || {
        for r in eds_rx {
            if tx.send(Event::Eds(r)).is_err() {
                return;
            }
        }
    });
    let state_home = home_dir("XDG_STATE_HOME", ".local/state");
    let mut control = Control {
        sync: SyncExtras::new(extras_path.clone()),
        kept: kept_watch::Watch::new(extras_path, &state_home),
        replies,
        sign_ins: SignIns::load(&state_home),
        daemon: bus.owner(NOTIFICATIONS),
        ean: bus.owner(EAN_NAME),
        bus,
        eds,
        cards: Cards::default(),
        pending: Vec::new(),
        ean_stopped: false,
        override_failed: Spell::default(),
        alerting: Alerting::Off,
        paths: Paths::new(&config_home, &state_home),
        settings: Settings::load(&config_home, &clock::locale_from_env()),
        config_home,
    };
    debug!(
        "ready",
        "ready (notification daemon present={})",
        control.daemon.is_some()
    );
    control.evaluate();
    control.run(events);
    debug!("stopped", "stopped");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_due_happens_on_time_without_any_event() {
        let (tx, rx) = channel::<()>();
        let start = Instant::now();
        let due = std::cell::Cell::new(Some(start + Duration::from_millis(100)));
        let sender = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(5));
            drop(tx);
        });
        let mut done = Vec::new();
        run_loop(
            &rx,
            Duration::from_secs(30),
            |_| true,
            || {},
            || due.get(),
            || {
                due.set(None);
                done.push(start.elapsed());
            },
        );
        sender.join().unwrap();
        assert_eq!(done.len(), 1);
        assert!(done[0] >= Duration::from_millis(100) && done[0] < Duration::from_secs(4));
    }
}
