//! SQLite owns the postings, phrase matching and boolean operations. Expand each
//! typed word against the dictionary once, including adjacent transpositions.
use crate::matching::{Rank, Typed, words};
use fst::{IntoStreamer, Set, SetBuilder, Streamer};
use levenshtein_automata::LevenshteinAutomatonBuilder as Builder;
use rusqlite::{Connection, Result, params};
use std::{collections::BTreeSet, fmt::Write, sync::LazyLock};

pub(super) const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS docs(id INTEGER PRIMARY KEY, digest BLOB UNIQUE);
    CREATE VIRTUAL TABLE IF NOT EXISTS terms USING fts5(body, tokenize='ascii',
        content='',contentless_delete=1,detail=none,prefix='2 3');
    CREATE VIRTUAL TABLE IF NOT EXISTS literals USING fts5(body,
        tokenize='trigram case_sensitive 1',content='',contentless_delete=1);
    CREATE VIRTUAL TABLE IF NOT EXISTS vocab USING fts5vocab(terms, row);";

pub(super) fn insert(db: &Connection, id: i64, text: &str) -> Result<()> {
    // The ASCII tokenizer keeps non-ASCII letters intact. Splat has already
    // split and folded the words. The 'w' counts towards the prefix length.
    let mut terms = String::new();
    for word in words(text) {
        write!(terms, "w{word} ").unwrap();
    }
    // A trigram index cannot see queries shorter than three characters.
    let mut last = None;
    for c in text.chars() {
        if let Some(p) = last {
            write!(terms, "sx{p:x}x{:x} ", c as u32).unwrap();
        }
        write!(terms, "sx{:x} ", c as u32).unwrap();
        last = Some(c as u32);
    }
    db.prepare_cached("INSERT INTO terms(rowid,body) VALUES(?,?)")?
        .execute(params![id, terms])?;
    db.prepare_cached("INSERT INTO literals(rowid,body) VALUES(?,?)")?
        .execute(params![id, text])?;
    Ok(())
}

type Dictionary = Set<Vec<u8>>;

/// The vocabulary at open, plus at most one smaller dictionary per power of
/// two added words. A single edit never needs to reread the original index.
#[derive(Default)]
pub(super) struct Vocabulary(Vec<Dictionary>);

impl Vocabulary {
    pub fn load(db: &Connection) -> Result<Self> {
        let mut stmt = db.prepare(
            "SELECT substr(term,2) FROM vocab WHERE term>='w' AND term<'x' ORDER BY term",
        )?;
        let mut set = SetBuilder::memory();
        for word in stmt.query_map([], |row| row.get::<_, String>(0))? {
            set.insert(word?)
                .map_err(|_| rusqlite::Error::InvalidQuery)?;
        }
        Ok(Self(vec![set.into_set()]))
    }

    pub fn add(&mut self, words: BTreeSet<String>) {
        if words.is_empty() {
            return;
        }
        let mut set = Set::from_iter(words).expect("sorted words");
        while self.0.len() > 1 && self.0.last().unwrap().len().ilog2() <= set.len().ilog2() {
            let prev = self.0.pop().unwrap();
            let mut merged = SetBuilder::memory();
            merged
                .extend_stream(prev.op().add(&set).union())
                .expect("sorted union");
            set = merged.into_set();
        }
        self.0.push(set);
    }

    fn corrections(&self, word: &str, edits: usize) -> Vec<String> {
        // Bound the automaton for pasted text. Literal and prefix searches still work.
        if edits == 0 || word.chars().count() > 64 {
            return Vec::new();
        }
        static BUILDERS: LazyLock<[Builder; 2]> =
            LazyLock::new(|| [Builder::new(1, true), Builder::new(2, true)]);
        let dfa = BUILDERS[edits - 1].build_dfa(word);
        let mut out = Vec::new();
        for set in &self.0 {
            let mut found = set.search(&dfa).into_stream();
            while let Some(key) = found.next() {
                let term = std::str::from_utf8(key).expect("indexed words are UTF-8");
                if !term.starts_with(word) {
                    out.push(format!("\"w{term}\""));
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
        let mut read = |sql: &str, query: &str, rank: Rank| -> Result<()> {
            let mut stmt = db.prepare_cached(sql)?;
            let mut rows = stmt.query([query])?;
            while let Some(row) = rows.next()? {
                hit(row.get(0)?, rank);
            }
            Ok(())
        };
        const TERMS: &str = "SELECT rowid FROM terms WHERE terms MATCH ?";
        const LITERAL: &str = "SELECT rowid FROM literals WHERE literals MATCH ?";
        if q.chars().count() < 3 {
            let mut key = String::from("s");
            for c in q.chars() {
                write!(key, "x{:x}", c as u32).unwrap();
            }
            read(TERMS, &key, Rank::typed(7))?;
        } else {
            read(
                LITERAL,
                &format!("\"{}\"", q.replace('"', "\"\"")),
                Rank::typed(7),
            )?;
        }
        let mut exact = Vec::new();
        let mut prefix = Vec::new();
        let mut fuzzy = Vec::new();
        let mut corrected = false;
        let single = words(q).next() == Some(q);
        for (w, edits) in typed.terms() {
            exact.push(format!("\"w{w}\""));
            let start = format!("\"w{w}\"*");
            prefix.push(start.clone());
            let mut choices = self.corrections(w, edits);
            corrected |= !choices.is_empty();
            if !single {
                choices.push(start);
            }
            fuzzy.push(format!("({})", choices.join(" OR ")));
        }
        // A literal word already covers its exact and prefix results.
        if !single && !exact.is_empty() {
            read(TERMS, &exact.join(" AND "), Rank::typed(8))?;
            read(TERMS, &prefix.join(" AND "), Rank::typed(9))?;
        }
        if corrected {
            read(TERMS, &fuzzy.join(" AND "), Rank::text_typo())?;
        }
        Ok(())
    }
}
