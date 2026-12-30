//! An app's answers to searches from elsewhere on the desktop, over GNOME's `org.gnome.Shell.SearchProvider2`, in a
//! process without a window that the bus starts and that ends by itself.
//!
//! The app implements [`Source`] and calls [`serve`]. It also installs two files under its app ID: a D-Bus service file
//! whose `Exec` runs that process, and an `.ini` in `share/gnome-shell/search-providers/` that names the bus name and
//! object path given to [`serve`].

use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::Mutex;
use zbus::zvariant::{OwnedValue, Str};

/// The most results one search answers with.
pub const LIMIT: usize = 10;

/// What a result list shows of one result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meta {
    pub id: String,
    pub name: String,
    pub description: String,
    /// The file the result is, for a searcher that also finds files and would list it twice. Not part of GNOME's
    /// contract, which has unknown keys ignored.
    pub path: Option<String>,
}

/// The app's side of a search. Nothing here may write, and nothing typed or found may be logged.
pub trait Source: Send + 'static {
    /// The ids of the matches, best first. More than [`LIMIT`] are cut off.
    fn search(&mut self, terms: &[String]) -> Vec<String>;
    /// What to show of each id that still stands for something.
    fn metas(&mut self, ids: &[String]) -> Vec<Meta>;
    /// Show this result in the app.
    fn activate(&mut self, id: &str);
    /// Show the app with this search.
    fn launch(&mut self, terms: &[String]);
}

/// An id for a result: the same in every run, and saying nothing of `parts` to who reads it. Name in `parts` what tells
/// this thing from another that could later stand in its place.
pub fn result_id(parts: &[&str]) -> String {
    // FNV-1a. The 0xff byte is in no text, so it parts the parts.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for byte in part.bytes().chain([0xff]) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    format!("{hash:016x}")
}

/// Starts the app (or reaches the running one) with these arguments, so that it outlives this process.
///
/// A bus-started service is stopped with everything in its control group, so where the person has a systemd manager the
/// app gets a group of its own. `name` stands for it in the system log in place of the arguments.
pub fn start_app<S: AsRef<OsStr>>(program: &OsStr, args: &[S], name: &str) -> std::io::Result<()> {
    let has_systemd = std::env::var_os("XDG_RUNTIME_DIR")
        .is_some_and(|d| PathBuf::from(d).join("systemd/private").exists());
    let mut command = if has_systemd {
        let mut c = Command::new("systemd-run");
        c.args(["--user", "--scope", "--quiet", "--collect"])
            .arg(format!("--description={name}"))
            .arg("--")
            .arg(program);
        c
    } else {
        Command::new(program)
    };
    let mut child = command.args(args).spawn()?;
    // Waited for, so it does not stay behind as a finished process.
    std::thread::spawn(move || child.wait());
    Ok(())
}

struct State {
    source: Box<dyn Source>,
    used: Instant,
}

struct Provider(Arc<Mutex<State>>);

impl Provider {
    async fn with<T>(&self, ask: impl FnOnce(&mut dyn Source) -> T) -> T {
        let mut state = self.0.lock().await;
        let out = ask(state.source.as_mut());
        state.used = Instant::now();
        out
    }

    async fn find(&self, terms: Vec<String>) -> Vec<String> {
        let mut ids = self.with(|s| s.search(&terms)).await;
        ids.truncate(LIMIT);
        ids
    }
}

#[zbus::interface(name = "org.gnome.Shell.SearchProvider2")]
impl Provider {
    async fn get_initial_result_set(&self, terms: Vec<String>) -> Vec<String> {
        self.find(terms).await
    }

    // Searched anew: what was cut off before can match the longer words.
    async fn get_subsearch_result_set(
        &self,
        _previous_results: Vec<String>,
        terms: Vec<String>,
    ) -> Vec<String> {
        self.find(terms).await
    }

    async fn get_result_metas(&self, identifiers: Vec<String>) -> Vec<HashMap<String, OwnedValue>> {
        let metas = self.with(|s| s.metas(&identifiers)).await;
        let text = |s: String| OwnedValue::from(Str::from(s));
        metas
            .into_iter()
            .map(|m| {
                let mut meta = HashMap::from([
                    ("id".to_string(), text(m.id)),
                    ("name".to_string(), text(m.name)),
                    ("description".to_string(), text(m.description)),
                ]);
                if let Some(path) = m.path {
                    meta.insert("path".to_string(), text(path));
                }
                meta
            })
            .collect()
    }

    async fn activate_result(&self, identifier: String, _terms: Vec<String>, _timestamp: u32) {
        self.with(|s| s.activate(&identifier)).await;
    }

    async fn launch_search(&self, terms: Vec<String>, _timestamp: u32) {
        self.with(|s| s.launch(&terms)).await;
    }
}

/// Takes `bus_name` on the session bus and answers at `object_path` until nothing was asked for `idle`.
pub async fn serve(
    bus_name: &str,
    object_path: &str,
    source: impl Source,
    idle: Duration,
) -> zbus::Result<()> {
    let state = Arc::new(Mutex::new(State {
        source: Box::new(source),
        used: Instant::now(),
    }));
    let bus = zbus::connection::Builder::session()?
        .serve_at(object_path, Provider(state.clone()))?
        .name(bus_name)?
        .build()
        .await?;
    loop {
        let left = idle.saturating_sub(state.lock().await.used.elapsed());
        if left.is_zero() {
            break;
        }
        tokio::time::sleep(left).await;
    }
    // Who asks from here on starts a new process. A call already on its way is still answered.
    bus.release_name(bus_name).await?;
    tokio::time::sleep(Duration::from_millis(200)).await;
    drop(state.lock().await);
    Ok(())
}
