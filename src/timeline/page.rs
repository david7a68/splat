#![allow(deprecated)]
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

#[derive(Clone)]
pub struct ListView {
    pub flagged: std::sync::Arc<std::collections::HashMap<String, u64>>,
    pub days: std::sync::Arc<Vec<u64>>,
    pub rows: Vec<usize>,
    pub now: Option<u64>,
}

pub struct BookView {
    flagged: std::sync::Arc<std::collections::HashMap<String, u64>>,
    days: std::sync::Arc<Vec<u64>>,
    road: std::collections::HashMap<String, String>,
    now: Option<u64>,
}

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
            flagged: std::sync::Arc::new(book.days_written.clone()),
            days: std::sync::Arc::new(shape.days().to_vec()),
            road: super::road_days(book.events()),
            now: shape.now(),
        }
    }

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

pub struct EventWords {
    seen: design::memo::Revision,
    texts: Vec<[Box<str>; 7]>,
    words: splat_content::matching::LiteralIndex,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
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

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Filters {
    pub kind: Filter,
    pub search: String,
    pub session: Option<Session>,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static VIEWS_MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub static ROWS_COPIED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub struct KeptView {
    shape: design::memo::Revision,
    filters: design::memo::Revision,
    seen: design::memo::Revision,
    view: std::sync::Arc<ListView>,
    passages: std::collections::HashMap<usize, Option<(DetailReveal, String)>>,
}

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
    static EVENTS_TESTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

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
    pub static PLAN_NAMES_MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub static PLAN_LINE_CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub use super::{SessionLink, choices::Session};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DetailReveal {
    Length,
    Table,
    Result(u64),
    Notes(usize),
    SavedCheck(usize),
}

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
    filters: design::memo::Revised<Filters>,
    pub view: Option<KeptView>,
    pub book_view: Option<KeptBook>,
    pub event_words: Option<EventWords>,
    pub selected: Option<String>,
    held: Option<String>,
    previous_filters: Option<Filters>,
    pub removals: design::results::FooterIndex<std::path::PathBuf>,
    pub focus_title: bool,
    pub modal: bool,
    pub reset_detail: bool,
    pub scroll_to: Option<usize>,
    pub added_view: design::results::Retained<super::OfEvent, ListAct, AddedInputs>,
    pub opened: bool,
    pub narrow: bool,
    pub wants_back_to_run: bool,
    campaign: Option<Uuid>,
    pub open_session: Option<Uuid>,
    pub dated: Option<String>,
    pub play_current: bool,
    pub place_help: Option<(u64, String, PlaceHelp)>,
    pub open_place: Option<Uuid>,
    pub tables: Option<std::sync::Arc<splat_campaign::loot::Sources>>,
    pub plan_names: PlanNames,
    pub reveal_detail: Option<(String, DetailReveal)>,
    pub checks: checks::State,
    pub session_choices: super::choices::ChoiceList<Session>,
    pub session_choices_of: Option<u64>,
    pub event_choices: super::choices::ChoiceList<String>,
    pub event_choices_of: Option<(design::memo::Revision, u64)>,
    pub place_refused: Option<(String, &'static str)>,
}

impl TimelinePage {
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

pub const ADD_KINDS: [Kind; 6] = Kind::ALL;

#[derive(Clone, Debug, PartialEq)]
pub enum ListAct {
    UndoLinks,
    UpdateLinks,
    UndoRuling,
    UndoChoice,
    UndoRemove,
    OpenMention(Uuid),
    UndoAdd,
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

type AddedInputs = (design::memo::Revision, design::memo::Revision);

enum FileFault {
    Linked(Sentence),
    NotSaved(Sentence),
    Flag(Sentence),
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

#[allow(
    clippy::disallowed_methods,
    reason = "words of a file, of the system or of the events, as text (design::results::STAGED)"
)]
pub fn as_sentence(words: &str) -> Sentence {
    Sentence::outside(words).unwrap_or(crate::sentence!("Something changed."))
}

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

fn timeline_removal_words(removal: &super::EventAct, mentions: usize) -> String {
    let mut words = super::removed_event_words(removal);
    if mentions > 0 {
        words.push_str(&format!(
            " {} still {} to it.",
            design::count(mentions, "session note", "session notes"),
            if mentions == 1 { "links" } else { "link" }
        ));
    }
    words
}

pub fn removal_line<'f, A: 'static>(
    frame: &'f PaneFrame,
    shown: design::results::Shown<'_, super::EventAct>,
    undo: A,
    open: impl Fn(Uuid) -> A,
) -> design::outcome::KeptLine<'f, A> {
    shown.outcome(frame, |gone| {
        let undo = UndoStep::of(Verb::Delete, gone.label()).pressed_as(undo);
        let mentions = gone.removal().map_or(&[][..], |removal| &removal.mentions);
        let words = as_sentence(&timeline_removal_words(gone, mentions.len()));
        if mentions.is_empty() {
            return Said::new(words).undo(undo).into();
        }
        let mut fault = FaultMessage::new(&FileFault::Linked(words));
        for (id, note) in mentions {
            fault = fault.choice(Choice::named(crate::choice!("Open {}", note), open(*id)));
        }
        KeptOutcome::Fault(fault, undo)
    })
}

pub const REST_RESTORES_WORDS: &str = "Everyone starts the next fight at full HP in Splat.";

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

fn flag_words(flag: &splat::content::layout::Flag) -> String {
    flag.message.clone()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileAct {
    UndoReload,
    SaveAgain,
}

fn reload_step(book: &Book) -> UndoStep {
    named_step(
        Verb::Reload,
        book.file()
            .0
            .file_name()
            .map(|name| name.to_string_lossy().into_owned()),
    )
}

fn named_step(verb: Verb, object: Option<String>) -> UndoStep {
    match object.filter(|object| !object.trim().is_empty()) {
        Some(object) => UndoStep::of(verb, object),
        None => UndoStep::verb(verb),
    }
}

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
    pub fn follow_campaign(&mut self, campaign: Uuid) -> bool {
        let changed = self.campaign.is_some_and(|old| old != campaign);
        if changed {
            *self = Self::default();
        }
        self.campaign = Some(campaign);
        changed
    }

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

    pub fn list_filters(&self) -> &Filters {
        &self.filters
    }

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

    pub fn select(&mut self, selected: Option<String>) {
        if selected != self.selected {
            self.reset_detail = true;
            self.place_refused = None;
        }
        self.selected = selected;
    }

    pub fn place_refused(&self, id: &str) -> Option<&'static str> {
        self.place_refused
            .as_ref()
            .filter(|(owner, _)| owner == id)
            .map(|(_, reason)| *reason)
    }

    pub fn view(&mut self, book: &Book) -> std::sync::Arc<ListView> {
        let (shape, filters) = (book.shape_revision(), self.filters.revision());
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

    pub fn road(&self, id: &str) -> Option<&str> {
        self.book_view
            .as_ref()
            .and_then(|kept| kept.view.road.get(id))
            .map(String::as_str)
    }

    pub fn reopen(&mut self) {
        self.reveal_detail.take_if(|(_, target)| {
            !matches!(target, DetailReveal::Notes(_) | DetailReveal::SavedCheck(_))
        });
    }

    pub fn row_words(
        &self,
        book: &Book,
        event: &Event,
        day: u64,
        session: Option<SessionLabel<'_>>,
        written_as: Option<u64>,
        on_road: Option<&str>,
    ) -> RowWords {
        let title = event.label(day);
        let status = book.fight_status(event, &self.plan_names.saved_runs);
        let open = matches!(status, super::FightStatus::Live(_));
        let summary = status.summary(false);
        let mut detail = event.summary_with_result(
            match session {
                Some(SessionLabel::Shown(label)) => Some(label),
                _ => None,
            },
            &summary,
        );
        if let Some(on_road) = on_road {
            if !detail.is_empty() {
                detail.push_str(" · ");
            }
            detail.push_str(on_road);
        }
        if event.kind != Kind::Day && day > 0 {
            detail = if detail.is_empty() {
                format!("Day {day}")
            } else {
                format!("Day {day} · {detail}")
            };
        }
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

    pub fn header_context(&mut self, book: &Book) -> String {
        if book.events().is_empty() {
            return String::new();
        }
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

    pub fn filtered(&self) -> bool {
        self.filters.kind != Filter::All
            || !self.filters.search.trim().is_empty()
            || self.filters.session.is_some()
    }

    pub fn show_all(&mut self) {
        self.edit_filters(|filters| *filters = Filters::default());
    }

    pub fn record_added(&mut self, id: String, book: &mut Book) {
        self.expose(&id, book);
        self.select(Some(id.clone()));
        self.focus_title = true;
        let _ticket = book.record_added(&id);
    }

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
            ListAct::UndoChoice | ListAct::UndoRuling => {
                if let Some(ticket) = press.ticket {
                    book.undo(&ticket);
                }
            }
            ListAct::OpenMention(target) => self.open_session = Some(target),
            ListAct::UndoRemove => {
                if let Some(ticket) = press.ticket
                    && let Some(shown) = book.results.acts.get_by(&ticket)
                    && let reopen = shown.value().removal().is_some_and(|gone| gone.reopen)
                    && let Some(id) = book.undo(&ticket)
                    && reopen
                {
                    self.scroll_to = book.position(&id);
                    self.select(Some(id));
                }
            }
            ListAct::UndoAdd => {
                if let Some(ticket) = press.ticket
                    && let Some(id) = book.undo(&ticket)
                    && self.selected.as_deref() == Some(id.as_str())
                {
                    self.select(None);
                }
            }
            ListAct::UndoPlace => {
                if let Some(ticket) = press.ticket
                    && let Some(id) = book.undo(&ticket)
                {
                    self.scroll_to = book.position(&id);
                }
            }
            ListAct::UndoPlanLine => {
                if let Some(ticket) = press.ticket {
                    notes.undo_plan_line(ticket);
                }
            }
            ListAct::File(act) => file_act(book, act, press.ticket),
        }
    }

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
        let acts = &book.results.acts;
        let rows = self.removals.get(acts.revision(), book.file().0, || {
            acts.positions(&book.file().0)
                .filter(|(_, shown)| shown.value().removal().is_some())
                .map(|(position, _)| position)
                .collect()
        });
        for shown in acts.visible(frame, &rows) {
            messages.kept(removal_line(
                frame,
                shown,
                ListAct::UndoRemove,
                ListAct::OpenMention,
            ));
        }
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
        messages
    }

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
                if self.selected.as_deref() == Some(id.as_str()) {
                    self.select(None);
                }
            }
        }
    }
}

pub enum DetailAct {
    Remove,
    Place(super::Place),
    Checks(checks::Act),
    Ruling(RestRulingAction),
}

pub fn saving_blocked(book: &Book) -> Option<&'static str> {
    if book.unreadable().is_some() {
        Some("Splat cannot read Timeline.md.")
    } else if book.conflict() {
        Some("Timeline.md changed on disk.")
    } else {
        book.error.as_ref().map(|error| error.cause)
    }
}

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

#[derive(Clone)]
pub enum PlaceHelp {
    None,
    Exact(Uuid, String),
    Close(Vec<String>),
}

#[derive(Clone, Copy)]
pub enum SessionLabel<'a> {
    Shown(&'a str),
    Grouped(&'a str),
}

pub struct RowWords {
    pub title: String,
    pub detail: String,
    pub spans: Vec<(std::ops::Range<usize>, RowTint)>,
    pub flag: Option<String>,
    pub name: String,
    pub open: bool,
    pub summary: String,
    pub warning: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowTint {
    Warning,
    Ruling(bool),
}

impl RowTint {}

pub fn short_session(label: &str) -> &str {
    label.split(':').next().unwrap_or(label)
}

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
