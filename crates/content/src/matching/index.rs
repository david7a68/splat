//! The words of a list of documents, for a [`Typed`] search that ranks only the documents the
//! search can match, never the whole list.
//!
//! A document is a name and a text, in lower case. [`Typed`] matches a document in three ways, and
//! the index finds each one's documents without reading a document:
//!
//! - the search as typed, anywhere in the name or the text (`name_rank`, `with_text`): each run
//!   of letters and digits in it lies inside one word of the document, so the documents of the
//!   words that hold the run ([`WordIndex::suffixes`]); a search of marks only (`-`, `(`) reads
//!   the documents that have each mark;
//! - each typed word as a word, the start of a word, or a word a small typo away (`fit`,
//!   `best_in_set`): the documents of the words in the typed word's prefix range, and of the
//!   words within its typo limit, found by one walk of the sorted words that leaves out every
//!   run of words whose shared start is already too far (`typo_words`).
//!
//! [`WordIndex::holding_phrase`] gives the documents for a plain `contains` filter the same way.
//!
//! What the index gives is a superset of the documents that match: the caller ranks each with
//! its own rule, so the results and their order are the rule's.
use super::{Typed, typos_allowed, words};
use std::collections::HashMap;

/// See the module's words.
#[derive(Default)]
pub struct WordIndex {
    /// How many documents the index was made for.
    len: usize,
    /// Every different word of the documents, sorted.
    words: Vec<Box<str>>,
    /// Each word's documents, in order.
    docs: Vec<Box<[u32]>>,
    /// How many documents the words before each word have, summed (one more entry than
    /// `words`): the size of a prefix range in O(1).
    before: Vec<usize>,
    /// Every suffix of every word, as the word and the byte where it starts, sorted by the
    /// suffix: the words that hold some letters are one range.
    suffixes: Vec<(u32, u32)>,
    /// The documents that have each character that is not a letter or a digit.
    marks: HashMap<char, Box<[u32]>>,
}

impl WordIndex {
    /// The index of `len` documents. `texts(doc, add)` gives each of a document's texts to
    /// `add`, in lower case (its name, its text, its other fields); a document it gives none is
    /// found by no word.
    pub fn new(len: usize, mut texts: impl FnMut(usize, &mut dyn FnMut(&str))) -> Self {
        let mut by_word: HashMap<Box<str>, Vec<u32>> = HashMap::new();
        let mut marks: HashMap<char, Vec<u32>> = HashMap::new();
        let mut seen: Vec<char> = Vec::new();
        for doc in 0..len {
            let number = u32::try_from(doc).expect("fewer than 2^32 documents");
            seen.clear();
            texts(doc, &mut |text: &str| {
                for word in words(text) {
                    match by_word.get_mut(word) {
                        Some(docs) => {
                            if docs.last() != Some(&number) {
                                docs.push(number);
                            }
                        }
                        None => {
                            by_word.insert(word.into(), vec![number]);
                        }
                    }
                }
                seen.extend(text.chars().filter(|c| !c.is_alphanumeric()));
            });
            seen.sort_unstable();
            seen.dedup();
            for &mark in &seen {
                marks.entry(mark).or_default().push(number);
            }
        }
        let mut sorted: Vec<(Box<str>, Vec<u32>)> = by_word.into_iter().collect();
        sorted.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        let mut before = Vec::with_capacity(sorted.len() + 1);
        let mut total = 0;
        before.push(0);
        for (_, docs) in &sorted {
            total += docs.len();
            before.push(total);
        }
        let mut suffixes = Vec::new();
        for (at, (word, _)) in sorted.iter().enumerate() {
            let at = u32::try_from(at).expect("fewer than 2^32 words");
            for (start, _) in word.char_indices() {
                suffixes.push((at, u32::try_from(start).expect("a short word")));
            }
        }
        let (words, docs): (Vec<Box<str>>, Vec<Box<[u32]>>) = sorted
            .into_iter()
            .map(|(word, docs)| (word, docs.into_boxed_slice()))
            .unzip();
        suffixes.sort_unstable_by(|a, b| suffix(&words, *a).cmp(suffix(&words, *b)));
        Self {
            len,
            words,
            docs,
            before,
            suffixes,
            marks: marks
                .into_iter()
                .map(|(mark, docs)| (mark, docs.into_boxed_slice()))
                .collect(),
        }
    }

    /// The documents `typed` can match by its words, sorted, each once: a superset of the
    /// documents whose name or text `Typed::name_with_words`, `Typed::creature` or
    /// `Typed::with_text` ranks. An empty search can match every document.
    pub fn candidates(&self, typed: &Typed) -> Vec<usize> {
        if typed.phrase.is_empty() {
            return (0..self.len).collect();
        }
        let mut found: Vec<u32> = Vec::new();
        self.phrase_documents(&typed.phrase, &mut found);
        self.word_documents(typed, &mut found);
        found.sort_unstable();
        found.dedup();
        found.into_iter().map(|doc| doc as usize).collect()
    }

    /// The documents with a text that can hold `phrase` (`text.contains(phrase)`), sorted, each
    /// once: a superset of those that do. An empty phrase is in every document.
    pub fn holding_phrase(&self, phrase: &str) -> Vec<usize> {
        if phrase.is_empty() {
            return (0..self.len).collect();
        }
        let mut found = Vec::new();
        self.phrase_documents(phrase, &mut found);
        found.sort_unstable();
        found.dedup();
        found.into_iter().map(|doc| doc as usize).collect()
    }

    /// The documents whose name or text can hold `phrase` as typed: those of the words that hold
    /// its rarest run of letters and digits, or, with none, those that have its rarest mark.
    fn phrase_documents(&self, phrase: &str, found: &mut Vec<u32>) {
        let runs: Vec<Vec<u32>> = words(phrase).map(|run| self.holding(run)).collect();
        if let Some(words) = runs
            .iter()
            .min_by_key(|words| self.documents_of(words.iter().copied()))
        {
            for &word in words {
                found.extend_from_slice(&self.docs[word as usize]);
            }
            return;
        }
        let rarest = phrase
            .chars()
            .map(|mark| self.marks.get(&mark).map_or(0, |docs| docs.len()))
            .enumerate()
            .min_by_key(|&(_, count)| count);
        if let Some((at, count)) = rarest
            && count > 0
        {
            let mark = phrase.chars().nth(at).expect("a mark of the phrase");
            found.extend_from_slice(&self.marks[&mark]);
        }
    }

    /// The documents that have, for the typed word that finds the fewest, a word it fits: a
    /// word it starts, or one within its typo limit (`fit`).
    fn word_documents(&self, typed: &Typed, found: &mut Vec<u32>) {
        let fitting = typed.words.iter().map(|word| {
            let prefix = self.prefix_range(word);
            let mut typos = Vec::new();
            let limit = typos_allowed(word);
            if limit > 0 {
                self.typo_words(word, limit, &mut typos);
            }
            let count = self.before[prefix.end] - self.before[prefix.start]
                + self.documents_of(typos.iter().copied());
            (count, prefix, typos)
        });
        if let Some((_, prefix, typos)) = fitting.min_by_key(|(count, ..)| *count) {
            for word in prefix.chain(typos.into_iter().map(|word| word as usize)) {
                found.extend_from_slice(&self.docs[word]);
            }
        }
    }

    /// How many documents `words` have, counting a document once for each of its words.
    fn documents_of(&self, words: impl Iterator<Item = u32>) -> usize {
        words.map(|word| self.docs[word as usize].len()).sum()
    }

    /// The words that start with `start`.
    fn prefix_range(&self, start: &str) -> std::ops::Range<usize> {
        let from = self.words.partition_point(|word| &**word < start);
        let to = from + self.words[from..].partition_point(|word| word.starts_with(start));
        from..to
    }

    /// The words that hold `run`, each once.
    fn holding(&self, run: &str) -> Vec<u32> {
        let from = self
            .suffixes
            .partition_point(|&at| suffix(&self.words, at) < run);
        let to = from
            + self.suffixes[from..].partition_point(|&at| suffix(&self.words, at).starts_with(run));
        let mut words: Vec<u32> = self.suffixes[from..to]
            .iter()
            .map(|&(word, _)| word)
            .collect();
        words.sort_unstable();
        words.dedup();
        words
    }

    /// Every word within `limit` changes of `typed` (`within(word, typed, limit)`), by one walk
    /// of the sorted words: words that share a start share the rows of the edit table for it,
    /// and once a start is more than `limit` changes from every start of `typed`, every word
    /// with that start is passed over.
    fn typo_words(&self, typed: &str, limit: usize, found: &mut Vec<u32>) {
        let typed: Vec<char> = typed.chars().collect();
        // `rows[d]`: the edit row for the first `d` letters of the word (row 0 is 0, 1, 2, …),
        // and `letters`: those letters.
        let mut rows: Vec<Vec<usize>> = vec![(0..=typed.len()).collect()];
        let mut letters: Vec<char> = Vec::new();
        let mut at = 0;
        while at < self.words.len() {
            let word = &self.words[at];
            let shared = letters
                .iter()
                .zip(word.chars())
                .take_while(|(a, b)| **a == *b)
                .count();
            letters.truncate(shared);
            rows.truncate(shared + 1);
            let mut too_far = None;
            for (byte, letter) in word.char_indices().skip(shared) {
                letters.push(letter);
                let row = next_row(&rows, &letters, &typed);
                let least = row.iter().copied().min().unwrap_or(0);
                rows.push(row);
                if least > limit {
                    too_far = Some(byte + letter.len_utf8());
                    break;
                }
            }
            match too_far {
                Some(end) => {
                    let start = &word[..end];
                    at += self.words[at..].partition_point(|word| word.starts_with(start));
                }
                None => {
                    if rows.last().is_some_and(|row| row[typed.len()] <= limit) {
                        found.push(u32::try_from(at).expect("fewer than 2^32 words"));
                    }
                    at += 1;
                }
            }
        }
    }
}

/// The suffix `at` names.
fn suffix(words: &[Box<str>], (word, start): (u32, u32)) -> &str {
    &words[word as usize][start as usize..]
}

/// The edit row after the last of `letters`, from the rows before it, as `within` works it
/// out: a change adds, removes or replaces one letter, or swaps two letters beside each other.
fn next_row(rows: &[Vec<usize>], letters: &[char], typed: &[char]) -> Vec<usize> {
    let i = letters.len();
    let last = &rows[i - 1];
    let mut row = vec![0; typed.len() + 1];
    row[0] = i;
    for j in 1..=typed.len() {
        let cost = usize::from(letters[i - 1] != typed[j - 1]);
        let mut value = (last[j] + 1).min(row[j - 1] + 1).min(last[j - 1] + cost);
        if i > 1 && j > 1 && letters[i - 1] == typed[j - 2] && letters[i - 2] == typed[j - 1] {
            value = value.min(rows[i - 2][j - 2] + 1);
        }
        row[j] = value;
    }
    row
}

#[cfg(test)]
mod tests {
    use super::super::within;
    use super::*;

    /// A small generator, so the words are the same on each run.
    struct Seed(u64);

    impl Seed {
        fn next(&mut self, below: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((self.0 >> 33) as usize) % below
        }

        fn word(&mut self) -> String {
            let letters = ['a', 'b', 'e', 'o', 'r', 's', 't', 'é'];
            (0..1 + self.next(9))
                .map(|_| letters[self.next(letters.len())])
                .collect()
        }
    }

    #[test]
    fn the_walk_finds_exactly_the_words_within_the_limit() {
        let mut seed = Seed(7);
        let texts: Vec<String> = (0..400)
            .map(|_| (0..3).map(|_| seed.word()).collect::<Vec<_>>().join(" "))
            .collect();
        let index = WordIndex::new(texts.len(), |doc, add| add(&texts[doc]));
        for _ in 0..300 {
            let typed = seed.word();
            for limit in 1..=2 {
                let mut walked = Vec::new();
                index.typo_words(&typed, limit, &mut walked);
                let every: Vec<u32> = (0..index.words.len() as u32)
                    .filter(|&at| within(&index.words[at as usize], &typed, limit))
                    .collect();
                assert_eq!(walked, every, "{typed} within {limit}");
            }
        }
    }

    #[test]
    fn a_run_finds_the_words_that_hold_it() {
        let texts = [
            "the werewolf howls",
            "a winter wolf",
            "wolves (pack)",
            "x-ray",
        ];
        let index = WordIndex::new(texts.len(), |doc, add| add(texts[doc]));
        let held = |run: &str| -> Vec<&str> {
            index
                .holding(run)
                .into_iter()
                .map(|at| &*index.words[at as usize])
                .collect()
        };
        assert_eq!(held("wol"), ["werewolf", "wolf", "wolves"]);
        assert_eq!(held("olf"), ["werewolf", "wolf"]);
        assert!(held("wolfs").is_empty());
        let docs = |query: &str| index.candidates(&Typed::new(query));
        assert_eq!(docs("(pa"), [2]);
        assert_eq!(docs("-"), [3]);
        assert_eq!(docs("!"), Vec::<usize>::new());
        assert_eq!(docs(""), [0, 1, 2, 3]);
    }
}
