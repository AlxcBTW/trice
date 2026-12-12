//! Judging a reaction from the field the text went into.
//!
//! Trice observes only during a gesture (ADR 0003), so it learns what the
//! user did with inserted text at the next press in the same field: the
//! text is still there, changed, or gone. See ADR 0008.

use std::ops::Range;

use crate::Reaction;
use crate::words::{Word, words};

/// Judges what the user did with `inserted`, given the text of the field
/// it went into as that field reads now.
///
/// The text counts as edited while at most half of its words changed; the
/// edit is the stretch of the field it became, exactly as the user left
/// it. The work grows with the product of both lengths in words.
pub fn judge(inserted: &str, field: &str) -> Reaction {
    let wanted = words(inserted);
    let found = words(field);
    let (changes, stretch) = closest(&wanted, &found);
    if changes == 0 {
        return Reaction::Accepted;
    }
    let first = found.get(stretch.start);
    let last = stretch.end.checked_sub(1).and_then(|end| found.get(end));
    match (first, last) {
        (Some(first), Some(last)) if changes * 2 <= wanted.len() => Reaction::Edited {
            to: field[first.at.start..last.at.end].to_owned(),
        },
        _ => Reaction::Undone,
    }
}

/// Finds the stretch of `field` that `inserted` turns into with the fewest
/// word changes (one added, removed or replaced), by aligning it with every
/// stretch at once (Sellers, 1980). Returns the changes and the stretch, as
/// indices into `field`.
///
/// Where an end word of `inserted` could have been replaced or removed at
/// the same cost, it counts as replaced: a corrected word at either end of
/// a dictation stays part of the edit.
fn closest(inserted: &[Word], field: &[Word]) -> (usize, Range<usize>) {
    // row[j]: the fewest changes that turn the inserted words so far into
    // a stretch of the field ending before word j, and where it starts.
    let mut row: Vec<(usize, usize)> = (0..=field.len()).map(|j| (0, j)).collect();
    for (i, word) in inserted.iter().enumerate() {
        let mut next = Vec::with_capacity(row.len());
        next.push((i + 1, 0));
        for (j, other) in field.iter().enumerate() {
            let replaced = (row[j].0 + usize::from(word.key != other.key), row[j].1);
            let removed = (row[j + 1].0 + 1, row[j + 1].1);
            let added = (next[j].0 + 1, next[j].1);
            let best = [replaced, removed, added]
                .into_iter()
                .min_by_key(|&(changes, _)| changes)
                .unwrap_or(replaced);
            next.push(best);
        }
        row = next;
    }
    let mut best = (usize::MAX, 0..0);
    for (end, (changes, start)) in row.into_iter().enumerate() {
        let longer = changes == best.0 && start == best.1.start && end == best.1.end + 1;
        if changes < best.0 || longer {
            best = (changes, start..end);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    const SENT: &str = "Thursday at 3 works for me.";

    #[test]
    fn text_still_there_was_accepted() {
        let field = "Hi Sam,\nThursday at 3 works for me.\nBest";
        assert_eq!(judge(SENT, field), Reaction::Accepted);
    }

    #[test]
    fn changed_text_was_edited_and_the_edit_is_kept_as_written() {
        let field = "Hi Sam,\nThursday at 4\nworks for me.\nBest";
        assert_eq!(
            judge(SENT, field),
            Reaction::Edited {
                to: "Thursday at 4\nworks for me.".into()
            }
        );
    }

    #[test]
    fn a_shortened_text_was_edited() {
        assert_eq!(
            judge(SENT, "Thursday works for me."),
            Reaction::Edited {
                to: "Thursday works for me.".into()
            }
        );
    }

    #[test]
    fn text_that_is_gone_was_undone() {
        assert_eq!(judge(SENT, "Hi Sam, see you soon."), Reaction::Undone);
        assert_eq!(judge(SENT, ""), Reaction::Undone);
        assert_eq!(judge("Yes", "No"), Reaction::Undone);
    }

    #[test]
    fn words_compare_without_punctuation_but_with_case() {
        assert_eq!(judge("send it today", "send it today!"), Reaction::Accepted);
        assert_eq!(
            judge("I use tries daily", "I use Tries daily"),
            Reaction::Edited {
                to: "I use Tries daily".into()
            }
        );
    }

    #[test]
    fn a_corrected_word_at_either_end_belongs_to_the_edit() {
        assert_eq!(
            judge("send it to Bob", "send it to Rob"),
            Reaction::Edited {
                to: "send it to Rob".into()
            }
        );
        assert_eq!(
            judge(
                "meet Bob and Sue at noon",
                "So meet Bob and Sue at five. Bye"
            ),
            Reaction::Edited {
                to: "meet Bob and Sue at five.".into()
            }
        );
        assert_eq!(
            judge("Bob will send it", "Rob will send it"),
            Reaction::Edited {
                to: "Rob will send it".into()
            }
        );
    }

    #[test]
    fn typographic_quotes_and_dashes_are_no_edit() {
        assert_eq!(
            judge(
                "I don't know the follow-up",
                "I don\u{2019}t know the follow\u{2011}up"
            ),
            Reaction::Accepted
        );
    }

    #[test]
    fn the_closest_of_several_stretches_is_found() {
        let field = "Thursday is fine. Later: Thursday at 3 work for me. Thanks";
        assert_eq!(
            judge(SENT, field),
            Reaction::Edited {
                to: "Thursday at 3 work for me.".into()
            }
        );
    }
}
