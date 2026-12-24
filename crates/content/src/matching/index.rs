use super::postings::took;
use super::shelf::{Form, Texts};
use super::{fts::Vocabulary, words};
use imbl::{OrdMap, Vector};
use roaring::{MultiOps, RoaringBitmap};
use rustc_hash::{FxHashMap, FxHashSet};
use std::sync::Arc;

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static DOCUMENTS_TOKENISED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

type Sets = OrdMap<u32, Arc<RoaringBitmap>>;

#[derive(Clone, Default)]
pub struct Index<const RANKED: bool> {
    rows: Vector<Arc<str>>,
    sets: Sets,
    vocab: Vocabulary,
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
        Self { rows, sets, vocab }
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

    /// The rows with each of these words, or none when more than `limit` rows can have them.
    pub fn containing<'a>(
        &self,
        parts: impl IntoIterator<Item = &'a str>,
        limit: usize,
    ) -> Option<Vec<u32>> {
        let parts = parts.into_iter().filter(|part| !part.is_empty());
        let parts: Vec<_> = parts.collect();
        let found = parts.iter().map(|part| self.possible(part));
        let found = found.reduce(|a, b| a & b)?;
        if found.len() >= limit as u64 {
            return None;
        }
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
        let found = self.containing(parts, usize::MAX).unwrap_or_default();
        found.into_iter().map(|at| at as usize).collect()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn postings(&self) -> Vec<String> {
        let mut out: Vec<_> = self
            .sets
            .iter()
            .map(|(k, v)| format!("{k} {:?}", v.iter().collect::<Vec<_>>()))
            .collect();
        out.sort_unstable();
        out.extend(self.rows.iter().map(|r| r.to_string()));
        out
    }
}

impl SearchIndex {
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
}
