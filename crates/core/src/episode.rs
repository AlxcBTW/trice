use serde::{Deserialize, Serialize};

use crate::{Action, Trail};

/// The most characters of a run's final words that an episode keeps.
pub const ANSWER_CHARS: usize = 2_000;

/// The final words of a run for an episode's log line: trimmed and cut to
/// `ANSWER_CHARS`, with an ellipsis where cut; none when there are none.
pub fn closing_words(words: &str) -> Option<String> {
    let words = words.trim();
    if words.is_empty() {
        return None;
    }
    match words.char_indices().nth(ANSWER_CHARS) {
        Some((end, _)) => Some(format!("{}…", words[..end].trim_end())),
        None => Some(words.to_owned()),
    }
}

/// What the user did with an outcome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Reaction {
    /// Kept as it was.
    Accepted,
    /// Kept after changing it.
    Edited {
        /// The text as the user left it.
        to: String,
    },
    /// Removed.
    Undone,
}

/// How an episode ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "detail")]
pub enum Outcome {
    /// Text landed where the user was working; the detail is that text,
    /// which conventions or an answer can make differ from what was said.
    Inserted(String),
    /// Trice did what was asked with verbs; the episode's actions say
    /// which.
    Acted,
    /// The model answered in words, and the user read the answer without
    /// inserting it; the detail is the answer.
    Answered(String),
    /// Nothing was recognised, so nothing happened.
    Empty,
    /// The key was let go too soon to be a gesture.
    Aborted,
    /// Something failed; the detail says what.
    Failed(String),
}

/// What Trice found when it checked, on its own, what came of a run
/// (ADR 0019).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    /// Whether the task was done.
    pub verdict: Verdict,
    /// What showed it, in a few words.
    pub why: String,
}

/// Whether a run did what the user asked, as a check found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// What the apps show now is what was asked for.
    Done,
    /// Something asked for is missing.
    NotDone,
    /// What the apps show cannot settle it.
    Unsure,
}

/// What the model read and wrote for an episode, in tokens, which is what
/// it cost.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tokens {
    /// Tokens the model read, those from the service's cache included.
    pub input: u64,
    /// Of those, the ones read from the cache, which cost a fraction.
    #[serde(default)]
    pub cached: u64,
    /// Tokens the model wrote, its thinking included.
    pub output: u64,
}

impl Tokens {
    /// Whether no model was asked, or the service did not say.
    pub fn is_empty(&self) -> bool {
        self.input == 0 && self.output == 0
    }
}

impl std::ops::AddAssign for Tokens {
    fn add_assign(&mut self, more: Self) {
        self.input += more.input;
        self.cached += more.cached;
        self.output += more.output;
    }
}

/// Where the time of an episode's request went, summed over its model
/// calls, in milliseconds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pace {
    /// Model calls of the run itself, the check's not counted.
    pub turns: u32,
    /// Time from sending a call to its first event, summed.
    pub first_event_ms: u64,
    /// Time from sending a call to its first words or named verb, summed.
    pub first_token_ms: u64,
    /// Time from sending a call to its last event, summed. A verb that
    /// ran while the call still streamed is not counted here.
    pub model_ms: u64,
    /// Time the verbs took to run, those started while a call still
    /// streamed included.
    pub tools_ms: u64,
    /// Time of the check, its own model calls and looks together.
    #[serde(default)]
    pub check_ms: u64,
    /// Tokens the model calls wrote to the service's cache.
    #[serde(default)]
    pub cache_written: u64,
    /// Times Trice told the model it was repeating itself or stuck.
    #[serde(default)]
    pub nudges: u32,
    /// Progress notes Trice added to a long run.
    #[serde(default)]
    pub notes: u32,
}

impl Pace {
    /// Whether no model was asked.
    pub fn is_empty(&self) -> bool {
        self.turns == 0
    }
}

impl std::ops::AddAssign for Pace {
    fn add_assign(&mut self, more: Self) {
        self.turns += more.turns;
        self.first_event_ms += more.first_event_ms;
        self.first_token_ms += more.first_token_ms;
        self.model_ms += more.model_ms;
        self.tools_ms += more.tools_ms;
        self.check_ms += more.check_ms;
        self.cache_written += more.cache_written;
        self.nudges += more.nudges;
        self.notes += more.notes;
    }
}

/// One gesture from key press to outcome, plus the user's reaction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Episode {
    /// When the key went down, in milliseconds since the Unix epoch. It
    /// also names the episode in the log.
    pub started_at_ms: u64,
    /// How long the key was held.
    pub held_ms: u64,
    /// From key release to the outcome.
    pub latency_ms: u64,
    /// The app the gesture was made in, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    /// Whether the user asked rather than dictated.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asked: bool,
    /// What the user said or typed, as recognised.
    pub text: String,
    /// How the episode ended.
    pub outcome: Outcome,
    /// The verbs Trice ran, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<Action>,
    /// Whether a convention chose the actions, rather than the model.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_convention: bool,
    /// Whether a routine started it, rather than the user's gesture.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_routine: bool,
    /// What the user did with the outcome, once known.
    pub reaction: Option<Reaction>,
    /// The final words of a run that acted, as the model said them, cut to
    /// `ANSWER_CHARS`, so that a log shows why it stopped or what it asked.
    /// Only for reading: it is never the user's request, and nothing learns
    /// from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    /// What Trice found when it checked the result itself, where it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<Check>,
    /// What the model read and wrote for the episode.
    #[serde(default, skip_serializing_if = "Tokens::is_empty")]
    pub tokens: Tokens,
    /// Where the time of the request went.
    #[serde(default, skip_serializing_if = "Pace::is_empty")]
    pub pace: Pace,
    /// What learning needs to know about where the actions came from.
    #[serde(default, skip_serializing_if = "Trail::is_empty")]
    pub trail: Trail,
}

impl Episode {
    /// How many words the user said.
    pub fn words(&self) -> usize {
        self.text.split_whitespace().count()
    }

    /// Whether Trice acted and what it did held up: every action was
    /// done, the user did not undo them, and where Trice checked the
    /// result, the check found it done. A verb that reads its own result
    /// back needs no check (ADR 0019).
    pub fn verified(&self) -> bool {
        self.outcome == Outcome::Acted
            && !self.actions.is_empty()
            && self.actions.iter().all(|a| a.done)
            && self.reaction != Some(Reaction::Undone)
            && self
                .check
                .as_ref()
                .is_none_or(|check| check.verdict == Verdict::Done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_words_are_trimmed_and_capped() {
        assert_eq!(closing_words("  \n "), None);
        assert_eq!(
            closing_words(" Did you mean Jaimy? ").unwrap(),
            "Did you mean Jaimy?"
        );
        let long = "é".repeat(ANSWER_CHARS + 50);
        let kept = closing_words(&long).unwrap();
        assert_eq!(kept.chars().count(), ANSWER_CHARS + 1);
        assert!(kept.ends_with('…'));
        let exact = "a".repeat(ANSWER_CHARS);
        assert_eq!(closing_words(&exact).unwrap(), exact);
    }
}
