//! Domain rules shared by every Trice shell and verb host.
//!
//! Names follow the vocabulary in `CONTEXT.md` at the repository root.

mod action;
mod episode;
mod log;
mod reaction;
mod summary;

pub use action::{ActionClass, Gate, Origin, gate};
pub use episode::{Episode, Outcome, Reaction};
pub use log::Log;
pub use reaction::judge;
pub use summary::Summary;
