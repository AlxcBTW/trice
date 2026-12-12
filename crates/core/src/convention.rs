//! Conventions: learned, scoped ways to get what the user wants with less.
//!
//! The first kind comes from dictation. When the user keeps correcting the
//! same words the same way, such as a name the recogniser spells wrong,
//! Trice writes them the corrected way. Each candidate is replayed against
//! the user's recent episodes and kept only while it saves corrections and
//! makes none worse (ADR 0002). Conventions are learned from the log rather
//! than stored, so one expires on its own once recent episodes stop
//! supporting it (ADR 0009).

use std::collections::BTreeMap;

use crate::words::{Word, changes, differences, words};
use crate::{Episode, Outcome, Reaction};

/// The most conventions kept; a new one enters only by saving more than
/// the weakest it displaces.
const BUDGET: usize = 64;

/// The longest stretch, in words, a convention replaces or writes.
const MOST_WORDS: usize = 3;

/// Episodes count as evidence for this long.
const EVIDENCE_MS: u64 = 90 * 24 * 60 * 60 * 1000;

/// A convention must help in at least this many episodes.
const FEWEST_HELPED: usize = 2;

/// A learned, scoped mapping from what the user says to what Trice does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Convention {
    /// The words as the recogniser hears them.
    pub said: String,
    /// What Trice writes in their place.
    pub writes: String,
    /// The app it holds in; `None` for every app.
    pub app: Option<String>,
    /// The corrections it saved in recent episodes, as replay counts them.
    pub saves: usize,
}

/// The conventions the user's episodes support, strongest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Conventions(Vec<Convention>);

/// A dictation whose fate is known: what was said, and what the user kept.
struct Evidence<'a> {
    said: &'a str,
    kept: &'a str,
    app: Option<&'a str>,
}

impl Conventions {
    /// Learns the conventions that `episodes` support at `now_ms`
    /// (milliseconds since the Unix epoch).
    pub fn learn(episodes: &[Episode], now_ms: u64) -> Self {
        let evidence: Vec<Evidence> = episodes
            .iter()
            .filter(|e| !e.asked && now_ms.saturating_sub(e.started_at_ms) <= EVIDENCE_MS)
            .filter_map(evidence)
            .collect();

        // Every way a correction could be read, with the apps it came from.
        let mut candidates: BTreeMap<(String, String), Vec<Option<&str>>> = BTreeMap::new();
        for e in &evidence {
            for (said, writes) in corrections(e.said, e.kept) {
                let apps = candidates.entry((said, writes)).or_default();
                if !apps.contains(&e.app) {
                    apps.push(e.app);
                }
            }
        }

        let mut kept = Vec::new();
        for ((said, writes), apps) in candidates {
            let everywhere = Convention {
                said: said.clone(),
                writes: writes.clone(),
                app: None,
                saves: 0,
            };
            let scoped: Vec<Convention> = apps
                .into_iter()
                .flatten()
                .filter_map(|app| {
                    let scoped = Convention {
                        app: Some(app.to_owned()),
                        ..everywhere.clone()
                    };
                    replay(scoped, &evidence)
                })
                .collect();
            let scoped_saves: usize = scoped.iter().map(|c| c.saves).sum();
            match replay(everywhere, &evidence) {
                Some(everywhere) if everywhere.saves >= scoped_saves => kept.push(everywhere),
                _ => kept.extend(scoped),
            }
        }

        // Where two conventions read the same words in the same scope, the
        // stronger one wins; then the budget keeps the strongest.
        kept.sort_by(|a, b| b.saves.cmp(&a.saves).then_with(|| a.said.cmp(&b.said)));
        let mut library: Vec<Convention> = Vec::new();
        for convention in kept {
            let taken = library.iter().any(|c| {
                c.app == convention.app && c.said.to_lowercase() == convention.said.to_lowercase()
            });
            if !taken && library.len() < BUDGET {
                library.push(convention);
            }
        }
        Self(library)
    }

    /// Writes `text`, as dictated in `app`, the way the conventions say.
    /// Conventions of that app go before those of every app, and longer
    /// ones before shorter.
    pub fn apply(&self, text: &str, app: Option<&str>) -> String {
        let mut usable: Vec<(&Convention, Vec<String>)> = self
            .0
            .iter()
            .filter(|c| c.app.is_none() || c.app.as_deref() == app)
            .map(|c| (c, words(&c.said).into_iter().map(|w| lower(&w)).collect()))
            .collect();
        usable.sort_by_key(|(c, keys)| (c.app.is_none(), std::cmp::Reverse(keys.len())));

        let found = words(text);
        let mut written = String::new();
        let mut copied = 0;
        let mut i = 0;
        while i < found.len() {
            let hit = usable.iter().find(|(_, keys)| {
                found.len() - i >= keys.len()
                    && keys
                        .iter()
                        .zip(&found[i..])
                        .all(|(key, w)| lower(w) == *key)
            });
            let Some((convention, keys)) = hit else {
                i += 1;
                continue;
            };
            let last = &found[i + keys.len() - 1];
            written.push_str(&text[copied..found[i].core.start]);
            written.push_str(&convention.writes);
            copied = last.core.end;
            i += keys.len();
        }
        written.push_str(&text[copied..]);
        written
    }

    /// The conventions, strongest first.
    pub fn iter(&self) -> impl Iterator<Item = &Convention> {
        self.0.iter()
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// A dictation that landed, with what the user kept of it.
fn evidence(episode: &Episode) -> Option<Evidence<'_>> {
    let Outcome::Inserted(landed) = &episode.outcome else {
        return None;
    };
    let kept = match episode.reaction.as_ref()? {
        Reaction::Accepted => landed,
        Reaction::Edited { to } => to,
        Reaction::Undone => return None,
    };
    Some(Evidence {
        said: &episode.text,
        kept,
        app: episode.app.as_deref(),
    })
}

/// The short stretches the user replaced in `said` to keep `kept`.
fn corrections(said: &str, kept: &str) -> Vec<(String, String)> {
    let (a, b) = (words(said), words(kept));
    differences(&a, &b)
        .into_iter()
        .filter(|(x, y)| (1..=MOST_WORDS).contains(&x.len()) && (1..=MOST_WORDS).contains(&y.len()))
        .filter(|(x, y)| {
            a[x.clone()]
                .iter()
                .chain(&b[y.clone()])
                .all(|w| !w.key.is_empty())
        })
        .map(|(x, y)| (span(said, &a[x]), span(kept, &b[y])))
        .collect()
}

/// The text from the first word's core to the last word's.
fn span(text: &str, stretch: &[Word]) -> String {
    match (stretch.first(), stretch.last()) {
        (Some(first), Some(last)) => text[first.core.start..last.core.end].to_owned(),
        _ => String::new(),
    }
}

/// Replays `convention` over the evidence in its scope. It passes when it
/// makes no episode worse and helps enough of them; then it returns with
/// the corrections it saved.
fn replay(mut convention: Convention, evidence: &[Evidence]) -> Option<Convention> {
    let alone = Conventions(vec![convention.clone()]);
    let mut helped = 0;
    for e in evidence {
        if convention.app.is_some() && e.app != convention.app.as_deref() {
            continue;
        }
        let written = alone.apply(e.said, e.app);
        if written == e.said {
            continue;
        }
        let kept = words(e.kept);
        let before = changes(&words(e.said), &kept);
        let after = changes(&words(&written), &kept);
        if after > before {
            return None;
        }
        if after < before {
            convention.saves += before - after;
            helped += 1;
        }
    }
    (helped >= FEWEST_HELPED).then_some(convention)
}

fn lower(word: &Word) -> String {
    word.key.to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY_MS: u64 = 24 * 60 * 60 * 1000;
    const NOW: u64 = 400 * DAY_MS;

    fn dictated(app: &str, said: &str, reaction: Reaction, days_ago: u64) -> Episode {
        Episode {
            started_at_ms: NOW - days_ago * DAY_MS,
            held_ms: 1_500,
            latency_ms: 150,
            app: Some(app.into()),
            asked: false,
            text: said.into(),
            outcome: Outcome::Inserted(said.into()),
            actions: Vec::new(),
            reaction: Some(reaction),
        }
    }

    fn edited(app: &str, said: &str, to: &str) -> Episode {
        let to = to.into();
        dictated(app, said, Reaction::Edited { to }, 1)
    }

    fn learned(episodes: &[Episode]) -> Vec<(String, String, Option<String>)> {
        Conventions::learn(episodes, NOW)
            .iter()
            .map(|c| (c.said.clone(), c.writes.clone(), c.app.clone()))
            .collect()
    }

    #[test]
    fn a_correction_made_twice_becomes_a_convention() {
        let episodes = [
            edited("Slack", "ask tries about it", "ask Trice about it"),
            edited("Mail", "tries can type this", "Trice can type this"),
        ];
        assert_eq!(learned(&episodes), [("tries".into(), "Trice".into(), None)]);
        let conventions = Conventions::learn(&episodes, NOW);
        assert_eq!(
            conventions.apply("Tries, open it.", Some("Notes")),
            "Trice, open it."
        );
    }

    #[test]
    fn a_correction_made_once_is_not_enough() {
        let episodes = [edited("Slack", "meet at 3", "meet at 4")];
        assert!(learned(&episodes).is_empty());
    }

    #[test]
    fn a_convention_that_would_spoil_a_kept_episode_stays_in_its_app() {
        let episodes = [
            edited("Slack", "ask tries now", "ask Trice now"),
            edited("Slack", "tries is down", "Trice is down"),
            dictated("Word", "she tries again", Reaction::Accepted, 1),
        ];
        assert_eq!(
            learned(&episodes),
            [("tries".into(), "Trice".into(), Some("Slack".into()))]
        );
        let conventions = Conventions::learn(&episodes, NOW);
        assert_eq!(conventions.apply("she tries", Some("Word")), "she tries");
        assert_eq!(conventions.apply("ask tries", Some("Slack")), "ask Trice");
    }

    #[test]
    fn a_convention_expires_with_its_evidence() {
        let old = |said: &str, to: &str| {
            let to = to.into();
            dictated("Slack", said, Reaction::Edited { to }, 120)
        };
        let episodes = [
            old("ask tries now", "ask Trice now"),
            old("tries is down", "Trice is down"),
        ];
        assert!(learned(&episodes).is_empty());
    }

    #[test]
    fn a_convention_keeps_itself_while_its_writing_is_kept() {
        // Once the convention writes "Trice", the user accepts it as is.
        let mut episodes = vec![
            edited("Slack", "ask tries now", "ask Trice now"),
            edited("Slack", "tries is down", "Trice is down"),
        ];
        for said in ["tries works", "thank tries"] {
            let mut episode = dictated("Slack", said, Reaction::Accepted, 0);
            episode.outcome = Outcome::Inserted(said.replace("tries", "Trice"));
            episodes.push(episode);
        }
        let conventions = Conventions::learn(&episodes, NOW);
        assert_eq!(conventions.iter().next().map(|c| c.saves), Some(4));
    }

    #[test]
    fn several_words_can_become_one() {
        let episodes = [
            edited("Slack", "ask open ai today", "ask OpenAI today"),
            edited("Slack", "open ai shipped it", "OpenAI shipped it"),
        ];
        let conventions = Conventions::learn(&episodes, NOW);
        assert_eq!(
            conventions.apply("I like open AI docs.", Some("Slack")),
            "I like OpenAI docs."
        );
    }

    #[test]
    fn answers_teach_no_dictation_conventions() {
        let mut episodes = [
            edited("Slack", "ask tries now", "ask Trice now"),
            edited("Slack", "tries is down", "Trice is down"),
        ];
        for episode in &mut episodes {
            episode.asked = true;
        }
        assert!(learned(&episodes).is_empty());
    }
}
