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
        searched(event, day, &mut |text| {
            found |= text.to_lowercase().contains(&search)
        });
        found
    }
}

fn searched(event: &Event, day: u64, add: &mut dyn FnMut(&str)) {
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

    #[test]
    fn where_reads_a_name_once_until_it_or_the_index_changes() {
        use crate::lookup::{ContentIndex, NAMES_LOOKED_UP};
        let first = ContentIndex::default();
        let next = ContentIndex::load(&[], None).unwrap();
        let mut page = TimelinePage::default();
        let before = NAMES_LOOKED_UP.get();
        for (index, words, reads) in [
            (&first, "Dock", 1),
            (&first, "Dock", 1),
            (&first, "Port", 2),
            (&next, "Port", 3),
        ] {
            page.place_help_of(words, Some(index));
            assert_eq!(NAMES_LOOKED_UP.get() - before, reads);
        }
    }

    #[test]
    fn the_session_filter_keeps_a_fight_that_went_on_in_it() {
        let (first, later) = (Some(Uuid::new_v4()), Some(Uuid::new_v4()));
        let mut book = Book::default();
        let id = book.add(Kind::Encounter, first);
        let fight = book.events_mut().iter_mut().find(|e| e.id == id).unwrap();
        fight.record_play(later, 1);
        let fight = &book.events()[0];
        assert!(matches(
            Filter::All,
            "",
            first.map(Session::Named),
            fight,
            0
        ));
        assert!(
            matches(Filter::All, "", later.map(Session::Named), fight, 0),
            "a fight that went on in the later session shows in its filter"
        );
        assert!(!matches(
            Filter::All,
            "",
            Some(Session::Named(Uuid::new_v4())),
            fight,
            0
        ));
        let mut page = TimelinePage::default();
        book.events_mut().extend([
            Event::new("day".into(), Kind::Day, first),
            Event::new("other".into(), Kind::Travel, later),
            Event::new("rest".into(), Kind::LongRest, first),
            Event::new("free".into(), Kind::Travel, None),
        ]);
        book.touch();
        let all = page.view(&book);
        assert_eq!(all.session_group(book.events(), 3), SessionGroup::First);
        assert_eq!(
            all.session_group(book.events(), 4),
            SessionGroup::LeftSession
        );
        page.edit_filters(|filters| filters.session = first.map(Session::Named));
        let filtered = page.view(&book);
        assert_eq!(filtered.rows, [0, 1, 3]);
        assert_eq!(
            filtered.session_group(book.events(), 0),
            SessionGroup::First
        );
        assert_eq!(
            filtered.session_group(book.events(), 1),
            SessionGroup::First,
            "a resumed fight stands alone"
        );
        let group = filtered.session_group(book.events(), 2);
        let words = page.row_words(
            &book,
            &book.events()[3],
            1,
            group.label(Some("Session 1")),
            None,
            None,
        );
        assert!(
            !words.detail.contains("Session 1"),
            "a grouped row repeats its session"
        );
        assert!(
            words.name.contains("Session 1"),
            "the row name keeps its session"
        );
    }

    #[test]
    fn an_untitled_rest_names_its_kind_once_in_the_header() {
        let mut book = Book::default();
        book.add(Kind::LongRest, None);
        let mut event = book.events_mut().remove(0);
        assert_eq!(
            format!("{} {}", header_kind(&event), event.label(1))
                .matches("Long rest")
                .count(),
            1
        );
        event.title = "Rest at the mill".into();
        assert!(header_kind(&event).contains("Long rest"));
        for (kind, word) in [(Kind::Travel, "Travel"), (Kind::Day, "Day")] {
            let mut book = Book::default();
            book.add(kind, None);
            let mut event = book.events_mut().remove(0);
            event.title = word.into();
            let header = format!("{} {}", header_kind(&event), event.label(1));
            assert_eq!(header.matches(word).count(), 1, "{header}");
            assert!(!event.facts().contains(word), "{}", event.facts());
        }
    }

    fn removed_words(book: &Book, mentions: usize) -> String {
        let gone = book.removals().next().unwrap();
        timeline_removal_words(gone, mentions)
    }

    #[test]
    fn iter12_c_ft4_timeline_removal_names_the_fight_from_its_own_session() {
        let (here, elsewhere) = (Some(Uuid::new_v4()), Some(Uuid::new_v4()));
        let mut book = Book::default();
        let mut fight = |session, result: &str| {
            let id = book.add(Kind::Encounter, session);
            let event = book
                .events_mut()
                .iter_mut()
                .find(|event| event.id == id)
                .unwrap();
            event.title = "Bridge Ambush".to_owned();
            event.result = result.to_owned();
            event.run = Some(Uuid::new_v4());
            id
        };
        let paused = fight(here, "Round 2");
        fight(here, "Held the bridge, round 1");
        let other = fight(elsewhere, "Round 3");
        book.remove(&paused);
        assert_eq!(
            removed_words(&book, 0),
            "Deleted “Bridge Ambush” (Round 2)."
        );
        assert_eq!(
            removed_words(&book, 2),
            "Deleted “Bridge Ambush” (Round 2). 2 session notes still link to it."
        );
        assert_eq!(
            removed_words(&book, 1),
            "Deleted “Bridge Ambush” (Round 2). 1 session note still links to it."
        );
        crate::timeline::press_footer_undo(&mut book, crate::timeline::TestUndo::Remove);
        book.remove(&other);
        assert_eq!(
            removed_words(&book, 0),
            "Deleted “Bridge Ambush” (Round 3)."
        );
    }

    fn footer(
        page: &mut TimelinePage,
        book: &Book,
        notes: &mut crate::sessions::page::Sessions,
        open: Option<&str>,
    ) -> Vec<design::outcome::plain::PlainLine<ListAct>> {
        let frame = PaneFrame::new();
        page.list_messages(&frame, &frame, book, notes, open, None)
            .into_plain()
    }

    fn press_undo(
        page: &mut TimelinePage,
        book: &mut Book,
        notes: &mut crate::sessions::page::Sessions,
        open: Option<&str>,
        label: &str,
    ) {
        let press = footer(page, book, notes, open)
            .iter()
            .find(|line| line.undo.as_ref().is_some_and(|undo| undo.label == label))
            .and_then(|line| line.press_undo())
            .unwrap_or_else(|| panic!("the footer has {label}"));
        page.footer_act(press, book, notes, None);
    }

    #[test]
    fn the_add_result_stays_until_the_next_act_not_a_clock() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = Book::default();
        book.open(Some(dir.path()));
        let b = book.add(Kind::Event, None);
        book.events_mut()[0].title = "Toll gate".into();
        book.save();
        let mut page = TimelinePage::default();
        let mut notes = crate::sessions::page::Sessions::default();
        let shows =
            |page: &mut TimelinePage, book: &Book, notes: &mut crate::sessions::page::Sessions| {
                let lines = footer(page, book, notes, None);
                (
                    lines.iter().any(|line| {
                        line.undo
                            .as_ref()
                            .is_some_and(|undo| undo.label == "Undo add Major event")
                    }),
                    lines.iter().any(|line| line.words.starts_with("Added “")),
                )
            };
        let add = |page: &mut TimelinePage, book: &mut Book, at: f64| {
            crate::frame_clock::set(at);
            let id = book.add(Kind::Event, None);
            page.record_added(id.clone(), book);
            assert_eq!(page.selected.as_deref(), Some(id.as_str()), "it opens");
            id
        };
        let a = add(&mut page, &mut book, 100.0);
        assert_eq!(
            shows(&mut page, &book, &mut notes),
            (true, true),
            "the add says so, with its Undo"
        );
        let start = crate::design::results::projection_work();
        for at in [129.0, 130.0, 10_000.0] {
            crate::frame_clock::set(at);
            assert_eq!(
                shows(&mut page, &book, &mut notes),
                (true, true),
                "{at}: it stands"
            );
        }
        let quiet = crate::design::results::projection_work();
        assert_eq!(
            (quiet.built - start.built, quiet.bytes - start.bytes),
            (0, 0),
            "frames with no change build the kept line no more"
        );
        assert_eq!(
            quiet.looked, start.looked,
            "no scan of event actions on an unchanged frame"
        );
        page.select(Some(b.clone()));
        assert_eq!(
            shows(&mut page, &book, &mut notes),
            (true, true),
            "another selection keeps A's result"
        );
        let edit_on_disk = |id: &str, notes: &str| {
            let mut other = Book::default();
            other.open(Some(dir.path()));
            other.event_mut(id).expect("the event is in the file").notes = notes.into();
            other.touch();
            other.save();
        };
        book.save();
        edit_on_disk(&b, "Paid in silver.");
        assert!(book.read_if_changed());
        assert_eq!(
            shows(&mut page, &book, &mut notes),
            (true, true),
            "an edit of B in the file keeps A's result"
        );
        edit_on_disk(&a, "Written in Obsidian.");
        assert!(book.read_if_changed());
        assert_eq!(
            shows(&mut page, &book, &mut notes),
            (false, false),
            "an edit of A in the file ends A's result"
        );
        let a2 = add(&mut page, &mut book, 200.0);
        book.save();
        edit_on_disk(&a2, "Written in Obsidian.");
        press_undo(
            &mut page,
            &mut book,
            &mut notes,
            None,
            "Undo add Major event",
        );
        assert!(
            book.events().iter().any(|event| event.id == a2),
            "a refused Undo removes nothing"
        );
        assert!(
            footer(&mut page, &book, &mut notes, None)
                .iter()
                .any(|line| line.words.contains("That event changed on disk.")),
            "the refused Undo says why"
        );
        assert!(book.read_if_changed());
        assert!(
            book.events()
                .iter()
                .any(|event| event.id == a2 && event.notes == "Written in Obsidian."),
            "A keeps the words written outside"
        );
        let a3 = add(&mut page, &mut book, 300.0);
        book.event_mut(&a3).expect("A").title = "Ferry".into();
        book.touch();
        assert_eq!(
            shows(&mut page, &book, &mut notes),
            (false, false),
            "an edit of A ends its result"
        );
        let a4 = add(&mut page, &mut book, 400.0);
        book.remove(&a4);
        let result = book.results.acts.get(&book.of_event(&a4));
        assert!(
            result.is_some_and(|result| !result.value().is_added()),
            "a removal of A ends its add result"
        );
        let a5 = add(&mut page, &mut book, 500.0);
        press_undo(
            &mut page,
            &mut book,
            &mut notes,
            None,
            "Undo add Major event",
        );
        assert!(!book.events().iter().any(|event| event.id == a5));
        assert!(
            book.events()
                .iter()
                .any(|event| event.id == b && event.notes == "Paid in silver."),
            "the unrelated event B stays, with its change"
        );
        book.reload_keeping_undo();
        assert!(
            footer(&mut page, &book, &mut notes, None)
                .iter()
                .any(|line| line
                    .undo
                    .as_ref()
                    .is_some_and(|undo| undo.label == "Undo reload Timeline.md")),
            "the reload's Undo names its file"
        );
    }

    #[test]
    fn iter3_c_closed_long_rest_rows_show_both_rulings() {
        for restores in [false, true] {
            let mut book = Book::default();
            book.add(Kind::LongRest, Some(Uuid::new_v4()));
            let mut event = book.events_mut().remove(0);
            event.restores = restores;
            let word = if restores {
                "Full starting HP"
            } else {
                "Starting HP unchanged"
            };
            let icon = if restores {
                icons::OK
            } else {
                icons::LONG_REST
            };
            let words = TimelinePage::default().row_words(&book, &event, 0, None, None, None);
            assert_eq!(words.name, format!("{} · {icon} {word}", event.label(0)));
            assert!(
                words
                    .spans
                    .iter()
                    .any(|(at, tint)| *tint == RowTint::Ruling(restores)
                        && words.detail[at.clone()] == format!("{icon} {word}")),
                "the ruling has its own tint: {:?}",
                words.spans
            );
            if restores {
                event.set_own_session(None);
                let words = TimelinePage::default().row_words(&book, &event, 0, None, None, None);
                assert!(words.name.contains("Starting HP unchanged"));
            }
        }
    }

    #[test]
    fn a_dated_row_names_its_day() {
        let event = Event::new("t-rest".into(), Kind::ShortRest, None);
        let words =
            TimelinePage::default().row_words(&Book::default(), &event, 1, None, None, None);
        assert_eq!(words.name, "Short rest · Day 1");
    }

    #[test]
    fn iter1_c_rest_ruling_actions_name_the_change_and_keep_undo() {
        let mut book = Book::default();
        book.add(Kind::LongRest, Some(Uuid::new_v4()));
        book.events_mut()[0].restores = true;
        let id = book.events()[0].id.clone();
        let mut page = TimelinePage::default();
        let mut notes = crate::sessions::page::Sessions::default();
        let says = |page: &mut TimelinePage,
                    book: &Book,
                    notes: &mut crate::sessions::page::Sessions,
                    words: &str| {
            footer(page, book, notes, Some(&id))
                .iter()
                .any(|line| line.words == words)
        };
        RestRulingAction::Set(false).apply(&mut book, &id);
        assert!(!book.events()[0].restores);
        assert!(says(
            &mut page,
            &book,
            &mut notes,
            "This long rest no longer counts for starting HP."
        ));
        RestRulingAction::Set(true).apply(&mut book, &id);
        assert!(book.events()[0].restores);
        let counted = "This long rest counts for starting HP in its session.";
        assert!(says(&mut page, &book, &mut notes, counted));
        assert!(
            footer(&mut page, &book, &mut notes, None)
                .iter()
                .all(|line| line.words != counted),
            "another event open: no ruling line"
        );
        press_undo(
            &mut page,
            &mut book,
            &mut notes,
            Some(&id),
            "Undo change to starting HP",
        );
        assert!(!book.events()[0].restores, "Undo puts the ruling back");
    }

    #[test]
    fn a_long_list_works_out_its_view_once() {
        let mut book = Book::default();
        for i in 0..30 {
            let id = book.add(Kind::Event, None);
            if let Some(event) = book.events_mut().iter_mut().find(|event| event.id == id) {
                event.title = format!("Event {i}");
            }
        }
        let mut page = TimelinePage::default();
        let made = VIEWS_MADE.get();
        for _ in 0..12 {
            let _ = page.view(&book);
        }
        assert_eq!(
            VIEWS_MADE.get() - made,
            1,
            "twelve reads with an unchanged book and filters work out the list view once"
        );
        page.edit_filters(|filters| filters.kind = Filter::Events);
        for _ in 0..12 {
            let _ = page.view(&book);
        }
        assert_eq!(VIEWS_MADE.get() - made, 2, "a new filter, one new view");
    }

    #[test]
    fn timeline_keeps_the_edited_match_and_only_matching_filters() {
        let session = Some(Uuid::from_u128(35));
        let mut page = TimelinePage::default();
        let mut book = Book::default();
        book.add(Kind::Day, session);
        let travel = book.add(Kind::Travel, session);
        book.edit_event(&travel, |event| event.duration = "2 days".into());
        let rest = book.add(Kind::LongRest, session);
        let session = session.map(Session::Named);
        let rests = Filters {
            kind: Filter::Rests,
            search: "Day 3".into(),
            session,
        };
        page.edit_filters(|filters| *filters = rests.clone());
        assert_eq!(
            page.list_filters(),
            &rests,
            "visible before the view is made"
        );
        page.record_added(rest.clone(), &mut book);
        assert_eq!(page.view(&book).rows, [2]);
        assert_eq!(page.list_filters(), &rests);
        assert!(!page.can_restore_filters());
        page.reveal(&rest, &book);
        assert_eq!(page.list_filters(), &rests);
        assert!(!page.can_restore_filters());
        page.reveal(&travel, &book);
        assert_eq!(
            page.list_filters(),
            &Filters {
                session,
                ..Default::default()
            }
        );
        assert!(page.restore_filters());
        assert_eq!(page.list_filters(), &rests);
        assert!(!page.restore_filters(), "a restore is consumed once");
        page.reveal(&travel, &book);
        assert!(page.can_restore_filters());
        page.edit_filters(|filters| filters.kind = Filter::Rests);
        assert!(!page.restore_filters(), "a manual choice ends the offer");
        page.select(Some(rest.clone()));
        page.edit_filters(|filters| filters.search = "rest".into());
        assert_eq!(page.view(&book).rows, [2]);
        book.edit_event(&rest, |event| event.kind = Kind::Travel);
        assert_eq!(page.view(&book).rows, [2], "while editing, keep the row");
        page.select(None);
        assert!(page.view(&book).rows.is_empty());
        let other = book.add(Kind::ShortRest, None);
        page.record_added(other, &mut book);
        assert_eq!(
            page.list_filters(),
            &Filters {
                kind: Filter::Rests,
                search: "rest".into(),
                session: None
            }
        );
        assert!(page.can_restore_filters());
        page.show_all();
        assert!(
            !page.can_restore_filters(),
            "Show all ends the offer to restore filters"
        );
    }

    #[test]
    fn a_search_tests_only_the_events_its_words_can_match() {
        let mut tested = Vec::new();
        for size in [300, 30_000] {
            let mut book = Book::default();
            book.add(Kind::Event, None);
            let blank = book.events_mut().remove(0);
            book.events_mut().extend((0..size).map(|i| {
                let mut event = blank.clone();
                event.id = format!("filler-{i}");
                event.title = format!("Qzv {i}");
                event.notes = "Kjx vvq.".to_owned();
                event
            }));
            for title in ["The smugglers flee", "Mill burns"] {
                let id = book.add(Kind::Event, None);
                if let Some(event) = book.events_mut().iter_mut().find(|event| event.id == id) {
                    event.title = title.to_owned();
                    event.place = "The old mill".to_owned();
                }
            }
            let mut page = TimelinePage::default();
            let _ = page.view(&book);
            let mut row = Vec::new();
            for words in ["mill", "smugglers", "ill", "old m", "burns."] {
                page.edit_filters(|filters| filters.search = words.to_owned());
                let before = EVENTS_TESTED.get();
                let rows = page.view(&book).rows.len();
                row.push((words, EVENTS_TESTED.get() - before, rows));
            }
            page.edit_filters(|filters| filters.search.clear());
            assert_eq!(
                page.view(&book).rows.len(),
                size + 2,
                "no words: every event"
            );
            let made = || WORDS_MADE.get();
            page.event_words = None;
            for letters in ["L", "La", "Lan"] {
                book.events_mut()[7].title = letters.to_owned();
                book.touch();
                let _ = page.view(&book);
            }
            assert!(
                page.event_words.is_none(),
                "with Search empty, an edit makes no index"
            );
            page.edit_filters(|filters| filters.search = "lantern".to_owned());
            let _ = page.view(&book);
            let before = made();
            for letters in ["Lant", "Lante", "Lanter", "Lantern road"] {
                book.events_mut()[7].title = letters.to_owned();
                book.touch();
                let before = EVENTS_TESTED.get();
                let rows = page.view(&book).rows.len();
                let tested = EVENTS_TESTED.get() - before;
                assert!(
                    tested <= 1,
                    "{letters:?}: the edit tests its event only: {tested}"
                );
                assert_eq!(
                    rows,
                    usize::from(letters.starts_with("Lantern")),
                    "{letters:?}"
                );
            }
            assert_eq!(
                made() - before,
                0,
                "an edit of a title makes the events' words again"
            );
            page.edit_filters(|filters| filters.search.clear());
            tested.push(row);
        }
        for ((words, small, rows), big) in tested[0].iter().zip(&tested[1]) {
            assert!(
                *rows > 0 || *words == "burns.",
                "{words:?} finds its events"
            );
            assert_eq!(
                big,
                &(*words, *small, *rows),
                "{words:?}: events its words do not match cost nothing more"
            );
            assert!(*small <= 2, "{words:?} tests its matches only: {small}");
        }
    }

    #[test]
    fn a_removal_keeps_its_linked_note_warning_over_a_campaign_switch() {
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut book = Book::default();
        book.open(Some(a.path()));
        let id = book.add(Kind::Event, None);
        book.events_mut()[0].title = "Toll gate".into();
        book.save();
        let mut page = TimelinePage::default();
        let mut notes = crate::sessions::page::Sessions::default();
        let destinations = [Uuid::new_v4(), Uuid::new_v4()];
        book.remove_linked(
            &id,
            vec![
                (destinations[0], "Session 1".into()),
                (destinations[1], "Session 2".into()),
            ],
            false,
        );
        let warned =
            |page: &mut TimelinePage, book: &Book, notes: &mut crate::sessions::page::Sessions| {
                footer(page, book, notes, None)
                    .iter()
                    .any(|line| line.words.contains("2 session notes still link to it"))
            };
        assert!(
            warned(&mut page, &book, &mut notes),
            "A's removal says a note links to it"
        );
        let lines = footer(&mut page, &book, &mut notes, None);
        let line = lines
            .iter()
            .find(|line| line.words.contains("Toll gate"))
            .unwrap();
        for (at, target) in destinations.into_iter().enumerate() {
            assert_eq!(line.choices[at].words, format!("Open Session {}", at + 1));
            page.footer_act(line.press_choice(at).unwrap(), &mut book, &mut notes, None);
            assert_eq!(page.open_session.take(), Some(target));
        }
        book.open(Some(b.path()));
        book.add(Kind::Day, None);
        book.save();
        assert!(
            footer(&mut page, &book, &mut notes, None)
                .iter()
                .all(|line| line
                    .undo
                    .as_ref()
                    .is_none_or(|undo| !undo.label.starts_with("Undo delete "))),
            "campaign B shows no Undo of A's removal"
        );
        let b_bytes = std::fs::read(b.path().join(super::super::FILE)).unwrap();
        book.open(Some(a.path()));
        assert!(
            warned(&mut page, &book, &mut notes),
            "A's warning came back with A's removal"
        );
        press_undo(
            &mut page,
            &mut book,
            &mut notes,
            None,
            "Undo delete Toll gate",
        );
        assert!(
            book.events().iter().any(|event| event.id == id),
            "the Undo puts back A's event"
        );
        assert_eq!(
            std::fs::read(b.path().join(super::super::FILE)).unwrap(),
            b_bytes
        );
    }
}
