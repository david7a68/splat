mod body;

use super::names::Columns;
use super::postings::took;
use super::shelf::{Form, Texts};
use super::{Labels, fts::Vocabulary, words};
pub use body::{BodyIndex, LiteralWordIndex, LiteralWords};
use imbl::{OrdMap, Vector};
use roaring::{MultiOps, RoaringBitmap};
use rustc_hash::{FxHashMap, FxHashSet};
use std::ops::Bound::{Included, Unbounded};
use std::sync::Arc;

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static DOCUMENTS_TOKENISED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Literal and broad prefix searches on a line, including an empty result.
    pub static LINE_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

type Sets = OrdMap<u32, Arc<RoaringBitmap>>;

#[derive(Clone, Default)]
pub struct Index<const RANKED: bool> {
    rows: Vector<Arc<str>>,
    sets: Sets,
    vocab: Vocabulary,
    pub(super) fields: Option<Arc<Lines>>,
}

pub type SearchIndex = Index<true>;
pub type LiteralIndex = Index<false>;

fn gather(texts: impl FnOnce(&mut dyn FnMut(&str))) -> Arc<str> {
    #[cfg(any(test, feature = "test-support"))]
    DOCUMENTS_TOKENISED.with(|n| n.set(n.get() + 1));
    let mut text = String::new();
    texts(&mut |field| {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(field);
    });
    text.into()
}

// Big endian keeps keys with a common prefix together. Pad the end of
// a row with 0xff, which cannot occur in UTF-8 (even NUL is searchable).
fn key(bytes: &[u8], pad: u8) -> u32 {
    let mut buf = [pad; 4];
    buf[..bytes.len()].copy_from_slice(bytes);
    u32::from_be_bytes(buf)
}

fn keys(text: &str) -> impl Iterator<Item = u32> + '_ {
    let bytes = text.as_bytes();
    (0..bytes.len()).map(|i| key(&bytes[i..(i + 4).min(bytes.len())], 0xff))
}

impl<const RANKED: bool> Index<RANKED> {
    pub fn new(len: usize, mut texts: impl FnMut(usize, &mut dyn FnMut(&str))) -> Self {
        let rows: Vector<_> = (0..len).map(|at| gather(|add| texts(at, add))).collect();
        let mut by_key = FxHashMap::<u32, RoaringBitmap>::default();
        for (at, text) in rows.iter().enumerate() {
            for key in keys(text) {
                by_key.entry(key).or_default().insert(at as u32);
            }
        }
        let vocab = if RANKED {
            Vocabulary::new(rows.iter().flat_map(|row| words(row)))
        } else {
            Vocabulary::default()
        };
        let sets: Sets = by_key.into_iter().map(|(k, v)| (k, Arc::new(v))).collect();
        Self {
            rows,
            sets,
            vocab,
            fields: None,
        }
    }

    pub fn text(&self, at: usize) -> &str {
        &self.rows[at]
    }

    pub(super) fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn replace(&mut self, at: usize, texts: impl FnOnce(&mut dyn FnMut(&str))) {
        let text = gather(texts);
        while self.rows.len() <= at {
            self.rows.push_back(Arc::from(""));
        }
        if self.rows[at] == text {
            return;
        }
        let doc = u32::try_from(at).expect("fewer than 2^32 documents");
        let before: FxHashSet<_> = keys(&self.rows[at]).collect();
        let after: FxHashSet<_> = keys(&text).collect();
        for &key in before.symmetric_difference(&after) {
            let set = Arc::make_mut(self.sets.entry(key).or_default());
            if after.contains(&key) {
                set.insert(doc);
            } else {
                set.remove(doc);
                if set.is_empty() {
                    self.sets.remove(&key);
                }
            }
        }
        if RANKED {
            self.vocab.add(words(&text));
        }
        if let Some(lines) = &mut self.fields {
            Arc::make_mut(lines).replace(at, &self.rows[at], &text);
        }
        self.rows[at] = text;
    }

    pub fn remove_last(&mut self, at: usize) {
        assert_eq!(self.len(), at + 1);
        self.replace(at, |_| {});
        self.rows.pop_back();
    }

    /// How many rows can hold this part. It reads no text.
    pub(super) fn at_most(&self, part: &str) -> u64 {
        self.possible(part).len()
    }

    fn possible(&self, part: &str) -> RoaringBitmap {
        let bytes = part.as_bytes();
        if bytes.len() < 4 {
            return self
                .sets
                .range(key(bytes, 0)..=key(bytes, 0xff))
                .map(|(_, set)| set.as_ref())
                .union();
        }
        bytes
            .array_windows()
            .map(|&chunk| {
                self.sets
                    .get(&u32::from_be_bytes(chunk))
                    .map(Arc::as_ref)
                    .ok_or(())
            })
            .intersection()
            .unwrap_or_default()
    }

    /// The rows with each of these words, or none when no word is asked for.
    pub fn containing<'a>(&self, parts: impl IntoIterator<Item = &'a str>) -> Option<Vec<u32>> {
        let parts = parts.into_iter().filter(|part| !part.is_empty());
        let parts: Vec<_> = parts.collect();
        let found = parts.iter().map(|part| self.possible(part));
        let found = found.reduce(|a, b| a & b)?;
        took(found.len() as usize);
        // The four bytes of a key are the whole test. Keys can occur out of order.
        let long: Vec<_> = parts.into_iter().filter(|part| part.len() > 4).collect();
        let matches = |&i: &u32| {
            #[cfg(any(test, feature = "test-support"))]
            if !RANKED && !long.is_empty() {
                super::NAMES_TESTED.with(|n| n.set(n.get() + 1));
            }
            long.iter().all(|part| self.text(i as usize).contains(part))
        };
        Some(found.iter().filter(matches).collect())
    }

    pub fn holding_phrase(&self, phrase: &str) -> Vec<usize> {
        if phrase.is_empty() {
            return (0..self.len()).collect();
        }
        self.holding_all([phrase])
    }

    /// The rows with each of these parts.
    pub fn holding_all<'a>(&self, parts: impl IntoIterator<Item = &'a str>) -> Vec<usize> {
        let found = self.containing(parts).unwrap_or_default();
        found.into_iter().map(|at| at as usize).collect()
    }
}

/// Most distinct words in numbered titles and paths belong to a single
/// note. Allocate a bitmap only when a second note uses the word.
#[derive(Clone)]
enum WordRows {
    One(u32),
    Many(Arc<RoaringBitmap>),
}

impl WordRows {
    fn insert(&mut self, at: u32) {
        match self {
            Self::One(first) if *first != at => {
                *self = Self::Many(Arc::new(RoaringBitmap::from_iter([*first, at])));
            }
            Self::One(_) => {}
            Self::Many(rows) => {
                Arc::make_mut(rows).insert(at);
            }
        }
    }

    /// Return true when this was the last note with the word.
    fn remove(&mut self, at: u32) -> bool {
        let Self::Many(rows) = self else {
            return true;
        };
        Arc::make_mut(rows).remove(at);
        if rows.len() == 1 {
            *self = Self::One(rows.min().expect("one note"));
        }
        false
    }

    fn include(&self, found: &mut RoaringBitmap) {
        match self {
            Self::One(at) => {
                found.insert(*at);
            }
            Self::Many(rows) => *found |= rows.as_ref(),
        }
    }
}

/// Each title and alias keeps its own word boundaries. The line also
/// includes the facts and paths that can match outside a name.
#[derive(Clone)]
pub(super) struct Lines {
    pub names: Labels,
    line: Columns,
    words: OrdMap<Arc<str>, WordRows>,
}

fn plain(word: &str) -> bool {
    !word.is_empty() && word.chars().all(char::is_alphanumeric)
}

impl Lines {
    fn new(rows: &Vector<Arc<str>>) -> Self {
        let mut by_word = FxHashMap::<&str, WordRows>::default();
        for (at, row) in rows.iter().enumerate() {
            let at = at as u32;
            for word in words(row) {
                by_word
                    .entry(word)
                    .and_modify(|hits| hits.insert(at))
                    .or_insert(WordRows::One(at));
            }
        }
        Self {
            names: Labels::new(rows.iter().map(|row| Self::names(row))),
            line: Columns::new(rows.iter().map(|row| Self::line(row))),
            words: by_word.into_iter().collect(),
        }
    }

    fn names(text: &str) -> Vec<String> {
        let names = text.split('\n').next().unwrap_or_default();
        if names.is_empty() {
            return Vec::new();
        }
        names.split('\t').map(str::to_owned).collect()
    }

    /// Bound every word with a space. Only a literal single space can
    /// join words in a phrase, so keep a wider gap at any other break.
    fn line(text: &str) -> String {
        let mut out = String::new();
        let mut gap = " ";
        for c in text.chars() {
            if c.is_alphanumeric() {
                out.push_str(gap);
                out.push(c);
                gap = "";
            } else {
                gap = if c == ' ' && gap.is_empty() {
                    " "
                } else {
                    "  "
                };
            }
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out
    }

    fn replace(&mut self, at: usize, old: &str, new: &str) {
        self.names.replace(at, &Self::names(old), &Self::names(new));
        self.line.replace(at, &Self::line(old), &Self::line(new));
        let at = at as u32;
        let before: FxHashSet<_> = words(old).collect();
        let after: FxHashSet<_> = words(new).collect();
        for &word in before.difference(&after) {
            if self.words[word].remove(at) {
                self.words.remove(word);
            }
        }
        for &word in after.difference(&before) {
            self.words
                .entry(Arc::from(word))
                .and_modify(|hits| hits.insert(at))
                .or_insert(WordRows::One(at));
        }
    }

    pub(super) fn whole<'a>(&self, words: impl IntoIterator<Item = &'a str>) -> RoaringBitmap {
        let mut found = RoaringBitmap::new();
        for rows in words.into_iter().filter_map(|word| self.words.get(word)) {
            rows.include(&mut found);
        }
        found
    }

    /// Look up the spellings of a prefix. If too many start this way,
    /// use the columns of the line instead of walking the dictionary.
    fn prefix(&self, word: &str) -> Option<RoaringBitmap> {
        let from = self.words.range::<_, str>((Included(word), Unbounded));
        let same = from.take_while(|(term, _)| term.starts_with(word));
        let mut found = RoaringBitmap::new();
        for (n, (_, rows)) in same.enumerate() {
            if n == 64 {
                return None;
            }
            rows.include(&mut found);
        }
        Some(found)
    }
}

impl SearchIndex {
    /// Index the first field as names and the following fields as facts and paths.
    /// For the text of whole notes, use [BodyIndex].
    pub fn for_lines(len: usize, texts: impl FnMut(usize, &mut dyn FnMut(&str))) -> Self {
        let mut index = Self::new(len, texts);
        index.fields = Some(Arc::new(Lines::new(&index.rows)));
        index
    }

    fn in_lines(&self, form: &Form) -> Option<RoaringBitmap> {
        let lines = self.fields.as_ref()?;
        let word = form.words();
        let rows = match form {
            Form::Word(_) if plain(word) => return Some(lines.whole([word])),
            Form::Start(_) if plain(word) => {
                if let Some(rows) = lines.prefix(word) {
                    return Some(rows);
                }
                lines.line.holding(&format!(" {word}"))
            }
            Form::Text(_) if form.is_plain() && !word.is_empty() => self.possible(word),
            Form::Text(_) if !super::shelf::ends_in_number(word) && word.split(' ').all(plain) => {
                lines.line.holding(word)
            }
            _ => return None,
        };
        #[cfg(any(test, feature = "test-support"))]
        LINE_LOOKUPS.set(LINE_LOOKUPS.get() + 1);
        Some(rows)
    }

    /// Whether any result has these literal words in a name or an alias.
    pub fn name_contains(&self, words: &str, of: &RoaringBitmap) -> bool {
        if let Some(fields) = &self.fields
            && !words.is_empty()
        {
            return !fields.names.holding(words).is_disjoint(of);
        }
        of.iter().any(|at| {
            self.text(at as usize)
                .split('\n')
                .next()
                .unwrap_or_default()
                .split('\t')
                .any(|name| name.contains(words))
        })
    }

    fn possible_of(&self, words: &str, of: Option<&RoaringBitmap>) -> RoaringBitmap {
        let mut rows = self.possible(words);
        if let Some(of) = of {
            rows &= of;
        }
        took(rows.len() as usize);
        rows
    }

    /// The rows whose first text has the form.
    pub(super) fn named(&self, form: &Form, of: Option<&RoaringBitmap>) -> RoaringBitmap {
        if let Some(lines) = &self.fields
            && let Form::Start(word) = form
            && word.chars().all(char::is_alphanumeric)
        {
            let mut rows = lines.names.word(word, false);
            if let Some(of) = of {
                rows &= of;
            }
            return rows;
        }
        let name = |at: u32| {
            self.text(at as usize)
                .split('\n')
                .next()
                .unwrap_or_default()
        };
        let rows = self.possible_of(form.words(), of);
        rows.iter().filter(|at| form.is_in(name(*at))).collect()
    }
}

impl Texts for SearchIndex {
    fn holding(&self, forms: &[Form], of: Option<&RoaringBitmap>) -> RoaringBitmap {
        let mut found = RoaringBitmap::new();
        for form in forms {
            if let Some(mut rows) = self.in_lines(form) {
                if let Some(of) = of {
                    rows &= of;
                }
                found |= rows;
                continue;
            }
            let mut rows = self.possible_of(form.words(), of);
            if !form.is_plain() {
                rows -= &found;
                let holds = |at: &u32| form.is_in(self.text(*at as usize));
                rows = rows.iter().filter(holds).collect();
            }
            found |= rows;
        }
        found
    }

    fn vocabulary(&self, read: &mut dyn FnMut(&Vocabulary)) {
        read(&self.vocab);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matching::{asked::Asked, shelf::Shelf};

    #[test]
    fn changes_keep_the_same_search_results_as_a_fresh_index() {
        let build = |names: [&str; 3]| SearchIndex::new(3, |at, add| add(names[at]));
        let mut changed = build(["potion of healing", "giant spider", "black dragon"]);
        changed.replace(1, |add| add("healing potion"));
        let fresh = build(["potion of healing", "healing potion", "black dragon"]);
        let find = |lines: &SearchIndex, word: &str| {
            let (lines, facts) = (lines.clone(), Default::default());
            let answer = Shelf { lines, facts }.search(Asked::read(word), &());
            answer.found().collect::<Vec<_>>()
        };
        assert_eq!(find(&changed, "potoin"), [0, 1]);
        for word in ["healing", "potoin", "dragon", "spider", "gian"] {
            assert_eq!(find(&changed, word), find(&fresh, word), "{word}");
            assert_eq!(changed.holding_phrase(word), fresh.holding_phrase(word));
        }
        assert_eq!(changed.holding_phrase("healing"), [0, 1]);
        assert!(changed.holding_phrase("spider").is_empty());
    }

    #[test]
    fn a_prefix_keeps_all_its_spellings_across_an_edit() {
        let old = SearchIndex::for_lines(300, |at, add| add(&format!("west-gate{at} gate{at}")));
        let of = RoaringBitmap::from_iter([0, 1, 299]);
        let gate = [Form::Start("gate".into())];
        let ends = [Form::Word("gate0".into()), Form::Word("gate299".into())];
        let wing = [Form::Word("wing".into())];
        let find = |lines: &SearchIndex, forms: &[Form]| lines.holding(forms, Some(&of));
        let both = RoaringBitmap::from_iter([0, 299]);

        let mut changed = old.clone();
        changed.replace(0, |add| add("west wing"));
        changed.replace(299, |add| add("west-gate299 wing"));
        assert_eq!(find(&changed, &wing), both);
        changed.remove_last(299);

        assert_eq!(find(&old, &gate), of);
        assert_eq!(find(&old, &ends), both);
        assert!(find(&old, &wing).is_empty());
        assert_eq!(find(&changed, &gate), RoaringBitmap::from_iter([1]));
        assert!(find(&changed, &ends).is_empty());
        assert_eq!(find(&changed, &wing), RoaringBitmap::from_iter([0]));
    }
}
