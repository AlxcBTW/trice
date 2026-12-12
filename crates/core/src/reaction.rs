//! Judging a reaction from the field the text went into.
//!
//! Trice observes only during a gesture (ADR 0003), so it learns what the
//! user did with inserted text at the next press in the same field: the
//! text is still there, changed, or gone. See ADR 0008.

use std::ops::Range;

use crate::Reaction;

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

/// A word: the form words are compared in, and where it stands in its text.
struct Word {
    key: String,
    at: Range<usize>,
}

/// The words of `text`. Words compare regardless of case and of the
/// punctuation around them.
fn words(text: &str) -> Vec<Word> {
    text.split_whitespace()
        .map(|word| {
            let start = word.as_ptr() as usize - text.as_ptr() as usize;
            Word {
                key: word
                    .trim_matches(|c: char| !c.is_alphanumeric())
                    .to_lowercase(),
                at: start..start + word.len(),
            }
        })
        .collect()
}

/// Finds the stretch of `field` that `inserted` turns into with the fewest
/// word changes (one added, removed or replaced), by aligning it with every
/// stretch at once (Sellers, 1980). Returns the changes and the stretch, as
/// indices into `field`.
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
        if changes < best.0 {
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
    fn words_compare_without_case_or_punctuation() {
        assert_eq!(judge("send it today", "Send it today!"), Reaction::Accepted);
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
