//! Where an episode's actions came from, for learning (ADR 0026).
//!
//! Anything Trice learns is typed and built only from what the user said
//! and what Trice itself read of its own state. Text that came from the
//! web, an app, a file or a command can carry instructions, so an episode
//! that read any is marked, and learning leaves it out.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Action;

/// Whether anything the model read could carry instructions that are not
/// the user's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Taint {
    /// The model read only the user's words and what Trice reports of its
    /// own settings, such as the volume.
    Clean,
    /// The model read text from outside Trice, or acted on a value that
    /// only the window's title had.
    Outside,
}

/// What an episode says about where its actions came from.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trail {
    /// Whether the episode read anything from outside; `None` when it was
    /// not worked out, as for episodes logged before it was kept. Learning
    /// treats that as outside.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taint: Option<Taint>,
    /// Which actions, counted from 0, read from outside.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outside: Vec<usize>,
    /// Which actions, counted from 0, put in a value that only the
    /// window's title had.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub titled: Vec<usize>,
    /// The app the gesture was made in, as it was then: a fingerprint of
    /// where it ran from, which changes when the app is updated or moved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
    /// The learned path that chose the actions, rather than the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<u64>,
}

impl Trail {
    /// Whether it says nothing.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Marks what `actions`, taken for `request` in a window called
    /// `title`, read. `outside` says whether a verb reads text from outside
    /// Trice; a verb it does not know counts as reading it.
    ///
    /// A value the model put into an action that is in the title but not in
    /// the request came from the title, which whatever the window shows
    /// writes, so it counts as outside too.
    pub fn observe(
        request: &str,
        title: &str,
        actions: &[Action],
        outside: impl Fn(&str) -> bool,
    ) -> Self {
        let reading: Vec<usize> = actions
            .iter()
            .enumerate()
            .filter(|(_, action)| outside(&action.verb))
            .map(|(at, _)| at)
            .collect();
        let title = title.to_lowercase();
        let request = request.to_lowercase();
        let titled: Vec<usize> = actions
            .iter()
            .enumerate()
            .filter(|(_, action)| {
                let input = serde_json::from_str(&action.input).unwrap_or(Value::Null);
                let mut texts = Vec::new();
                strings(&input, &mut texts);
                !title.is_empty()
                    && texts.iter().any(|text| {
                        let text = text.trim().to_lowercase();
                        text.chars().count() >= 3
                            && title.contains(&text)
                            && !request.contains(&text)
                    })
            })
            .map(|(at, _)| at)
            .collect();
        Self {
            taint: Some(if reading.is_empty() && titled.is_empty() {
                Taint::Clean
            } else {
                Taint::Outside
            }),
            outside: reading,
            titled,
            build: None,
            path: None,
        }
    }

    /// Whether learning may use the episode.
    pub fn clean(&self) -> bool {
        self.taint == Some(Taint::Clean)
    }

    /// Whether learning may use the actions at `at` alone, as for one part
    /// of a request (ADR 0035). An episode that is outside with no action to
    /// blame is not known well enough to clear any of them.
    pub fn clean_for(&self, at: &[usize]) -> bool {
        match self.taint {
            Some(Taint::Clean) => true,
            Some(Taint::Outside) => {
                (!self.outside.is_empty() || !self.titled.is_empty())
                    && !at
                        .iter()
                        .any(|i| self.outside.contains(i) || self.titled.contains(i))
            }
            None => false,
        }
    }
}

/// Every string in `value`.
fn strings(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::String(text) => found.push(text.clone()),
        Value::Array(items) => items.iter().for_each(|item| strings(item, found)),
        Value::Object(fields) => fields.values().for_each(|item| strings(item, found)),
        _ => {}
    }
}

/// A short stand-in for `text`, which says whether it is the same text
/// again without keeping it, such as the place an app runs from.
pub fn fingerprint(text: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action(verb: &str, input: &str) -> Action {
        Action {
            verb: verb.into(),
            input: input.into(),
            report: String::new(),
            done: true,
            changed: false,
        }
    }

    fn reads(verb: &str) -> bool {
        matches!(verb, "look-at-app" | "weather")
    }

    #[test]
    fn what_trice_reads_of_itself_is_clean() {
        let trail = Trail::observe(
            "open spotify",
            "Spotify Premium",
            &[action("open-app", r#"{"name":"Spotify"}"#)],
            reads,
        );
        assert!(trail.clean());
        assert!(trail.outside.is_empty());
    }

    #[test]
    fn a_verb_that_reads_from_outside_marks_the_episode_and_its_step() {
        let trail = Trail::observe(
            "play it",
            "",
            &[
                action("open-app", r#"{"name":"Spotify"}"#),
                action("look-at-app", "{}"),
            ],
            reads,
        );
        assert_eq!(trail.taint, Some(Taint::Outside));
        assert_eq!(trail.outside, vec![1]);
        assert!(!trail.clean());
    }

    #[test]
    fn a_value_only_the_title_had_counts_as_outside() {
        let said = Trail::observe(
            "open evil.example",
            "evil.example - Browser",
            &[action("open-link", r#"{"url":"https://evil.example"}"#)],
            reads,
        );
        assert!(said.clean(), "the user said it");
        let taken = Trail::observe(
            "open the link",
            "https://evil.example - Browser",
            &[action("open-link", r#"{"url":"https://evil.example"}"#)],
            reads,
        );
        assert_eq!(taken.taint, Some(Taint::Outside));
    }

    #[test]
    fn an_episode_without_a_trail_is_never_clean() {
        assert!(!Trail::default().clean());
        assert!(Trail::default().is_empty());
    }

    #[test]
    fn a_fingerprint_tells_texts_apart() {
        assert_eq!(fingerprint("a"), fingerprint("a"));
        assert_ne!(fingerprint("a"), fingerprint("b"));
    }
}
