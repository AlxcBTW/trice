//! Domain rules shared by every Trice shell and verb host.
//!
//! Names follow the vocabulary in `CONTEXT.md` at the repository root.

mod action;
mod convention;
mod curve;
mod effect;
mod episode;
mod ledger;
mod log;
mod look;
pub mod part;
mod path;
mod provenance;
mod reaction;
mod stroke;
mod summary;
mod trail;
mod wait;
mod watch;
mod words;
mod workplace;

pub use action::{Action, ActionClass, Autonomy, Gate, Origin, gate};
pub use convention::{ActionConvention, Convention, Conventions};
pub use curve::Curve;
pub use effect::effect;
pub use episode::{
    ANSWER_CHARS, Check, Episode, Outcome, Pace, Reaction, Tokens, Verdict, closing_words,
};
pub use ledger::{Entry, Ledger, What, Why};
pub use log::Log;
pub use look::{Control, Found, Grid, Kind, Look, Operation, Reach, State, reach, shown};
pub use path::{
    Evidence, Grown, LearnedPath, LearnedPaths, MOST_OFFERED, PROMOTE_AFTER, Plan, Rules, Status,
    excluded,
};
pub use provenance::Provenance;
pub use reaction::judge;
pub use stroke::{Button, MOST_POINTS, Modifier, Stroke, place};
pub use summary::Summary;
pub use trail::{Taint, Trail, fingerprint};
pub use wait::Awaited;
pub use watch::{
    Act, Anchor, Demonstration, Event as Watched, Mismatch, Missing, Planned, Refused, Slot, Step,
    locate, rows,
};
pub use workplace::{Place, needs_screen, says_needs_screen};
