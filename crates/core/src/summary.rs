use std::fmt;

use crate::{Episode, Outcome, Reaction};

/// What the log says about how well the gesture works.
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    /// All episodes.
    pub episodes: usize,
    /// Episodes whose text landed.
    pub inserted: usize,
    /// Episodes in which Trice did what was asked with verbs.
    pub acted: usize,
    /// Answers in words the user read without inserting them.
    pub answered: usize,
    /// Episodes in which nothing was recognised.
    pub empty: usize,
    /// Presses too short to be a gesture.
    pub aborted: usize,
    /// Episodes that failed.
    pub failed: usize,
    /// Median time from key release to inserted text, in milliseconds.
    pub latency_median_ms: Option<u64>,
    /// 90th percentile of the same, in milliseconds.
    pub latency_p90_ms: Option<u64>,
    /// Average words per inserted episode.
    pub words_per_insert: Option<f64>,
    /// Inserted episodes the user kept as they were.
    pub accepted: usize,
    /// Inserted episodes the user changed afterwards.
    pub edited: usize,
    /// Inserted episodes the user removed.
    pub undone: usize,
}

impl Summary {
    /// Summarises `episodes`.
    pub fn of(episodes: &[Episode]) -> Self {
        let count =
            |wanted: fn(&Outcome) -> bool| episodes.iter().filter(|e| wanted(&e.outcome)).count();
        let inserted: Vec<&Episode> = episodes
            .iter()
            .filter(|e| matches!(e.outcome, Outcome::Inserted(_)))
            .collect();
        let mut latencies: Vec<u64> = inserted.iter().map(|e| e.latency_ms).collect();
        latencies.sort_unstable();
        let words: usize = inserted.iter().map(|e| e.words()).sum();
        let reacted = |wanted: fn(&Reaction) -> bool| {
            inserted
                .iter()
                .filter(|e| e.reaction.as_ref().is_some_and(wanted))
                .count()
        };

        Self {
            episodes: episodes.len(),
            inserted: inserted.len(),
            acted: count(|o| *o == Outcome::Acted),
            answered: count(|o| matches!(o, Outcome::Answered(_))),
            empty: count(|o| *o == Outcome::Empty),
            aborted: count(|o| *o == Outcome::Aborted),
            failed: count(|o| matches!(o, Outcome::Failed(_))),
            latency_median_ms: percentile(&latencies, 0.5),
            latency_p90_ms: percentile(&latencies, 0.9),
            words_per_insert: (!inserted.is_empty()).then(|| words as f64 / inserted.len() as f64),
            accepted: reacted(|r| *r == Reaction::Accepted),
            edited: reacted(|r| matches!(r, Reaction::Edited { .. })),
            undone: reacted(|r| *r == Reaction::Undone),
        }
    }
}

/// Nearest-rank percentile of sorted values.
fn percentile(sorted: &[u64], p: f64) -> Option<u64> {
    if sorted.is_empty() {
        return None;
    }
    let rank = (p * sorted.len() as f64).ceil() as usize;
    sorted.get(rank.max(1) - 1).copied()
}

impl fmt::Display for Summary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "Episodes: {} (inserted {}, answered {}, acted {}, empty {}, aborted {}, failed {})",
            self.episodes,
            self.inserted,
            self.answered,
            self.acted,
            self.empty,
            self.aborted,
            self.failed
        )?;
        match (self.latency_median_ms, self.latency_p90_ms) {
            (Some(median), Some(p90)) => writeln!(
                f,
                "Release to text: median {median} ms, 90th percentile {p90} ms"
            )?,
            _ => writeln!(f, "Release to text: no inserted episodes yet")?,
        }
        if let Some(words) = self.words_per_insert {
            writeln!(f, "Words per inserted episode: {words:.1}")?;
        }
        if self.inserted > 0 {
            let unknown = self.inserted - self.accepted - self.edited - self.undone;
            write!(
                f,
                "Reactions: accepted {}, edited {}, undone {}, not seen yet {unknown}",
                self.accepted, self.edited, self.undone
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn episode(latency_ms: u64, text: &str, outcome: Outcome) -> Episode {
        Episode {
            started_at_ms: 0,
            held_ms: 1_000,
            latency_ms,
            app: None,
            asked: false,
            text: text.into(),
            outcome,
            actions: Vec::new(),
            by_convention: false,
            reaction: None,
        }
    }

    #[test]
    fn an_empty_log_has_no_latency() {
        let summary = Summary::of(&[]);
        assert_eq!(summary.episodes, 0);
        assert_eq!(summary.latency_median_ms, None);
        assert_eq!(summary.words_per_insert, None);
    }

    #[test]
    fn counts_each_outcome() {
        let summary = Summary::of(&[
            episode(100, "one two", Outcome::Inserted("one two".into())),
            episode(0, "", Outcome::Empty),
            episode(0, "", Outcome::Aborted),
            episode(0, "", Outcome::Failed("x".into())),
        ]);
        assert_eq!(
            (
                summary.inserted,
                summary.empty,
                summary.aborted,
                summary.failed
            ),
            (1, 1, 1, 1)
        );
    }

    #[test]
    fn latency_counts_only_inserted_episodes() {
        let mut episodes: Vec<Episode> = (1..=10)
            .map(|i| episode(i * 100, "a b c", Outcome::Inserted("a b c".into())))
            .collect();
        episodes.push(episode(9_999, "", Outcome::Failed("slow".into())));

        let summary = Summary::of(&episodes);
        assert_eq!(summary.latency_median_ms, Some(500));
        assert_eq!(summary.latency_p90_ms, Some(900));
        assert_eq!(summary.words_per_insert, Some(3.0));
    }
}
