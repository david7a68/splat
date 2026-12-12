//! The words in Lookup's search field. Only a search (`Lookup::set_query`) puts words in it,
//! so every way into a search (the field, Trackers' field, a link to a missing note) gets the
//! same matches and the same handling of an empty result. Other code reads the words, or
//! empties the field when something else opens.

use super::super::{Hit, Landing, Lookup};

#[derive(Default)]
pub struct SearchWords(String);

impl SearchWords {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The field names nothing: an entry opened from elsewhere, or Clear.
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

impl std::ops::Deref for SearchWords {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl Lookup {
    /// The DM typed in the search field: the matches follow, and the best one opens while the
    /// other answers stay in view (one search is one step on Back's trail).
    pub fn set_query(&mut self, words: &str) {
        if self.trackers_shown {
            if words.is_empty() {
                return;
            }
            self.leave_trackers();
            self.results_open = true;
        }
        if self.query.as_str() == words {
            return;
        }
        self.query.0 = words.to_owned();
        if self.query.trim().is_empty() {
            self.typed_shown = false;
        }
        let Some(index) = self.index.clone() else {
            return;
        };
        let query = self.refresh_matches();
        if query.is_empty() {
            return;
        }
        let matches = self
            .matches
            .as_ref()
            .map(|found| found.hits.clone())
            .unwrap_or_default();
        self.results_open = matches.len() != 1;
        match matches.first() {
            Some(Hit::Entry(top)) => {
                let (position, heading) = index.target_of(*top);
                self.show_typed(Landing::Entry(position));
                self.reader.show_heading(heading);
            }
            Some(Hit::Heading(at, n)) => {
                self.show_typed(Landing::Entry(*at));
                self.reader
                    .show_heading(Some(index.items[*at].headings[*n].clone()));
            }
            Some(Hit::Written(top)) => self.show_typed(Landing::Written(*top)),
            None => self.show_nothing_typed(),
        }
    }

    /// An entry opened from another page's own result list: the field names it, as the DM
    /// would have typed it, with no search of its own (the entry is already chosen).
    pub(in crate::lookup) fn name_entry_on_screen(&mut self, name: &str) {
        name.clone_into(&mut self.query.0);
    }
}
