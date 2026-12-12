//! Texts as words: the unit reactions and conventions compare.

use std::ops::Range;

/// A word of a text.
pub(crate) struct Word {
    /// Where the word stands in its text, punctuation included.
    pub(crate) at: Range<usize>,
    /// Where its core stands: the word without the punctuation around it.
    pub(crate) core: Range<usize>,
    /// The core, which is what words compare by. Case counts, so a
    /// corrected capital is a change.
    pub(crate) key: String,
}

/// The words of `text`, split at whitespace.
pub(crate) fn words(text: &str) -> Vec<Word> {
    let punctuation = |c: char| !c.is_alphanumeric();
    text.split_whitespace()
        .map(|word| {
            let start = word.as_ptr() as usize - text.as_ptr() as usize;
            let lead = word.len() - word.trim_start_matches(punctuation).len();
            let key = word.trim_matches(punctuation);
            Word {
                at: start..start + word.len(),
                core: start + lead..start + lead + key.len(),
                key: key.to_owned(),
            }
        })
        .collect()
}

/// How many words must be added, removed or replaced to turn `a` into `b`.
pub(crate) fn changes(a: &[Word], b: &[Word]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (diagonal + usize::from(x.key != y.key))
                .min(above + 1)
                .min(row[j] + 1);
            diagonal = above;
        }
    }
    row[b.len()]
}

/// The stretches where `a` and `b` differ, between the words they share,
/// as pairs of index ranges into `a` and `b`. One side of a pair may be
/// empty, where words were only added or only removed.
pub(crate) fn differences(a: &[Word], b: &[Word]) -> Vec<(Range<usize>, Range<usize>)> {
    // table[i][j]: the changes that turn a[..i] into b[..j].
    let mut table = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in table.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in table[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let replace = table[i - 1][j - 1] + usize::from(a[i - 1].key != b[j - 1].key);
            table[i][j] = replace.min(table[i - 1][j] + 1).min(table[i][j - 1] + 1);
        }
    }
    // Walk back from the end, closing a stretch at every shared word.
    let mut stretches = Vec::new();
    let (mut i, mut j) = (a.len(), b.len());
    let mut open: Option<(usize, usize)> = None;
    while i > 0 || j > 0 {
        let shared =
            i > 0 && j > 0 && a[i - 1].key == b[j - 1].key && table[i][j] == table[i - 1][j - 1];
        if shared {
            if let Some((end_a, end_b)) = open.take() {
                stretches.push((i..end_a, j..end_b));
            }
            i -= 1;
            j -= 1;
            continue;
        }
        open.get_or_insert((i, j));
        if i > 0 && j > 0 && table[i][j] == table[i - 1][j - 1] + 1 {
            i -= 1;
            j -= 1;
        } else if i > 0 && table[i][j] == table[i - 1][j] + 1 {
            i -= 1;
        } else {
            j -= 1;
        }
    }
    if let Some((end_a, end_b)) = open {
        stretches.push((0..end_a, 0..end_b));
    }
    stretches.reverse();
    stretches
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_keeps_its_place_and_drops_its_punctuation() {
        let text = "Hi, (Sam) don't";
        let found = words(text);
        let keys: Vec<&str> = found.iter().map(|w| w.key.as_str()).collect();
        assert_eq!(keys, ["Hi", "Sam", "don't"]);
        assert_eq!(&text[found[1].at.clone()], "(Sam)");
        assert_eq!(&text[found[1].core.clone()], "Sam");
    }

    #[test]
    fn changes_count_words() {
        let a = words("I use tries every day");
        assert_eq!(changes(&a, &words("I use Trice every day")), 1);
        assert_eq!(changes(&a, &words("I use tries every day.")), 0);
        assert_eq!(changes(&a, &words("")), 5);
    }

    #[test]
    fn differences_are_the_stretches_between_shared_words() {
        let a = words("ask open ai about the tries roadmap");
        let b = words("ask OpenAI about the Trice roadmap today");
        assert_eq!(
            differences(&a, &b),
            [(1..3, 1..2), (5..6, 4..5), (7..7, 6..7)]
        );
    }
}
