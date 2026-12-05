//! What the Timeline's pickers offer: the sessions (Session of this event, Show one session,
//! Session for new events) and the events (Place after). Each is a [`ChoiceList`], made once
//! for each change of what it lists (`TimelinePage::follow_choices`), never at a frame or a
//! key: a search reads the list's name index, and a picker asks for the rows in view only.
use super::{Book, Kind, day_numbers};
use splat_content::matching::{NameList, Shown};
use std::collections::HashMap;
use std::hash::Hash;
use std::path::Path;
use uuid::Uuid;

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many rows the lists gave a picker, and how many searches they ran: a test counts
    /// the work, not the time.
    pub static ROWS_GIVEN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub static SEARCHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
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
    rows: Vec<ChoiceRow<K>>,
    by_key: HashMap<K, usize>,
    names: NameList,
}

impl<K> Default for ChoiceList<K> {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            by_key: HashMap::new(),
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
        let rows: Vec<(K, String, Option<String>)> = rows.into_iter().collect();
        let mut count: HashMap<String, usize> = HashMap::new();
        for (_, words, _) in &rows {
            *count.entry(words.to_lowercase()).or_default() += 1;
        }
        let names = NameList::new(rows.iter().map(|(_, words, _)| words.as_str()));
        let rows: Vec<ChoiceRow<K>> = rows
            .into_iter()
            .enumerate()
            .map(|(place, (key, words, file))| {
                let shared = count.get(&words.to_lowercase()).is_some_and(|n| *n > 1);
                let detail = shared.then(|| match file {
                    Some(file) => ChoiceDetail::File(file),
                    None => ChoiceDetail::Place(place + 1),
                });
                ChoiceRow { key, words, detail }
            })
            .collect();
        let by_key = rows
            .iter()
            .enumerate()
            .map(|(place, row)| (row.key.clone(), place))
            .collect();
        Self {
            rows,
            by_key,
            names,
        }
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The row of `key`, by a look-up.
    pub fn get(&self, key: &K) -> Option<&ChoiceRow<K>> {
        self.by_key.get(key).map(|&place| &self.rows[place])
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
            .map(|place| self.rows[place].clone())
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

/// The events, for Place after: each event's label, its day and its session's short label,
/// in story order. One pass over the events, with the sessions looked up by id.
pub fn events(book: &Book, sessions: &ChoiceList<Uuid>) -> ChoiceList<String> {
    let days = day_numbers(book.events());
    ChoiceList::new(book.events().iter().zip(days).map(|(event, day)| {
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
        (event.id.clone(), label, None)
    }))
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
            (north, Path::new("North/Arrival.md"), "Session 3 · Arrival".to_owned()),
            (south, Path::new("South/Arrival.md"), "Session 3 · Arrival".to_owned()),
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
