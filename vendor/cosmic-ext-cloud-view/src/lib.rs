//! What a window shows of `cosmic-ext-cloud`: the state line of a sidebar and the Sync section of Settings.
//!
//! [`Panel`] holds what the [`Link`](cosmic_ext_cloud::link::Link)'s events said and what is typed. It starts no
//! thread and nothing in it blocks. [`line`] is the decision about the sidebar line, for an app that draws its own.

mod fl;
mod panel;
mod view;
mod words;

pub use panel::{Action, Message, Panel};
pub use view::Texts;
pub use words::{Line, line, page, service_name};
