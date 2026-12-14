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
    /// An arrow key made it the highlighted row: the keyboard is on it.
    pub active: bool,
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
            && self
                .matches
                .as_ref()
                .is_none_or(|found| found.query != query)
        {
            if !query.is_empty()
                && index.items.len() + self.written.len() > crate::body_search::INLINE_LIMIT
                && let Some(ctx) = &self.search_context
            {
                if self.query.pending.is_none() {
                    self.matches = None;
                    let words = query.clone();
                    let written = self.written.clone();
                    self.query.pending = Some(search_words::Pending {
                        generation: index.generation(),
                        answer: ctx.background(move || written.find(&index, &words)),
                        open_best: false,
                    });
                }
            } else {
                self.keep_matches(query.clone(), self.written.find(&index, &query));
            }
        }
        query
    }

    /// Pending hits are positions in one reading of both the index and
    /// the written notes. Preserve the user's choice when either changes.
    pub(super) fn restart_search(&mut self) {
        let Some(previous) = self.query.pending.take() else {
            return;
        };
        self.refresh_matches();
        if let Some(job) = &mut self.query.pending {
            job.open_best = previous.open_best;
        } else if previous.open_best && self.matches.is_some() {
            self.open_best();
        }
    }

    pub(super) fn finish_search(&mut self) {
        let Some(job) = &self.query.pending else {
            return;
        };
        if self
            .index
            .as_ref()
            .is_none_or(|index| index.generation() != job.generation)
        {
            self.restart_search();
            return;
        }
        let answer = match job.answer.try_recv() {
            Ok(hits) => hits,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => (Vec::new(), false),
        };
        let open_best = job.open_best;
        self.query.pending = None;
        self.keep_matches(self.query.trim().to_lowercase(), answer);
        if open_best {
            self.open_best();
        }
    }

    fn keep_matches(&mut self, query: String, (hits, new_name): (Vec<Hit>, bool)) {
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
                    hits.iter().position(|hit| *hit == Hit::Written(at))
                }
                ResultAddress::Entry(file) => {
                    let index = self.index.as_ref()?;
                    let at = file.position_in(index)?;
                    if self.reading_written.is_some() || self.current != Some(index.entry_of(at)) {
                        return None;
                    }
                    hits.iter().position(|hit| match *hit {
                        Hit::Entry(pos) => {
                            pos == at
                                && (file.heading.is_none() || index.target_of(at).1 == file.heading)
                        }
                        Hit::Heading(pos, n) => {
                            pos == at && index.items[at].headings.get(n) == file.heading.as_ref()
                        }
                        Hit::Written(_) => false,
                    })
                }
            }
        });
        self.show_all = selected.is_some_and(|row| row.expanded)
            || self
                .highlight
                .is_some_and(|row| row >= rows_shown(hits.len(), false));
        self.matches = Some(Matches {
            made: super::next_made(),
            query: query.clone(),
            terms: crate::matching::search_terms(&query, false),
            hits,
            lines: Default::default(),
            new_name,
        });
        self.arrowed = false;
    }

    /// Save the address only once, when the DM or a new search opens a row.
    pub(super) fn remember_result(&mut self, row: usize) {
        let Some(hit) = self.hits().get(row) else {
            return;
        };
        let Some(result) = (match hit {
            Hit::Written(at) => self
                .written
                .get(*at)
                .map(|note| ResultAddress::Written(note.place.clone())),
            _ => self.result_file(row).map(ResultAddress::Entry),
        }) else {
            return;
        };
        self.highlight = Some(row);
        self.selected = Some(Selection {
            query: self.query.as_str().to_owned(),
            result,
            expanded: self.show_all,
            open: self.results_open,
        });
    }

    fn hits(&self) -> &[Hit] {
        self.matches.as_ref().map_or(&[], |found| &found.hits)
    }

    /// How many matches the words found.
    pub fn match_count(&self) -> usize {
        self.hits().len()
    }

    /// The text search has not yet returned, even if the previous result list was closed.
    pub fn search_pending(&self) -> bool {
        self.query.pending.is_some()
    }

    /// The result list shows, including a completed search with no matches.
    pub fn results_shown(&self) -> bool {
        self.results_open && !self.query.trim().is_empty() && !self.search_pending()
    }

    /// Even a sole entry can be dragged or copied from its row. A written result
    /// already on screen has no further action on its row.
    pub fn offers_results(&self) -> bool {
        let only_open =
            matches!(self.hits(), [Hit::Written(only)] if self.reading_written == Some(*only));
        self.index.is_some()
            && !self.query.trim().is_empty()
            && !self.hits().is_empty()
            && !only_open
            && !self.results_open
            && (self.current.is_some() || self.reading_written.is_some())
    }

    /// `Show N results`.
    pub fn open_results(&mut self) {
        self.results_open = true;
        if let Some(row) = &mut self.selected {
            row.open = true;
        }
    }

    /// Enter in the field: the reader keeps the view.
    pub fn close_results(&mut self) {
        if self.hits().is_empty() {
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
        rows_shown(self.hits().len(), self.show_all)
    }

    /// One row of the list, by its place in it.
    pub fn result_row(&self, row: usize) -> Option<ResultRow> {
        let index = self.index.as_ref()?;
        if row >= self.result_count() {
            return None;
        }
        let found = self.matches.as_ref()?;
        let hit = *found.hits.get(row)?;
        let line = found
            .lines
            .borrow_mut()
            .entry(row)
            .or_insert_with(|| match hit {
                Hit::Entry(position) => index.match_line(position, &found.terms),
                Hit::Heading(..) => None,
                Hit::Written(at) => crate::matching::match_line(
                    self.written[at].visible_words().lines(),
                    &found.terms,
                ),
            })
            .clone();
        let terms = found.terms.clone();
        Some(match hit {
            Hit::Entry(position) => {
                let selected = self.reading_written.is_none() && Some(row) == self.highlight;
                ResultRow {
                    title: index.name_of(&index.items[position]).to_owned(),
                    detail: {
                        // The line under the title holds the words that matched, so the first line
                        // drops the page's summary rather than say its words twice.
                        let detail = index.result_detail(position);
                        let summary = index.items[position].summary();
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
                    active: selected && self.arrowed,
                }
            }
            Hit::Heading(at, n) => {
                let note = &index.items[at];
                let title = note.headings.get(n)?.clone();
                let selected = self.reading_written.is_none() && Some(row) == self.highlight;
                ResultRow {
                    detail: format!("Heading in {}", note.entry.path),
                    to: Some(index.object_at(at, Some(title.clone()))),
                    title,
                    line,
                    terms,
                    selected,
                    active: selected && self.arrowed,
                }
            }
            Hit::Written(at) => ResultRow {
                title: self.written[at].title.clone(),
                detail: self.written[at].detail.clone(),
                line,
                terms,
                selected: self.reading_written == Some(at) && Some(row) == self.highlight,
                to: None,
                active: false,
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
        rows_shown(self.hits().len(), self.show_all) < self.hits().len()
    }

    /// `Show all N`.
    pub fn show_all_results(&mut self) {
        self.show_all = true;
        if let Some(row) = &mut self.selected {
            row.expanded = true;
        }
    }

    /// A press on a result row (`keep_open`: the field has the keyboard, as after an arrow key).
    pub fn choose_result(&mut self, row: usize, keep_open: bool) {
        let Some(hit) = self.hits().get(row).copied() else {
            return;
        };
        let Some(index) = self.index.clone() else {
            return;
        };
        self.arrowed = false;
        // A result preview belongs to the search. Only leaving that search
        // puts its last result on Back’s trail.
        self.preview_result(&index, hit);
        if !keep_open {
            self.close_results();
        }
        self.remember_result(row);
    }

    /// The row an arrow key or a press chose.
    pub fn highlighted(&self) -> Option<usize> {
        self.highlight
    }

    /// An arrow key reached row `row` (the result list's keys, `kit::Keys`): its match opens and
    /// the list stays open.
    pub fn arrow_to(&mut self, row: usize) {
        if row < self.result_count() {
            self.choose_result(row, true);
            self.arrowed = true;
        }
    }

    /// What the result list was made from: the matches (new words make new ones) and how many
    /// rows it shows. The list's keys keep their index while it is the same.
    pub fn results_made(&self) -> (u64, usize) {
        (
            self.matches.as_ref().map_or(0, |found| found.made),
            self.result_count(),
        )
    }

    /// Row `row`'s match, as the list's keys know it.
    pub fn result_id(&self, row: usize) -> Option<String> {
        let hit = self.hits().get(row)?;
        (row < self.result_count()).then(|| format!("{hit:?}"))
    }

    /// The entry row `row` hands on (a drag): its file, and a heading's file and heading
    /// (`ContentIndex::entry_file`). `None` for a note the DM wrote.
    pub fn result_file(&self, row: usize) -> Option<crate::lookup::EntryFile> {
        let index = self.index.as_ref()?;
        match self.hits().get(row)? {
            Hit::Entry(position) if row < self.result_count() => index.entry_file(*position),
            Hit::Heading(at, n) if row < self.result_count() => Some(crate::lookup::EntryFile {
                heading: Some(index.items[*at].headings.get(*n)?.clone()),
                ..index.entry_file(*at)?
            }),
            _ => None,
        }
    }

    /// Back is there.
    pub fn can_go_back(&self) -> bool {
        self.trail.peek(Step::Back).is_some()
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
        self.create_error.as_deref()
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

    /// The open action: the page beside Lookup shows the entry.
    pub fn press_open(&mut self) {
        if let Some(entry) = self
            .index
            .as_ref()
            .and_then(|index| self.open_target(index))
            .map(|current| current.entry.clone())
        {
            self.open_in_library = Some(entry);
        }
    }

    /// The typed name, when no entry or note has it: `New NPC “…”` and `New location “…”`.
    /// The answer `refresh_matches` worked out for the words now; none before it did.
    pub fn new_name(&self) -> Option<String> {
        self.campaign.as_ref()?;
        let found = self.matches.as_ref()?;
        (found.new_name && found.query == self.query.trim().to_lowercase())
            .then(|| typed_name(&self.query))
    }

    /// `Generate NPC` is offered: nothing typed, open or held.
    pub fn offers_generate(&self) -> bool {
        self.campaign.is_some()
            && self.index.is_some()
            && self.query.trim().is_empty()
            && self.current.is_none()
            && !self.held.is_held()
    }

    /// `New NPC “…”` (`kind` `npc`) or `New location “…”` (`location`).
    pub fn create_named(
        &mut self,
        kind: &world::WorldType,
        creations: &mut world::creation::Creations,
    ) {
        let (Some(campaign), Some(name)) = (self.campaign.clone(), self.new_name()) else {
            return;
        };
        let made = world::create_placed(&campaign, self.index.as_deref(), None, &name, kind, "");
        self.made(made.map(|made| creations.record(&campaign, made, None)));
    }

    fn made(&mut self, made: Result<Uuid, String>) {
        match made {
            Ok(id) => {
                self.create_error = None;
                self.query.clear();
                self.results_open = false;
                self.refresh();
                self.waiting_for = Some(super::WaitingFor::Id(id));
                self.reader.focus_new_text(id);
            }
            Err(error) => self.create_error = Some(error),
        }
    }

    /// `Generate NPC`, or `Again` on its card: a new NPC from the campaign's tables.
    pub fn generate(&mut self) {
        let Some(index) = self.index.clone() else {
            return;
        };
        let tables = index.npc_tables();
        match crate::npc_generator::roll(&tables) {
            Ok(npc) => {
                // On the card, a new roll is `Reroll all`, with its Undo.
                if self.generated_on_screen() {
                    self.held.reroll_all(npc);
                } else {
                    self.held.hold(npc);
                }
                self.show_now(Landing::Card);
                self.create_error = None;
            }
            Err(error) => self.create_error = Some(error),
        }
        self.generator_sources = tables.sources;
        self.generator_problems = tables.problems;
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

    /// One part of the held NPC rolled again from the campaign's tables; the others stay.
    pub fn reroll_generated(&mut self, part: crate::npc_generator::Part) {
        let Some(index) = self.index.clone() else {
            return;
        };
        let tables = index.npc_tables();
        match self.held.reroll(part, &tables) {
            Ok(()) => self.create_error = None,
            Err(error) => self.create_error = Some(error),
        }
        self.generator_sources = tables.sources;
        self.generator_problems = tables.problems;
    }

    /// `Undo reroll all` on the card.
    pub fn undo_reroll_generated(&mut self) {
        self.held.undo_reroll();
        self.create_error = None;
    }

    /// The card offers `Undo reroll all`.
    pub fn can_undo_reroll(&self) -> bool {
        self.generated_on_screen() && self.held.can_undo_reroll()
    }

    /// The held NPC.
    pub fn generated(&self) -> Option<&crate::npc_generator::Generated> {
        self.held.get()
    }

    /// The held NPC's card is the view.
    pub fn generated_on_screen(&self) -> bool {
        self.held.is_held() && self.generated_shown
    }

    /// The tables the generator rolled from, and those it could not use.
    pub fn generator_facts(&self) -> (&[String], &[crate::npc_generator::TableProblem]) {
        (&self.generator_sources, &self.generator_problems)
    }

    /// `Save` on the card.
    pub fn save_generated(&mut self, creations: &mut world::creation::Creations) {
        let (Some(campaign), Some(npc)) = (self.campaign.clone(), self.held.get()) else {
            return;
        };
        let made = world::create_placed(
            &campaign,
            self.index.as_deref(),
            None,
            &npc.name,
            &world::WorldType::NPC,
            &npc.details(),
        );
        let result = made.map(|made| {
            let card = self.take_card(campaign.id, super::HeldEnd::Saved);
            creations.record(
                &campaign,
                made,
                card.map(world::creation::SavedCard::Lookup),
            )
        });
        self.made(result);
    }

    /// Undo may come from World, or after the DM has opened another note or card.
    pub fn creation_undone(&mut self, id: Uuid, card: Option<super::GeneratedCard>) {
        let open = self.current_id() == Some(id);
        if open {
            self.current = None;
        }
        if let Some(card) = card.filter(|_| !self.held.is_held() && self.discarded_name().is_none())
        {
            self.held.hold(card.npc);
            self.generator_problems = card.problems;
            self.generator_sources = card.sources;
            self.generated_shown = open;
        }
        self.refresh();
    }

    /// `Discard` on the card. Its Undo brings the NPC back (`undo_discard_generated`).
    pub fn discard_generated(&mut self) {
        self.held
            .discard(self.campaign.as_ref().map(|campaign| campaign.id));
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
        let Some(campaign) = self.campaign.clone() else {
            return;
        };
        self.open_world_names = self.take_card(campaign.id, super::HeldEnd::ToWorld);
        self.create_error = None;
    }

    fn take_card(&mut self, campaign: Uuid, end: super::HeldEnd) -> Option<super::GeneratedCard> {
        self.held.end(end).map(|npc| super::GeneratedCard {
            campaign,
            npc,
            problems: std::mem::take(&mut self.generator_problems),
            sources: std::mem::take(&mut self.generator_sources),
        })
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

    /// The found note's own action: it opens where it lives.
    pub fn open_written_place(&mut self, at: usize) {
        if let Some(written) = self.written.get(at) {
            self.open_written = Some(written.place.clone());
        }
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
