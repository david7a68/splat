//! What the Timeline page shows: its filters, its rows and the open event.
use super::{Book, Check, Event, FightStatus, Kind, Moment, checks, choices, day_number};
use crate::design::{
    self, Color, Status, colors, icons,
    memo::{Kept, Revision, kept},
};
use crate::saved_runs::SavedRuns;
use crate::state_context::StateContext;
use splat_content::matching::{LiteralIndex, shelf::has_words};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::{collections::HashSet, ops::Range, path::Path, sync::Arc};
use uuid::Uuid;

pub use super::{SessionLink, choices::Session};

/// The kinds that a filter shows. The first shows all.
pub const FILTERS: [(&str, &[Kind]); 6] = [
    ("All", &Kind::ALL),
    ("Days", &[Kind::Day]),
    ("Fights", &[Kind::Encounter]),
    ("Rests", &[Kind::ShortRest, Kind::LongRest]),
    ("Travel", &[Kind::Travel]),
    ("Major events", &[Kind::Event]),
];

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Filters {
    pub kind: usize,
    pub search: String,
    pub session: Option<Session>,
}

impl Filters {
    pub fn all(&self) -> bool {
        self.kind == 0 && self.search.trim().is_empty() && self.session.is_none()
    }

    fn shows(&self, event: &Event) -> bool {
        #[cfg(test)]
        VISITS.set(VISITS.get() + 1);
        FILTERS[self.kind].1.contains(&event.kind)
            && self.session.is_none_or(|session| event.is_in(session.id()))
    }
}

/// What the DM looks for: each part is somewhere in the event, in any order.
#[derive(Default)]
struct Search {
    day: Option<u64>,
    parts: Vec<String>,
}

impl Search {
    fn read(typed: &str) -> Self {
        let typed = typed.trim().to_lowercase();
        let mut search = Self::default();
        let mut words = typed.split_whitespace().peekable();
        while let Some(word) = words.next() {
            let number = words.peek().and_then(|next| next.parse::<u64>().ok());
            match (word, number) {
                ("day", Some(day)) if search.day.is_none() => search.day = Some(day),
                ("session", Some(number)) => search.parts.push(format!("session {number}")),
                _ => {
                    search.parts.push(word.to_owned());
                    continue;
                }
            }
            words.next();
        }
        search
    }

    fn candidates(&self, index: &LiteralIndex) -> Vec<usize> {
        let date = self.day.map(day_key);
        index.holding_all(date.iter().chain(&self.parts).map(String::as_str))
    }

    fn finds(&self, text: &str) -> bool {
        self.parts.iter().all(|part| holds(text, part))
    }
}

/// `session 1` is not in `session 12`.
fn holds(text: &str, part: &str) -> bool {
    match part.contains(' ') {
        true => has_words(text, part),
        false => text.contains(part),
    }
}

/// A whole line in the literal index keeps Day 1 separate from Day 10 and Day 100.
fn day_key(day: u64) -> String {
    format!("\nday {day}\n")
}

/// The parts of a search that the words of an event can hold, the whole search first.
fn needles(search: &str) -> impl Iterator<Item = String> {
    let whole = search.trim().to_lowercase();
    std::iter::once(whole).chain(Search::read(search).parts)
}

#[cfg(test)]
thread_local! {
    static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

struct SearchRow<'a> {
    event: &'a Event,
    start: Option<Moment>,
    sessions: &'a choices::ChoiceList<Session>,
}

impl SearchRow<'_> {
    fn day(&self) -> u64 {
        day_number(self.start.map(Moment::minute))
    }

    /// A saved roll stays visible, even when its hour now lies outside a shorter journey.
    fn check_day(&self, check: &Check) -> Option<u64> {
        if !checks::shown(self.event) {
            return None;
        }
        let when = checks::moment(self.start, check.at?)?;
        Some(day_number(Some(when.minute())))
    }

    fn checks_on(&self, day: u64) -> impl Iterator<Item = (usize, &Check)> {
        self.event
            .checks
            .iter()
            .enumerate()
            .filter(move |(_, check)| self.check_day(check) == Some(day))
    }

    /// Index an event once, including all the dates on which a roll can be found.
    /// For a dated hit, only that day's rolls can supply words of the query.
    fn words(&self, day: Option<u64>, add: &mut dyn FnMut(&str)) {
        #[cfg(test)]
        READS.set(READS.get() + 1);
        let mut add = |text: &str| add(&text.to_lowercase());
        let event = self.event;
        let start = self.day();
        add(&event.label(start));
        for text in [&event.place, &event.notes, &event.result] {
            add(text);
        }
        add(event.kind.word());
        if start > 0 {
            add(&day_key(start));
        }
        for check in &event.checks {
            let date = self.check_day(check);
            if day.is_some() && day != date {
                continue;
            }
            add(&check.words);
            if let Some(day) = date.filter(|&day| day != start) {
                add(&day_key(day));
            }
        }
        for session in event.sessions().flatten() {
            if let Some(session) = self.sessions.get(&Session::Named(session)) {
                add(short_session(&session.words));
            }
        }
    }

    fn matches(&self, search: &Search, indexed: Option<&str>) -> bool {
        // A date written in the notes alone does not put the event on that day.
        if let Some(day) = search.day
            && (day == 0 || (day != self.day() && self.checks_on(day).next().is_none()))
        {
            return false;
        }
        if search.parts.is_empty() {
            return true;
        }
        if let Some(text) = indexed
            && (search.day.is_none() || self.event.checks.is_empty())
        {
            return search.finds(text);
        }
        let mut text = String::new();
        self.words(search.day, &mut |words| {
            text.push_str(words);
            text.push('\n');
        });
        search.finds(&text)
    }
}

/// How far a copy of the events' words has followed the book.
type Seen = (Revision, usize);

#[derive(Default)]
pub struct PlanNames {
    pub revision: Option<Revision>,
    pub targets: Arc<splat_session_records::encounters::PlanNames>,
    pub saved_runs: SavedRuns,
    pub saved_runs_revision: Option<Revision>,
}

/// The part of an open event to bring into view.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DetailReveal {
    Length,
    Checks,
    Notes(usize),
    Check(usize),
}

fn passages(event: &Event) -> impl Iterator<Item = (DetailReveal, &str)> {
    let checks = event.checks.iter().enumerate();
    std::iter::once((DetailReveal::Notes(0), event.notes.as_str()))
        .chain(checks.map(|(at, check)| (DetailReveal::Check(at), check.words.as_str())))
}

// More than a full-width row of narrow letters at 4K. Leave the visible end to the row,
// without shaping an entire note that the DM wrote on one line.
const PREVIEW_CHARS: usize = 1_024;

/// A search row can cut either end of the line. Keep the day and the match in view.
pub struct Passage {
    pub day: Option<u64>,
    pub words: String,
    pub found: Range<usize>,
}

impl Passage {
    fn new(words: &str, hit: Range<usize>) -> Self {
        let before = &words[..hit.start];
        let mut line = match before.char_indices().rev().nth(PREVIEW_CHARS) {
            Some((at, letter)) => format!("…{}", &before[at + letter.len_utf8()..]),
            None => before.to_owned(),
        };
        let start = line.len();
        line += &crate::matching::cut_from(&words[hit.start..], 0, 0, PREVIEW_CHARS);
        let end = line.floor_char_boundary(start + hit.len());
        Self {
            day: None,
            words: line,
            found: start..end,
        }
    }
}

fn excerpt(body: &str, needle: &str) -> Option<(Range<usize>, Passage)> {
    crate::sessions::folder_read::excerpt_with(body, needle, Passage::new)
}

/// The first line of the notes or the checks that holds the search, else one of its parts.
fn matching_passage(event: &Event, search: &str) -> Option<(DetailReveal, Passage)> {
    let mut needles = needles(search).filter(|needle| !needle.is_empty());
    needles.find_map(|needle| {
        passages(event).find_map(|(field, text)| {
            let (hit, line) = excerpt(text, &needle)?;
            let field = match field {
                DetailReveal::Notes(_) => DetailReveal::Notes(hit.start),
                other => other,
            };
            Some((field, line))
        })
    })
}

pub fn written_text(event: &Event) -> String {
    written(event, None).0
}

/// Map a line in Lookup back to its field as we put the fields together. The
/// place and result are already visible at the top of the event.
fn written(event: &Event, line: Option<usize>) -> (String, Option<DetailReveal>) {
    let short = [event.place.as_str(), event.result.as_str()].map(|text| (None, text));
    let fields = passages(event).map(|(field, text)| (Some(field), text));
    let mut words = String::new();
    let mut target = None;
    for (field, text) in short.into_iter().chain(fields) {
        if text.trim().is_empty() {
            continue;
        }
        if !words.is_empty() {
            words.push_str("\n\n");
        }
        let start = words.len();
        words.push_str(text);
        if let Some(at) = line.filter(|at| (start..words.len()).contains(at)) {
            target = match field {
                Some(DetailReveal::Notes(_)) => Some(DetailReveal::Notes(at - start)),
                other => other,
            };
        }
    }
    (words, target)
}

/// The places of the events that the filters show, after what they were made from: the events, the
/// list of the sessions' names and the filters.
type Rows = (Seen, Option<u64>, Filters, Arc<Vec<usize>>);

enum Index {
    Building(Receiver<LiteralIndex>),
    Ready(LiteralIndex),
}

#[derive(Default)]
pub struct TimelinePage {
    pub filters: Filters,
    /// An edit of words keeps the list, so a row does not go away while the DM types.
    rows: Option<Rows>,
    /// The events that the DM added or opened from another page, while these filters stay: the
    /// list shows them too.
    also: (Filters, HashSet<String>),
    /// Made from the events and from this list of the sessions' names.
    words: Option<(Seen, Option<u64>, Index)>,
    pub selected: Option<String>,
    pub focus_title: bool,
    opened: bool,
    pub narrow: bool,
    campaign: Option<Uuid>,
    place_help: Kept<(u64, String), PlaceHelp>,
    pub tables: Option<Arc<splat_campaign::loot::Sources>>,
    pub plan_names: PlanNames,
    pub reveal_detail: Option<(String, DetailReveal)>,
    pub session_choices: choices::ChoiceList<Session>,
    pub session_choices_of: Option<u64>,
    pub event_choices: choices::ChoiceList<String>,
    pub event_choices_of: Option<(Seen, u64)>,
    pub outside_filters: HashSet<usize>,
}

#[derive(Clone)]
pub enum PlaceHelp {
    None,
    Exact(Uuid, String),
    Close(Vec<String>),
}

impl TimelinePage {
    pub fn follow_campaign(&mut self, campaign: Uuid) -> bool {
        let changed = self.campaign.is_some_and(|old| old != campaign);
        if changed {
            *self = Self::default();
        }
        self.campaign = Some(campaign);
        changed
    }

    /// The names that the pickers list. `listing`: the count of changes of the session list.
    pub fn follow_choices<'a>(
        &mut self,
        listing: u64,
        notes: impl FnOnce() -> Vec<(Uuid, &'a Path, String)>,
        book: &Book,
        ctx: &StateContext,
    ) {
        if self.session_choices_of != Some(listing) {
            self.session_choices = choices::sessions(notes());
            self.session_choices_of = Some(listing);
        }
        let (shape, edited) = (book.shape_revision(), book.words_edited());
        match self.event_choices_of {
            Some(((of, seen), old)) if of == shape && old == listing => {
                for at in book.edited_since(seen) {
                    let (event, day) = (&book.events()[at], book.shape().days[at]);
                    let label = choices::event_label(event, day, &self.session_choices);
                    self.event_choices.set_words(&event.id, label);
                }
            }
            _ => self.event_choices = choices::events(book, &self.session_choices),
        }
        self.event_choices_of = Some(((shape, edited.len()), listing));
        self.prepare_search(book, ctx);
    }

    /// Start with the same snapshot as the event picker, before the first key.
    /// A new query reads any later word edits from the book.
    fn prepare_search(&mut self, book: &Book, ctx: &StateContext) {
        let shape = book.shape_revision();
        let names = self.session_choices_of;
        if book.events().is_empty() {
            self.words = None;
            return;
        }
        if let Some(((of, _), listing, state)) = &mut self.words {
            // Keep one job in flight through a series of moves or clock changes.
            if let Index::Building(answer) = state {
                match answer.try_recv() {
                    Ok(index) => *state = Index::Ready(index),
                    Err(TryRecvError::Empty) => return,
                    Err(TryRecvError::Disconnected) => {}
                }
            }
            if *of == shape && *listing == names && matches!(state, Index::Ready(_)) {
                return;
            }
        }
        let seen = (shape, book.words_edited().len());
        let events = book.events().to_vec();
        let clock = book.shape();
        let sessions = self.session_choices.clone();
        let answer = ctx.background(move || {
            LiteralIndex::new(events.len(), |at, add| {
                SearchRow {
                    event: &events[at],
                    start: clock.times[at],
                    sessions: &sessions,
                }
                .words(None, add);
            })
        });
        self.words = Some((seen, names, Index::Building(answer)));
    }

    pub fn building_index(&self) -> bool {
        matches!(self.words, Some((_, _, Index::Building(_))))
    }

    fn searching(&self) -> bool {
        !self.filters.search.trim().is_empty() && self.building_index()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn wait_for_index(&mut self) {
        if let Some((_, _, Index::Building(answer))) = &mut self.words {
            crate::state_context::wait_for_answer(answer);
        }
    }

    fn exceptions(&mut self) -> &mut HashSet<String> {
        if self.also.0 != self.filters {
            self.also = (self.filters.clone(), Default::default());
        }
        &mut self.also.1
    }

    /// No answer yet is different from a search with no matches.
    pub fn view(&mut self, book: &Book) -> Option<Arc<Vec<usize>>> {
        let shape = book.shape_revision();
        let edited = book.words_edited().len();
        if let Some(((of, seen), names, filters, rows)) = &mut self.rows
            && *of == shape
            && *filters == self.filters
        {
            // A word edit can change the count, but never hides the row under the DM.
            let named = *names == self.session_choices_of;
            if named && *seen == edited || filters.search.trim().is_empty() {
                return Some(rows.clone());
            }
            let search = Search::read(&filters.search);
            for at in book.edited_since(*seen) {
                let event = &book.events()[at];
                if rows.binary_search(&at).is_err() || !filters.shows(event) {
                    continue;
                }
                let row = SearchRow {
                    event,
                    start: book.shape().times[at],
                    sessions: &self.session_choices,
                };
                if row.matches(&search, None) {
                    self.outside_filters.remove(&at);
                } else {
                    self.outside_filters.insert(at);
                }
            }
            *seen = edited;
            if named {
                return Some(rows.clone());
            }
            // A session has another name. The search runs again and keeps the rows that the DM edits.
            let edited = self.outside_filters.iter().map(|&at| &book.events()[at]);
            let edited: Vec<_> = edited.map(|event| event.id.clone()).collect();
            self.exceptions().extend(edited);
        }
        let events = book.events();
        let mut rows: Vec<usize> = if events.is_empty() || self.filters.search.trim().is_empty() {
            let shown = (0..events.len()).filter(|&at| self.filters.shows(&events[at]));
            shown.collect()
        } else {
            let clock = book.shape();
            let row = |at: usize| SearchRow {
                event: &events[at],
                start: clock.times[at],
                sessions: &self.session_choices,
            };
            let current = self
                .words
                .as_mut()
                .filter(|((of, _), names, _)| *of == shape && *names == self.session_choices_of);
            let Some(((_, seen), _, Index::Ready(words))) = current else {
                return None;
            };
            for at in book.edited_since(*seen) {
                words.replace(at, |add| row(at).words(None, add));
            }
            *seen = edited;
            let search = Search::read(&self.filters.search);
            let found = search.candidates(words);
            let shown = |&at: &usize| {
                self.filters.shows(&events[at]) && row(at).matches(&search, Some(words.text(at)))
            };
            found.into_iter().filter(shown).collect()
        };
        self.outside_filters = self
            .exceptions()
            .iter()
            .filter_map(|id| book.position(id))
            .filter(|at| rows.binary_search(at).is_err())
            .collect();
        if !self.outside_filters.is_empty() {
            rows.extend(&self.outside_filters);
            rows.sort_unstable();
        }
        let rows = Arc::new(rows);
        let names = self.session_choices_of;
        self.rows = Some(((shape, edited), names, self.filters.clone(), rows.clone()));
        Some(rows)
    }

    pub fn header_context(&mut self, book: &Book) -> String {
        let total = book.events().len();
        if total == 0 {
            return String::new();
        }
        let mut words = design::count(total, "event", "events");
        if !self.filters.all()
            && let Some(rows) = self.view(book)
        {
            words = format!("{} of {words}", rows.len());
            // In the header the count moves no field when a changed title starts or stops to match.
            if !self.outside_filters.is_empty() {
                words += &format!(" · {} outside filters", self.outside_filters.len());
            }
        }
        if let Some(now) = book.shape().now {
            words.push_str(&format!(" · Now: {}", now.words()));
        }
        words
    }

    /// The list preview and the form must point to the same roll, even when its words repeat.
    pub fn passage(&self, book: &Book, at: usize) -> Option<(DetailReveal, Passage)> {
        let event = &book.events()[at];
        let typed = self.filters.search.trim();
        if typed.is_empty() {
            return None;
        }
        if event.checks.is_empty() {
            return matching_passage(event, typed);
        }
        let search = Search::read(typed);
        let Some(day) = search.day else {
            return matching_passage(event, typed);
        };
        let row = SearchRow {
            event,
            start: book.shape().times[at],
            sessions: &self.session_choices,
        };
        // Several watches can fall on one day. Prefer the first with the most matching words.
        let mut best = None;
        for (at, check) in row.checks_on(day) {
            let words = check.words.to_lowercase();
            let hits = search
                .parts
                .iter()
                .filter(|part| holds(&words, part))
                .count();
            if best.is_none_or(|(count, _, _)| hits > count) {
                best = Some((hits, at, check));
            }
        }
        if best.is_none_or(|(count, _, _)| count == 0)
            && let Some((hit, line)) = search
                .parts
                .iter()
                .find_map(|part| excerpt(&event.notes, part))
        {
            return Some((DetailReveal::Notes(hit.start), line));
        }
        let (_, at, check) = best?;
        // The matching words may be hidden in a link target.
        let plain = crate::sessions::plain_links(&check.words);
        let words = plain.trim();
        let mut line = crate::matching::first_found(words, &search.parts)
            .filter(|hit| {
                // A Markdown link still has its destination in these words. The row hides it.
                !words.contains("](")
                    || !splat_content::content::written::Written::of_line(words)
                        .destinations
                        .values()
                        .any(|(to, _)| to.contains(&hit.start))
            })
            .map(|hit| Passage::new(words, hit))
            .or_else(|| {
                search
                    .parts
                    .iter()
                    .find_map(|part| Some(excerpt(&check.words, part)?.1))
            })
            .unwrap_or_else(|| Passage::new(words, 0..0));
        line.day = Some(day);
        Some((DetailReveal::Check(at), line))
    }

    pub fn open_match(&mut self, id: String, book: &Book) {
        let target = book.position(&id).and_then(|at| self.passage(book, at));
        self.reveal_detail = target.map(|(target, _)| (id.clone(), target));
        self.focus_title = false;
        self.selected = Some(id);
    }

    /// Keep new events and events opened from another page visible until the filters change.
    pub fn reveal(&mut self, id: &str, book: &mut Book) {
        book.reveal = book.position(id).map(|_| id.to_owned());
        self.selected.clone_from(&book.reveal);
        if book.reveal.is_some() {
            self.include(id);
        }
    }

    fn include(&mut self, id: &str) {
        if !self.filters.all() && self.exceptions().insert(id.to_owned()) {
            self.rows = None;
        }
    }

    /// An Undo can point at another row without replacing the open form.
    /// On the first visit only, start at the end if no act asked for a row.
    pub fn take_reveal(&mut self, book: &mut Book) -> Option<String> {
        if self.searching() {
            return None;
        }
        let first = !self.opened;
        self.opened |= !book.events().is_empty();
        let Some(id) = book.reveal.take() else {
            return book.events().last().filter(|_| first).map(|e| e.id.clone());
        };
        if book.position(&id).is_none() {
            if self.selected.as_ref() == Some(&id) {
                self.selected = None;
            }
            return None;
        }
        if self.selected.as_ref() != Some(&id) {
            self.include(&id);
            self.selected.get_or_insert_with(|| id.clone());
        }
        Some(id)
    }

    pub fn reveal_new(&mut self, id: &str, book: &mut Book) {
        self.reveal(id, book);
        self.focus_title = true;
    }

    /// Open an event at what Lookup found in it.
    pub fn open_written(
        &mut self,
        id: &str,
        book: &mut Book,
        query: &str,
        excerpt: Option<&crate::lookup::panel_view::Excerpt>,
    ) {
        self.reveal(id, book);
        let Some(at) = book.position(id) else {
            return;
        };
        let event = &book.events()[at];
        let mut line = None;
        if let Some(shown) = excerpt
            && let Some(before) = shown.text.get(..shown.at)
        {
            let start = before.rfind('\n').map_or(0, |end| end + 1);
            let (current, target) = written(event, Some(start));
            if current == shown.text.as_ref() {
                self.reveal_detail = target.map(|target| (id.to_owned(), target));
                return;
            }
            line = shown.text[start..].lines().next();
        }
        let lower = line.unwrap_or(query).trim().to_lowercase();
        let mut words = splat_content::matching::words(&lower).filter(|_| line.is_none());
        let target = matching_passage(event, &lower)
            .or_else(|| words.find_map(|word| matching_passage(event, word)));
        self.reveal_detail = target.map(|(target, _)| (id.to_owned(), target));
    }

    /// The World place that an event's words name, else the names that are close.
    pub fn place_help_of(
        &mut self,
        place: &str,
        index: Option<&crate::lookup::ContentIndex>,
    ) -> PlaceHelp {
        let place = place.trim();
        let Some(index) = index.filter(|_| !place.is_empty()) else {
            return PlaceHelp::None;
        };
        let key = (index.generation(), place.to_owned());
        let find = |_: &_| {
            let lower = place.to_lowercase();
            if let Some(entry) = index.place_named(&lower) {
                return PlaceHelp::Exact(entry.id, entry.name.clone());
            }
            let names = index.place_suggestions(&lower).take(5);
            PlaceHelp::Close(names.map(str::to_owned).collect())
        };
        kept(&mut self.place_help, key, find).clone()
    }

    pub fn act_on_checks(
        &mut self,
        book: &mut Book,
        notes: &mut crate::sessions::page::Sessions,
        id: &str,
        act: checks::Act,
    ) {
        let done = if let checks::Act::Plan(chosen) = &act {
            notes.plan_check(book, id, chosen, self.plan_names.files())
        } else {
            let sources = self.tables.clone();
            let tables = splat_campaign::loot::Tables::of(sources.as_deref());
            checks::apply(book, id, &act, tables).map(drop)
        };
        if !notes.travel().block.accepted(&act, done) {
            return;
        }
        if matches!(act, checks::Act::Choose(Some(_))) {
            self.reveal_detail = Some((id.to_owned(), DetailReveal::Checks));
        } else if act == checks::Act::Start {
            let empty = |at: &usize| book.events()[*at].duration.trim().is_empty();
            let empty = book.position(id).filter(empty);
            self.reveal_detail = empty.map(|_| (id.to_owned(), DetailReveal::Length));
        }
    }
}

pub fn long_rest_status(restores: bool) -> Status<'static> {
    let (icon, word, color) = match restores {
        true => (icons::OK, "Full starting HP", colors().document.saved),
        false => (icons::LONG_REST, "Starting HP unchanged", colors().muted),
    };
    Status { icon, word, color }
}

pub fn saving(book: &Book, id: &str) -> Status<'static> {
    let c = colors();
    let blocked = book.error.is_some() || book.conflict() || book.unreadable().is_some();
    let (icon, word, color) = match (book.event_marked(id), blocked) {
        (false, false) => (icons::OK, "Saved", c.document.clean),
        (true, false) => (icons::BUSY, "Saving", c.muted),
        (true, true) => (icons::WARN, "Unsaved", c.document.external),
        (false, true) => (icons::WARN, "Saving blocked", c.document.external),
    };
    Status { icon, word, color }
}

pub struct RowWords {
    pub title: String,
    pub detail: Vec<(String, Color)>,
    /// The state of a fight that is open now.
    pub open: Option<String>,
}

pub fn row_words(
    book: &Book,
    saved_runs: &SavedRuns,
    at: usize,
    session: Option<String>,
    context: bool,
) -> RowWords {
    let (event, shape) = (&book.events()[at], book.shape());
    let day = shape.days[at];
    let status = book.fight_status(event, saved_runs);
    let summary = status.summary();
    let open = matches!(status, FightStatus::Live(_)).then(|| summary.clone());
    let c = colors();
    let mut detail = Vec::new();
    let mut add = |words: String, tint| {
        if !words.trim().is_empty() {
            detail.push((words, tint));
        }
    };
    // The last fact is the first to go in a narrow list, so what is wrong comes first.
    add(
        super::time_warning(event).unwrap_or_default(),
        c.result.warning,
    );
    if let Some(written) = book.days_written.get(&event.id) {
        let words = format!("{} Written as Day {written}", icons::WARN);
        add(words, c.result.warning);
    }
    if context && event.kind != Kind::Day && day > 0 {
        add(format!("Day {day}"), c.muted);
    }
    add(event.duration.clone(), c.muted);
    if open.is_none() {
        add(summary, c.muted);
    }
    if context || event.sessions().nth(1).is_some() {
        add(session.unwrap_or_default(), c.muted);
    }
    let journey = event.within.as_ref();
    let journey = journey.and_then(|within| book.position(&within.journey));
    let on_road =
        journey.and_then(|journey| super::road_day(book.events(), &shape.starts, at, journey));
    add(on_road.unwrap_or_default(), c.muted);
    if event.kind == Kind::LongRest && event.session.is_some() && event.restores {
        let status = long_rest_status(true);
        add(format!("{} {}", status.icon, status.word), status.color);
    }
    RowWords {
        title: event.label(day),
        detail,
        open,
    }
}

/// `Session 3` of `Session 3: The gate`.
pub fn short_session(label: &str) -> &str {
    label.split(':').next().unwrap_or(label)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::Check;

    fn session(at: u128) -> Option<Uuid> {
        Some(Uuid::from_u128(at))
    }

    /// Day 1, a journey, a fight that went on in session 2, a rest, day 2 and a gate.
    fn story() -> Book {
        let mut book = Book::default();
        for (kind, title, place, notes, of) in [
            (Kind::Day, "", "", "", 1),
            (
                Kind::Travel,
                "",
                "Old road",
                "Rain.\nThe *Toll keeper* waits.",
                1,
            ),
            (Kind::Encounter, "Bridge", "", "", 1),
            (Kind::LongRest, "", "", "", 1),
            (Kind::Day, "Market day", "", "", 3),
            (Kind::Event, "Toll gate", "", "", 3),
        ] {
            let id = book.add(kind, session(of));
            book.edit_event(&id, |event| {
                event.title = title.into();
                event.place = place.into();
                event.notes = notes.into();
            });
        }
        let [road, fight] = [1, 2].map(|at| book.events()[at].id.clone());
        book.edit_event(&road, |event| {
            event.checks = vec![Check::new(0, "7 · [[Wolf Pack]] waits.".into())];
        });
        book.edit_event(&fight, |event| {
            event.record_play(session(2), 1);
        });
        book
    }

    fn follow<'a>(
        page: &mut TimelinePage,
        listing: u64,
        notes: impl FnOnce() -> Vec<(Uuid, &'a Path, String)>,
        book: &Book,
    ) {
        let ctx = StateContext::new();
        page.follow_choices(listing, notes, book, &ctx);
        page.wait_for_index();
        page.prepare_search(book, &ctx);
        assert!(!page.building_index());
    }

    #[test]
    fn only_the_current_timeline_and_session_names_can_answer_a_search() {
        let mut book = story();
        let mut page = TimelinePage::default();
        let ctx = StateContext::new();
        let notes = |label: &str| vec![(Uuid::from_u128(1), Path::new("One.md"), label.into())];
        page.follow_choices(1, || notes("Session 1"), &book, &ctx);
        page.filters.search = "hidden ford".into();
        assert!(page.searching());
        assert!(page.view(&book).is_none());
        assert_eq!(page.header_context(&book), "6 events · Now: Day 2");

        // The snapshot is already away. A text edit can change its answer.
        let id = book.events()[1].id.clone();
        book.edit_event(&id, |e| e.notes = "Hidden ford".into());
        page.wait_for_index();
        page.prepare_search(&book, &ctx);
        assert_eq!(*page.view(&book).unwrap(), [1]);

        // Leave an old result in the channel, then rename a session.
        page.filters.search = "session 7".into();
        page.follow_choices(2, || notes("Session 1"), &book, &ctx);
        page.wait_for_index();
        page.follow_choices(3, || notes("Session 7"), &book, &ctx);
        assert!(page.searching());
        follow(&mut page, 3, Vec::new, &book);
        assert_eq!(*page.view(&book).unwrap(), [0, 1, 2, 3]);

        // Inserting a row changes the positions. Keep any request to reveal it.
        let added = book.add(Kind::Event, None);
        page.reveal_new(&added, &mut book);
        page.follow_choices(3, Vec::new, &book, &ctx);
        assert_eq!(page.take_reveal(&mut book), None);
        assert!(page.searching());
        follow(&mut page, 3, Vec::new, &book);
        assert_eq!(page.take_reveal(&mut book), Some(added));
        assert_eq!(*page.view(&book).unwrap(), [0, 1, 2, 3, 6]);
    }

    #[test]
    fn a_search_reads_only_changed_events_after_indexing() {
        let mut book = story();
        let mut page = TimelinePage::default();
        let find =
            |page: &mut TimelinePage, book: &Book, words: &str, reads: usize, count: usize| {
                READS.set(0);
                page.filters.search = words.into();
                assert_eq!(page.view(book).unwrap().len(), count, "{words}");
                assert_eq!(READS.get(), reads, "{words}");
            };
        READS.set(0);
        follow(&mut page, 1, Vec::new, &book);
        assert_eq!(READS.get(), 0, "the window thread never builds the index");
        find(&mut page, &book, "d", 0, 6);
        for words in ["da", "day", "da"] {
            find(&mut page, &book, words, 0, 6);
        }
        find(&mut page, &book, "day 2", 0, 2);
        let id = book.events()[2].id.clone();
        book.edit_event(&id, |e| e.notes = "A lost turn".into());
        find(&mut page, &book, "lost", 1, 1);
        let fresh = story();
        follow(&mut page, 1, Vec::new, &fresh);
        find(&mut page, &fresh, "lost turn", 0, 0);
        find(&mut page, &fresh, "day", 0, 6);
    }

    #[test]
    fn a_day_search_visits_only_the_matching_positions() {
        use splat_content::matching::POSTINGS_READ;

        let mut book = Book::default();
        book.events_mut().extend((0..30_000).map(|at| {
            let kind = if at % 10 == 0 {
                Kind::Day
            } else {
                Kind::Travel
            };
            let mut event = Event::new(format!("e{at}"), kind, None);
            event.place = "Bridge".into();
            event
        }));
        let mut page = TimelinePage::default();
        follow(&mut page, 1, Vec::new, &book);
        page.filters.search = "bridge".into();
        assert_eq!(page.view(&book).unwrap().len(), 30_000);
        let costs = ["day 1", "day 10", "bridge day 100", "day 3001"].map(|query| {
            page.filters.search = query.into();
            READS.set(0);
            VISITS.set(0);
            POSTINGS_READ.set(0);
            let rows = page.view(&book).unwrap();
            let costs = (rows.len(), VISITS.get(), POSTINGS_READ.get());
            assert_eq!(READS.get(), 0, "{query}");
            assert!(Arc::ptr_eq(&rows, &page.view(&book).unwrap()));
            assert_eq!(VISITS.get(), costs.1, "a second frame");
            costs
        });
        assert_eq!(costs, [(10, 10, 10), (10, 10, 10), (10, 10, 10), (0, 0, 0)]);
    }

    #[test]
    fn a_check_keeps_its_clock_day_through_edits_moves_undo_and_restart() {
        let dir = tempfile::tempdir().unwrap();
        let open = || {
            let mut book = Book::default();
            book.open(Some(dir.path()));
            book
        };
        let mut book = open();
        let day = book.add(Kind::Day, None);
        let camp = book.add(Kind::Event, None);
        book.edit_event(&camp, |event| event.duration = "16 hours".into());
        let road = book.add(Kind::Travel, None);
        book.edit_event(&road, |event| {
            event.title = "Salt road".into();
            event.notes = "Expected arrival:\nDay 4\nCheck supplies.".into();
            event.duration = "3 days".into();
            event.checks = vec![
                Check::new(0, "A wolf.".into()),
                Check::new(8, "Nothing stirs by the well.".into()),
                Check::new(24, "The ford.".into()),
                Check::new(32, "Nothing stirs by the cave.".into()),
            ];
        });
        let mut page = TimelinePage::default();
        let mut find = |book: &Book, query: &str, expected: &[usize]| {
            follow(&mut page, 1, Vec::new, book);
            page.filters.search = query.into();
            assert_eq!(*page.view(book).unwrap(), expected, "{query}");
        };
        find(&book, "day 3 stirs", &[2]);
        find(&book, "day 2", &[2]);
        find(&book, "ford day 2 salt", &[2]);
        find(&book, "day 1 stirs", &[]);
        find(&book, "day 2 wolf", &[]);
        find(&book, "day 3 well", &[]);
        find(&book, "day 4", &[]);
        find(&book, "day 0", &[]);
        find(&book, "day 18446744073709551615", &[]);
        // A shorter length keeps the saved results under Outside this journey now.
        book.edit_event(&road, |event| event.duration = "6 hours".into());
        find(&book, "day 3 stirs", &[2]);
        book.save();
        let mut book = open();
        find(&book, "day 3 stirs", &[2]);
        let check = book.events()[2].checks[3].clone();
        checks::apply(
            &mut book,
            &road,
            &checks::Act::Clear(check),
            &Default::default(),
        )
        .unwrap();
        find(&book, "day 3 stirs", &[]);
        let undo = book.acts.of(&road).unwrap().id;
        book.edit_event(&camp, |event| event.title = "Camp".into());
        assert!(book.undo(undo));
        assert_eq!(book.events()[1].title, "Camp");
        find(&book, "day 3 stirs", &[2]);
        book.place(&road, Some(&day)).unwrap();
        find(&book, "day 3 stirs", &[]);
        find(&book, "cave day 2", &[1]);
        assert!(book.undo(book.acts.of(&road).unwrap().id));
        find(&book, "day 3 stirs", &[2]);
        book.edit_event(&camp, |event| event.duration = "a while".into());
        find(&book, "day 3 stirs", &[]);
        find(&book, "cave day 2", &[2]);
        book.edit_event(&road, |event| {
            event.checks[3] = Check::read("Check at dusk", "Cave".into()).unwrap();
        });
        find(&book, "cave day 2", &[]);
        find(&book, "cave day 1", &[]);
        find(&book, "cave", &[2]);
        book.place(&road, None).unwrap();
        find(&book, "wolf day 1", &[]);
        find(&book, "wolf", &[0]);
    }

    #[test]
    fn filters_find_events_and_keep_the_row_that_the_dm_edits() {
        let mut book = story();
        let mut page = TimelinePage::default();
        let named = |at| {
            let path = Path::new("Session.md");
            (
                Uuid::from_u128(at),
                path,
                format!("Session {at}: The Crossing"),
            )
        };
        follow(&mut page, 1, || [1, 2, 3].map(named).to_vec(), &book);
        for (kind, search, of, rows) in [
            (0, "", None, vec![0, 1, 2, 3, 4, 5]),
            (1, "", None, vec![0, 4]),
            (3, "", None, vec![3]),
            (0, "", Some(1), vec![0, 1, 2, 3]),
            (0, "", Some(2), vec![2]),
            (0, " TOLL ", None, vec![1, 5]),
            (0, "toll", Some(1), vec![1]),
            (0, "wolf pack", None, vec![1]),
            (0, "old road", None, vec![1]),
            (0, "long rest", None, vec![3]),
            (0, "day 2", None, vec![4, 5]),
            // Each word is somewhere in the event, and the session is that of the row.
            (0, "waits toll", None, vec![1]),
            (0, "day 1 road", None, vec![1]),
            (0, "road day 2", None, vec![]),
            (0, "session 1", None, vec![0, 1, 2, 3]),
            (0, "bridge session 2", None, vec![2]),
            (0, "session 12", None, vec![]),
            (0, "crossing", None, vec![]),
            (2, "toll", None, vec![]),
        ] {
            page.filters = Filters {
                kind,
                search: search.into(),
                session: of.map(|of| Session::Named(Uuid::from_u128(of))),
            };
            assert_eq!(*page.view(&book).unwrap(), rows, "{kind} {search} {of:?}");
        }
        let search = |page: &mut TimelinePage, words: &str| {
            page.filters = Filters {
                search: words.into(),
                ..Default::default()
            };
        };
        // An open search follows the number of a session.
        search(&mut page, "session 2");
        assert_eq!(*page.view(&book).unwrap(), [2]);
        let two = |label: &str| vec![(Uuid::from_u128(2), Path::new("Session.md"), label.into())];
        for (listing, label, rows) in [(2, "Session 7", vec![]), (3, "Session 2", vec![2])] {
            follow(&mut page, listing, || two(label), &book);
            assert_eq!(*page.view(&book).unwrap(), rows, "{label}");
        }
        // The row that the DM edits stays, also when its session gets another number.
        search(&mut page, "bridge session 2");
        assert_eq!(*page.view(&book).unwrap(), [2]);
        let bridge = book.events()[2].id.clone();
        book.edit_event(&bridge, |event| event.title = "Ford".into());
        assert_eq!(*page.view(&book).unwrap(), [2], "the DM types");
        for (listing, label) in [(4, "Session 7"), (5, "Session 2")] {
            follow(&mut page, listing, || two(label), &book);
            assert_eq!(*page.view(&book).unwrap(), [2], "the edited row in {label}");
        }
        book.edit_event(&bridge, |event| event.title = "Bridge".into());
        search(&mut page, "toll gate");
        assert_eq!(*page.view(&book).unwrap(), [5]);
        assert_eq!(page.header_context(&book), "1 of 6 events · Now: Day 2");
        assert_eq!(
            book.start_day_label(session(1)),
            "Start Day 2",
            "the earlier session"
        );
        let gate = book.events()[5].id.clone();
        book.edit_event(&gate, |event| event.title = "Ferry".into());
        assert_eq!(
            *page.view(&book).unwrap(),
            [5],
            "the open row stays while it changes"
        );
        search(&mut page, "ferry");
        assert_eq!(*page.view(&book).unwrap(), [5]);
        search(&mut page, "toll gate");
        assert!(page.view(&book).unwrap().is_empty());
        follow(&mut page, 0, Vec::new, &book);
        for title in ["Stone", "Water"] {
            book.edit_event(&gate, |event| event.title = title.into());
            search(&mut page, title);
            assert_eq!(*page.view(&book).unwrap(), [5], "found before the save");
            follow(&mut page, 0, Vec::new, &book);
            let label = page.event_choices.get(&gate).unwrap().words;
            assert!(label.starts_with(title), "{label}");
        }
        search(&mut page, "wolf");
        assert_eq!(*page.view(&book).unwrap(), [1]);
        page.reveal(&gate, &mut book);
        let added = book.add(Kind::Event, None);
        page.reveal_new(&added, &mut book);
        follow(&mut page, 0, Vec::new, &book);
        assert_eq!(page.filters.search, "wolf", "the DM's filters stay");
        assert_eq!(*page.view(&book).unwrap(), [1, 5, 6]);
        search(&mut page, "toll");
        assert_eq!(*page.view(&book).unwrap(), [1]);
        search(&mut page, "wolf");
        assert_eq!(*page.view(&book).unwrap(), [1]);
    }

    #[test]
    fn a_search_opens_the_event_at_the_words_it_found() {
        let mut book = story();
        let mut page = TimelinePage::default();
        let road = book.events()[1].id.clone();
        let reeds = "\nAsk [him](World/Reeds.md) and [[Reeds]].";
        book.edit_event(&road, |event| event.notes.push_str(reeds));
        let named = book.events()[1].notes.rfind("Reeds").unwrap();
        for (search, target) in [
            ("toll", Some(DetailReveal::Notes(11))),
            ("reeds", Some(DetailReveal::Notes(named))),
            ("wolf", Some(DetailReveal::Check(0))),
            ("road toll", Some(DetailReveal::Notes(11))),
            ("old road", None),
        ] {
            page.filters.search = search.into();
            page.open_match(road.clone(), &book);
            assert_eq!(page.selected.as_deref(), Some(road.as_str()));
            assert!(page.reveal_detail.take() == target.map(|target| (road.clone(), target)));
            page.open_written(&road, &mut book, search, None);
            assert!(page.reveal_detail.take() == target.map(|target| (road.clone(), target)));
        }
        let text: Arc<str> = written_text(&book.events()[1]).into();
        for (words, target) in [
            ("Old road", None),
            ("*Toll", Some(DetailReveal::Notes(6))),
            ("[[Wolf", Some(DetailReveal::Check(0))),
        ] {
            let at = text.find(words).unwrap();
            let text = text.clone();
            let shown = crate::lookup::panel_view::Excerpt { text, at };
            page.open_written(&road, &mut book, "", Some(&shown));
            let target = target.map(|target| (road.clone(), target));
            assert!(page.reveal_detail.take() == target, "{words}");
        }
        for at in [1, 3] {
            let shown = crate::lookup::panel_view::Excerpt {
                text: "é".into(),
                at,
            };
            page.open_written(&road, &mut book, "toll", Some(&shown));
            let expected = Some((road.clone(), DetailReveal::Notes(11)));
            assert!(
                page.reveal_detail.take() == expected,
                "invalid byte {at} uses the search"
            );
        }

        book.edit_event(&road, |event| {
            event
                .checks
                .push(Check::new(48, "Wolf Pack here too.".into()));
            event
                .checks
                .push(Check::new(56, "Wolf tracks at dusk.".into()));
            event.notes.push_str("\nWolf tracks.");
        });
        for (search, check) in [
            ("day 3", 1),
            ("day 3 wolf", 1),
            ("road day 3", 1),
            ("wolf day 3 dusk", 2),
        ] {
            page.filters.search = search.into();
            page.open_match(road.clone(), &book);
            let wanted = Some((road.clone(), DetailReveal::Check(check)));
            assert!(page.reveal_detail.take() == wanted, "{search}");
        }
        follow(&mut page, 1, Vec::new, &book);
        page.filters.search = "day 3 road".into();
        assert_eq!(*page.view(&book).unwrap(), [1]);
        for (place, outside) in [("Trail", true), ("Old road", false)] {
            book.edit_event(&road, |event| event.place = place.into());
            assert_eq!(*page.view(&book).unwrap(), [1]);
            assert_eq!(page.outside_filters.contains(&1), outside, "{place}");
        }

        book.edit_event(&road, |event| {
            event
                .notes
                .push_str("\nDay 1\nCheck the gate.\nDay 2\nCheck the gate.");
            event.checks.push(Check::new(72, "Check the gate.".into()));
        });
        let event = &book.events()[1];
        let second = event.notes.rfind("Check the gate.").unwrap();
        let text: Arc<str> = written_text(event).into();
        let mut gates = text.match_indices("gate.").skip(1);
        for target in [DetailReveal::Notes(second), DetailReveal::Check(3)] {
            let shown = crate::lookup::panel_view::Excerpt {
                text: text.clone(),
                at: gates.next().unwrap().0,
            };
            page.open_written(&road, &mut book, "", Some(&shown));
            assert!(
                page.reveal_detail.take() == Some((road.clone(), target)),
                "keep the chosen occurrence of the repeated line"
            );
        }
        book.edit_event(&road, |event| {
            event.checks.clear();
            event.notes = "A longer account.\nCheck the gate.".into();
        });
        let shown = crate::lookup::panel_view::Excerpt {
            at: text.rfind("gate.").unwrap(),
            text,
        };
        page.open_written(&road, &mut book, "", Some(&shown));
        let moved = DetailReveal::Notes("A longer account.\n".len());
        assert!(
            page.reveal_detail.take() == Some((road.clone(), moved)),
            "find the line again when the event changed"
        );
    }

    #[test]
    fn a_row_says_what_the_dm_needs_to_know_apart() {
        let mut book = story();
        let rest = book.events()[3].id.clone();
        book.set_restores(&rest, true, false);
        let road = book.events()[1].id.clone();
        book.edit_event(&road, |event| event.duration = "a while".into());
        let fight = book.events()[2].id.clone();
        book.edit_event(&fight, |event| event.result = "Round 2".into());
        let gate = book.events()[5].id.clone();
        book.days_written.insert(gate, 7);
        let words = |at, session: Option<&str>| {
            let row = row_words(
                &book,
                SavedRuns::none(),
                at,
                session.map(str::to_owned),
                true,
            );
            let detail = row.detail.into_iter().map(|(words, _)| words);
            (row.title, detail.collect::<Vec<_>>().join(" · "))
        };
        let (warn, ok) = (icons::WARN, icons::OK);
        let late = format!("{warn} Not counted in the day’s time · Day 1 · a while");
        for (at, session, title, detail) in [
            (0, None, "Day 1", ""),
            (1, None, "Travel", late.as_str()),
            (
                2,
                Some("Session 1"),
                "Bridge",
                "Day 1 · Round 2 · Session 1",
            ),
            (
                3,
                None,
                "Long rest",
                &format!("Day 1 · {ok} Full starting HP"),
            ),
            (4, None, "Day 2: Market day", ""),
            (
                5,
                None,
                "Toll gate",
                &format!("{warn} Written as Day 7 · Day 2"),
            ),
        ] {
            assert_eq!(words(at, session), (title.to_owned(), detail.to_owned()));
        }
    }
}
