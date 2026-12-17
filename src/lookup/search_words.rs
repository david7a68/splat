//! The words in Lookup's search field. Only a search (`Lookup::set_query`) puts words in it,
//! so every way into a search (the field or a link to a missing note) gets the
//! same matches and the same handling of an empty result. Other code reads the words, or
//! empties the field when something else opens.

use super::super::{Hit, Landing, Lookup, Matches, WaitingFor};

#[derive(Default)]
pub struct SearchWords {
    text: String,
    /// A search or history request remains pending until its results are shown.
    pub(super) requested: bool,
    pub(in crate::lookup) state: SearchState,
}

#[derive(Default)]
pub(in crate::lookup) enum SearchState {
    #[default]
    Idle,
    Pending {
        source: super::super::SearchSnapshot,
        answer: std::sync::mpsc::Receiver<Matches>,
    },
    Ready(Matches),
}

impl SearchWords {
    pub(super) fn matches(&self) -> Option<&Matches> {
        match &self.state {
            SearchState::Ready(found) => Some(found),
            _ => None,
        }
    }

    fn replace(&mut self, words: &str) {
        self.state = SearchState::Idle;
        self.requested = !words.trim().is_empty();
        words.clone_into(&mut self.text);
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The field names nothing: an entry opened from elsewhere, or Clear.
    pub fn clear(&mut self) {
        self.replace("");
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
        self.reader.drop_choice();
        self.query.replace(words);
        if self.query.trim().is_empty() {
            self.typed_shown = false;
            self.selected = None;
            self.highlight = None;
        } else {
            self.waiting_for = Some(WaitingFor::Search);
        }
        self.refresh_matches();
    }

    /// A worker can supply matches, but only the current request can open one.
    pub(super) fn open_requested_match(&mut self) {
        let accept = match self.waiting_for {
            Some(WaitingFor::Search) => false,
            Some(WaitingFor::AcceptSearch) => true,
            _ => return,
        };
        self.waiting_for = None;
        if !self.reader.link_choices().is_empty() {
            return;
        }
        self.results_open = self.hits().len() != 1;
        if !self.preview_row(0) {
            self.show_nothing_typed();
            return;
        }
        self.remember_result(0);
        if accept {
            self.close_results();
            self.focus_search = super::super::SearchFocus::Reader;
        }
    }

    pub(super) fn preview_row(&mut self, row: usize) -> bool {
        let Some(found) = self.query.matches() else {
            return false;
        };
        let Some(&hit) = found.hits.get(row) else {
            return false;
        };
        self.preview_result(&found.source.index.clone(), hit);
        true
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
        self.cancel_pending_navigation();
        self.query.replace(name);
    }
}
