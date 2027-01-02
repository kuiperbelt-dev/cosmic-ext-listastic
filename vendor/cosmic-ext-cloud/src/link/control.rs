//! The threads behind a [`super::Link`]. The control thread holds the state and the timing and
//! never blocks. The job runs on a worker thread, and sign-ins are written on a third, so that
//! Disconnect does not wait for a run that hangs.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use cosmic_ext_log::{debug, info, warning};

use super::memo::{Memo, Pause};
use super::run::{self, Held};
use super::{DRIVE_SCOPE, Event, Job, Once, Secret, Setup, State, Why, keys, unsafe_address};
use crate::app::{Account, Service};
use crate::remote;
use crate::secret::Stored;
use crate::signin::{self, SignIn};
use crate::webdav;

/// How long the browser has to come back.
const SIGN_IN_LIMIT: Duration = Duration::from_secs(5 * 60);
/// The focus comes back after every menu and browser visit; a run this recent serves.
const FOCUS_GAP: Duration = Duration::from_secs(10);

pub(super) enum Msg {
    Adopt(Account),
    Connect(Service),
    ConnectServer(String, String, Secret),
    Cancel,
    Disconnect,
    SyncNow,
    Changed,
    Focused,
    Close(Option<Sender<()>>),
    /// The browser or the server answered the try with this number.
    SignedIn(u64, Result<(Account, Secret), Why>),
    /// The sign-in of that try is in the keyring, or is not.
    Stored(u64, Account, bool),
    /// Whether a sign-in is stored for an account to adopt, when the keyring said.
    Found(u64, Account, Option<bool>),
    /// A run of this generation ended.
    Ran(u64, Account, Once),
    /// A keyring removal or a [`Job::forget`] ended.
    Written,
}

enum Work {
    /// With `true`, a locked keyring asks to be unlocked.
    Find(u64, Account, bool),
    /// With `true`, a locked keyring asks to be unlocked, also when it did before.
    Run(u64, Account, bool),
    Forget,
}

enum Write {
    Store(u64, Account, Secret),
    Remove(Account),
    /// Tries the removals still owed, without asking to unlock.
    Owed,
}

type Tell = Box<dyn Fn(Event) + Send>;

struct Control {
    setup: Setup,
    tell: Tell,
    me: Sender<Msg>,
    work: Sender<Work>,
    write: Sender<Write>,
    account: Option<Account>,
    /// An account to adopt, while the keyring has not said whether it has a sign-in.
    adopting: Option<Account>,
    /// Goes up with each Disconnect and new sign-in: what older runs report is ignored.
    generation: Arc<AtomicU64>,
    /// The number of the last sign-in try.
    tries: u64,
    /// The wait for the browser or the server, to end it.
    waiting: Option<Arc<AtomicBool>>,
    signing_in: bool,
    /// The account whose sign-in is being written to the keyring.
    storing: Option<Account>,
    /// The state outside a sign-in and a run.
    resting: State,
    /// The generation of the run that was last started and has not ended.
    running: Option<u64>,
    now: bool,
    /// The person asked for a run: it may ask to unlock the keyring.
    unlock: bool,
    changed: Option<Instant>,
    ended: Option<Instant>,
    /// Work and writes that have not ended.
    pending: usize,
    closing: bool,
    closed: Option<Sender<()>>,
}

pub(super) fn start(
    setup: Setup,
    account: Option<Account>,
    job: Box<dyn Job>,
    tell: Tell,
    me: Sender<Msg>,
    from: Receiver<Msg>,
) {
    let generation = Arc::new(AtomicU64::new(0));
    let (work, works) = mpsc::channel();
    let (write, writes) = mpsc::channel();
    let worker = (setup.clone(), generation.clone(), me.clone());
    thread::spawn(move || work_on(&worker.0, job, &worker.1, &works, &worker.2));
    let writer = (setup.clone(), me.clone());
    thread::spawn(move || write_on(&writer.0, &writes, &writer.1));
    let control = Control {
        setup,
        tell,
        me,
        work,
        write,
        account,
        adopting: None,
        generation,
        tries: 0,
        waiting: None,
        signing_in: false,
        storing: None,
        resting: State::Off,
        running: None,
        now: true,
        unlock: false,
        changed: None,
        ended: None,
        pending: 0,
        closing: false,
        closed: None,
    };
    thread::spawn(move || control.serve(&from));
}

fn work_on(
    setup: &Setup,
    mut job: Box<dyn Job>,
    generation: &AtomicU64,
    works: &Receiver<Work>,
    done: &Sender<Msg>,
) {
    let mut held: Option<Held> = None;
    let mut ask = true;
    run::forget_owed(setup, job.as_mut());
    while let Ok(work) = works.recv() {
        let msg = match work {
            Work::Find(of, account, unlock) => {
                let found = match run::load(setup, &account, unlock) {
                    Ok(Stored::Password(_)) => Some(true),
                    Ok(Stored::Missing) => Some(false),
                    Ok(Stored::Locked) | Err(_) => None,
                };
                Msg::Found(of, account, found)
            }
            Work::Run(of, account, unlock) => {
                ask |= unlock;
                let stale = || generation.load(Ordering::SeqCst) != of;
                let ran = if stale() {
                    Once::NotConnected
                } else {
                    run::run(setup, &account, job.as_mut(), &mut held, &mut ask)
                };
                Msg::Ran(of, account, ran)
            }
            Work::Forget => {
                held = None;
                run::forget_owed(setup, job.as_mut());
                Msg::Written
            }
        };
        // The window may be gone; the work that is queued is still done.
        let _ = done.send(msg);
    }
}

fn write_on(setup: &Setup, writes: &Receiver<Write>, done: &Sender<Msg>) {
    while let Ok(write) = writes.recv() {
        let msg = match write {
            Write::Store(try_, account, secret) => {
                let _one = keys::writes();
                let stored = setup.keys.store(
                    setup.app.keyring[0],
                    &account.id(),
                    &run::label(setup, &account),
                    &secret.0,
                );
                if let Err(e) = &stored {
                    warning!("sign-in-failed", "The sign-in could not be stored");
                    debug!("sign-in-failed", "{e}");
                }
                Msg::Stored(try_, account, stored.is_ok())
            }
            Write::Remove(account) => {
                run::remove(setup, &account.id());
                Msg::Written
            }
            Write::Owed => {
                run::remove_owed(setup);
                Msg::Written
            }
        };
        let _ = done.send(msg);
    }
}

/// A sign-in refused or given up, as the log and the window hear of it.
fn why_of(e: &signin::Error) -> Why {
    match e {
        signin::Error::NotAvailable => Why::Unavailable,
        signin::Error::TimedOut => Why::TimedOut,
        signin::Error::Denied => Why::Denied,
        signin::Error::Offline(_) => Why::Offline,
        _ => Why::Other,
    }
}

fn why_server(e: &remote::Error) -> Why {
    match e {
        remote::Error::Auth => Why::Password,
        remote::Error::Offline(why) if why.contains("invalid peer certificate") => Why::Certificate,
        remote::Error::Offline(_) => Why::Offline,
        remote::Error::NotFound => Why::NotFound,
        _ => Why::Other,
    }
}

impl Control {
    fn serve(mut self, from: &Receiver<Msg>) {
        self.started();
        loop {
            if self.closing && self.pending == 0 {
                if let Some(done) = self.closed.take() {
                    let _ = done.send(());
                }
                return;
            }
            let msg = match self.due() {
                Some(at) => match from.recv_timeout(at.saturating_duration_since(Instant::now())) {
                    Ok(msg) => msg,
                    Err(RecvTimeoutError::Timeout) => {
                        // A run without a window may have been refused since the wait began.
                        let paused = self
                            .account
                            .as_ref()
                            .is_some_and(|a| self.pause(a) != Pause::None);
                        if self.now || !paused {
                            self.go();
                        }
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                },
                None => match from.recv() {
                    Ok(msg) => msg,
                    Err(_) => return,
                },
            };
            self.take(msg);
        }
    }

    fn started(&mut self) {
        self.pay();
        let Some(account) = &self.account else {
            self.now = false;
            self.say(State::Off);
            return;
        };
        if self.pause(account) != Pause::None {
            self.now = false;
            self.resting = State::SignedOut;
            self.say(State::SignedOut);
        }
    }

    /// Removes a sign-in, owed until the keyring says it is gone: the window may close first.
    fn remove(&mut self, account: Account) {
        Memo::update(&self.setup.memo, |m| m.owe(&account.id()));
        self.write(Write::Remove(account));
    }

    fn pay(&mut self) {
        if !Memo::load(&self.setup.memo).owed.is_empty() {
            self.write(Write::Owed);
        }
    }

    fn say(&self, state: State) {
        (self.tell)(Event::State(state));
    }

    /// Tells the resting state, or that a sign-in is still waited for.
    fn say_resting(&self) {
        self.say(if self.signing_in {
            State::SigningIn
        } else {
            self.resting.clone()
        });
    }

    fn pause(&self, account: &Account) -> Pause {
        Memo::load(&self.setup.memo).pause(&account.id(), (self.setup.now)())
    }

    fn current(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    /// When the next run, or the next look for a sign-in to adopt, is to start.
    fn due(&self) -> Option<Instant> {
        if self.closing || self.signing_in || self.running == Some(self.current()) {
            return None;
        }
        let pace = self.setup.app.pace;
        let Some(account) = &self.account else {
            return self
                .adopting
                .as_ref()
                .map(|_| self.ended.map_or_else(Instant::now, |at| at + pace.every));
        };
        if self.now {
            return Some(Instant::now());
        }
        match self.pause(account) {
            Pause::Stopped => None,
            Pause::For(left) => Some(Instant::now() + left),
            Pause::None => {
                let every = self.ended.map_or_else(Instant::now, |at| at + pace.every);
                Some(self.changed.map_or(every, |at| every.min(at)))
            }
        }
    }

    fn work(&mut self, work: Work) {
        if self.work.send(work).is_ok() {
            self.pending += 1;
        }
    }

    fn write(&mut self, write: Write) {
        if self.write.send(write).is_ok() {
            self.pending += 1;
        }
    }

    /// Starts what [`Control::due`] said.
    fn go(&mut self) {
        let of = self.current();
        let unlock = std::mem::take(&mut self.unlock);
        if let Some(account) = self.account.clone() {
            (self.now, self.changed) = (false, None);
            self.running = Some(of);
            self.say(State::Syncing);
            self.work(Work::Run(of, account, unlock));
        } else if let Some(account) = self.adopting.clone() {
            (self.now, self.running) = (false, Some(of));
            self.work(Work::Find(of, account, unlock));
        }
    }

    /// Ends the wait for a sign-in, when there is one.
    fn stop_waiting(&mut self) -> bool {
        let Some(cancel) = self.waiting.take() else {
            return false;
        };
        cancel.store(true, Ordering::SeqCst);
        self.tries += 1;
        self.signing_in = false;
        true
    }

    fn take(&mut self, msg: Msg) {
        match msg {
            Msg::Close(done) => {
                self.stop_waiting();
                self.closing = true;
                if done.is_some() {
                    self.closed = done;
                }
            }
            Msg::Written => self.pending -= 1,
            Msg::Stored(try_, account, stored) => {
                self.pending -= 1;
                self.stored(try_, account, stored);
            }
            Msg::Found(of, account, found) => {
                self.pending -= 1;
                self.found(of, account, found);
            }
            Msg::Ran(of, account, ran) => {
                self.pending -= 1;
                self.ran(of, &account, &ran);
            }
            _ if self.closing => {}
            Msg::Adopt(account) => {
                let owed = Memo::load(&self.setup.memo).owes(&account.id());
                if self.account.is_none() && !owed {
                    self.adopting = Some(account);
                    self.ended = None;
                }
            }
            Msg::Connect(service) => self.sign_in(service),
            Msg::ConnectServer(url, user, password) => self.sign_in_server(url, user, password),
            Msg::Cancel => {
                if self.stop_waiting() {
                    self.say_resting();
                }
            }
            Msg::SignedIn(try_, answer) => self.signed_in(try_, answer),
            Msg::Disconnect => self.disconnect(),
            Msg::SyncNow => {
                Memo::update(&self.setup.memo, Memo::end_pause);
                (self.now, self.unlock) = (true, true);
                if self.adopting.is_some() {
                    self.ended = None;
                }
            }
            Msg::Changed => self.changed = Some(Instant::now() + self.setup.app.pace.after_change),
            Msg::Focused => {
                let lately = self.ended.is_some_and(|at| at.elapsed() < FOCUS_GAP);
                let paused = self
                    .account
                    .as_ref()
                    .is_some_and(|a| self.pause(a) != Pause::None);
                // A run that is going may be refused, so it is not to be followed at once.
                let idle = self.running.is_none();
                // The keyring may have been unlocked while the window was away.
                let locked = self.resting == State::NoKeyring;
                if locked {
                    self.pay();
                }
                let due = self.setup.app.pace.on_focus && !lately;
                if idle && (locked || due) && !paused {
                    self.now = true;
                    if self.adopting.is_some() {
                        self.ended = None;
                    }
                }
            }
        }
    }

    fn begin_wait(&mut self) -> (u64, Arc<AtomicBool>) {
        self.tries += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.waiting = Some(cancel.clone());
        self.signing_in = true;
        self.say(State::SigningIn);
        (self.tries, cancel)
    }

    fn refused(&mut self, why: Why) {
        warning!("sign-in-failed", "The sign-in ended: {why:?}");
        self.signing_in = false;
        (self.tell)(Event::Refused(why));
        self.say_resting();
    }

    fn sign_in(&mut self, service: Service) {
        if self.signing_in {
            return;
        }
        let Some((config, _)) = self
            .setup
            .google
            .as_ref()
            .filter(|_| service == Service::GoogleDrive)
        else {
            return self.refused(Why::Unavailable);
        };
        let signin = match SignIn::start(config, DRIVE_SCOPE) {
            Ok(signin) => signin,
            Err(e) => return self.refused(why_of(&e)),
        };
        let url = signin.url();
        let (try_, cancel) = self.begin_wait();
        (self.tell)(Event::OpenUrl(url));
        let (page, me) = (self.setup.page.clone(), self.me.clone());
        thread::spawn(move || {
            let answer = signin
                .wait(&page, SIGN_IN_LIMIT, &cancel)
                .map(|session| {
                    let account = Account {
                        service,
                        url: String::new(),
                        user: String::new(),
                    };
                    (account, Secret(session.refresh_token().to_string()))
                })
                .map_err(|e| why_of(&e));
            let _ = me.send(Msg::SignedIn(try_, answer));
        });
    }

    fn sign_in_server(&mut self, url: String, user: String, password: Secret) {
        if self.signing_in {
            return;
        }
        let url = webdav::with_scheme(&url);
        if unsafe_address(&url) {
            return self.refused(Why::Address);
        }
        let (try_, _) = self.begin_wait();
        let (app, me) = (self.setup.app, self.me.clone());
        thread::spawn(move || {
            let answer = webdav::connect(app, &url, &user, &password.0)
                .map(|url| {
                    let account = Account {
                        service: Service::WebDav,
                        url,
                        user,
                    };
                    (account, password)
                })
                .map_err(|e| why_server(&e));
            let _ = me.send(Msg::SignedIn(try_, answer));
        });
    }

    fn signed_in(&mut self, try_: u64, answer: Result<(Account, Secret), Why>) {
        if try_ != self.tries {
            return;
        }
        // From here the sign-in is done, and Cancel has nothing to end.
        self.waiting = None;
        match answer {
            Ok((account, secret)) => {
                self.storing = Some(account.clone());
                self.write(Write::Store(try_, account, secret));
            }
            Err(why) => self.refused(why),
        }
    }

    fn stored(&mut self, try_: u64, account: Account, stored: bool) {
        // A Disconnect since then has queued the removal behind this write.
        if try_ != self.tries {
            return;
        }
        self.storing = None;
        if !stored {
            return self.refused(Why::Keyring);
        }
        Memo::update(&self.setup.memo, |m| m.paid(&account.id()));
        info!("signed-in", "Signed in");
        self.generation.fetch_add(1, Ordering::SeqCst);
        Memo::update(&self.setup.memo, Memo::end_pause);
        if let Some(old) = self.account.take().filter(|old| old.id() != account.id()) {
            Memo::update(&self.setup.memo, |m| m.forget = true);
            self.work(Work::Forget);
            self.remove(old);
        }
        self.signing_in = false;
        self.adopting = None;
        self.account = Some(account.clone());
        (self.tell)(Event::Account(Some(account)));
        self.now = true;
        // Nothing else follows SigningIn when no run can start.
        if self.closing {
            self.say(self.resting.clone());
        }
    }

    fn disconnect(&mut self) {
        self.stop_waiting();
        self.tries += 1;
        self.signing_in = false;
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.adopting = None;
        // A sign-in that is being written goes too.
        if let Some(new) = self.storing.take()
            && self.account.as_ref().is_none_or(|a| a.id() != new.id())
        {
            self.remove(new);
        }
        (self.now, self.changed, self.ended) = (false, None, None);
        if let Some(account) = self.account.take() {
            Memo::update(&self.setup.memo, |m| {
                m.end_pause();
                m.said.clear();
                m.forget = true;
            });
            self.remove(account);
            self.work(Work::Forget);
        }
        self.resting = State::Off;
        (self.tell)(Event::Account(None));
        self.say(State::Off);
    }

    fn found(&mut self, of: u64, account: Account, found: Option<bool>) {
        if self.running == Some(of) {
            self.running = None;
        }
        if of != self.current() || self.account.is_some() || self.adopting.is_none() {
            return;
        }
        self.ended = Some(Instant::now());
        match found {
            Some(true) => {
                self.resting = State::Off;
                self.adopting = None;
                self.account = Some(account.clone());
                self.now = self.pause(&account) == Pause::None;
                (self.tell)(Event::Account(Some(account)));
            }
            Some(false) => {
                self.adopting = None;
                if self.resting == State::NoKeyring {
                    self.resting = State::Off;
                    self.say_resting();
                }
            }
            None => {
                self.resting = State::NoKeyring;
                self.say_resting();
            }
        }
    }

    fn ran(&mut self, of: u64, account: &Account, ran: &Once) {
        if self.running == Some(of) {
            self.running = None;
        }
        if of != self.current() {
            return;
        }
        self.ended = Some(Instant::now());
        run::note(&self.setup, account, ran, false);
        self.resting = run::state_of(&self.setup, ran);
        self.say_resting();
    }
}
