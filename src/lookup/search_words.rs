//! The words in Lookup's search field. Only a search (`Lookup::set_query`) puts words in it,
//! so every way into a search (the field, Trackers' field, a link to a missing note) gets the
//! same matches and the same handling of an empty result. Other code reads the words, or
//! empties the field when something else opens.

use super::super::{Hit, Landing, Lookup};

#[derive(Default)]
pub struct SearchWords {
    text: String,
    pub(in crate::lookup) pending: Option<Pending>,
}

pub(in crate::lookup) struct Pending {
    pub generation: u64,
    pub answer: std::sync::mpsc::Receiver<(Vec<Hit>, bool)>,
    pub open_best: bool,
}

impl SearchWords {
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The field names nothing: an entry opened from elsewhere, or Clear.
    pub fn clear(&mut self) {
        self.text.clear();
        self.pending = None;
    }
}

impl std::ops::Deref for SearchWords {
    type Target = str;

    fn deref(&self) -> &str {
        &self.text
    }
}

impl Lookup {
    /// The DM typed in the search field: the matches follow, and the best one opens while the
    /// other answers stay in view (one search is one step on Back's trail).
    pub fn set_query(&mut self, words: &str) {
        if self.on_trackers() {
            if words.is_empty() {
                return;
            }
            self.leave_trackers();
            if self.query.as_str() == words {
                self.open_results();
                return;
            }
        }
        if self.query.as_str() == words {
            return;
        }
        self.cancel_pending_navigation();
        self.query.pending = None;
        self.query.text = words.to_owned();
        if self.query.trim().is_empty() {
            self.typed_shown = false;
            self.selected = None;
            self.highlight = None;
        } else if self.index.is_none() {
            self.waiting_for = Some(super::super::WaitingFor::Search);
            return;
        }
        self.show_query_matches();
    }

    pub(in crate::lookup) fn show_query_matches(&mut self) {
        let query = self.refresh_matches();
        if let Some(job) = &mut self.query.pending {
            job.open_best = true;
        } else if !query.is_empty() && self.index.is_some() {
            self.open_best();
        }
    }

    pub(in crate::lookup) fn open_best(&mut self) {
        let matches = self
            .matches
            .as_ref()
            .map_or(&[][..], |found| found.hits.as_slice());
        self.results_open = matches.len() != 1;
        match matches.first().copied() {
            Some(hit) => self.preview_result(&self.index.clone().unwrap(), hit),
            None => self.show_nothing_typed(),
        }
        self.remember_result(0);
    }

    pub(in crate::lookup) fn preview_result(
        &mut self,
        index: &super::super::ContentIndex,
        hit: Hit,
    ) {
        match hit {
            Hit::Entry(top) => {
                let (position, heading) = index.target_of(top);
                self.show_typed(Landing::Entry(position));
                self.reader.show_heading(heading);
            }
            Hit::Heading(at, n) => {
                let heading = index.items[at].headings[n].clone();
                self.show_typed(Landing::Entry(at));
                self.reader.show_heading(Some(heading));
            }
            Hit::Written(top) => self.show_typed(Landing::Written(top)),
        }
    }

    /// Display an explicit name without opening a search hit. The caller
    /// already chose the entry or the exact link could not be resolved.
    pub(in crate::lookup) fn show_query_without_opening(&mut self, name: &str) {
        self.query.pending = None;
        name.clone_into(&mut self.query.text);
    }
}
