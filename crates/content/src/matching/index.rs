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
//!
//! The index follows a change of one document ([`WordIndex::apply`]): only that document's words
//! are read, and only their postings change. A new word takes the next number and its places in
//! the sorted words and the suffixes, which are kept in blocks ([`Blocks`]), so a change finds
//! each place by a binary search, moves at most one block, and visits no other word. A word no
//! document has any longer keeps its place with no documents, so the index stays a superset and
//! finds nothing more.
use super::blocks::Blocks;
use super::{Postings, Typed, typos_allowed, words};
use imbl::Vector;
use std::{collections::HashMap, sync::Arc};

/// See the module's words. The one way to make one is [`WordIndex::new`]: an empty index is
/// the index of no documents (`Default`), with the same parts as any other.
#[derive(Clone)]
pub struct WordIndex {
    /// How many documents the index was made for.
    len: usize,
    /// Every different word of the documents, by its number: a word keeps its number while the
    /// index stands, so a new word moves no other word's number.
    words: Vector<Arc<str>>,
    /// Each word's documents, in order, by the word's number.
    docs: Vector<Arc<Vec<u32>>>,
    /// The words' numbers, sorted by their words.
    sorted: Blocks<u32>,
    /// Every suffix of every word, as the word's number and the byte where it starts, sorted by
    /// the suffix: the words that hold some letters are one range.
    suffixes: Blocks<(u32, u32)>,
    /// The documents that have each character that is not a letter or a digit.
    marks: imbl::HashMap<char, Arc<Vec<u32>>>,
    /// The letters of the longest word: a typed word longer than it by more than the typo limit
    /// is within the limit of no word.
    longest: usize,
}

impl Default for WordIndex {
    fn default() -> Self {
        Self::new(0, |_, _| {})
    }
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
            tokenised();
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
        let mut suffixes = Vec::new();
        for (at, (word, _)) in sorted.iter().enumerate() {
            let at = u32::try_from(at).expect("fewer than 2^32 words");
            for (start, _) in word.char_indices() {
                suffixes.push((at, u32::try_from(start).expect("a short word")));
            }
        }
        let (words, docs): (Vec<Arc<str>>, Vec<Vec<u32>>) = sorted
            .into_iter()
            .map(|(word, docs)| (Arc::from(word), docs))
            .unzip();
        suffixes.sort_unstable_by(|a, b| suffix(&words, *a).cmp(suffix(&words, *b)));
        let longest = words
            .iter()
            .map(|word| word.chars().count())
            .max()
            .unwrap_or(0);
        // Made sorted, so the numbers are in the words' order to start with.
        let numbers = (0..u32::try_from(words.len()).expect("fewer than 2^32 words")).collect();
        Self {
            longest,
            len,
            words: words.into_iter().collect(),
            docs: docs.into_iter().map(Arc::new).collect(),
            sorted: Blocks::of(numbers),
            suffixes: Blocks::of(suffixes),
            marks: marks
                .into_iter()
                .map(|(mark, docs)| (mark, Arc::new(docs)))
                .collect(),
        }
    }

    /// Each word that a document has, with its documents, and each mark with its documents, in
    /// order: what the index finds, apart from how it keeps it. Two indexes of the same
    /// documents give the same, however each was made (`new`, or `apply` after a change).
    #[cfg(any(test, feature = "test-support"))]
    #[allow(clippy::type_complexity)]
    pub fn postings(&self) -> (Vec<(&str, &[u32])>, Vec<(char, &[u32])>) {
        let mut words: Vec<(&str, &[u32])> = self
            .words
            .iter()
            .zip(&self.docs)
            .filter(|(_, docs)| !docs.is_empty())
            .map(|(word, docs)| (&**word, docs.as_slice()))
            .collect();
        words.sort_unstable();
        let mut marks: Vec<(char, &[u32])> = self
            .marks
            .iter()
            .filter(|(_, docs)| !docs.is_empty())
            .map(|(mark, docs)| (*mark, docs.as_slice()))
            .collect();
        marks.sort_unstable();
        (words, marks)
    }

    /// Document `doc`'s texts change from those `old` gives to those `new` gives (each calls its
    /// `add` with every text, in lower case, as [`WordIndex::new`]'s `texts` does). A `doc` past
    /// the last is a new document. Only these texts are read: the words they lose and gain
    /// change their postings, and a new word takes its places (see the module's words): the
    /// work grows with the document's words, not with the index.
    pub fn apply(
        &mut self,
        doc: usize,
        old: impl FnOnce(&mut dyn FnMut(&str)),
        new: impl FnOnce(&mut dyn FnMut(&str)),
    ) {
        let number = u32::try_from(doc).expect("fewer than 2^32 documents");
        let (old_words, old_marks) = gather(old);
        let (new_words, new_marks) = gather(new);
        for word in old_words
            .iter()
            .filter(|word| new_words.binary_search(word).is_err())
        {
            if let Some(known) = self.number_of(word) {
                unpost(Arc::make_mut(&mut self.docs[known as usize]), number);
            }
        }
        for word in new_words
            .iter()
            .filter(|word| old_words.binary_search(word).is_err())
        {
            match self.number_of(word) {
                Some(known) => post(Arc::make_mut(&mut self.docs[known as usize]), number),
                None => self.insert_word(word, number),
            }
        }
        for mark in old_marks
            .iter()
            .filter(|mark| new_marks.binary_search(mark).is_err())
        {
            if let Some(docs) = self.marks.get_mut(mark) {
                unpost(Arc::make_mut(docs), number);
            }
        }
        for mark in new_marks
            .iter()
            .filter(|mark| old_marks.binary_search(mark).is_err())
        {
            post(Arc::make_mut(self.marks.entry(*mark).or_default()), number);
        }
        self.len = self.len.max(doc + 1);
    }

    /// The index has `len` documents: the documents from `len` on were taken out (each `apply`d
    /// to no texts first).
    pub fn keep_first(&mut self, len: usize) {
        self.len = len;
    }

    /// The number of `word`, when the index has it.
    fn number_of(&self, word: &str) -> Option<u32> {
        let at = self
            .sorted
            .partition_point(|&known| &*self.words[known as usize] < word);
        self.sorted
            .get(at)
            .filter(|&known| &*self.words[known as usize] == word)
    }

    /// `word` (new), with its one document: it takes the next number, its place in the sorted
    /// words and its suffixes' places. No other word's number or place changes.
    fn insert_word(&mut self, word: &str, number: u32) {
        let known = u32::try_from(self.words.len()).expect("fewer than 2^32 words");
        let at = self
            .sorted
            .partition_point(|&other| &*self.words[other as usize] < word);
        self.words.push_back(word.into());
        self.docs.push_back(Arc::new(vec![number]));
        self.sorted.insert(at, known);
        for (start, _) in word.char_indices() {
            let tail = &word[start..];
            let from = self
                .suffixes
                .partition_point(|&entry| suffix(&self.words, entry) < tail);
            self.suffixes
                .insert(from, (known, u32::try_from(start).expect("a short word")));
        }
        self.longest = self.longest.max(word.chars().count());
    }

    /// The documents `typed` can match by its words, sorted, each once: a superset of the
    /// documents whose name or text `Typed::name_with_words`, `Typed::creature` or
    /// `Typed::with_text` ranks. An empty search can match every document.
    pub fn candidates(&self, typed: &Typed) -> Vec<usize> {
        match self.candidate_postings(typed) {
            None => (0..self.len).collect(),
            Some(postings) => postings.read().iter().map(|&doc| doc as usize).collect(),
        }
    }

    /// The postings of [`WordIndex::candidates`], not read yet, so a caller can compare their
    /// size with another index's; None for an empty search, which can match every document.
    pub fn candidate_postings(&self, typed: &Typed) -> Option<Postings<'_>> {
        if typed.phrase.is_empty() {
            return None;
        }
        let mut lists = Vec::new();
        self.phrase_documents(&typed.phrase, &mut lists);
        self.word_documents(typed, &mut lists);
        Some(Postings::new(lists))
    }

    /// The documents with a text that can hold `phrase` (`text.contains(phrase)`), sorted, each
    /// once: a superset of those that do. An empty phrase is in every document.
    pub fn holding_phrase(&self, phrase: &str) -> Vec<usize> {
        match self.phrase_postings(phrase) {
            None => (0..self.len).collect(),
            Some(postings) => postings.read().iter().map(|&doc| doc as usize).collect(),
        }
    }

    /// The postings of [`WordIndex::holding_phrase`], not read yet: those of the words that hold
    /// the phrase's rarest run, so their size is bounded by the run's smallest posting. None for
    /// an empty phrase, which is in every document.
    pub fn phrase_postings(&self, phrase: &str) -> Option<Postings<'_>> {
        if phrase.is_empty() {
            return None;
        }
        let mut lists = Vec::new();
        self.phrase_documents(phrase, &mut lists);
        Some(Postings::new(lists))
    }

    /// The documents whose name or text can hold `phrase` as typed: those of the words that hold
    /// its rarest run of letters and digits, or, with none, those that have its rarest mark.
    fn phrase_documents<'a>(&'a self, phrase: &str, found: &mut Vec<&'a [u32]>) {
        let runs: Vec<Vec<u32>> = words(phrase).map(|run| self.holding(run)).collect();
        if let Some(words) = runs
            .iter()
            .min_by_key(|words| self.documents_of(words.iter().copied()))
        {
            for &word in words {
                found.push(&self.docs[word as usize]);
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
            found.push(&self.marks[&mark]);
        }
    }

    /// The documents that have, for the typed word that finds the fewest, a word it fits: a
    /// word it starts, or one within its typo limit (`fit`). A typed word's prefix range is read
    /// only while its count stays under the fewest so far, so the count costs no more than the
    /// postings the search reads.
    fn word_documents<'a>(&'a self, typed: &Typed, found: &mut Vec<&'a [u32]>) {
        let mut fewest: Option<(usize, Vec<u32>)> = None;
        for word in &typed.words {
            let mut fitting = Vec::new();
            let limit = typos_allowed(word);
            if limit > 0 {
                self.typo_words(word, limit, &mut fitting);
            }
            let most = fewest.as_ref().map_or(usize::MAX, |(count, _)| *count);
            let mut count = self.documents_of(fitting.iter().copied());
            for known in self.starting(word) {
                if count >= most {
                    break;
                }
                count += self.docs[known as usize].len();
                fitting.push(known);
            }
            // The first of equal counts stays, as `min_by_key` keeps it.
            if count < most {
                fewest = Some((count, fitting));
            }
        }
        if let Some((_, fitting)) = fewest {
            for known in fitting {
                found.push(&self.docs[known as usize]);
            }
        }
    }

    /// How many documents `words` have, counting a document once for each of its words.
    fn documents_of(&self, words: impl Iterator<Item = u32>) -> usize {
        words.map(|word| self.docs[word as usize].len()).sum()
    }

    /// The numbers of the words that start with `start`, in the words' order.
    fn starting<'a>(&'a self, start: &'a str) -> impl Iterator<Item = u32> + 'a {
        let from = self
            .sorted
            .partition_point(|&known| &*self.words[known as usize] < start);
        self.sorted
            .from(from)
            .take_while(move |&known| self.words[known as usize].starts_with(start))
    }

    /// The words that hold `run`, each once, sorted by number.
    fn holding(&self, run: &str) -> Vec<u32> {
        let from = self
            .suffixes
            .partition_point(|&at| suffix(&self.words, at) < run);
        let mut words: Vec<u32> = self
            .suffixes
            .from(from)
            .take_while(|&at| suffix(&self.words, at).starts_with(run))
            .map(|(word, _)| word)
            .collect();
        words.sort_unstable();
        words.dedup();
        words
    }

    /// Every word within `limit` changes of `typed` (`within(word, typed, limit)`), by one walk
    /// of the sorted words: words that share a start share the rows of the edit table for it,
    /// and once a start is more than `limit` changes from every start of `typed`, every word
    /// with that start is passed over. A row holds only the cells within `limit` of its
    /// diagonal ([`Band`]): any other cell is more than `limit` changes, so the walk's memory is
    /// O(word length × limit) whatever the words' length.
    fn typo_words(&self, typed: &str, limit: usize, found: &mut Vec<u32>) {
        assert!(limit <= MOST_TYPOS, "a typo limit is at most {MOST_TYPOS}");
        let typed: Vec<char> = typed.chars().collect();
        if typed.len() > self.longest + limit {
            return;
        }
        // `rows[d]`: the band of the edit row for the first `d` letters of the word, and
        // `letters`: those letters.
        let mut rows: Vec<Band> = vec![Band::first(typed.len(), limit)];
        let mut letters: Vec<char> = Vec::new();
        let mut at = self.sorted.partition_point(|_| false);
        while let Some(known) = self.sorted.get(at) {
            let word = &self.words[known as usize];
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
                let row = Band::next(&rows, &letters, &typed, limit);
                let least = row.least();
                rows.push(row);
                #[cfg(test)]
                ROWS_HELD.with(|most| most.set(most.get().max(rows.len())));
                if least > limit {
                    too_far = Some(byte + letter.len_utf8());
                    break;
                }
            }
            match too_far {
                Some(end) => {
                    let start = &word[..end];
                    // The first word after every word that starts with `start`.
                    at = self.sorted.partition_point(|&other| {
                        let other = &*self.words[other as usize];
                        other < start || other.starts_with(start)
                    });
                }
                None => {
                    let last = rows.last().expect("row 0 at least");
                    if last.at(letters.len(), typed.len(), limit) <= limit {
                        found.push(known);
                    }
                    at = self.sorted.next(at);
                }
            }
        }
    }
}

/// The words and the marks of the texts `texts` gives, each sorted and once.
fn gather(texts: impl FnOnce(&mut dyn FnMut(&str))) -> (Vec<String>, Vec<char>) {
    tokenised();
    let (mut found, mut marks) = (Vec::new(), Vec::new());
    texts(&mut |text: &str| {
        found.extend(words(text).map(str::to_owned));
        marks.extend(text.chars().filter(|c| !c.is_alphanumeric()));
    });
    found.sort_unstable();
    found.dedup();
    marks.sort_unstable();
    marks.dedup();
    (found, marks)
}

/// `number` in the sorted documents `docs`, once.
fn post(docs: &mut Vec<u32>, number: u32) {
    if let Err(at) = docs.binary_search(&number) {
        docs.insert(at, number);
    }
}

/// `number` out of the sorted documents `docs`.
fn unpost(docs: &mut Vec<u32>, number: u32) {
    if let Ok(at) = docs.binary_search(&number) {
        docs.remove(at);
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many documents' texts an index split into words on this thread (one for each
    /// document of `new`, two for an `apply`: the old texts and the new): a test counts the
    /// work of a change.
    pub static DOCUMENTS_TOKENISED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Count one document's texts split into words (tests only).
fn tokenised() {
    #[cfg(any(test, feature = "test-support"))]
    DOCUMENTS_TOKENISED.with(|count| count.set(count.get() + 1));
}

/// The suffix `at` names.
fn suffix(
    words: &impl std::ops::Index<usize, Output = Arc<str>>,
    (word, start): (u32, u32),
) -> &str {
    &words[word as usize].as_ref()[start as usize..]
}

/// The most typos a typed word is allowed (`typos_allowed`).
const MOST_TYPOS: usize = 2;

/// The cells of one edit row within `limit` of its diagonal: cell `k` of row `i` is column
/// `i + k - limit`. A cell outside the band, or outside the table, counts as `limit + 1`, more
/// than any cell that matters; a value is kept no larger than that.
#[derive(Clone, Copy)]
struct Band([u8; 2 * MOST_TYPOS + 1]);

// A row stays a fixed band of cells, held inline: the walk's memory does not grow with a word.
const _: () = assert!(std::mem::size_of::<Band>() == 2 * MOST_TYPOS + 1);

// The longest edit rows a walk held on this thread, for a test of the walk's memory.
#[cfg(test)]
thread_local! {
    static ROWS_HELD: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Band {
    const FAR: u8 = u8::MAX;

    /// Row 0: column `j` costs `j`.
    fn first(columns: usize, limit: usize) -> Self {
        let mut cells = [Self::FAR; 2 * MOST_TYPOS + 1];
        for (k, cell) in cells.iter_mut().enumerate().take(2 * limit + 1) {
            if let Some(j) = k.checked_sub(limit).filter(|j| *j <= columns) {
                *cell = Self::capped(j, limit);
            }
        }
        Self(cells)
    }

    /// The row after the last of `letters`, from the rows before it, as `within` works it out:
    /// a change adds, removes or replaces one letter, or swaps two letters beside each other.
    fn next(rows: &[Band], letters: &[char], typed: &[char], limit: usize) -> Self {
        let i = letters.len();
        let last = &rows[i - 1];
        let mut cells = [Self::FAR; 2 * MOST_TYPOS + 1];
        let far = limit + 1;
        for k in 0..=2 * limit {
            let Some(j) = (i + k).checked_sub(limit).filter(|j| *j <= typed.len()) else {
                continue;
            };
            if j == 0 {
                cells[k] = Self::capped(i, limit);
                continue;
            }
            // Row i - 1 holds column j at k + 1 and column j - 1 at k; this row holds j - 1 at
            // k - 1. Row i - 2 holds column j - 2 at k.
            let removed = if k < 2 * limit {
                usize::from(last.0[k + 1])
            } else {
                far
            };
            let added = if k > 0 {
                usize::from(cells[k - 1])
            } else {
                far
            };
            let cost = usize::from(letters[i - 1] != typed[j - 1]);
            let mut value = (removed.min(far) + 1)
                .min(added.min(far) + 1)
                .min(usize::from(last.0[k]).min(far) + cost);
            if i > 1 && j > 1 && letters[i - 1] == typed[j - 2] && letters[i - 2] == typed[j - 1] {
                value = value.min(usize::from(rows[i - 2].0[k]).min(far) + 1);
            }
            cells[k] = Self::capped(value, limit);
        }
        Self(cells)
    }

    /// The least cell of the row.
    fn least(&self) -> usize {
        usize::from(self.0.iter().copied().min().unwrap_or(Self::FAR))
    }

    /// Row `i`'s cell of column `j`.
    fn at(&self, i: usize, j: usize, limit: usize) -> usize {
        (j + limit)
            .checked_sub(i)
            .filter(|k| *k <= 2 * limit)
            .map_or(limit + 1, |k| usize::from(self.0[k]))
    }

    fn capped(value: usize, limit: usize) -> u8 {
        u8::try_from(value.min(limit + 1)).expect("a limit of at most 2")
    }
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
        let mut texts: Vec<String> = (0..400)
            .map(|_| (0..3).map(|_| seed.word()).collect::<Vec<_>>().join(" "))
            .collect();
        // Long runs, as an encoded handout pasted in a note: a few long words, and some of
        // them a change or two away from each other.
        let long = |seed: &mut Seed, length: usize| -> String {
            (0..length).map(|_| ['a', 'b', 'é'][seed.next(3)]).collect()
        };
        let mut longs: Vec<String> = [40, 300, 2_000]
            .into_iter()
            .map(|length| long(&mut seed, length))
            .collect();
        let changed = |seed: &mut Seed, word: &str| -> String {
            let mut letters: Vec<char> = word.chars().collect();
            match seed.next(3) {
                0 => {
                    letters.remove(seed.next(letters.len()));
                }
                1 => letters.insert(seed.next(letters.len()), 'o'),
                _ => {
                    let at = seed.next(letters.len() - 1);
                    letters.swap(at, at + 1);
                }
            }
            letters.into_iter().collect()
        };
        for at in 0..longs.len() {
            let near = changed(&mut seed, &longs[at]);
            longs.push(near);
        }
        texts.extend(longs.iter().cloned());
        let index = WordIndex::new(texts.len(), |doc, add| add(&texts[doc]));
        let mut typed_words: Vec<String> = (0..300).map(|_| seed.word()).collect();
        for word in &longs {
            let once = changed(&mut seed, word);
            let twice = changed(&mut seed, &once);
            typed_words.extend([word.clone(), once, twice]);
        }
        typed_words.push(long(&mut seed, 16_384));
        for typed in typed_words {
            for limit in 1..=2 {
                ROWS_HELD.set(0);
                let mut walked = Vec::new();
                index.typo_words(&typed, limit, &mut walked);
                walked.sort_unstable();
                let every: Vec<u32> = (0..index.words.len() as u32)
                    .filter(|&at| within(&index.words[at as usize], &typed, limit))
                    .collect();
                let short: String = typed.chars().take(12).collect();
                assert_eq!(walked, every, "{short}… within {limit}");
                // A row is a band of 2 × limit + 1 cells, and a walk holds a row for each
                // letter of a word start that is still within the limit: never more rows than
                // the typed word's letters and the limit, whatever the words' length.
                let rows = ROWS_HELD.get();
                assert!(
                    rows <= typed.chars().count() + limit + 2,
                    "{short}…: the walk held {rows} rows"
                );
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

    /// The candidates and the phrase holders of each of `typed`, in `followed` and in `fresh`.
    fn same_answers(followed: &WordIndex, fresh: &WordIndex, typed: &[String]) {
        for query in typed {
            assert_eq!(
                followed.candidates(&Typed::new(query)),
                fresh.candidates(&Typed::new(query)),
                "{query:?}: the followed index finds what a new one finds"
            );
            assert_eq!(
                followed.holding_phrase(query),
                fresh.holding_phrase(query),
                "{query:?}: the same holders"
            );
        }
    }

    #[test]
    fn an_applied_change_finds_what_a_new_index_finds() {
        let mut seed = Seed(11);
        let mut texts: Vec<String> = (0..300)
            .map(|_| (0..3).map(|_| seed.word()).collect::<Vec<_>>().join(" "))
            .collect();
        let build = |texts: &[String]| WordIndex::new(texts.len(), |at, add| add(&texts[at]));
        let mut index = build(&texts);
        let mut typed: Vec<String> = (0..60).map(|_| seed.word()).collect();
        typed.extend(["-".into(), "(".into(), "a-b".into(), String::new()]);
        for step in 0..600 {
            let at = seed.next(texts.len() + 1);
            let new = match seed.next(6) {
                0 => "a-b (c".to_owned(),
                1 => String::new(),
                _ => (0..1 + seed.next(3))
                    .map(|_| seed.word())
                    .collect::<Vec<_>>()
                    .join(" "),
            };
            let old = texts.get(at).cloned().unwrap_or_default();
            if at == texts.len() {
                texts.push(new.clone());
            } else {
                texts[at] = new.clone();
            }
            index.apply(at, |add| add(&old), |add| add(&new));
            if step % 50 == 0 {
                typed.push(new.split(' ').next().unwrap_or_default().to_owned());
                same_answers(&index, &build(&texts), &typed);
            }
        }
        // The last document taken out.
        let last = texts.pop().expect("a document");
        index.apply(texts.len(), |add| add(&last), |_| {});
        index.keep_first(texts.len());
        same_answers(&index, &build(&texts), &typed);
        // A change reads that document only: its old texts and its new.
        DOCUMENTS_TOKENISED.set(0);
        index.apply(3, |add| add(&texts[3]), |add| add("zebra"));
        assert_eq!(DOCUMENTS_TOKENISED.get(), 2);
        // A change of one document visits about as few entries of the index in a large index
        // as in a small one: binary searches, never a walk of the words or their suffixes.
        let mut visits = |documents: usize| {
            let texts: Vec<String> = (0..documents)
                .map(|at| format!("{} w{at} {}", seed.word(), seed.word()))
                .collect();
            let mut index = build(&texts);
            let visited = |index: &mut WordIndex, new: &str| {
                super::super::ENTRIES_VISITED.with(|count| count.set(0));
                index.apply(3, |add| add(&texts[3]), |add| add(new));
                super::super::ENTRIES_VISITED.with(std::cell::Cell::get)
            };
            let first = visited(&mut index, "quokka narwhal w7");
            (first, index.candidates(&Typed::new("narwhal")))
        };
        let ((small, found_small), (large, found_large)) = (visits(1_000), visits(16_000));
        assert_eq!((found_small, found_large), (vec![3], vec![3]));
        assert!(
            large <= small + small / 2,
            "a change visits {small} entries of 1,000 documents and {large} of 16,000"
        );
    }
}
