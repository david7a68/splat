//! The Timeline page: the whole campaign in story order, apart from any one session.
#![allow(deprecated)] // Old message functions; Wave 2 moves this file to `design::outcome`.
use super::{Book, Event, EventDisplay, Kind, checks, clock_words};
use crate::design::{
    self, Status, colors, icons,
    outcome::{
        Choice, Fault, FaultMessage, FileLine, KeptOutcome, MessageChoice, Messages, Notice,
        PaneFrame, Said, Sentence, Severity, UndoStep, Verb,
    },
};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Filter {
    #[default]
    All,
    Days,
    Encounters,
    Rests,
    Travel,
    Events,
}

/// The filter tabs, in their order, with their words.
pub const FILTERS: [(Filter, &str); 6] = [
    (Filter::All, "All"),
    (Filter::Days, "Days"),
    (Filter::Encounters, "Fights"),
    (Filter::Rests, "Rests"),
    (Filter::Travel, "Travel"),
    (Filter::Events, "Major events"),
];

impl Filter {
    fn includes(self, kind: Kind) -> bool {
        match self {
            Self::All => true,
            Self::Days => kind == Kind::Day,
            Self::Encounters => kind == Kind::Encounter,
            Self::Rests => matches!(kind, Kind::ShortRest | Kind::LongRest),
            Self::Travel => kind == Kind::Travel,
            Self::Events => kind == Kind::Event,
        }
    }
}

/// What the list and the header show, worked out from the events, the file's bytes and the
/// filters: the days the file wrote with another number, each event's day, the rows that pass
/// the filters, each road fight's day on its journey (round 27 FE10), and the clock now. The
/// book's part (`BookView`) is made once per change of the book's shape; the rows once per
/// change of it or of the filters, and a word edit of one event re-tests that event alone
/// (`TimelinePage::view`).
#[derive(Clone)]
pub struct ListView {
    pub flagged: std::sync::Arc<std::collections::HashMap<String, u64>>,
    pub days: std::sync::Arc<Vec<u64>>,
    pub rows: Vec<usize>,
    pub now: Option<u64>,
}

/// What the list reads from the book alone, made once per change of its shape
/// (`Book::shape_revision`): each event's day, the days written with another number, the road
/// fights' days, and the clock now. A word edit changes only a journey's fights' road days
/// (`WordEdit::road`), which follow by those fights alone (`follow_road`).
pub struct BookView {
    flagged: std::sync::Arc<std::collections::HashMap<String, u64>>,
    days: std::sync::Arc<Vec<u64>>,
    road: std::collections::HashMap<String, String>,
    now: Option<u64>,
}

/// The book's part of the list as `TimelinePage::view` keeps it: by the book's shape, and the
/// book's revision it was brought up to.
pub struct KeptBook {
    shape: design::memo::Revision,
    seen: design::memo::Revision,
    view: BookView,
}

impl BookView {
    fn make(book: &Book) -> Self {
        splat_session_records::walks::walked(book.events().len());
        let shape = book.shape();
        Self {
            flagged: std::sync::Arc::new(
                book.baseline()
                    .and_then(|bytes| std::str::from_utf8(bytes).ok())
                    .map(super::formats::flagged_days)
                    .unwrap_or_default()
                    .into_iter()
                    .collect(),
            ),
            days: std::sync::Arc::new(shape.days().to_vec()),
            road: super::road_days(book.events()),
            now: shape.now(),
        }
    }

    /// The journey at `journey` has a new title: its fights' road days name it.
    fn follow_road(&mut self, book: &Book, journey: usize) {
        let (events, shape) = (book.events(), book.shape());
        for &fight in shape.fights_in(&events[journey].id) {
            splat_session_records::walks::walked(1);
            let id = &events[fight].id;
            match super::road_day(events, shape.starts(), fight, journey) {
                Some(day) => {
                    self.road.insert(id.clone(), day);
                }
                None => {
                    self.road.remove(id);
                }
            }
        }
    }
}

/// Timeline search updates the indexed rows whose lower-case fields changed.
pub struct EventWords {
    /// The book's revision the kept texts were last compared at.
    seen: design::memo::Revision,
    /// Each event's searched texts, in lower case, as they are now.
    texts: Vec<[Box<str>; 7]>,
    words: splat_content::matching::LiteralIndex,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many times this thread made the events' word index.
    static WORDS_MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl EventWords {
    fn make(book: &Book, days: &[u64]) -> Self {
        #[cfg(any(test, feature = "test-support"))]
        WORDS_MADE.with(|made| made.set(made.get() + 1));
        splat_session_records::walks::walked(book.events().len());
        let texts: Vec<[Box<str>; 7]> = book
            .events()
            .iter()
            .zip(days)
            .map(|(event, day)| searched_texts(event, *day).map(|text| text.to_lowercase().into()))
            .collect();
        let words = splat_content::matching::LiteralIndex::new(texts.len(), |at, add| {
            for text in &texts[at] {
                add(text);
            }
        });
        Self {
            seen: book.revision(),
            texts,
            words,
        }
    }

    /// Bring the words up to the book: compare the events with word edits since the last
    /// compare (`Book::word_edits_since`), or every event after any other change, and make the
    /// index again only when it must.
    fn follow(kept: &mut Option<Self>, book: &Book, days: &[u64]) {
        let words = match kept {
            Some(words) if words.texts.len() == book.events().len() => words,
            _ => {
                *kept = Some(Self::make(book, days));
                return;
            }
        };
        if words.seen == book.revision() {
            return;
        }
        let edited: Vec<usize> = book.word_edits_since(words.seen).map_or_else(
            || (0..book.events().len()).collect(),
            |edits| edits.iter().map(|edit| edit.at).collect(),
        );
        words.seen = book.revision();
        splat_session_records::walks::walked(edited.len());
        for at in edited {
            let now = searched_texts(&book.events()[at], days[at]);
            let same = now
                .iter()
                .zip(&words.texts[at])
                .all(|(text, kept)| text.chars().flat_map(char::to_lowercase).eq(kept.chars()));
            if !same {
                words.texts[at] = now.map(|text| text.to_lowercase().into());
                words.words.replace(at, |add| {
                    for text in &words.texts[at] {
                        add(text);
                    }
                });
            }
        }
    }
}

/// The tab, search and session are one value for matching, history and scroll position.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Filters {
    pub kind: Filter,
    pub search: String,
    pub session: Option<Session>,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many times this thread worked out a list view: the test counts the work itself.
    static VIEWS_MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many rows a word edit's list change copied (`ListView::follow`).
    pub static ROWS_COPIED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The list view as `TimelinePage::view` keeps it.
pub struct KeptView {
    shape: design::memo::Revision,
    filters: design::memo::Revision,
    /// The book's revision the rows were brought up to.
    seen: design::memo::Revision,
    view: std::sync::Arc<ListView>,
    /// Only rows brought into view. A word edit removes just its own passage.
    passages: std::collections::HashMap<usize, Option<(DetailReveal, String)>>,
}

/// A session label belongs to a run of consecutive rows in this filtered view.
/// A fight played in more than one session always carries its own explanation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionGroup {
    First,
    Same(Uuid),
    LeftSession,
}

impl SessionGroup {
    pub fn label(self, words: Option<&str>) -> Option<SessionLabel<'_>> {
        match self {
            Self::First => words.map(SessionLabel::Shown),
            Self::Same(_) => words.map(SessionLabel::Grouped),
            Self::LeftSession => Some(SessionLabel::Shown("No session")),
        }
    }
}

impl ListView {
    pub fn session_group(&self, events: &[Event], row: usize) -> SessionGroup {
        let at = |row: usize| events.get(*self.rows.get(row)?);
        let Some((previous, event)) = row.checked_sub(1).and_then(at).zip(at(row)) else {
            return SessionGroup::First;
        };
        if event.sessions().nth(1).is_some() {
            return SessionGroup::First;
        }
        match (previous.own_session(), event.own_session()) {
            (Some(before), Some(now)) if before == now && previous.sessions().nth(1).is_none() => {
                SessionGroup::Same(now)
            }
            (Some(_), None) => SessionGroup::LeftSession,
            _ => SessionGroup::First,
        }
    }

    /// The event at `at` had a word edit: only its own row can come or go, and only while a
    /// search reads its words. One test of that event. When its row stays as it was, the view
    /// stays the same value (the keyboard's row index keeps it, `kit::KeptIndex`); only a row
    /// that comes or goes copies the rows once.
    fn follow(
        view: &mut std::sync::Arc<Self>,
        book: &Book,
        at: usize,
        Filters {
            kind: filter,
            search,
            session,
        }: &Filters,
    ) {
        let keep = matches(*filter, search, *session, &book.events()[at], view.days[at]);
        let place = view.rows.binary_search(&at);
        if place.is_ok() == keep {
            return;
        }
        #[cfg(any(test, feature = "test-support"))]
        ROWS_COPIED.with(|copied| copied.set(copied.get() + view.rows.len()));
        let rows = &mut std::sync::Arc::make_mut(view).rows;
        match place {
            Ok(row) => {
                rows.remove(row);
            }
            Err(row) => rows.insert(row, at),
        }
    }

    fn make(
        book: &Book,
        made: &BookView,
        event_words: Option<&EventWords>,
        Filters {
            kind: filter,
            search,
            session,
        }: &Filters,
    ) -> Self {
        #[cfg(any(test, feature = "test-support"))]
        VIEWS_MADE.with(|made| made.set(made.get() + 1));
        let words = search.trim().to_lowercase();
        // With words, only the events they can match; with none, every event the filters let
        // through, which is the list.
        let candidates = match event_words {
            Some(event_words) if !words.is_empty() => event_words.words.holding_phrase(&words),
            _ => (0..book.events().len()).collect(),
        };
        let rows = candidates
            .into_iter()
            .filter(|&index| {
                matches(
                    *filter,
                    search,
                    *session,
                    &book.events()[index],
                    made.days[index],
                )
            })
            .collect();
        Self {
            flagged: made.flagged.clone(),
            days: made.days.clone(),
            rows,
            now: made.now,
        }
    }
}

/// An event's texts that a search reads.
fn searched_texts(event: &Event, day: u64) -> [std::borrow::Cow<'_, str>; 7] {
    [
        event.label(day).into(),
        event.place.as_str().into(),
        event.notes.as_str().into(),
        event.result.as_str().into(),
        event
            .checks
            .iter()
            .map(|check| check.words.as_str())
            .collect::<Vec<_>>()
            .join("\n")
            .into(),
        event.kind.word().into(),
        if day > 0 {
            format!("Day {day}").into()
        } else {
            "".into()
        },
    ]
}

/// Does this event pass the filters?
fn matches(
    filter: Filter,
    search: &str,
    session: Option<Session>,
    event: &Event,
    day: u64,
) -> bool {
    #[cfg(any(test, feature = "test-support"))]
    EVENTS_TESTED.with(|tested| tested.set(tested.get() + 1));
    if !filter.includes(event.kind) {
        return false;
    }
    if session.is_some_and(|session| !session.includes(event)) {
        return false;
    }
    let search = search.trim().to_lowercase();
    if search.is_empty() {
        return true;
    }
    if let Some(number) = search.strip_prefix("day ")
        && !number.is_empty()
        && number.bytes().all(|digit| digit.is_ascii_digit())
    {
        return day > 0 && number.parse::<u64>() == Ok(day);
    }
    searched_texts(event, day)
        .iter()
        .any(|text| text.to_lowercase().contains(&search))
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Events tested against the filters on this thread: a search tests only those its words
    /// can match.
    static EVENTS_TESTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The same indexed plan targets as Sessions, and the runs that connect events to them.
#[derive(Default)]
pub struct PlanNames {
    pub revision: Option<Uuid>,
    pub targets: std::sync::Arc<splat_session_records::encounters::PlanNames>,
    pub saved_runs: crate::saved_runs::SavedRuns,
    pub saved_runs_revision: Option<design::memo::Revision>,
}

impl PlanNames {
    pub fn set_targets(
        &mut self,
        revision: Option<Uuid>,
        targets: std::sync::Arc<splat_session_records::encounters::PlanNames>,
    ) {
        #[cfg(any(test, feature = "test-support"))]
        PLAN_NAMES_MADE.with(|made| made.set(made.get() + 1));
        self.revision = revision;
        self.targets = targets;
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many times the plan's names were copied from the encounters (row 123, point 4).
    pub static PLAN_NAMES_MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many times a plan line's result was checked against its note's words.
    pub static PLAN_LINE_CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub use super::{SessionLink, choices::Session};

/// One destination for the next draw of the open event.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DetailReveal {
    Length,
    Table,
    Result(u64),
    Notes(usize),
    SavedCheck(usize),
}

/// The order of the sections in Lookup also maps an exact reader position
/// back to its field. Check indices include results outside a shortened trip.
fn passages(event: &Event) -> impl Iterator<Item = (DetailReveal, &str)> {
    std::iter::once((DetailReveal::Notes(0), event.notes.as_str())).chain(
        event
            .checks
            .iter()
            .enumerate()
            .map(|(at, check)| (DetailReveal::SavedCheck(at), check.words.as_str())),
    )
}

fn matching_passage(event: &Event, needle: &str) -> Option<(DetailReveal, String)> {
    if needle.is_empty() {
        return None;
    }
    passages(event).find_map(|(field, text)| {
        let (at, line) = crate::sessions::folder_read::matching_passage(text, needle, 7)?;
        let target = match field {
            DetailReveal::Notes(_) => DetailReveal::Notes(at),
            other => other,
        };
        Some((target, line))
    })
}

pub(crate) fn written_text(
    event: &Event,
    position: Option<usize>,
) -> (String, Option<DetailReveal>) {
    let mut written = String::new();
    let mut target = None;
    let fields = [event.place.as_str(), event.result.as_str()]
        .into_iter()
        .map(|text| (None, text))
        .chain(passages(event).map(|(field, text)| (Some(field), text)));
    for (field, text) in fields.filter(|(_, text)| !text.trim().is_empty()) {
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
    /// The filters, with a revision.
    filters: design::memo::Revised<Filters>,
    /// The list view, by the book's shape and the filters' revision (`ListView`), and the
    /// book's revision it was brought up to.
    pub view: Option<KeptView>,
    /// The book's part of the list view, by the book's shape (`KeptBook`).
    pub book_view: Option<KeptBook>,
    /// The events' words for Search, made when Search first has words (`EventWords`).
    pub event_words: Option<EventWords>,
    pub selected: Option<String>,
    /// A visible event stays in its old search until the selection or filters change.
    held: Option<String>,
    /// Filters relaxed by the most recent Add or event link.
    previous_filters: Option<Filters>,
    pub removals: design::results::FooterIndex<std::path::PathBuf>,
    pub focus_title: bool,
    /// A modal is open over the app (the app's one test, `modal_open`): Ctrl+S waits for it.
    pub modal: bool,
    /// The open event's form opens at its top in the next draw: another event, a link, the page
    /// opened again. Never a filter or a search, which change only the list.
    pub reset_detail: bool,
    pub scroll_to: Option<usize>,
    /// The footer line of the book's newest Add result (`Book::results.acts`, owned by its
    /// event), kept as data across frames (ruling L9): made again only when the store, the book
    /// or the saved-run facts changed.
    pub added_view: design::results::Retained<super::OfEvent, ListAct, AddedInputs>,
    /// The list opens where the story is now, at its end.
    pub opened: bool,
    /// One column: the detail hides the list, so the open event's results end its form.
    pub narrow: bool,
    /// The run open now, whose event must stay while it runs.
    pub open_run: Option<Uuid>,
    /// The DM followed an open fight's status back to the run.
    pub wants_back_to_run: bool,
    /// Filters and the selection belong to one campaign.
    campaign: Option<Uuid>,
    /// The DM asked to open this session's page.
    pub open_session: Option<Uuid>,
    /// The session new events go to looks like an old one, in words.
    pub dated: Option<String>,
    /// The DM is playing that session after all.
    pub play_current: bool,
    /// The last Where suggestions, by the content snapshot and the words in the field.
    pub place_help: Option<(u64, String, PlaceHelp)>,
    /// The DM asked to read this location.
    pub open_place: Option<Uuid>,
    /// The campaign's marked tables, for a journey's encounter checks.
    pub tables: Option<std::sync::Arc<splat_campaign::loot::Sources>>,
    /// Row 123: the campaign's fights and groups by name, for a check result's plan offer.
    pub plan_names: PlanNames,
    /// Show a search match or a check on the next draw of this event.
    pub reveal_detail: Option<(String, DetailReveal)>,
    /// What the DM typed in a journey's checks. The book owns the result.
    pub checks: checks::State,
    /// The sessions the session pickers offer, for the listing they were made from
    /// (`Sessions::notes_revision`): `follow_choices`.
    pub session_choices: super::choices::ChoiceList<Session>,
    pub session_choices_of: Option<u64>,
    /// The events Place after offers, for the book's revision and the sessions' listing.
    pub event_choices: super::choices::ChoiceList<String>,
    pub event_choices_of: Option<(design::memo::Revision, u64)>,
    /// Why Place after refused to move an event, and that event: its owner. It ends at the
    /// event's next Place after or when another event opens (`place_refused`).
    pub place_refused: Option<(String, &'static str)>,
}

impl TimelinePage {
    /// Make the pickers' lists again where what they list changed: the sessions when the
    /// listing moved, the events when the book or the listing moved. Once per change, never
    /// per frame.
    pub fn follow_choices<'a>(
        &mut self,
        listing: u64,
        notes: impl FnOnce() -> Vec<(Uuid, &'a std::path::Path, String)>,
        book: &Book,
    ) {
        if self.session_choices_of != Some(listing) {
            self.session_choices = super::choices::sessions(notes());
            self.session_choices_of = Some(listing);
        }
        let of = (book.revision(), listing);
        if self.event_choices_of == Some(of) {
            return;
        }
        // A word edit keeps the clock and the order. Anything else, including a change
        // of duration, can change the day of every event after it.
        if let Some((seen, old_listing)) = self.event_choices_of
            && listing == old_listing
            && let Some(edits) = book.word_edits_since(seen)
        {
            let shape = book.shape();
            for edit in edits {
                let event = &book.events()[edit.at];
                let label = super::choices::event_label(
                    event,
                    shape.days()[edit.at],
                    &self.session_choices,
                );
                self.event_choices.set_words(&event.id, label);
            }
        } else {
            self.event_choices = super::choices::events(book, &self.session_choices);
        }
        self.event_choices_of = Some(of);
    }
}

/// The same order as the Kind picker.
pub const ADD_KINDS: [Kind; 6] = Kind::ALL;

/// What the DM chose in the Timeline list's message footer, done after the footer is drawn.
#[derive(Clone, Debug, PartialEq)]
pub enum ListAct {
    UndoLinks,
    UpdateLinks,
    UndoRuling,
    UndoChoice,
    UndoRemove,
    OpenMention(Uuid),
    UndoAdd,
    /// `Undo move` of a Place after (`Book::undo_placed`).
    UndoPlace,
    UndoPlanLine,
    File(FileAct),
}

pub enum RestRulingAction {
    Set(bool),
}

impl RestRulingAction {
    pub fn apply(self, book: &mut Book, id: &str) {
        match self {
            Self::Set(restores) => book.set_restores(id, restores),
        }
    }
}

/// The inputs of the Add result's words besides its store: the book's revision (the event's
/// label, its day, its rest ruling) and the saved-run facts' (which fights keep their HP).
type AddedInputs = (design::memo::Revision, design::memo::Revision);

/// A fault of the Timeline: a save that failed, a removal that notes still link to, a flag of
/// the file, or a second timeline file (in the footer). The kind gives the tone.
enum FileFault {
    /// Notes still link to the removed event: the DM checks them.
    Linked(Sentence),
    NotSaved(Sentence),
    /// A line of the file that Splat read its own way (`Line 9: “Day 5” is day 1 in order. …`).
    Flag(Sentence),
    /// Another timeline file in the Timeline's folder.
    Copy,
}

impl Fault for FileFault {
    fn severity(&self) -> Severity {
        match self {
            Self::Linked(_) | Self::Flag(_) | Self::Copy => Severity::NeedsFixing,
            Self::NotSaved(_) => Severity::NotSaved,
        }
    }
    fn cause(&self) -> Sentence {
        match self {
            Self::Linked(words) | Self::NotSaved(words) | Self::Flag(words) => words.clone(),
            Self::Copy => crate::sentence!(
                "Another timeline file exists. Compare its events with Timeline.md before removing either file."
            ),
        }
    }
}

/// Words made elsewhere as text: a file's flag, an error of the system, a result's words that
/// the Timeline builds from the events. The one place this file takes them as a sentence.
#[allow(
    clippy::disallowed_methods,
    reason = "words of a file, of the system or of the events, as text (design::results::STAGED)"
)]
pub fn as_sentence(words: &str) -> Sentence {
    Sentence::outside(words).unwrap_or(crate::sentence!("Something changed."))
}

/// Both pages use the same ruling words, icon and colour.
pub fn long_rest_status(restores: bool) -> Status<'static> {
    Status {
        icon: if restores {
            icons::OK
        } else {
            icons::LONG_REST
        },
        word: if restores {
            "Full starting HP"
        } else {
            "Starting HP unchanged"
        },
        color: if restores {
            colors().document.saved
        } else {
            colors().muted
        },
    }
}

/// The ruling's result in a pane's typed footer, while its rest is the one open: a finished
/// change, so it has the success tone in both directions. It says the ruling now in force, and
/// what it does to the next fight. Both pages draw it from the book's store.
pub fn ruling_line<'f, A: 'static>(
    frame: &'f PaneFrame,
    messages: &mut Messages<'f, A>,
    book: &Book,
    open: &str,
    undo: A,
) {
    let Some(shown) = book.ruling_shown(open) else {
        return;
    };
    messages.kept(shown.outcome(frame, |ruling| {
        let words = if ruling.event().restores {
            crate::sentence!("This long rest counts for starting HP in its session.")
        } else {
            crate::sentence!("This long rest no longer counts for starting HP.")
        };
        Said::new(words)
            .undo(UndoStep::of(Verb::Change, "starting HP").pressed_as(undo))
            .into()
    }));
}

/// Timeline's removal notice: the plan's words, for the removed event's own session, then how
/// many notes still link to it.
fn timeline_removal_words(
    book: &Book,
    removal: &super::Removal,
    mentions: usize,
    session: Option<Uuid>,
    planned: &[(String, bool)],
) -> String {
    let mut words = super::removed_event_words(book, session, removal, planned);
    if mentions > 0 {
        words.push_str(&format!(
            " {} still {} to it.",
            design::count(mentions, "session note", "session notes"),
            if mentions == 1 { "links" } else { "link" }
        ));
    }
    words
}

/// The plan and Timeline show the same deleted event and the same affected notes.
pub fn removal_line<'f, A: 'static>(
    frame: &'f PaneFrame,
    book: &Book,
    shown: design::results::Shown<'_, super::Removal>,
    session: Option<Uuid>,
    planned: &[(String, bool)],
    undo: A,
    open: impl Fn(Uuid) -> A,
) -> design::outcome::KeptLine<'f, A> {
    shown.outcome(frame, |gone| {
        let undo = UndoStep::of(Verb::Delete, gone.label()).pressed_as(undo);
        let words = as_sentence(&timeline_removal_words(
            book,
            gone,
            gone.mentions.len(),
            session,
            planned,
        ));
        if gone.mentions.is_empty() {
            return Said::new(words).undo(undo).into();
        }
        let mut fault = FaultMessage::new(&FileFault::Linked(words));
        for (id, note) in &gone.mentions {
            fault = fault.choice(Choice::named(crate::choice!("Open {}", note), open(*id)));
        }
        KeptOutcome::Fault(fault, undo)
    })
}

/// What a live party rest does to the next fight.
pub const REST_RESTORES_WORDS: &str = "Everyone starts the next fight at full HP in Splat.";

/// The result of every Add: the event, then the session it went to when the DM added it inside
/// one (`Session 1`). A rest that restores HP then says what that does to the next fight, and
/// which saved fights keep their HP.
pub fn added_message(label: &str, session: Option<&str>, restores: Option<Vec<String>>) -> String {
    let to = session.map_or_else(String::new, |session| format!(" to {session}"));
    let mut words = format!("Added “{label}”{to}.");
    if let Some(saved_fights) = restores {
        words.push_str(&format!(" {REST_RESTORES_WORDS}"));
        for name in saved_fights {
            words.push_str(&format!(" {name} keeps its saved HP."));
        }
    }
    words
}

/// A Timeline flag's words. The file line below the warning holds the path, so the words name
/// only the line.
fn flag_words(flag: &splat::content::layout::Flag) -> String {
    flag.message.clone()
}

/// What the DM chose in a file notice in a pane's footer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileAct {
    UndoReload,
    SaveAgain,
}

/// The reload result's Undo: `Undo reload Timeline.md`, the file by the name the app gives it
/// everywhere (`Splat cannot read Timeline.md`), as World's repair form names an unreadable note
/// (`Undo reload Broken.md`, `Undo discard of Broken.md`); a readable note's Undo names the note
/// (a session note, a World note: M0438). A book with no file gives `Undo reload` (M0548).
fn reload_step(book: &Book) -> UndoStep {
    named_step(
        Verb::Reload,
        book.file()
            .0
            .file_name()
            .map(|name| name.to_string_lossy().into_owned()),
    )
}

/// An Undo that names its object, the one place that falls back to the bare verb when there is
/// none (a book with no file, an added event no longer in the book).
fn named_step(verb: Verb, object: Option<String>) -> UndoStep {
    match object.filter(|object| !object.trim().is_empty()) {
        Some(object) => UndoStep::of(verb, object),
        None => UndoStep::verb(verb),
    }
}

/// The file's notices that block nothing, in a pane's typed footer: the reload result with its
/// Undo (from the book's store), then the failed save with `Try to save again`, the flags and a
/// second timeline file. They arrive from outside edits and autosave, so every pane that shows
/// the Timeline's events (the Timeline page, a session's plan) puts them in its footer. `wrap`
/// gives the pane's own press for each file act.
pub fn file_messages<'f, A: 'static>(
    frame: &'f PaneFrame,
    messages: &mut Messages<'f, A>,
    book: &Book,
    wrap: impl Fn(FileAct) -> A,
) {
    if let Some(shown) = book.results.reloaded.get(&book.file()) {
        let undo = wrap(FileAct::UndoReload);
        messages.kept(shown.outcome(frame, |reloaded| {
            KeptOutcome::Notice(
                Notice::new(crate::sentence!(
                    "Reloaded. Your version, with {}, is gone unless you undo.",
                    design::count(reloaded.count(), "event", "events")
                )),
                reload_step(book).pressed_as(undo),
            )
        }));
    }
    if book.unreadable().is_none()
        && let Some(error) = book.retry_message()
    {
        messages.outcome(
            FaultMessage::new(&FileFault::NotSaved(as_sentence(error))).choice(Choice::new(
                MessageChoice::Choice("Try to save again"),
                wrap(FileAct::SaveAgain),
            )),
        );
    }
    // The flags, one warning each, with the file's line (its path, `Edit in Obsidian` and `Show
    // file`) under the last; then a second timeline file with its own line. They are footer
    // messages, so they stay in view over long content and move no row (PR 340's rule), in the
    // footer's height-limited region, which scrolls when they fill it.
    let folder = book.path().and_then(std::path::Path::parent);
    for (at, flag) in book.flags.iter().enumerate() {
        let fault = FaultMessage::new(&FileFault::Flag(as_sentence(&flag_words(flag))));
        messages.outcome(match folder {
            Some(folder) if at + 1 == book.flags.len() => {
                fault.file(FileLine::new(folder, super::FILE).edit().show())
            }
            _ => fault,
        });
    }
    if let Some(copy) = &book.duplicate {
        let fault = FaultMessage::new(&FileFault::Copy);
        let named = copy.parent().zip(copy.file_name());
        messages.outcome(match named {
            Some((folder, name)) => fault.file(
                FileLine::new(folder, name.to_string_lossy().into_owned())
                    .edit()
                    .show(),
            ),
            None => fault,
        });
    }
}

/// Do what the DM chose in a footer's file notice; an Undo acts on the entry its ticket names.
pub fn file_act(book: &mut Book, act: FileAct, ticket: Option<design::results::Ticket>) {
    match act {
        FileAct::UndoReload => {
            if let Some(ticket) = ticket {
                book.undo_reload(ticket);
            }
        }
        FileAct::SaveAgain => book.retry_save(),
    }
}

impl TimelinePage {
    /// Called before routing links and supplying the active campaign's run and plan.
    pub fn follow_campaign(&mut self, campaign: Uuid) -> bool {
        let changed = self.campaign.is_some_and(|old| old != campaign);
        if changed {
            *self = Self::default();
        }
        self.campaign = Some(campaign);
        changed
    }

    /// The list preview and the open action use the same match, once per visible row.
    pub fn hit(&mut self, index: usize, event: &Event) -> Option<(DetailReveal, &str)> {
        let search = self.filters.search.trim();
        if search.is_empty() {
            return None;
        }
        self.view
            .as_mut()?
            .passages
            .entry(index)
            .or_insert_with(|| matching_passage(event, &search.to_lowercase()))
            .as_ref()
            .map(|(target, line)| (*target, line.as_str()))
    }

    pub fn open_match(&mut self, id: String, book: &Book) {
        let target = book
            .position(&id)
            .and_then(|at| self.hit(at, &book.events()[at]))
            .map(|(target, _)| (id.clone(), target));
        self.select(Some(id));
        self.focus_title = false;
        self.reveal_detail = target;
    }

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
            matching_passage(event, &lower)
                .or_else(|| {
                    splat_content::matching::words(&lower)
                        .find_map(|word| matching_passage(event, word))
                })
                .map(|(target, _)| target)
        };
        self.reveal_detail = target.map(|target| (id.to_owned(), target));
    }

    /// The active filters are read-only. The list and its scroll key use this same value.
    pub fn list_filters(&self) -> &Filters {
        &self.filters
    }

    /// A deliberate edit ends the restore offer, even when the DM chose the
    /// same value. Only a reveal can create a new offer.
    pub fn edit_filters(&mut self, edit: impl FnOnce(&mut Filters)) {
        let _ = self.change_filters(edit);
        self.previous_filters = None;
    }

    pub fn can_restore_filters(&self) -> bool {
        self.previous_filters.is_some()
    }

    pub fn restore_filters(&mut self) -> bool {
        let Some(previous) = self.previous_filters.take() else {
            return false;
        };
        let _ = self.change_filters(|filters| *filters = previous);
        true
    }

    /// A new list revision releases the row held for editing. This happens
    /// at the change, so the view and the scroll key always use the same filters.
    fn change_filters(&mut self, edit: impl FnOnce(&mut Filters)) -> Option<Filters> {
        let revision = self.filters.revision();
        let before = (*self.filters).clone();
        self.filters.revise(|filters| {
            edit(filters);
            (*filters != before).into()
        });
        if self.filters.revision() == revision {
            return None;
        }
        self.held = None;
        Some(before)
    }

    /// Opening a link and adding an event relax only filters that hide the destination.
    fn expose(&mut self, id: &str, book: &Book) {
        self.scroll_to = book.position(id);
        if let Some(at) = self.scroll_to {
            let event = &book.events()[at];
            let previous = self.change_filters(|filters| {
                if !filters.kind.includes(event.kind) {
                    filters.kind = Filter::All;
                }
                if filters
                    .session
                    .is_some_and(|session| !session.includes(event))
                {
                    filters.session = None;
                }
                if !matches(
                    Filter::All,
                    &filters.search,
                    None,
                    event,
                    book.shape().days()[at],
                ) {
                    filters.search.clear();
                }
            });
            if self.previous_filters.is_none() {
                self.previous_filters = previous;
            }
        }
    }

    pub fn reveal(&mut self, id: &str, book: &Book) {
        self.expose(id, book);
        self.reset_detail = true;
        self.select(Some(id.to_owned()));
    }

    /// The saved runs and the revision of their facts, from the campaign's encounters. The runs
    /// are listed (`runs`) only when the revision moved: a quiet frame copies none (issue #1041).
    pub fn set_saved_runs(
        &mut self,
        revision: design::memo::Revision,
        runs: impl FnOnce() -> crate::saved_runs::SavedRuns,
    ) {
        if self.plan_names.saved_runs_revision != Some(revision) {
            self.plan_names.saved_runs = runs();
            self.plan_names.saved_runs_revision = Some(revision);
        }
    }

    /// Open `selected`. An Add result stays: it belongs to its event, not to the selection.
    pub fn select(&mut self, selected: Option<String>) {
        if selected != self.selected {
            self.reset_detail = true;
            self.place_refused = None;
        }
        self.selected = selected;
    }

    /// Why Place after last refused to move event `id`, while it is the event's last Place
    /// after (`apply_detail`) and the event stays open.
    pub fn place_refused(&self, id: &str) -> Option<&'static str> {
        self.place_refused
            .as_ref()
            .filter(|(owner, _)| owner == id)
            .map(|(_, reason)| *reason)
    }

    /// The list view for this frame: worked out again only when the book or the filters
    /// changed. Each frame needs only the filters' revision.
    pub fn view(&mut self, book: &Book) -> std::sync::Arc<ListView> {
        let (shape, filters) = (book.shape_revision(), self.filters.revision());
        // The book's part: a new journey title changes its fights' road days only.
        if let Some(kept) = &mut self.book_view
            && kept.shape == shape
            && kept.seen != book.revision()
        {
            match book.word_edits_since(kept.seen) {
                Some(edits) => {
                    for edit in edits.iter().filter(|edit| edit.road) {
                        kept.view.follow_road(book, edit.at);
                    }
                    kept.seen = book.revision();
                }
                None => self.book_view = None,
            }
        }
        if self
            .book_view
            .as_ref()
            .is_some_and(|kept| kept.shape != shape)
        {
            self.book_view = None;
        }
        let made = &self
            .book_view
            .get_or_insert_with(|| KeptBook {
                shape,
                seen: book.revision(),
                view: BookView::make(book),
            })
            .view;
        let searching = !self.filters.search.trim().is_empty();
        let held = self.held.as_deref().and_then(|id| book.position(id));
        let released = self.held != self.selected;
        if released {
            self.held = None;
            if let Some(at) = held
                && let Some(kept) = &mut self.view
                && kept.shape == shape
                && kept.filters == filters
            {
                ListView::follow(&mut kept.view, book, at, &self.filters);
            }
        }
        let held = held.filter(|_| !released);
        // Word edits since the rows were made: only those events' rows can change, and only
        // while a search reads their words.
        if let Some(kept) = &mut self.view
            && kept.shape == shape
            && kept.filters == filters
            && kept.seen != book.revision()
        {
            match book.word_edits_since(kept.seen) {
                Some(edited) => {
                    if searching {
                        EventWords::follow(&mut self.event_words, book, &made.days);
                        for edit in edited {
                            kept.passages.remove(&edit.at);
                            if held != Some(edit.at) {
                                ListView::follow(&mut kept.view, book, edit.at, &self.filters);
                            }
                        }
                    }
                    kept.seen = book.revision();
                }
                None => self.view = None,
            }
        }
        let view = match &self.view {
            Some(kept)
                if kept.shape == shape
                    && kept.filters == filters
                    && kept.seen == book.revision() =>
            {
                kept.view.clone()
            }
            _ => {
                if searching {
                    EventWords::follow(&mut self.event_words, book, &made.days);
                }
                let mut view = std::sync::Arc::new(ListView::make(
                    book,
                    made,
                    self.event_words.as_ref(),
                    &self.filters,
                ));
                if let Some(at) = held
                    && let Err(row) = view.rows.binary_search(&at)
                {
                    std::sync::Arc::make_mut(&mut view).rows.insert(row, at);
                }
                self.view = Some(KeptView {
                    passages: Default::default(),
                    shape,
                    filters,
                    seen: book.revision(),
                    view: view.clone(),
                });
                view
            }
        };
        if self.held.is_none()
            && self.filtered()
            && let Some(id) = &self.selected
            && book
                .position(id)
                .is_some_and(|at| view.rows.binary_search(&at).is_ok())
        {
            self.held = Some(id.clone());
        }
        view
    }

    /// The road day of the fight `id` (`Day 2 · Travel`), as of the last `view`.
    pub fn road(&self, id: &str) -> Option<&str> {
        self.book_view
            .as_ref()
            .and_then(|kept| kept.view.road.get(id))
            .map(String::as_str)
    }

    pub fn reopen(&mut self) {
        // Lookup can request a passage before the first frame back on Timeline.
        self.reveal_detail.take_if(|(_, target)| {
            !matches!(target, DetailReveal::Notes(_) | DetailReveal::SavedCheck(_))
        });
    }

    /// A row's words: its title, its second line with each status part's span and tint, the
    /// flag of a day heading written out of order, and its accessible name.
    pub fn row_words(
        &self,
        event: &Event,
        day: u64,
        session: Option<SessionLabel<'_>>,
        written_as: Option<u64>,
        on_road: Option<&str>,
    ) -> RowWords {
        let title = event.label(day);
        let open = event.run.is_some() && event.run == self.open_run;
        let summary = super::played_fight_summary(event, open);
        let mut detail = event.summary_with_result(
            match session {
                Some(SessionLabel::Shown(label)) => Some(label),
                _ => None,
            },
            &summary,
        );
        // Round 27 FE10: a fight on the road says its day of the journey, as its plan row does.
        if let Some(on_road) = on_road {
            if !detail.is_empty() {
                detail.push_str(" · ");
            }
            detail.push_str(on_road);
        }
        // A row keeps its date when its neighbours scroll out of view.
        if event.kind != Kind::Day && day > 0 {
            detail = if detail.is_empty() {
                format!("Day {day}")
            } else {
                format!("Day {day} · {detail}")
            };
        }
        // The ruling is a status, in its own colour, as on the plan row and in the detail.
        let mut ruling = None;
        if event.kind == Kind::LongRest {
            if !detail.is_empty() {
                detail.push_str(" · ");
            }
            let counts = event.own_session().is_some() && event.restores;
            let status = long_rest_status(counts);
            ruling = Some((detail.len(), RowTint::Ruling(counts)));
            detail.push_str(&format!("{} {}", status.icon, status.word));
        }
        // Round 26 FG4, FD7: a length the clock cannot count is a warning part, in its colour.
        let mut spans = Vec::new();
        let warning = event.time_warning();
        if let Some(warning) = &warning
            && let Some(start) = detail.find(warning.as_str())
        {
            spans.push((start..start + warning.len(), RowTint::Warning));
        }
        if let Some((start, tint)) = ruling {
            spans.push((start..detail.len(), tint));
        }
        // A day heading written out of order keeps its Day icon and says what it was written as.
        let flag = written_as.map(|day| format!("Written as Day {day}"));
        let mut name = if detail.is_empty() {
            title.clone()
        } else {
            format!("{title} · {detail}")
        };
        if let Some(SessionLabel::Grouped(label)) = session {
            name.push_str(&format!(" · {label}"));
        }
        if let Some(flag) = &flag {
            name.push_str(&format!(" · {flag}"));
        }
        RowWords {
            title,
            detail,
            spans,
            flag,
            name,
            open,
            summary,
            warning: warning.is_some(),
        }
    }

    /// The same words on two events have the same answer while the index stands.
    pub fn place_help_of(
        &mut self,
        place: &str,
        index: Option<&crate::lookup::ContentIndex>,
    ) -> PlaceHelp {
        let Some(index) = index else {
            return PlaceHelp::None;
        };
        let place = place.trim();
        if place.is_empty() {
            return PlaceHelp::None;
        }
        if let Some((seen, words, hint)) = &self.place_help
            && *seen == index.generation()
            && words == place
        {
            return hint.clone();
        }
        let lower = place.to_lowercase();
        let hint = if let Some(entry) = index.place_named(&lower) {
            PlaceHelp::Exact(entry.id, entry.name.clone())
        } else {
            let names: Vec<_> = index
                .place_suggestions(&lower)
                .take(5)
                .map(str::to_owned)
                .collect();
            if names.is_empty() {
                PlaceHelp::None
            } else {
                PlaceHelp::Close(names)
            }
        };
        self.place_help = Some((index.generation(), place.to_owned(), hint.clone()));
        hint
    }

    /// The header's words after `Timeline`: the count of events (and how many show while a filter
    /// or a search hides some) and the clock, once a day sets it.
    pub fn header_context(&mut self, book: &Book) -> String {
        if book.events().is_empty() {
            return String::new();
        }
        // The clock shows once a day sets it; before that, there is nothing to name.
        let view = self.view(book);
        let now = view
            .now
            .map_or_else(String::new, |now| format!(" · Now: {}", clock_words(now)));
        format!(
            "{}{now}",
            if self.filtered() {
                let shown = view.rows.len();
                format!(
                    "{} of {}",
                    if shown == 0 {
                        "0".into()
                    } else {
                        design::count(shown, "", "")
                    },
                    design::count(book.events().len(), "event", "events")
                )
            } else {
                design::count(book.events().len(), "event", "events")
            },
        )
    }

    /// Whether a filter, a search or a session hides some events.
    pub fn filtered(&self) -> bool {
        self.filters.kind != Filter::All
            || !self.filters.search.trim().is_empty()
            || self.filters.session.is_some()
    }

    /// `Show all events`: the filters, the search and the session filter clear.
    pub fn show_all(&mut self) {
        self.edit_filters(|filters| *filters = Filters::default());
    }

    /// An event the DM just added (with the buttons or `Start with day 1`): it opens, its Title
    /// takes the keyboard, and its result keeps its Undo until the next act on it.
    pub fn record_added(&mut self, id: String, book: &mut Book) {
        self.expose(&id, book);
        self.select(Some(id.clone()));
        self.focus_title = true;
        // The Timeline page finds its add by its event (`added_shown`), not by a ticket.
        let _ticket = book.record_added(&id);
    }

    /// What the DM chose in the list's message footer, done after the footer is drawn: an Undo
    /// acts on the entry its ticket names.
    pub fn footer_act(
        &mut self,
        press: design::outcome::Press<ListAct>,
        book: &mut Book,
        notes: &mut crate::sessions::page::Sessions,
        offer: Option<crate::sessions::page::LinkOffer>,
    ) {
        match press.id {
            ListAct::UndoLinks => {
                if let Some(ticket) = press.ticket {
                    notes.undo_event_link_update(ticket);
                }
            }
            ListAct::UpdateLinks => {
                if let Some(offer) = offer {
                    notes.accept_event_link_offer(offer);
                }
            }
            ListAct::UndoChoice => {
                if let Some(ticket) = press.ticket {
                    book.undo_choice(ticket);
                }
            }
            ListAct::UndoRuling => {
                if let Some(ticket) = press.ticket {
                    book.undo_restores(ticket);
                }
            }
            ListAct::OpenMention(target) => self.open_session = Some(target),
            ListAct::UndoRemove => {
                if let Some(ticket) = press.ticket
                    && let Some(shown) = book.results.removal.get_by(&ticket)
                    && let reopen = shown.value().reopen
                    && let Some(id) = book.undo_remove(ticket)
                    && reopen
                {
                    self.scroll_to = book.position(&id);
                    self.select(Some(id));
                }
            }
            ListAct::UndoAdd => {
                if let Some(ticket) = press.ticket
                    && let Some(id) = book.undo_added(&ticket)
                    && self.selected.as_deref() == Some(id.as_str())
                {
                    self.select(None);
                }
            }
            ListAct::UndoPlace => {
                if let Some(ticket) = press.ticket
                    && let Some(id) = book.undo_placed(ticket)
                {
                    self.scroll_to = book.position(&id);
                }
            }
            ListAct::UndoPlanLine => {
                // Row 123: a refused Undo stays on its entry, which both readers show.
                if let Some(ticket) = press.ticket {
                    notes.undo_plan_line(ticket);
                }
            }
            ListAct::File(act) => file_act(book, act, press.ticket),
        }
    }

    /// The Timeline page's footer messages for this frame (`list_pane`), `width` wide.
    pub fn list_messages<'f>(
        &mut self,
        frame: &'f PaneFrame,
        event: &PaneFrame,
        book: &Book,
        notes: &mut crate::sessions::page::Sessions,
        open: Option<&str>,
        offer: Option<&crate::sessions::page::LinkOffer<()>>,
    ) -> Messages<'f, ListAct> {
        let mut messages = Messages::new();
        // Row 123: the plan line's result, or its refused Undo's answer, from the one store the
        // Session plan reads too.
        for line in notes.plan_line_lines(
            frame,
            if open.is_some() { event } else { frame },
            ListAct::UndoPlanLine,
        ) {
            messages.kept(line);
        }
        if let Some(offer) = offer {
            messages.outcome(offer.notice(ListAct::UpdateLinks));
        }
        if let Some(id) = open {
            if let Some(line) = notes.event_link_line(id, frame, ListAct::UndoLinks) {
                messages.kept(line);
            }
            if let Some(problem) = notes.event_link_problem(id) {
                messages.outcome(design::outcome::Outcome::Refused(as_sentence(problem)));
            }
            ruling_line(frame, &mut messages, book, id, ListAct::UndoRuling);
            if let Some(shown) = book.choice_shown(id)
                && let Some(choice) = shown.value().choice()
            {
                let field = choice.field();
                messages.kept(shown.outcome(frame, |act| {
                    Said::new(crate::sentence!("Changed {} for “{}”.", field, act.label()))
                        .undo(UndoStep::of(Verb::Change, field).pressed_as(ListAct::UndoChoice))
                        .into()
                }));
            }
        }
        file_messages(frame, &mut messages, book, ListAct::File);
        let rows = self
            .removals
            .positions(&book.results.removal, book.file().0);
        for shown in book.results.removal.visible(frame, &rows) {
            let session = shown.value().event().own_session();
            messages.kept(removal_line(
                frame,
                book,
                shown,
                session,
                &[],
                ListAct::UndoRemove,
                ListAct::OpenMention,
            ));
        }
        // Each kept Place after (`Placed`): the book ends one at the next act on its event or a
        // change of the order. Its Undo names the event, as the plan's moves do.
        for shown in book.placed_shown() {
            messages.kept(shown.outcome(frame, |placed| {
                Said::new(crate::sentence!("Moved “{}”.", placed.label()))
                    .undo(
                        UndoStep::of(Verb::Move, placed.label().to_owned())
                            .pressed_as(ListAct::UndoPlace),
                    )
                    .into()
            }));
        }
        // The newest Add result (the book ends one at the next act on its event, or when the
        // file changes it): its kept line, made again only when the store, the book or the
        // saved-run facts changed.
        let inputs = (
            book.revision(),
            self.plan_names
                .saved_runs_revision
                .unwrap_or_else(|| book.revision()),
        );
        let saved_runs = &self.plan_names.saved_runs;
        let added = open
            .and_then(|id| {
                book.event_act(id)
                    .filter(|shown| shown.value().is_added())
                    .map(|_| book.of_event(id))
            })
            .or_else(|| book.added_shown());
        let projection = added.as_ref().map(|owner| {
            self.added_view
                .refresh(&book.results.acts, owner, inputs, |shown| {
                    let id = shown.value().id();
                    let at = book.position(id);
                    let label = at.map(|at| book.events()[at].label(book.shape().days()[at]));
                    let restores = at
                        .map(|at| &book.events()[at])
                        .filter(|event| {
                            event.kind == Kind::LongRest
                                && event.restores
                                && event.own_session().is_some()
                        })
                        .map(|event| {
                            super::fights_that_keep_hp(
                                book.events(),
                                event.own_session(),
                                saved_runs,
                            )
                        });
                    let event = shown.value().event();
                    let to = event
                        .own_session()
                        .and_then(|id| self.session_choices.get(&Session::Named(id)))
                        .map(|session| short_session(&session.words).to_owned());
                    let words =
                        added_message(label.as_deref().unwrap_or(""), to.as_deref(), restores);
                    let words = as_sentence(&words);
                    // The Undo names the added event, as its words do.
                    Said::new(words)
                        .undo(named_step(Verb::Add, label).pressed_as(ListAct::UndoAdd))
                        .into()
                })
        });
        if let Some((owner, projection)) = added.as_ref().zip(projection)
            && let Ok(Some(line)) = book.results.acts.present(frame, projection, owner, inputs)
        {
            messages.kept(line);
        }
        if book.merged_outside {
            messages.outcome(Notice::new(crate::sentence!(
                "Timeline.md also changed outside Splat. Both changes are kept."
            )));
        }
        messages
    }

    /// One press can change the event in exactly one way.
    pub fn apply_detail(
        &mut self,
        book: &mut Book,
        notes: &mut crate::sessions::page::Sessions,
        id: &str,
        action: DetailAct,
    ) {
        let id = id.to_owned();
        if book.position(&id).is_none() {
            return;
        }
        match action {
            DetailAct::Checks(act) => {
                let sources = self.tables.clone();
                let tables = sources.as_ref().map_or(&[][..], |sources| &sources.tables);
                self.checks.clear_problem();
                // Row 123: `Plan “<name>”` writes the plan of the journey's session, by the plan's
                // own act; its result and Undo are in the list's footer.
                if let checks::Act::Plan(chosen) = &act {
                    if let Err(words) =
                        notes.plan_from_timeline(book, &id, chosen, &self.plan_names)
                    {
                        self.checks.failed(&act, words);
                    }
                } else {
                    match checks::apply(book, &id, &act, tables) {
                        Ok(true) => {
                            self.reveal_detail = match &act {
                                checks::Act::Start
                                    if book.position(&id).is_some_and(|at| {
                                        book.events()[at].duration.trim().is_empty()
                                    }) =>
                                {
                                    Some(DetailReveal::Length)
                                }
                                checks::Act::Start => Some(DetailReveal::Table),
                                checks::Act::Roll(_, roll) => {
                                    roll.offsets().first().copied().map(DetailReveal::Result)
                                }
                                _ => None,
                            }
                            .map(|target| (id.clone(), target));
                        }
                        Ok(false) => {}
                        Err(error) => self.checks.failed(&act, error),
                    }
                }
            }
            DetailAct::Ruling(action) => action.apply(book, &id),
            DetailAct::Place(place) => match book.place_with_undo(&id, &place) {
                Ok(()) => {
                    self.place_refused = None;
                    self.scroll_to = book.position(&id);
                }
                Err(reason) => self.place_refused = Some((id.clone(), reason)),
            },
            DetailAct::Remove => {
                book.remove_linked(
                    &id,
                    notes.mentioning(&id).to_vec(),
                    self.selected.as_deref() == Some(&id),
                );
                // A row's Delete can remove another event than the open one, which stays open.
                if self.selected.as_deref() == Some(id.as_str()) {
                    self.select(None);
                }
            }
        }
    }
}

/// A single object action. Field edits go through `Book::replace_text`.
pub enum DetailAct {
    Remove,
    Place(super::Place),
    Checks(checks::Act),
    Ruling(RestRulingAction),
}

/// Short cause in the form. The file notice carries the explanation and its actions.
pub fn saving_blocked(book: &Book) -> Option<&'static str> {
    if book.unreadable().is_some() {
        Some("Splat cannot read Timeline.md.")
    } else if book.conflict() {
        Some("Timeline.md changed on disk.")
    } else {
        book.error.as_ref().map(|error| error.cause)
    }
}

/// The open event's save state's four words, in the room of the widest: Saved, Saving…,
/// Unsaved and Saving blocked.
pub fn saving_states() -> [Status<'static>; 4] {
    use crate::design::save_row::SaveWord;
    let c = colors();
    [
        Status {
            icon: icons::OK,
            word: SaveWord::Saved.words(),
            color: c.document.clean,
        },
        Status {
            icon: icons::BUSY,
            word: SaveWord::Saving.words(),
            color: c.muted,
        },
        Status {
            icon: icons::WARN,
            word: SaveWord::Unsaved.words(),
            color: c.document.external,
        },
        Status {
            icon: icons::WARN,
            word: "Saving blocked",
            color: c.document.external,
        },
    ]
}

/// Which of `saving_states` the event `id` is in now.
pub fn saving_now(book: &Book, id: &str) -> usize {
    let unsaved = book.event_unsaved(id);
    if book.length.pending(id) {
        2
    } else if saving_blocked(book).is_some() {
        if unsaved { 2 } else { 3 }
    } else if unsaved {
        1
    } else {
        0
    }
}

/// What the typed place of an event could be (`TimelinePage::place_help_of`).
#[derive(Clone)]
pub enum PlaceHelp {
    None,
    /// The one location it names, by its first name: a link reads it.
    Exact(Uuid, String),
    /// Up to five names that contain it: a link puts one in the field.
    Close(Vec<String>),
}

/// A grouped row keeps its session in its accessible name.
#[derive(Clone, Copy)]
pub enum SessionLabel<'a> {
    Shown(&'a str),
    Grouped(&'a str),
}

/// A row's words (`TimelinePage::row_words`).
pub struct RowWords {
    pub title: String,
    /// The second line; empty when the row has none.
    pub detail: String,
    /// Byte ranges of `detail` with their own tint, in order.
    pub spans: Vec<(std::ops::Range<usize>, RowTint)>,
    /// `Written as Day 5`, after a day heading written out of order.
    pub flag: Option<String>,
    /// The row's accessible name: its title and its second line.
    pub name: String,
    /// The run of this fight is open: its result is a link back to the run.
    pub open: bool,
    /// The played fight's result and last round (the open run's link words).
    pub summary: String,
    /// The length cannot be counted: the row's hover says how to write it.
    pub warning: bool,
}

/// A status part's tint on a row's second line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowTint {
    /// A length the clock cannot count.
    Warning,
    /// A long rest's ruling: everyone at full, or not.
    Ruling(bool),
}

impl RowTint {}

/// The session's number alone. The row's own title is the event's.
pub fn short_session(label: &str) -> &str {
    label.split(':').next().unwrap_or(label)
}

/// The kind's word before the open event's title, after its icon: none for a day or an untitled
/// event, whose label already says its kind, so the header says the kind once.
pub fn header_kind(event: &Event) -> &'static str {
    if event.kind == Kind::Day || event.own_title().is_none() {
        ""
    } else {
        event.kind.word()
    }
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
        // Only the filtered predecessor matters, including when it is off screen.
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
        assert_eq!(event.label(1), "Rest at the mill");
        // Round 28 FL8, FN3, FH7: the plan gives a new event its kind as its title. The header,
        // the label and the row's second line then say the kind once.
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
        timeline_removal_words(book, gone, mentions, gone.event().own_session(), &[])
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
        let same = fight(here, "Held the bridge, round 1");
        // A fight of the same name in another session is not "the other" one.
        let other = fight(elsewhere, "Round 3");
        book.remove(&paused);
        assert_eq!(
            removed_words(&book, 0),
            "Deleted “Bridge Ambush” (Round 2 · Paused). The other “Bridge Ambush” and its result stay."
        );
        // The notes that still link to it stay last.
        assert_eq!(
            removed_words(&book, 2),
            "Deleted “Bridge Ambush” (Round 2 · Paused). The other “Bridge Ambush” and its result \
             stay. 2 session notes still link to it."
        );
        assert_eq!(
            removed_words(&book, 1),
            "Deleted “Bridge Ambush” (Round 2 · Paused). The other “Bridge Ambush” and its result \
             stay. 1 session note still links to it."
        );
        let walked = splat_session_records::walks::rows_walked();
        book.edit_event(&same, |event| event.title = "Ford".into());
        assert_eq!(
            removed_words(&book, 0),
            "Deleted “Bridge Ambush” (Round 2 · Paused)."
        );
        book.edit_event(&same, |event| event.title = "Bridge Ambush".into());
        assert!(removed_words(&book, 0).contains("and its result stay"));
        assert_eq!(
            splat_session_records::walks::rows_walked(),
            walked,
            "the receipt follows title edits without rescanning the session"
        );
        // The session comes from the removed event: the one in the other session stands alone.
        crate::timeline::press_footer_undo(&mut book, crate::timeline::TestUndo::Remove);
        book.remove(&other);
        assert_eq!(
            removed_words(&book, 0),
            "Deleted “Bridge Ambush” (Round 3 · Paused)."
        );
    }

    /// An event with no session has no "other" event of its name: the sentence is left out.
    #[test]
    fn iter12_c2_removal_without_a_session_names_no_other_event() {
        let mut book = Book::default();
        let mut fight = |result: &str| {
            let id = book.add(Kind::Encounter, None);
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
        let paused = fight("Round 2");
        fight("Held the bridge, round 1");
        book.remove(&paused);
        assert_eq!(
            removed_words(&book, 1),
            "Deleted “Bridge Ambush” (Round 2 · Paused). 1 session note still links to it."
        );
    }

    /// The list footer's lines, as the page shows them under the list.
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

    /// The Undo of the footer line whose Undo has this label, pressed.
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

    /// The Add result belongs to its event, in the book (`Book::results.acts`): no clock, no
    /// selection and no change of another event ends it. The next act on the event (an edit in
    /// Splat), a change of the event in the file, or its loss ends it; Undo checks the event in
    /// the file at the press and refuses, with why, when it changed there. Unchanged frames
    /// build the kept line no more.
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
        // No timer ends it: an Undo stays until the next act on its object.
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
        // Another event opened leaves it: it is A's, not the selection's.
        page.select(Some(b.clone()));
        assert_eq!(
            shows(&mut page, &book, &mut notes),
            (true, true),
            "another selection keeps A's result"
        );
        // A change of the file: B's leaves A's result; A's own ends it.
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
        // An edit of A in the file that Splat has not read yet: the Undo looks at the file at
        // the press, refuses with why, and A keeps the new words.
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
        // The next act on A in Splat (its title) ends its result; its removal ends it too.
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
        assert!(
            book.results.acts.get(&book.of_event(&a4)).is_none(),
            "a removal of A ends its result"
        );
        // An Undo that finds A as the add left it removes A, and only A.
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
        // M0548: the reload result's Undo names its file as the app does everywhere, with its
        // extension.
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

    /// A closed long rest's row says the ruling in force, either way, after its label.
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
            let words = TimelinePage::default().row_words(&event, 0, None, None, None);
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
            event.set_own_session(None);
            let words = TimelinePage::default().row_words(&event, 0, None, None, None);
            assert!(words.name.contains("Starting HP unchanged"));
        }
    }

    /// Dates stay with each row when the list scrolls or its filters change.
    #[test]
    fn day_stays_with_the_event_in_every_view() {
        for filtered in [false, true] {
            let mut book = Book::default();
            book.add(Kind::ShortRest, None);
            let event = book.events_mut().remove(0);
            let detail = event.summary_with_result(None, "");
            let expected_detail = if detail.is_empty() {
                "Day 1".into()
            } else {
                format!("Day 1 · {detail}")
            };
            let expected = format!("{} · {expected_detail}", event.label(1));
            let mut page = TimelinePage::default();
            if filtered {
                page.edit_filters(|filters| filters.kind = Filter::Rests);
            }
            assert_eq!(page.row_words(&event, 1, None, None, None).name, expected);
        }
    }

    /// iter-23-S FL1: each direction of a rest's ruling says the ruling now in force in the list's
    /// footer, while its rest is open, and its Undo puts the ruling back.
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

    /// Review of PR 334: the list view is worked out once for an unchanged book and filters (the
    /// count is inside `ListView::make`); a change of the filters works it out again, once.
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

    /// #979: a search tests only the events its words can match. Books of 300 and of 30,000
    /// events (the design size) that differ only in events the words do not match test the same
    /// events and list the same rows; with no words, the filters list every event.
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
            // Review R3: the DM types in an event's title beside the list. With Search empty,
            // nothing is indexed; with words, the edited event is found by its new words and
            // the index is not made again.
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

    /// Review of PR 340: a removal that notes link to keeps its warning when the DM opens
    /// another campaign's Timeline, works there, and comes back. B shows no Undo of A's removal
    /// (review of PR 720), and B's file is not touched by A's Undo.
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
        // Campaign B: its own Timeline, and a day added there.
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
        // Back to A: the removal and its warning are still A's.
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
