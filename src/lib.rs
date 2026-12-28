//! Listastic, reminders and to-do lists for the COSMIC desktop.

#![cfg_attr(not(test), warn(clippy::print_stderr, clippy::print_stdout))]

#[macro_use]
#[path = "../crates/reminders-core/src/say.rs"]
mod say;
pub mod accounts_view;
pub mod alerts;
pub mod app;
pub mod cli;
mod copy;
pub mod demo;
pub mod due;
pub mod eds_store;
pub mod fl;
pub mod fmt;
pub mod keys;
pub mod migrate_view;
pub mod quick_view;
mod repeat_words;
pub mod view;
pub mod worker;

/// The name shown to people. Also in the .desktop and metainfo files.
pub const APP_NAME: &str = "Listastic";
pub const APP_ID: &str = "dev.kuiperbelt.Listastic";
/// The ID up to version 0.1.1. Data folders made with those versions name it.
pub const OLD_APP_ID: &str = "io.github.prestonbrown.cosmic_ext_listastic";

/// Ends the process, once everything is stored. Closing the last window through the toolkit can crash: it
/// frees the Wayland connection while its Wayland thread is still cleaning up popups and cursors.
pub fn leave() -> ! {
    std::process::exit(0)
}

/// The order the user's locale (LC_TIME) writes a date's day and month in.
pub fn date_order() -> reminders_core::quick::DateOrder {
    // SAFETY: the locale object is made, read and freed here, and the text is copied before it is freed.
    let format = unsafe {
        let locale = libc::newlocale(libc::LC_TIME_MASK, c"".as_ptr(), std::ptr::null_mut());
        if locale.is_null() {
            return Default::default();
        }
        let format = std::ffi::CStr::from_ptr(libc::nl_langinfo_l(libc::D_FMT, locale))
            .to_string_lossy()
            .into_owned();
        libc::freelocale(locale);
        format
    };
    reminders_core::quick::DateOrder::of_format(&format)
}

/// UTC time of day with milliseconds, for log lines.
pub use reminders_core::clock;

/// The folder that holds the lists: `LISTASTIC_DATA_DIR`, or the app's folder under the XDG data home.
pub fn data_dir() -> std::path::PathBuf {
    if let Some(d) = std::env::var_os("LISTASTIC_DATA_DIR") {
        return d.into();
    }
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/share"))
        })
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    base.join(APP_ID).join("lists")
}

/// Takes along the folders of the earlier ID. Call before anything reads or makes them.
pub fn take_over() {
    use cosmic_ext_new_id::{Carried, carry, home_folders};
    if let Carried::Failed(e) = carry(&home_folders(OLD_APP_ID, APP_ID)) {
        say!(
            "{} the folders of the earlier version were not taken over: {:?}",
            clock(),
            e.kind()
        );
    }
}

/// Local time now, or the moment in `LISTASTIC_NOW` (`2026-12-21T08:00`) so screenshots do not drift.
pub fn now() -> chrono::NaiveDateTime {
    if let Some(v) = std::env::var_os("LISTASTIC_NOW")
        && let Ok(t) = chrono::NaiveDateTime::parse_from_str(&v.to_string_lossy(), "%Y-%m-%dT%H:%M")
    {
        return t;
    }
    chrono::Local::now().naive_local()
}
