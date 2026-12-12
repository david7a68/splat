//! In-memory FTS5 for lists. The durable body cache uses the same tokenizers,
//! posting queries and spelling dictionary (fts). List positions are local to
//! a snapshot, so these tables never go to disk.
use super::{Typed, fts, words};
use rusqlite::{Connection, Result};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Only new text is tokenised. Removing a row needs just its number.
    pub static DOCUMENTS_TOKENISED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

struct Store {
    db: Connection,
    vocab: fts::Vocabulary,
    revision: i64,
}

/// The low 32 bits of a row id are the list position. Clones share the
/// original rows. Only a position edited while another reader is open needs
/// a private revision, discarded when its last reader goes away.
#[derive(Clone)]
pub struct Index<const RANKED: bool> {
    store: Arc<Mutex<Store>>,
    changed: HashMap<u32, Arc<Revision>>,
    len: usize,
}

struct Revision {
    store: std::sync::Weak<Mutex<Store>>,
    id: i64,
}

impl Drop for Revision {
    fn drop(&mut self) {
        if let Some(store) = self.store.upgrade()
            && let Ok(store) = store.lock()
        {
            let _ = fts::remove(&store.db, self.id);
        }
    }
}

pub type SearchIndex = Index<true>;
/// Literal filters do not need word prefixes or spelling corrections.
pub type LiteralIndex = Index<false>;

impl<const RANKED: bool> Default for Index<RANKED> {
    fn default() -> Self {
        Self::new(0, |_, _| {})
    }
}

fn gather(texts: impl FnOnce(&mut dyn FnMut(&str))) -> String {
    #[cfg(any(test, feature = "test-support"))]
    DOCUMENTS_TOKENISED.with(|n| n.set(n.get() + 1));
    let mut text = String::new();
    texts(&mut |field| {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(field);
    });
    text
}

impl<const RANKED: bool> Index<RANKED> {
    fn insert(db: &Connection, id: i64, text: &str) -> Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        fts::insert(db, id, text, RANKED)
    }

    /// Index each document's lower-case fields. Callers check field boundaries
    /// and apply their own ranking to the returned candidates.
    pub fn new(len: usize, mut texts: impl FnMut(usize, &mut dyn FnMut(&str))) -> Self {
        let mut db = Connection::open_in_memory().expect("in-memory search");
        db.execute_batch(fts::SCHEMA).expect("bundled FTS5");
        let tx = db.transaction().unwrap();
        for at in 0..len {
            let text = gather(|add| texts(at, add));
            Self::insert(&tx, at as i64, &text).unwrap();
        }
        tx.commit().unwrap();
        let vocab = if RANKED {
            fts::Vocabulary::load(&db).unwrap()
        } else {
            fts::Vocabulary::default()
        };
        Self {
            store: Arc::new(Mutex::new(Store {
                db,
                vocab,
                revision: 0,
            })),
            changed: HashMap::new(),
            len,
        }
    }

    /// Replace one document, or remove it when no text is supplied.
    pub fn replace(&mut self, at: usize, texts: impl FnOnce(&mut dyn FnMut(&str))) {
        let text = gather(texts);
        let doc = u32::try_from(at).expect("fewer than 2^32 documents");
        let shared = Arc::strong_count(&self.store) > 1;
        let mut store = self.store.lock().unwrap();
        let id = if shared {
            store.revision += 1;
            (store.revision << 32) | i64::from(doc)
        } else {
            i64::from(doc)
        };
        let tx = store.db.transaction().unwrap();
        if !shared {
            fts::remove(&tx, id).unwrap();
        }
        Self::insert(&tx, id, &text).unwrap();
        tx.commit().unwrap();
        if RANKED {
            store.vocab.add(words(&text).map(str::to_owned).collect());
        }
        drop(store);
        if shared {
            self.changed.insert(
                doc,
                Arc::new(Revision {
                    store: Arc::downgrade(&self.store),
                    id,
                }),
            );
        } else {
            self.changed.remove(&doc);
        }
        self.len = self.len.max(at + 1);
    }

    pub fn keep_first(&mut self, len: usize) {
        self.len = len;
    }

    fn current(&self, id: i64) -> Option<u32> {
        let doc = id as u32;
        let current = self.changed.get(&doc).map_or(i64::from(doc), |row| row.id);
        (id == current).then_some(doc)
    }

    /// Stop at a competing scope or filter's size. None means use that
    /// smaller list and let the caller test the words on just those rows.
    fn collect(
        &self,
        limit: usize,
        query: impl FnOnce(&Store, &mut dyn FnMut(i64) -> bool) -> Result<bool>,
    ) -> Option<Vec<u32>> {
        if limit == 0 {
            return None;
        }
        let mut found = Vec::new();
        let store = self.store.lock().unwrap();
        let complete = query(&store, &mut |id| {
            #[cfg(any(test, feature = "test-support"))]
            super::POSTINGS_READ.with(|n| n.set(n.get() + 1));
            if let Some(doc) = self.current(id) {
                found.push(doc);
            }
            found.len() < limit
        })
        .expect("valid FTS5 query");
        if !complete {
            return None;
        }
        found.sort_unstable();
        found.dedup();
        Some(found)
    }

    pub fn containing<'a>(
        &self,
        parts: impl IntoIterator<Item = &'a str>,
        limit: usize,
    ) -> Option<Vec<u32>> {
        let mut parts = parts.into_iter().filter(|s| !s.is_empty()).peekable();
        parts.peek()?;
        self.collect(limit, |s, mut hit| fts::literals(&s.db, parts, &mut hit))
    }

    pub fn holding_phrase(&self, phrase: &str) -> Vec<usize> {
        if phrase.is_empty() {
            return (0..self.len).collect();
        }
        self.containing([phrase], usize::MAX)
            .unwrap()
            .into_iter()
            .map(|i| i as usize)
            .collect()
    }

    /// Compare the actual postings, including positions of literal trigrams,
    /// between a followed snapshot and a fresh load.
    #[cfg(any(test, feature = "test-support"))]
    pub fn postings(&self) -> Vec<String> {
        let store = self.store.lock().unwrap();
        let mut out = Vec::new();
        for table in ["terms", "literals"] {
            store.db.execute_batch(&format!("CREATE VIRTUAL TABLE IF NOT EXISTS temp.{table}_rows USING fts5vocab(main,{table},instance)")).unwrap();
            let mut stmt = store
                .db
                .prepare(&format!("SELECT term,doc,offset FROM {table}_rows"))
                .unwrap();
            let mut rows = stmt.query([]).unwrap();
            while let Some(row) = rows.next().unwrap() {
                if let Some(doc) = self.current(row.get(1).unwrap()) {
                    let term: String = row.get(0).unwrap();
                    let offset: Option<i64> = row.get(2).unwrap();
                    out.push(format!("{table} {term:?} {doc} {offset:?}"));
                }
            }
        }
        out.sort_unstable();
        out
    }
}

impl SearchIndex {
    /// Library also allows separate fragments across name and fact fields.
    pub fn matching(&self, typed: &Typed, facts: bool, limit: usize) -> Option<Vec<u32>> {
        let q = typed.phrase();
        if q.is_empty() {
            return None;
        }
        self.collect(limit, |s, mut hit| {
            let complete = if facts {
                fts::literals(
                    &s.db,
                    q.split(' ').filter(|part| !part.is_empty()),
                    &mut hit,
                )?
            } else {
                fts::literals(&s.db, [q], &mut hit)?
            };
            if !complete {
                return Ok(false);
            }
            s.vocab.terms(&s.db, typed, false, &mut |id, _| hit(id))
        })
    }

    pub fn candidates(&self, typed: &Typed) -> Vec<usize> {
        match self.matching(typed, false, usize::MAX) {
            None => (0..self.len).collect(),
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
        let store = index.store.lock().unwrap();
        for typed in typed_words {
            for limit in 1..=2 {
                let found = store.vocab.nearby(&typed, limit);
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
        let mut next = index.clone();
        next.replace(1, |add| add("otter"));
        assert_eq!(next.holding_phrase("olf"), [0]);
        assert_eq!(next.holding_phrase("otter"), [1]);
        assert_eq!(held("olf"), [0, 1]);
        assert!(held("otter").is_empty());
        let odd = [" \" ", "a  b", "a\0b", "a\x01b", "🌊🧚", "éé"];
        let unusual = LiteralIndex::new(odd.len(), |at, add| add(odd[at]));
        for q in [" ", "  ", "\0", "\x01", "é", "🌊", "\"", "a  b", "a b"] {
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
        index.replace(texts.len(), |_| {});
        index.keep_first(texts.len());
        same_answers(&index, &build(&texts), &typed);
        // A replacement only needs the new text.
        DOCUMENTS_TOKENISED.set(0);
        index.replace(3, |add| add("zebra"));
        assert_eq!(DOCUMENTS_TOKENISED.get(), 1);
        let mut visits = |documents: usize| {
            let texts: Vec<String> = (0..documents)
                .map(|at| format!("{} w{at} {}", seed.word(), seed.word()))
                .collect();
            let mut index = build(&texts);
            let before = index.store.lock().unwrap().db.total_changes();
            index.replace(3, |add| add("quokka narwhal w7"));
            let first = index.store.lock().unwrap().db.total_changes() - before;
            assert!(first > 0);
            (first, index.candidates(&Typed::new("narwhal")))
        };
        let ((small, found_small), (large, found_large)) = (visits(1_000), visits(16_000));
        assert_eq!((found_small, found_large), (vec![3], vec![3]));
        assert!(
            large <= small + small / 2,
            "SQLite changes {small} rows at 1,000 documents and {large} at 16,000"
        );
    }
}
