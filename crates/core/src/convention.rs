//! Conventions: learned, scoped ways to get what the user wants with less.
//!
//! The first kind comes from dictation. When the user keeps correcting the
//! same words the same way, such as a name the recogniser spells wrong,
//! Trice writes them the corrected way. Each candidate is replayed against
//! the user's recent episodes and kept only while it saves corrections and
//! makes none worse (ADR 0002). Conventions are learned from the log rather
//! than stored, so one expires on its own once recent episodes stop
//! supporting it (ADR 0009).
//!
//! The second kind comes from asks. When the model has answered the same
//! words with the same actions every time, in more than one app, Trice runs
//! those actions itself the next time, without the model (ADR 0014).

use std::collections::BTreeMap;

use serde_json::Value;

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

/// An ask must have been answered alike in at least this many apps.
const FEWEST_APPS: usize = 2;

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

/// An action convention: words the model has answered with the same
/// actions every time, in more than one app, so Trice runs those actions
/// itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionConvention {
    /// The ask, as the user last said it.
    pub said: String,
    /// The verbs to run, in order, each with its input as JSON.
    pub runs: Vec<(String, String)>,
    /// The model turns it saved in recent episodes, as replay counts them.
    pub saves: usize,
}

/// The conventions the user's episodes support, strongest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Conventions {
    /// How dictated words are written.
    writing: Vec<Convention>,
    /// Which asks run without the model.
    acting: Vec<ActionConvention>,
}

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
        let recent = |e: &&Episode| now_ms.saturating_sub(e.started_at_ms) <= EVIDENCE_MS;
        let evidence: Vec<Evidence> = episodes
            .iter()
            .filter(recent)
            .filter(|e| !e.asked)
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
        Self {
            writing: library,
            acting: acting(episodes.iter().filter(recent)),
        }
    }

    /// Writes `text`, as dictated in `app`, the way the conventions say.
    /// Conventions of that app go before those of every app, and longer
    /// ones before shorter.
    pub fn apply(&self, text: &str, app: Option<&str>) -> String {
        let mut usable: Vec<(&Convention, Vec<String>)> = self
            .writing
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

    /// The conventions for dictation, strongest first.
    pub fn iter(&self) -> impl Iterator<Item = &Convention> {
        self.writing.iter()
    }

    /// The action convention for `asked`, if the model has always answered
    /// those words alike.
    pub fn acting(&self, asked: &str) -> Option<&ActionConvention> {
        let asked = ask_words(asked);
        self.acting.iter().find(|c| ask_words(&c.said) == asked)
    }

    /// The action conventions, strongest first.
    pub fn actions(&self) -> impl Iterator<Item = &ActionConvention> {
        self.acting.iter()
    }

    /// Whether there are none of either kind.
    pub fn is_empty(&self) -> bool {
        self.writing.is_empty() && self.acting.is_empty()
    }
}

/// Learns the action conventions that `recent` episodes support: asks
/// with the same words, answered by the model with the same actions.
fn acting<'a>(recent: impl Iterator<Item = &'a Episode>) -> Vec<ActionConvention> {
    // What a convention did is no evidence for one, or it would never
    // expire; what it failed to do rules it out, so the model answers again.
    let mut asks: BTreeMap<String, Vec<&Episode>> = BTreeMap::new();
    // A routine repeats the same words on a clock, not because the user
    // says them, so it is no evidence for what the words mean.
    for e in recent.filter(|e| e.asked && !e.by_routine && (!e.by_convention || done(e).is_none()))
    {
        let words = ask_words(&e.text);
        if !words.is_empty() {
            asks.entry(words).or_default().push(e);
        }
    }
    let mut kept: Vec<ActionConvention> = asks
        .values()
        .filter_map(|asked| replay_ask(asked))
        .collect();
    kept.sort_by(|a, b| b.saves.cmp(&a.saves).then_with(|| a.said.cmp(&b.said)));
    kept.truncate(BUDGET);
    kept
}

/// Replays answering every ask in `asked`, all with the same words, with
/// the actions the model chose the latest time. It passes when the model
/// chose those actions every time, all of them done, in enough apps.
fn replay_ask(asked: &[&Episode]) -> Option<ActionConvention> {
    let latest = asked.iter().max_by_key(|e| e.started_at_ms)?;
    let runs = done(latest)?;
    let mut apps: Vec<&str> = Vec::new();
    for e in asked {
        // Any other outcome, such as an answer in words, is one the
        // convention would have made worse.
        if done(e)? != runs {
            return None;
        }
        if let Some(app) = e.app.as_deref()
            && !apps.contains(&app)
        {
            apps.push(app);
        }
    }
    (apps.len() >= FEWEST_APPS).then(|| ActionConvention {
        said: latest.text.clone(),
        runs: latest
            .actions
            .iter()
            .map(|a| (a.verb.clone(), a.input.clone()))
            .collect(),
        saves: asked.len(),
    })
}

/// The actions `episode` ran, each with its input as JSON, if it acted,
/// all of them were done and the user did not undo them (ADR 0015).
fn done(episode: &Episode) -> Option<Vec<(&str, Value)>> {
    let all = episode.outcome == Outcome::Acted
        && !episode.actions.is_empty()
        && episode.actions.iter().all(|a| a.done && !a.changed)
        && episode.reaction != Some(Reaction::Undone);
    all.then(|| {
        episode
            .actions
            .iter()
            .map(|a| {
                let input = serde_json::from_str(&a.input)
                    .unwrap_or_else(|_| Value::String(a.input.clone()));
                (a.verb.as_str(), input)
            })
            .collect()
    })
}

/// The words of an ask as conventions compare them: lowercase, without
/// the punctuation that ends a sentence or quotes a word. Signs such as
/// the minus in "volume -10" are part of what was asked.
fn ask_words(text: &str) -> String {
    let words: Vec<String> = ask_tokens(text).into_iter().map(|(_, key)| key).collect();
    words.join(" ")
}

/// The words of an ask, each as the user said it and as conventions
/// compare it, in order.
pub(crate) fn ask_tokens(text: &str) -> Vec<(String, String)> {
    let around = |c: char| ".,;:!?¿¡…\"'“”‘’«»()[]".contains(c);
    text.split_whitespace()
        .map(|w| w.trim_matches(around))
        .filter(|w| !w.is_empty())
        .map(|w| (w.to_owned(), w.to_lowercase()))
        .collect()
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
    let alone = Conventions {
        writing: vec![convention.clone()],
        acting: Vec::new(),
    };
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
    use crate::Action;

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
            by_convention: false,
            by_routine: false,
            reaction: Some(reaction),
            check: None,
            tokens: crate::Tokens::default(),
            pace: Default::default(),
            answer: None,
            trail: crate::Trail::default(),
        }
    }

    fn edited(app: &str, said: &str, to: &str) -> Episode {
        let to = to.into();
        dictated(app, said, Reaction::Edited { to }, 1)
    }

    fn acted(app: &str, said: &str, runs: &[(&str, &str)], days_ago: u64) -> Episode {
        let actions = runs
            .iter()
            .map(|(verb, input)| Action {
                verb: (*verb).into(),
                input: (*input).into(),
                report: "Done.".into(),
                done: true,
                changed: false,
            })
            .collect();
        Episode {
            asked: true,
            outcome: Outcome::Acted,
            actions,
            reaction: None,
            ..dictated(app, said, Reaction::Accepted, days_ago)
        }
    }

    fn runs(conventions: &Conventions, asked: &str) -> Option<Vec<(String, String)>> {
        conventions.acting(asked).map(|c| c.runs.clone())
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

    const NEXT: [(&str, &str); 1] = [("media", r#"{"act":"next"}"#)];

    #[test]
    fn an_ask_answered_alike_in_two_apps_runs_without_the_model() {
        let episodes = [
            acted("Code", "Next song.", &NEXT, 2),
            acted(
                "Chrome",
                "next song",
                &[("media", r#"{ "act": "next" }"#)],
                1,
            ),
        ];
        let conventions = Conventions::learn(&episodes, NOW);
        let convention = conventions.acting("NEXT  song!").expect("a convention");
        assert_eq!(convention.said, "next song");
        assert_eq!(
            convention.runs,
            [("media".into(), r#"{ "act": "next" }"#.into())]
        );
        assert_eq!(convention.saves, 2);
        assert_eq!(runs(&conventions, "next"), None);
        assert!(conventions.iter().next().is_none());
    }

    #[test]
    fn signs_are_part_of_an_ask() {
        let lower = [("volume", r#"{"change":-10}"#)];
        let episodes = [
            acted("Code", "volume 10", &[("volume", r#"{"level":10}"#)], 2),
            acted("Chrome", "Volume 10.", &[("volume", r#"{"level":10}"#)], 1),
            acted("Code", "volume -10", &lower, 2),
            acted("Chrome", "\u{201c}volume -10\u{201d}", &lower, 1),
        ];
        let conventions = Conventions::learn(&episodes, NOW);
        assert_eq!(
            runs(&conventions, "volume -10?"),
            Some(vec![("volume".into(), lower[0].1.into())])
        );
        assert_eq!(runs(&conventions, "volume +10"), None);
    }

    #[test]
    fn an_ask_answered_in_one_app_only_may_have_read_the_app() {
        let episodes = [
            acted("Code", "next song", &NEXT, 2),
            acted("Code", "next song", &NEXT, 1),
        ];
        assert_eq!(runs(&Conventions::learn(&episodes, NOW), "next song"), None);
    }

    #[test]
    fn one_other_answer_rules_an_ask_out() {
        let alike = || {
            vec![
                acted("Code", "next song", &NEXT, 3),
                acted("Chrome", "next song", &NEXT, 2),
            ]
        };
        let pause = [("media", r#"{"act":"pause"}"#)];
        let mut failed = acted("Mail", "next song", &NEXT, 1);
        failed.actions[0].done = false;
        let mut words = dictated("Mail", "next song", Reaction::Accepted, 1);
        words.asked = true;
        for other in [acted("Mail", "next song", &pause, 1), failed, words] {
            let mut episodes = alike();
            episodes.push(other);
            assert_eq!(runs(&Conventions::learn(&episodes, NOW), "next song"), None);
        }
        let alike = Conventions::learn(&alike(), NOW);
        assert_eq!(runs(&alike, "next song").map(|r| r.len()), Some(1));
    }

    #[test]
    fn what_a_routine_ran_teaches_nothing() {
        let mut episodes = vec![
            acted("Code", "next song", &NEXT, 3),
            acted("Chrome", "next song", &NEXT, 2),
        ];
        for episode in &mut episodes {
            episode.by_routine = true;
        }
        assert_eq!(runs(&Conventions::learn(&episodes, NOW), "next song"), None);
    }

    #[test]
    fn several_actions_are_run_in_their_order() {
        let both = [
            ("appearance", r#"{"dark":true}"#),
            ("volume", r#"{"level":20,"muted":false}"#),
        ];
        let reordered = [
            ("appearance", r#"{"dark":true}"#),
            ("volume", r#"{"muted":false,"level":20}"#),
        ];
        let episodes = [
            acted("Code", "night", &both, 2),
            acted("Chrome", "night", &reordered, 1),
        ];
        let conventions = Conventions::learn(&episodes, NOW);
        let verbs: Vec<String> = runs(&conventions, "night")
            .unwrap()
            .into_iter()
            .map(|(verb, _)| verb)
            .collect();
        assert_eq!(verbs, ["appearance", "volume"]);
        let swapped = [both[1], both[0]];
        let episodes = [
            acted("Code", "night", &both, 2),
            acted("Chrome", "night", &swapped, 1),
        ];
        assert_eq!(runs(&Conventions::learn(&episodes, NOW), "night"), None);
    }

    #[test]
    fn what_a_convention_answered_is_no_evidence_so_it_expires() {
        let mut episodes = vec![
            acted("Code", "next song", &NEXT, 120),
            acted("Chrome", "next song", &NEXT, 100),
        ];
        for days_ago in [3, 2, 1] {
            let mut ran = acted("Mail", "next song", &NEXT, days_ago);
            ran.by_convention = true;
            ran.app = Some(format!("App {days_ago}"));
            episodes.push(ran);
        }
        assert_eq!(runs(&Conventions::learn(&episodes, NOW), "next song"), None);
    }

    #[test]
    fn a_convention_that_failed_gives_the_ask_back_to_the_model() {
        let spotify = [("open-app", r#"{"name":"Spotify"}"#)];
        let mut episodes = vec![
            acted("Code", "open spotify", &spotify, 3),
            acted("Chrome", "open spotify", &spotify, 2),
        ];
        let mut ran = acted("Mail", "Open Spotify", &spotify, 1);
        ran.by_convention = true;
        episodes.push(ran.clone());
        assert!(runs(&Conventions::learn(&episodes, NOW), "open spotify").is_some());
        ran.actions[0].done = false;
        ran.outcome = Outcome::Failed("There is no app called Spotify.".into());
        episodes.push(ran);
        assert_eq!(
            runs(&Conventions::learn(&episodes, NOW), "open spotify"),
            None
        );
    }

    #[test]
    fn an_undone_action_rules_its_ask_out() {
        let alike = vec![
            acted("Code", "next song", &NEXT, 3),
            acted("Chrome", "next song", &NEXT, 2),
        ];
        for by_convention in [false, true] {
            let mut undone = acted("Mail", "next song", &NEXT, 1);
            undone.by_convention = by_convention;
            undone.reaction = Some(Reaction::Undone);
            let mut episodes = alike.clone();
            episodes.push(undone);
            assert_eq!(runs(&Conventions::learn(&episodes, NOW), "next song"), None);
        }
    }

    #[test]
    fn an_answer_in_words_rules_an_ask_out() {
        let mut read = acted("Mail", "next song", &[], 1);
        read.outcome = Outcome::Answered("Nothing is playing.".into());
        let episodes = [
            acted("Code", "next song", &NEXT, 3),
            acted("Chrome", "next song", &NEXT, 2),
            read,
        ];
        assert_eq!(runs(&Conventions::learn(&episodes, NOW), "next song"), None);
    }

    /// Prints how long learning from a busy log takes:
    /// `cargo test --release -p trice-core -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement"]
    fn how_long_learning_takes() {
        let apps = ["Code", "Chrome", "Slack", "Mail", "Word"];
        let asks = [
            "next song",
            "a bit quieter",
            "dark mode",
            "open spotify",
            "pause",
        ];
        let episodes: Vec<Episode> = (0..5_000u64)
            .map(|i| {
                let app = apps[(i % 5) as usize];
                let days_ago = i % 80;
                match i % 5 {
                    0 => {
                        let app = apps[(i / 25 % 5) as usize];
                        acted(app, asks[(i / 5 % 5) as usize], &NEXT, days_ago)
                    }
                    1 | 3 => {
                        let said = format!("ask tries about report {i} before Friday");
                        let to = said.replace("tries", "Trice");
                        dictated(app, &said, Reaction::Edited { to }, days_ago)
                    }
                    _ => {
                        let said = format!("the meeting about report {i} moved to Friday");
                        dictated(app, &said, Reaction::Accepted, days_ago)
                    }
                }
            })
            .collect();
        let started = std::time::Instant::now();
        let conventions = Conventions::learn(&episodes, NOW);
        println!(
            "learning from {} episodes: {:?}; {} for dictation, {} for asks",
            episodes.len(),
            started.elapsed(),
            conventions.iter().count(),
            conventions.actions().count()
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
