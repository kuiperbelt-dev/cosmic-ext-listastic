//! Starting GNOME Online Accounts, where accounts are added today. Copied from `cosmic-ext-contacts/crates/eds`.

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::PathBuf;
use std::process::{Command, Stdio};

const PROGRAM: &str = "gnome-online-accounts-gtk";

const APT_INSTALL: &str = "sudo apt install gnome-online-accounts-gtk";
const DNF_INSTALL: &str = "sudo dnf install gnome-online-accounts-gtk";

fn find_in(path: &OsStr, program: &str) -> Option<PathBuf> {
    std::env::split_paths(path)
        .map(|d| d.join(program))
        .find(|p| is_executable(p))
}

fn is_executable(p: &std::path::Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

fn search_path() -> OsString {
    std::env::var_os("PATH").unwrap_or_default()
}

/// The command that installs the accounts tool, shown to the user and never run.
pub fn accounts_install_command() -> &'static str {
    install_command_in(&search_path())
}

/// apt wherever it is, since Debian can have dnf beside it; dnf where there is only that.
fn install_command_in(path: &OsStr) -> &'static str {
    let has = |program| find_in(path, program).is_some();
    if has("dnf") && !has("apt") {
        DNF_INSTALL
    } else {
        APT_INSTALL
    }
}

/// Whether `program` is on the PATH.
pub fn program_installed(program: &str) -> bool {
    find_in(&search_path(), program).is_some()
}

/// Whether `gnome-online-accounts-gtk` is on the PATH.
pub fn online_accounts_installed() -> bool {
    installed_in(&search_path())
}

/// Starts it. The program runs on its own; this returns once it has been launched.
pub fn open_online_accounts() -> io::Result<()> {
    open_in(&search_path())
}

pub(crate) fn installed_in(path: &OsStr) -> bool {
    find_in(path, PROGRAM).is_some()
}

pub(crate) fn open_in(path: &OsStr) -> io::Result<()> {
    let program = find_in(path, PROGRAM).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "gnome-online-accounts-gtk is not installed",
        )
    })?;
    let mut child = Command::new(program)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // Reaping it avoids a zombie when the app keeps running.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}
