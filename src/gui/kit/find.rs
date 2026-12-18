//! Find (Ctrl+F): one action, which goes where the keyboard is.
//!
//! - In a note or a reader, a find bar opens for that text (`FindBar` over a `FindHandle`). The
//!   DM's words mark every match, ignoring case by default; Enter and Shift+Enter go to the next and the
//!   previous match and bring it into view; Escape closes the bar and gives the keyboard back.
//! - Elsewhere, the keyboard goes to the search field of the part of the window it is in (the page,
//!   or the side panel), with its words selected; on a page with none, the page's find bar opens.
//!
//! The key is bound once (`init`, as gpui-base's own `Search`, which a text area that does not
//! search itself passes on), so a new page gets it from its parts: a kit search field
//! (`TextField::search`) and a host that draws a `FindBar` take it with no code of the page's.
//!
//! **Who owns what.** The host owns its `FindHandle`: whether its bar is open, the DM's words, the
//! current match and whether it still has to come into view. A drawn document owns its matches:
//! `Markdown::find` makes them from its own words (`matches`), keeps them with its words' generation,
//! and makes them again when its words or the DM's words change, or drops them when the bar closes
//! (`markdown::KeptFound`). Each frame the documents report their matches to the handle in draw
//! order (`FindHandle::report`), so the count spans every document of the text; no copy of the
//! words is kept here. Finding costs O(length of the text) once per change; a frame where nothing
//! changed costs O(documents), and only the rows in view draw their marks.
use super::{Button, IconButton, TextField, target};
use crate::design::memo::{Revised, Revision};
use crate::gui::icons;
use crate::gui::theme::{CONTROL_HEIGHT, Density, S, Type, XS, colors};
use crate::matching::FindOptions;
use gpui::{
    Action, AnyWindowHandle, App, Bounds, ElementId, Entity, FocusHandle, Focusable as _,
    IntoElement, ParentElement, Pixels, Point, RenderOnce, SharedString, Styled, Window, div,
    prelude::*,
};
use gpui_component::input::InputState;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

/// The one find action. gpui-base binds Ctrl+F to it in a text field (`Input` context) and passes
/// it on from a field that does not search itself, so it is one action wherever the keyboard is.
pub use gpui_component::input::Search as Find;

/// Find and replace (Ctrl+H), bound as Ctrl+F is: gpui-base binds it in a text field and passes
/// it on from a field that does not replace itself. A host whose text can be replaced (the note
/// editor) takes it (`FindHandle::on_replace`); elsewhere it does nothing.
pub use gpui_component::input::Replace as FindReplace;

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

/// The key context of an open find bar: its keys, and the window's Escape leaves it alone.
pub const BAR: &str = "FindBar";

/// The key context of the bar's replace field: Enter there replaces.
const REPLACE: &str = "FindReplaceField";

/// What a key of an open bar does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarKey {
    Next,
    Previous,
    Edit,
    Close,
    ReplaceAll,
}

/// The keys of an open bar (its key context, `BAR`), as the Keys panel lists them. Ctrl+F and
/// Ctrl+H are rows of the app's key table (`gui::keys`).
pub const KEYS: &[super::KeyRow<BarKey>] = &[
    super::KeyRow {
        action: BarKey::Next,
        chords: &[super::Chord::Plain("enter")],
        words: "The next match",
    },
    super::KeyRow {
        action: BarKey::Previous,
        chords: &[super::Chord::Shift("enter")],
        words: "The match before",
    },
    super::KeyRow {
        action: BarKey::Edit,
        chords: &[super::Chord::Ctrl("enter")],
        words: "Edit the current match in the note",
    },
    super::KeyRow {
        action: BarKey::Close,
        chords: &[super::Chord::Plain("escape")],
        words: "Close the bar; the keyboard goes back to the words",
    },
    super::KeyRow {
        action: BarKey::ReplaceAll,
        chords: &[super::Chord::CtrlAlt("enter")],
        words: "Replace every editable match",
    },
];

/// What a key of the bar's `Replace with` field does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplaceKey {
    Replace,
}

/// The keys of the bar's `Replace with` field (its key context, `REPLACE`), inside the bar's.
pub const REPLACE_KEYS: &[super::KeyRow<ReplaceKey>] = &[super::KeyRow {
    action: ReplaceKey::Replace,
    chords: &[super::Chord::Plain("enter")],
    words: "Replace this match and go to the next",
}];

/// GPUI's bindings of the bar's two tables (`KEYS`, `REPLACE_KEYS`), each in its key context.
pub fn bindings(cx: &App) -> Vec<gpui::KeyBinding> {
    use gpui::Action;
    let mut all = super::key_table::bindings(
        KEYS,
        |key| {
            let action: Box<dyn Action> = match key {
                BarKey::Next => Box::new(NextMatch),
                BarKey::Previous => Box::new(PreviousMatch),
                BarKey::Edit => Box::new(EditMatch),
                BarKey::Close => Box::new(CloseFind),
                BarKey::ReplaceAll => Box::new(ReplaceAll),
            };
            vec![(action, Some(BAR))]
        },
        cx,
    );
    all.extend(super::key_table::bindings(
        REPLACE_KEYS,
        |ReplaceKey::Replace| vec![(Box::new(ReplaceMatch) as Box<dyn Action>, Some(REPLACE))],
        cx,
    ));
    all
}

/// Whether an open find bar has the keyboard (the window's Escape leaves it to the bar).
pub fn bar_has_keyboard(window: &Window) -> bool {
    window
        .context_stack()
        .iter()
        .any(|context| context.contains(BAR))
}

/// The matches of `query` in `text[within]`, in order and not overlapping, ignoring case
/// (`Needle::matches`). Empty for an empty query. A caller that finds one query in many texts
/// makes its `Needle` once.
pub fn matches(text: &str, within: Range<usize>, query: &str) -> Vec<Range<usize>> {
    if query.is_empty() {
        return Vec::new();
    }
    Needle::new(query).matches(text, within)
}

/// The DM's find words, made ready (`matching::Needle`): the one finder of a find bar and a
/// search's marked line.
pub use crate::matching::Needle;

/// The DM's words while the bar is open and holds some, made ready, as one version: a document
/// keys its matches by its revision, so a frame that changes nothing neither copies nor compares
/// the words.
pub(super) type Query = Rc<Revised<Needle>>;

/// The number of `held` in the documents drawn: the same match of its document, or the first
/// of that document at or after its place (the last when none is). `None` when its document is
/// not drawn or has no match.
fn locate(held: &Held, drawing: &[Reported], starts: &HashMap<ElementId, usize>) -> Option<usize> {
    let index = drawing.iter().position(|reported| reported.id == held.id)?;
    let reported = &drawing[index];
    let start = *starts.get(&held.id)?;
    let found = &reported.found;
    let at = found
        .iter()
        .position(|found| *found == held.at)
        .or_else(|| {
            found
                .iter()
                .position(|found| found.start() >= held.at.start())
        });
    if let Some(at) = at {
        return Some(start + at);
    }
    if held.after_replace() {
        // An embed can split the editor into several parts. Continue beyond
        // this part, and stop at the end even if the new words also match.
        let next = drawing[index + 1..]
            .iter()
            .find(|part| !part.found.is_empty())?;
        return starts.get(&next.id).copied();
    }
    Some(start + found.len().checked_sub(1)?)
}

#[cfg(test)]
thread_local! {
    /// The documents a find's reports and frame ends looked at, for the cost bound of a text
    /// of many documents.
    pub(crate) static WALKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// One document's matches, as one version: a document makes them again when its words, the
/// find's words or the part drawn changes, and the end of a frame compares revisions, not values.
pub(super) type Found = Rc<Revised<Vec<super::markdown::Match>>>;

/// The current match, by what it is: its document and the match itself (`markdown::Match`).
/// When the matches are found again (an open block in the editor, an edit), the current match is
/// this one, or the first of its document at or after its place: not the one at its number.
#[derive(Clone, Debug, PartialEq)]
struct Held {
    id: ElementId,
    at: super::markdown::Match,
}

impl Held {
    fn after_replace(&self) -> bool {
        matches!(&self.at.place, super::markdown::found::Place::Source(range) if range.is_empty())
    }
}

/// A document's replace (`Markdown::replace`): the source ranges of its words to become
/// `with`, in order. The replace is made in the frame its matches were drawn in, and knows the
/// words they were drawn on: when its words changed since (a second Enter before the next
/// frame, a key typed), it refuses the whole request before any edit (`Replaced::Changed`).
/// Else the document keeps only the ranges that are still a match of the query there, makes
/// them one edit through its own edit path (one Undo step), and says how many it replaced.
pub type Replace = Rc<dyn Fn(&Needle, &[Range<usize>], &str, &mut Window, &mut App) -> Replaced>;
pub type EditAt = Rc<dyn Fn(usize, &mut Window, &mut App) -> bool>;

#[derive(Clone)]
pub struct Replacer {
    pub editor: gpui::EntityId,
    pub apply: Replace,
    /// Give the keyboard to this editor at the indicated byte of the same revision.
    pub edit: EditAt,
}

/// What a document's replace did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Replaced {
    /// Matches replaced, and matches skipped to protect cells and link targets.
    Done {
        count: usize,
        kept_cells: usize,
        kept_links: usize,
        /// The actual caret. A deletion can take the marks before the match.
        after: Option<usize>,
    },
    /// Its words changed since the matches were drawn: it replaced none.
    Changed,
}

/// One document's matches in the frame it was drawn in, and its replace when it has one.
#[derive(Clone)]
struct Reported {
    id: ElementId,
    found: Found,
    replace: Option<Replacer>,
}

/// What the last replace did, said in the count's place until the next move.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Told {
    done: usize,
    /// Matches skipped to protect the cell boundaries.
    kept_cells: usize,
    /// Matches that would change a link destination.
    kept_links: usize,
    /// Matches no replace reaches (across a mark, a field drawn in other words).
    left: usize,
    /// Matches in read-only previews embedded in the note.
    read_only: usize,
    /// A document's words changed after its matches were drawn: it replaced none of them.
    changed: bool,
}

impl Told {
    /// Start with every editable document's matches in `left`. What remains
    /// after the editor reports its result was skipped for formatting.
    fn record(&mut self, result: Replaced) -> Option<usize> {
        match result {
            Replaced::Done {
                count,
                kept_cells,
                kept_links,
                after,
            } => {
                self.done += count;
                self.kept_cells += kept_cells;
                self.kept_links += kept_links;
                self.left -= count + kept_cells + kept_links;
                after
            }
            Replaced::Changed => {
                self.changed = true;
                None
            }
        }
    }
}

/// A selection has no match number until its own editor reports it.
/// In particular it cannot point to match zero in the previous frame.
#[derive(Clone, Debug, PartialEq)]
enum Current {
    Selection {
        editor: gpui::EntityId,
        range: Range<usize>,
    },
    Counted(Option<usize>),
}

impl Current {
    fn index(&self) -> Option<usize> {
        match self {
            Self::Selection { .. } => None,
            Self::Counted(at) => *at,
        }
    }
}

/// Where the DM is in the matches, while the bar is open.
#[derive(Clone, Debug, PartialEq)]
struct Open {
    words: String,
    options: FindOptions,
    /// The current match, counted over every document of the text in draw order.
    current: Current,
    /// The current match still has to come into view (the DM moved to it, or typed).
    reveal: bool,
    /// The bar's field takes the keyboard, its words selected, in the next frame.
    take_keyboard: bool,
    /// The control that opened the search, also while its fields have focus.
    back: Origin,
    /// The current match by what it is, as the last frame's end found it (`Move::Hold`); ended
    /// by a move that chooses the current match by number (new words, a step, an open).
    held: Option<Box<Held>>,
    /// The replace row's words, while it shows (Ctrl+H); `None`: find only.
    with: Option<String>,
    /// What the last replace did, until the next move of the DM's.
    told: Option<Told>,
}

/// A find bar's life: closed (with the words it had, for the next open), or open.
#[derive(Clone, Debug, PartialEq)]
enum Bar {
    Closed { words: String },
    Open(Open),
}

impl Default for Bar {
    fn default() -> Self {
        Bar::Closed {
            words: String::new(),
        }
    }
}

/// Where a Ctrl+F came from.
#[derive(Clone, Debug, Default, PartialEq)]
enum Origin {
    /// The bar's own field or buttons: the keyboard goes back where it went before.
    #[default]
    Bar,
    /// The text of an editable note. Offer Replace even before any query exists.
    Editor(Option<FocusHandle>),
    /// Elsewhere, with the keyboard there (or nowhere): it goes back there.
    Outside(Option<FocusHandle>),
}

/// What happens to a find bar.
enum Move {
    /// Ctrl+F: open, or, open, take the keyboard again with the words selected.
    Open(Origin),
    /// Ctrl+H: as Ctrl+F, and the replace row shows.
    Replacing(Origin),
    /// The replace row's words.
    With(String),
    /// A replace was made: what it did, and the match it leaves current (by its place: the
    /// first match at or after the replaced words).
    Replaced {
        told: Told,
        after: Option<Held>,
    },
    Close,
    Words(String),
    Options(FindOptions),
    /// A selected phrase must not fall back to another occurrence while we count.
    Selected {
        words: String,
        editor: gpui::EntityId,
        range: Range<usize>,
    },
    Occurrence(usize, FindOptions),
    /// Enter (`true`) or Shift+Enter, over `total` matches.
    Step {
        forward: bool,
        total: usize,
    },
    /// The documents reported `total` matches in a frame; `found`: the held match is at that
    /// number now.
    Counted {
        total: usize,
        found: Option<usize>,
    },
    /// The current match is this one (the frame's end).
    Hold(Option<Held>),
    /// The current match came into view.
    Revealed,
    /// The field took the keyboard.
    Took,
}

impl Bar {
    /// The one function that moves a find bar.
    fn step(self, step: Move) -> Bar {
        match (self, step) {
            (Bar::Closed { words }, Move::Open(from)) => Bar::Open(Open {
                words,
                options: FindOptions::default(),
                current: Current::Counted(Some(0)),
                reveal: true,
                take_keyboard: true,
                held: None,
                back: from,
                with: None,
                told: None,
            }),
            (Bar::Open(open), Move::Open(back @ (Origin::Outside(_) | Origin::Editor(_)))) => {
                Bar::Open(Open {
                    take_keyboard: true,
                    back,
                    told: None,
                    ..open
                })
            }
            (Bar::Open(open), Move::Open(Origin::Bar)) => Bar::Open(Open {
                take_keyboard: true,
                told: None,
                ..open
            }),
            (bar, Move::Replacing(from)) => match bar.step(Move::Open(from)) {
                Bar::Open(open) => Bar::Open(Open {
                    with: Some(open.with.clone().unwrap_or_default()),
                    ..open
                }),
                closed => closed,
            },
            (Bar::Open(open), Move::With(with)) if open.with.is_some() => Bar::Open(Open {
                with: Some(with),
                told: None,
                ..open
            }),
            (Bar::Open(open), Move::Replaced { told, after }) => Bar::Open(Open {
                told: Some(told),
                held: after.map(Box::new),
                reveal: true,
                ..open
            }),
            (Bar::Open(open), Move::Close) => Bar::Closed { words: open.words },
            (Bar::Open(open), Move::Options(options)) => Bar::Open(Open {
                options,
                // Keep the selected occurrence if the new rules still match it.
                // Otherwise start at the first match when its document has none.
                current: Current::Counted(Some(0)),
                reveal: true,
                told: None,
                ..open
            }),
            (Bar::Open(open), Move::Words(words)) => Bar::Open(Open {
                words,
                current: Current::Counted(Some(0)),
                reveal: true,
                held: None,
                told: None,
                ..open
            }),
            (
                Bar::Open(open),
                Move::Selected {
                    words,
                    editor,
                    range,
                },
            ) => Bar::Open(Open {
                words,
                current: Current::Selection { editor, range },
                reveal: true,
                held: None,
                told: None,
                ..open
            }),
            (Bar::Open(open), Move::Occurrence(at, options)) => Bar::Open(Open {
                options,
                current: Current::Counted(Some(at)),
                reveal: true,
                ..open
            }),
            (Bar::Open(open), Move::Step { total: 0, .. }) => {
                Bar::Open(Open { told: None, ..open })
            }
            (Bar::Open(open), Move::Step { forward, total }) => {
                let at = match (open.current.index(), forward) {
                    (Some(at), true) => (at + 1) % total,
                    (Some(at), false) => (at + total - 1) % total,
                    (None, true) => 0,
                    (None, false) => total - 1,
                };
                Bar::Open(Open {
                    current: Current::Counted(Some(at)),
                    reveal: true,
                    held: None,
                    told: None,
                    ..open
                })
            }
            (Bar::Open(open), Move::Counted { total, found }) => {
                // At the end of a replacement pass only Next or Previous may wrap.
                let following = open.held.as_ref().is_some_and(|held| held.after_replace());
                let current = match found.or(open.current.index().filter(|_| !following)) {
                    _ if total == 0 => None,
                    Some(at) => Some(at.min(total - 1)),
                    None => None,
                };
                Bar::Open(Open {
                    current: Current::Counted(current),
                    ..open
                })
            }
            (Bar::Open(open), Move::Hold(held)) => Bar::Open(Open {
                held: held.map(Box::new),
                ..open
            }),
            (Bar::Open(open), Move::Revealed) => Bar::Open(Open {
                reveal: false,
                ..open
            }),
            (Bar::Open(open), Move::Took) => Bar::Open(Open {
                take_keyboard: false,
                ..open
            }),
            (bar, _) => bar,
        }
    }
}

#[derive(Default)]
struct State {
    /// A reader reached from search keeps the keyboard here across entry changes.
    reader: Option<FocusHandle>,
    /// A source editor's matches for this draft revision. A changed query
    /// clears them in FindHandle::step, even if the draft stayed the same.
    source: Option<(Revision, Found)>,
    bar: Bar,
    /// The open bar's words, made ready (`Needle`), made again only when they change.
    query: Option<Query>,
    /// The documents' matches in the last frame that drew them, in draw order.
    shown: Vec<Reported>,
    /// Each shown document's first match, counted over the documents before it, and the total:
    /// made again only when the shown documents or their matches change (`schedule`).
    starts: HashMap<ElementId, usize>,
    total: usize,
    /// The documents drawn so far in this frame and the number of matches they hold.
    drawing: Vec<Reported>,
    drawing_total: usize,
    /// This frame's end is scheduled (`schedule`).
    scheduled: bool,
    /// The DM's last left press in the window was in the text (`register`).
    pressed: bool,
}

/// A host's find in its text: the one handle its find bar and its documents share. Keep one per
/// place that shows a text (a page's note, a reader pane), not per note: the bar keeps its words
/// when the place shows another note, and every match is found again in it.
#[derive(Clone, Default)]
pub struct FindHandle(Rc<RefCell<State>>);

/// What a document draws of the find: its matches, which of them is current, and whether that
/// one still has to come into view.
#[derive(Clone)]
pub(super) struct Marks {
    pub found: Found,
    pub current: Option<usize>,
    pub reveal: bool,
    /// The current match is in an embed's words, which start at this source byte: the embed
    /// comes into view, and its own reader brings the match into view (`markdown::FindPart`).
    pub inner: Option<usize>,
}

/// An entry fact or action tile. Its text is drawn by the control itself.
#[derive(IntoElement)]
struct RowMark {
    id: ElementId,
    find: FindHandle,
    query: Query,
    words: String,
}

impl RenderOnce for RowMark {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let kept = window.use_keyed_state(self.id.clone(), cx, |_, _| {
            None::<(crate::design::memo::Revision, String, Found)>
        });
        let revision = self.query.revision();
        let found = match kept.read(cx) {
            Some((seen, words, found)) if *seen == revision && *words == self.words => {
                found.clone()
            }
            _ => {
                let hits = self
                    .query
                    .matches(&self.words, 0..self.words.len())
                    .into_iter()
                    .map(|hit| super::markdown::Match {
                        block: 0,
                        place: super::markdown::found::Place::Whole,
                        anchor: hit.start,
                        source: None,
                    })
                    .collect::<Vec<_>>();
                let found = Rc::new(Revised::new(hits));
                kept.update(cx, |kept, _| {
                    *kept = Some((revision, self.words, found.clone()))
                });
                found
            }
        };
        let marks = self.find.report(&self.id, found, None, window, cx);
        let mark = div().absolute().top_0().left_0().size_full();
        if marks.found.is_empty() {
            return mark;
        }
        let mark = if marks.current.is_some() {
            target(mark.bg(colors().found_current), "Current fact")
        } else {
            mark.bg(colors().found)
        };
        if marks.reveal {
            self.find.revealed();
            mark.child(super::reveal::reveal(super::reveal::Align::Least))
        } else {
            mark
        }
    }
}

/// Attach to a relative control. Match and reveal the whole row as for Markdown field rows.
pub(crate) fn row_mark(
    find: Option<&FindHandle>,
    id: &ElementId,
    words: impl FnOnce() -> String,
) -> Option<gpui::AnyElement> {
    let find = find?;
    Some(
        RowMark {
            id: ElementId::NamedChild(std::sync::Arc::new(id.clone()), "find-row".into()),
            query: find.query()?,
            find: find.clone(),
            words: words(),
        }
        .into_any_element(),
    )
}

impl FindHandle {
    fn step(&self, step: Move) {
        let mut state = self.0.borrow_mut();
        let bar = std::mem::take(&mut state.bar);
        state.bar = bar.step(step);
        // Recount only when the words or the matching rules change.
        let words = match &state.bar {
            Bar::Open(open) if !open.words.is_empty() => Some((open.words.as_str(), open.options)),
            _ => None,
        };
        let same = match (&state.query, words) {
            (Some(query), Some((words, options))) => {
                query.words() == words && query.options() == options
            }
            (None, None) => true,
            _ => false,
        };
        if !same {
            state.query = words.map(|(words, options)| {
                Rc::new(Revised::new(Needle::with_options(words, options)))
            });
            state.source = None;
            // A key before the next frame must never edit the old query's matches.
            state.shown.clear();
            state.starts.clear();
            state.total = 0;
        }
    }

    fn open_state(&self) -> Option<Open> {
        match &self.0.borrow().bar {
            Bar::Open(open) => Some(open.clone()),
            Bar::Closed { .. } => None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open_state().is_some()
    }

    /// The DM's words while the bar is open and holds some, made ready: what a document marks.
    pub(super) fn query(&self) -> Option<Query> {
        self.0.borrow().query.clone()
    }

    /// The keyboard place of a pane that shares its header with search.
    pub(super) fn reader_focus(&self, cx: &mut App) -> FocusHandle {
        self.0
            .borrow_mut()
            .reader
            .get_or_insert_with(|| cx.focus_handle())
            .clone()
    }

    /// Accept a search result. Ctrl+F now searches the open text in the
    /// pane with this handle (`Pane::find_in_header`). A preview never calls this.
    pub fn focus_reader(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.reader_focus(cx), cx);
    }

    /// Ctrl+F in the host: the bar opens, or, open, its field takes the keyboard again with its
    /// words selected. When the bar closes, the keyboard goes back where it was at the last
    /// Ctrl+F from outside the bar.
    pub fn open(&self, window: &mut Window, cx: &mut App) {
        let from = if bar_has_keyboard(window) {
            Origin::Bar
        } else {
            Origin::Outside(window.focused(cx))
        };
        self.step(Move::Open(from));
        window.refresh();
    }

    /// Escape or Close: the bar closes, the marks go, and the keyboard goes back where it was.
    pub fn close(&self, window: &mut Window, cx: &mut App) {
        let Some(open) = self.open_state() else {
            return;
        };
        self.leave();
        if let Origin::Editor(Some(back)) | Origin::Outside(Some(back)) = open.back {
            window.focus(&back, cx);
        }
        window.refresh();
    }

    /// A different control requested the keyboard as the host changed.
    /// Keep the query but do not move focus back to the previous reader.
    pub fn leave(&self) {
        self.step(Move::Close);
    }

    /// The host's handler of the find action (`.on_action(handle.on_find())`): the keyboard is in
    /// the host's text, so its bar opens.
    pub fn on_find(&self) -> impl Fn(&Find, &mut Window, &mut App) + 'static {
        let handle = self.clone();
        move |_, window, cx| {
            if layer_open(window, cx) {
                // A dialog or a menu is over the text: the window's Ctrl+F finds in it only.
                cx.propagate();
            } else {
                handle.open(window, cx);
            }
        }
    }

    /// The host's handler of Ctrl+H (`.on_action(handle.on_replace())`), on a host whose text
    /// its documents can replace (the note editor): the bar opens with its replace row.
    pub fn on_replace(&self) -> impl Fn(&FindReplace, &mut Window, &mut App) + 'static {
        let handle = self.clone();
        move |_, window, cx| {
            if layer_open(window, cx) {
                cx.propagate();
            } else {
                let from = if bar_has_keyboard(window) {
                    Origin::Bar
                } else {
                    Origin::Outside(window.focused(cx))
                };
                handle.step(Move::Replacing(from));
                window.refresh();
            }
        }
    }

    pub(super) fn in_editor(
        &self,
        editor: &super::NoteHandle,
        replace: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        if layer_open(window, cx) {
            cx.propagate();
            return;
        }
        let from = Origin::Editor(window.focused(cx));
        self.step(if replace {
            Move::Replacing(from)
        } else {
            Move::Open(from)
        });
        if let Some((editor, range, words)) = editor.find_selection(cx) {
            self.step(Move::Selected {
                editor,
                range,
                words,
            });
        }
        window.refresh();
    }

    fn set_with(&self, with: &str, window: &mut Window) {
        if self
            .open_state()
            .is_some_and(|open| open.with.as_deref().is_some_and(|now| now != with))
        {
            self.step(Move::With(with.to_owned()));
            window.refresh();
        }
    }

    /// Whether a document the last frame drew can replace its words.
    fn can_replace(&self) -> bool {
        self.0
            .borrow()
            .shown
            .iter()
            .any(|reported| reported.replace.is_some())
    }

    /// A formatted phrase may cross a hidden delimiter. Its first source byte is
    /// still exact. A whole row or a cell without a map has only a scroll anchor.
    fn edit_target(&self) -> Option<(EditAt, usize)> {
        use super::markdown::found::Place;
        let held = self.held()?;
        if held.at.source.is_none() && matches!(held.at.place, Place::Whole | Place::Cell { .. }) {
            return None;
        }
        let state = self.0.borrow();
        let part = state.shown.iter().find(|part| part.id == held.id)?;
        Some((part.replace.as_ref()?.edit.clone(), held.at.start()))
    }

    fn edit_match(&self, window: &mut Window, cx: &mut App) {
        if let Some((edit, start)) = self.edit_target()
            && edit(start, window, cx)
        {
            // The match may be in a different block than the original caret.
            self.leave();
            window.refresh();
        }
    }

    /// A further Replace after the last match shows the current count again.
    fn replacement(&self, window: &mut Window) -> Option<(Query, String)> {
        let query = self.query()?;
        let open = self.open_state()?;
        // Replace all also needs the new query's matches, never the preceding frame's.
        if matches!(open.current, Current::Selection { .. }) {
            return None;
        }
        let with = open.with?;
        if self.total() == 0 {
            self.go(true, window);
            return None;
        }
        Some((query, with))
    }

    /// Replace (Enter in the replace row): the current match becomes the replace row's words
    /// through its document's edit path, and the next match is current. A match no replace
    /// reaches stays, and the bar says so.
    pub fn replace_one(&self, window: &mut Window, cx: &mut App) {
        let (Some((query, with)), Some(held)) = (self.replacement(window), self.held()) else {
            return;
        };
        let replace = self
            .0
            .borrow()
            .shown
            .iter()
            .find(|reported| reported.id == held.id)
            .and_then(|reported| reported.replace.clone());
        let mut told = Told {
            left: usize::from(replace.is_some()),
            read_only: usize::from(replace.is_none()),
            ..Told::default()
        };
        let caret = replace
            .zip(held.at.source.as_ref())
            .and_then(|(replace, range)| {
                told.record((replace.apply)(
                    &query,
                    std::slice::from_ref(range),
                    &with,
                    window,
                    cx,
                ))
            });
        let next = if told.changed {
            // Keep the current match until the next frame finds it again.
            held
        } else {
            let after = caret.unwrap_or_else(|| {
                held.at
                    .source
                    .as_ref()
                    .map_or(held.at.anchor + 1, |r| r.end)
            });
            Held {
                at: super::markdown::Match {
                    block: held.at.block,
                    // No match is this place: the first at or after it is current.
                    place: super::markdown::found::Place::Source(after..after),
                    anchor: after,
                    source: None,
                },
                id: held.id,
            }
        };
        self.step(Move::Replaced {
            told,
            after: Some(next),
        });
        window.refresh();
    }

    /// Replace all (Ctrl+Alt+Enter): every match a replace reaches becomes the replace row's
    /// words, each document's as one edit (one Undo step); the bar says how many, and how many
    /// it could not reach.
    pub fn replace_all(&self, window: &mut Window, cx: &mut App) {
        let Some((query, with)) = self.replacement(window) else {
            return;
        };
        let shown = self.0.borrow().shown.clone();
        let mut told = Told::default();
        // An embed separates two parts of the same note. All of its own parts share
        // one callback with one revision and must go to it together, in source order.
        let mut drafts: Vec<(Replacer, Vec<Range<usize>>)> = Vec::new();
        for reported in shown {
            let Some(replace) = reported.replace else {
                told.read_only += reported.found.len();
                continue;
            };
            told.left += reported.found.len();
            let ranges = reported
                .found
                .iter()
                .filter_map(|found| found.source.clone());
            if let Some((last, batch)) = drafts.last_mut()
                && last.editor == replace.editor
            {
                batch.extend(ranges);
            } else {
                drafts.push((replace, ranges.collect()));
            }
        }
        for (replace, ranges) in drafts {
            if !ranges.is_empty() {
                told.record((replace.apply)(&query, &ranges, &with, window, cx));
            }
        }
        self.step(Move::Replaced { told, after: None });
        window.refresh();
    }

    /// A result excerpt knows the occurrence of its first matching word
    /// in the reader. Let the same find bar reveal it and step onward.
    pub(crate) fn excerpt(&self, word: &str, occurrence: usize, window: &mut Window, cx: &mut App) {
        self.open(window, cx);
        self.step(Move::Words(word.to_owned()));
        self.step(Move::Occurrence(occurrence, FindOptions::default()));
    }

    fn set_words(&self, words: &str, window: &mut Window) {
        if self.open_state().is_some_and(|open| open.words != words) {
            self.step(Move::Words(words.to_owned()));
            window.refresh();
        }
    }

    fn total(&self) -> usize {
        self.0.borrow().total
    }

    /// Enter (`forward`) or Shift+Enter: the next or previous match, which comes into view.
    pub fn go(&self, forward: bool, window: &mut Window) {
        let total = self.total();
        self.step(Move::Step { forward, total });
        window.refresh();
    }

    /// `3 of 12`, `No matches`, or nothing before the DM types; after a replace, what it did.
    fn count(&self) -> Option<SharedString> {
        let open = self.open_state()?;
        if open.words.is_empty() {
            return None;
        }
        if let Some(Told {
            done,
            kept_cells,
            kept_links,
            left,
            read_only,
            changed,
        }) = open.told
        {
            return Some(match (done, left) {
                (0, _) if changed => "Not replaced: the note changed".into(),
                (done, _) if changed => {
                    format!("Replaced {done}; the note changed, so the rest were not").into()
                }
                (0, 0) if kept_cells == 1 && kept_links == 0 && read_only == 0 => {
                    "Skipped to keep the table intact.".into()
                }
                (0, 0) if kept_links == 1 && kept_cells == 0 && read_only == 0 => {
                    "Link target skipped. Edit it in Source.".into()
                }
                _ if kept_cells > 0 || kept_links > 0 => {
                    let mut result = format!("Replaced {done}.");
                    if kept_links > 0 {
                        let targets = if kept_links == 1 {
                            "link target"
                        } else {
                            "link targets"
                        };
                        result
                            .push_str(&format!(" Skipped {kept_links} {targets}. Edit in Source."));
                    }
                    if kept_cells > 0 {
                        result
                            .push_str(&format!(" Skipped {kept_cells} to keep the table intact."));
                    }
                    if left > 0 {
                        result.push_str(&format!(" Skipped {left} for formatting."));
                    }
                    if read_only > 0 {
                        result.push_str(&format!(" {read_only} read only."));
                    }
                    result.into()
                }
                (0, 0) if read_only == 1 => "This match is read only.".into(),
                (_, 0) if read_only > 0 => {
                    format!("Replaced {done}. {read_only} read only.").into()
                }
                (_, _) if read_only > 0 => format!(
                    "Replaced {done}. Skipped {left} for formatting. {read_only} read only."
                )
                .into(),
                (_, 0) if matches!(open.current, Current::Counted(None)) && self.total() > 0 => {
                    format!("{} left. Next starts over.", self.total()).into()
                }
                (_, 0) => format!("Replaced {done}").into(),
                (0, 1) => "Not replaced: it crosses formatting".into(),
                (done, left) => format!("Replaced {done}; {left} left (formatting)").into(),
            });
        }
        let total = self.total();
        Some(match (total, open.current.index()) {
            (0, _) => "No matches".into(),
            (total, Some(at)) => format!("{} of {total}", at + 1).into(),
            (1, None) => "1 match".into(),
            (total, None) => format!("{total} matches").into(),
        })
    }

    /// Count the editor's text in the same bar as the reader. A match is the editor's
    /// own selection, so it stays in view when Escape gives the editor the keyboard.
    pub fn search_editor(
        &self,
        id: &ElementId,
        text: &str,
        revision: Revision,
        editor: &super::EditorHandle,
        window: &mut Window,
        cx: &mut App,
    ) {
        use super::markdown::found::{Match, Place};
        let Some(query) = self.query() else {
            return;
        };
        let found = {
            let mut state = self.0.borrow_mut();
            if state
                .source
                .as_ref()
                .is_some_and(|(seen, _)| *seen != revision)
            {
                state.source = None;
            }
            let (_, found) = state.source.get_or_insert_with(|| {
                let matches = query
                    .matches(text, 0..text.len())
                    .into_iter()
                    .map(|range| Match {
                        block: 0,
                        anchor: range.start,
                        place: Place::Words(range.clone()),
                        source: Some(range),
                    })
                    .collect();
                (revision, Rc::new(Revised::new(matches)))
            });
            Rc::clone(found)
        };
        let marks = self.report(id, found, None, window, cx);
        if marks.reveal
            && let Some(at) = marks.current
            && let Some(range) = &marks.found[at].source
        {
            editor.select(range.clone(), cx);
            self.revealed();
        }
    }

    /// Document `id` drew `found` in this frame. Draw the current match where it falls
    /// in this frame's document order. The frame's end publishes all the counts (`schedule`).
    pub(super) fn report(
        &self,
        id: &ElementId,
        found: Found,
        replace: Option<Replacer>,
        window: &mut Window,
        cx: &mut App,
    ) -> Marks {
        let (current, reveal) = {
            let mut state = self.0.borrow_mut();
            let (current, reveal) = match &state.bar {
                // An option change keeps a specific occurrence. Let the
                // recount locate it before asking any document to scroll.
                Bar::Open(open) if open.held.is_some() && state.shown.is_empty() => (None, false),
                Bar::Open(open) => (open.current.index(), open.reveal),
                Bar::Closed { .. } => (None, false),
            };
            #[cfg(test)]
            WALKED.with(|walked| walked.set(walked.get() + 1));
            // A changed query can move the first match from the note into an
            // offscreen embed. Only that embed should ask to scroll, even now.
            let current = current
                .and_then(|at| at.checked_sub(state.drawing_total))
                .filter(|at| *at < found.len());
            state.drawing_total += found.len();
            state.drawing.push(Reported {
                id: id.clone(),
                found: found.clone(),
                replace,
            });
            (current, reveal && current.is_some())
        };
        self.schedule(window, cx);
        Marks {
            found,
            current,
            reveal,
            inner: None,
        }
    }

    /// The current match came into view.
    pub(super) fn revealed(&self) {
        self.step(Move::Revealed);
    }

    /// The frame's end runs once, deferred until the window's draw is over: this frame's
    /// documents become the ones counted, and a changed count draws again.
    fn schedule(&self, window: &mut Window, cx: &mut App) {
        if std::mem::replace(&mut self.0.borrow_mut().scheduled, true) {
            return;
        }
        let handle = self.clone();
        window.defer(cx, move |window, _| {
            let (changed, found) = {
                let mut state = handle.0.borrow_mut();
                state.scheduled = false;
                let drawing = std::mem::take(&mut state.drawing);
                state.drawing_total = 0;
                #[cfg(test)]
                WALKED.with(|walked| walked.set(walked.get() + drawing.len()));
                let same = drawing.len() == state.shown.len()
                    && drawing.iter().zip(&state.shown).all(|(now, was)| {
                        now.id == was.id && now.found.revision() == was.found.revision()
                    });
                if !same {
                    let mut total = 0;
                    state.starts.clear();
                    for reported in &drawing {
                        state.starts.entry(reported.id.clone()).or_insert(total);
                        total += reported.found.len();
                    }
                    state.total = total;
                }
                let (changed, found) = match &state.bar {
                    Bar::Open(Open {
                        current: Current::Selection { editor, range },
                        ..
                    }) => {
                        let found = drawing.iter().find_map(|part| {
                            if part.replace.as_ref()?.editor != *editor {
                                return None;
                            }
                            let at = part.found.iter().position(|m| range.contains(&m.start()))?;
                            Some(state.starts.get(&part.id)? + at)
                        });
                        (true, found)
                    }
                    // A skipped replacement also advances, even when no words changed.
                    Bar::Open(Open {
                        held: Some(held), ..
                    }) if !same || held.after_replace() => {
                        let found = locate(held, &drawing, &state.starts);
                        (!same || found.is_some(), found)
                    }
                    _ => (!same, None),
                };
                state.shown = drawing;
                (changed, found)
            };
            let total = handle.total();
            handle.step(Move::Counted { total, found });
            let held = handle.held();
            handle.step(Move::Hold(held));
            if changed {
                window.refresh();
            }
        });
    }

    /// The current match by what it is, in the documents the last frame counted.
    fn held(&self) -> Option<Held> {
        let state = self.0.borrow();
        let Bar::Open(Open {
            current: Current::Counted(Some(current)),
            ..
        }) = &state.bar
        else {
            return None;
        };
        state.shown.iter().find_map(|reported| {
            let start = *state.starts.get(&reported.id)?;
            let at = current.checked_sub(start)?;
            let found = reported.found.get(at)?;
            Some(Held {
                id: reported.id.clone(),
                at: found.clone(),
            })
        })
    }

    /// The text's place: put it in the element that holds the text and its bar (made `relative`).
    /// Ctrl+F there with the keyboard on no control opens the bar after a press in the text, or
    /// when the window's part has no search field (`fallback`).
    pub fn region(&self) -> impl IntoElement {
        register(Target::Text(self.clone()))
    }

    /// The bar's field took the keyboard.
    fn took(&self) {
        self.step(Move::Took);
    }

    fn take_keyboard(&self) -> bool {
        self.open_state().is_some_and(|open| open.take_keyboard)
    }

    /// A reader with several documents restores a Find by its occurrence
    /// across the whole reader. Keep the same matching rules.
    pub(crate) fn current_match(&self) -> Option<crate::lookup::panel_view::ReaderMatch> {
        let open = self.open_state()?;
        let occurrence = open.current.index()?;
        let source = self.held()?.at.source;
        Some(crate::lookup::panel_view::ReaderMatch {
            words: open.words,
            options: open.options,
            occurrence,
            source,
        })
    }

    pub(crate) fn restore_match(
        &self,
        found: crate::lookup::panel_view::ReaderMatch,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.open(window, cx);
        self.step(Move::Words(found.words));
        self.step(Move::Occurrence(found.occurrence, found.options));
    }

    /// Source byte of the match in a single-document reader.
    pub(crate) fn current_source(&self) -> Option<usize> {
        Some(self.held()?.at.start())
    }

    #[cfg(test)]
    pub(crate) fn current(&self) -> Option<usize> {
        self.open_state().and_then(|open| open.current.index())
    }
}

/// The find bar of a note or a reader: the DM's words, the count (`3 of 12`), Previous, Next and
/// Close, one control high, over the text it finds in. Closed, it draws nothing. The host puts
/// the handle's `region` around the text and the bar, and `on_find` on that element.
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

    /// The editor owns the bar, even before a query has any reported matches.
    pub(super) fn editable(mut self) -> Self {
        self.editable = true;
        self
    }

    /// The field's faint words (`Find in note`).
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// In a narrow editor, give each field a line and keep the controls below it.
    pub fn stacked(mut self, stacked: bool) -> Self {
        self.stacked = stacked;
        self
    }

    /// Reuse a toolbar or search row. Its host already separates it from the next row.
    pub fn in_header(mut self) -> Self {
        self.gap_below = gpui::px(0.);
        self
    }

    fn options(
        &self,
        menu: ElementId,
        button: ElementId,
        options: FindOptions,
        editable: bool,
    ) -> super::MenuButton {
        let trigger = IconButton::new(button, icons::FILTER, "Find options")
            .toggled(options != FindOptions::default());
        let mut menu = super::MenuButton::icon(menu, trigger);
        for (label, checked, changed) in [
            (
                "Match case",
                options.match_case,
                FindOptions {
                    match_case: !options.match_case,
                    ..options
                },
            ),
            (
                "Whole word",
                options.whole_word,
                FindOptions {
                    whole_word: !options.whole_word,
                    ..options
                },
            ),
        ] {
            let handle = self.handle.clone();
            menu = menu.item(super::MenuItem::new(label).checked(checked).on_click(
                move |_, window, _| {
                    handle.step(Move::Options(changed));
                    window.refresh();
                },
            ));
        }
        if editable {
            let handle = self.handle.clone();
            menu = menu.items_when_open(move || {
                let blocked = handle
                    .edit_target()
                    .is_none()
                    .then_some("Find a match in editable text.");
                vec![
                    super::MenuItem::new("Edit match")
                        .key("Ctrl+Enter")
                        .rule_before()
                        .blocked(blocked)
                        .on_click(move |_, window, cx| handle.edit_match(window, cx)),
                ]
            });
        }
        menu
    }
}

impl RenderOnce for FindBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let handle = self.handle.clone();
        let Some(open) = handle.open_state() else {
            return div().into_any_element();
        };
        // A frame where no document drew still counts (none).
        handle.schedule(window, cx);
        let child =
            |name: &str| ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), name.into());
        let take = open.take_keyboard;
        if take {
            handle.took();
        }
        let words = handle.clone();
        let field = TextField::new(child("field"), open.words.clone())
            .placeholder(self.placeholder.clone())
            .name("Find")
            .focus_selected(take)
            .on_change(move |now, window, _| words.set_words(now, window));
        let count = handle.count().map(|count| {
            let element = super::secondary_text(count);
            let element = if self.stacked {
                element.max_w_full()
            } else if open.told.is_some() {
                // A long replacement result can wrap. Leave room for the query even in Notes.
                element.max_w(gpui::relative(0.5))
            } else {
                element.whitespace_nowrap()
            };
            target(element, "Find count")
        });
        let (previous, next, close) = (handle.clone(), handle.clone(), handle.clone());
        let (on_next, on_previous, on_close) = (handle.clone(), handle.clone(), handle.clone());
        let (on_one, on_all) = (handle.clone(), handle.clone());
        // The note can offer Replace from the first keystroke. A reader that
        // owns several documents can also report an editable part later.
        let editable =
            self.editable || matches!(open.back, Origin::Editor(_)) || handle.can_replace();
        let options = self.options(
            child("options-menu"),
            child("options"),
            open.options,
            editable,
        );
        let on_edit = handle.clone();
        let replace = open.with.clone().filter(|_| editable).map(|with| {
            let words = handle.clone();
            let (one, all) = (handle.clone(), handle.clone());
            let field = TextField::new(child("with"), with)
                .placeholder("Replace with")
                .name("Replace with")
                .on_change(move |now, window, _| words.set_with(now, window));
            let field = div().key_context(REPLACE).child(field);
            let buttons = [
                Button::quiet(child("replace"), "Replace")
                    .hint("Replace this match (Enter in the field)")
                    .on_click(move |_, window, cx| one.replace_one(window, cx)),
                Button::quiet(child("replace-all"), "Replace all")
                    .hint("Replace every editable match (Ctrl+Alt+Enter)")
                    .on_click(move |_, window, cx| all.replace_all(window, cx)),
            ];
            if self.stacked {
                super::v_flex()
                    .gap(XS)
                    .child(field.w_full())
                    .child(super::button::line(buttons))
            } else {
                super::h_flex()
                    .gap(XS)
                    .w_full()
                    .pb(S)
                    .child(field.flex_1().min_w_0())
                    .children(buttons)
            }
        });
        let more = handle.clone();
        let expand = (open.with.is_none() && editable).then(|| {
            Button::quiet(child("show-replace"), "Replace")
                .hint("Show Replace (Ctrl+H)")
                .on_click(move |_, window, _| {
                    more.step(Move::Replacing(Origin::Bar));
                    window.refresh();
                })
        });
        let navigation = [
            IconButton::new(child("previous"), icons::UP, "Previous match")
                .hint("Previous match (Shift+Enter)")
                .on_click(move |_, window, _| previous.go(false, window)),
            IconButton::new(child("next"), icons::DOWN, "Next match")
                .hint("Next match (Enter)")
                .on_click(move |_, window, _| next.go(true, window)),
            IconButton::new(child("close"), icons::CLOSE, "Close find")
                .hint("Close find (Escape)")
                .on_click(move |_, window, cx| close.close(window, cx)),
        ];
        let bar = div()
            .key_context(BAR)
            .on_action(handle.on_find())
            .on_action(handle.on_replace())
            .on_action(move |_: &NextMatch, window, _| on_next.go(true, window))
            .on_action(move |_: &PreviousMatch, window, _| on_previous.go(false, window))
            .on_action(move |_: &EditMatch, window, cx| on_edit.edit_match(window, cx))
            .on_action(move |_: &CloseFind, window, cx| on_close.close(window, cx))
            .on_action(move |_: &ReplaceMatch, window, cx| on_one.replace_one(window, cx))
            .on_action(move |_: &ReplaceAll, window, cx| on_all.replace_all(window, cx))
            .flex()
            .flex_col()
            .w_full()
            .when(self.editable, |bar| {
                bar.max_w(crate::gui::theme::LIST_MEASURE)
            });
        if self.stacked {
            return bar
                .gap(XS)
                .pb(S)
                .child(field)
                .children(replace)
                .child(
                    super::wrapping_row()
                        .gap(XS)
                        .justify_between()
                        .children(expand)
                        .children(count)
                        .child(
                            super::h_flex()
                                .gap(XS)
                                .ml_auto()
                                .child(options)
                                .children(navigation),
                        ),
                )
                .into_any_element();
        }
        let row = super::h_flex()
            .gap(XS)
            .w_full()
            .pb(self.gap_below)
            .child(div().flex_1().min_w_0().self_start().child(field))
            .children(expand)
            .children(count);
        let Some(replace) = replace else {
            return bar
                .child(row.child(options).children(navigation))
                .into_any_element();
        };
        // The editor's bar grows upward. Keep the navigation at its lower right.
        // A reader grows downward from its header. Drawing the controls last
        // keeps Tab and Shift+Tab going directly between the two fields.
        let room = (Density::Read.control() + XS) * navigation.len() as f32;
        // In a bottom bar, keep the options above the navigation so the
        // replacement field has room even in the narrowest Notes panel.
        let extra = if self.editable {
            gpui::px(0.)
        } else {
            IconButton::SIZE + XS
        };
        bar.relative()
            .child(row.pr(room + extra))
            .child(replace.when(self.editable, |row| row.pr(room)))
            .child(
                super::h_flex()
                    .absolute()
                    .top_0()
                    .right(if self.editable { gpui::px(0.) } else { room })
                    .h(CONTROL_HEIGHT)
                    .child(options),
            )
            .child(
                super::h_flex()
                    .absolute()
                    .when(self.editable, |row| row.bottom(S))
                    .when(!self.editable, |row| row.top_0())
                    .right_0()
                    .h(CONTROL_HEIGHT)
                    .gap(XS)
                    .children(navigation),
            )
            .into_any_element()
    }
}

/// What Ctrl+F goes to when no note or reader on the keyboard's path took it.
#[derive(Clone)]
pub(super) enum Target {
    /// A search field: it takes the keyboard with its words selected.
    Search(Entity<InputState>),
    /// A text with a find bar (`FindHandle::region`): its bar opens.
    Text(FindHandle),
}

/// The targets one window drew in its last frame, each with its bounds, and the page's place.
#[derive(Default)]
struct Drawn {
    targets: Vec<(Target, Bounds<Pixels>)>,
    page: Option<Bounds<Pixels>>,
    /// The top raised layer's first target (`layer_start`): a layer paints after the window
    /// under it, so the targets from here on are the ones in it.
    layer: Option<usize>,
}

/// Each window's targets (`Drawn`), by window: a window's own, never another's.
#[derive(Default)]
struct Targets(HashMap<AnyWindowHandle, Drawn>);

impl gpui::Global for Targets {}

/// The window closed (`kit::window_closed`): its entry goes.
pub(super) fn forget(id: gpui::WindowId, cx: &mut App) {
    if cx.has_global::<Targets>() {
        cx.global_mut::<Targets>()
            .0
            .retain(|handle, _| handle.window_id() != id);
    }
}

/// Whether the app keeps an entry for the window `id`: for tests.
#[cfg(test)]
pub(super) fn keeps(id: gpui::WindowId, cx: &App) -> bool {
    cx.try_global::<Targets>()
        .is_some_and(|map| map.0.keys().any(|handle| handle.window_id() == id))
}

fn drawn<R>(window: &Window, cx: &mut App, act: impl FnOnce(&mut Drawn) -> R) -> R {
    let handle = window.window_handle();
    act(cx.default_global::<Targets>().0.entry(handle).or_default())
}

/// The window starts a frame: the targets it drew before go (its root calls this as it renders).
pub fn begin_frame(window: &Window, cx: &mut App) {
    drawn(window, cx, |drawn| {
        drawn.targets.clear();
        drawn.page = None;
        drawn.layer = None;
    });
}

/// A raised layer (a dialog, a menu, a full-size figure) starts here: its first child, or its
/// element's paint calls `layer_painted`. While a layer is drawn, Ctrl+F goes only to a target
/// in the top one, and to nothing under it (`fallback`).
pub fn layer_start() -> impl IntoElement {
    gpui::canvas(|_, _, _| {}, |_, _, window, cx| layer_painted(window, cx))
        .absolute()
        .size_0()
}

/// A raised layer paints now: the targets painted from here on are in it (`layer_start`).
pub fn layer_painted(window: &Window, cx: &mut App) {
    super::markdown::select::cancel(window, cx);
    drawn(window, cx, |drawn| drawn.layer = Some(drawn.targets.len()));
}

/// Whether a raised layer was drawn in the window's last frame.
fn layer_open(window: &Window, cx: &mut App) -> bool {
    drawn(window, cx, |drawn| drawn.layer.is_some())
}

/// Whether a raised layer was drawn in the window's last frame (`kit::undo_key`).
pub(super) fn layer_drawn(window: &Window, cx: &mut App) -> bool {
    layer_open(window, cx)
}

/// Tell the window where `target` was painted, at each paint, over its parent's bounds (the
/// parent is `relative`).
pub(super) fn register(target: Target) -> impl IntoElement {
    super::on_paint(move |bounds, window, cx| {
        if let Target::Text(handle) = &target {
            // A left press in the text makes it the one the page's Ctrl+F finds in, while
            // the keyboard stays with the page (`fallback`); a press elsewhere ends that.
            let handle = handle.clone();
            window.on_mouse_event(move |event: &gpui::MouseDownEvent, phase, _, _| {
                if phase.capture() && event.button == gpui::MouseButton::Left {
                    handle.0.borrow_mut().pressed = bounds.contains(&event.position);
                }
            });
        }
        let target = target.clone();
        drawn(window, cx, |drawn| drawn.targets.push((target, bounds)));
    })
}

/// The page's place (the shell's page area): a target outside it is in the side panel.
pub fn page_region() -> impl IntoElement {
    super::on_paint(|bounds, window, cx| drawn(window, cx, |drawn| drawn.page = Some(bounds)))
}

/// The window's Ctrl+F when nothing on the keyboard's path took it, in the part of the window the
/// keyboard is in: the top raised layer while one is drawn (`layer_start`), else the side panel
/// when `side` has it, else the page, `page`:
///
/// 1. In a search field: its words are selected.
/// 2. With the keyboard at rest (on `page` or `side`, no control holding it) after the DM's last
///    press was in a text with a find: that text's bar opens.
/// 3. The first search field drawn takes the keyboard with its words selected.
/// 4. The first text with a find opens its bar.
///
/// True when one did, and always while a layer is drawn: nothing under it takes the key.
pub fn fallback(
    page: &FocusHandle,
    side: Option<&FocusHandle>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let in_side = side.is_some_and(|side| side.contains_focused(window, cx));
    let at_rest = page.is_focused(window) || side.is_some_and(|side| side.is_focused(window));
    let (targets, region, layer) = drawn(window, cx, |drawn| {
        let layer = drawn.layer;
        let from = layer.unwrap_or(0).min(drawn.targets.len());
        (drawn.targets[from..].to_vec(), drawn.page, layer)
    });
    let here = |at: &Bounds<Pixels>| {
        layer.is_some() || region.is_none_or(|page| page.contains(&at.center()) != in_side)
    };
    let typing = targets.iter().find_map(|(target, _)| match target {
        Target::Search(input) if focused(input, window, cx) => Some(input.clone()),
        _ => None,
    });
    let pressed = at_rest
        .then(|| {
            targets.iter().find_map(|(target, at)| match target {
                Target::Text(handle) if here(at) && handle.0.borrow().pressed => {
                    Some(handle.clone())
                }
                _ => None,
            })
        })
        .flatten();
    let search = || {
        targets.iter().find_map(|(target, at)| match target {
            Target::Search(input) if here(at) => Some(input.clone()),
            _ => None,
        })
    };
    let text = || {
        targets.iter().find_map(|(target, at)| match target {
            Target::Text(handle) if here(at) => Some(handle.clone()),
            _ => None,
        })
    };
    match (typing, pressed) {
        (Some(input), _) => select_search(&input, window, cx),
        (None, Some(handle)) => handle.open(window, cx),
        (None, None) => match (search(), text()) {
            (Some(input), _) => select_search(&input, window, cx),
            (None, Some(handle)) => handle.open(window, cx),
            (None, None) => return layer.is_some(),
        },
    }
    true
}

/// The search field takes the keyboard, its words selected.
fn select_search(input: &Entity<InputState>, window: &mut Window, cx: &mut App) {
    input.update(cx, |input, cx| input.focus(window, cx));
    window.dispatch_action(Box::new(gpui_component::input::SelectAll), cx);
}

/// Whether a search field's `input` has the keyboard.
fn focused(input: &Entity<InputState>, window: &Window, cx: &App) -> bool {
    input.read(cx).focus_handle(cx).is_focused(window)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str, found: &[Range<usize>]) -> Vec<String> {
        found
            .iter()
            .map(|range| text[range.clone()].to_owned())
            .collect()
    }

    #[test]
    fn matches_keep_character_boundaries() {
        // A character whose lower case is two (İ: i and a dot) matches only whole.
        assert!(matches("İ", 0..2, "i").is_empty());
        // A capital whose lower case has fewer bytes (ẞ, three; ß, two): the match ends on the
        // source's boundary.
        let street = "STRAẞE straße";
        assert_eq!(
            words(street, &matches(street, 0..street.len(), "Straße")),
            ["STRAẞE", "straße"]
        );
        // A pasted query that nearly matches a long run: the search finds no place to try. The
        // search is `memmem`'s Two-Way, linear in the text and query for any input; the count
        // here shows the matcher adds no try per place on top of it.
        let run = "a".repeat(20_000);
        let query = format!("{}b", "a".repeat(10_000));
        crate::matching::FIND_TRIED.with(|tried| tried.set(0));
        assert!(matches(&run, 0..run.len(), &query).is_empty());
        assert_eq!(
            crate::matching::FIND_TRIED.with(std::cell::Cell::get),
            0,
            "the near miss tries nothing"
        );
    }

    fn character_edges(text: &str) -> Vec<usize> {
        text.char_indices()
            .map(|(byte, _)| byte)
            .chain([text.len()])
            .collect()
    }

    /// Inspect each possible original slice in order. The comparison uses neither a folded
    /// byte map nor a search algorithm, so it checks both the matches and their positions.
    fn reference_matches(
        text: &str,
        within: Range<usize>,
        query: &str,
        options: FindOptions,
    ) -> Vec<Range<usize>> {
        if query.is_empty() {
            return Vec::new();
        }
        let lower: Vec<_> = query.chars().flat_map(char::to_lowercase).collect();
        let edges = character_edges(&text[within.clone()]);
        let mut found = Vec::new();
        let mut next = within.start;
        for (index, &start) in edges.iter().enumerate() {
            let start = within.start + start;
            if start < next {
                continue;
            }
            for &end in &edges[index + 1..] {
                let end = within.start + end;
                let slice = &text[start..end];
                let equal = if options.match_case {
                    slice == query
                } else {
                    slice
                        .chars()
                        .flat_map(char::to_lowercase)
                        .eq(lower.iter().copied())
                };
                let neighbours = [
                    text[..start].chars().next_back(),
                    text[end..].chars().next(),
                ];
                let inside_word = neighbours.into_iter().flatten().any(char::is_alphanumeric);
                if equal && (!options.whole_word || !inside_word) {
                    found.push(start..end);
                    next = end;
                    break;
                }
            }
        }
        found
    }

    #[test]
    fn matches_agree_with_a_character_slice_scan() {
        for (word, query) in [
            ("Ash", "ash"),
            ("Café", "CAFÉ"),
            ("İ", "i"),
            ("İ", "i\u{307}"),
            ("STRAẞE", "straße"),
            ("a", "a"),
            ("aaa", "aa"),
            ("a-A-a", "a-a"),
            ("Café", "ash"),
            ("Ash", ""),
        ] {
            // Word boundaries can be outside the bounds of the searched selection.
            for (before, after) in [("", ""), ("É", "!"), ("!", "é"), ("!", "!")] {
                let text = format!("{before}{word}{after} {word}");
                let selection = before.len()..before.len() + word.len();
                for match_case in [false, true] {
                    for whole_word in [false, true] {
                        let options = FindOptions {
                            match_case,
                            whole_word,
                        };
                        let needle = Needle::with_options(query, options);
                        for within in [0..text.len(), selection.clone()] {
                            assert_eq!(
                                needle.matches(&text, within.clone()),
                                reference_matches(&text, within.clone(), query, options),
                                "{text:?}, {query:?}, {within:?}, {options:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// The words are made ready (`Needle`) once for each change of them: the moves of a frame
    /// (a count, a held match, a reveal) keep the same query, so a document's kept matches stay.
    /// A fixed run of moves, so a fault fails here and does not loop.
    #[test]
    fn the_words_are_made_ready_once_for_each_change() {
        let handle = FindHandle::default();
        crate::matching::FIND_NEEDLES.with(|needles| needles.set(0));
        handle.step(Move::Open(Origin::Outside(None)));
        assert!(handle.query().is_none(), "no words, no query");
        handle.step(Move::Words("Café 🐉".into()));
        let first = handle.query().expect("the query").revision();
        for _ in 0..10 {
            handle.step(Move::Counted {
                total: 3,
                found: None,
            });
            handle.step(Move::Hold(None));
            handle.step(Move::Revealed);
            handle.step(Move::Step {
                forward: true,
                total: 3,
            });
        }
        assert_eq!(
            handle.query().expect("the query").revision(),
            first,
            "the frame's moves keep the query"
        );
        handle.step(Move::Words("ash".into()));
        assert_ne!(handle.query().expect("the query").revision(), first);
        assert_eq!(
            crate::matching::FIND_NEEDLES.with(std::cell::Cell::get),
            2,
            "one needle per change"
        );
        handle.step(Move::Close);
        assert!(handle.query().is_none(), "a closed bar has no query");
    }

    /// The current match is kept by what it is: when opening a block adds a match
    /// before it, it is the same match at a new number; when it is gone, the next one of its
    /// document.
    #[test]
    fn the_current_match_is_kept_by_what_it_is() {
        use super::super::markdown::found::{Match, Place};
        let words = |block: usize, at: usize| Match {
            block,
            place: Place::Words(at..at + 3),
            anchor: at,
            source: None,
        };
        let report = |id: &str, found: Vec<Match>| Reported {
            id: ElementId::Name(id.to_owned().into()),
            found: Rc::new(Revised::new(found)),
            replace: None,
        };
        let other = report("other", vec![words(0, 0), words(1, 9)]);
        let note = report("note", vec![words(0, 4), words(2, 40), words(3, 70)]);
        let held = Held {
            id: ElementId::Name("note".into()),
            at: words(2, 40),
        };
        let starts = |drawing: &[Reported]| {
            let mut total = 0;
            let mut starts = HashMap::new();
            for reported in drawing {
                starts.insert(reported.id.clone(), total);
                total += reported.found.len();
            }
            starts
        };
        let drawing = [other.clone(), note];
        assert_eq!(locate(&held, &drawing, &starts(&drawing)), Some(3));
        // The open block adds a match before it (its source, in block 1).
        let opened = report(
            "note",
            vec![
                words(0, 4),
                Match {
                    block: 1,
                    place: Place::Source(20..23),
                    anchor: 20,
                    source: Some(20..23),
                },
                words(2, 40),
                words(3, 70),
            ],
        );
        let drawing = [other.clone(), opened];
        assert_eq!(locate(&held, &drawing, &starts(&drawing)), Some(4));
        // The held match is gone: the next of its document.
        let gone = report("note", vec![words(0, 4), words(3, 70)]);
        let drawing = [other, gone];
        assert_eq!(locate(&held, &drawing, &starts(&drawing)), Some(3));
        let after = Held {
            id: held.id,
            at: Match {
                block: 3,
                place: Place::Source(73..73),
                anchor: 73,
                source: None,
            },
        };
        assert_eq!(locate(&after, &drawing, &starts(&drawing)), None);
        let [other, gone] = drawing;
        let drawing = [gone, other];
        assert_eq!(locate(&after, &drawing, &starts(&drawing)), Some(2));
    }

    #[test]
    fn the_bar_moves_through_the_matches_and_wraps() {
        let bar = Bar::default().step(Move::Open(Origin::Outside(None)));
        let bar = bar.step(Move::Words("ash".into()));
        assert!(matches!(&bar, Bar::Open(open) if open.current.index() == Some(0) && open.reveal));
        let bar = bar.step(Move::Revealed).step(Move::Step {
            forward: false,
            total: 3,
        });
        assert!(matches!(&bar, Bar::Open(open) if open.current.index() == Some(2) && open.reveal));
        let bar = bar.step(Move::Step {
            forward: true,
            total: 3,
        });
        assert!(matches!(&bar, Bar::Open(open) if open.current.index() == Some(0)));
        // Fewer matches after an edit: the current one stays in the list; none leaves none.
        let bar = bar
            .step(Move::Step {
                forward: false,
                total: 3,
            })
            .step(Move::Counted {
                total: 2,
                found: None,
            });
        assert!(matches!(&bar, Bar::Open(open) if open.current.index() == Some(1)));
        let bar = bar.step(Move::Counted {
            total: 0,
            found: None,
        });
        assert!(matches!(&bar, Bar::Open(open) if open.current.index().is_none()));
        // With the same search words there may already be a numbered
        // match. A new selection must wait for its own source position.
        let bar = bar
            .step(Move::Occurrence(0, FindOptions::default()))
            .step(Move::Selected {
                words: "ash".into(),
                editor: gpui::EntityId::from(1_u64),
                range: 9..12,
            });
        assert!(matches!(&bar, Bar::Open(open) if open.current.index().is_none()));
        let bar = bar.step(Move::Counted {
            total: 2,
            found: None,
        });
        assert!(matches!(&bar, Bar::Open(open) if open.current.index().is_none()));
        // Closed, it keeps the words for the next open.
        let bar = bar.step(Move::Close);
        assert_eq!(
            bar,
            Bar::Closed {
                words: "ash".into()
            }
        );
        assert!(
            matches!(bar.step(Move::Open(Origin::Outside(None))), Bar::Open(open) if open.words == "ash")
        );
    }
}
