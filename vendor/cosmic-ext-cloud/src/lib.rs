//! An app's own files in a person's cloud.
//!
//! - [`app`]: what an app says about itself, the services, and an account on one.
//! - [`signin`]: sign-in in the browser; [`secret`]: what is kept of it in the keyring.
//! - [`remote`]: what a service offers; [`drive`], [`webdav`] and [`memory`] implement it.
//! - [`link`]: the thread that signs in and syncs for an app.

#![cfg_attr(not(test), warn(clippy::print_stderr, clippy::print_stdout))]

pub mod app;
pub mod drive;
pub mod link;
pub mod memory;
mod net;
pub mod remote;
pub mod secret;
pub mod signin;
pub mod webdav;

pub use app::{Account, App, Pace, Service};
pub use memory::MemoryRemote;
pub use remote::{Cond, Content, Entry, Listing, Overwritten, Remote, Written};
