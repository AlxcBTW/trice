use std::fmt;

use crate::{Episode, Outcome, Reaction, Verdict};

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
    /// Median time from the end of the request to the end of the work, in
    /// episodes in which Trice acted, in milliseconds.
    pub acting_median_ms: Option<u64>,
    /// 90th percentile of the same, in milliseconds.
    pub acting_p90_ms: Option<u64>,
    /// Episodes Trice checked itself and found done.
    pub checked_done: usize,
    /// Episodes Trice checked itself and found not done.
    pub checked_not_done: usize,
    /// Episodes whose check could not tell.
    pub checked_unsure: usize,
    /// Median tokens the model read per episode that asked it.
    pub input_median: Option<u64>,
    /// Median tokens it wrote per such episode.
    pub output_median: Option<u64>,
    /// The share of all tokens read that came from the service's cache.
    pub cached_share: Option<f64>,
    /// Median time the model calls of a request took, in milliseconds.
    pub model_median_ms: Option<u64>,
    /// Median over requests of the average time to a model call's first
    /// words or named verb, in milliseconds.
    pub first_token_median_ms: Option<u64>,
    /// Median time the verbs of a request took, in milliseconds.
    pub tools_median_ms: Option<u64>,
    /// Median time of the check, in requests that had one, in milliseconds.
    pub check_median_ms: Option<u64>,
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
        // Speed and words count dictation only: an answer the user asked
        // for and then put into their app counts the time they read it.
        let dictated: Vec<&&Episode> = inserted.iter().filter(|e| !e.asked).collect();
        let mut latencies: Vec<u64> = dictated.iter().map(|e| e.latency_ms).collect();
        latencies.sort_unstable();
        let words: usize = dictated.iter().map(|e| e.words()).sum();
        let mut acting: Vec<u64> = episodes
            .iter()
            .filter(|e| e.outcome == Outcome::Acted)
            .map(|e| e.latency_ms)
            .collect();
        acting.sort_unstable();
        let asked: Vec<&Episode> = episodes.iter().filter(|e| !e.tokens.is_empty()).collect();
        let median = |count: fn(&Episode) -> u64| {
            let mut counts: Vec<u64> = asked.iter().map(|e| count(e)).collect();
            counts.sort_unstable();
            percentile(&counts, 0.5)
        };
        let input: u64 = asked.iter().map(|e| e.tokens.input).sum();
        let cached: u64 = asked.iter().map(|e| e.tokens.cached).sum();
        let paced: Vec<&Episode> = episodes.iter().filter(|e| !e.pace.is_empty()).collect();
        let pace_median = |of: &[&Episode], count: fn(&Episode) -> u64| {
            let mut counts: Vec<u64> = of.iter().map(|e| count(e)).collect();
            counts.sort_unstable();
            percentile(&counts, 0.5)
        };
        let checking: Vec<&Episode> = paced
            .iter()
            .copied()
            .filter(|e| e.pace.check_ms > 0)
            .collect();
        let checked = |wanted: Verdict| {
            episodes
                .iter()
                .filter(|e| e.check.as_ref().is_some_and(|c| c.verdict == wanted))
                .count()
        };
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
            words_per_insert: (!dictated.is_empty()).then(|| words as f64 / dictated.len() as f64),
            accepted: reacted(|r| *r == Reaction::Accepted),
            edited: reacted(|r| matches!(r, Reaction::Edited { .. })),
            undone: reacted(|r| *r == Reaction::Undone),
            acting_median_ms: percentile(&acting, 0.5),
            acting_p90_ms: percentile(&acting, 0.9),
            checked_done: checked(Verdict::Done),
            checked_not_done: checked(Verdict::NotDone),
            checked_unsure: checked(Verdict::Unsure),
            input_median: median(|e| e.tokens.input),
            output_median: median(|e| e.tokens.output),
            cached_share: (input > 0).then(|| cached as f64 / input as f64),
            model_median_ms: pace_median(&paced, |e| e.pace.model_ms),
            first_token_median_ms: pace_median(&paced, |e| {
                e.pace.first_token_ms / u64::from(e.pace.turns.max(1))
            }),
            tools_median_ms: pace_median(&paced, |e| e.pace.tools_ms),
            check_median_ms: pace_median(&checking, |e| e.pace.check_ms),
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
            _ => writeln!(f, "Release to text: no dictation yet")?,
        }
        if let (Some(median), Some(p90)) = (self.acting_median_ms, self.acting_p90_ms) {
            writeln!(
                f,
                "Request to done: median {median} ms, 90th percentile {p90} ms"
            )?;
        }
        let checked = self.checked_done + self.checked_not_done + self.checked_unsure;
        if checked > 0 {
            writeln!(
                f,
                "Checked by Trice: done {}, not done {}, could not tell {} ({:.0}% done)",
                self.checked_done,
                self.checked_not_done,
                self.checked_unsure,
                100.0 * self.checked_done as f64 / checked as f64
            )?;
        }
        if let (Some(input), Some(output)) = (self.input_median, self.output_median) {
            let cached = self.cached_share.unwrap_or_default();
            writeln!(
                f,
                "Tokens per request: median {input} read ({:.0}% from the cache), {output} written",
                100.0 * cached
            )?;
        }
        if let (Some(model), Some(first), Some(tools)) = (
            self.model_median_ms,
            self.first_token_median_ms,
            self.tools_median_ms,
        ) {
            let seconds = |ms: u64| format!("{:.1} s", ms as f64 / 1000.0);
            write!(
                f,
                "Time per request: model {} (first token {}), tools {}",
                seconds(model),
                seconds(first),
                seconds(tools)
            )?;
            if let Some(check) = self.check_median_ms {
                write!(f, ", check {}", seconds(check))?;
            }
            writeln!(f)?;
        }
        if let Some(words) = self.words_per_insert {
            writeln!(f, "Words per dictation: {words:.1}")?;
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
            by_routine: false,
            reaction: None,
            check: None,
            tokens: crate::Tokens::default(),
            pace: crate::Pace::default(),
            answer: None,
            trail: crate::Trail::default(),
        }
    }

    #[test]
    fn release_to_text_counts_dictation_only() {
        let dictated = episode(
            200,
            "see you at eight",
            Outcome::Inserted("see you at eight".into()),
        );
        // An answer the user read in the panel and then put into their app.
        let read = Episode {
            asked: true,
            held_ms: 0,
            ..episode(
                23_000,
                "how do I say thanks in Dutch",
                Outcome::Inserted("Dank je wel".into()),
            )
        };
        let summary = Summary::of(&[dictated, read]);
        assert_eq!(summary.inserted, 2);
        assert_eq!(summary.latency_median_ms, Some(200));
        assert_eq!(summary.latency_p90_ms, Some(200));
        assert_eq!(summary.words_per_insert, Some(4.0));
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
    fn checks_time_and_tokens_are_counted_apart() {
        let checked = |latency_ms, verdict| Episode {
            check: Some(crate::Check {
                verdict,
                why: String::new(),
            }),
            tokens: crate::Tokens {
                input: latency_ms,
                cached: latency_ms / 2,
                output: 100,
            },
            ..episode(latency_ms, "do it", Outcome::Acted)
        };
        let summary = Summary::of(&[
            checked(3_000, Verdict::Done),
            checked(5_000, Verdict::Done),
            checked(9_000, Verdict::NotDone),
            episode(100, "a", Outcome::Inserted("a".into())),
        ]);
        assert_eq!(
            (
                summary.checked_done,
                summary.checked_not_done,
                summary.checked_unsure
            ),
            (2, 1, 0)
        );
        assert_eq!(summary.acting_median_ms, Some(5_000));
        assert_eq!(summary.latency_median_ms, Some(100));
        let shown = summary.to_string();
        assert!(
            shown.contains("Checked by Trice: done 2, not done 1, could not tell 0 (67% done)")
        );
        assert!(shown.contains("Request to done: median 5000 ms"));
        assert!(
            shown
                .contains("Tokens per request: median 5000 read (50% from the cache), 100 written")
        );
    }

    #[test]
    fn the_time_of_a_request_is_split_into_model_tools_and_check() {
        let paced = |model_ms, check_ms| Episode {
            pace: crate::Pace {
                turns: 2,
                first_token_ms: 4_000,
                model_ms,
                tools_ms: 3_400,
                check_ms,
                ..crate::Pace::default()
            },
            ..episode(1, "do it", Outcome::Acted)
        };
        let summary = Summary::of(&[
            paced(10_000, 0),
            paced(14_200, 6_000),
            paced(20_000, 8_000),
            episode(100, "a", Outcome::Inserted("a".into())),
        ]);
        assert_eq!(summary.model_median_ms, Some(14_200));
        assert_eq!(summary.first_token_median_ms, Some(2_000));
        assert_eq!(summary.check_median_ms, Some(6_000));
        assert!(summary.to_string().contains(
            "Time per request: model 14.2 s (first token 2.0 s), tools 3.4 s, check 6.0 s"
        ));
        assert_eq!(Summary::of(&[]).model_median_ms, None);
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
