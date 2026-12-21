//! Find (Ctrl+F). A host keeps one [`FindHandle`] for its text and draws a [`FindBar`]; each
//! document of the text reports its matches as it is drawn, and the end of the frame counts them.
use super::markdown::found::{Match, Place};
use super::{Button, Chord, IconButton, KeyRow, MenuButton, MenuItem, TextField, target};
use crate::design::memo::{Revised, Revision};
use crate::gui::icons;
use crate::gui::theme::{CONTROL_HEIGHT, LIST_MEASURE, S, XS, colors};
use crate::lookup::panel_view::ReaderMatch;
use crate::matching::FindOptions;
use gpui::{
    Action, AnyElement, AnyWindowHandle, App, Bounds, ElementId, Entity, EntityId, FocusHandle,
    Focusable as _, IntoElement, ParentElement, Pixels, RenderOnce, SharedString, Styled, Window,
    div, prelude::*, px, relative,
};
use gpui_component::input::InputState;
use std::cell::{RefCell, RefMut};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

pub use crate::matching::Needle;
/// Ctrl+F and Ctrl+H. The text fields of gpui-base pass them on.
pub use gpui_component::input::{Replace as FindReplace, Search as Find};

gpui::actions!(
    find_bar,
    [
        NextMatch,
        PreviousMatch,
        EditMatch,
        CloseFind,
        ReplaceMatch,
        ReplaceAll
    ]
);

/// The key context of an open bar.
pub const BAR: &str = "FindBar";
const REPLACE: &str = "FindReplaceField";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarKey {
    Next,
    Previous,
    Edit,
    Close,
    ReplaceAll,
}

pub const KEYS: &[KeyRow<BarKey>] = &[
    KeyRow {
        action: BarKey::Next,
        chords: &[Chord::Plain("enter")],
        words: "The next match",
    },
    KeyRow {
        action: BarKey::Previous,
        chords: &[Chord::Shift("enter")],
        words: "The match before",
    },
    KeyRow {
        action: BarKey::Edit,
        chords: &[Chord::Ctrl("enter")],
        words: "Edit the current match in the note",
    },
    KeyRow {
        action: BarKey::Close,
        chords: &[Chord::Plain("escape")],
        words: "Close the bar; the keyboard goes back to the words",
    },
    KeyRow {
        action: BarKey::ReplaceAll,
        chords: &[Chord::CtrlAlt("enter")],
        words: "Replace every editable match",
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplaceKey {
    Replace,
}

pub const REPLACE_KEYS: &[KeyRow<ReplaceKey>] = &[KeyRow {
    action: ReplaceKey::Replace,
    chords: &[Chord::Plain("enter")],
    words: "Replace this match and go to the next",
}];

pub fn bindings(cx: &App) -> Vec<gpui::KeyBinding> {
    let bar = |key| {
        let action: Box<dyn Action> = match key {
            BarKey::Next => Box::new(NextMatch),
            BarKey::Previous => Box::new(PreviousMatch),
            BarKey::Edit => Box::new(EditMatch),
            BarKey::Close => Box::new(CloseFind),
            BarKey::ReplaceAll => Box::new(ReplaceAll),
        };
        vec![(action, Some(BAR))]
    };
    let replace = |_| vec![(Box::new(ReplaceMatch) as Box<dyn Action>, Some(REPLACE))];
    let mut all = super::key_table::bindings(KEYS, bar, cx);
    all.extend(super::key_table::bindings(REPLACE_KEYS, replace, cx));
    all
}

/// The window's Escape leaves an open bar alone.
pub fn bar_has_keyboard(window: &Window) -> bool {
    let contexts = window.context_stack();
    contexts.iter().any(|context| context.contains(BAR))
}

pub fn matches(text: &str, within: Range<usize>, query: &str) -> Vec<Range<usize>> {
    if query.is_empty() {
        return Vec::new();
    }
    Needle::new(query).matches(text, within)
}

pub(super) type Query = Rc<Revised<Needle>>;
pub(super) type Found = Rc<Revised<Vec<Match>>>;

/// Replaces those of the source ranges that still match, as one Undo step.
pub type Replace = Rc<dyn Fn(&Needle, &[Range<usize>], &str, &mut Window, &mut App) -> Replaced>;
pub type EditAt = Rc<dyn Fn(usize, &mut Window, &mut App) -> bool>;

#[derive(Clone)]
pub struct Replacer {
    pub editor: EntityId,
    pub apply: Replace,
    /// Gives the keyboard to the editor at a source byte.
    pub edit: EditAt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Replaced {
    Done {
        count: usize,
        /// Skipped to protect the table's cells.
        kept_cells: usize,
        /// Skipped in link targets.
        kept_links: usize,
        /// Where the caret is now.
        after: Option<usize>,
    },
    /// The words changed since the matches were drawn.
    Changed,
}

/// What the last replace did.
#[derive(Clone, Copy, Default)]
struct Told {
    done: usize,
    cells: usize,
    links: usize,
    /// Every match given to the replace.
    asked: usize,
    read_only: usize,
    changed: bool,
}

impl Told {
    fn record(&mut self, result: Replaced) -> Option<usize> {
        let Replaced::Done {
            count,
            kept_cells,
            kept_links,
            after,
        } = result
        else {
            self.changed = true;
            return None;
        };
        self.done += count;
        self.cells += kept_cells;
        self.links += kept_links;
        after
    }

    fn words(&self) -> String {
        let Self {
            done, cells, links, ..
        } = *self;
        if self.changed {
            return format!("Replaced {done}. The note changed.");
        }
        let targets = if links == 1 { "target" } else { "targets" };
        let formatted = self.asked - done - cells - links;
        let skipped = [
            (
                links,
                format!("Skipped {links} link {targets}. Edit in Source."),
            ),
            (cells, format!("Skipped {cells} to keep the table intact.")),
            (formatted, format!("Skipped {formatted} for formatting.")),
            (self.read_only, format!("{} read only.", self.read_only)),
        ];
        let skipped = skipped.into_iter().filter(|(count, _)| *count > 0);
        skipped.fold(format!("Replaced {done}."), |all, (_, one)| {
            all + " " + &one
        })
    }
}

#[derive(Clone)]
struct Part {
    id: ElementId,
    found: Found,
    replace: Option<Replacer>,
}

/// How to find the current match again when the matches are counted.
#[derive(Clone)]
enum Held {
    Match(ElementId, Match),
    /// The first match from this byte on, after a replace.
    After(ElementId, usize),
    Selected(EntityId, Range<usize>),
}

#[derive(Default)]
struct State {
    open: bool,
    words: String,
    options: FindOptions,
    query: Option<Query>,
    /// The words to replace with, while the bar shows them.
    with: Option<String>,
    told: Option<Told>,
    /// Counted over the documents in draw order.
    current: Option<usize>,
    held: Option<Held>,
    /// The current match still has to come into view.
    reveal: bool,
    /// The field takes the keyboard in the next frame.
    take_keyboard: bool,
    back: Option<FocusHandle>,
    from_editor: bool,
    reader: Option<FocusHandle>,
    source: Option<(Revision, Found)>,
    /// The documents of the last frame, and those of this frame so far.
    shown: Vec<Part>,
    drawing: Vec<Part>,
    scheduled: bool,
    /// The last press in the window was in the text.
    pressed: bool,
}

impl State {
    fn total(&self) -> usize {
        self.shown.iter().map(|part| part.found.len()).sum()
    }

    fn at_current(&self) -> Option<(&Part, &Match)> {
        let mut at = self.current?;
        self.shown.iter().find_map(|part| {
            let found = part.found.get(at);
            at = at.wrapping_sub(part.found.len());
            Some((part, found?))
        })
    }

    /// The count of the first match that `test` takes, in the parts that `part` takes.
    fn place(&self, part: impl Fn(&Part) -> bool, test: impl Fn(&Match) -> bool) -> Option<usize> {
        let mut before = 0;
        self.shown.iter().find_map(|shown| {
            let at = shown.found.iter().position(&test).filter(|_| part(shown));
            let at = at.map(|at| before + at);
            before += shown.found.len();
            at
        })
    }

    /// Where the match to hold is now.
    fn held_at(&self, held: &Held) -> Option<usize> {
        match held {
            Held::Match(id, at) => {
                let of = |part: &Part| part.id == *id;
                let last = || {
                    let count = self.shown.iter().find(|part| of(part))?.found.len();
                    Some(self.place(of, |_| true)? + count - 1)
                };
                self.place(of, |found| found == at)
                    .or_else(|| self.place(of, |found| found.start() >= at.start()))
                    .or_else(last)
            }
            Held::After(id, byte) => {
                let part = self.shown.iter().position(|part| part.id == *id)?;
                let here = self.place(|part| part.id == *id, |found| found.start() >= *byte);
                here.or_else(|| {
                    let before = &self.shown[..=part];
                    let next = before.iter().map(|part| part.found.len()).sum();
                    (next < self.total()).then_some(next)
                })
            }
            Held::Selected(editor, range) => self.place(
                |part| part.replace.as_ref().is_some_and(|r| r.editor == *editor),
                |found| range.contains(&found.start()),
            ),
        }
    }

    fn search(&mut self, words: String, options: FindOptions) {
        let same = self.words == words && self.options == options;
        (self.words, self.options) = (words, options);
        self.told = None;
        self.reveal = true;
        self.current = Some(0);
        if !same || self.query.is_none() {
            let needle = || Needle::with_options(&self.words, options);
            self.query = (!self.words.is_empty()).then(|| Rc::new(Revised::new(needle())));
            // A key before the next frame must not edit the old matches.
            (self.source, self.shown) = (None, Vec::new());
        }
    }

    fn count(&mut self) -> bool {
        self.scheduled = false;
        let drawing = std::mem::take(&mut self.drawing);
        if !self.open {
            return false;
        }
        let same = drawing.len() == self.shown.len()
            && drawing
                .iter()
                .zip(&self.shown)
                .all(|(now, was)| now.id == was.id && now.found.revision() == was.found.revision());
        self.shown = drawing;
        let held = self.held.take();
        let moved = !matches!(held, None | Some(Held::Match(..)));
        self.current = match &held {
            Some(held) if moved => self.held_at(held),
            Some(held) if !same => self.held_at(held).or(self.current),
            _ => self.current,
        };
        let last = self.total().checked_sub(1);
        self.current = self.current.zip(last).map(|(at, last)| at.min(last));
        let held = self.at_current();
        self.held = held.map(|(part, found)| Held::Match(part.id.clone(), found.clone()));
        moved || !same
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
    /// The match is in the embed that starts at this source byte.
    pub inner: Option<usize>,
}

impl FindHandle {
    fn state(&self) -> RefMut<'_, State> {
        self.0.borrow_mut()
    }

    pub fn is_open(&self) -> bool {
        self.state().open
    }

    pub(super) fn query(&self) -> Option<Query> {
        self.state().query.clone()
    }

    pub(super) fn reader_focus(&self, cx: &mut App) -> FocusHandle {
        let mut state = self.state();
        state
            .reader
            .get_or_insert_with(|| cx.focus_handle())
            .clone()
    }

    /// Give the keyboard to the text, so that Ctrl+F searches it.
    pub fn focus_reader(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.reader_focus(cx), cx);
    }

    pub fn open(&self, window: &mut Window, cx: &mut App) {
        self.show(false, false, window, cx);
    }

    fn show(&self, replace: bool, editor: bool, window: &mut Window, cx: &mut App) {
        let mut state = self.state();
        if !bar_has_keyboard(window) {
            (state.back, state.from_editor) = (window.focused(cx), editor);
        }
        if !state.open {
            (state.open, state.with, state.held) = (true, None, None);
            let words = std::mem::take(&mut state.words);
            state.search(words, FindOptions::default());
        }
        if replace {
            state.with.get_or_insert_default();
        }
        (state.take_keyboard, state.told) = (true, None);
        window.refresh();
    }

    /// Close the bar and give the keyboard back.
    pub fn close(&self, window: &mut Window, cx: &mut App) {
        if !self.is_open() {
            return;
        }
        self.leave();
        let back = self.state().back.take();
        if let Some(back) = back {
            window.focus(&back, cx);
        }
        window.refresh();
    }

    /// Close the bar where another control takes the keyboard.
    pub fn leave(&self) {
        let mut state = self.state();
        (state.open, state.query, state.source) = (false, None, None);
        state.shown.clear();
    }

    /// The host's handler of Ctrl+F.
    pub fn on_find(&self) -> impl Fn(&Find, &mut Window, &mut App) + 'static {
        let handle = self.clone();
        move |_, window, cx| handle.key(false, window, cx)
    }

    /// The host's handler of Ctrl+H.
    pub fn on_replace(&self) -> impl Fn(&FindReplace, &mut Window, &mut App) + 'static {
        let handle = self.clone();
        move |_, window, cx| handle.key(true, window, cx)
    }

    fn key(&self, replace: bool, window: &mut Window, cx: &mut App) {
        if layer_drawn(window, cx) {
            return cx.propagate();
        }
        self.show(replace, false, window, cx);
    }

    pub(super) fn in_editor(
        &self,
        editor: &super::NoteHandle,
        replace: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        if layer_drawn(window, cx) {
            return cx.propagate();
        }
        self.show(replace, true, window, cx);
        if let Some((editor, range, words)) = editor.find_selection(cx) {
            let mut state = self.state();
            let options = state.options;
            state.search(words, options);
            state.current = None;
            state.held = Some(Held::Selected(editor, range));
        }
    }

    /// The source byte to edit a match at. A whole row or a cell has only a place to scroll to.
    fn edit_target(&self) -> Option<(EditAt, usize)> {
        let state = self.state();
        let (part, found) = state.at_current()?;
        let exact = !matches!(found.place, Place::Whole | Place::Cell { .. });
        let edit = part.replace.as_ref()?.edit.clone();
        (exact || found.source.is_some()).then(|| (edit, found.start()))
    }

    fn edit_match(&self, window: &mut Window, cx: &mut App) {
        if let Some((edit, start)) = self.edit_target()
            && edit(start, window, cx)
        {
            self.leave();
            window.refresh();
        }
    }

    /// The words for a replace. After the last match, it counts again.
    fn replacement(&self, window: &mut Window) -> Option<(Query, String)> {
        let state = self.state();
        if matches!(state.held, Some(Held::Selected(..))) {
            return None;
        }
        let words = state.query.clone().zip(state.with.clone())?;
        let none = state.total() == 0;
        drop(state);
        if none {
            self.go(true, window);
            return None;
        }
        Some(words)
    }

    /// Replace the current match, and go to the next.
    pub fn replace_one(&self, window: &mut Window, cx: &mut App) {
        let Some((query, with)) = self.replacement(window) else {
            return;
        };
        let current = self
            .state()
            .at_current()
            .map(|(p, f)| (p.clone(), f.clone()));
        let Some((part, found)) = current else { return };
        let mut told = Told::default();
        let mut caret = None;
        match &part.replace {
            Some(replace) => {
                told.asked = 1;
                if let Some(range) = found.source.as_ref() {
                    let range = std::slice::from_ref(range);
                    caret = told.record((replace.apply)(&query, range, &with, window, cx));
                }
            }
            None => told.read_only = 1,
        }
        let end = found.source.as_ref().map_or(found.anchor + 1, |r| r.end);
        let mut state = self.state();
        state.held = Some(match told.changed {
            true => Held::Match(part.id, found),
            false => Held::After(part.id, caret.unwrap_or(end)),
        });
        (state.told, state.reveal) = (Some(told), true);
        window.refresh();
    }

    /// Replace each match that an editor holds, as one Undo step for each note.
    pub fn replace_all(&self, window: &mut Window, cx: &mut App) {
        let Some((query, with)) = self.replacement(window) else {
            return;
        };
        let shown = self.state().shown.clone();
        let mut told = Told::default();
        // An embed splits a note into parts with one editor.
        let mut notes: Vec<(Replacer, Vec<Range<usize>>)> = Vec::new();
        for part in shown {
            let Some(replace) = part.replace else {
                told.read_only += part.found.len();
                continue;
            };
            told.asked += part.found.len();
            let ranges = part.found.iter().filter_map(|found| found.source.clone());
            match notes.last_mut() {
                Some((last, all)) if last.editor == replace.editor => all.extend(ranges),
                _ => notes.push((replace, ranges.collect())),
            }
        }
        for (replace, ranges) in notes {
            if !ranges.is_empty() {
                told.record((replace.apply)(&query, &ranges, &with, window, cx));
            }
        }
        let mut state = self.state();
        (state.told, state.held, state.reveal) = (Some(told), None, true);
        window.refresh();
    }

    /// Open at an occurrence of a word that a search result showed.
    pub(crate) fn excerpt(&self, word: &str, occurrence: usize, window: &mut Window, cx: &mut App) {
        let options = FindOptions::default();
        self.at(word.to_owned(), options, occurrence, window, cx);
    }

    pub(crate) fn restore_match(&self, found: ReaderMatch, window: &mut Window, cx: &mut App) {
        self.at(found.words, found.options, found.occurrence, window, cx);
    }

    fn at(
        &self,
        words: String,
        options: FindOptions,
        occurrence: usize,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.open(window, cx);
        let mut state = self.state();
        state.search(words, options);
        (state.held, state.current) = (None, Some(occurrence));
    }

    pub(crate) fn current_match(&self) -> Option<ReaderMatch> {
        let state = self.state();
        let (_, found) = state.at_current()?;
        Some(ReaderMatch {
            words: state.words.clone(),
            options: state.options,
            occurrence: state.current?,
            source: found.source.clone(),
        })
    }

    /// The source byte of the current match in a reader of one document.
    pub(crate) fn current_source(&self) -> Option<usize> {
        let state = self.state();
        let (_, found) = state.at_current()?;
        Some(found.start())
    }

    /// Bring the next or the previous match into view.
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

    /// Count the words of a source editor. It selects the current match.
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
        let found = kept.filter(|(seen, _)| *seen == revision);
        let found = found.map(|(_, found)| found).unwrap_or_else(|| {
            let found = query.matches(text, 0..text.len()).into_iter();
            let found = found.map(|range| Match {
                block: 0,
                anchor: range.start,
                place: Place::Words(range.clone()),
                source: Some(range),
            });
            Rc::new(Revised::new(found.collect()))
        });
        self.state().source = Some((revision, found.clone()));
        let marks = self.report(id, found, None, window, cx);
        let current = marks.current.filter(|_| marks.reveal);
        if let Some(range) = current.and_then(|at| marks.found[at].source.clone()) {
            editor.select(range, cx);
            self.revealed();
        }
    }

    /// A document drew these matches in this frame.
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
        let wait = match state.held {
            Some(Held::Match(..)) => state.shown.is_empty(),
            Some(_) => true,
            None => false,
        };
        let before: usize = state.drawing.iter().map(|part| part.found.len()).sum();
        let current = state.current.filter(|_| state.open && !wait);
        let current = current.and_then(|at| at.checked_sub(before));
        let current = current.filter(|at| *at < found.len());
        let part = Part {
            id: id.clone(),
            found: found.clone(),
            replace,
        };
        state.drawing.push(part);
        Marks {
            found,
            current,
            reveal: state.reveal && current.is_some(),
            inner: None,
        }
    }

    pub(super) fn revealed(&self) {
        self.state().reveal = false;
    }

    /// Count the matches after this frame.
    fn schedule(&self, window: &mut Window, cx: &mut App) {
        if std::mem::replace(&mut self.state().scheduled, true) {
            return;
        }
        let handle = self.clone();
        window.defer(cx, move |window, _| {
            if handle.state().count() {
                window.refresh();
            }
        });
    }

    /// Put it in the element that holds the text and its bar.
    pub fn region(&self) -> impl IntoElement {
        register(Target::Text(self.clone()))
    }

    #[cfg(test)]
    pub(crate) fn current(&self) -> Option<usize> {
        let state = self.state();
        state.current.filter(|_| state.open)
    }
}

/// Marks a control's whole row when Find has its words.
#[derive(IntoElement)]
struct RowMark {
    id: ElementId,
    find: FindHandle,
    query: Query,
    words: String,
}

impl RenderOnce for RowMark {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = (self.query.revision(), self.words);
        let kept = window.use_keyed_state(self.id.clone(), cx, |_, _| None);
        let found = kept.read(cx).as_ref().filter(|(seen, _)| *seen == key);
        let found = match found {
            Some((_, found)) => Found::clone(found),
            None => {
                let found = self.query.matches(&key.1, 0..key.1.len()).into_iter();
                let found = found.map(|hit| Match {
                    block: 0,
                    place: Place::Whole,
                    anchor: hit.start,
                    source: None,
                });
                let found: Found = Rc::new(Revised::new(found.collect()));
                kept.update(cx, |kept, _| *kept = Some((key, found.clone())));
                found
            }
        };
        let marks = self.find.report(&self.id, found, None, window, cx);
        let mark = div().absolute().top_0().left_0().size_full();
        if marks.found.is_empty() {
            return mark;
        }
        if marks.current.is_none() {
            return mark.bg(colors().found);
        }
        if marks.reveal {
            self.find.revealed();
        }
        target(mark.bg(colors().found_current), "Current fact").when(marks.reveal, |mark| {
            mark.child(super::reveal::reveal(super::reveal::Align::Least))
        })
    }
}

/// The mark of a control, which must be `relative`.
pub(crate) fn row_mark(
    find: Option<&FindHandle>,
    id: &ElementId,
    words: impl FnOnce() -> String,
) -> Option<AnyElement> {
    let find = find?;
    let mark = RowMark {
        id: ElementId::NamedChild(Arc::new(id.clone()), "find-row".into()),
        query: find.query()?,
        find: find.clone(),
        words: words(),
    };
    Some(mark.into_any_element())
}

/// The bar over the text of a handle. Closed, it draws nothing.
#[derive(IntoElement)]
pub struct FindBar {
    id: ElementId,
    handle: FindHandle,
    placeholder: SharedString,
    stacked: bool,
    editable: bool,
    gap_below: Pixels,
}

impl FindBar {
    pub fn new(id: impl Into<ElementId>, handle: &FindHandle) -> Self {
        Self {
            id: id.into(),
            handle: handle.clone(),
            placeholder: "Find".into(),
            stacked: false,
            editable: false,
            gap_below: S,
        }
    }

    pub(super) fn editable(mut self) -> Self {
        self.editable = true;
        self
    }

    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// Each field on its own line, for a narrow pane.
    pub fn stacked(mut self, stacked: bool) -> Self {
        self.stacked = stacked;
        self
    }

    /// The bar takes the place of a row that has its own gap below.
    pub fn in_header(mut self) -> Self {
        self.gap_below = px(0.0);
        self
    }

    fn child(&self, name: &'static str) -> ElementId {
        ElementId::NamedChild(Arc::new(self.id.clone()), name.into())
    }

    fn options(&self, options: FindOptions, editable: bool) -> MenuButton {
        let trigger = IconButton::new(self.child("options"), icons::FILTER, "Find options")
            .toggled(options != FindOptions::default());
        let mut case = options;
        case.match_case ^= true;
        let mut whole = options;
        whole.whole_word ^= true;
        let mut menu = MenuButton::icon(self.child("options-menu"), trigger);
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
            vec![edit.on_click(move |_, window, cx| handle.edit_match(window, cx))]
        })
    }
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
        let (words, with, told) = (
            state.words.clone(),
            state.with.clone(),
            state.told.is_some(),
        );
        let editable = self.editable
            || state.from_editor
            || state.shown.iter().any(|part| part.replace.is_some());
        let options = self.options(state.options, editable);
        drop(state);

        let act = |act: fn(&FindHandle, &mut Window, &mut App)| {
            let handle = handle.clone();
            move |window: &mut Window, cx: &mut App| act(&handle, window, cx)
        };
        let next = act(|handle, window, _| handle.go(true, window));
        let previous = act(|handle, window, _| handle.go(false, window));
        let close = act(|handle, window, cx| handle.close(window, cx));
        let one = act(|handle, window, cx| handle.replace_one(window, cx));
        let all = act(|handle, window, cx| handle.replace_all(window, cx));
        let edit = act(|handle, window, cx| handle.edit_match(window, cx));
        let expand = act(|handle, window, cx| handle.show(true, false, window, cx));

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
        let count = handle.count_words().map(|count| {
            let words = super::secondary_text(count);
            let words = match (self.stacked, told) {
                (true, _) => words.max_w_full(),
                (false, true) => words.max_w(relative(0.5)),
                (false, false) => words.whitespace_nowrap(),
            };
            target(words, "Find count")
        });
        let expand = (editable && with.is_none()).then(|| {
            Button::quiet(self.child("show-replace"), "Replace")
                .hint("Show Replace (Ctrl+H)")
                .on_click(move |_, window, cx| expand(window, cx))
        });
        let replace = with.filter(|_| editable).map(|with| {
            let find = handle.clone();
            let field = TextField::new(self.child("with"), with)
                .placeholder("Replace with")
                .name("Replace with")
                .on_change(move |now, window, _| {
                    let mut state = find.state();
                    if state.with.as_deref().is_some_and(|with| with != now) {
                        (state.with, state.told) = (Some(now.to_owned()), None);
                        window.refresh();
                    }
                });
            let (one, all) = (one.clone(), all.clone());
            let buttons = [
                Button::quiet(self.child("replace"), "Replace")
                    .hint("Replace this match (Enter in the field)")
                    .on_click(move |_, window, cx| one(window, cx)),
                Button::quiet(self.child("replace-all"), "Replace all")
                    .hint("Replace every editable match (Ctrl+Alt+Enter)")
                    .on_click(move |_, window, cx| all(window, cx)),
            ];
            (div().key_context(REPLACE).child(field), buttons)
        });
        let button = |id, icon, name: &'static str, key: &str| {
            IconButton::new(self.child(id), icon, name).hint(format!("{name} ({key})"))
        };
        let step = (previous.clone(), next.clone(), close.clone());
        let navigation = [
            button("previous", icons::UP, "Previous match", "Shift+Enter")
                .on_click(move |_, window, cx| step.0(window, cx)),
            button("next", icons::DOWN, "Next match", "Enter")
                .on_click(move |_, window, cx| step.1(window, cx)),
            button("close", icons::CLOSE, "Close find", "Escape")
                .on_click(move |_, window, cx| step.2(window, cx)),
        ];
        let bar = super::v_flex()
            .key_context(BAR)
            .on_action(handle.on_find())
            .on_action(handle.on_replace())
            .on_action(move |_: &NextMatch, window, cx| next(window, cx))
            .on_action(move |_: &PreviousMatch, window, cx| previous(window, cx))
            .on_action(move |_: &EditMatch, window, cx| edit(window, cx))
            .on_action(move |_: &CloseFind, window, cx| close(window, cx))
            .on_action(move |_: &ReplaceMatch, window, cx| one(window, cx))
            .on_action(move |_: &ReplaceAll, window, cx| all(window, cx))
            .w_full()
            .when(self.editable, |bar| bar.max_w(LIST_MEASURE));
        if self.stacked {
            let replace = replace.map(|(field, buttons)| {
                let buttons = super::button::line(buttons);
                super::v_flex().gap(XS).child(field.w_full()).child(buttons)
            });
            let controls = super::h_flex().gap(XS).ml_auto();
            let controls = controls.child(options).children(navigation);
            let row = super::wrapping_row().gap(XS).justify_between();
            let row = row.children(expand).children(count).child(controls);
            let bar = bar.gap(XS).pb(S).child(field).children(replace);
            return bar.child(row).into_any_element();
        }
        let row = super::h_flex()
            .gap(XS)
            .w_full()
            .child(div().flex_1().min_w_0().self_start().child(field))
            .children(expand)
            .children(count);
        let Some((with, buttons)) = replace else {
            let row = row.pb(self.gap_below).child(options).children(navigation);
            return bar.child(row).into_any_element();
        };
        // Tab goes from one field to the next, so the options come last.
        let menu = super::h_flex().absolute().top_0().right_0();
        let replace = super::h_flex()
            .gap(XS)
            .w_full()
            .pb(S)
            .child(with.flex_1().min_w_0())
            .children(buttons)
            .children(navigation);
        bar.relative()
            .child(row.pb(S).pr(IconButton::SIZE + XS))
            .child(replace)
            .child(menu.h(CONTROL_HEIGHT).child(options))
            .into_any_element()
    }
}

/// Where Ctrl+F goes when nothing on the keyboard's path took it.
#[derive(Clone)]
pub(super) enum Target {
    Search(Entity<InputState>),
    Text(FindHandle),
}

/// What a window drew in its last frame.
#[derive(Default)]
struct Drawn {
    targets: Vec<(Target, Bounds<Pixels>)>,
    page: Option<Bounds<Pixels>>,
    /// The first target of the top raised layer.
    layer: Option<usize>,
}

#[derive(Default)]
struct Targets(HashMap<AnyWindowHandle, Drawn>);

impl gpui::Global for Targets {}

/// The window closed.
pub(super) fn forget(id: gpui::WindowId, cx: &mut App) {
    let targets = &mut cx.default_global::<Targets>().0;
    targets.retain(|handle, _| handle.window_id() != id);
}

#[cfg(test)]
pub(super) fn keeps(id: gpui::WindowId, cx: &App) -> bool {
    let mut windows = cx
        .try_global::<Targets>()
        .into_iter()
        .flat_map(|t| t.0.keys());
    windows.any(|handle| handle.window_id() == id)
}

fn drawn<'a>(window: &Window, cx: &'a mut App) -> &'a mut Drawn {
    let targets = &mut cx.default_global::<Targets>().0;
    targets.entry(window.window_handle()).or_default()
}

pub fn begin_frame(window: &Window, cx: &mut App) {
    *drawn(window, cx) = Drawn::default();
}

/// The first child of a raised layer. Ctrl+F goes to nothing under the top one.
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

/// Put it in the `relative` element of the target.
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

/// The page's place. A target outside it is in the side panel.
pub fn page_region() -> impl IntoElement {
    super::on_paint(|bounds, window, cx| drawn(window, cx).page = Some(bounds))
}

/// The window's Ctrl+F in the top layer, or in the page or the side panel that has the keyboard.
/// It takes the search field in use, the text last pressed, the first search field, or the
/// first text. While a layer is drawn, the key goes nowhere else.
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
    } = drawn(window, cx);
    let (page, layer) = (*page, *layer);
    let mut targets = targets[layer.unwrap_or(0).min(targets.len())..].to_vec();
    let rank = |target: &Target, at: &Bounds<Pixels>| {
        let here =
            layer.is_some() || page.is_none_or(|page| page.contains(&at.center()) != in_side);
        match target {
            Target::Search(input) if input.read(cx).focus_handle(cx).is_focused(window) => Some(0),
            Target::Text(handle) if here && at_rest && handle.state().pressed => Some(1),
            Target::Search(_) if here => Some(2),
            Target::Text(_) if here => Some(3),
            _ => None,
        }
    };
    targets.retain(|(target, at)| rank(target, at).is_some());
    let first = targets
        .into_iter()
        .min_by_key(|(target, at)| rank(target, at));
    match first {
        Some((Target::Search(input), _)) => {
            input.update(cx, |input, cx| input.focus(window, cx));
            window.dispatch_action(Box::new(gpui_component::input::SelectAll), cx);
        }
        Some((Target::Text(handle), _)) => handle.open(window, cx),
        None => return layer.is_some(),
    }
    true
}

#[cfg(test)]
mod tests;
