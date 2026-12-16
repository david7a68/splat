//! Transient lists index the four bytes starting at each offset. A short
//! query reads one range of keys. A longer one intersects the compressed
//! sets of rows for its keys, then verifies the order on those rows only.
use super::{Typed, fts::Vocabulary, words};
use imbl::{OrdMap, Vector};
use roaring::{MultiOps, RoaringBitmap};
use rustc_hash::{FxHashMap, FxHashSet};
use std::sync::Arc;

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static DOCUMENTS_TOKENISED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static SETS_CHANGED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

type Sets = OrdMap<u32, Arc<RoaringBitmap>>;

/// Snapshots share unchanged rows and sets. An edit copies only the paths
/// to changed entries and the affected bitmaps.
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
        let build = || {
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
            (sets, vocab)
        };
        #[cfg(not(feature = "test-support"))]
        let (sets, vocab) = build();
        #[cfg(feature = "test-support")]
        let (sets, vocab) = {
            // Test windows build the same lists in separate campaigns. Gather
            // every row as usual, but share the immutable bitmaps and dictionary
            // when the mode and all the length-prefixed rows agree in order.
            static RECENT: crate::memo::Memo<(Sets, Vocabulary)> = crate::memo::Memo::new(16);
            if (32..=4096).contains(&len)
                && rows.iter().map(|s| s.len()).sum::<usize>() <= 128 * 1024
            {
                let mode = [u8::from(RANKED)];
                let key: Vec<_> = std::iter::once(mode.as_slice())
                    .chain(rows.iter().map(|row| row.as_bytes()))
                    .collect();
                RECENT.get_or(&key, build)
            } else {
                build()
            }
        };
        Self { rows, sets, vocab }
    }

    pub(super) fn text(&self, at: usize) -> &str {
        &self.rows[at]
    }

    pub(super) fn len(&self) -> usize {
        self.rows.len()
    }

    /// Replace one document, or remove it when no text is supplied.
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
            #[cfg(any(test, feature = "test-support"))]
            SETS_CHANGED.with(|n| n.set(n.get() + 1));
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

    /// Remove the last row and all its postings together.
    pub fn remove_last(&mut self, at: usize) {
        assert_eq!(self.len(), at + 1);
        self.replace(at, |_| {});
        self.rows.pop_back();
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

    /// Combine the sets for all words before reading any rows. If a
    /// filter has fewer rows, let the caller test those instead.
    fn search<'a>(
        &self,
        terms: impl Iterator<Item = (&'a str, usize)>,
        limit: usize,
    ) -> Option<Vec<u32>> {
        let mut checks = Vec::new();
        let candidates = |(word, edits): (&'a str, usize)| {
            let mut found = self.possible(word);
            let mut nearby = self.vocab.nearby(word, edits);
            nearby.retain(|w| !w.starts_with(word));
            for w in &nearby {
                found |= self.possible(w);
            }
            if word.len() > 4 || !nearby.is_empty() {
                checks.push((word, nearby));
            }
            found
        };
        let found = terms.map(candidates).reduce(|a, b| a & b)?;
        if found.len() >= limit as u64 {
            return None;
        }
        #[cfg(any(test, feature = "test-support"))]
        super::POSTINGS_READ.with(|n| n.set(n.get() + found.len() as usize));
        // Keys can occur out of order. A spelling can also outlive its
        // last occurrence, so only whole words can supply corrections.
        let matches = |&i: &u32| {
            #[cfg(any(test, feature = "test-support"))]
            if !RANKED && !checks.is_empty() {
                super::NAMES_TESTED.with(|n| n.set(n.get() + 1));
            }
            checks.iter().all(|(word, corrections)| {
                let text = self.text(i as usize);
                text.contains(word) || corrections.iter().any(|w| super::names_lower_word(text, w))
            })
        };
        Some(found.iter().filter(matches).collect())
    }

    pub fn containing<'a>(
        &self,
        parts: impl IntoIterator<Item = &'a str>,
        limit: usize,
    ) -> Option<Vec<u32>> {
        self.search(
            parts.into_iter().filter(|s| !s.is_empty()).map(|s| (s, 0)),
            limit,
        )
    }

    pub fn holding_phrase(&self, phrase: &str) -> Vec<usize> {
        if phrase.is_empty() {
            return (0..self.len()).collect();
        }
        self.containing([phrase], usize::MAX)
            .unwrap()
            .into_iter()
            .map(|i| i as usize)
            .collect()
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
    /// For a single short word every posting is an exact substring hit.
    /// There is no spelling correction or word-order check. Count the union
    /// directly, without materializing a vector of every matching document.
    pub fn short_word_count(&self, word: &str) -> Option<usize> {
        (matches!(word.len(), 1..=3) && word.chars().all(char::is_alphanumeric))
            .then(|| self.possible(word).len() as usize)
    }

    /// Rank matching prose with the same tiers as the persisted body index.
    pub fn text_matches(&self, typed: &Typed) -> impl Iterator<Item = (usize, super::Rank)> {
        self.candidates(typed)
            .into_iter()
            .filter_map(move |at| Some((at, typed.with_text(None, self.text(at), 7)?)))
    }

    /// Every match contains each significant word or one of its possible
    /// corrections. A field can only narrow that set when it checks the rank.
    pub fn matching(&self, typed: &Typed, facts: bool, limit: usize) -> Option<Vec<u32>> {
        if !typed.words.is_empty() {
            self.search(typed.terms(), limit)
        } else if facts {
            self.containing(typed.phrase().split(' '), limit)
        } else {
            self.containing([typed.phrase()], limit)
        }
    }

    pub fn candidates(&self, typed: &Typed) -> Vec<usize> {
        match self.matching(typed, false, usize::MAX) {
            None => (0..self.len()).collect(),
            Some(found) => found.into_iter().map(|i| i as usize).collect(),
        }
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
    fn the_dictionary_finds_exactly_the_words_within_the_limit() {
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
        let index = SearchIndex::new(texts.len(), |doc, add| add(&texts[doc]));
        let mut typed_words: Vec<String> = (0..300).map(|_| seed.word()).collect();
        for word in &longs {
            let once = changed(&mut seed, word);
            let twice = changed(&mut seed, &once);
            typed_words.extend([word.clone(), once, twice]);
        }
        typed_words.push(long(&mut seed, 16_384));
        let all: std::collections::BTreeSet<_> =
            texts.iter().flat_map(|text| words(text)).collect();

        for typed in typed_words {
            for limit in 1..=2 {
                let found = index.vocab.nearby(&typed, limit);
                let every = all
                    .iter()
                    .filter(|word| within(word, &typed, limit))
                    .map(|word| word.to_string())
                    .collect();
                let short: String = typed.chars().take(12).collect();
                assert_eq!(found, every, "{short}… within {limit}");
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
        let index = SearchIndex::new(texts.len(), |doc, add| add(texts[doc]));
        let held = |run: &str| index.holding_phrase(run);
        assert_eq!(held("wol"), [0, 1, 2]);
        assert_eq!(held("olf"), [0, 1]);
        assert!(held("wolfs").is_empty());
        assert_eq!(index.containing(["olf", "a"], usize::MAX), Some(vec![1]));
        assert_eq!(index.containing(["olf", "win"], usize::MAX), Some(vec![1]));
        assert_eq!(
            index.matching(&Typed::new("olf win"), true, usize::MAX),
            Some(vec![1])
        );
        assert_eq!(index.containing(["w"], 1), None);
        // The same rows can feed a literal list and a ranked search. Only
        // the latter has a dictionary for misspellings. Each snapshot owns its edits.
        let row =
            |at, add: &mut dyn FnMut(&str)| add(if at == 5 { "winter wolf" } else { "summer" });
        let literal = LiteralIndex::new(32, row);
        let mut ranked = SearchIndex::new(32, row);
        let other = SearchIndex::new(32, row);
        ranked.replace(5, |add| add("otter"));
        assert_eq!(literal.holding_phrase("wolf"), [5]);
        assert_eq!(other.matching(&Typed::new("wlof"), true, 32), Some(vec![5]));
        assert!(ranked.holding_phrase("wolf").is_empty());

        // Every path has "res" and "est" in different places. A search
        // for "rest" should never need to read the whole package.
        let paths = SearchIndex::new(1_000, |i, add| add(&format!("bestiary/creatures/{i}")));
        super::super::POSTINGS_READ.set(0);
        assert_eq!(
            paths.matching(&Typed::new("rest"), true, 1_000),
            Some(vec![])
        );
        assert_eq!(super::super::POSTINGS_READ.get(), 0);
        // A common correction must not exhaust the filter budget before
        // the other word narrows the search.
        for q in ["wlof winter", "winter wlof"] {
            super::super::POSTINGS_READ.set(0);
            assert_eq!(index.matching(&Typed::new(q), true, 2), Some(vec![1]));
            assert_eq!(super::super::POSTINGS_READ.get(), 1);
        }
        let mut next = index.clone();
        next.replace(1, |add| add("otter"));
        assert_eq!(next.holding_phrase("olf"), [0]);
        assert_eq!(next.holding_phrase("otter"), [1]);
        assert_eq!(held("olf"), [0, 1]);
        assert!(held("otter").is_empty());
        // All keys can occur without the phrase. Single-byte keys also
        // have to cover the last byte of a row and a one-byte row.
        let odd = [
            " \" ",
            "a  b",
            "a\0b",
            "a\x01b",
            "🌊🧚",
            "éé",
            "ab bc",
            "abc",
            "c",
            "abcd bcde",
            "abcde",
        ];
        let unusual = LiteralIndex::new(odd.len(), |at, add| add(odd[at]));
        for q in [
            " ", "  ", "\0", "\x01", "é", "🌊", "\"", "a  b", "a b", "abc", "c", "b bc", "abcde",
            "bcde", "🧚",
        ] {
            let expected: Vec<_> = odd
                .iter()
                .enumerate()
                .filter(|(_, s)| s.contains(q))
                .map(|(i, _)| i)
                .collect();
            assert_eq!(unusual.holding_phrase(q), expected, "{q:?}");
        }
        assert_eq!(index.matching(&Typed::new(" "), true, usize::MAX), None);
        let long = format!("{} lantern", "é".repeat(16_384));
        let pasted = SearchIndex::new(1, |_, add| add(&long));
        assert_eq!(pasted.candidates(&Typed::new("lantren")), [0]);
        let docs = |query: &str| index.candidates(&Typed::new(query));
        assert_eq!(docs("(pa"), [2]);
        assert_eq!(docs("-"), [3]);
        assert_eq!(docs("!"), Vec::<usize>::new());
        assert_eq!(docs(""), [0, 1, 2, 3]);
    }

    /// The candidates and the phrase holders of each of `typed`, in `followed` and in `fresh`.
    fn same_answers(followed: &SearchIndex, fresh: &SearchIndex, typed: &[String]) {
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
        let build = |texts: &[String]| SearchIndex::new(texts.len(), |at, add| add(&texts[at]));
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
            if at == texts.len() {
                texts.push(new.clone());
            } else {
                texts[at] = new.clone();
            }
            index.replace(at, |add| add(&new));
            if step % 50 == 0 {
                typed.push(new.split(' ').next().unwrap_or_default().to_owned());
                same_answers(&index, &build(&texts), &typed);
            }
        }
        // The last document taken out.
        texts.pop().expect("a document");
        index.replace(texts.len(), |add| add("brass lantern"));
        index.remove_last(texts.len());
        assert!(index.holding_phrase("brass lantern").is_empty());
        same_answers(&index, &build(&texts), &typed);
        // A replacement only needs the new text.
        DOCUMENTS_TOKENISED.set(0);
        index.replace(3, |add| add("zebra"));
        assert_eq!(DOCUMENTS_TOKENISED.get(), 1);
        let mut visits = |documents: usize| {
            let texts: Vec<String> = (0..documents)
                .map(|at| format!("{} w{at} {}", seed.word(), seed.word()))
                .collect();
            let earlier = build(&texts);
            let mut index = earlier.clone();
            SETS_CHANGED.set(0);
            index.replace(3, |add| add("quokka narwhal w7"));
            let first = SETS_CHANGED.get();
            assert!(first > 0);
            assert!(earlier.candidates(&Typed::new("narwhal")).is_empty());
            (first, index.candidates(&Typed::new("narwhal")))
        };
        let ((small, found_small), (large, found_large)) = (visits(1_000), visits(16_000));
        assert_eq!((found_small, found_large), (vec![3], vec![3]));
        assert!(
            large <= small + small / 2,
            "An edit touches {small} sets at 1,000 documents and {large} at 16,000"
        );
    }
}
