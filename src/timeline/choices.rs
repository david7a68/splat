//! What the Timeline's pickers offer: the sessions (Session of this event, Show one session,
//! Session for new events) and the events (Place after). Each is a [`ChoiceList`], made once
//! for each change of what it lists (`TimelinePage::follow_choices`), never at a frame or a
//! key; an edit of one event's form changes only that event's entry (`set_words`). A search
//! reads the list's name index, and a picker asks for the rows in view only.
use super::{Book, Event, Kind, day_numbers};
use splat_content::matching::{NameList, Shown};
use std::collections::HashMap;
use std::hash::Hash;
use std::path::Path;
use uuid::Uuid;

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many rows the lists gave a picker, how many searches they ran and how many event
    /// labels they made: a test counts the work, not the time.
    pub static ROWS_GIVEN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub static SEARCHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub static LABELS_MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// One choice: its key, its words, and what tells it from another of its words.
#[derive(Clone, Debug, PartialEq)]
pub struct ChoiceRow<K> {
    pub key: K,
    pub words: String,
    /// Set only while another row has the same words (in any case).
    pub detail: Option<ChoiceDetail>,
}

/// What tells a row from another of its words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChoiceDetail {
    /// Its file, from the campaign's folder.
    File(String),
    /// Its place in story order, from 1.
    Place(usize),
}

/// A list a picker offers, in its order, with its name index. See the module's words.
pub struct ChoiceList<K> {
    entries: Vec<Entry<K>>,
    by_key: HashMap<K, usize>,
    /// How many entries have each name, in lower case: a name two have shows its detail.
    count: HashMap<String, usize>,
    names: NameList,
}

/// One entry of a list: its key, its words and its file, if it has one.
struct Entry<K> {
    key: K,
    words: String,
    file: Option<String>,
}

impl<K> Default for ChoiceList<K> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            by_key: HashMap::new(),
            count: HashMap::new(),
            names: NameList::default(),
        }
    }
}

/// The rows a search found, less the one row the picker leaves out (the open event in its own
/// Place after).
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    shown: Shown,
    /// The found row that is left out.
    skip: Option<usize>,
}

impl Found {
    pub fn len(&self) -> usize {
        self.shown.len() - usize::from(self.skip.is_some())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The place in the list of row `row`.
    fn place(&self, row: usize) -> Option<usize> {
        let row = match self.skip {
            Some(skip) if row >= skip => row + 1,
            _ => row,
        };
        self.shown.at(row)
    }

    /// The row of the list's place `place`, if found and not left out.
    fn row_of(&self, place: usize) -> Option<usize> {
        let row = self.shown.row_of(place)?;
        match self.skip {
            Some(skip) if row == skip => None,
            Some(skip) if row > skip => Some(row - 1),
            _ => Some(row),
        }
    }
}

impl<K: Clone + Eq + Hash> ChoiceList<K> {
    /// The list of `rows` (key, words, file), in their order. A file is shown only for rows
    /// whose words another row has; with no file, a row's place tells them apart.
    fn new(rows: impl IntoIterator<Item = (K, String, Option<String>)>) -> Self {
        let entries: Vec<Entry<K>> = rows
            .into_iter()
            .map(|(key, words, file)| Entry { key, words, file })
            .collect();
        let mut count: HashMap<String, usize> = HashMap::new();
        for entry in &entries {
            *count.entry(entry.words.to_lowercase()).or_default() += 1;
        }
        let names = NameList::new(entries.iter().map(|entry| entry.words.as_str()));
        let by_key = entries
            .iter()
            .enumerate()
            .map(|(place, entry)| (entry.key.clone(), place))
            .collect();
        Self {
            entries,
            by_key,
            count,
            names,
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The place of `key` in the list, by a look-up.
    pub fn place(&self, key: &K) -> Option<usize> {
        self.by_key.get(key).copied()
    }

    /// The row at `place`, with its detail while another row has its words.
    fn row(&self, place: usize) -> ChoiceRow<K> {
        let entry = &self.entries[place];
        let shared = self
            .count
            .get(&entry.words.to_lowercase())
            .is_some_and(|n| *n > 1);
        ChoiceRow {
            key: entry.key.clone(),
            words: entry.words.clone(),
            detail: shared.then(|| match &entry.file {
                Some(file) => ChoiceDetail::File(file.clone()),
                None => ChoiceDetail::Place(place + 1),
            }),
        }
    }

    /// The row of `key`, by a look-up.
    pub fn get(&self, key: &K) -> Option<ChoiceRow<K>> {
        self.place(key).map(|place| self.row(place))
    }

    /// The words of `key` are now `words`: its entry, its name in the index and the counts of
    /// its old and new words change, and nothing else (`NameList::rename`).
    pub fn set_words(&mut self, key: &K, words: String) {
        let Some(place) = self.place(key) else {
            return;
        };
        let entry = &mut self.entries[place];
        if entry.words == words {
            return;
        }
        let old = entry.words.to_lowercase();
        if let Some(n) = self.count.get_mut(&old) {
            *n -= 1;
            if *n == 0 {
                self.count.remove(&old);
            }
        }
        *self.count.entry(words.to_lowercase()).or_default() += 1;
        self.names.rename(place, &words);
        entry.words = words;
    }

    /// The rows whose words hold `words` (trimmed and in lower case), in the list's order,
    /// less `leave_out`'s.
    pub fn find(&self, words: &str, leave_out: Option<&K>) -> Found {
        #[cfg(any(test, feature = "test-support"))]
        SEARCHES.with(|count| count.set(count.get() + 1));
        let shown = self.names.holding(words);
        let skip = leave_out
            .and_then(|key| self.by_key.get(key))
            .and_then(|&place| shown.row_of(place));
        Found { shown, skip }
    }

    /// The found rows in `range`.
    pub fn rows(&self, found: &Found, range: std::ops::Range<usize>) -> Vec<ChoiceRow<K>> {
        let rows: Vec<ChoiceRow<K>> = range
            .filter_map(|row| found.place(row))
            .map(|place| self.row(place))
            .collect();
        #[cfg(any(test, feature = "test-support"))]
        ROWS_GIVEN.with(|count| count.set(count.get() + rows.len()));
        rows
    }

    /// The found row of `key`: a look-up, then a binary search.
    pub fn position(&self, found: &Found, key: &K) -> Option<usize> {
        found.row_of(*self.by_key.get(key)?)
    }
}

/// The sessions, for the Timeline's session pickers: each listed note's id, label and file,
/// its path from the session folder whole (`North/Arrival.md`), so two of one label in two
/// folders show two details.
pub fn sessions<'a>(notes: impl IntoIterator<Item = (Uuid, &'a Path, String)>) -> ChoiceList<Uuid> {
    ChoiceList::new(notes.into_iter().map(|(id, path, label)| {
        let file = path
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        (id, label, Some(file))
    }))
}

/// The events, for Place after: each event's label (`event_label`), in story order, and each
/// one's day. One pass over the events, with the sessions looked up by id.
pub fn events(book: &Book, sessions: &ChoiceList<Uuid>) -> (ChoiceList<String>, Vec<u32>) {
    let days = day_numbers(book.events());
    let list = ChoiceList::new(
        book.events()
            .iter()
            .zip(&days)
            .map(|(event, &day)| (event.id.clone(), event_label(event, day, sessions), None)),
    );
    (list, days)
}

/// Event `event`'s words in Place after: its label, its day and its session's short label.
pub fn event_label(event: &Event, day: u32, sessions: &ChoiceList<Uuid>) -> String {
    #[cfg(any(test, feature = "test-support"))]
    LABELS_MADE.with(|count| count.set(count.get() + 1));
    let mut label = event.label(day);
    if event.kind != Kind::Day && day > 0 {
        label.push_str(&format!(" · Day {day}"));
    }
    if let Some(session) = event.own_session().and_then(|id| sessions.get(&id)) {
        label.push_str(&format!(
            " · {}",
            super::page::short_session(&session.words)
        ));
    }
    label
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_list_finds_by_its_index_and_tells_rows_of_one_name_apart() {
        let list = ChoiceList::new([
            ("a", "Long rest".to_owned(), None),
            ("b", "Bridge fight".to_owned(), None),
            ("c", "Long Rest".to_owned(), None),
            ("d", "Session 2".to_owned(), Some("Session 2.md".to_owned())),
            (
                "e",
                "Session 2".to_owned(),
                Some("Session 2 (copy).md".to_owned()),
            ),
        ]);
        let found = list.find("rest", None);
        let rows = list.rows(&found, 0..found.len());
        assert_eq!(
            rows.iter()
                .map(|row| (row.key, row.detail.clone()))
                .collect::<Vec<_>>(),
            [
                ("a", Some(ChoiceDetail::Place(1))),
                ("c", Some(ChoiceDetail::Place(3)))
            ],
            "two of one name (any case) say their places"
        );
        let found = list.find("session", None);
        let rows = list.rows(&found, 0..found.len());
        assert_eq!(
            rows.iter()
                .map(|row| row.detail.clone())
                .collect::<Vec<_>>(),
            [
                Some(ChoiceDetail::File("Session 2.md".to_owned())),
                Some(ChoiceDetail::File("Session 2 (copy).md".to_owned()))
            ],
            "and their files, where they have one"
        );
        assert_eq!(
            list.get(&"b").unwrap().detail,
            None,
            "a name of its own says nothing more"
        );
        // A changed entry is found by its new words, and the counts follow: a name two shared
        // and one left says nothing more.
        let mut changed = ChoiceList::new([
            ("a", "Long rest".to_owned(), None),
            ("b", "Bridge fight".to_owned(), None),
            ("c", "Long Rest".to_owned(), None),
        ]);
        changed.set_words(&"c", "Camp".to_owned());
        let found = changed.find("camp", None);
        assert_eq!(changed.rows(&found, 0..found.len()).len(), 1);
        assert_eq!(changed.position(&found, &"c"), Some(0));
        assert_eq!(changed.find("rest", None).len(), 1);
        assert_eq!(changed.get(&"a").unwrap().detail, None);
        changed.set_words(&"b", "LONG REST".to_owned());
        assert_eq!(
            changed.get(&"b").unwrap().detail,
            Some(ChoiceDetail::Place(2))
        );
        // The left-out row is neither drawn nor found; the rows after it move up one.
        let found = list.find("", Some(&"b"));
        assert_eq!(found.len(), 4);
        let keys: Vec<&str> = list.rows(&found, 0..4).iter().map(|row| row.key).collect();
        assert_eq!(keys, ["a", "c", "d", "e"]);
        for (row, key) in keys.iter().enumerate() {
            assert_eq!(list.position(&found, key), Some(row), "{key}");
        }
        assert_eq!(list.position(&found, &"b"), None);
        // Two sessions of one number and title in two folders show their paths from the
        // session folder, not one file name twice.
        let (north, south) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let sessions = sessions([
            (
                north,
                Path::new("North/Arrival.md"),
                "Session 3 · Arrival".to_owned(),
            ),
            (
                south,
                Path::new("South/Arrival.md"),
                "Session 3 · Arrival".to_owned(),
            ),
        ]);
        assert_eq!(
            [north, south].map(|id| sessions.get(&id).and_then(|row| row.detail.clone())),
            [
                Some(ChoiceDetail::File("North/Arrival.md".to_owned())),
                Some(ChoiceDetail::File("South/Arrival.md".to_owned()))
            ],
            "two sessions of one label show their folders"
        );
    }
}
