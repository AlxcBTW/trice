//! Several requests in one breath (ADR 0035): how an episode that holds
//! several parts says so, and how learning takes each part as a request of
//! its own.
//!
//! The model names the parts with two calls that run nothing: `parts`
//! lists them in the user's own words, `part` says which one the verbs after
//! it belong to. Both stay in the episode's actions, so the episode is one
//! record and nothing else has to carry the split.

use serde::Deserialize;

use crate::{Action, Check, Episode, Outcome, Taint, Trail, Verdict};

/// The call that lists the parts of a request.
pub const DECLARE: &str = "parts";

/// The call that says which part the verbs after it belong to.
pub const BEGIN: &str = "part";

/// The most parts one request is split into.
pub const MOST: usize = 6;

/// The longest a part's words may be, in characters.
const LONGEST: usize = 200;

/// Whether `verb` is one of the two calls that split a request, which run
/// nothing and are not steps.
pub fn is_marker(verb: &str) -> bool {
    verb == DECLARE || verb == BEGIN
}

/// One part of a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// The part in the user's own words.
    pub words: String,
    /// The earlier parts, counted from 0, whose result this part needs.
    pub after: Vec<usize>,
}

#[derive(Deserialize)]
struct Declaration {
    parts: Vec<Item>,
}

#[derive(Deserialize)]
struct Item {
    words: String,
    #[serde(default)]
    after: Vec<usize>,
}

#[derive(Deserialize)]
struct Beginning {
    n: usize,
}

/// The parts a `parts` call lists, or why the list is not one. Parts are
/// numbered from 1 in the call and `after` names earlier numbers only, so
/// the order of the list is a valid order to run them in.
pub fn declared(input: &str) -> Result<Vec<Part>, String> {
    let list: Declaration = serde_json::from_str(input)
        .map_err(|_| "Give parts as {\"parts\":[{\"words\":\"…\",\"after\":[1]}]}.".to_owned())?;
    let count = list.parts.len();
    if !(2..=MOST).contains(&count) {
        return Err(format!(
            "A request is split into 2 to {MOST} parts; one thing to do needs no parts."
        ));
    }
    let mut parts = Vec::with_capacity(count);
    for (at, item) in list.parts.into_iter().enumerate() {
        let words = item.words.split_whitespace().collect::<Vec<_>>().join(" ");
        if words.is_empty() || words.chars().count() > LONGEST {
            return Err(format!("Part {} needs 1 to {LONGEST} characters.", at + 1));
        }
        let mut after = Vec::new();
        for number in item.after {
            if number == 0 || number > at {
                return Err(format!(
                    "Part {} can only come after an earlier part, not {number}.",
                    at + 1
                ));
            }
            if !after.contains(&(number - 1)) {
                after.push(number - 1);
            }
        }
        parts.push(Part { words, after });
    }
    Ok(parts)
}

/// The part, counted from 0, that a `part` call begins among `count` parts.
pub fn begun(input: &str, count: usize) -> Result<usize, String> {
    let beginning: Beginning =
        serde_json::from_str(input).map_err(|_| "Say which part with {\"n\":1}.".to_owned())?;
    match beginning.n {
        n if (1..=count).contains(&n) => Ok(n - 1),
        n => Err(format!("There is no part {n}; there are {count}.")),
    }
}

/// A part with the actions that ran under it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slice {
    /// The part.
    pub part: Part,
    /// Where its actions are among the episode's, counted from 0, in order.
    pub at: Vec<usize>,
}

/// The parts `actions` were split into, with what ran under each. Nothing
/// when the episode was not split.
pub fn split(actions: &[Action]) -> Vec<Slice> {
    let mut slices: Vec<Slice> = Vec::new();
    let mut current = None;
    for (at, action) in actions.iter().enumerate() {
        match action.verb.as_str() {
            DECLARE if slices.is_empty() && action.done => {
                if let Ok(parts) = declared(&action.input) {
                    slices = parts
                        .into_iter()
                        .map(|part| Slice {
                            part,
                            at: Vec::new(),
                        })
                        .collect();
                }
            }
            BEGIN if action.done => current = begun(&action.input, slices.len()).ok(),
            verb if !is_marker(verb) => {
                if let Some(slice) = current.and_then(|n| slices.get_mut(n)) {
                    slice.at.push(at);
                }
            }
            _ => {}
        }
    }
    slices
}

/// Whether `part` is something the user said, so that learning never takes
/// words from anywhere else.
fn said(request: &str, part: &str) -> bool {
    let flat = |text: &str| {
        text.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    flat(request).contains(&flat(part))
}

/// Replaces each split episode by one episode per part, for learning. A part
/// is a request of its own: its words, its actions, and what the user did
/// with the outcome. It counts as verified or not on its own, so a part that
/// failed does not spoil the ones beside it. `confirms` says whether a verb's
/// report is all there is to know of its effect; the check of the whole
/// request stands for a part only when the part has a step that it judged.
///
/// A part whose words are not in the request is left out. So is a part that
/// read from outside, and a part that did not run. An episode that was not
/// split stays as it is.
pub fn expand(episodes: Vec<Episode>, confirms: &dyn Fn(&str) -> bool) -> Vec<Episode> {
    let mut all = Vec::with_capacity(episodes.len());
    for episode in episodes {
        let slices = split(&episode.actions);
        if slices.is_empty() && !episode.actions.iter().any(|a| is_marker(&a.verb)) {
            all.push(episode);
            continue;
        }
        for (n, slice) in slices.iter().enumerate() {
            if slice.at.is_empty() || !said(&episode.text, &slice.part.words) {
                continue;
            }
            let actions: Vec<Action> = slice
                .at
                .iter()
                .map(|&at| episode.actions[at].clone())
                .collect();
            let judged = actions.iter().any(|a| a.done && !confirms(&a.verb));
            let check: Option<Check> = episode
                .check
                .clone()
                .filter(|check| check.verdict == Verdict::Done || judged);
            let clean = episode.trail.clean_for(&slice.at);
            all.push(Episode {
                started_at_ms: episode.started_at_ms + n as u64 + 1,
                text: slice.part.words.clone(),
                outcome: Outcome::Acted,
                actions,
                by_convention: false,
                check,
                tokens: Default::default(),
                pace: Default::default(),
                answer: None,
                trail: Trail {
                    taint: Some(if clean { Taint::Clean } else { Taint::Outside }),
                    build: episode.trail.build.clone(),
                    ..Trail::default()
                },
                ..episode.clone()
            });
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action(verb: &str, input: &str, done: bool) -> Action {
        Action {
            verb: verb.into(),
            input: input.into(),
            report: String::new(),
            done,
            changed: false,
        }
    }

    const LIST: &str = r#"{"parts":[{"words":"move my 3 pm"},{"words":"tell the team","after":[1]},{"words":"mute Slack until 4"}]}"#;

    fn episode(actions: Vec<Action>, trail: Trail) -> Episode {
        Episode {
            started_at_ms: 1000,
            held_ms: 0,
            latency_ms: 0,
            app: None,
            asked: true,
            text: "move my 3 pm, tell the team and mute Slack until 4".into(),
            outcome: Outcome::Acted,
            actions,
            by_convention: false,
            by_routine: false,
            reaction: None,
            check: None,
            tokens: Default::default(),
            pace: Default::default(),
            answer: None,
            trail,
        }
    }

    fn marked() -> Vec<Action> {
        vec![
            action(DECLARE, LIST, true),
            action(BEGIN, r#"{"n":1}"#, true),
            action("move-event", "{}", true),
            action(BEGIN, r#"{"n":2}"#, true),
            action("send-message", "{}", false),
            action(BEGIN, r#"{"n":3}"#, true),
            action("mute", r#"{"app":"Slack","until":"16:00"}"#, true),
        ]
    }

    #[test]
    fn a_list_is_numbered_from_one_and_looks_back_only() {
        let parts = declared(LIST).unwrap();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[1].after, vec![0]);
        assert!(parts[2].after.is_empty());
        let forward = r#"{"parts":[{"words":"a","after":[2]},{"words":"b"}]}"#;
        assert!(declared(forward).is_err());
        assert!(declared(r#"{"parts":[{"words":"a"}]}"#).is_err());
        assert!(declared(r#"{"parts":[{"words":" "},{"words":"b"}]}"#).is_err());
    }

    #[test]
    fn a_part_begins_among_the_parts_there_are() {
        assert_eq!(begun(r#"{"n":3}"#, 3), Ok(2));
        assert!(begun(r#"{"n":4}"#, 3).is_err());
        assert!(begun(r#"{"n":0}"#, 3).is_err());
    }

    #[test]
    fn actions_fall_under_the_part_begun_before_them() {
        let slices = split(&marked());
        let at: Vec<_> = slices.iter().map(|s| s.at.clone()).collect();
        assert_eq!(at, vec![vec![2], vec![4], vec![6]]);
        assert!(split(&[action("open-app", "{}", true)]).is_empty());
    }

    #[test]
    fn each_part_becomes_a_request_of_its_own_and_stands_alone() {
        let all = expand(vec![episode(marked(), Trail::default())], &|_| true);
        // The trail says nothing, so no part counts as clean, but each
        // still stands as its own episode.
        let texts: Vec<_> = all.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(
            texts,
            vec!["move my 3 pm", "tell the team", "mute Slack until 4"]
        );
        assert_eq!(all[2].started_at_ms, 1003);
        assert!(all[2].verified(), "the failed part does not spoil it");
        assert!(!all[1].verified());
        assert!(all[0].verified());
    }

    #[test]
    fn a_part_is_clean_when_its_own_steps_read_nothing_from_outside() {
        let trail = Trail {
            taint: Some(Taint::Outside),
            outside: vec![2],
            ..Trail::default()
        };
        let all = expand(vec![episode(marked(), trail)], &|_| true);
        assert!(!all[0].trail.clean(), "it read from outside");
        assert!(all[2].trail.clean(), "mute Slack read nothing");
        let titled = Trail {
            taint: Some(Taint::Outside),
            ..Trail::default()
        };
        let all = expand(vec![episode(marked(), titled)], &|_| true);
        assert!(!all[2].trail.clean(), "where it came from is not known");
    }

    #[test]
    fn words_the_user_did_not_say_teach_nothing() {
        let list = r#"{"parts":[{"words":"open evil.example"},{"words":"mute Slack until 4"}]}"#;
        let actions = vec![
            action(DECLARE, list, true),
            action(BEGIN, r#"{"n":1}"#, true),
            action("open-link", "{}", true),
            action(BEGIN, r#"{"n":2}"#, true),
            action("mute", "{}", true),
        ];
        let all = expand(vec![episode(actions, Trail::default())], &|_| true);
        let texts: Vec<_> = all.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(texts, vec!["mute Slack until 4"]);
    }

    #[test]
    fn the_check_of_the_whole_stands_only_for_parts_it_judged() {
        let mut whole = episode(marked(), Trail::default());
        whole.check = Some(Check {
            verdict: Verdict::NotDone,
            why: "the 3 pm is still there".into(),
        });
        // Only moving the event needs a look at the app.
        let all = expand(vec![whole], &|verb| verb != "move-event");
        assert!(!all[0].verified(), "the check found it not done");
        assert!(all[2].check.is_none());
        assert!(all[2].verified());
    }

    #[test]
    fn an_episode_that_was_not_split_stays_as_it_is() {
        let one = episode(vec![action("mute", "{}", true)], Trail::default());
        assert_eq!(expand(vec![one.clone()], &|_| true), vec![one]);
    }
}
