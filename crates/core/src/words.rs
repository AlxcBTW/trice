//! Texts as words: the unit reactions and conventions compare.

use std::ops::Range;

/// The largest alignment worth computing, in table cells: two stretches
/// of about 2 000 changed words each.
const MOST_CELLS: usize = 4_000_000;

/// A word of a text.
pub(crate) struct Word {
    /// Where the word stands in its text, punctuation included.
    pub(crate) at: Range<usize>,
    /// Where its core stands: the word without the punctuation around it.
    pub(crate) core: Range<usize>,
    /// What the word compares by: its core, with the apostrophes and
    /// hyphens that apps curl or lengthen made plain. Case counts, so a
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
            let core = word.trim_matches(punctuation);
            Word {
                at: start..start + word.len(),
                core: start + lead..start + lead + core.len(),
                key: core.chars().map(plain).collect(),
            }
        })
        .collect()
}

/// A typographic apostrophe or hyphen as typed on a keyboard.
fn plain(c: char) -> char {
    match c {
        '\u{2018}' | '\u{2019}' | '\u{02bc}' => '\'',
        '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2013}' | '\u{2014}' => '-',
        c => c,
    }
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

/// One step that turns `a` into `b`, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// `a[i]` is `b[j]`.
    Same(usize, usize),
    /// `a[i]` became `b[j]`.
    Replaced(usize, usize),
    /// `a[i]` was removed.
    Removed(usize),
    /// `b[j]` was added.
    Added(usize),
}

/// The fewest steps that turn `a` into `b`. The words both texts start and
/// end with are matched first, so a small edit in a long text stays cheap;
/// `None` when what lies between is too large to align.
pub(crate) fn align(a: &[Word], b: &[Word]) -> Option<Vec<Step>> {
    let same = |i: usize, j: usize| a[i].key == b[j].key;
    let shortest = a.len().min(b.len());
    let head = (0..shortest).take_while(|&k| same(k, k)).count();
    let tail = (0..shortest - head)
        .take_while(|&k| same(a.len() - 1 - k, b.len() - 1 - k))
        .count();
    let (x, y) = (head..a.len() - tail, head..b.len() - tail);
    if (x.len() + 1).saturating_mul(y.len() + 1) > MOST_CELLS {
        return None;
    }

    // table[i][k]: the changes that turn the first i words of a's middle
    // into the first k of b's.
    let mut table = vec![vec![0usize; y.len() + 1]; x.len() + 1];
    for (i, row) in table.iter_mut().enumerate() {
        row[0] = i;
    }
    for (k, cell) in table[0].iter_mut().enumerate() {
        *cell = k;
    }
    for i in 1..=x.len() {
        for k in 1..=y.len() {
            let replace =
                table[i - 1][k - 1] + usize::from(!same(x.start + i - 1, y.start + k - 1));
            table[i][k] = replace.min(table[i - 1][k] + 1).min(table[i][k - 1] + 1);
        }
    }

    // Walk back from the end; a word kept or replaced goes before one
    // removed or added, so edits pair up where they can.
    let mut middle = Vec::with_capacity(x.len() + y.len());
    let (mut i, mut k) = (x.len(), y.len());
    while i > 0 || k > 0 {
        if i > 0 && k > 0 {
            let (ai, bk) = (x.start + i - 1, y.start + k - 1);
            if table[i][k] == table[i - 1][k - 1] + usize::from(!same(ai, bk)) {
                middle.push(match same(ai, bk) {
                    true => Step::Same(ai, bk),
                    false => Step::Replaced(ai, bk),
                });
                i -= 1;
                k -= 1;
                continue;
            }
        }
        if i > 0 && table[i][k] == table[i - 1][k] + 1 {
            middle.push(Step::Removed(x.start + i - 1));
            i -= 1;
        } else {
            middle.push(Step::Added(y.start + k - 1));
            k -= 1;
        }
    }
    middle.reverse();

    let start = (0..head).map(|k| Step::Same(k, k));
    let end = (0..tail).map(|k| Step::Same(a.len() - tail + k, b.len() - tail + k));
    Some(start.chain(middle).chain(end).collect())
}

/// The stretches where `a` and `b` differ, between the words they share,
/// as pairs of index ranges into `a` and `b`. One side of a pair may be
/// empty, where words were only added or only removed.
pub(crate) fn differences(a: &[Word], b: &[Word]) -> Vec<(Range<usize>, Range<usize>)> {
    let Some(steps) = align(a, b) else {
        return vec![(0..a.len(), 0..b.len())];
    };
    let mut stretches = Vec::new();
    let mut open: Option<(Range<usize>, Range<usize>)> = None;
    let (mut i, mut j) = (0, 0);
    for step in steps {
        if let Step::Same(..) = step {
            stretches.extend(open.take());
        } else {
            let (x, y) = open.get_or_insert((i..i, j..j));
            if matches!(step, Step::Replaced(..) | Step::Removed(_)) {
                x.end += 1;
            }
            if matches!(step, Step::Replaced(..) | Step::Added(_)) {
                y.end += 1;
            }
        }
        match step {
            Step::Same(..) | Step::Replaced(..) => (i, j) = (i + 1, j + 1),
            Step::Removed(_) => i += 1,
            Step::Added(_) => j += 1,
        }
    }
    stretches.extend(open);
    stretches
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_keeps_its_place_and_drops_its_punctuation() {
        let text = "Hi, (Sam) don\u{2019}t";
        let found = words(text);
        let keys: Vec<&str> = found.iter().map(|w| w.key.as_str()).collect();
        assert_eq!(keys, ["Hi", "Sam", "don't"]);
        assert_eq!(&text[found[1].at.clone()], "(Sam)");
        assert_eq!(&text[found[1].core.clone()], "Sam");
        assert_eq!(&text[found[2].core.clone()], "don\u{2019}t");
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

    #[test]
    fn an_alignment_turns_one_text_into_the_other() {
        let a = words("one two three four five six");
        let b = words("zero one two 3 four six");
        let steps = align(&a, &b).unwrap();
        let edits = steps.iter().filter(|s| !matches!(s, Step::Same(..)));
        assert_eq!(edits.count(), changes(&a, &b));
        assert_eq!(steps.first(), Some(&Step::Added(0)));
        assert!(steps.contains(&Step::Replaced(2, 3)));
        assert!(steps.contains(&Step::Removed(4)));
    }
}
