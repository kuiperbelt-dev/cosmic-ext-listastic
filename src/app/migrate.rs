//! The one-time offer to move the lists of the old file store into Evolution Data Server.

use std::path::PathBuf;

use reminders_core::FileStore;
use reminders_core::migrate::{self, Moved, Progress};
use reminders_core::store::Result;

use super::*;
use crate::worker::{Output, What};

/// Where the offer stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Offer(Moved),
    Working(Moved),
    Failed(String),
}

/// The file that records how far the move got, kept with the old lists.
fn progress_path(dir: &std::path::Path) -> PathBuf {
    dir.join(".eds-move.txt")
}

fn read_progress(dir: &std::path::Path) -> Progress {
    std::fs::read_to_string(progress_path(dir))
        .map(|t| Progress::from_text(&t))
        .unwrap_or_default()
}

fn write_progress(dir: &std::path::Path, p: &Progress) -> Result<()> {
    let tmp = progress_path(dir).with_extension("tmp");
    std::fs::write(&tmp, p.to_text())?;
    std::fs::rename(&tmp, progress_path(dir))?;
    Ok(())
}

/// What the old file lists hold, when they are worth offering. Never creates the folder.
pub fn pending_offer(dir: &std::path::Path) -> Option<Moved> {
    if !dir.is_dir() {
        return None;
    }
    let old = FileStore::open(dir).ok()?;
    migrate::offer(&old, &read_progress(dir))
}

impl App {
    /// Moves every old list into EDS on the store thread. The old files stay where they are.
    pub(super) fn migrate_start(&mut self) {
        let Some(State::Offer(m)) = self.migrate.clone() else {
            return;
        };
        self.migrate = Some(State::Working(m));
        let dir = crate::data_dir();
        self.worker.submit(What::Migrate, move |new| {
            let old = FileStore::open(&dir)?;
            let mut progress = read_progress(&dir);
            let d = dir.clone();
            let moved = migrate::run(&old, new, &mut progress, &mut |p| write_progress(&d, p))?;
            Ok(Output::Moved(moved))
        });
        self.worker.reload();
    }

    /// Remembers that the question was answered "never".
    pub(super) fn migrate_never(&mut self) {
        self.migrate = None;
        let dir = crate::data_dir();
        self.worker.submit(What::Other, move |_| {
            let mut p = read_progress(&dir);
            p.declined = true;
            write_progress(&dir, &p).map(|_| Output::Nothing)
        });
    }

    /// Takes the answer of the move: a toast says what moved, and a failure asks what to do.
    pub(super) fn migrate_done(
        &mut self,
        result: &std::result::Result<Output, String>,
    ) -> Task<Message> {
        match result {
            Ok(Output::Moved(m)) => {
                self.migrate = None;
                let text = fl!("migrate-done", lists = m.lists, tasks = m.tasks);
                let toast = self.toast(text);
                Task::batch([toast, self.dialog_closed()])
            }
            Ok(_) => Task::none(),
            Err(e) => {
                self.migrate = Some(State::Failed(e.clone()));
                widget::button::focus(self.primary_id.clone())
            }
        }
    }
}
