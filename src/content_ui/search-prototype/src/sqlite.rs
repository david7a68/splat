//! Throwaway body search. FTS5 owns the postings and boolean operations.
//! `fst` and `levenshtein_automata` expand misspellings once per query word.
use super::Hits;
use fst::{IntoStreamer, Set, Streamer};
use levenshtein_automata::{Distance, LevenshteinAutomatonBuilder as Builder};
use rusqlite::{Connection, Result, params};
use splat_content_ui::matching::words;
use std::{collections::BTreeSet, fmt::Write, path::Path};

#[derive(Clone, Copy, Debug)]
pub enum Literal {
    Characters,
    Trigrams,
    Prefix,
}

pub struct Index {
    db: Connection,
    literal: Literal,
    vocab: Set<Vec<u8>>,
    additions: BTreeSet<String>,
    edits: [Builder; 2],
}

// Each scalar is a token, so FTS phrase positions include punctuation and spaces.
fn characters(s: &str) -> String {
    let mut out = String::with_capacity(4 * s.len());
    for c in s.chars() {
        write!(out, "c{:x} ", c as u32).unwrap();
    }
    out
}

fn short(s: &str) -> String {
    let mut result = String::from("s");
    for c in s.chars() {
        write!(result, "x{:x}", c as u32).unwrap();
    }
    result
}

impl Literal {
    fn insert(self, db: &Connection, id: u32, text: &str) -> Result<()> {
        // The ASCII tokenizer leaves non-ASCII characters intact. Splat has already
        // lowercased and split the words. Prefixes keep the synthetic terms separate.
        let mut terms = String::new();
        for word in words(text) {
            write!(terms, "w{word} ").unwrap();
        }
        let literal = match self {
            Self::Characters => characters(text),
            Self::Trigrams | Self::Prefix => {
                // MATCH on the native trigram tokenizer cannot see one or two characters.
                let mut last = None;
                for c in text.chars() {
                    if let Some(p) = last {
                        write!(terms, "sx{p:x}x{:x} ", c as u32).unwrap();
                    }
                    write!(terms, "sx{:x} ", c as u32).unwrap();
                    last = Some(c as u32);
                }
                text.to_owned()
            }
        };
        db.prepare_cached("INSERT OR REPLACE INTO terms(rowid,body) VALUES(?,?)")?
            .execute(params![id, terms])?;
        db.prepare_cached("INSERT OR REPLACE INTO literals(rowid,body) VALUES(?,?)")?
            .execute(params![id, literal])?;
        Ok(())
    }
}

fn connect(path: &Path) -> Result<Connection> {
    let db = Connection::open(path)?;
    db.execute_batch("PRAGMA cache_size=-8192; PRAGMA mmap_size=0; PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;")?;
    Ok(db)
}

impl Index {
    pub fn create(path: &Path, literal: Literal, docs: &[String]) -> Result<()> {
        let mut db = connect(path)?;
        let tokenizer = match literal {
            Literal::Characters => "ascii",
            Literal::Trigrams | Literal::Prefix => "trigram case_sensitive 1",
        };
        // The initial w is part of each indexed word, so 2 and 3 mean one and two letters.
        let prefix = if matches!(literal, Literal::Prefix) {
            ",prefix='2 3'"
        } else {
            ""
        };
        db.execute_batch(&format!("
            CREATE VIRTUAL TABLE terms USING fts5(body, tokenize='ascii', content='',contentless_delete=1,detail=none{prefix});
            CREATE VIRTUAL TABLE literals USING fts5(body, tokenize='{tokenizer}', content='',contentless_delete=1);
            CREATE VIRTUAL TABLE vocab USING fts5vocab(terms, row);"))?;
        let tx = db.transaction()?;
        for (i, text) in docs.iter().enumerate() {
            literal.insert(&tx, i as u32, text)?;
        }
        tx.commit()?;
        db.execute_batch("INSERT INTO terms(terms) VALUES('optimize'); INSERT INTO literals(literals) VALUES('optimize');")?;
        Ok(())
    }

    pub fn open(path: &Path, literal: Literal) -> Result<Self> {
        let db = connect(path)?;
        let mut stmt = db.prepare(
            "SELECT substr(term,2) FROM vocab WHERE term>='w' AND term<'x' ORDER BY term",
        )?;
        let words = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let vocab = Set::from_iter(words.map(Result::unwrap)).unwrap();
        drop(stmt);
        Ok(Self {
            db,
            literal,
            vocab,
            additions: BTreeSet::new(),
            edits: [Builder::new(1, true), Builder::new(2, true)],
        })
    }

    pub fn vocabulary(&self) -> usize {
        self.vocab.len()
    }

    pub fn change(&mut self, id: u32, text: Option<&str>) -> Result<()> {
        let tx = self.db.transaction()?;
        if let Some(body) = text {
            self.literal.insert(&tx, id, body)?;
        } else {
            tx.execute("DELETE FROM terms WHERE rowid=?", [id])?;
            tx.execute("DELETE FROM literals WHERE rowid=?", [id])?;
        }
        tx.commit()?;
        // An obsolete spelling has no postings. Reopening discards it.
        if let Some(body) = text {
            self.additions.extend(
                words(body)
                    .filter(|w| !self.vocab.contains(w))
                    .map(str::to_owned),
            );
        }
        Ok(())
    }

    fn corrections(&self, w: &str) -> Vec<String> {
        let edits = match w.chars().count() {
            0..=3 => return Vec::new(),
            4..=7 => 0,
            _ => 1,
        };
        let dfa = self.edits[edits].build_dfa(w);
        let mut found = self.vocab.search(&dfa).into_stream();
        let mut out = Vec::new();
        while let Some(word) = found.next() {
            let word = std::str::from_utf8(word).unwrap();
            if !word.starts_with(w) {
                out.push(format!("\"w{word}\""));
            }
        }
        out.extend(
            self.additions
                .iter()
                .filter(|word| !word.starts_with(w) && matches!(dfa.eval(word), Distance::Exact(_)))
                .map(|word| format!("\"w{word}\"")),
        );
        out
    }

    pub fn search(&self, q: &str) -> Result<Hits> {
        let mut hits = Vec::new();
        let mut read = |sql: &str, query: &str, tier: u8| -> Result<()> {
            let mut stmt = self.db.prepare_cached(sql)?;
            let mut rows = stmt.query([query])?;
            while let Some(row) = rows.next()? {
                hits.push((row.get::<_, u32>(0)?, tier))
            }
            Ok(())
        };
        const TERMS: &str = "SELECT rowid FROM terms WHERE terms MATCH ? ORDER BY rowid";
        const LITERAL: &str = "SELECT rowid FROM literals WHERE literals MATCH ? ORDER BY rowid";
        match self.literal {
            Literal::Trigrams | Literal::Prefix if q.chars().count() < 3 => {
                read(TERMS, &short(q), 0)?
            }
            Literal::Trigrams | Literal::Prefix => {
                read(LITERAL, &format!("\"{}\"", q.replace('"', "\"\"")), 0)?
            }
            Literal::Characters => read(LITERAL, &format!("\"{}\"", characters(q)), 0)?,
        }
        // Mirror Typed::new. A production implementation would expose these words.
        let mut parts = words(q).peekable();
        let mut exact = Vec::new();
        let mut prefix = Vec::new();
        let mut fuzzy = Vec::new();
        let mut corrected = false;
        let single = words(q).next() == Some(q);
        while let Some(w) = parts.next() {
            if parts.peek().is_some() && matches!(w, "a" | "an" | "and" | "of" | "the") {
                continue;
            }
            exact.push(format!("\"w{w}\""));
            let start = format!("\"w{w}\"*");
            prefix.push(start.clone());
            let mut choices = self.corrections(w);
            corrected |= !choices.is_empty();
            if !single {
                choices.push(start);
            }
            if !choices.is_empty() {
                fuzzy.push(format!("({})", choices.join(" OR ")));
            }
        }
        // A literal word already covers its exact and prefix results.
        if !single && !exact.is_empty() {
            read(TERMS, &exact.join(" AND "), 1)?;
            read(TERMS, &prefix.join(" AND "), 2)?;
        }
        if corrected {
            read(TERMS, &fuzzy.join(" AND "), 3)?;
        }
        if single && !corrected {
            return Ok(hits);
        }
        hits.sort_unstable();
        hits.dedup_by_key(|h| h.0);
        hits.sort_unstable_by_key(|&(id, tier)| (tier, id));
        Ok(hits)
    }
}
