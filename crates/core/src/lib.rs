//! Domain rules shared by every Trice shell and verb host.
//!
//! Names follow the vocabulary in `CONTEXT.md` at the repository root.

mod action;
mod convention;
mod effect;
mod episode;
mod log;
mod look;
mod reaction;
mod summary;
mod words;

pub use action::{Action, ActionClass, Autonomy, Gate, Origin, gate};
pub use convention::{ActionConvention, Convention, Conventions};
pub use effect::effect;
pub use episode::{Check, Episode, Outcome, Pace, Reaction, Tokens, Verdict};
pub use log::Log;
pub use look::{Control, Found, Kind, Look, Operation, Reach, State, reach, shown};
pub use reaction::judge;
pub use summary::Summary;
