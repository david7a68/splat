//! SQLite FTS5 for cached entry text. Transient lists and cached entries
//! share the spelling dictionary, including adjacent transpositions.
use crate::matching::{Rank, Typed, words};
use fst::{IntoStreamer, Set, SetBuilder, Streamer};
use levenshtein_automata::LevenshteinAutomatonBuilder as Builder;
use rusqlite::{Connection, Result, params};
use std::{
    collections::BTreeSet,
    fmt::Write,
    sync::{Arc, LazyLock},
};

pub const SCHEMA: &str = "
    CREATE VIRTUAL TABLE IF NOT EXISTS terms USING fts5(body, tokenize='ascii',
        content='',contentless_delete=1,detail=none,prefix='2 3');
    CREATE VIRTUAL TABLE IF NOT EXISTS literals USING fts5(body,
        tokenize='trigram case_sensitive 1',content='',contentless_delete=1);
    CREATE VIRTUAL TABLE IF NOT EXISTS vocab USING fts5vocab(terms, row);";

// Escape the two control characters that would otherwise make NUL
// indistinguishable from the end of the input in the SQLite tokenizer.
fn literal(text: &str) -> std::borrow::Cow<'_, str> {
    if text.contains(['\0', '\x01']) {
        text.replace('\x01', "\x01\x02")
            .replace('\0', "\x01\x01")
            .into()
    } else {
        text.into()
    }
}

// SQLite truncates tokens at 32 KiB, even inside a UTF-8 character. Leave
// room for the word marker. Literal searches keep the entire text.
fn token(word: &str) -> &str {
    &word[..word.floor_char_boundary(32767)]
}

pub fn insert(
    db: &Connection,
    id: i64,
    text: &str,
    mut added: Option<&mut BTreeSet<String>>,
) -> Result<()> {
    let mut terms = String::new();
    for word in words(text).map(token) {
        write!(terms, "w{word} ").unwrap();
        if let Some(set) = added.as_deref_mut() {
            set.insert(word.to_owned());
        }
    }
    // The trigram tokenizer needs three characters. Index individual
    // characters and pairs as separate keys in the position-free table.
    let mut last = None;
    for c in text.chars().map(u32::from) {
        if let Some(p) = last {
            write!(terms, "sx{p:x}x{c:x} ").unwrap();
        }
        write!(terms, "sx{c:x} ").unwrap();
        last = Some(c);
    }
    db.prepare_cached("INSERT INTO terms(rowid,body) VALUES(?,?)")?
        .execute(params![id, terms])?;
    db.prepare_cached("INSERT INTO literals(rowid,body) VALUES(?,?)")?
        .execute(params![id, literal(text)])?;
    Ok(())
}

pub fn remove(db: &Connection, id: i64) -> Result<()> {
    for sql in [
        "DELETE FROM terms WHERE rowid=?",
        "DELETE FROM literals WHERE rowid=?",
    ] {
        db.prepare_cached(sql)?.execute([id])?;
    }
    Ok(())
}

type Dictionary = Arc<Set<Vec<u8>>>;

/// The vocabulary at open, plus at most one smaller dictionary per power of
/// two added words. A single edit never needs to reread the original index.
#[derive(Clone, Default)]
pub struct Vocabulary {
    sets: Vec<Dictionary>,
    // Building an FST for every keystroke costs more than checking a
    // bounded batch of recent additions against the query.
    pending: BTreeSet<String>,
}

impl Vocabulary {
    pub(super) fn new<'a>(words: impl Iterator<Item = &'a str>) -> Self {
        let mut words: Vec<_> = words
            .collect::<rustc_hash::FxHashSet<_>>()
            .into_iter()
            .collect();
        words.sort_unstable();
        Self::from_set(Set::from_iter(words).expect("sorted words"))
    }

    fn from_set(set: Set<Vec<u8>>) -> Self {
        Self {
            sets: vec![Arc::new(set)],
            pending: BTreeSet::new(),
        }
    }

    pub fn load(db: &Connection) -> Result<Self> {
        let mut stmt = db.prepare(
            "SELECT substr(term,2) FROM vocab WHERE term>='w' AND term<'x' ORDER BY term",
        )?;
        let mut set = SetBuilder::memory();
        for word in stmt.query_map([], |row| row.get::<_, String>(0))? {
            set.insert(word?)
                .map_err(|_| rusqlite::Error::InvalidQuery)?;
        }
        Ok(Self::from_set(set.into_set()))
    }

    pub fn add<'a>(&mut self, words: impl IntoIterator<Item = &'a str>) {
        for word in words {
            if !self.sets.iter().any(|set| set.contains(word)) {
                self.pending.insert(word.to_owned());
            }
        }
        if self.pending.len() < 128 {
            return;
        }
        let mut set = Set::from_iter(std::mem::take(&mut self.pending)).expect("sorted words");
        while self.sets.len() > 1 && self.sets.last().unwrap().len().ilog2() <= set.len().ilog2() {
            let prev = self.sets.pop().unwrap();
            let mut merged = SetBuilder::memory();
            merged
                .extend_stream(prev.op().add(&set).union())
                .expect("sorted union");
            set = merged.into_set();
        }
        self.sets.push(Arc::new(set));
    }

    // A full automaton for pasted text can be very large. For long words use
    // its first 64 letters to narrow the dictionary, then check the whole word.
    pub(super) fn nearby(&self, word: &str, edits: usize) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        if edits == 0 {
            return out;
        }
        static BUILDERS: LazyLock<[Builder; 2]> =
            LazyLock::new(|| [Builder::new(1, true), Builder::new(2, true)]);
        let builder = &BUILDERS[edits - 1];
        let prefix = word.char_indices().nth(64).map(|(i, _)| &word[..i]);
        let dfa = match prefix {
            Some(start) => builder.build_prefix_dfa(start),
            None => builder.build_dfa(word),
        };
        out.extend(
            self.pending
                .iter()
                .filter(|w| super::within(w, word, edits))
                .cloned(),
        );
        for set in &self.sets {
            let mut found = set.search(&dfa).into_stream();
            while let Some(key) = found.next() {
                let term = std::str::from_utf8(key).expect("indexed words are UTF-8");
                if prefix.is_none() || super::within(term, word, edits) {
                    out.insert(term.to_owned());
                }
            }
        }
        out
    }

    pub fn search(
        &self,
        db: &Connection,
        typed: &Typed,
        mut hit: impl FnMut(i64, Rank),
    ) -> Result<()> {
        let q = typed.phrase();
        if q.is_empty() {
            return Ok(());
        }
        const TERMS: &str = "SELECT rowid FROM terms WHERE terms MATCH ?";
        const LITERALS: &str = "SELECT rowid FROM literals WHERE literals MATCH ?";
        // Emit more precise matches first. A row keeps its first rank.
        let mut read = |sql: &str, query: String, rank| -> Result<()> {
            let mut stmt = db.prepare_cached(sql)?;
            let mut rows = stmt.query([query])?;
            while let Some(row) = rows.next()? {
                hit(row.get(0)?, rank);
            }
            Ok(())
        };
        if q.chars().nth(2).is_none() {
            let mut key = String::from("s");
            for c in q.chars() {
                write!(key, "x{:x}", c as u32).unwrap();
            }
            read(TERMS, key, Rank::typed(7))?;
        } else {
            read(
                LITERALS,
                format!("\"{}\"", literal(q).replace('"', "\"\"")),
                Rank::typed(7),
            )?;
        }
        // A single word and its prefixes were already found as literals.
        let single = words(q).next() == Some(q);
        let mut exact = Vec::new();
        let mut prefix = Vec::new();
        let mut fuzzy = Vec::new();
        let mut corrected = false;
        for (w, edits) in typed.terms() {
            let w = token(w);
            let start = format!("\"w{w}\"*");
            let mut choices: Vec<_> = self
                .nearby(w, edits)
                .into_iter()
                .filter(|term| !term.starts_with(w))
                .map(|term| format!("\"w{term}\""))
                .collect();
            corrected |= !choices.is_empty();
            if !single {
                exact.push(format!("\"w{w}\""));
                prefix.push(start.clone());
                choices.push(start);
            }
            fuzzy.push(format!("({})", choices.join(" OR ")));
        }
        if !exact.is_empty() {
            read(TERMS, exact.join(" AND "), Rank::typed(8))?;
            read(TERMS, prefix.join(" AND "), Rank::typed(9))?;
        }
        if corrected {
            read(TERMS, fuzzy.join(" AND "), Rank::text_typo())?;
        }
        Ok(())
    }
}
