//! Starts `cosmic-ext-listastic --sync-extras`, which exchanges the kept fields with the person's Google
//! Drive once and ends, for the times when no window of Listastic is there to do it. It does not look for one:
//! each exchange holds a lock, so a run beside an open window waits its turn. Only when this computer is
//! connected, which the state file beside the extras says. One run at a time.

use std::io::ErrorKind;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::Spell;
use crate::cards::LISTASTIC_BIN;
use cosmic_ext_log::warning;
use eds_calendar::alerts::EXCHANGE_STATE;

/// The wait after a change, so that the changes made together are one run.
const SETTLE: Duration = Duration::from_secs(5);
/// A run is made at least this often, for what was changed on other computers.
const EVERY: Duration = Duration::from_secs(10 * 60);
/// The run after the service starts waits this long, for the network and EDS to be there after a login.
const FIRST: Duration = Duration::from_secs(60);
/// A run still going after this is ended. It is longer than the program waits for EDS to answer.
const LIMIT: Duration = Duration::from_secs(4 * 60);
/// How often a run is looked at.
const POLL: Duration = Duration::from_secs(1);
/// A shorter stop of the computer is not taken for sleep.
const SLEPT: Duration = Duration::from_secs(2);

pub struct SyncExtras {
    extras: PathBuf,
    /// No run is made before this.
    first: Instant,
    /// When the next run starts, once none is going.
    due: Option<Instant>,
    /// The run that is going, and when it started.
    child: Option<(Child, Instant)>,
    /// When it is next looked at.
    look: Instant,
    /// When the last run started.
    last: Instant,
    /// What the extras held then.
    seen: Option<Vec<u8>>,
    /// How long the computer had slept at the last recheck.
    slept: Duration,
    failed: Spell,
}

impl SyncExtras {
    pub fn new(extras: PathBuf) -> SyncExtras {
        let first = Instant::now() + FIRST;
        SyncExtras {
            extras,
            first,
            due: Some(first),
            child: None,
            look: Instant::now(),
            last: Instant::now(),
            seen: None,
            slept: slept(),
            failed: Spell::default(),
        }
    }

    fn connected(&self) -> bool {
        self.extras.with_file_name(EXCHANGE_STATE).exists()
    }

    /// Something a run would take up has happened.
    pub fn soon(&mut self) {
        if self.connected() {
            self.due = Some((Instant::now() + SETTLE).max(self.first));
        }
    }

    /// The extras were written. A run writes them too, so only other content than the last run started with
    /// is a reason for one more.
    pub fn file_changed(&mut self) {
        if std::fs::read(&self.extras).ok() != self.seen {
            self.soon();
        }
    }

    /// The periodic check: has the computer slept, or is it time again?
    pub fn recheck(&mut self) {
        let slept = slept();
        if slept > self.slept + SLEPT {
            self.soon();
        } else if self.due.is_none() && self.last.elapsed() >= EVERY {
            self.due = Some(Instant::now());
        }
        self.slept = slept;
    }

    /// The moment `tick` is next to be called.
    pub fn due(&self) -> Option<Instant> {
        match self.child {
            Some(_) => Some(self.look),
            None => self.due,
        }
    }

    /// Looks after the run that is going, and starts the one that is due.
    pub fn tick(&mut self) {
        let now = Instant::now();
        if let Some((child, started)) = &mut self.child {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => {
                    self.failed.ends();
                }
                Ok(Some(status)) => {
                    if self.failed.begins() {
                        warning!("sync-failed", "Listastic's exchange failed: {status}");
                    }
                }
                _ if started.elapsed() >= LIMIT => {
                    let _ = child.kill();
                    let _ = child.wait();
                    if self.failed.begins() {
                        warning!(
                            "sync-hung",
                            "Listastic's exchange did not end and was stopped"
                        );
                    }
                }
                _ => {
                    self.look = now + POLL;
                    return;
                }
            }
            self.child = None;
        }
        if self.due.is_some_and(|due| due <= now) {
            self.due = None;
            self.start();
        }
    }

    fn start(&mut self) {
        if !self.connected() {
            return;
        }
        self.last = Instant::now();
        self.seen = std::fs::read(&self.extras).ok();
        let run = Command::new(LISTASTIC_BIN)
            .arg("--sync-extras")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn();
        match run {
            Ok(child) => {
                self.child = Some((child, self.last));
                self.look = self.last + POLL;
            }
            // The app is not installed.
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => {
                if self.failed.begins() {
                    warning!(
                        "sync-failed",
                        "Listastic's exchange could not be started: {:?}",
                        e.kind()
                    );
                }
            }
        }
    }
}

/// How long the computer has slept since it started: the boot clock runs on through sleep, the other stops.
fn slept() -> Duration {
    let read = |clock| {
        let mut t = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: writes into the struct given.
        unsafe { libc::clock_gettime(clock, &mut t) };
        Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
    };
    read(libc::CLOCK_BOOTTIME).saturating_sub(read(libc::CLOCK_MONOTONIC))
}
