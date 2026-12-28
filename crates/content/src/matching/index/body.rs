//! Common words in note text. A word has one position in the dictionary
//! and a set of notes. The size of the longest note never sets the number
//! of columns. BodyIndex keeps text outside its budget in the exact text
//! index. LiteralWordIndex admits every word, including parts of numbers.
use super::super::shelf::ends_in_number;
use super::{
    Columns, Form, FxHashMap, FxHashSet, OrdMap, RoaringBitmap, SearchIndex, Texts, Vector,
    Vocabulary, plain, took, words,
};
use roaring::MultiOps;
use std::sync::Arc;

struct Limit {
    bytes: usize,
    words: usize,
}

const SHORT: Limit = Limit {
    bytes: 12 * 1024,
    words: 768,
};
const LONG: Limit = Limit {
    bytes: 24 * 1024,
    words: 1_536,
};
const WORD_BYTES: usize = 64;
const DICTIONARY: usize = 65_536;
const MEMBERSHIPS: usize = 2_000_000;
const ALWAYS_EXPAND: u64 = 256;

#[derive(Clone, Default)]
pub struct BodyIndex {
    text: SearchIndex,
    words: Arc<WordLists>,
}

impl BodyIndex {
    pub fn new(len: usize, texts: impl FnMut(usize, &mut dyn FnMut(&str))) -> Self {
        let text = SearchIndex::new(len, texts);
        let words = Arc::new(WordLists::new(&text.rows));
        Self { text, words }
    }

    pub fn replace(&mut self, at: usize, texts: impl FnOnce(&mut dyn FnMut(&str))) {
        let old = self.text.rows.get(at).cloned();
        self.text.replace(at, texts);
        let old = old.as_deref().unwrap_or_default();
        let new = self.text.text(at);
        if old != new && (old.len() <= LONG.bytes || new.len() <= LONG.bytes) {
            Arc::make_mut(&mut self.words).replace(at as u32, old, new);
        }
    }

    // For a broad search, compare the number of word lists with
    // the text checks they could save. Both paths check skipped
    // notes. The text index already answers short literals.
    fn use_lists(&self, forms: &[Form], of: Option<&RoaringBitmap>, lists: u64) -> bool {
        if lists <= ALWAYS_EXPAND {
            return true;
        }
        // A filter leaves at most one check per form per remaining note.
        if of.is_some_and(|of| of.len() * forms.len() as u64 <= lists) {
            return false;
        }
        let mut checks = 0;
        for form in forms.iter().filter(|form| !form.is_plain()) {
            let mut rows = self.text.possible(form.words());
            rows -= &self.words.skipped;
            checks += of.map_or_else(|| rows.len(), |of| rows.intersection_len(of));
            if checks > lists {
                return true;
            }
        }
        false
    }

    pub fn holding_phrase(&self, phrase: &str) -> Vec<usize> {
        self.text.holding_phrase(phrase)
    }
}

impl Texts for BodyIndex {
    fn holding(&self, forms: &[Form], of: Option<&RoaringBitmap>) -> RoaringBitmap {
        if forms.is_empty() || of.is_some_and(RoaringBitmap::is_empty) {
            return RoaringBitmap::new();
        }
        let Some(ids) = self
            .words
            .expand(forms)
            .filter(|ids| self.use_lists(forms, of, ids.len()))
        else {
            return self.text.holding(forms, of);
        };
        let mut found = self.words.rows(&ids);
        if let Some(of) = of {
            found &= of;
        }
        if !self.words.skipped.is_empty() {
            let mut left = self.words.skipped.clone();
            if let Some(of) = of {
                left &= of;
            }
            if !left.is_empty() {
                found |= self.text.holding(forms, Some(&left));
            }
        }
        found
    }

    fn vocabulary(&self, read: &mut dyn FnMut(&Vocabulary)) {
        self.text.vocabulary(read);
    }
}

#[derive(Clone, Default)]
struct WordLists {
    numbers: OrdMap<Arc<str>, u32>,
    spellings: Columns,
    notes: Vector<Arc<RoaringBitmap>>,
    free: Vector<u32>,
    memberships: usize,
    skipped: RoaringBitmap,
}

/// Admit a whole note or leave all of it to the text index. No term of
/// an overlong or very varied note can be lost by truncation.
fn terms(text: &str, limit: Limit) -> Option<FxHashSet<&str>> {
    if text.len() > limit.bytes {
        return None;
    }
    let mut distinct = FxHashSet::default();
    for word in words(text) {
        distinct.insert(word);
        if word.len() > WORD_BYTES || distinct.len() > limit.words {
            return None;
        }
    }
    Some(distinct)
}

fn fits(
    distinct: &FxHashSet<&str>,
    used: usize,
    memberships: usize,
    known: impl Fn(&str) -> bool,
) -> bool {
    let room = DICTIONARY - used;
    memberships + distinct.len() <= MEMBERSHIPS
        && (distinct.len() <= room || distinct.iter().filter(|word| !known(word)).count() <= room)
}

impl WordLists {
    fn new(rows: &Vector<Arc<str>>) -> Self {
        let mut lists = Self::default();
        let mut notes = FxHashMap::<&str, RoaringBitmap>::default();
        let mut add = |at: u32, distinct: Option<FxHashSet<_>>| {
            let Some(distinct) = distinct.filter(|set| {
                fits(set, notes.len(), lists.memberships, |word| {
                    notes.contains_key(word)
                })
            }) else {
                lists.skipped.insert(at);
                return;
            };
            lists.memberships += distinct.len();
            for word in distinct {
                notes.entry(word).or_default().insert(at);
            }
        };
        // Give short notes the first use of both budgets. Otherwise
        // one long note near the start can displace many short ones.
        let mut longer = Vec::new();
        for (at, text) in rows.iter().enumerate() {
            let words = terms(text, SHORT);
            if words.is_some() {
                add(at as u32, words);
            } else {
                longer.push((at as u32, text));
            }
        }
        for (at, text) in longer {
            add(at, terms(text, LONG));
        }
        for (word, numbers) in notes {
            lists
                .numbers
                .insert(Arc::from(word), lists.notes.len() as u32);
            lists.notes.push_back(Arc::new(numbers));
        }
        let numbered = lists
            .numbers
            .iter()
            .map(|(word, &id)| (id as usize, word.as_ref()));
        lists.spellings = Columns::numbered(numbered);
        lists
    }

    fn replace(&mut self, at: u32, old: &str, new: &str) {
        let before = if self.skipped.remove(at) {
            FxHashSet::default()
        } else {
            terms(old, LONG).expect("an indexed note fits its own budget")
        };
        self.memberships -= before.len();
        let after = terms(new, LONG)
            .filter(|set| {
                fits(set, self.numbers.len(), self.memberships, |word| {
                    self.numbers.contains_key(word)
                })
            })
            .unwrap_or_else(|| {
                self.skipped.insert(at);
                FxHashSet::default()
            });
        self.memberships += after.len();
        self.update(at, before, after);
    }

    fn update(&mut self, at: u32, before: FxHashSet<&str>, after: FxHashSet<&str>) {
        for &word in before.difference(&after) {
            let id = *self.numbers.get(word).expect("indexed word");
            let rows = Arc::make_mut(&mut self.notes[id as usize]);
            rows.remove(at);
            if rows.is_empty() {
                self.numbers.remove(word);
                self.free.push_back(id);
                self.spellings.replace(id as usize, word, "");
            }
        }
        for &word in after.difference(&before) {
            let id = match self.numbers.get(word) {
                Some(&id) => id,
                None => {
                    let id = self.free.pop_back().unwrap_or_else(|| {
                        let id = self.notes.len() as u32;
                        self.notes.push_back(Arc::default());
                        id
                    });
                    self.numbers.insert(Arc::from(word), id);
                    self.spellings.replace(id as usize, "", word);
                    id
                }
            };
            Arc::make_mut(&mut self.notes[id as usize]).insert(at);
        }
    }

    /// An alphanumeric spelling fits within one word. Phrases, punctuation
    /// and values with number boundaries need the original text.
    fn expand(&self, forms: &[Form]) -> Option<RoaringBitmap> {
        let mut ids = RoaringBitmap::new();
        for form in forms {
            let word = form.words();
            if !plain(word) {
                return None;
            }
            if word.len() > WORD_BYTES {
                continue;
            }
            match form {
                Form::Text(_) if ends_in_number(word) => return None,
                Form::Text(_) => ids |= self.spellings.holding(word),
                Form::Start(_) => ids |= self.spellings.starting_at(0, word),
                Form::Word(_) => {
                    if let Some(&id) = self.numbers.get(word) {
                        ids.insert(id);
                    }
                }
            }
        }
        Some(ids)
    }

    fn rows(&self, ids: &RoaringBitmap) -> RoaringBitmap {
        took(ids.len() as usize);
        ids.iter()
            .map(|id| self.notes[id as usize].as_ref())
            .union()
    }
}

/// A compact set of words to keep while a note waits for its place,
/// and to remove its old words when it changes.
#[derive(Default)]
pub struct LiteralWords(String);

impl LiteralWords {
    pub fn new(text: &str) -> Self {
        let mut terms = FxHashSet::default();
        for word in words(text) {
            // One letter can match most spellings. Give it its own list.
            if terms.insert(word) {
                for (at, c) in word.char_indices() {
                    terms.insert(&word[at..at + c.len_utf8()]);
                }
            }
        }
        Self(Vec::from_iter(terms).join(" "))
    }

    fn terms(&self) -> FxHashSet<&str> {
        self.0.split_ascii_whitespace().collect()
    }
}

/// Literal parts of words, including parts of numbers. Only a spelling
/// needs byte offsets. All notes using that spelling share its list.
#[derive(Default)]
pub struct LiteralWordIndex(WordLists);

impl LiteralWordIndex {
    pub fn replace(&mut self, at: u32, old: &LiteralWords, new: &LiteralWords) {
        self.0.update(at, old.terms(), new.terms());
    }

    pub fn holding(&self, part: &str) -> RoaringBitmap {
        let ids = if part.chars().nth(1).is_none() {
            self.0.numbers.get(part).copied().into_iter().collect()
        } else {
            self.0.spellings.holding(part)
        };
        self.0.rows(&ids)
    }
}
