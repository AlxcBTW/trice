use serde::{Deserialize, Serialize};

/// How far a verb's effect reaches, and so how much consent it needs;
/// ordered from the least to the farthest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionClass {
    /// Affects only the user and has an inverse.
    Reversible,
    /// Becomes visible to other people, such as sending a mail.
    Shared,
    /// Cannot be undone, such as a payment.
    Irreversible,
}

/// One run of a verb during an episode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Action {
    /// The verb's name.
    pub verb: String,
    /// Its input, JSON as the model wrote it.
    pub input: String,
    /// What the verb reported, or why it did not run or failed.
    pub report: String,
    /// Whether it did what it was asked.
    pub done: bool,
}

/// How an intent reached the verb.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// The user said or typed it in full.
    Direct,
    /// A convention expanded something shorter the user said.
    Convention,
}

/// What has to happen before a verb may run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    /// Run now; the inverse stays one key away.
    Run,
    /// Show the finished draft on the island; one key sends it.
    Confirm,
    /// Ask for a confirmation that names the consequence.
    ConfirmExplicitly,
    /// Refuse; the user has to say it in full.
    SayInFull,
}

/// Decides what has to happen before a verb of `class` runs for an intent
/// that arrived by `origin`.
///
/// An irreversible action never runs through a convention: the user has to
/// say it in full and confirm it.
pub fn gate(class: ActionClass, origin: Origin) -> Gate {
    match (class, origin) {
        (ActionClass::Reversible, _) => Gate::Run,
        (ActionClass::Shared, _) => Gate::Confirm,
        (ActionClass::Irreversible, Origin::Direct) => Gate::ConfirmExplicitly,
        (ActionClass::Irreversible, Origin::Convention) => Gate::SayInFull,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reversible_runs_whatever_the_origin() {
        assert_eq!(gate(ActionClass::Reversible, Origin::Direct), Gate::Run);
        assert_eq!(gate(ActionClass::Reversible, Origin::Convention), Gate::Run);
    }

    #[test]
    fn shared_waits_for_one_key() {
        assert_eq!(gate(ActionClass::Shared, Origin::Direct), Gate::Confirm);
        assert_eq!(gate(ActionClass::Shared, Origin::Convention), Gate::Confirm);
    }

    #[test]
    fn irreversible_needs_explicit_confirmation() {
        assert_eq!(
            gate(ActionClass::Irreversible, Origin::Direct),
            Gate::ConfirmExplicitly
        );
    }

    #[test]
    fn irreversible_never_runs_through_a_convention() {
        assert_eq!(
            gate(ActionClass::Irreversible, Origin::Convention),
            Gate::SayInFull
        );
    }
}
