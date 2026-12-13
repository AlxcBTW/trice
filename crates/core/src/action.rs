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
    /// Whether the user changed a value in it before it ran, so `input`
    /// holds what ran and not what the model wrote (ADR 0038).
    #[serde(default, alias = "edited", skip_serializing_if = "std::ops::Not::not")]
    pub changed: bool,
}

/// How an intent reached the verb.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// The user said or typed it in full.
    Direct,
    /// A convention expanded something shorter the user said.
    Convention,
}

/// How much Trice does on its own, as the user set it (ADR 0018).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Autonomy {
    /// Trice reads and answers, and changes nothing.
    LookOnly,
    /// Trice asks before anything that reaches other people or cannot be
    /// undone.
    #[default]
    AskFirst,
    /// Trice also sends and shares on its own, and asks only before what
    /// cannot be undone.
    Autopilot,
}

impl Autonomy {
    /// Every autonomy, by the name the user sets it with.
    pub const ALL: [(&str, Self); 3] = [
        ("look", Self::LookOnly),
        ("ask", Self::AskFirst),
        ("autopilot", Self::Autopilot),
    ];

    /// The autonomy called `name`, such as "autopilot".
    pub fn named(name: &str) -> Option<Self> {
        let name = name.trim().to_lowercase();
        Self::ALL
            .iter()
            .find(|(known, _)| *known == name)
            .map(|(_, autonomy)| *autonomy)
    }

    /// The name the user sets it with.
    pub fn name(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(_, autonomy)| *autonomy == self)
            .map_or("ask", |(name, _)| name)
    }

    /// Whether Trice may change anything at all.
    pub fn acts(self) -> bool {
        self != Self::LookOnly
    }

    /// Whether an effect of `class` waits for the user's yes.
    pub fn asks(self, class: ActionClass) -> bool {
        match class {
            ActionClass::Reversible => false,
            ActionClass::Shared => self != Self::Autopilot,
            ActionClass::Irreversible => true,
        }
    }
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
    fn autonomy_decides_who_answers_never_whether_the_irreversible_asks() {
        assert_eq!(Autonomy::named(" Autopilot "), Some(Autonomy::Autopilot));
        assert_eq!(Autonomy::named("yolo"), None);
        assert_eq!(Autonomy::LookOnly.name(), "look");
        assert_eq!(Autonomy::default(), Autonomy::AskFirst);
        assert!(!Autonomy::LookOnly.acts());
        for (_, autonomy) in Autonomy::ALL {
            assert!(!autonomy.asks(ActionClass::Reversible));
            assert!(autonomy.asks(ActionClass::Irreversible));
        }
        assert!(Autonomy::AskFirst.asks(ActionClass::Shared));
        assert!(!Autonomy::Autopilot.asks(ActionClass::Shared));
    }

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
