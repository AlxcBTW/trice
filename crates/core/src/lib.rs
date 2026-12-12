//! Domain rules shared by every Trice shell and verb host.
//!
//! Names follow the vocabulary in `CONTEXT.md` at the repository root.

mod action;

pub use action::{ActionClass, Gate, Origin, gate};
