//! Verbs grown from learned paths (ADR 0031).
//!
//! A path that has run on its own and held up may also be called by the
//! model inside a larger job. The verb is made of the path alone: its
//! steps are the path's steps, its inputs are the path's slots, and its
//! name and description come from the request the path answers. Nothing in
//! it is new, so it can never do more than its steps did when they were
//! checked; the contract Trice derives from it (in `trice-verbs`) is the
//! union of what the steps may do.

use std::collections::BTreeSet;

use serde_json::{Map, Value, json};

use super::{LearnedPath, LearnedPaths, MOST_SLOT_WORDS, Piece, Status};
use crate::convention::ask_tokens;

/// The most grown verbs offered with one request.
pub const MOST_OFFERED: usize = 4;

/// The longest a text slot is, in characters.
const MOST_SLOT_CHARS: usize = 80;

/// Request words shorter than this say nothing about what is asked.
const MEANINGFUL: usize = 3;

/// A verb grown from a learned path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grown {
    path: LearnedPath,
    name: String,
}

impl Grown {
    /// The learned path it was grown from, by its id.
    pub fn path(&self) -> u64 {
        self.path.id
    }

    /// The name the model calls it by.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// What it does and when to call it, for the model: the request it
    /// answers and the steps it takes.
    pub fn does(&self) -> String {
        let steps = self.path.steps_said().join(", then ");
        format!(
            "Does what the user asks for as \u{201c}{}\u{201d}: {steps}. Trice learned these steps \
             from its own checked work; call this instead of the steps when a job includes this request.",
            self.path.said()
        )
    }

    /// The input it takes, as JSON Schema: one field for each slot, and
    /// nothing where the runs showed no slot.
    pub fn input(&self) -> Value {
        let mut properties = Map::new();
        for slot in &self.path.slots {
            let (kind, how) = match slot.number {
                true => ("number", "The number the user said"),
                false => ("string", "The words the user said, up to four"),
            };
            properties.insert(
                slot.name.clone(),
                json!({"type": kind, "description": format!("{how} for {}.", slot.name)}),
            );
        }
        let required: Vec<&str> = self.path.slots.iter().map(|s| s.name.as_str()).collect();
        json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        })
    }

    /// The verbs of its steps, in order.
    pub fn steps(&self) -> impl Iterator<Item = &str> {
        self.path.steps.iter().map(|step| step.verb.as_str())
    }

    /// The verbs to run and their inputs, for a call with `given`, JSON as
    /// `input` describes it. An error says what is wrong with the call.
    pub fn inputs(&self, given: &str) -> Result<Vec<(String, String)>, String> {
        let given = match given.trim() {
            "" => Value::Null,
            text => {
                serde_json::from_str(text).map_err(|e| format!("the input is not JSON: {e}"))?
            }
        };
        let fields = match &given {
            Value::Null => Map::new(),
            Value::Object(fields) => fields.clone(),
            _ => return Err("the input must be a JSON object".into()),
        };
        if let Some(unknown) = fields
            .keys()
            .find(|k| !self.path.slots.iter().any(|s| &s.name == *k))
        {
            return Err(format!("{unknown} is not an input of {}", self.name));
        }
        let mut bound = Vec::new();
        for slot in &self.path.slots {
            let value = fields
                .get(&slot.name)
                .ok_or_else(|| format!("{} needs {}", self.name, slot.name))?;
            bound.push(match (slot.number, value) {
                (true, Value::Number(n)) if n.as_f64().is_some_and(f64::is_finite) => value.clone(),
                (false, Value::String(text)) => Value::String(words(text, &slot.name)?),
                (true, _) => return Err(format!("{} must be a number", slot.name)),
                (false, _) => return Err(format!("{} must be text", slot.name)),
            });
        }
        Ok(self
            .path
            .steps
            .iter()
            .map(|step| (step.verb.clone(), self.path.input(step, &bound).to_string()))
            .collect())
    }
}

/// `text` as a slot takes it: a few plain words.
fn words(text: &str, name: &str) -> Result<String, String> {
    let text = text.trim();
    let count = text.split_whitespace().count();
    let plain = !text.chars().any(char::is_control);
    if (1..=MOST_SLOT_WORDS).contains(&count) && text.chars().count() <= MOST_SLOT_CHARS && plain {
        Ok(text.to_owned())
    } else {
        Err(format!(
            "{name} must be one to {MOST_SLOT_WORDS} plain words the user said"
        ))
    }
}

impl LearnedPath {
    /// The name its verb has: the words of the request, and the path's id
    /// so that a call in the log always names the same path.
    pub(super) fn verb(&self) -> String {
        let words: Vec<String> = self
            .template
            .iter()
            .filter_map(|piece| match piece {
                Piece::Word(word) => Some(
                    word.chars()
                        .filter(char::is_ascii_alphanumeric)
                        .collect::<String>(),
                ),
                Piece::Slot(_) => None,
            })
            .filter(|word| !word.is_empty())
            .collect();
        let said: String = words.join("_").chars().take(40).collect();
        format!("learned_{said}_{:06x}", self.id & 0xff_ffff)
    }

    /// Whether the model may call it: it runs on its own, and the user has
    /// never undone anything it did.
    pub(super) fn grows(&self) -> bool {
        self.status == Status::Active && self.evidence.undone == 0
    }
}

impl LearnedPaths {
    /// The verbs to offer the model for `request`, asked in `app` which
    /// runs from `build`: the grown verbs of paths that run on their own,
    /// that fit the app or the request's words, the best fitting first and
    /// at most `MOST_OFFERED`.
    pub fn grown(&self, request: &str, app: Option<&str>, build: Option<&str>) -> Vec<Grown> {
        let said: BTreeSet<String> = ask_tokens(request)
            .into_iter()
            .map(|(_, key)| key)
            .collect();
        let mut fitting: Vec<(usize, bool, usize, &LearnedPath)> = self
            .paths
            .iter()
            .filter(|path| path.grows())
            .filter(|path| match (&path.build, build) {
                (Some(known), Some(now)) => known == now,
                _ => true,
            })
            .filter_map(|path| {
                let shared = path
                    .template
                    .iter()
                    .filter(|piece| {
                        matches!(piece, Piece::Word(w) if w.chars().count() >= MEANINGFUL && said.contains(w))
                    })
                    .count();
                let here = path.app.is_none() || path.app.as_deref() == app;
                (here || shared > 0).then_some((shared, here, path.evidence.ran, path))
            })
            .collect();
        fitting.sort_by_key(|(shared, here, ran, path)| {
            (
                std::cmp::Reverse(*shared),
                std::cmp::Reverse(*here),
                std::cmp::Reverse(*ran),
                path.id,
            )
        });
        let named: Vec<(String, &LearnedPath)> = fitting
            .into_iter()
            .map(|(.., path)| (path.verb(), path))
            .collect();
        // Two paths of one name would be told apart by nothing.
        let alone = |name: &String| named.iter().filter(|(other, _)| other == name).count() == 1;
        named
            .iter()
            .filter(|(name, _)| alone(name))
            .take(MOST_OFFERED)
            .map(|(name, path)| Grown {
                path: (*path).clone(),
                name: name.clone(),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::Arg;
    use super::*;
    use crate::ledger::{Entry, What};
    use crate::{Action, Episode, Outcome, Reaction, Rules, Taint, Tokens, Trail};

    const DAY: u64 = 24 * 60 * 60 * 1000;
    const NOW: u64 = 100 * DAY;

    fn acts(verb: &str) -> bool {
        matches!(verb, "open-app" | "media" | "volume")
    }

    fn rules() -> Rules<'static> {
        Rules {
            acts: &acts,
            alone: &acts,
        }
    }

    fn asked(app: &str, text: &str, calls: &[(&str, &str)], days: u64) -> Episode {
        Episode {
            started_at_ms: NOW - days * DAY,
            held_ms: 0,
            latency_ms: 4_000,
            app: Some(app.into()),
            asked: true,
            text: text.into(),
            outcome: Outcome::Acted,
            actions: calls
                .iter()
                .map(|(verb, input)| Action {
                    verb: (*verb).into(),
                    input: (*input).into(),
                    report: "ok".into(),
                    done: true,
                    changed: false,
                })
                .collect(),
            by_convention: false,
            by_routine: false,
            pace: Default::default(),
            reaction: None,
            check: None,
            tokens: Tokens::default(),
            answer: None,
            trail: Trail {
                taint: Some(Taint::Clean),
                ..Trail::default()
            },
        }
    }

    /// Two runs of "open X and play" in `app`, a day apart from each other
    /// and long enough ago.
    fn open_and_play(app: &str) -> Vec<Episode> {
        let run = |name: &str, days| {
            asked(
                app,
                &format!("open {name} and play"),
                &[
                    ("open-app", &format!(r#"{{"name":"{name}"}}"#)),
                    ("media", r#"{"act":"play"}"#),
                ],
                days,
            )
        };
        vec![run("Spotify", 20), run("Tidal", 19)]
    }

    /// What the ledger says of every path of `episodes` once each has
    /// earned its place: watched the model three times and been promoted.
    fn promoted(episodes: &[Episode]) -> Vec<Entry> {
        let (paths, mut ledger) = LearnedPaths::learn(episodes, &[], NOW - 10 * DAY, &rules());
        for path in paths.iter() {
            let at_ms = NOW - 5 * DAY;
            let mut say = |what| {
                ledger.push(Entry {
                    at_ms,
                    path: path.id(),
                    what,
                })
            };
            say(What::Shadowing);
            for episode in 1..=3 {
                say(What::Agreed { episode });
            }
            say(What::Promoted);
        }
        ledger
    }

    fn learn(episodes: &[Episode], ledger: &[Entry]) -> LearnedPaths {
        LearnedPaths::learn(episodes, ledger, NOW, &rules()).0
    }

    #[test]
    fn a_promoted_path_becomes_a_verb_named_and_described_from_its_request() {
        let episodes = open_and_play("Spotify");
        let paths = learn(&episodes, &promoted(&episodes));
        let offered = paths.grown("play something", Some("Spotify"), None);
        assert_eq!(offered.len(), 1);
        let verb = &offered[0];
        assert!(
            verb.name().starts_with("learned_open_and_play_"),
            "{}",
            verb.name()
        );
        assert!(verb.name().len() <= 64);
        let does = verb.does();
        assert!(does.contains("open {name} and play"), "{does}");
        assert!(does.contains("open-app with name {name}"), "{does}");
        assert_eq!(verb.steps().collect::<Vec<_>>(), ["open-app", "media"]);
        assert!(
            paths
                .to_string()
                .contains(&format!("as the verb {}", verb.name()))
        );
    }

    #[test]
    fn only_what_differed_across_the_runs_is_a_parameter() {
        let episodes = open_and_play("Spotify");
        let paths = learn(&episodes, &promoted(&episodes));
        let verb = &paths.grown("open it", Some("Spotify"), None)[0];
        let input = verb.input();
        // The app differed; "play" did not, so it is no field.
        assert_eq!(input["properties"].as_object().unwrap().len(), 1);
        assert_eq!(input["properties"]["name"]["type"], "string");
        assert_eq!(input["required"], serde_json::json!(["name"]));
        assert_eq!(input["additionalProperties"], false);
        assert_eq!(
            verb.inputs(r#"{"name":"Deezer"}"#).unwrap(),
            vec![
                ("open-app".into(), r#"{"name":"Deezer"}"#.into()),
                ("media".into(), r#"{"act":"play"}"#.into())
            ]
        );
    }

    #[test]
    fn a_number_that_differed_is_a_number_field() {
        let a = asked(
            "Spotify",
            "volume to 30",
            &[("volume", r#"{"level":30}"#)],
            20,
        );
        let b = asked(
            "Spotify",
            "volume to 55",
            &[("volume", r#"{"level":55}"#)],
            19,
        );
        let episodes = [a, b];
        let paths = learn(&episodes, &promoted(&episodes));
        let verb = &paths.grown("volume", Some("Spotify"), None)[0];
        assert_eq!(verb.input()["properties"]["level"]["type"], "number");
        assert!(
            verb.inputs(r#"{"level":"loud"}"#)
                .unwrap_err()
                .contains("number")
        );
        assert_eq!(
            verb.inputs(r#"{"level":10}"#).unwrap()[0].1,
            r#"{"level":10}"#
        );
    }

    #[test]
    fn a_call_gives_slots_only_plain_words_and_nothing_else() {
        let episodes = open_and_play("Spotify");
        let paths = learn(&episodes, &promoted(&episodes));
        let verb = &paths.grown("open it", Some("Spotify"), None)[0];
        for bad in [
            "",
            "{}",
            r#"{"name":""}"#,
            r#"{"name":"a b c d e"}"#,
            r#"{"name":"two\nlines"}"#,
            r#"{"name":5}"#,
            r#"{"name":"Tidal","extra":"x"}"#,
            "[1]",
        ] {
            assert!(verb.inputs(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_verb_without_slots_takes_no_input() {
        let episodes = open_and_play("Spotify");
        let paths = learn(&episodes, &promoted(&episodes));
        let mut verb = paths.grown("open it", Some("Spotify"), None).remove(0);
        verb.path.slots.clear();
        verb.path.steps.truncate(1);
        verb.path.steps[0].args = vec![(vec!["name".into()], Arg::Constant("Spotify".into()))];
        assert_eq!(verb.input()["properties"].as_object().unwrap().len(), 0);
        assert_eq!(verb.inputs("{}").unwrap().len(), 1);
        assert_eq!(verb.inputs("").unwrap().len(), 1);
        assert!(verb.inputs(r#"{"name":"x"}"#).is_err());
    }

    #[test]
    fn candidates_and_paths_still_watching_are_not_offered() {
        let episodes = open_and_play("Spotify");
        assert!(
            learn(&episodes, &[])
                .grown("open", Some("Spotify"), None)
                .is_empty()
        );
        let mut ledger = promoted(&episodes);
        ledger.truncate(ledger.len() - 2);
        assert!(
            learn(&episodes, &ledger)
                .grown("open", Some("Spotify"), None)
                .is_empty()
        );
    }

    #[test]
    fn the_offered_set_is_small_and_fits_the_app_or_the_request() {
        let mut episodes = open_and_play("Spotify");
        episodes.extend(open_and_play("Mail"));
        let paths = learn(&episodes, &promoted(&episodes));
        assert_eq!(paths.len(), 2);
        // Asked in Mail: only the path learned there, for any words.
        let here = paths.grown("anything", Some("Mail"), None);
        assert_eq!(here.len(), 1);
        // Elsewhere, words of a path's request bring it in.
        assert_eq!(paths.grown("please play it", Some("Notes"), None).len(), 2);
        assert!(paths.grown("write a poem", Some("Notes"), None).is_empty());
    }

    #[test]
    fn the_set_never_exceeds_its_cap() {
        // The same request learned in more apps than may be offered.
        let episodes: Vec<Episode> = (0..MOST_OFFERED + 2)
            .flat_map(|n| open_and_play(&format!("App{n}")))
            .collect();
        let paths = learn(&episodes, &promoted(&episodes));
        assert!(paths.len() > MOST_OFFERED);
        let offered = paths.grown("open it and play", Some("Notes"), None);
        assert_eq!(offered.len(), MOST_OFFERED);
    }

    #[test]
    fn a_verb_the_user_undid_is_no_longer_offered_and_its_path_goes_back_to_watching() {
        let episodes = open_and_play("Spotify");
        let ledger = promoted(&episodes);
        let name = learn(&episodes, &ledger).grown("x", Some("Spotify"), None)[0]
            .name()
            .to_owned();
        let mut job = asked(
            "Notes",
            "open Deezer and play, then write a note",
            &[("open-app", r#"{"name":"Deezer"}"#)],
            0,
        );
        job.actions[0].verb = name;
        job.started_at_ms = NOW - 1000;
        let mut ledger = ledger;
        ledger.iter_mut().for_each(|e| e.at_ms = NOW - 5 * DAY);
        // The call held up: it counts as a run of the path, in any app.
        let paths = learn(&[episodes.clone(), vec![job.clone()]].concat(), &ledger);
        assert_eq!(paths.get(1).unwrap().evidence().ran, 1);
        assert_eq!(paths.get(1).unwrap().status(), Status::Active);
        // The user undid the job: the path loses standing and the verb goes.
        job.reaction = Some(Reaction::Undone);
        let paths = learn(&[episodes.clone(), vec![job.clone()]].concat(), &ledger);
        assert_eq!(paths.get(1).unwrap().status(), Status::Shadow);
        assert!(paths.grown("x", Some("Spotify"), None).is_empty());
    }

    #[test]
    fn a_failed_call_loses_standing_too() {
        let episodes = open_and_play("Spotify");
        let mut ledger = promoted(&episodes);
        ledger.iter_mut().for_each(|e| e.at_ms = NOW - 5 * DAY);
        let name = learn(&episodes, &ledger).grown("x", Some("Spotify"), None)[0]
            .name()
            .to_owned();
        let mut job = asked(
            "Notes",
            "do things",
            &[("open-app", r#"{"name":"Deezer"}"#)],
            0,
        );
        job.actions[0].verb = name;
        job.actions[0].done = false;
        job.started_at_ms = NOW - 1000;
        let paths = learn(&[episodes, vec![job]].concat(), &ledger);
        assert_eq!(paths.get(1).unwrap().status(), Status::Shadow);
        assert!(paths.get(1).unwrap().evidence().demoted > 0);
    }

    #[test]
    fn forgetting_the_path_drops_the_verb() {
        let episodes = open_and_play("Spotify");
        let mut ledger = promoted(&episodes);
        let paths = learn(&episodes, &ledger);
        ledger.push(paths.forget(1, NOW).unwrap());
        let later: Vec<Episode> = vec![];
        assert!(
            learn(&later, &ledger)
                .grown("x", Some("Spotify"), None)
                .is_empty()
        );
        // Its sources are excluded from learning, so it cannot return.
        assert!(learn(&episodes, &ledger).is_empty());
    }
}
