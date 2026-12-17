//! Lookup's panel acts and reads, free of any toolkit, for the GPUI panel
//! (`src/gui/pages/lookup/`).
#![warn(deprecated)]
use super::{
    Hit, Landing, Lookup, Matches, RESULTS_LISTED, ResultAddress, Selection, rows_shown, typed_name,
};
use crate::history::Step;
use crate::world;
use uuid::Uuid;

#[path = "search_words.rs"]
pub(crate) mod search_words;
use search_words::SearchState;

/// One result row as the panel lists it.
pub struct ResultRow {
    pub title: String,
    pub detail: String,
    /// The words around the match in the text, for the row's quiet second line.
    pub line: Option<String>,
    /// The search's words, marked in the title and the line.
    pub terms: Vec<String>,
    pub selected: bool,
    /// Where the row goes (its card, `kit::link_card`): an entry's, not a found note's.
    pub to: Option<super::card::Destination>,
}

/// A row number has meaning only in the list the DM saw.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Results {
    pub made: u64,
    pub count: usize,
}

impl Results {
    /// Click or Enter moves focus only if the row still belongs to this list.
    pub fn open(self, lookup: &mut Lookup, row: usize) -> bool {
        if row >= self.count || !self.preview(lookup, row) {
            return false;
        }
        lookup.close_results();
        true
    }

    /// Arrow keys preview a result without closing the list.
    pub fn preview(self, lookup: &mut Lookup, row: usize) -> bool {
        if self != lookup.results() || !lookup.preview_row(row) {
            return false;
        }
        if row >= self.count {
            lookup.show_all_results();
            lookup.query.requested = true;
        }
        lookup.remember_result(row);
        true
    }
}

/// The reader's Open button belongs to the campaign and file or note it showed.
#[derive(PartialEq)]
pub struct ReaderTarget(Option<Uuid>, ResultAddress);

#[derive(Debug, PartialEq)]
pub struct Excerpt {
    pub text: std::sync::Arc<str>,
    pub at: usize,
}

/// Find in a read-only entry can span several rendered documents.
pub struct ReaderMatch {
    pub words: String,
    pub options: crate::matching::FindOptions,
    pub occurrence: usize,
    pub source: Option<std::ops::Range<usize>>,
}

pub struct OpenEntry {
    pub entry: splat::content::Entry,
    pub file: super::EntryFile,
    pub passage: Option<world::Passage>,
    pub find: Option<ReaderMatch>,
}

/// What the reader part of the panel shows now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Showing {
    /// The held NPC's card.
    Generated,
    /// A found note or event (its index in the found notes).
    Written(usize),
    /// An entry of the index (its position).
    Entry(usize),
    /// The choice of a link to several notes.
    Choice,
    Nothing,
}

impl Lookup {
    /// The words in the search field.
    pub fn query(&self) -> &str {
        &self.query
    }

    /// The search field asked for the keyboard (once).
    pub fn take_focus_search(&mut self) -> super::SearchFocus {
        std::mem::take(&mut self.focus_search)
    }

    /// The words found nothing: the reader shows no entry or note that they did not find. What
    /// was on screen stays on Back's trail, as a match would leave it; the held NPC's card is not
    /// the search's, and stays.
    pub(super) fn show_nothing_typed(&mut self) {
        if !matches!(self.showing(), Showing::Entry(_) | Showing::Written(_)) {
            return;
        }
        if !self.typed_shown {
            let here = self.visit();
            self.trail.leave(here);
            self.typed_shown = true;
        }
        self.current = None;
        self.reading_written = None;
        self.selected = None;
        self.highlight = None;
        self.reader.clear();
    }

    /// The field's Clear: the reader empties too. A held NPC is not the search's: it stays held,
    /// and only Save, Discard or a new Generate ends it.
    pub fn clear_search(&mut self) {
        self.cancel_pending_navigation();
        // The entry or found note it takes off the screen goes on Back's trail, as a search's
        // match would leave it, so Back and the recent entries keep it.
        if matches!(self.showing(), Showing::Entry(_) | Showing::Written(_)) {
            let here = self.visit();
            self.trail.leave(here);
        }
        self.query.clear();
        self.selected = None;
        self.highlight = None;
        self.current = None;
        self.reader.clear();
        self.reading_written = None;
        self.typed_shown = false;
    }

    /// The matches of the words now, and whether they are a new name (worked out once per
    /// query, index and reading of the found notes), and the trimmed lowercase query.
    pub fn refresh_matches(&mut self) -> String {
        let query = self.query.trim().to_lowercase();
        if let Some(index) = self.index.clone()
            && matches!(self.query.state, SearchState::Idle)
        {
            let source = super::SearchSnapshot {
                index,
                written: self.written.clone(),
            };
            if !query.is_empty()
                && source.index.items.len() + source.written.len()
                    > crate::body_search::INLINE_LIMIT
                && let Some(ctx) = &self.search_context
            {
                let words = query.clone();
                self.query.state = SearchState::Pending {
                    source: source.clone(),
                    answer: ctx.background(move || source.find(words)),
                };
            } else {
                self.keep_matches(source.find(query.clone()));
            }
        }
        query
    }

    /// Pending hits are positions in one reading of both the index and
    /// the written notes. Preserve the user's choice when either changes.
    pub(super) fn restart_search(&mut self) {
        let pending = self.search_pending();
        self.query.state = SearchState::Idle;
        if pending {
            self.refresh_matches();
        }
    }

    pub(super) fn finish_search(&mut self) {
        let SearchState::Pending { source, answer } = &self.query.state else {
            return;
        };
        if self
            .index
            .as_ref()
            .is_none_or(|index| index.generation() != source.index.generation())
            || self.written.revision() != source.written.revision()
        {
            self.restart_search();
            return;
        }
        let answer = match answer.try_recv() {
            Ok(hits) => hits,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => source.clone().matches(
                self.query.trim().to_lowercase(),
                Default::default(),
                false,
                "",
            ),
        };
        self.keep_matches(answer);
    }

    fn keep_matches(&mut self, found: Matches) {
        let hits = &found.hits;
        let selected = self
            .selected
            .as_ref()
            .filter(|row| row.query == self.query.as_str());
        self.highlight = selected.and_then(|row| {
            // The current reader and the selected row must agree, including
            // after the session list or catalogue has been rebuilt.
            match &row.result {
                ResultAddress::Written(place) => {
                    let at = self.reading_written?;
                    if self.written.get(at)?.place != *place {
                        return None;
                    }
                    hits.position(&found.source.index, Hit::Written(at))
                }
                ResultAddress::Entry(file) => {
                    let index = self.index.as_ref()?;
                    let at = file.position_in(index)?;
                    if self.reading_written.is_some() || self.current != Some(index.entry_of(at)) {
                        return None;
                    }
                    let hit = match row.section {
                        Some(n)
                            if index.items[at].searchable_headings().get(n)
                                == file.heading.as_ref() =>
                        {
                            Hit::Heading(at, n)
                        }
                        Some(_) => return None,
                        None => Hit::Entry(at),
                    };
                    hits.position(index, hit)
                }
            }
        });
        self.show_all = selected.is_some_and(|row| row.expanded)
            || self
                .highlight
                .is_some_and(|row| row >= rows_shown(hits.len(), false));
        self.query.state = SearchState::Ready(found);
        self.open_requested_match();
    }

    /// Save the address only once, when the DM or a new search opens a row.
    pub(super) fn remember_result(&mut self, row: usize) {
        let Some(hit) = self.query.matches().and_then(|found| found.hits.get(row)) else {
            return;
        };
        let Some(result) = (match hit {
            Hit::Written(at) => self
                .written
                .get(at)
                .map(|note| ResultAddress::Written(note.place.clone())),
            _ => self.row_file(row).map(ResultAddress::Entry),
        }) else {
            return;
        };
        self.highlight = Some(row);
        self.selected = Some(Selection {
            section: match hit {
                Hit::Heading(_, n) => Some(n),
                _ => None,
            },
            query: self.query.as_str().to_owned(),
            result,
            expanded: self.show_all,
            open: self.results_open,
        });
    }

    /// How many matches the words found.
    pub fn match_count(&self) -> usize {
        self.query.matches().map_or(0, |found| found.hits.len())
    }

    /// The text search has not yet returned, even if the previous result list was closed.
    pub fn search_pending(&self) -> bool {
        matches!(self.query.state, SearchState::Pending { .. })
    }

    /// The result list shows, including a completed search with no matches.
    pub fn results_shown(&self) -> bool {
        self.results_open && !self.query.trim().is_empty() && !self.search_pending()
    }

    /// Even a sole entry or event can supply a link. Session prose has no row action.
    pub fn offers_results(&self) -> bool {
        let only_open = self.match_count() == 1
            && matches!(self.query.matches().and_then(|found| found.hits.get(0)),
                Some(Hit::Written(only)) if self.reading_written == Some(only)
                    && matches!(self.written[only].place, super::WrittenIn::Session(_)));
        self.index.is_some()
            && !self.query.trim().is_empty()
            && self.match_count() != 0
            && !only_open
            && !self.results_open
            && (self.current.is_some() || self.reading_written.is_some())
    }

    /// Once for a search or an explicit open, including a delayed answer.
    pub fn take_result_request(&mut self) -> bool {
        self.results_shown() && std::mem::take(&mut self.query.requested)
    }

    /// `Show N results`.
    pub fn open_results(&mut self) {
        self.results_open = true;
        self.query.requested = true;
        if let Some(row) = &mut self.selected {
            row.open = true;
        }
    }

    /// Accept only the query that owns the pending navigation. Until it has a
    /// match, Enter must leave the keyboard in the field.
    pub fn accept_search(&mut self) -> bool {
        if matches!(self.waiting_for, Some(super::WaitingFor::Search)) {
            self.waiting_for = Some(super::WaitingFor::AcceptSearch);
        }
        if self.search_pending() || self.waiting_for.is_some() {
            return false;
        }
        self.close_results();
        !self.results_shown()
    }

    /// A tile stays open on Escape. Cancel the request to take focus there too.
    pub fn cancel_accept(&mut self) -> bool {
        if matches!(self.waiting_for, Some(super::WaitingFor::AcceptSearch)) {
            self.waiting_for = Some(super::WaitingFor::Search);
            return true;
        }
        false
    }

    /// Enter in the field: the reader keeps the view.
    pub fn close_results(&mut self) {
        if self.match_count() == 0
            || self.highlight.is_none() && self.query.matches().is_some_and(|found| found.ambiguous)
        {
            return;
        }
        self.typed_shown = false;
        self.results_open = false;
        if let Some(row) = &mut self.selected {
            row.open = false;
        }
    }

    /// The rows the list shows now (five, or every match after `Show all`).
    pub fn result_rows(&self) -> Vec<ResultRow> {
        (0..self.result_count())
            .filter_map(|row| self.result_row(row))
            .collect()
    }

    /// How many rows the list shows now: the list builds only those in view (`result_row`).
    pub fn result_count(&self) -> usize {
        if self.index.is_none() {
            return 0;
        }
        rows_shown(self.match_count(), self.show_all)
    }

    /// One row of the list, by its place in it.
    pub fn result_row(&self, row: usize) -> Option<ResultRow> {
        if row >= self.result_count() {
            return None;
        }
        let found = self.query.matches()?;
        let index = &found.source.index;
        let hit = found.hits.get(row)?;
        let line = found.excerpt(row).map(|(words, _)| words);
        let terms = found.terms.clone();
        Some(match hit {
            Hit::Entry(position) => {
                let selected = self.reading_written.is_none() && Some(row) == self.highlight;
                let line = index
                    .shared_world_names
                    .get(&position)
                    .map(|(_, short)| short.clone())
                    .or(line);
                ResultRow {
                    title: index.name_of(&index.items[position]).to_owned(),
                    detail: {
                        // The line under the title holds the words that matched, so the first line
                        // drops the page's summary rather than say its words twice.
                        let item = &index.items[position];
                        let mut detail = index.result_detail(position);
                        if found.ambiguous && item.in_world() && !item.duplicate_identity {
                            detail = format!("{} · {detail}", item.entry.path);
                        }
                        let summary = item.summary();
                        match line
                            .is_some()
                            .then(|| detail.strip_suffix(summary))
                            .flatten()
                        {
                            Some(rest) if !summary.is_empty() => {
                                rest.trim_end_matches(" · ").to_owned()
                            }
                            _ => detail,
                        }
                    },
                    line,
                    terms,
                    selected,
                    to: Some(index.result_destination(position)),
                }
            }
            Hit::Heading(at, n) => {
                let note = &index.items[at];
                let title = note.searchable_headings().get(n)?.clone();
                let selected = self.reading_written.is_none() && Some(row) == self.highlight;
                ResultRow {
                    detail: if note.unique_heading(&title) {
                        format!("Heading in {}", note.entry.path)
                    } else {
                        format!("Section {} · {}", n + 1, note.entry.path)
                    },
                    to: note
                        .unique_heading(&title)
                        .then(|| index.object_at(at, Some(title.clone()))),
                    title,
                    line,
                    terms,
                    selected,
                }
            }
            Hit::Written(at) => ResultRow {
                title: found.source.written[at].title.clone(),
                detail: found.source.written[at].detail.clone(),
                line,
                terms,
                selected: self.reading_written == Some(at) && Some(row) == self.highlight,
                to: None,
            },
        })
    }

    /// The most rows the list shows before it scrolls.
    pub fn rows_listed() -> usize {
        RESULTS_LISTED
    }

    /// The DM asked to see the full list, even in a short tile.
    pub fn all_results(&self) -> bool {
        self.show_all
    }

    /// `Show all N` is there: more matches than rows.
    pub fn more_results(&self) -> bool {
        rows_shown(self.match_count(), self.show_all) < self.match_count()
    }

    /// `Show all N`.
    pub fn show_all_results(&mut self) {
        self.show_all = true;
        if let Some(row) = &mut self.selected {
            row.expanded = true;
        }
    }

    /// The row an arrow key or a press chose.
    pub fn highlighted(&self) -> Option<usize> {
        self.highlight
    }

    /// Keys and actions belong to the same list, including its expansion state.
    pub fn results(&self) -> Results {
        Results {
            made: self.query.matches().map_or(0, |found| found.made),
            count: self.result_count(),
        }
    }

    /// Row `row`'s match, as the list's keys know it.
    pub fn result_id(&self, row: usize) -> Option<String> {
        let hit = self.query.matches().and_then(|found| found.hits.get(row))?;
        (row < self.result_count()).then(|| format!("{hit:?}"))
    }

    /// A Timeline result keeps its event id across changes of order.
    pub fn result_event(&self, row: usize) -> Option<&str> {
        let found = self.query.matches()?;
        let Hit::Written(at) = found.hits.get(row)? else {
            return None;
        };
        match &found.source.written.get(at)?.place {
            super::WrittenIn::Event(id) => Some(id),
            super::WrittenIn::Session(_) => None,
        }
    }

    /// The entry row `row` hands on (a drag): its file, and a heading's file and heading
    /// (`ContentIndex::entry_file`). `None` for a note the DM wrote.
    pub fn result_file(&self, row: usize) -> Option<crate::lookup::EntryFile> {
        let file = self.row_file(row)?;
        if let Some(heading) = file.heading.as_deref() {
            let index = &self.query.matches()?.source.index;
            let at = index.entry_of(index.at_entry_file(&file).ok()?);
            if !index.items[at].unique_heading(heading) {
                return None;
            }
        }
        Some(file)
    }

    fn row_file(&self, row: usize) -> Option<crate::lookup::EntryFile> {
        let found = self.query.matches()?;
        let index = &found.source.index;
        match found.hits.get(row)? {
            Hit::Entry(position) if row < self.result_count() => index.entry_file(position),
            Hit::Heading(at, n) if row < self.result_count() => Some(crate::lookup::EntryFile {
                heading: Some(index.items[at].searchable_headings().get(n)?.clone()),
                ..index.entry_file(at)?
            }),
            _ => None,
        }
    }

    /// Back or Forward.
    pub fn go(&mut self, step: Step) {
        self.step(step);
    }

    /// The index is still being read: none is loaded, and no read of it failed.
    pub fn reading(&self) -> bool {
        self.index.is_none() && self.error.is_none()
    }

    /// Why the last read of the index failed. Retry reads it again.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// `Retry` beside a failed read: read the index again.
    pub fn retry_load(&mut self) {
        self.error = None;
        self.refresh();
    }

    /// The last create's or generate's error.
    pub fn create_error(&self) -> Option<&str> {
        if self.generated_on_screen() || !self.held.is_held() && self.query.create_error.is_none() {
            self.create_error.as_deref()
        } else {
            self.query.create_error.as_deref()
        }
    }

    /// World notes that cannot be read, and the first one's path.
    pub fn broken(&self) -> Option<(usize, String)> {
        let index = self.index.as_ref()?;
        let broken = &index.broken_world;
        broken.first().map(|first| (broken.len(), first.0.clone()))
    }

    /// `Show` beside the broken notes: World's repair opens.
    pub fn show_broken(&mut self) {
        if let Some((_, path)) = self.broken() {
            self.open_world_repair = Some(path);
        }
    }

    pub fn reader_target(&self) -> Option<ReaderTarget> {
        let result = match self.showing() {
            Showing::Written(at) => ResultAddress::Written(self.written.get(at)?.place.clone()),
            Showing::Entry(_) => ResultAddress::Entry(self.reading_file()?),
            _ => return None,
        };
        Some(ReaderTarget(self.campaign.as_ref().map(|c| c.id), result))
    }

    /// A delayed press can follow a reordered note but never another card.
    pub fn press_open(&mut self, shown: &ReaderTarget, source: Option<usize>) {
        if self.reader_target().as_ref() != Some(shown) {
            return;
        }
        match &shown.1 {
            ResultAddress::Written(place) => {
                let excerpt = source.and_then(|at| {
                    let text = self.written.get(self.reading_written?)?.text.clone();
                    Some(Excerpt { text, at })
                });
                self.open_written = Some((place.clone(), excerpt));
            }
            ResultAddress::Entry(file) => {
                self.open_in_library = self
                    .index
                    .as_ref()
                    .and_then(|index| self.open_target(index))
                    .map(|current| OpenEntry {
                        entry: current.entry.clone(),
                        file: file.clone(),
                        passage: self.passage_for(file.id),
                        find: self.automatic_match(current),
                    });
            }
        }
    }

    fn automatic_match(&self, item: &super::Item) -> Option<ReaderMatch> {
        if item.in_world() {
            return None;
        }
        let matches = self.query.matches()?;
        if item.entry.name.to_lowercase().contains(&matches.query) {
            return None;
        }
        let line = matches.excerpt(self.highlight?)?.0;
        let hit = crate::matching::first_found(&line, &matches.terms)?;
        Some(ReaderMatch {
            words: line[hit].to_owned(),
            occurrence: 0,
            options: Default::default(),
            source: None,
        })
    }

    /// The typed name, when no entry or note has it: `New NPC “…”` and `New location “…”`.
    /// The answer `refresh_matches` worked out for the words now; none before it did.
    pub fn new_name(&self) -> Option<String> {
        self.campaign.as_ref()?;
        let found = self.query.matches()?;
        (found.new_name && found.query == self.query.trim().to_lowercase())
            .then(|| typed_name(&self.query))
    }

    /// Emptying the field keeps the last result readable. It can go on Back's trail.
    pub fn offers_generate(&self) -> bool {
        self.campaign.is_some()
            && self.index.is_some()
            && self.query.trim().is_empty()
            && self.showing() != Showing::Choice
            && !self.held.is_held()
    }

    pub fn search_place(&self) -> Option<&world::SuggestedPlace> {
        self.query.place.as_ref()
    }

    pub fn set_search_place(&mut self, place: Option<world::SuggestedPlace>) {
        self.query.create_error = None;
        self.query.place = place;
    }

    /// The search words and place belong to this creation only.
    pub fn create_named(
        &mut self,
        kind: &world::WorldType,
        creations: &mut world::creation::Creations,
    ) {
        let (Some(campaign), Some(name)) = (self.campaign.clone(), self.new_name()) else {
            return;
        };
        let made = world::create_placed(
            &campaign,
            self.index.as_deref(),
            self.search_place(),
            &name,
            kind,
            "",
        );
        match made {
            Ok(made) => {
                let change = super::Changed::note(campaign.id, &made.relative);
                self.made(creations.record(&campaign, made, None), change);
            }
            Err(error) => self.query.create_error = Some(error),
        }
    }

    fn made(&mut self, id: Uuid, change: super::Changed) {
        self.create_error = None;
        self.query.clear();
        self.results_open = false;
        self.files_written(change);
        self.waiting_for = Some(super::WaitingFor::Id(id));
        self.reader.focus_new_text(id);
    }

    /// Generate a new NPC only while the slot is still free.
    pub fn generate(&mut self) {
        if !self.offers_generate() {
            return;
        }
        let (Some(index), Some(campaign)) = (&self.index, &self.campaign) else {
            return;
        };
        let tables = index.npc_tables();
        match crate::npc_generator::roll(&tables) {
            Ok(npc) => {
                let card = super::GeneratedCard {
                    campaign: campaign.id,
                    place: None,
                    npc,
                    sources: tables.sources,
                    problems: tables.problems,
                };
                self.held.hold(card);
                self.show_now(Landing::Card);
                self.create_error = None;
            }
            Err(error) => self.create_error = Some(error),
        }
    }

    /// The DM's own name for the held NPC, before Save.
    pub fn set_generated_name(&mut self, words: &str) {
        self.held.rename(words);
        if self
            .create_error
            .as_deref()
            .is_some_and(world::entry_name_error)
        {
            self.create_error = None;
        }
    }

    pub fn set_generated_attribute(&mut self, at: usize, words: &str) {
        self.held.edit_attribute(at, words);
    }

    /// A reroll cannot become a new card if a search finishes between draw and click.
    pub fn reroll_generated(&mut self, action: crate::npc_generator::Reroll) {
        if self.generated_on_screen()
            && let Some(index) = &self.index
        {
            self.create_error = self.held.reroll(action, index.npc_tables()).err();
            if self.create_error.is_none() {
                self.show_now(Landing::Card);
            }
        }
    }

    /// `Undo reroll` on the card.
    pub fn undo_reroll_generated(&mut self) {
        self.held.undo_reroll();
        self.create_error = None;
    }

    /// The card offers `Undo reroll`.
    pub fn can_undo_reroll(&self) -> bool {
        self.generated_on_screen() && self.held.can_undo_reroll()
    }

    /// The held NPC.
    pub fn generated(&self) -> Option<&crate::npc_generator::Generated> {
        self.held.get()
    }

    /// The held NPC's card is the view.
    pub fn generated_on_screen(&self) -> bool {
        self.showing() == Showing::Generated
    }

    /// The tables the generator rolled from, and those it could not use.
    pub fn generator_facts(&self) -> (&[String], &[crate::npc_generator::TableProblem]) {
        match self.held.card() {
            Some(card) => (&card.sources, &card.problems),
            None => (&[], &[]),
        }
    }

    pub fn generated_place(&self) -> Option<&world::SuggestedPlace> {
        self.held.card()?.place.as_deref()
    }

    pub fn set_generated_place(&mut self, place: Option<world::SuggestedPlace>) {
        if self.generated_on_screen() {
            self.create_error = None;
            self.held.set_place(place);
        }
    }

    /// `Save` on the card.
    pub fn save_generated(&mut self, creations: &mut world::creation::Creations) {
        let (Some(campaign), Some(npc)) = (self.campaign.clone(), self.held.get()) else {
            return;
        };
        let made = world::create_placed(
            &campaign,
            self.index.as_deref(),
            self.generated_place(),
            &npc.name,
            &world::WorldType::NPC,
            &npc.details(),
        );
        let result = made.map(|made| {
            let card = self.held.end(super::HeldEnd::Saved);
            let change = super::Changed::note(campaign.id, &made.relative);
            let id = creations.record(
                &campaign,
                made,
                card.map(world::creation::SavedCard::Lookup),
            );
            (id, change)
        });
        match result {
            Ok((id, change)) => self.made(id, change),
            Err(error) => self.create_error = Some(error),
        }
    }

    /// Undo may come from World, or after the DM has opened another note or card.
    pub fn creation_undone(&mut self, id: Uuid, card: Option<super::GeneratedCard>) {
        let open = self.current_id() == Some(id);
        if open {
            self.current = None;
        }
        if let Some(card) = card {
            self.held.hold(card);
            self.generated_shown = open;
        }
        self.refresh();
    }

    /// `Discard` on the card. Its Undo brings the NPC back (`undo_discard_generated`).
    pub fn discard_generated(&mut self) {
        self.held.end(super::HeldEnd::Discarded);
        self.create_error = None;
    }

    /// The name of the NPC that Discard let go, while its `Undo discard` stands.
    pub fn discarded_name(&self) -> Option<&str> {
        self.held.discarded().map(|npc| npc.name.as_str())
    }

    /// `Undo discard of <name>`: the NPC is held again, whole, and its card is the view.
    pub fn undo_discard_generated(&mut self) {
        if self.held.undo_discard() {
            self.show_now(Landing::Card);
            self.create_error = None;
        }
    }

    /// `Use your own names`: the NPC moves to the World page.
    pub fn generated_to_world(&mut self) {
        self.open_world_names = self.held.is_held();
        self.create_error = None;
    }

    /// The row `<name> ✎ Unsaved NPC · Show`: its card comes back.
    pub fn show_card(&mut self) {
        self.show_now(Landing::Card);
    }

    /// A found note, by its index.
    pub fn written_at(&self, at: usize) -> Option<&super::Written> {
        self.written.get(at)
    }

    /// The revision of the found notes: a new one for each reading of them.
    pub fn written_revision(&self) -> crate::design::memo::Revision {
        self.written.revision()
    }

    /// The campaign Lookup reads.
    pub fn campaign(&self) -> Option<&crate::persistence::Campaign> {
        self.campaign.as_ref()
    }

    /// A link in an entry: another entry opens, or a search for a missing one.
    pub fn follow_nav(&mut self, nav: world::Nav) {
        self.follow(nav);
    }
}

/// The search field's placeholder for the panel's width.
pub fn search_hint(width: f32) -> &'static str {
    if width < crate::design::XXL * 10.0 {
        "Search…"
    } else {
        "Search entries and notes…"
    }
}
