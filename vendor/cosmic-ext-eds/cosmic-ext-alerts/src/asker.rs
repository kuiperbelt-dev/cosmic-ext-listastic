//! An app's Snooze or Dismiss call and its answer. Each step of the work asks here whether the app still waits,
//! and the app is answered on time from here, whatever keeps the threads that do the work: the EDS thread can be
//! held up for 25 s by each calendar while EDS does not answer.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender};

/// How soon an answer that is due is tried again while a step is under way.
const STEP: Duration = Duration::from_millis(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Waiting,
    /// A step is being carried out, so the call cannot be refused now.
    Working,
    Answered,
}

#[derive(Debug)]
struct Progress {
    state: State,
    /// How many reminders matched so far, in EDS or kept here.
    matched: u32,
}

type Shared = Arc<Mutex<Progress>>;

fn with<T>(p: &Shared, f: impl FnOnce(&mut Progress) -> T) -> T {
    f(&mut p.lock().unwrap_or_else(|e| e.into_inner()))
}

/// An app that waits for the number of matched reminders. Dropped without an answer, the service is stopping.
#[derive(Debug)]
pub struct Asker {
    progress: Shared,
    reply: Sender<Option<u32>>,
    pub answer_by: Instant,
}

/// The app's end.
pub struct Answer {
    progress: Shared,
    reply: Receiver<Option<u32>>,
    answer_by: Instant,
}

pub fn ask(within: Duration) -> (Asker, Answer) {
    let progress = Arc::new(Mutex::new(Progress {
        state: State::Waiting,
        matched: 0,
    }));
    let (tx, reply) = async_channel::bounded(1);
    let answer_by = Instant::now() + within;
    let asker = Asker {
        progress: progress.clone(),
        reply: tx,
        answer_by,
    };
    let answer = Answer {
        progress,
        reply,
        answer_by,
    };
    (asker, answer)
}

impl Asker {
    pub fn waits(&self) -> bool {
        with(&self.progress, |p| p.state != State::Answered)
    }

    /// Carries out a step, which returns how many reminders it matched, unless the app has been answered.
    /// Returns whether it was carried out.
    pub fn step(&self, work: impl FnOnce() -> u32) -> bool {
        let go = with(&self.progress, |p| {
            let go = p.state == State::Waiting;
            if go {
                p.state = State::Working;
            }
            go
        });
        if go {
            let n = work();
            with(&self.progress, |p| {
                p.matched += n;
                p.state = State::Waiting;
            });
        }
        go
    }

    /// All steps are done. `complete` is false when some reminders could not be read.
    pub fn answer(self, complete: bool) {
        let answer = with(&self.progress, |p| {
            let first = p.state != State::Answered;
            p.state = State::Answered;
            first.then(|| (p.matched > 0 || complete).then_some(p.matched))
        });
        if let Some(a) = answer {
            let _ = self.reply.try_send(a);
        }
    }
}

/// Carries out a step for an app, or for a card, which waits for nothing.
pub fn step(asker: Option<&Asker>, work: impl FnOnce() -> u32) -> bool {
    match asker {
        Some(a) => a.step(work),
        None => {
            work();
            true
        }
    }
}

impl Answer {
    /// The number of reminders matched; none when nothing was done in time, and nothing will be. An error when
    /// the service is stopping.
    pub async fn get(self) -> Result<Option<u32>, async_channel::RecvError> {
        let mut at = self.answer_by;
        loop {
            let reply = async { Some(self.reply.recv().await) };
            let late = async {
                async_io::Timer::at(at).await;
                None
            };
            if let Some(reply) = futures_lite::future::or(reply, late).await {
                return reply;
            }
            if let Some(answer) = self.give_up() {
                return Ok(answer);
            }
            at = Instant::now() + STEP;
        }
    }

    /// Ends the call with what was matched so far. None while a step is under way or the answer is on its way.
    fn give_up(&self) -> Option<Option<u32>> {
        let answer = with(&self.progress, |p| {
            (p.state == State::Waiting).then(|| {
                p.state = State::Answered;
                (p.matched > 0).then_some(p.matched)
            })
        })?;
        if answer.is_none() {
            cosmic_ext_log::error!(
                "snooze-refused",
                "A snooze or dismiss was refused: the reminders could not be read in time"
            );
        }
        Some(answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_lite::future::block_on;

    const SOON: Duration = Duration::from_millis(50);

    #[test]
    fn a_call_nobody_works_on_is_refused_in_time_and_not_carried_out_later() {
        let (asker, answer) = ask(SOON);
        let start = Instant::now();
        assert_eq!(block_on(answer.get()), Ok(None));
        assert!(start.elapsed() >= SOON && start.elapsed() < Duration::from_secs(5));
        assert!(!asker.waits());
        assert!(!asker.step(|| panic!("carried out after the refusal")));
    }
}
