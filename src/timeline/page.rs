//! What the Timeline page shows: its filters, its rows and the open event.
use super::{Book, Event, EventDisplay, FightStatus, Kind, checks, choices, clock_words};
use crate::design::{self, Status, colors, icons, memo::Revision, outcome::Sentence};
use crate::saved_runs::SavedRuns;
use splat_content::matching::LiteralIndex;
use std::{path::Path, sync::Arc};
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
    /// The place in `FILTERS`.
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
            && self.session.is_none_or(|session| session.includes(event))
    }

    fn holds(&self, event: &Event, day: u64) -> bool {
        let search = self.search.trim().to_lowercase();
        let number = search.strip_prefix("day ");
        if let Some(number) = number.and_then(|number| number.parse::<u64>().ok()) {
            return day > 0 && number == day;
        }
        let mut found = false;
        searched(event, day, &mut |text| found |= text.contains(&search));
        found
    }
}

/// The words that the search reads, in lower case.
fn searched(event: &Event, day: u64, add: &mut dyn FnMut(&str)) {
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
}

/// How far a copy of the events' words has followed the book.
type Seen = (Revision, usize);

/// The encounters and the runs that the plan of a session can name.
#[derive(Default)]
pub struct PlanNames {
    pub revision: Option<Uuid>,
    pub targets: Arc<splat_session_records::encounters::PlanNames>,
    pub saved_runs: SavedRuns,
    pub saved_runs_revision: Option<Revision>,
}

/// The part of an open event to bring into view.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DetailReveal {
    Length,
    /// The notes, from this byte.
    Notes(usize),
    /// The saved check at this place.
    Check(usize),
}

fn passages(event: &Event) -> impl Iterator<Item = (DetailReveal, &str)> {
    let checks = event.checks.iter().enumerate();
    std::iter::once((DetailReveal::Notes(0), event.notes.as_str()))
        .chain(checks.map(|(at, check)| (DetailReveal::Check(at), check.words.as_str())))
}

/// The first line of the notes or the checks that holds `needle` (in lower case).
pub fn matching_passage(event: &Event, needle: &str) -> Option<(DetailReveal, String)> {
    if needle.is_empty() {
        return None;
    }
    passages(event).find_map(|(field, text)| {
        let (at, line) = crate::sessions::folder_read::matching_passage(text, needle, 7)?;
        match field {
            DetailReveal::Notes(_) => Some((DetailReveal::Notes(at), line)),
            other => Some((other, line)),
        }
    })
}

/// All the words of an event, for Lookup, and the part that holds the byte `position`.
pub fn written_text(event: &Event, position: Option<usize>) -> (String, Option<DetailReveal>) {
    let mut written = String::new();
    let mut target = None;
    let short = [event.place.as_str(), event.result.as_str()].map(|text| (None, text));
    let long = passages(event).map(|(field, text)| (Some(field), text));
    for (field, text) in short.into_iter().chain(long) {
        if text.trim().is_empty() {
            continue;
        }
        if !written.is_empty() {
            written.push_str("\n\n");
        }
        let start = written.len();
        written.push_str(text);
        if let Some(at) = position.filter(|at| (start..written.len()).contains(at)) {
            target = match field {
                Some(DetailReveal::Notes(_)) => Some(DetailReveal::Notes(at - start)),
                other => other,
            };
        }
    }
    (written, target)
}

#[derive(Default)]
pub struct TimelinePage {
    filters: Filters,
    /// The places of the events that the filters show, and what they were made from. An edit of
    /// words keeps the list, so a row does not go away while the DM types.
    rows: Option<(Revision, Filters, Arc<Vec<usize>>)>,
    words: Option<(Seen, LiteralIndex)>,
    pub selected: Option<String>,
    pub focus_title: bool,
    pub scroll_to: Option<usize>,
    pub opened: bool,
    pub narrow: bool,
    pub wants_back_to_run: bool,
    campaign: Option<Uuid>,
    pub open_session: Option<Uuid>,
    /// Why new events go to a session that is not today's.
    pub dated: Option<String>,
    pub play_current: bool,
    place_help: Option<(u64, String, PlaceHelp)>,
    pub open_place: Option<Uuid>,
    pub tables: Option<Arc<splat_campaign::loot::Sources>>,
    pub plan_names: PlanNames,
    pub reveal_detail: Option<(String, DetailReveal)>,
    pub checks: checks::State,
    pub session_choices: choices::ChoiceList<Session>,
    pub session_choices_of: Option<u64>,
    pub event_choices: choices::ChoiceList<String>,
    event_choices_of: Option<(Seen, u64)>,
    pub place_refused: Option<(String, &'static str)>,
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
                for &at in &edited[seen..] {
                    let (event, day) = (&book.events()[at], book.shape().days()[at]);
                    let label = choices::event_label(event, day, &self.session_choices);
                    self.event_choices.set_words(&event.id, label);
                }
            }
            _ => self.event_choices = choices::events(book, &self.session_choices),
        }
        self.event_choices_of = Some(((shape, edited.len()), listing));
    }

    /// The version of `event_choices`.
    pub fn event_choices_key(&self) -> Option<(Revision, usize, u64)> {
        self.event_choices_of
            .map(|((shape, seen), listing)| (shape, seen, listing))
    }

    pub fn filters(&self) -> &Filters {
        &self.filters
    }

    pub fn edit_filters(&mut self, edit: impl FnOnce(&mut Filters)) {
        edit(&mut self.filters);
    }

    /// The places of the rows in the book's events.
    pub fn view(&mut self, book: &Book) -> Arc<Vec<usize>> {
        let shape = book.shape_revision();
        if let Some((of, filters, rows)) = &self.rows
            && *of == shape
            && *filters == self.filters
        {
            return rows.clone();
        }
        let (events, days) = (book.events(), book.shape());
        let days = days.days();
        let phrase = self.filters.search.trim().to_lowercase();
        let rows: Vec<usize> = if phrase.is_empty() {
            let shown = (0..events.len()).filter(|&at| self.filters.shows(&events[at]));
            shown.collect()
        } else {
            let edited = book.words_edited();
            let words = match self.words.take() {
                Some(((of, seen), mut words)) if of == shape => {
                    for &at in &edited[seen..] {
                        words.replace(at, |add| searched(&events[at], days[at], add));
                    }
                    words
                }
                _ => {
                    LiteralIndex::new(events.len(), |at, add| searched(&events[at], days[at], add))
                }
            };
            let found = words.holding_phrase(&phrase).into_iter();
            self.words = Some(((shape, edited.len()), words));
            let shown = |&at: &usize| {
                self.filters.shows(&events[at]) && self.filters.holds(&events[at], days[at])
            };
            found.filter(shown).collect()
        };
        let rows = Arc::new(rows);
        self.rows = Some((shape, self.filters.clone(), rows.clone()));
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
        }
        if let Some(now) = book.shape().now() {
            words.push_str(&format!(" · Now: {}", clock_words(now)));
        }
        words
    }

    pub fn select(&mut self, selected: Option<String>) {
        if selected != self.selected {
            self.place_refused = None;
        }
        self.selected = selected;
    }

    /// Open a row, at the words that the search found.
    pub fn open_match(&mut self, id: String, book: &Book) {
        let search = self.filters.search.trim().to_lowercase();
        let event = book.position(&id).map(|at| &book.events()[at]);
        let target = event.and_then(|event| matching_passage(event, &search));
        self.reveal_detail = target.map(|(target, _)| (id.clone(), target));
        self.focus_title = false;
        self.select(Some(id));
    }

    /// Open an event from another page. Filters that hide it are cleared.
    pub fn reveal(&mut self, id: &str, book: &Book) {
        self.scroll_to = book.position(id);
        if let Some(at) = self.scroll_to {
            let (event, day) = (&book.events()[at], book.shape().days()[at]);
            if !self.filters.shows(event) || !self.filters.holds(event, day) {
                self.filters = Filters::default();
            }
        }
        self.select(Some(id.to_owned()));
    }

    pub fn reveal_new(&mut self, id: &str, book: &Book) {
        self.reveal(id, book);
        self.focus_title = true;
    }

    /// Open an event at what Lookup found in it.
    pub fn open_written(
        &mut self,
        id: &str,
        book: &Book,
        query: &str,
        excerpt: Option<&crate::lookup::panel_view::Excerpt>,
    ) {
        self.reveal(id, book);
        let Some(at) = book.position(id) else {
            return;
        };
        let event = &book.events()[at];
        let target = if let Some(excerpt) = excerpt {
            let (text, target) = written_text(event, Some(excerpt.at));
            target.filter(|_| text == excerpt.text.as_ref())
        } else {
            let lower = query.trim().to_lowercase();
            let mut words = splat_content::matching::words(&lower);
            matching_passage(event, &lower)
                .or_else(|| words.find_map(|word| matching_passage(event, word)))
                .map(|(target, _)| target)
        };
        self.reveal_detail = target.map(|target| (id.to_owned(), target));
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

    /// Do an act on the checks of a journey, in the Timeline.
    pub fn act_on_checks(
        &mut self,
        book: &mut Book,
        notes: &mut crate::sessions::page::Sessions,
        id: &str,
        act: checks::Act,
    ) {
        self.checks.problem = None;
        let done = if let checks::Act::Plan(chosen) = &act {
            notes.plan_from_timeline(book, id, chosen, &self.plan_names)
        } else {
            let sources = self.tables.clone();
            let tables = sources.as_ref().map_or(&[][..], |sources| &sources.tables);
            checks::apply(book, id, &act, tables).map(drop)
        };
        if let Err(words) = done {
            self.checks.failed(&act, words);
        } else if act == checks::Act::Start {
            let empty = |at: &usize| book.events()[*at].duration.trim().is_empty();
            let empty = book.position(id).filter(empty);
            self.reveal_detail = empty.map(|_| (id.to_owned(), DetailReveal::Length));
        }
    }
}

/// Words from a file or the system, as the older message parts take them.
#[allow(
    clippy::disallowed_methods,
    reason = "words of a file, of the system or of the events, as text (design::results::STAGED)"
)]
pub fn as_sentence(words: &str) -> Sentence {
    Sentence::outside(words).unwrap_or(crate::sentence!("Something changed."))
}

pub fn long_rest_status(restores: bool) -> Status<'static> {
    let (icon, word, color) = match restores {
        true => (icons::OK, "Full starting HP", colors().document.saved),
        false => (icons::LONG_REST, "Starting HP unchanged", colors().muted),
    };
    Status { icon, word, color }
}

/// Whether the file has the words of the open event.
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowTint {
    Muted,
    Warning,
    Ruling(bool),
}

/// The words of a row, in order.
pub struct RowWords {
    pub title: String,
    pub detail: Vec<(String, RowTint)>,
    /// The state of a fight that is open now.
    pub open: Option<String>,
}

pub fn row_words(
    book: &Book,
    saved_runs: &SavedRuns,
    at: usize,
    session: Option<String>,
) -> RowWords {
    let (event, shape) = (&book.events()[at], book.shape());
    let day = shape.days()[at];
    let status = book.fight_status(event, saved_runs);
    let summary = status.summary(false);
    let open = matches!(status, FightStatus::Live(_)).then(|| summary.clone());
    let mut detail = Vec::new();
    let mut add = |words: String, tint| {
        if !words.trim().is_empty() {
            detail.push((words, tint));
        }
    };
    if event.kind != Kind::Day && day > 0 {
        add(format!("Day {day}"), RowTint::Muted);
    }
    let result = if open.is_some() { "" } else { &summary };
    add(event.facts(result, false), RowTint::Muted);
    add(event.time_warning().unwrap_or_default(), RowTint::Warning);
    add(session.unwrap_or_default(), RowTint::Muted);
    let journey = event.within.as_ref();
    let journey = journey.and_then(|within| book.position(&within.journey));
    let on_road =
        journey.and_then(|journey| super::road_day(book.events(), shape.starts(), at, journey));
    add(on_road.unwrap_or_default(), RowTint::Muted);
    if event.kind == Kind::LongRest {
        let counts = event.own_session().is_some() && event.restores;
        let status = long_rest_status(counts);
        add(
            format!("{} {}", status.icon, status.word),
            RowTint::Ruling(counts),
        );
    }
    if let Some(written) = book.days_written.get(&event.id) {
        let words = format!("{} Written as Day {written}", icons::WARN);
        add(words, RowTint::Warning);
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
    fn filters_find_events_and_keep_the_row_that_the_dm_edits() {
        let mut book = story();
        let mut page = TimelinePage::default();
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
            (2, "toll", None, vec![]),
        ] {
            page.edit_filters(|filters| {
                *filters = Filters {
                    kind,
                    search: search.into(),
                    session: of.map(|of| Session::Named(Uuid::from_u128(of))),
                }
            });
            assert_eq!(*page.view(&book), rows, "{kind} {search} {of:?}");
        }
        let search = |page: &mut TimelinePage, words: &str| {
            page.edit_filters(|filters| {
                *filters = Filters::default();
                filters.search = words.into();
            });
        };
        search(&mut page, "toll gate");
        assert_eq!(*page.view(&book), [5]);
        assert_eq!(
            page.header_context(&book),
            "1 of 6 events · Now: Day 2, 00:00"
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
        page.reveal(&gate, &book);
        assert!(page.filters().all(), "an event from another page shows");
    }

    #[test]
    fn a_search_opens_the_event_at_the_words_it_found() {
        let book = story();
        let mut page = TimelinePage::default();
        let road = book.events()[1].id.clone();
        for (search, target) in [
            ("toll", Some(DetailReveal::Notes(11))),
            ("wolf", Some(DetailReveal::Check(0))),
            ("old road", None),
        ] {
            page.edit_filters(|filters| filters.search = search.into());
            page.open_match(road.clone(), &book);
            assert_eq!(page.selected.as_deref(), Some(road.as_str()));
            assert!(page.reveal_detail.take() == target.map(|target| (road.clone(), target)));
            page.open_written(&road, &book, search, None);
            assert!(page.reveal_detail.take() == target.map(|target| (road.clone(), target)));
        }
        let (text, _) = written_text(&book.events()[1], None);
        for (words, target) in [
            ("Old road", None),
            ("The *Toll", Some(DetailReveal::Notes(6))),
            ("[[Wolf", Some(DetailReveal::Check(0))),
        ] {
            let at = text.find(words).unwrap();
            assert!(
                written_text(&book.events()[1], Some(at)).1 == target,
                "{words}"
            );
        }
    }

    #[test]
    fn a_row_says_what_the_dm_needs_to_know_apart() {
        let mut book = story();
        let rest = book.events()[3].id.clone();
        book.set_restores(&rest, true);
        let road = book.events()[1].id.clone();
        book.edit_event(&road, |event| event.duration = "a while".into());
        let fight = book.events()[2].id.clone();
        book.edit_event(&fight, |event| event.result = "Round 2".into());
        let words = |at, session: Option<&str>| {
            let row = row_words(&book, SavedRuns::none(), at, session.map(str::to_owned));
            let detail = row.detail.into_iter().map(|(words, _)| words);
            (row.title, detail.collect::<Vec<_>>().join(" · "))
        };
        let (warn, ok) = (icons::WARN, icons::OK);
        let late = format!("Day 1 · a while · Old road · {warn} Not counted in the day’s time");
        for (at, session, title, detail) in [
            (0, None, "Day 1", ""),
            (1, None, "Travel", late.as_str()),
            (
                2,
                Some("Session 1"),
                "Bridge",
                "Day 1 · Fight · Round 2 · Session 1",
            ),
            (
                3,
                None,
                "Long rest",
                &format!("Day 1 · {ok} Full starting HP"),
            ),
            (4, None, "Day 2: Market day", ""),
            (5, None, "Toll gate", "Day 2 · Major event"),
        ] {
            assert_eq!(words(at, session), (title.to_owned(), detail.to_owned()));
        }
    }
}
