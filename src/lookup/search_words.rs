//! The words in Lookup's search field. Only a search (`Lookup::set_query`) puts words in it,
//! so every way into a search (the field or a link to a missing note) gets the
//! same matches and the same handling of an empty result. Other code reads the words, or
//! empties the field when something else opens.

use super::super::{Hit, Landing, Lookup, Matches, WaitingFor, WrittenIn};

#[derive(Default)]
pub struct SearchWords {
    text: String,
    /// Only a result selection requests a jump. History restores its scroll.
    written_jump: Option<(WrittenIn, crate::design::memo::Revision)>,
    pub(super) create_error: Option<String>,
    pub(super) place: Option<crate::world::SuggestedPlace>,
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
        self.create_error = None;
        self.place = None;
        self.written_jump = None;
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
        self.results_open = self.match_count() != 1;
        if self.query.matches().is_some_and(|found| found.ambiguous) {
            self.show_nothing_typed();
            return;
        }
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
        let Some(hit) = found.hits.get(row) else {
            return false;
        };
        let excerpt = if matches!(hit, Hit::Entry(at) if found.source.index.items[at].in_world()) {
            found.excerpt(row).and_then(|(_, passage)| passage)
        } else {
            None
        };
        self.preview_result(&found.source.index.clone(), hit, excerpt);
        true
    }

    pub(in crate::lookup) fn preview_result(
        &mut self,
        index: &super::super::ContentIndex,
        hit: Hit,
        excerpt: Option<crate::world::Passage>,
    ) {
        match hit {
            Hit::Entry(top) => {
                let (position, heading) = index.target_of(top);
                let target = heading.map(crate::world::Passage::Heading).or(excerpt);
                self.preview_passage(index, position, target);
            }
            Hit::Heading(at, n) => {
                let heading = index.items[at].searchable_headings()[n].clone();
                let target = if index.items[at].unique_heading(&heading) {
                    crate::world::Passage::Heading(heading)
                } else {
                    crate::world::Passage::Section {
                        index: n,
                        words: heading,
                    }
                };
                self.preview_passage(index, at, Some(target));
            }
            Hit::Written(top) => {
                if !self.typed_shown && self.showing() == super::Showing::Written(top) {
                    self.trail.leave(self.visit());
                    self.typed_shown = true;
                }
                self.show_typed(Landing::Written(top));
                self.passage = super::super::next_made();
                self.query.written_jump = self
                    .written
                    .get(top)
                    .map(|note| (note.place.clone(), self.written_revision()));
            }
        }
    }

    pub fn take_written_jump(&mut self, at: usize) -> bool {
        let Some((place, revision)) = self.query.written_jump.take() else {
            return false;
        };
        self.written_revision() == revision
            && self.written.get(at).is_some_and(|note| note.place == place)
    }

    fn preview_passage(
        &mut self,
        index: &super::super::ContentIndex,
        at: usize,
        target: Option<crate::world::Passage>,
    ) {
        // Type-ahead is one step, including when it first finds another part
        // of the open note. Keep the previous editor for Back.
        if !self.typed_shown && target.is_some() && self.showing() == super::Showing::Entry(at) {
            self.trail.leave(self.visit());
            self.typed_shown = true;
        }
        self.show_typed(Landing::Entry(at));
        self.reader
            .show_passage(Some(index.items[at].entry.id), target.clone());
        self.target = target;
        if self.target.is_some() {
            self.jump_passage();
        }
    }

    /// Display an explicit name without opening a search hit. The caller
    /// already chose the entry or the exact link could not be resolved.
    pub(in crate::lookup) fn show_query_without_opening(&mut self, name: &str) {
        self.cancel_pending_navigation();
        self.query.replace(name);
    }
}
