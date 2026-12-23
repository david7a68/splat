use crate::matching::shelf::{Form, ends_in_number, in_number};
use crate::matching::{Rank, Typed, asked::stem, words};
use fst::{Automaton, IntoStreamer, Set, SetBuilder, Streamer, automaton::Str};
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

/// The text with a sign at both ends of each number. The text index has no words, so this tells a
/// number from a part of a longer one.
fn with_ends(text: &str) -> std::borrow::Cow<'_, str> {
    const END: char = '\x03';
    let is_digit = |c: char| c.is_ascii_digit();
    if !text.contains(is_digit) {
        return text.into();
    }
    let mut out = String::with_capacity(text.len() + 16);
    let mut digit = false;
    for (at, c) in text.char_indices() {
        if is_digit(c) != digit && !in_number(text, at) {
            out.push(END);
        }
        digit = is_digit(c);
        out.push(c);
    }
    if digit {
        out.push(END);
    }
    out.into()
}

/// The table that finds these words anywhere in a text, and what to ask it.
fn anywhere(words: &str) -> (&'static str, String) {
    // A number has its ends, so also one digit has three characters.
    if words.chars().nth(2).is_none() && !ends_in_number(words) {
        return (TERMS, letters_key(words));
    }
    let words = with_ends(words);
    let words = literal(&words).replace('"', "\"\"");
    (LITERALS, format!("\"{words}\""))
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
        .execute(params![id, literal(&with_ends(text))])?;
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

/// The rows whose text has one of the forms.
pub fn holding(db: &Connection, forms: &[Form], mut found: impl FnMut(i64)) -> Result<()> {
    let asked = forms.iter().map(|form| match form {
        Form::Start(word) => (TERMS, format!("\"w{}\"*", token(word))),
        Form::Word(word) => (TERMS, format!("\"w{}\"", token(word))),
        Form::Text(words) => anywhere(words),
    });
    let asked: Vec<_> = asked.collect();
    for table in [TERMS, LITERALS] {
        let own = asked.iter().filter(|(own, _)| *own == table);
        let own: Vec<_> = own.map(|(_, query)| query.as_str()).collect();
        if !own.is_empty() {
            let mut stmt = db.prepare_cached(table)?;
            let mut rows = stmt.query([own.join(" OR ")])?;
            while let Some(row) = rows.next()? {
                found(row.get(0)?);
            }
        }
    }
    Ok(())
}

const TERMS: &str = "SELECT rowid FROM terms WHERE terms MATCH ?";
const LITERALS: &str = "SELECT rowid FROM literals WHERE literals MATCH ?";

/// The key of one or two letters in the table of words.
fn letters_key(letters: &str) -> String {
    let mut key = String::from("s");
    for c in letters.chars() {
        write!(key, "x{:x}", c as u32).unwrap();
    }
    key
}

type Dictionary = Arc<Set<Vec<u8>>>;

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

    /// The words with the stem of this one that do not start with it.
    pub(super) fn forms(&self, word: &str, out: &mut BTreeSet<String>) {
        let stem_of = stem(word);
        // `fly` and `flying` share two letters. Two letters that are a word are of no family: `sp`
        // is no form of `spy`.
        if stem_of.len() < 2 || stem_of.len() == 2 && stem_of == word {
            return;
        }
        let mut add = |known: &str| {
            if known.len() > 2 && !known.starts_with(word) && stem(known) == stem_of {
                out.insert(known.to_owned());
            }
        };
        let from = self.pending.range(stem_of.to_owned()..);
        let from = from.take_while(|known| known.starts_with(stem_of));
        from.for_each(|known| add(known));
        for set in &self.sets {
            let mut known = set.search(Str::new(stem_of).starts_with()).into_stream();
            while let Some(key) = known.next() {
                add(std::str::from_utf8(key).expect("indexed words are UTF-8"));
            }
        }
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
        // Emit more precise matches first. A row keeps its first rank.
        let mut read = |sql: &str, query: String, rank| -> Result<()> {
            let mut stmt = db.prepare_cached(sql)?;
            let mut rows = stmt.query([query])?;
            while let Some(row) = rows.next()? {
                hit(row.get(0)?, rank);
            }
            Ok(())
        };
        let (table, query) = anywhere(q);
        read(table, query, Rank::typed(7))?;
        // A single word and its prefixes were already found as literals, but not a part of a number.
        let single = words(q).next() == Some(q) && !q.contains(|c: char| c.is_ascii_digit());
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
