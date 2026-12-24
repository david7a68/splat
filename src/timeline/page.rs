//! What the Timeline page shows: its filters, its rows and the open event.
use super::{Book, Event, FightStatus, Kind, checks, choices};
use crate::design::{self, Color, Status, colors, icons, memo::Revision};
use crate::saved_runs::SavedRuns;
use splat_content::matching::{LiteralIndex, shelf::has_words};
use std::{collections::HashSet, path::Path, sync::Arc};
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

    /// `session 1` is not in `session 12`.
    fn finds(&self, text: &str, day: u64) -> bool {
        self.day.is_none_or(|asked| asked > 0 && asked == day)
            && self.parts.iter().all(|part| match part.contains(' ') {
                true => has_words(text, part),
                false => text.contains(part),
            })
    }
}

/// The parts of a search that the words of an event can hold, the whole search first.
fn needles(search: &str) -> impl Iterator<Item = String> {
    let whole = search.trim().to_lowercase();
    std::iter::once(whole).chain(Search::read(search).parts)
}

#[cfg(test)]
thread_local! { static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) } }

/// The words that the search reads, in lower case.
fn searched(
    event: &Event,
    day: u64,
    sessions: &choices::ChoiceList<Session>,
    add: &mut dyn FnMut(&str),
) {
    #[cfg(test)]
    READS.set(READS.get() + 1);
    let mut add = |text: &str| add(&text.to_lowercase());
    add(&event.label(day));
    for text in [&event.place, &event.notes, &event.result] {
        add(text);
    }
    for check in &event.checks {
        add(&check.words);
    }
    add(event.kind.word());
    if day > 0 {
        add(&format!("Day {day}"));
    }
    for session in event.sessions().flatten() {
        if let Some(session) = sessions.get(&Session::Named(session)) {
            add(short_session(&session.words));
        }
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

/// The first line of the notes or the checks that holds the search, else one of its parts.
pub fn matching_passage(event: &Event, search: &str) -> Option<(DetailReveal, String)> {
    let mut needles = needles(search).filter(|needle| !needle.is_empty());
    needles.find_map(|needle| {
        passages(event).find_map(|(field, text)| {
            let (hit, line) = crate::sessions::folder_read::excerpt(text, &needle)?;
            let field = match field {
                DetailReveal::Notes(_) => DetailReveal::Notes(hit.start),
                other => other,
            };
            Some((field, line))
        })
    })
}

pub fn written_text(event: &Event) -> String {
    let short = [event.place.as_str(), event.result.as_str()].into_iter();
    let texts = short.chain(passages(event).map(|(_, text)| text));
    let texts: Vec<_> = texts.filter(|text| !text.trim().is_empty()).collect();
    texts.join("\n\n")
}

/// The places of the events that the filters show, after what they were made from: the events, the
/// list of the sessions' names and the filters.
type Rows = (Seen, Option<u64>, Filters, Arc<Vec<usize>>);

#[derive(Default)]
pub struct TimelinePage {
    pub filters: Filters,
    /// An edit of words keeps the list, so a row does not go away while the DM types.
    rows: Option<Rows>,
    /// The events that the DM added or opened from another page, while these filters stay: the
    /// list shows them too.
    also: (Filters, HashSet<String>),
    /// Made from the events and from this list of the sessions' names.
    words: Option<(Seen, Option<u64>, LiteralIndex)>,
    pub selected: Option<String>,
    pub focus_title: bool,
    opened: bool,
    pub narrow: bool,
    campaign: Option<Uuid>,
    place_help: Option<(u64, String, PlaceHelp)>,
    pub tables: Option<Arc<splat_campaign::loot::Sources>>,
    pub plan_names: PlanNames,
    pub reveal_detail: Option<(String, DetailReveal)>,
    pub checks: checks::State,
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
    }

    fn exceptions(&mut self) -> &mut HashSet<String> {
        if self.also.0 != self.filters {
            self.also = (self.filters.clone(), Default::default());
        }
        &mut self.also.1
    }

    pub fn view(&mut self, book: &Book) -> Arc<Vec<usize>> {
        let shape = book.shape_revision();
        let edited = book.words_edited().len();
        if let Some(((of, seen), names, filters, rows)) = &mut self.rows
            && *of == shape
            && *filters == self.filters
        {
            // A word edit can change the count, but never hides the row under the DM.
            let named = *names == self.session_choices_of;
            if named && *seen == edited || filters.search.trim().is_empty() {
                return rows.clone();
            }
            let search = Search::read(&filters.search);
            for at in book.edited_since(*seen) {
                let (event, day) = (&book.events()[at], book.shape().days[at]);
                if rows.binary_search(&at).is_err() || !filters.shows(event) {
                    continue;
                }
                let mut text = String::new();
                searched(event, day, &self.session_choices, &mut |words| {
                    text.push_str(words);
                    text.push('\n');
                });
                if search.finds(&text, day) {
                    self.outside_filters.remove(&at);
                } else {
                    self.outside_filters.insert(at);
                }
            }
            *seen = edited;
            if named {
                return rows.clone();
            }
            // A session has another name. The search runs again and keeps the rows that the DM edits.
            let edited = self.outside_filters.iter().map(|&at| &book.events()[at]);
            let edited: Vec<_> = edited.map(|event| event.id.clone()).collect();
            self.exceptions().extend(edited);
        }
        let (events, days) = (book.events(), book.shape());
        let days = &days.days;
        let sessions = &self.session_choices;
        let read = |at: usize, add: &mut dyn FnMut(&str)| {
            searched(&events[at], days[at], sessions, add);
        };
        let mut rows: Vec<usize> = if self.filters.search.trim().is_empty() {
            let shown = (0..events.len()).filter(|&at| self.filters.shows(&events[at]));
            shown.collect()
        } else {
            let words = match self.words.take() {
                Some(((of, seen), names, mut words))
                    if of == shape && names == self.session_choices_of =>
                {
                    for at in book.edited_since(seen) {
                        words.replace(at, |add| read(at, add));
                    }
                    words
                }
                _ => LiteralIndex::new(events.len(), read),
            };
            let search = Search::read(&self.filters.search);
            let found = match search.parts.is_empty() {
                true => (0..events.len()).collect(),
                false => words.holding_all(search.parts.iter().map(String::as_str)),
            };
            let shown = |&at: &usize| {
                self.filters.shows(&events[at]) && search.finds(words.text(at), days[at])
            };
            let found = found.into_iter().filter(shown).collect();
            self.words = Some(((shape, edited), self.session_choices_of, words));
            found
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
        rows
    }

    pub fn header_context(&mut self, book: &Book) -> String {
        let total = book.events().len();
        if total == 0 {
            return String::new();
        }
        let mut words = design::count(total, "event", "events");
        if !self.filters.all() {
            words = format!("{} of {words}", self.view(book).len());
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

    pub fn select(&mut self, selected: Option<String>) {
        self.selected = selected;
    }

    pub fn open_match(&mut self, id: String, book: &Book) {
        let search = self.filters.search.trim().to_lowercase();
        let event = book.position(&id).map(|at| &book.events()[at]);
        let target = event.and_then(|event| matching_passage(event, &search));
        self.reveal_detail = target.map(|(target, _)| (id.clone(), target));
        self.focus_title = false;
        self.select(Some(id));
    }

    /// Keep new events and events opened from another page visible until the filters change.
    pub fn reveal(&mut self, id: &str, book: &mut Book) {
        book.reveal = book.position(id).map(|_| id.to_owned());
        self.select(book.reveal.clone());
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
        let first = !self.opened;
        self.opened |= !book.events().is_empty();
        let Some(id) = book.reveal.take() else {
            return book.events().last().filter(|_| first).map(|e| e.id.clone());
        };
        if book.position(&id).is_none() {
            if self.selected.as_ref() == Some(&id) {
                self.select(None);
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
        let line = excerpt.map(|shown| {
            let start = shown.text[..shown.at].rfind('\n').map_or(0, |end| end + 1);
            shown.text[start..].lines().next().unwrap_or_default()
        });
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
        if let Some((seen, words, help)) = &self.place_help
            && *seen == index.generation()
            && words == place
        {
            return help.clone();
        }
        let lower = place.to_lowercase();
        let help = if let Some(entry) = index.place_named(&lower) {
            PlaceHelp::Exact(entry.id, entry.name.clone())
        } else {
            let names = index.place_suggestions(&lower).take(5);
            PlaceHelp::Close(names.map(str::to_owned).collect())
        };
        self.place_help = Some((index.generation(), place.to_owned(), help.clone()));
        help
    }

    pub fn act_on_checks(
        &mut self,
        book: &mut Book,
        notes: &mut crate::sessions::page::Sessions,
        id: &str,
        act: checks::Act,
    ) {
        self.checks.problem = None;
        let done = if let checks::Act::Plan(chosen) = &act {
            notes.plan_check(book, id, chosen, self.plan_names.files())
        } else {
            let sources = self.tables.clone();
            let tables = sources.as_ref().map_or(&[][..], |sources| &sources.tables);
            checks::apply(book, id, &act, tables).map(drop)
        };
        if let Err(words) = done {
            self.checks.failed(&act, words);
        } else if matches!(act, checks::Act::Choose(Some(_))) {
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
    let (icon, word, color) = match (book.event_unsaved(id), blocked) {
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
    let summary = status.summary(false);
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

    #[test]
    fn a_search_reads_only_changed_events_after_indexing() {
        let mut book = story();
        let mut page = TimelinePage::default();
        let mut find = |book: &Book, words: &str, reads: usize, count: usize| {
            READS.set(0);
            page.filters.search = words.into();
            assert_eq!(page.view(book).len(), count, "{words}");
            assert_eq!(READS.get(), reads, "{words}");
        };
        find(&book, "d", 6, 6);
        for words in ["da", "day", "da"] {
            find(&book, words, 0, 6);
        }
        find(&book, "day 2", 0, 2);
        let id = book.events()[2].id.clone();
        book.edit_event(&id, |e| e.notes = "A lost turn".into());
        find(&book, "lost", 1, 1);
        find(&story(), "lost turn", 6, 0);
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
        page.follow_choices(1, || [1, 2, 3].map(named).to_vec(), &book);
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
            assert_eq!(*page.view(&book), rows, "{kind} {search} {of:?}");
        }
        let search = |page: &mut TimelinePage, words: &str| {
            page.filters = Filters {
                search: words.into(),
                ..Default::default()
            };
        };
        // An open search follows the number of a session.
        search(&mut page, "session 2");
        assert_eq!(*page.view(&book), [2]);
        let two = |label: &str| vec![(Uuid::from_u128(2), Path::new("Session.md"), label.into())];
        for (listing, label, rows) in [(2, "Session 7", vec![]), (3, "Session 2", vec![2])] {
            page.follow_choices(listing, || two(label), &book);
            assert_eq!(*page.view(&book), rows, "{label}");
        }
        // The row that the DM edits stays, also when its session gets another number.
        search(&mut page, "bridge session 2");
        assert_eq!(*page.view(&book), [2]);
        let bridge = book.events()[2].id.clone();
        book.edit_event(&bridge, |event| event.title = "Ford".into());
        assert_eq!(*page.view(&book), [2], "the DM types");
        for (listing, label) in [(4, "Session 7"), (5, "Session 2")] {
            page.follow_choices(listing, || two(label), &book);
            assert_eq!(*page.view(&book), [2], "the edited row in {label}");
        }
        book.edit_event(&bridge, |event| event.title = "Bridge".into());
        search(&mut page, "toll gate");
        assert_eq!(*page.view(&book), [5]);
        assert_eq!(page.header_context(&book), "1 of 6 events · Now: Day 2");
        assert_eq!(
            book.start_day_label(session(1)),
            "Start Day 2",
            "the earlier session"
        );
        let gate = book.events()[5].id.clone();
        book.edit_event(&gate, |event| event.title = "Ferry".into());
        assert_eq!(
            *page.view(&book),
            [5],
            "the open row stays while it changes"
        );
        search(&mut page, "ferry");
        assert_eq!(*page.view(&book), [5]);
        search(&mut page, "toll gate");
        assert!(page.view(&book).is_empty());
        page.follow_choices(0, Vec::new, &book);
        for title in ["Stone", "Water"] {
            book.edit_event(&gate, |event| event.title = title.into());
            search(&mut page, title);
            assert_eq!(*page.view(&book), [5], "found before the save");
            page.follow_choices(0, Vec::new, &book);
            let label = page.event_choices.get(&gate).unwrap().words;
            assert!(label.starts_with(title), "{label}");
        }
        search(&mut page, "wolf");
        assert_eq!(*page.view(&book), [1]);
        page.reveal(&gate, &mut book);
        let added = book.add(Kind::Event, None);
        page.reveal_new(&added, &mut book);
        assert_eq!(page.filters.search, "wolf", "the DM's filters stay");
        assert_eq!(*page.view(&book), [1, 5, 6]);
        search(&mut page, "toll");
        assert_eq!(*page.view(&book), [1]);
        search(&mut page, "wolf");
        assert_eq!(*page.view(&book), [1]);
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
