//! The thread that owns the task store. The window never calls the store: it changes its own copy of the
//! lists at once and sends the write here. A write that fails comes back with a snapshot of what the store
//! really holds, and the window puts that on screen in place of its guess.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use cosmic::iced::Subscription;
use cosmic::iced::futures::stream;
use reminders_core::migrate::Moved;
use reminders_core::store::{CHANGED, GONE, Result, StoreError};
use reminders_core::{ListId, Renamed, Task, TaskList, TaskStore};

use crate::app::Message;

/// What the window shows: every list and every reminder.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub lists: Vec<TaskList>,
    pub tasks: Vec<Task>,
    /// The lists whose reminders could not be read.
    pub unread: Vec<ListId>,
    /// The lists not read yet, see [`TaskStore::stale`].
    pub stale: Vec<ListId>,
    /// The account UID of each list of an online account.
    pub accounts: HashMap<ListId, String>,
    /// The tasks a server stored under a UID of its own.
    pub renamed: Vec<Renamed>,
}

impl Snapshot {
    pub fn of(store: &dyn TaskStore) -> Snapshot {
        Snapshot {
            lists: store.lists(),
            tasks: store.all_tasks(),
            unread: store.unread(),
            stale: store.stale(),
            accounts: store.accounts().into_iter().collect(),
            renamed: store.renamed(),
        }
    }
}

/// Which window action a write belongs to, so its answer is handled the right way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Save,
    Delete,
    Undo,
    ListCreate,
    ListEdit,
    ListDelete,
    ListUndo,
    Move,
    Reload,
    Migrate,
    Other,
}

/// What a write hands back besides success.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Output {
    Nothing,
    List(ListId),
    Moved(Moved),
    /// The store was opened; `eds` when it is Evolution Data Server.
    Opened {
        eds: bool,
    },
}

#[derive(Clone, Debug)]
pub struct Done {
    pub what: What,
    pub result: std::result::Result<Output, String>,
    /// The store's state, sent when the worker has nothing else queued and the window's copy may be wrong:
    /// after a failure or a request to reload.
    pub snapshot: Option<Snapshot>,
    /// The number of the job, counted from 1.
    pub job: usize,
}

type Run = Box<dyn FnOnce(&mut dyn TaskStore) -> Result<Output> + Send>;

struct Job {
    what: What,
    /// Send a snapshot when the queue is empty, even when the job succeeded.
    reload: bool,
    run: Run,
}

pub struct Worker {
    tx: mpsc::Sender<Job>,
    queued: Arc<AtomicUsize>,
    /// How many jobs were ever sent.
    sent: AtomicUsize,
    /// The number of the last reload sent.
    reload: AtomicUsize,
}

/// The channel the worker's answers arrive on; taken by the subscription when it starts.
static ANSWERS: Mutex<Option<async_channel::Receiver<Done>>> = Mutex::new(None);

impl Worker {
    /// Starts the thread; its answers arrive on the returned channel.
    pub fn start(store: Box<dyn TaskStore + Send>) -> (Worker, async_channel::Receiver<Done>) {
        Worker::spawn(move || (store, None), 0)
    }

    /// Like `start`, but the store is opened by `open` on the thread, which also says whether it is Evolution
    /// Data Server. The first answer is [`Output::Opened`] with a snapshot; writes sent before it run after.
    pub fn opening(
        open: impl FnOnce() -> (Box<dyn TaskStore + Send>, bool) + Send + 'static,
    ) -> (Worker, async_channel::Receiver<Done>) {
        Worker::spawn(
            move || {
                let (store, eds) = open();
                (store, Some(eds))
            },
            1,
        )
    }

    /// `opening` is 1 when the open counts as a job, so that [`Worker::is_last`] holds for its answer only when
    /// nothing was sent since. It is not counted in [`Worker::queued`]: there is nothing of it to drain.
    fn spawn(
        open: impl FnOnce() -> (Box<dyn TaskStore + Send>, Option<bool>) + Send + 'static,
        opening: usize,
    ) -> (Worker, async_channel::Receiver<Done>) {
        let (tx, rx) = mpsc::channel::<Job>();
        let (out, answers) = async_channel::unbounded::<Done>();
        let queued = Arc::new(AtomicUsize::new(0));
        let q = queued.clone();
        std::thread::Builder::new()
            .name("listastic-store".into())
            .spawn(move || {
                let (mut store, eds) = open();
                let mut stale = false;
                let mut number = opening;
                if let Some(eds) = eds {
                    let _ = out.send_blocking(Done {
                        what: What::Reload,
                        result: Ok(Output::Opened { eds }),
                        snapshot: Some(Snapshot::of(store.as_ref())),
                        job: opening,
                    });
                }
                while let Ok(job) = rx.recv() {
                    number += 1;
                    let started = std::time::Instant::now();
                    let result = (job.run)(store.as_mut());
                    let slow = started.elapsed();
                    if slow > Duration::from_millis(500) {
                        crate::app::log(&format!("a store write took {} ms", slow.as_millis()));
                    }
                    stale |= job.reload || result.is_err();
                    let left = q.fetch_sub(1, Ordering::SeqCst) - 1;
                    let snapshot = (stale && left == 0).then(|| {
                        stale = false;
                        Snapshot::of(store.as_ref())
                    });
                    let result = result.map_err(|e| e.0);
                    if out
                        .send_blocking(Done {
                            what: job.what,
                            result,
                            snapshot,
                            job: number,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .expect("the store thread starts");
        let sent = AtomicUsize::new(opening);
        let reload = AtomicUsize::new(0);
        (
            Worker {
                tx,
                queued,
                sent,
                reload,
            },
            answers,
        )
    }

    /// Queues a write. Returns at once.
    pub fn submit(
        &self,
        what: What,
        run: impl FnOnce(&mut dyn TaskStore) -> Result<Output> + Send + 'static,
    ) {
        self.send(what, false, Box::new(run));
    }

    /// Asks for a snapshot of the store once everything queued before it is done.
    pub fn reload(&self) {
        self.send(What::Reload, true, Box::new(|_| Ok(Output::Nothing)));
    }

    /// Whether nothing was sent after the job this answers: only then does its snapshot hold everything the
    /// window did.
    pub fn is_last(&self, done: &Done) -> bool {
        done.job == self.sent.load(Ordering::SeqCst)
    }

    /// Asks for a snapshot in place of the old one that `done` carries, unless a reload sent after its job is
    /// already on the way: asking again for each old snapshot would never end.
    pub fn reload_after(&self, done: &Done) {
        if self.reload.load(Ordering::SeqCst) <= done.job {
            self.reload();
        }
    }

    /// How many writes are waiting or running.
    pub fn queued(&self) -> usize {
        self.queued.load(Ordering::SeqCst)
    }

    /// Waits until every queued write has run.
    pub fn drain(&self) {
        while self.queued() > 0 {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn send(&self, what: What, reload: bool, run: Run) {
        self.queued.fetch_add(1, Ordering::SeqCst);
        let number = self.sent.fetch_add(1, Ordering::SeqCst) + 1;
        if reload {
            self.reload.store(number, Ordering::SeqCst);
        }
        if self.tx.send(Job { what, reload, run }).is_err() {
            self.queued.fetch_sub(1, Ordering::SeqCst);
        }
    }

    /// Queues new tasks.
    pub fn save(&self, tasks: Vec<Task>) {
        self.submit(What::Save, move |s| each(&tasks, |t| s.save(t)));
    }

    /// Queues changes: each task, and what it was made from.
    pub fn change(&self, changes: Vec<(Task, Task)>) {
        self.submit(What::Save, move |s| {
            each(&changes, |(t, was)| s.change(t, was))
        });
    }

    /// Queues the taking back of a change: each task before it, and what it left; `None` for one it deleted.
    pub fn undo(&self, changes: Vec<(Task, Option<Task>)>) {
        self.submit(What::Undo, move |s| {
            each(&changes, |(before, left)| s.undo(before, left.as_ref()))
        });
    }

    pub fn delete(&self, tasks: Vec<Task>) {
        self.submit(What::Delete, move |s| each(&tasks, |t| s.delete(t)));
    }
}

/// Runs `write` for each of `all`. One that someone else's change is in the way of does not keep the others from being
/// written, and is reported at the end.
pub fn each<T>(all: &[T], mut write: impl FnMut(&T) -> Result<()>) -> Result<Output> {
    let mut refused = None;
    for one in all {
        match write(one) {
            Err(e) if e.0 == CHANGED || e.0 == GONE => refused = refused.or(Some(e)),
            r => r?,
        }
    }
    refused.map_or(Ok(Output::Nothing), Err)
}

/// Hands the answer channel to the subscription [`answers`].
pub fn publish(rx: async_channel::Receiver<Done>) {
    *ANSWERS.lock().unwrap_or_else(|e| e.into_inner()) = Some(rx);
}

/// One `Message::Stored` for each answer of the worker.
pub fn answers() -> Subscription<Message> {
    Subscription::run_with(6u8, |_| {
        let rx = ANSWERS.lock().unwrap_or_else(|e| e.into_inner()).take();
        stream::unfold(rx, |rx| async move {
            match rx {
                Some(r) => {
                    let done = r.recv().await.ok()?;
                    Some((Message::Stored(Box::new(done)), Some(r)))
                }
                None => std::future::pending().await,
            }
        })
    })
}

/// A store whose writes each take `delay` and may fail: for checking that the window stays usable and puts
/// back what a failed write did not store (`--slow-store`, `--fail-store`).
pub struct SlowStore {
    pub inner: Box<dyn TaskStore + Send>,
    pub delay: Duration,
    /// Every write fails after the delay.
    pub fail: bool,
}

impl SlowStore {
    fn wait(&self) -> Result<()> {
        std::thread::sleep(self.delay);
        if self.fail {
            Err(StoreError("the store refuses writes".into()))
        } else {
            Ok(())
        }
    }
}

impl TaskStore for SlowStore {
    fn accounts(&self) -> Vec<(ListId, String)> {
        self.inner.accounts()
    }

    fn reread(&self) {
        self.inner.reread()
    }

    fn renamed(&self) -> Vec<Renamed> {
        self.inner.renamed()
    }

    fn unread(&self) -> Vec<ListId> {
        self.inner.unread()
    }

    fn stale(&self) -> Vec<ListId> {
        self.inner.stale()
    }

    fn lists(&self) -> Vec<TaskList> {
        self.inner.lists()
    }
    fn tasks(&self, list: &str) -> Result<Vec<Task>> {
        self.inner.tasks(list)
    }
    fn save(&mut self, task: &Task) -> Result<()> {
        self.wait()?;
        self.inner.save(task)
    }
    fn change(&mut self, task: &Task, was: &Task) -> Result<()> {
        self.wait()?;
        self.inner.change(task, was)
    }
    fn undo(&mut self, before: &Task, left: Option<&Task>) -> Result<()> {
        self.wait()?;
        self.inner.undo(before, left)
    }
    fn delete(&mut self, task: &Task) -> Result<()> {
        self.wait()?;
        self.inner.delete(task)
    }
    fn create_list(&mut self, name: &str, color: Option<&str>) -> Result<ListId> {
        self.wait()?;
        self.inner.create_list(name, color)
    }
    fn rename_list(&mut self, list: &str, name: &str) -> Result<()> {
        self.wait()?;
        self.inner.rename_list(list, name)
    }
    fn set_list_color(&mut self, list: &str, color: Option<&str>) -> Result<()> {
        self.wait()?;
        self.inner.set_list_color(list, color)
    }
    fn delete_list(&mut self, list: &str) -> Result<()> {
        self.wait()?;
        self.inner.delete_list(list)
    }
    fn set_list_sections(&mut self, list: &str, sections: &[String]) -> Result<()> {
        self.wait()?;
        self.inner.set_list_sections(list, sections)
    }
}

/// An error for a store that is gone.
pub fn gone() -> StoreError {
    StoreError("the store thread has stopped".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use reminders_core::{Caps, MemoryStore};
    use std::time::Instant;

    fn memory() -> (Box<dyn TaskStore + Send>, String) {
        let mut m = MemoryStore::new();
        let id = m.add_list("Home", None, "On this computer", Caps::FULL);
        (Box::new(m), id)
    }

    fn start(store: Box<dyn TaskStore + Send>) -> (Worker, async_channel::Receiver<Done>) {
        Worker::start(store)
    }

    #[test]
    fn a_store_that_blocks_does_not_block_the_caller_and_the_write_still_lands() {
        let (inner, list) = memory();
        let (w, rx) = start(Box::new(SlowStore {
            inner,
            delay: Duration::from_millis(400),
            fail: false,
        }));
        let mut t = Task::new("slow");
        t.list = list.clone();
        let started = Instant::now();
        for _ in 0..5 {
            w.save(vec![t.clone()]);
        }
        let took = started.elapsed();
        assert!(took < Duration::from_millis(50), "submit took {took:?}");
        assert_eq!(w.queued(), 5);
        let first = rx.recv_blocking().unwrap();
        assert!(first.result.is_ok() && first.snapshot.is_none());
        assert!(started.elapsed() >= Duration::from_millis(400));
    }

    #[test]
    fn draining_returns_only_after_the_queued_writes_have_run() {
        let (inner, list) = memory();
        let (w, rx) = start(Box::new(SlowStore {
            inner,
            delay: Duration::from_millis(100),
            fail: false,
        }));
        let mut t = Task::new("last words");
        t.list = list;
        let started = Instant::now();
        for _ in 0..3 {
            w.save(vec![t.clone()]);
        }
        w.drain();
        assert!(started.elapsed() >= Duration::from_millis(300));
        assert_eq!(rx.len(), 3);
    }

    #[test]
    fn a_failed_write_is_answered_with_what_the_store_really_holds_once_the_queue_is_empty() {
        let (store, list) = memory();
        let (w, rx) = start(store);
        let mut good = Task::new("kept");
        good.list = list.clone();
        let mut bad = Task::new("lost");
        bad.list = "no-such-list".into();
        w.save(vec![bad]);
        w.save(vec![good]);
        let a = rx.recv_blocking().unwrap();
        assert!(a.result.is_err());
        assert!(a.snapshot.is_none(), "another write is still queued");
        let b = rx.recv_blocking().unwrap();
        assert!(b.result.is_ok());
        let snap = b.snapshot.expect("the last answer carries the snapshot");
        let titles: Vec<_> = snap.tasks.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, ["kept"]);
    }

    #[test]
    fn a_snapshot_taken_before_the_windows_last_change_is_known_to_be_old() {
        let (store, list) = memory();
        let (w, rx) = start(store);
        w.reload();
        let old = rx.recv_blocking().unwrap();
        assert!(w.is_last(&old));
        // The window changes something before it has looked at the answer.
        let mut t = Task::new("one");
        t.list = list;
        w.save(vec![t]);
        w.drain();
        assert!(old.snapshot.is_some() && !w.is_last(&old));
        w.reload();
        let _ = rx.recv_blocking().unwrap();
        assert!(w.is_last(&rx.recv_blocking().unwrap()));
    }

    #[test]
    fn an_old_snapshot_is_asked_for_again_only_when_no_reload_is_behind_it() {
        let (store, _) = memory();
        let (w, rx) = start(store);
        let next = || rx.recv_blocking().unwrap();
        w.reload();
        w.reload();
        let (first, second) = (next(), next());
        // The second is behind the first: nothing more is sent.
        w.reload_after(&first);
        w.save(Vec::new());
        let written = next();
        assert_eq!(written.job, 3);
        // The write made the second old, and no reload follows it.
        w.reload_after(&second);
        let third = next();
        assert_eq!((third.job, third.snapshot.is_some()), (4, true));
    }

    #[test]
    fn the_answer_to_an_open_is_current_only_until_something_else_is_sent() {
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let (store, list) = memory();
        let (w, rx) = Worker::opening(move || {
            wait.recv_timeout(Duration::from_secs(5)).unwrap();
            (store, true)
        });
        assert_eq!(w.queued(), 0, "closing does not wait for the open");
        go.send(()).unwrap();
        let opened = rx.recv_blocking().unwrap();
        assert_eq!(opened.result, Ok(Output::Opened { eds: true }));
        assert_eq!(opened.snapshot.as_ref().unwrap().lists.len(), 1);
        assert!(w.is_last(&opened));
        let mut t = Task::new("one");
        t.list = list;
        w.save(vec![t]);
        assert!(!w.is_last(&opened));
        assert!(rx.recv_blocking().unwrap().result.is_ok());
    }

    #[test]
    fn a_reload_request_is_answered_with_a_snapshot_after_the_writes_before_it() {
        let (store, list) = memory();
        let (w, rx) = start(store);
        let mut t = Task::new("one");
        t.list = list;
        w.save(vec![t]);
        w.reload();
        let _ = rx.recv_blocking().unwrap();
        let r = rx.recv_blocking().unwrap();
        assert_eq!(r.what, What::Reload);
        assert_eq!(r.snapshot.unwrap().tasks.len(), 1);
    }
}
