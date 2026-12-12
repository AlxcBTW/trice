//! What Trice waits for in an app's window before it goes on (ADR 0032).

use crate::look::{Look, fold};

/// A state of a window that Trice waits for, bounded by a time the caller
/// keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Awaited {
    /// A control whose name holds these words shows up.
    Appears(String),
    /// No control whose name holds these words is there any more.
    Gone(String),
    /// The window's title is another than it was, or holds these words.
    Title(Option<String>),
}

impl Awaited {
    /// Whether the window `now` is in the state awaited, when it was as
    /// `start` was at the beginning of the wait.
    pub fn holds(&self, start: &Look, now: &Look) -> bool {
        match self {
            Self::Appears(words) => named(now, words),
            Self::Gone(words) => !named(now, words),
            Self::Title(Some(words)) => fold(&now.title).contains(&fold(words)),
            Self::Title(None) => now.title.trim() != start.title.trim(),
        }
    }

    /// What was awaited, to finish "Waited 2 s until …".
    pub fn words(&self) -> String {
        match self {
            Self::Appears(words) => format!("a control named “{words}” appeared"),
            Self::Gone(words) => format!("no control named “{words}” was left"),
            Self::Title(Some(words)) => format!("the title held “{words}”"),
            Self::Title(None) => "the title changed".into(),
        }
    }
}

/// Whether a control of `look` has a name that holds every word of `words`,
/// ignoring case and accents. Words that are empty match nothing.
fn named(look: &Look, words: &str) -> bool {
    let words: Vec<String> = fold(words).split_whitespace().map(str::to_owned).collect();
    !words.is_empty()
        && look.controls.iter().any(|control| {
            let name = fold(&control.name);
            words.iter().all(|word| name.contains(word.as_str()))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Control, Kind, State};

    fn window(title: &str, names: &[&str]) -> Look {
        Look {
            app: "Mail".into(),
            title: title.into(),
            controls: names
                .iter()
                .map(|name| Control {
                    depth: 0,
                    kind: Kind::Button,
                    role: String::new(),
                    name: (*name).into(),
                    value: None,
                    state: State::default(),
                })
                .collect(),
            more: 0,
        }
    }

    #[test]
    fn a_control_is_awaited_by_the_words_of_its_name() {
        let start = window("Mail", &["Send"]);
        let appears = Awaited::Appears("sent  ✓".into());
        assert!(!appears.holds(&start, &start));
        let appears = Awaited::Appears("SENT".into());
        assert!(appears.holds(&start, &window("Mail", &["Send", "Sent"])));
        assert!(!appears.holds(&start, &start));
        // Words that are empty wait for nothing and never hold.
        assert!(!Awaited::Appears(" ".into()).holds(&start, &start));
        assert!(Awaited::Appears("Café".into()).holds(&start, &window("", &["CAFE menu"])));
    }

    #[test]
    fn a_control_that_went_away_is_awaited_until_no_name_holds_the_words() {
        let start = window("Mail", &["Sending…", "Cancel"]);
        let gone = Awaited::Gone("sending".into());
        assert!(!gone.holds(&start, &start));
        assert!(gone.holds(&start, &window("Mail", &["Cancel"])));
    }

    #[test]
    fn a_title_is_awaited_to_change_or_to_hold_words() {
        let start = window("Inbox", &[]);
        let changes = Awaited::Title(None);
        assert!(!changes.holds(&start, &window(" Inbox ", &[])));
        assert!(changes.holds(&start, &window("Draft", &[])));
        let holds = Awaited::Title(Some("draft".into()));
        assert!(!holds.holds(&start, &start));
        assert!(holds.holds(&start, &window("New Draft - Mail", &[])));
    }
}
