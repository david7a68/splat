//! Find (Ctrl+F). A host keeps one [`FindHandle`] for its text and draws a [`FindBar`]; each
//! document of the text reports its matches as it is drawn, and the end of the frame counts them.
use super::markdown::found::{Match, Place, in_words};
use super::{Button, Chord, IconButton, MenuButton, MenuItem, TextField, target};
use crate::design::memo::{Revised, Revision};
use crate::gui::icons;
use crate::gui::theme::{HAIRLINE_WIDTH, LIST_MEASURE, S, UNDERLINE_WIDTH, XS, colors};
use crate::lookup::panel_view::ReaderMatch;
use crate::matching::FindOptions;
use gpui::{
    Action, AnyElement, App, Bounds, Element, ElementId, Entity, EntityId, FocusHandle,
    Focusable as _, GlobalElementId, InspectorElementId, IntoElement, LayoutId, ParentElement,
    Pixels, RenderOnce, SharedString, Styled, Window, div, prelude::*, px,
};
use gpui_component::input::InputState;
use std::cell::{Cell, OnceCell, RefCell, RefMut};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

pub use crate::matching::Needle;
pub use gpui_component::input::{Replace as FindReplace, Search as Find};

pub const BAR: &str = "FindBar";
const REPLACE: &str = "FindReplaceField";
const FIELD_WIDTH: Pixels = px(160.0);

super::key_table::actions!(pub BarKey, KEYS {
    Next [Chord::Plain("enter")] => "The next match",
    Previous [Chord::Shift("enter")] => "The match before",
    Edit [Chord::Ctrl("enter")] => "Edit the current match in the note",
    Close [Chord::Plain("escape")] => "Close the bar and select the current match in the note",
    ReplaceAll [Chord::CtrlAlt("enter")] => "Replace every editable match",
});

super::key_table::actions!(pub ReplaceKey, REPLACE_KEYS {
    Replace [Chord::Plain("enter")] => "Replace this match and go to the next",
});

#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = find_bar, no_json)]
enum Press {
    Bar(BarKey),
    ReplaceOne,
}

pub fn bindings(cx: &App) -> Vec<gpui::KeyBinding> {
    let bind = |action, context| vec![(Box::new(action) as Box<dyn Action>, Some(context))];
    let press = |key| bind(Press::Bar(key), BAR);
    let replace = |_| bind(Press::ReplaceOne, REPLACE);
    let mut all = super::key_table::bindings(KEYS, press, cx);
    all.extend(super::key_table::bindings(REPLACE_KEYS, replace, cx));
    all
}

pub fn bar_has_keyboard(window: &Window) -> bool {
    super::field::in_context(BAR, window)
}

pub(super) type Query = Rc<Revised<Needle>>;
pub(super) type Found = Rc<Revised<Vec<Match>>>;

pub type Replace = Rc<dyn Fn(&Needle, &[Range<usize>], &str, &mut Window, &mut App) -> Replaced>;
pub type EditAt = Rc<dyn Fn(Range<usize>, &mut Window, &mut App) -> bool>;

#[derive(Clone)]
pub struct Replacer {
    pub editor: EntityId,
    pub apply: Replace,
    pub edit: EditAt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Replaced {
    Done {
        count: usize,
        after: Option<usize>,
    },
    /// The words changed since the matches were drawn.
    Changed,
}

#[derive(Clone, Copy, Default)]
struct Told {
    done: usize,
    asked: usize,
    read_only: usize,
    changed: bool,
}

impl Told {
    fn words(&self) -> String {
        let done = format!("Replaced {}.", self.done);
        let skipped = match self.asked - self.done {
            _ if self.changed => return done + " The note changed.",
            0 => String::new(),
            count => format!(" Skipped {count}. Edit in Markdown."),
        };
        match self.read_only {
            0 => done + &skipped,
            count => format!("{done}{skipped} {count} read only."),
        }
    }
}

#[derive(Clone)]
struct Part {
    id: ElementId,
    /// The folds that it is in.
    folds: Vec<ElementId>,
    found: Found,
    /// The text of a note that takes a change.
    replace: Option<Replacer>,
}

/// Which match is the current one when the matches are counted: of those in the part from the first
/// one at this byte or after it, the one with this number. The number is for Replace, which knows
/// the match that it takes: two matches in one label or in one drawn row of fields share a place.
#[derive(Clone)]
struct Held {
    part: Owner,
    from: usize,
    number: usize,
    /// Replace or a search of the selection chose it; it was not drawn yet.
    moved: bool,
}

#[derive(Clone)]
enum Owner {
    Part(ElementId),
    Editor(EntityId),
    /// The first text that takes a change.
    Text,
}

impl Owner {
    fn of(part: &Part) -> Self {
        let editor = part.replace.as_ref().map(|replace| replace.editor);
        editor.map_or_else(|| Self::Part(part.id.clone()), Self::Editor)
    }

    fn owns(&self, part: &Part) -> bool {
        match self {
            Self::Part(id) => part.id == *id,
            Self::Editor(editor) => part.replace.as_ref().is_some_and(|r| r.editor == *editor),
            Self::Text => part.replace.is_some(),
        }
    }
}

/// The first Enter when a roll returns the keyboard may still be for the roll.
#[derive(Default)]
enum ReplaceEnter {
    #[default]
    Replace,
    ForRoll,
}

#[derive(Default)]
struct State {
    open: bool,
    words: String,
    options: FindOptions,
    query: Option<Query>,
    /// The words of the Replace row, from Ctrl+H until the bar closes.
    with: Option<String>,
    enter: ReplaceEnter,
    /// The reader drew a text that takes a change.
    editable: bool,
    told: Option<Told>,
    current: Option<usize>,
    held: Option<Held>,
    /// The folds of the current match, from a change of the words to the next count. They do not
    /// close for that frame.
    last: Vec<ElementId>,
    /// The folds that lay out now, from the outermost one.
    folds: Vec<ElementId>,
    reveal: bool,
    take_keyboard: bool,
    back: Option<FocusHandle>,
    /// `back` is a note, so closing the bar selects the match there.
    from_note: bool,
    reader: Option<FocusHandle>,
    source: Option<((ElementId, Revision), Found)>,
    shown: Vec<Part>,
    drawing: Vec<Part>,
    /// The matches in `drawing`.
    drawn: usize,
    /// The matches in each line of labels: of the last frame, and of this one with how often the
    /// line was drawn.
    lines: HashMap<SharedString, (Found, u64)>,
    drawn_lines: HashMap<SharedString, (Found, u64)>,
    scheduled: bool,
    pressed: bool,
}

impl State {
    fn total(&self) -> usize {
        self.shown.iter().map(|part| part.found.len()).sum()
    }

    fn no_matches(&self) -> bool {
        self.shown.iter().all(|part| part.found.is_empty())
    }

    /// Replace looks in the text of a note, and a label is not in it. A reader without such a text
    /// has Find only.
    fn replaces(&self) -> bool {
        self.editable && self.with.is_some()
    }

    /// Find goes over to Replace. The current match stays when it is in the text, else the first
    /// match there is the current one. It comes into view when the matches are counted.
    fn start_replace(&mut self) {
        let part = self.at_current().map(|(part, _)| part);
        let here = part.is_some_and(|part| part.replace.is_some());
        let first = Held {
            part: Owner::Text,
            from: 0,
            number: 0,
            moved: true,
        };
        self.held = self.hold(true).filter(|_| here).or(Some(first));
        (self.current, self.reveal) = (None, true);
    }

    fn at_current(&self) -> Option<(&Part, &Match)> {
        let (part, at) = self.current_place()?;
        Some((part, &part.found[at]))
    }

    fn current_place(&self) -> Option<(&Part, usize)> {
        let mut at = self.current?;
        self.shown.iter().find_map(|part| {
            let here = (at < part.found.len()).then_some((part, at));
            at = at.wrapping_sub(part.found.len());
            here
        })
    }

    fn hold(&self, moved: bool) -> Option<Held> {
        let (part, at) = self.current_place()?;
        let from = part.found[at].bytes.start;
        let before = part.found[..at].iter().rev().filter(|_| moved);
        Some(Held {
            part: Owner::Part(part.id.clone()),
            from,
            number: before.take_while(|found| found.bytes.start >= from).count(),
            moved,
        })
    }

    fn held_at(&self, held: &Held) -> Option<usize> {
        let (mut before, mut next, mut number) = (0, None, held.number);
        for part in &self.shown {
            let total = part.found.len();
            if held.part.owns(part) {
                let mut found = part.found.iter();
                let first = found.position(|found| found.bytes.start >= held.from);
                let at = first.unwrap_or(total) + number;
                if at < total {
                    return Some(before + at);
                }
                (number, next) = (at - total, Some(before + total));
            }
            before += total;
        }
        next.filter(|next| *next < before)
    }

    /// The match with this number in the part, while the part has as many matches as before.
    fn numbered(&self, (id, at, count): (ElementId, usize, usize)) -> Option<usize> {
        let here = self.shown.iter().position(|part| part.id == id)?;
        let before = self.shown[..here].iter().map(|part| part.found.len());
        (self.shown[here].found.len() == count).then(|| before.sum::<usize>() + at)
    }

    fn search(&mut self, words: String, options: FindOptions) {
        let same = self.words == words && self.options == options;
        let folds = self.at_current().map(|(part, _)| part.folds.clone());
        (self.words, self.options) = (words, options);
        self.told = None;
        self.reveal = true;
        self.current = Some(0);
        if !same || self.query.is_none() {
            let needle = || Needle::with_options(&self.words, options);
            self.query = (!self.words.is_empty()).then(|| Rc::new(Revised::new(needle())));
            // A key before the next frame must not edit the old matches.
            (self.source, self.shown) = (None, Vec::new());
            self.last = folds.unwrap_or_default();
            self.forget_lines();
        }
    }

    fn forget_lines(&mut self) {
        self.lines.clear();
        self.drawn_lines.clear();
    }

    /// `editable`: this frame drew a text that takes a change.
    fn count(&mut self, editable: bool) -> bool {
        (self.scheduled, self.last) = (false, Vec::new());
        let drawing = std::mem::take(&mut self.drawing);
        self.lines = std::mem::take(&mut self.drawn_lines);
        self.drawn = 0;
        if !self.open {
            return false;
        }
        let pairs = || drawing.iter().zip(&self.shown);
        let parts = drawing.len() == self.shown.len() && pairs().all(|(now, was)| now.id == was.id);
        let revision = |part: &Part| part.found.revision();
        let same = parts && pairs().all(|(now, was)| revision(now) == revision(was));
        // The number of a match has a meaning only for the same words, options and parts. A new
        // search has no parts yet. Without a held place, the page gave a number for the new text.
        let stays = parts && self.held.is_some();
        let was = self.current_place().filter(|_| stays);
        let was = was.map(|(part, at)| (part.id.clone(), at, part.found.len()));
        self.shown = drawing;
        let turned = std::mem::replace(&mut self.editable, editable) != editable;
        if turned && self.replaces() {
            self.start_replace();
            return true;
        }
        let held = self.held.take();
        let moved = held.as_ref().is_some_and(|held| held.moved);
        let place = || self.held_at(held.as_ref()?);
        self.current = match () {
            () if moved => place(),
            () if same => self.current,
            // An edit elsewhere moves the place of the match, and its number stays.
            () => was
                .and_then(|was| self.numbered(was))
                .or_else(place)
                .or(self.current),
        };
        let last = self.total().checked_sub(1);
        self.current = self.current.zip(last).map(|(at, last)| at.min(last));
        self.held = self.hold(false);
        moved || !same || turned
    }
}

/// Keep one for each place that shows a text, not for each note.
#[derive(Clone, Default)]
pub struct FindHandle(Rc<RefCell<State>>);

#[derive(Clone)]
pub(super) struct Marks {
    pub found: Found,
    pub current: Option<usize>,
    pub reveal: bool,
    pub inner: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mark {
    Passage,
    Match,
    InPassage,
    Current,
}

impl Marks {
    pub(super) fn mark(&self, at: usize, passage: Option<&Range<usize>>) -> Mark {
        let bytes = &self.found[at].bytes;
        if self.current == Some(at) {
            Mark::Current
        } else if passage.is_some_and(|p| p.start < bytes.end && bytes.start < p.end) {
            Mark::InPassage
        } else {
            Mark::Match
        }
    }
}

impl FindHandle {
    fn state(&self) -> RefMut<'_, State> {
        self.0.borrow_mut()
    }

    pub fn is_open(&self) -> bool {
        self.state().open
    }

    /// In a stack, share the space left after each editor's Find bar. Budget a
    /// row for the controls when they wrap below the fields in a narrow view.
    pub fn stacked_height(&self) -> Pixels {
        let state = self.state();
        if !state.open {
            return Pixels::ZERO;
        }
        let rows = if state.replaces() { 3. } else { 2. };
        crate::gui::theme::CONTROL_HEIGHT * rows + XS * (rows - 1.) + S * 2.
    }

    /// Before drawing a longer text, let the first match in the new words
    /// become current without moving the reader. Keep an existing match.
    pub fn appended(&self) {
        let mut state = self.state();
        if state.query.is_some() && state.current.is_none() && state.no_matches() {
            (state.current, state.reveal) = (Some(0), false);
        }
    }

    /// The bar is open and has words.
    pub fn searches(&self) -> bool {
        self.query().is_some()
    }

    pub(super) fn query(&self) -> Option<Query> {
        self.state().query.clone()
    }

    pub(super) fn reader_focus(&self, cx: &mut App) -> FocusHandle {
        let mut state = self.state();
        let reader = &mut state.reader;
        reader.get_or_insert_with(|| cx.focus_handle()).clone()
    }

    pub fn focus_reader(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.reader_focus(cx), cx);
    }

    pub fn open(&self, window: &mut Window, cx: &mut App) {
        self.show(false, window, cx);
    }

    /// A document of this reader takes a change. Say it in each frame.
    pub(super) fn takes_changes(&self, window: &Window, cx: &mut App) {
        drawn(window, cx).editable.push(self.clone());
    }

    fn editable(&self, window: &Window, cx: &mut App) -> bool {
        let here = |other: &Self| Rc::ptr_eq(&self.0, &other.0);
        drawn(window, cx).editable.iter().any(here)
    }

    fn show(&self, replace: bool, window: &mut Window, cx: &mut App) {
        let editable = self.editable(window, cx);
        let mut state = self.state();
        if !bar_has_keyboard(window) {
            (state.back, state.from_note) = (super::pane_step::holder(window, cx), false);
        }
        state.editable = editable;
        if !state.open {
            (state.open, state.with, state.held) = (true, None, None);
            let words = std::mem::take(&mut state.words);
            state.search(words, FindOptions::default());
        }
        if replace && state.with.is_none() {
            state.with = Some(String::new());
            state.start_replace();
        }
        (state.take_keyboard, state.told) = (true, None);
        window.refresh();
    }

    pub fn close(&self, window: &mut Window, cx: &mut App) {
        if !self.is_open() || (self.state().from_note && self.edit_match(window, cx)) {
            return;
        }
        self.leave();
        let back = self.state().back.take();
        if let Some(back) = back {
            window.focus(&back, cx);
        }
        window.refresh();
    }

    pub fn leave(&self) {
        let mut state = self.state();
        (state.open, state.query, state.source) = (false, None, None);
        state.enter = ReplaceEnter::Replace;
        state.last.clear();
        state.shown.clear();
        state.forget_lines();
    }

    pub fn on_find(&self) -> impl Fn(&Find, &mut Window, &mut App) + 'static {
        on(self, |handle, window, cx| handle.key(false, window, cx))
    }

    pub fn on_replace(&self) -> impl Fn(&FindReplace, &mut Window, &mut App) + 'static {
        on(self, |handle, window, cx| handle.key(true, window, cx))
    }

    fn key(&self, replace: bool, window: &mut Window, cx: &mut App) {
        if layer_drawn(window, cx) {
            return cx.propagate();
        }
        if !replace || self.editable(window, cx) {
            self.show(replace, window, cx);
        }
    }

    pub fn in_editor(
        &self,
        selection: impl FnOnce(&App) -> Option<(gpui::EntityId, Range<usize>, String)>,
        replace: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        if layer_drawn(window, cx) {
            return cx.propagate();
        }
        self.show(replace, window, cx);
        self.state().from_note = true;
        if let Some((editor, range, words)) = selection(cx) {
            let mut state = self.state();
            let options = state.options;
            state.search(words, options);
            state.current = None;
            state.held = Some(Held {
                part: Owner::Editor(editor),
                from: range.start,
                number: 0,
                moved: true,
            });
        }
    }

    fn edit_target(&self) -> Option<(EditAt, Range<usize>)> {
        let state = self.state();
        let (part, found) = state.at_current()?;
        Some((part.replace.as_ref()?.edit.clone(), found.bytes.clone()))
    }

    /// Selects the current match in the note and closes the bar. `false`: no match can be edited.
    fn edit_match(&self, window: &mut Window, cx: &mut App) -> bool {
        let target = self.edit_target();
        let selected = target.is_some_and(|(edit, found)| edit(found, window, cx));
        if selected {
            self.leave();
            window.refresh();
        }
        selected
    }

    fn replacement(&self, window: &mut Window) -> Option<(Query, String)> {
        let state = self.state();
        if !state.replaces() || state.current.is_none() && state.held.is_some() {
            return None;
        }
        let words = state.query.clone().zip(state.with.clone())?;
        let none = state.no_matches();
        drop(state);
        if none {
            self.go(true, window);
            return None;
        }
        Some(words)
    }

    pub fn replace(&self, all: bool, window: &mut Window, cx: &mut App) {
        let Some((query, with)) = self.replacement(window) else {
            return;
        };
        let (current, held) = {
            let state = self.state();
            let current = state.at_current();
            let current = current.map(|(part, found)| (part.clone(), found.clone()));
            (current, state.hold(true))
        };
        let parts = match (all, &current) {
            (true, _) => self.state().shown.clone(),
            (false, Some((part, found))) => vec![Part {
                found: Rc::new(Revised::new(vec![found.clone()])),
                ..part.clone()
            }],
            (false, None) => return,
        };
        let mut told = Told::default();
        // An embed splits a note into parts with one editor.
        let mut notes: Vec<(Replacer, Vec<Range<usize>>)> = Vec::new();
        for part in parts {
            let Some(replace) = part.replace else {
                told.read_only += part.found.len();
                continue;
            };
            told.asked += part.found.len();
            let ranges = part.found.iter().filter_map(Match::source);
            match notes.last_mut() {
                Some((last, all)) if last.editor == replace.editor => all.extend(ranges),
                _ => notes.push((replace, ranges.collect())),
            }
        }
        let mut caret = None;
        for (replace, ranges) in notes {
            if !ranges.is_empty() {
                match (replace.apply)(&query, &ranges, &with, window, cx) {
                    Replaced::Done { count, after } => {
                        told.done += count;
                        caret = after;
                    }
                    Replaced::Changed => told.changed = true,
                }
            }
        }
        let mut state = self.state();
        let here = current.zip(held).filter(|_| !all);
        state.held = here.map(|((part, _), held)| {
            // The next match is after the new words, or the next one when nothing changed.
            let (from, number) = match caret {
                _ if told.changed => (held.from, 0),
                Some(end) => (end, 0),
                None => (held.from, held.number + 1),
            };
            Held {
                part: Owner::of(&part),
                from,
                number,
                moved: !told.changed,
            }
        });
        (state.told, state.reveal) = (Some(told), true);
        window.refresh();
    }

    pub fn excerpt(&self, word: &str, occurrence: usize, window: &mut Window, cx: &mut App) {
        let found = ReaderMatch {
            words: word.to_owned(),
            options: FindOptions::default(),
            occurrence,
            source: None,
        };
        self.restore_match(found, window, cx);
    }

    pub fn restore_match(&self, found: ReaderMatch, window: &mut Window, cx: &mut App) {
        self.open(window, cx);
        let mut state = self.state();
        state.search(found.words, found.options);
        (state.held, state.current) = (None, Some(found.occurrence));
    }

    pub fn current_match(&self) -> Option<ReaderMatch> {
        let state = self.state();
        let (_, found) = state.at_current()?;
        Some(ReaderMatch {
            words: state.words.clone(),
            options: state.options,
            occurrence: state.current?,
            source: found.source(),
        })
    }

    pub fn current_source(&self) -> Option<usize> {
        let state = self.state();
        let (_, found) = state.at_current()?;
        Some(found.bytes.start)
    }

    pub fn go(&self, forward: bool, window: &mut Window) {
        let mut state = self.state();
        state.told = None;
        let total = state.total();
        if total > 0 {
            let at = match (state.current, forward) {
                (Some(at), true) => at + 1,
                (Some(at), false) => at + total - 1,
                (None, true) => 0,
                (None, false) => total - 1,
            };
            (state.current, state.held, state.reveal) = (Some(at % total), None, true);
        }
        window.refresh();
    }

    fn count_words(&self) -> Option<SharedString> {
        let state = self.state();
        state.query.as_ref()?;
        let total = state.total();
        let past = state.current.is_none() && total > 0;
        let words = match (&state.told, state.current) {
            (Some(told), _) if !past || told.read_only + told.asked != told.done => told.words(),
            (Some(_), _) => format!("{total} left. Next starts over."),
            (None, _) if total == 0 => "No matches".into(),
            (None, Some(at)) => format!("{} of {total}", at + 1),
            (None, None) if total == 1 => "1 match".into(),
            (None, None) => format!("{total} matches"),
        };
        Some(words.into())
    }

    pub fn search_editor(
        &self,
        id: &ElementId,
        text: &str,
        revision: Revision,
        editor: &super::EditorHandle,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(query) = self.query() else { return };
        let kept = self.state().source.clone();
        let key = (id.clone(), revision);
        let found = kept.filter(|(seen, _)| *seen == key);
        let found = found
            .map(|(_, found)| found)
            .unwrap_or_else(|| found_in(query.matches(text, 0..text.len()), true));
        self.state().source = Some((key, found.clone()));
        let marks = self.report(id, found, None, window, cx);
        let current = marks.current.filter(|_| marks.reveal);
        if let Some(range) = current.and_then(|at| marks.found[at].source()) {
            editor.select(range, cx);
            self.revealed();
        }
    }

    pub(super) fn report(
        &self,
        id: &ElementId,
        found: Found,
        replace: Option<Replacer>,
        window: &mut Window,
        cx: &mut App,
    ) -> Marks {
        self.schedule(window, cx);
        let mut state = self.state();
        // Wait for the count when it finds the current match again.
        let wait = state.held.as_ref();
        let wait = wait.is_some_and(|held| held.moved || state.shown.is_empty());
        let before = state.drawn;
        state.drawn += found.len();
        let current = state.current.filter(|_| state.open && !wait);
        let current = current.and_then(|at| at.checked_sub(before));
        let current = current.filter(|at| *at < found.len());
        // The match moves when the folds of the last one close.
        let settled = state.last.is_empty();
        let part = Part {
            id: id.clone(),
            folds: state.folds.clone(),
            found: found.clone(),
            replace,
        };
        state.drawing.push(part);
        Marks {
            found,
            current,
            reveal: state.reveal && settled && current.is_some(),
            inner: None,
        }
    }

    /// The matches in a line of labels. Equal lines keep them until the search changes.
    fn line(&self, words: String, window: &mut Window, cx: &mut App) -> Option<Marks> {
        let replaces = self.state().replaces();
        let query = self.query().filter(|_| !replaces)?;
        self.schedule(window, cx);
        let words = SharedString::from(words);
        let (found, nth) = {
            let state = &mut *self.state();
            let kept = state.lines.remove(&words).map(|(found, _)| (found, 0));
            let now = state.drawn_lines.entry(words.clone());
            let search = || (found_in(in_words(&words, &[], &query), false), 0);
            let line = now.or_insert_with(|| kept.unwrap_or_else(search));
            line.1 += 1;
            line.clone()
        };
        let id = ElementId::NamedInteger(words, nth);
        (!found.is_empty()).then(|| self.report(&id, found, None, window, cx))
    }

    /// The current match is in this fold, which is open while that is so.
    pub fn holds(&self, fold: &ElementId) -> bool {
        let state = self.state();
        let current = state.at_current().map(|(part, _)| &part.folds);
        current.unwrap_or(&state.last).contains(fold)
    }

    /// The DM closed the fold that Find holds open: no match is the current one.
    pub fn let_go(&self) {
        let mut state = self.state();
        (state.current, state.held) = (None, None);
    }

    pub(super) fn revealed(&self) {
        self.state().reveal = false;
    }

    fn schedule(&self, window: &mut Window, cx: &mut App) {
        if std::mem::replace(&mut self.state().scheduled, true) {
            return;
        }
        let handle = self.clone();
        window.defer(cx, move |window, cx| {
            let editable = handle.editable(window, cx);
            if handle.state().count(editable) {
                window.refresh();
            }
        });
    }

    pub fn region(&self) -> impl IntoElement {
        register(Target::Text(self.clone()))
    }

    #[cfg(feature = "test-support")]
    pub fn current(&self) -> Option<usize> {
        let state = self.state();
        state.current.filter(|_| state.open)
    }
}

fn found_in(ranges: Vec<Range<usize>>, exact: bool) -> Found {
    let ranges = ranges.into_iter();
    let found = ranges.map(|range| Match::new(0, Place::Words(range.clone()), range, exact));
    Rc::new(Revised::new(found.collect()))
}

/// The labels that read as one line, and the matches in it.
struct Line {
    find: FindHandle,
    words: RefCell<String>,
    marks: OnceCell<Marks>,
    /// The box of the current match, from each label that has a part of it.
    whole: Cell<Option<Bounds<Pixels>>>,
}

impl Line {
    fn new(find: FindHandle) -> Rc<Self> {
        Rc::new(Self {
            find,
            words: RefCell::default(),
            marks: OnceCell::new(),
            whole: Cell::default(),
        })
    }

    fn end(&self, window: &mut Window, cx: &mut App) {
        let words = self.words.take();
        if !words.is_empty()
            && let Some(marks) = self.find.line(words, window, cx)
        {
            _ = self.marks.set(marks);
        }
    }

    /// The labels are in their places: the whole match comes into view.
    fn reveal(&self, window: &mut Window, cx: &mut App) {
        if let Some(whole) = self.whole.take() {
            super::reveal::ask(whole, super::reveal::Align::Least, window, cx);
            self.find.revealed();
        }
    }
}

/// Where a label is in the line that Find looks in.
pub(super) struct InLine {
    line: Rc<Line>,
    at: Range<usize>,
    /// The block of a document that has the words.
    block: usize,
    alone: bool,
}

impl InLine {
    /// The matches with a part in the label, as places in the label's own words.
    pub fn marks(&self) -> Option<Marks> {
        let marks = self.line.marks.get()?;
        let (mut found, mut current) = (Vec::new(), None);
        for (at, line) in marks.found.iter().enumerate() {
            let Place::Words(range) = &line.place else {
                continue;
            };
            let part = range.start.max(self.at.start)..range.end.min(self.at.end);
            if part.is_empty() {
                continue;
            }
            if marks.current == Some(at) {
                current = Some(found.len());
            }
            let part = part.start - self.at.start..part.end - self.at.start;
            found.push(Match::new(self.block, Place::Words(part), 0..0, false));
        }
        Some(Marks {
            found: Rc::new(Revised::new(found)),
            current,
            ..marks.clone()
        })
    }

    /// The label has these boxes of the current match.
    pub fn shows(&self, whole: Option<Bounds<Pixels>>, window: &mut Window, cx: &mut App) {
        let before = self.line.whole.take();
        let both = before.zip(whole).map(|(before, here)| before.union(&here));
        self.line.whole.set(both.or(before).or(whole));
        if self.alone {
            self.line.reveal(window, cx);
        }
    }
}

/// What Find looks in, while the elements in it ask for their layout.
struct Scope {
    find: Option<FindHandle>,
    line: Option<Rc<Line>>,
}

fn within<R>(
    scope: Scope,
    window: &mut Window,
    cx: &mut App,
    lay_out: impl FnOnce(&mut Window, &mut App) -> R,
) -> R {
    drawn(window, cx).scopes.push(scope);
    let done = lay_out(window, cx);
    let line = drawn(window, cx).scopes.pop().and_then(|scope| scope.line);
    if let Some(line) = line {
        line.end(window, cx);
    }
    done
}

/// A document tells Find its own words: its labels say nothing.
pub(super) fn apart<R>(
    window: &mut Window,
    cx: &mut App,
    lay_out: impl FnOnce(&mut Window, &mut App) -> R,
) -> R {
    let (find, line) = (None, None);
    within(Scope { find, line }, window, cx, lay_out)
}

/// The Find that looks for words in what is laid out now.
pub(super) fn searching(window: &Window, cx: &mut App) -> Option<FindHandle> {
    let find = drawn(window, cx).scopes.last()?.find.clone();
    find.filter(FindHandle::searches)
}

/// Gives the words of a label, or of a `block` in a line, to the Find of its reader.
pub(super) fn label(
    words: &str,
    block: usize,
    window: &mut Window,
    cx: &mut App,
) -> Option<InLine> {
    let find = searching(window, cx)?;
    let scope = drawn(window, cx).scopes.last()?;
    let alone = scope.line.is_none();
    let line = scope.line.clone().unwrap_or_else(|| Line::new(find));
    let mut all = line.words.borrow_mut();
    if !all.is_empty() {
        all.push(' ');
    }
    let from = all.len();
    all.push_str(words);
    let at = from..all.len();
    drop(all);
    if alone {
        line.end(window, cx);
    }
    Some(InLine {
        line,
        at,
        block,
        alone,
    })
}

/// The Find of the reader that a document is in, and if the document is in a line of labels.
pub(super) fn of_reader(window: &Window, cx: &mut App) -> Option<(FindHandle, bool)> {
    let scope = drawn(window, cx).scopes.last()?;
    Some((scope.find.clone()?, scope.line.is_some()))
}

enum Kind {
    Reader(FindHandle),
    Line,
    Fold {
        find: FindHandle,
        id: ElementId,
        open: bool,
    },
}

/// Find looks in each label and each document in `child`, by the words that they show.
pub fn searched(find: Option<&FindHandle>, child: impl IntoElement) -> AnyElement {
    let child = child.into_any_element();
    let Some(find) = find.cloned() else {
        return child;
    };
    let kind = Kind::Reader(find);
    Searched { kind, child }.into_any_element()
}

/// The labels in `child` read as one line: Find finds words that go from one to the next.
pub fn line(child: impl IntoElement) -> AnyElement {
    let (kind, child) = (Kind::Line, child.into_any_element());
    Searched { kind, child }.into_any_element()
}

/// The text of a fold. While it is closed, Find knows its words and nothing shows.
/// [`FindHandle::holds`] says when Find opens it.
pub fn fold(find: &FindHandle, id: ElementId, open: bool, child: impl IntoElement) -> AnyElement {
    let (find, child) = (find.clone(), child.into_any_element());
    let kind = Kind::Fold { find, id, open };
    Searched { kind, child }.into_any_element()
}

struct Searched {
    kind: Kind,
    child: AnyElement,
}

impl Searched {
    fn shows(&self) -> bool {
        !matches!(self.kind, Kind::Fold { open: false, .. })
    }
}

impl Element for Searched {
    type RequestLayoutState = Option<Rc<Line>>;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Option<Rc<Line>>) {
        let outer = drawn(window, cx).scopes.last();
        let outer = outer.and_then(|scope| scope.find.clone());
        let (find, line) = match &self.kind {
            Kind::Reader(find) | Kind::Fold { find, .. } => (Some(find.clone()), None),
            Kind::Line => (outer.clone(), outer.map(Line::new)),
        };
        let own = line.clone();
        if let Kind::Fold { find, id, .. } = &self.kind {
            find.state().folds.push(id.clone());
        }
        let child = &mut self.child;
        let layout = within(Scope { find, line }, window, cx, |window, cx| {
            child.request_layout(window, cx)
        });
        if let Kind::Fold { find, .. } = &self.kind {
            find.state().folds.pop();
        }
        if self.shows() {
            return (layout, own);
        }
        let style = gpui::Style {
            position: gpui::Position::Absolute,
            ..gpui::Style::default()
        };
        (window.request_layout(style, [], cx), own)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        line: &mut Option<Rc<Line>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.shows() {
            self.child.prepaint(window, cx);
        }
        if let Some(line) = line {
            line.reveal(window, cx);
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Option<Rc<Line>>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.shows() {
            self.child.paint(window, cx);
        }
    }
}

/// Keep the same ground under the words on a page, in code and in a selected row.
/// A heavier line separates a match from a passage. Only the current match has a top edge.
pub(super) fn mark(mut bounds: Bounds<Pixels>, kind: Mark, window: &mut Window) {
    let c = colors();
    let none = px(0.);
    let (top, bottom, side) = match kind {
        Mark::Current => (HAIRLINE_WIDTH, UNDERLINE_WIDTH, none),
        Mark::InPassage => {
            // Short ends distinguish adjacent matches within a passage.
            window.paint_quad(gpui::fill(bounds, c.found));
            let height = XS.min(bounds.size.height);
            bounds.origin.y = bounds.bottom() - height;
            bounds.size.height = height;
            (none, UNDERLINE_WIDTH, HAIRLINE_WIDTH)
        }
        Mark::Passage | Mark::Match => (none, HAIRLINE_WIDTH, none),
    };
    let edges = gpui::Edges {
        top,
        bottom,
        left: side,
        right: side,
    };
    window.paint_quad(
        gpui::fill(bounds, c.found)
            .border_widths(edges)
            .border_color(c.result.warning),
    );
}

pub(super) fn current(boxes: &[(Bounds<Pixels>, Mark)]) -> Option<Bounds<Pixels>> {
    boxes
        .iter()
        .filter_map(|&(part, mark)| (mark == Mark::Current).then_some(part))
        .reduce(|all, part| all.union(&part))
}

/// Paint every visible match. Report the same bounds that scrolling uses.
pub(super) fn tint(boxes: &[(Bounds<Pixels>, Mark)], window: &mut Window) {
    for &(bounds, kind) in boxes {
        mark(bounds, kind, window);
    }
    #[cfg(feature = "test-support")]
    if let Some(whole) = current(boxes) {
        super::probe::note_match(whole, window);
    }
}

#[derive(IntoElement)]
pub struct FindBar {
    id: ElementId,
    handle: FindHandle,
    placeholder: SharedString,
    editable: bool,
    gap_below: Pixels,
}

impl FindBar {
    pub fn new(id: impl Into<ElementId>, handle: &FindHandle) -> Self {
        Self {
            id: id.into(),
            handle: handle.clone(),
            placeholder: "Find".into(),
            editable: false,
            gap_below: S,
        }
    }

    pub fn editable(mut self) -> Self {
        // The editor puts Find below the text and supplies the gap above it.
        self.gap_below = px(0.);
        self.editable = true;
        self
    }

    properties! { placeholder(impl Into<SharedString>), }

    pub fn in_header(mut self) -> Self {
        self.gap_below = px(0.0);
        self
    }

    fn child(&self, name: &'static str) -> ElementId {
        ElementId::NamedChild(Arc::new(self.id.clone()), name.into())
    }

    fn options(&self, options: FindOptions, editable: bool) -> MenuButton {
        let trigger = IconButton::new(self.child("options"), icons::FILTER, "Find options")
            .selected(options != FindOptions::default());
        let mut case = options;
        case.match_case ^= true;
        let mut whole = options;
        whole.whole_word ^= true;
        let mut menu = MenuButton::new(self.child("options-menu"), trigger);
        for (label, checked, changed) in [
            ("Match case", options.match_case, case),
            ("Whole word", options.whole_word, whole),
        ] {
            let handle = self.handle.clone();
            let item = MenuItem::new(label).checked(checked);
            menu = menu.item(item.on_click(move |_, window, _| {
                let mut state = handle.state();
                let words = state.words.clone();
                state.search(words, changed);
                window.refresh();
            }));
        }
        if !editable {
            return menu;
        }
        let handle = self.handle.clone();
        menu.items_when_open(move || {
            let none = handle.edit_target().is_none();
            let edit = MenuItem::new("Edit match")
                .key("Ctrl+Enter")
                .rule_before()
                .blocked(none.then_some("Find a match in editable text."));
            vec![edit.on_click(move |_, window, cx| {
                handle.edit_match(window, cx);
            })]
        })
    }
}

fn on<E>(
    handle: &FindHandle,
    act: impl Fn(&FindHandle, &mut Window, &mut App) + 'static,
) -> impl Fn(&E, &mut Window, &mut App) + 'static {
    let handle = handle.clone();
    move |_, window, cx| act(&handle, window, cx)
}

impl RenderOnce for FindBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let handle = &self.handle;
        if !handle.is_open() {
            return div().into_any_element();
        }
        // The count also ends a frame that drew no document.
        handle.schedule(window, cx);
        let mut state = handle.state();
        let take = std::mem::take(&mut state.take_keyboard);
        let (words, with) = (state.words.clone(), state.with.clone());
        let editable = state.editable;
        let options = self.options(state.options, editable);
        drop(state);

        let find = handle.clone();
        let field = TextField::new(self.child("field"), words)
            .placeholder(self.placeholder.clone())
            .name("Find")
            .focus_selected(take)
            .on_change(move |now, window, _| {
                let mut state = find.state();
                if state.open && state.words != now {
                    let options = state.options;
                    state.held = None;
                    state.search(now.to_owned(), options);
                    window.refresh();
                }
            });
        let fields = super::v_flex().gap(XS).flex_1().min_w(FIELD_WIDTH);
        let fields = field.in_find_bar(fields, Target::Query, window, cx);
        let count = handle
            .count_words()
            .map(|count| target(super::secondary_text(count).max_w_full(), "Find count"));
        let expand = (editable && with.is_none()).then(|| {
            Button::quiet(self.child("show-replace"), "Replace")
                .hint("Show Replace (Ctrl+H)")
                .on_click(on(handle, |find, window, cx| {
                    find.show(true, window, cx);
                }))
        });
        let replace = with.filter(|_| editable).map(|with| {
            let find = handle.clone();
            let left = handle.clone();
            let field = TextField::new(self.child("with"), with)
                .placeholder("Replace with")
                .name("Replace with")
                .on_blur(move |_, _| left.state().enter = ReplaceEnter::Replace)
                .on_change(move |now, window, _| {
                    let mut state = find.state();
                    if state.with.as_deref().is_some_and(|with| with != now) {
                        state.enter = ReplaceEnter::Replace;
                        (state.with, state.told) = (Some(now.to_owned()), None);
                        window.refresh();
                    }
                });
            let blocked = handle.state().no_matches().then_some("Find a match first.");
            let buttons = [
                Button::quiet(self.child("replace"), "Replace")
                    .blocked(blocked)
                    .hint("Replace this match (Enter in the field)")
                    .on_click(on(handle, |f, window, cx| f.replace(false, window, cx))),
                Button::quiet(self.child("replace-all"), "Replace all")
                    .blocked(blocked)
                    .hint("Replace every editable match (Ctrl+Alt+Enter)")
                    .on_click(on(handle, |f, window, cx| f.replace(true, window, cx))),
            ];
            let row = div().key_context(REPLACE);
            let target = |input| Target::Replace(input, handle.clone());
            (field.in_find_bar(row, target, window, cx), buttons)
        });
        let button = |id, icon, name: &'static str, key: &str| {
            IconButton::new(self.child(id), icon, name).hint(format!("{name} ({key})"))
        };
        let navigation = [
            button("previous", icons::UP, "Previous match", "Shift+Enter")
                .on_click(on(handle, |f, window, _| f.go(false, window))),
            button("next", icons::DOWN, "Next match", "Enter")
                .on_click(on(handle, |f, window, _| f.go(true, window))),
            button("close", icons::CLOSE, "Close find", "Escape")
                .on_click(on(handle, FindHandle::close)),
        ];
        let pressed = handle.clone();
        let bar = super::wrapping_row()
            .key_context(BAR)
            .on_action(handle.on_find())
            .on_action(handle.on_replace())
            .on_action(move |action: &Press, window, cx| {
                // The input can finish composing before GPUI delivers this same key to the bar.
                if super::field::composing(window) {
                    return;
                }
                if !matches!(action, Press::Bar(BarKey::Close)) {
                    super::key_table::submitted(window, cx);
                }
                match action {
                    Press::Bar(BarKey::Next) => pressed.go(true, window),
                    Press::Bar(BarKey::Previous) => pressed.go(false, window),
                    Press::Bar(BarKey::Edit) => _ = pressed.edit_match(window, cx),
                    Press::Bar(BarKey::Close) => pressed.close(window, cx),
                    Press::Bar(BarKey::ReplaceAll) => pressed.replace(true, window, cx),
                    Press::ReplaceOne => {
                        let enter = std::mem::take(&mut pressed.state().enter);
                        if matches!(enter, ReplaceEnter::Replace) {
                            pressed.replace(false, window, cx);
                        }
                    }
                }
            })
            .w_full()
            .when(self.editable, |bar| bar.max_w(LIST_MEASURE));
        let (with, buttons) = replace.unzip();
        let controls = super::wrapping_row()
            .gap(XS)
            .ml_auto()
            .children(expand)
            .children(buttons.into_iter().flatten())
            .children(count)
            .child(options)
            .children(navigation);
        bar.gap(XS)
            .pb(self.gap_below)
            // The editor's bar grows upward, so its navigation stays at the bottom.
            .when(!self.editable, |bar| bar.items_start())
            .when(self.editable, |bar| bar.items_end())
            .child(fields.children(with))
            .child(controls)
            .into_any_element()
    }
}

#[derive(Clone)]
pub(super) enum Target {
    Search(gpui::ElementId, Entity<InputState>),
    /// The Find bar's fields can take the keyboard back. Their reader still handles Ctrl+F.
    Query(Entity<InputState>),
    Replace(Entity<InputState>, FindHandle),
    Text(FindHandle),
}

#[derive(Default)]
pub(super) struct Drawn {
    targets: Vec<(Target, Bounds<Pixels>)>,
    page: Option<Bounds<Pixels>>,
    layer: Option<usize>,
    /// The readers with a text that takes a change.
    editable: Vec<FindHandle>,
    scopes: Vec<Scope>,
}

fn drawn<'a>(window: &Window, cx: &'a mut App) -> &'a mut Drawn {
    &mut super::layer::of(window, cx).find
}

pub fn begin_frame(window: &Window, cx: &mut App) {
    *drawn(window, cx) = Drawn::default();
}

pub fn layer_start() -> impl IntoElement {
    let start = gpui::canvas(|_, _, _| {}, |_, _, window, cx| layer_painted(window, cx));
    start.absolute().size_0()
}

pub fn layer_painted(window: &Window, cx: &mut App) {
    super::markdown::select::cancel(window, cx);
    let drawn = drawn(window, cx);
    drawn.layer = Some(drawn.targets.len());
}

pub(super) fn layer_drawn(window: &Window, cx: &mut App) -> bool {
    drawn(window, cx).layer.is_some()
}

pub(super) fn register(target: Target) -> impl IntoElement {
    super::on_paint(move |bounds, window, cx| {
        if let Target::Text(handle) = &target {
            let handle = handle.clone();
            window.on_mouse_event(move |event: &gpui::MouseDownEvent, phase, _, _| {
                if phase.capture() && event.button == gpui::MouseButton::Left {
                    handle.state().pressed = bounds.contains(&event.position);
                }
            });
        }
        drawn(window, cx).targets.push((target, bounds));
    })
}

/// Only the field lends the keyboard. Its buttons have separate handles.
pub(super) fn roll_input<'a>(
    field: &FocusHandle,
    window: &Window,
    cx: &'a App,
) -> Option<&'a Target> {
    let layer = super::layer::get(window, cx)?;
    layer.find.targets.iter().find_map(|(target, _)| {
        let input = match target {
            Target::Search(_, input) | Target::Query(input) | Target::Replace(input, _) => input,
            Target::Text(_) => return None,
        };
        let input = input.read(cx);
        (input.is_editable() && input.focus_handle(cx) == *field).then_some(target)
    })
}

impl Target {
    pub(super) fn protect_enter(&self) {
        if let Self::Replace(_, handle) = self {
            handle.state().enter = ReplaceEnter::ForRoll;
        }
    }
}

/// Empties the search on screen that has this id, and gives it the keyboard.
pub(super) fn clear_search(id: &gpui::ElementId, window: &mut Window, cx: &mut App) {
    let search = drawn(window, cx)
        .targets
        .iter()
        .find_map(|(target, _)| match target {
            Target::Search(of, input) if of == id => Some(input.clone()),
            _ => None,
        });
    if let Some(input) = search {
        super::field::empty(&input, window, cx);
    }
}

pub fn page_region() -> impl IntoElement {
    super::on_paint(|bounds, window, cx| drawn(window, cx).page = Some(bounds))
}

pub fn fallback(
    page: &FocusHandle,
    side: Option<&FocusHandle>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let in_side = side.is_some_and(|side| side.contains_focused(window, cx));
    let at_rest = page.is_focused(window) || side.is_some_and(|side| side.is_focused(window));
    let Drawn {
        targets,
        page,
        layer,
        ..
    } = drawn(window, cx);
    let (page, layer) = (*page, *layer);
    let mut targets = targets[layer.unwrap_or(0).min(targets.len())..].to_vec();
    let rank = |target: &Target, at: &Bounds<Pixels>| {
        let here =
            layer.is_some() || page.is_none_or(|page| page.contains(&at.center()) != in_side);
        match target {
            Target::Search(_, input) if input.read(cx).focus_handle(cx).is_focused(window) => {
                Some(0)
            }
            Target::Text(handle) if here && at_rest && handle.state().pressed => Some(1),
            Target::Search(..) if here => Some(2),
            Target::Text(_) if here => Some(3),
            _ => None,
        }
    };
    targets.retain(|(target, at)| rank(target, at).is_some());
    let targets = targets.into_iter();
    match targets.min_by_key(|(target, at)| rank(target, at)) {
        Some((Target::Search(_, input), _)) => {
            input.update(cx, |input, cx| input.focus(window, cx));
            window.dispatch_action(Box::new(gpui_component::input::SelectAll), cx);
        }
        Some((Target::Text(handle), _)) => handle.open(window, cx),
        None | Some((Target::Query(_) | Target::Replace(..), _)) => return layer.is_some(),
    }
    true
}

#[cfg(test)]
mod tests;
