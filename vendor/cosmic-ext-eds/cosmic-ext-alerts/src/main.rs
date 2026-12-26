//! cosmic-ext-alerts: the one notifier for calendar and task alarms on COSMIC. See docs/ALERTS.md.

#![cfg_attr(not(test), warn(clippy::print_stderr, clippy::print_stdout))]

#[macro_use]
mod say;
mod bus;
mod cards;
mod eds;
mod ffi;
mod handoff;
mod kept;
mod kept_watch;
mod lookup;
mod reminder;
mod settings;
mod signin;

use eds::Alerting;
use eds_calendar::{clock, health};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use bus::{Bus, Call, NOTIFICATIONS, Signal, error_code};
use cards::{Cards, Clock, Effect, Spec};
use handoff::{EAN_NAME, Paths, decide};
use reminder::Identity;
use settings::Settings;
use signin::SignIns;

/// How often settings and the autostart override are read again.
const RECHECK: Duration = Duration::from_secs(30);
/// Cards waiting for a notification daemon, at most.
const MAX_PENDING: usize = 64;

/// One timestamped log line on stderr (the journal under systemd). Never titles or names.
pub fn log(msg: &str) {
    say!("{} cosmic-ext-alerts: {msg}", eds_calendar::clock());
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
    alerting: Alerting,
    config_home: PathBuf,
    paths: Paths,
    settings: Settings,
    sign_ins: SignIns,
    kept: kept_watch::Watch,
    replies: kept_watch::Replies,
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
        if let Err(e) = self.paths.apply(&plan) {
            log(&format!("autostart override: {:?}", e.kind()));
        }
        if plan.write_override {
            log("autostart override written");
        }
        if plan.remove_override {
            log("autostart override removed");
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
                    log(&format!("stopped evolution-alarm-notify (pid {pid})"));
                }
                Err(e) => log(&format!("evolution-alarm-notify not stopped: {e}")),
            }
        }
        if next != self.alerting {
            self.alerting = next;
            self.eds.send(eds::Command::Enable(next));
            self.kept.enable(next == Alerting::On, &self.replies);
            log(&format!(
                "alerting={next:?} (override {:?}, eds notifier running={})",
                found,
                self.ean.is_some()
            ));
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
                log(&format!(
                    "card {id} posted for {} reminder(s){}",
                    spec.members.len(),
                    if replaces != 0 { ", replacing" } else { "" }
                ));
            }
            Err(e) => {
                log(&format!("card not posted: {}", error_code(&e)));
                self.wait(spec);
            }
        }
    }

    fn wait(&mut self, spec: Spec) {
        if self.pending.len() >= MAX_PENDING {
            log("card dropped: too many waiting for a notification daemon");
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
                log(&format!(
                    "notification daemon owner changed (present={})",
                    owner.is_some()
                ));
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
            Event::Kept(reply) => self.kept.reply(reply),
            Event::KeptFile => self.kept.changed(),
            Event::Call(call) => {
                let named =
                    |list: &str, uid: &str| call.tasks.iter().any(|(l, u)| l == list && u == uid);
                // None are held here while this service is not the one alerting.
                let kept = match call.until {
                    _ if self.alerting == Alerting::Off => 0,
                    Some(until) => self.kept.book.snooze(named, until),
                    None => self.kept.book.dismiss(named),
                };
                self.kept.save();
                let which = eds::Which::Tasks(call.tasks);
                let reply = Some(eds::Asker {
                    reply: call.reply,
                    elsewhere: kept,
                    answer_by: call.answer_by,
                });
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
        asker: Option<eds::Asker>,
    ) {
        let here = |list: &str, uid: &str| !matched.contains(&(list.to_string(), uid.to_string()));
        let mut n = 0;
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
                let forgotten = self.kept.book.forget_shown(|id| which.holds(id));
                n = forgotten.iter().filter(|(l, u)| here(l, u)).count() as u32;
                self.kept.save();
            }
        }
        if let Some(a) = asker {
            let _ = a.reply.try_send(Some(n + a.elsewhere));
        }
    }

    /// When `on_due` is next to be called.
    fn next_due(&self) -> Option<Instant> {
        [self.sign_ins.next(), self.kept.due()]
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
    }

    /// Posts the cards of the sign-outs that have lasted.
    fn sign_ins_due(&mut self) {
        let (cards, saved) = self.sign_ins.due(Instant::now());
        if let Err(e) = saved {
            log(&format!("signed-out list not saved: {:?}", e.kind()));
        }
        for spec in cards {
            log("an account is signed out");
            self.post(spec);
        }
    }

    fn run(&mut self, events: Receiver<Event>) {
        let this = std::cell::RefCell::new(self);
        run_loop(
            &events,
            RECHECK,
            |e| this.borrow_mut().handle(e),
            || {
                let mut me = this.borrow_mut();
                me.evaluate();
                me.kept.recheck();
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
        log: std::sync::Arc::new(|l| say!("{l}")),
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
            log(&format!("opened {program}"));
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(e) => log(&format!("could not open {program}: {:?}", e.kind())),
    }
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        answer!("cosmic-ext-alerts {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    // Only COSMIC: elsewhere EDS's own notifier alerts, and the service touches nothing.
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").ok();
    if !handoff::is_cosmic(desktop.as_deref()) {
        log("not a COSMIC session: exiting");
        return;
    }
    let (call_tx, call_rx) = channel();
    let bus = match Bus::session(call_tx) {
        Ok(b) => b,
        Err(e) => {
            log(&format!("no session bus: {}", error_code(&e)));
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
            log("another copy is running");
            return;
        }
        Err(e) => {
            log(&format!("cannot take the service name: {}", error_code(&e)));
            std::process::exit(1);
        }
    }
    let (bus_tx, bus_rx) = channel();
    if let Err(e) = bus.listen(bus_tx) {
        log(&format!("cannot listen on the bus: {}", error_code(&e)));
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
        log(&format!("kept fields not watched: {:?}", e.kind()));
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
    let config_home = home_dir("XDG_CONFIG_HOME", ".config");
    let state_home = home_dir("XDG_STATE_HOME", ".local/state");
    let mut control = Control {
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
        alerting: Alerting::Off,
        paths: Paths::new(&config_home, &state_home),
        settings: Settings::load(&config_home, &clock::locale_from_env()),
        config_home,
    };
    log(&format!(
        "started (notification daemon present={})",
        control.daemon.is_some()
    ));
    control.evaluate();
    control.run(events);
    log("stopped");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_recheck_runs_on_time_while_events_keep_arriving() {
        let (tx, rx) = channel();
        let sender = std::thread::spawn(move || {
            for _ in 0..40 {
                tx.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        let (mut events, mut rechecks) = (0, 0);
        run_loop(
            &rx,
            Duration::from_millis(100),
            |_| {
                events += 1;
                true
            },
            || rechecks += 1,
            || None,
            || {},
        );
        sender.join().unwrap();
        assert_eq!(events, 40);
        // About 400 ms of events: three or four rechecks, where a timer that restarts on every event gives none.
        assert!((3..=4).contains(&rechecks), "{rechecks}");
    }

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
