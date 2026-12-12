//! SQLite owns the postings, phrase matching and boolean operations. Expand each
//! typed word against the dictionary once, including adjacent transpositions.
use crate::matching::{Rank, Typed, words};
use fst::{IntoStreamer, Set, SetBuilder, Streamer};
use levenshtein_automata::LevenshteinAutomatonBuilder as Builder;
use rusqlite::{Connection, Result, params};
use std::{collections::BTreeSet, fmt::Write, sync::LazyLock};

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

pub fn insert(db: &Connection, id: i64, text: &str, ranked: bool) -> Result<()> {
    let mut terms = String::new();
    if ranked {
        for word in words(text).map(token) {
            write!(terms, "w{word} ").unwrap();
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

type Dictionary = Set<Vec<u8>>;

/// The vocabulary at open, plus at most one smaller dictionary per power of
/// two added words. A single edit never needs to reread the original index.
#[derive(Default)]
pub struct Vocabulary(Vec<Dictionary>);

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
        let truncated: BTreeSet<_> = words.iter().map(|w| token(w)).collect();
        let mut set = Set::from_iter(truncated).expect("sorted words");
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
        for set in &self.0 {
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
        if typed.phrase().is_empty() {
            return Ok(());
        }
        literals(db, [typed.phrase()], &mut |id| {
            hit(id, Rank::typed(7));
            true
        })?;
        self.terms(db, typed, true, &mut |id, rank| {
            hit(id, rank);
            true
        })?;
        Ok(())
    }

    // A candidate list needs only the broadest match. For a body, emit the
    // more precise matches first so the first rank for a row wins.
    pub(super) fn terms(
        &self,
        db: &Connection,
        typed: &Typed,
        ranked: bool,
        hit: &mut impl FnMut(i64, Rank) -> bool,
    ) -> Result<bool> {
        let single = words(typed.phrase()).next() == Some(typed.phrase());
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
        let mut read = |terms: Vec<String>, rank| {
            rows(db, TERMS, [terms.join(" AND ")], &mut |id| hit(id, rank))
        };
        if ranked
            && !exact.is_empty()
            && (!read(exact, Rank::typed(8))? || !read(prefix, Rank::typed(9))?)
        {
            return Ok(false);
        }
        if corrected || (!ranked && !single && !fuzzy.is_empty()) {
            return read(fuzzy, Rank::text_typo());
        }
        Ok(true)
    }
}

const TERMS: &str = "SELECT rowid FROM terms WHERE terms MATCH ?";
const LITERALS: &str = "SELECT rowid FROM literals WHERE literals MATCH ?";

/// All the fragments must occur, in any order. A filter can stop the cursor
/// as soon as its own posting is narrower.
pub(super) fn literals<'a>(
    db: &Connection,
    fragments: impl IntoIterator<Item = &'a str>,
    hit: &mut impl FnMut(i64) -> bool,
) -> Result<bool> {
    let mut short = Vec::new();
    let mut long = Vec::new();
    for q in fragments {
        if q.chars().nth(2).is_none() {
            let mut key = String::from("s");
            for c in q.chars() {
                write!(key, "x{:x}", c as u32).unwrap();
            }
            short.push(key);
        } else {
            long.push(format!("\"{}\"", literal(q).replace('"', "\"\"")));
        }
    }
    match (short.is_empty(), long.is_empty()) {
        (true, true) => Ok(false),
        (false, true) => rows(db, TERMS, [short.join(" AND ")], hit),
        (true, false) => rows(db, LITERALS, [long.join(" AND ")], hit),
        (false, false) => rows(
            db,
            "SELECT literals.rowid FROM literals JOIN terms ON terms.rowid=literals.rowid
             WHERE literals MATCH ? AND terms MATCH ?",
            [long.join(" AND "), short.join(" AND ")],
            hit,
        ),
    }
}

fn rows(
    db: &Connection,
    sql: &str,
    params: impl rusqlite::Params,
    hit: &mut impl FnMut(i64) -> bool,
) -> Result<bool> {
    let mut stmt = db.prepare_cached(sql)?;
    let mut rows = stmt.query(params)?;
    while let Some(row) = rows.next()? {
        if !hit(row.get(0)?) {
            return Ok(false);
        }
    }
    Ok(true)
}
