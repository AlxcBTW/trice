use std::collections::BTreeMap;
use std::fmt;

use crate::{Entry, Episode, Outcome, What};

/// The fewest requests of one kind that show a curve, early and recent.
const FEWEST_FOR_CURVE: usize = 4;

/// How well Trice does each kind of request, and whether that improves as
/// it learns (ADR 0026).
///
/// A request is verified when Trice acted, every action was done, the user
/// did not undo them, and where Trice checked the result it found it done
/// (ADR 0019). Cost is counted over every request of the kind, failures
/// included, per verified success, so a failure makes the kind dearer.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Curve {
    families: Vec<Family>,
}

#[derive(Debug, Clone, PartialEq)]
struct Family {
    name: String,
    all: Window,
    by_path: usize,
    handed: usize,
    /// The first and the last half of the requests, when there are enough.
    halves: Option<(Window, Window)>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Window {
    requests: usize,
    verified: usize,
    ms: u64,
    tokens: u64,
}

impl Window {
    fn of(episodes: &[&Episode]) -> Self {
        Self {
            requests: episodes.len(),
            verified: episodes.iter().filter(|e| e.verified()).count(),
            ms: episodes.iter().map(|e| e.latency_ms).sum(),
            tokens: episodes
                .iter()
                .map(|e| e.tokens.input + e.tokens.output)
                .sum(),
        }
    }

    fn rate(&self) -> f64 {
        100.0 * self.verified as f64 / self.requests.max(1) as f64
    }

    /// Seconds and tokens per verified success.
    fn cost(&self) -> Option<(f64, u64)> {
        (self.verified > 0).then(|| {
            (
                self.ms as f64 / 1000.0 / self.verified as f64,
                self.tokens / self.verified as u64,
            )
        })
    }

    fn said(&self) -> String {
        match self.cost() {
            Some((seconds, tokens)) => format!(
                "{:.0}% verified, {seconds:.1} s and {tokens} tokens per success",
                self.rate()
            ),
            None => format!("{:.0}% verified", self.rate()),
        }
    }
}

/// The kind of request an episode is, if it is one: the verbs it ran, in
/// order, or answering in words.
fn family(episode: &Episode) -> Option<String> {
    if !episode.asked {
        return None;
    }
    let verbs: Vec<&str> = (episode.actions.iter())
        .map(|a| a.verb.as_str())
        .filter(|verb| !crate::part::is_marker(verb))
        .collect();
    match (&episode.outcome, verbs.is_empty()) {
        (Outcome::Acted | Outcome::Failed(_), false) => Some(verbs.join(" > ")),
        (Outcome::Answered(_) | Outcome::Inserted(_), true) => Some("answer in words".into()),
        (Outcome::Failed(_), true) => Some("unfinished".into()),
        _ => None,
    }
}

impl Curve {
    /// Measures `episodes`, with the hand-offs the ledger `entries` record.
    pub fn of(episodes: &[Episode], entries: &[Entry]) -> Self {
        let mut kinds: BTreeMap<String, Vec<&Episode>> = BTreeMap::new();
        for episode in episodes {
            if let Some(kind) = family(episode) {
                kinds.entry(kind).or_default().push(episode);
            }
        }
        let handoffs: Vec<u64> = entries
            .iter()
            .filter_map(|entry| match entry.what {
                What::Handoff { episode } => Some(episode),
                _ => None,
            })
            .collect();
        let families = kinds
            .into_iter()
            .map(|(name, mut all)| {
                all.sort_by_key(|e| e.started_at_ms);
                let by_path = all.iter().filter(|e| e.trail.path.is_some()).count();
                let failed_runs = all
                    .iter()
                    .filter(|e| e.trail.path.is_some() && !e.verified())
                    .count();
                let handed = failed_runs
                    + all
                        .iter()
                        .filter(|e| handoffs.contains(&e.started_at_ms))
                        .count();
                let halves = (all.len() >= FEWEST_FOR_CURVE).then(|| {
                    let half = all.len() / 2;
                    (
                        Window::of(&all[..half]),
                        Window::of(&all[all.len() - half..]),
                    )
                });
                Family {
                    name,
                    all: Window::of(&all),
                    by_path,
                    handed,
                    halves,
                }
            })
            .collect();
        Self { families }
    }

    /// Whether there is nothing to measure.
    pub fn is_empty(&self) -> bool {
        self.families.is_empty()
    }
}

impl fmt::Display for Curve {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "By kind of request (verified: done, by Trice's check or the verb's own read-back, and not undone):"
        )?;
        for family in &self.families {
            let all = &family.all;
            write!(
                f,
                "\n  {}: {} requests, {}, {} ran by a learned path, {} handed to the model",
                family.name,
                all.requests,
                all.said(),
                family.by_path,
                family.handed
            )?;
            if let Some((early, recent)) = &family.halves {
                write!(
                    f,
                    "\n    first {}: {}; last {}: {}",
                    early.requests,
                    early.said(),
                    recent.requests,
                    recent.said()
                )?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, Check, Tokens, Trail, Verdict};

    fn run(at: u64, latency_ms: u64, tokens: u64, done: bool, path: bool) -> Episode {
        Episode {
            started_at_ms: at,
            held_ms: 0,
            latency_ms,
            app: None,
            asked: true,
            text: "open it".into(),
            outcome: Outcome::Acted,
            actions: vec![Action {
                verb: "open-app".into(),
                input: "{}".into(),
                report: String::new(),
                done,
                changed: false,
            }],
            by_convention: path,
            by_routine: false,
            pace: Default::default(),
            reaction: None,
            check: None,
            tokens: Tokens {
                input: tokens,
                cached: 0,
                output: 0,
            },
            answer: None,
            trail: Trail {
                path: path.then_some(1),
                ..Trail::default()
            },
        }
    }

    #[test]
    fn a_family_shows_success_cost_paths_and_the_curve() {
        let mut episodes = vec![
            run(1, 6_000, 3_000, true, false),
            run(2, 6_000, 3_000, false, false),
            run(3, 1_000, 0, true, true),
            run(4, 1_000, 0, true, true),
        ];
        episodes[2].check = Some(Check {
            verdict: Verdict::Done,
            why: String::new(),
        });
        let handoff = Entry {
            at_ms: 5,
            path: 1,
            what: What::Handoff { episode: 1 },
        };
        let shown = Curve::of(&episodes, &[handoff]).to_string();
        assert!(
            shown.contains(
                "open-app: 4 requests, 75% verified, 4.7 s and 2000 tokens per success, \
             2 ran by a learned path, 1 handed to the model"
            ),
            "{shown}"
        );
        assert!(
            shown.contains(
                "first 2: 50% verified, 12.0 s and 6000 tokens per success; \
             last 2: 100% verified, 1.0 s and 0 tokens per success"
            ),
            "{shown}"
        );
    }

    #[test]
    fn an_undone_or_unchecked_run_is_not_a_success_and_dictation_is_no_request() {
        let mut undone = run(1, 1_000, 0, true, false);
        undone.reaction = Some(crate::Reaction::Undone);
        let mut dictated = run(2, 1_000, 0, true, false);
        dictated.asked = false;
        let shown = Curve::of(&[undone, dictated], &[]).to_string();
        assert!(
            shown.contains("open-app: 1 requests, 0% verified, 0 ran"),
            "{shown}"
        );
        assert!(!shown.contains("first"));
        assert!(Curve::of(&[], &[]).is_empty());
    }

    #[test]
    fn a_failed_path_run_counts_as_a_handoff() {
        let shown = Curve::of(&[run(1, 100, 0, false, true)], &[]).to_string();
        assert!(shown.contains("1 handed to the model"), "{shown}");
    }
}
