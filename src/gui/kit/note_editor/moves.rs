//! The note editor's state and the one dispatcher of its inputs (`NoteState::input`). Every
//! handler of the kit's element calls only that function: a key, a press on a drawn block or in
//! the open block, a task box, a blur, a focus. The model and the text area (`Note`) are private
//! to this module, so no handler can reach them another way.
//!
//! The draft owns the words. Each input runs as the DM's move, then its edits go to the draft in
//! the same event (`flush`, through `on_edit`); a `NoteHandle` call from the caller leaves its
//! edits to the end of the event (`defer_flush`), since the caller is busy then. The editor's
//! words follow the draft only by its snapshot (`follow`).
use super::super::field::{self, LinkPress, Links};
use super::super::markdown::table::{self, Action as TableAction, Editor as TableEditor};
use super::super::markdown::{DrawnRow, SourceProbe, TaskAct};
use super::super::markdown_source::{PastePlain, ToggleEmphasis, ToggleStrong};
use super::super::rich_paste;
use super::{NoteHandle, NoteRead, OnEdit, OnMove, OnStep};
use crate::gui::theme::TypeFace;
use crate::gui::theme::{Type, colors};
use gpui::{
    Action, App, AppContext as _, Context, Div, Entity, EntityInputHandler as _, FocusHandle,
    Focusable as _, InteractiveElement, Pixels, Point, ScrollHandle, SharedString, Subscription,
    Window, point, prelude::*, px,
};
use gpui_base::input::{SelectionUnitKind as SelectionUnit, line_range_at, word_range_at};
use gpui_component::input::{self as library, InputEditsEvent, InputEvent, TextareaState};
use note::Note;
use splat_content_ui::note_editor::history::{self, BodyRevision, Snapshot};
use splat_content_ui::note_editor::markdown_keys::MarkdownKey;
use splat_content_ui::note_editor::table::{Cell as TableCell, Insert, Move as CellMove};
use splat_content_ui::note_editor::{
    BlockKind, CopiedNote, Follow, FreshLine, NoteByte, NoteModel, NotePaste, PartRule, Seat,
    SeatByte, Selection, Stamped, Toward, Window as NoteWindow, floor_boundary, slice,
};
use std::ops::Range;

#[path = "note_owner.rs"]
mod note;
#[cfg(test)]
pub(crate) use note::SET_VALUES;

mod links;
#[cfg(test)]
pub(crate) use links::ROWS_ASKED;

mod folds;
mod spelling;
pub(super) use spelling::{context_layer, spell_result};

/// A delayed action belongs to one source selection in one presentation.
/// Switching to Source or opening a cell can change what a paste means even
/// when neither the Markdown nor the selection bytes changed.
#[derive(Clone, Copy, PartialEq)]
struct InputTarget {
    selection: Stamped<Option<Selection>>,
    cell: Option<TableCell>,
    source: bool,
}

impl InputTarget {
    fn capture(model: &NoteModel) -> Option<Self> {
        model.selection()?;
        Some(Self::of(model))
    }

    fn of(model: &NoteModel) -> Self {
        Self {
            selection: model.stamp(model.selection()),
            cell: model.active_cell(),
            source: model.is_source(),
        }
    }

    fn current(self, model: &NoteModel) -> bool {
        Self::of(model) == self
    }
}

/// The mouse on the note: the one state of every press and drag (`NoteState::pointer` is its
/// one function of moves, and it names every pair of state and step). The editor owns every
/// drag: a left press in the open block is the editor's, and it prevents the default, so the text
/// area's own press returns at once (gpui-base's `on_mouse_down`), and its own drag starts only
/// from that press.
///
/// While the left button is held, no block opens or closes: a press changes nothing in the model,
/// a drag holds its selection with the seat as it was (`NoteModel::hold`), and the release
/// commits it (a click's caret, a drag's range) in one move, when the blocks it touches open.
/// So the drawn rows under the pointer stay where they are for the whole press, and the byte under
/// the pointer (`byte_at`) is read on one frame from the press to the release. Each byte is
/// stamped with the words it is of: a load or an edit makes it of no words, and that ends the
/// press. A drag is over when the model holds no more (a key, a write or a load ended the hold).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pointer {
    Idle,
    /// The button is held after a press, and the pointer is still within the click's allowance (`near`) of it.
    /// A release commits it as a click; a move past the slop starts a hold.
    Pressed(Held),
    /// A left press came while the frame on screen did not show the model as it is (`Answer::
    /// NotYet`): it is made at the next paint, at `origin`; `pointer` is where the pointer went
    /// since, `moved` whether it moved with the button held, and `up` whether the button came
    /// up.
    Waiting {
        press: Press,
        origin: Point<Pixels>,
        shift: bool,
        clicks: usize,
        pointer: Point<Pixels>,
        moved: bool,
        up: bool,
    },
    /// The button is held and the pointer moved past the slop: the model holds the press's
    /// selection (`grip`) with its head moved to the byte under the pointer in the frame on
    /// screen (`byte_at`, never kept), by the library text area's rule (`extend_selection_range`).
    /// `pointer` is where the pointer last was; `resolved` the frame the head was read on
    /// (`None`: not yet): a paint that shows another frame (the wheel, the edge scroll) reads it
    /// again at `pointer`. While the pointer is past the column's top or bottom, each paint
    /// scrolls the column toward it and asks for the next frame; `frame` is when the last such
    /// paint was.
    Dragging {
        grip: Stamped<Grip>,
        record: Record,
        pointer: Point<Pixels>,
        resolved: Option<Stamped<Shown>>,
        frame: Option<std::time::Instant>,
    },
    /// The button came up at `pointer` after a drag: the hold ends after the next paint, its
    /// head read there on the frame that paint shows. The hold opens no block, so that frame is
    /// the one before the release, unless something else moved the words under the pointer
    /// before the paint (the wheel, a narrower column): then the release reads the frame the DM
    /// sees. `paints`: how many paints came that could not answer yet (`RELEASE_PAINTS`).
    Releasing {
        grip: Stamped<Grip>,
        record: Record,
        pointer: Point<Pixels>,
        paints: u8,
    },
    /// The button is up after a click, or after a drag: the one place that holds the record a
    /// second or third press acts on (`Record`). The platform's click count says whether a press
    /// is one, as the library text area takes it; the record is trusted only while the frame on
    /// screen still puts the words where the press read them. A key, a load, an edit or the
    /// keyboard leaving the note ends it.
    Released {
        record: Record,
    },
}

/// A press's record, for the press after it: its byte, the frame it was read on (`stamp`: no scroll, load, edit or move of the document since; a block that its release
/// opened does not count), whether it was in the open block, and that block. A second press in the open
/// block reads its own byte, as the library text area does; one after a press on drawn text
/// acts on that press's byte, since the click opened the block and moved the words under the
/// pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Record {
    at: Stamped<NoteByte>,
    stamp: Stamped<FrameStamp>,
    source: bool,
    /// The open block when the press was made.
    seat: Option<Seat>,
}

/// The pointer's state as `NoteState` keeps it: at rest, or active with the watch that ends it
/// at any keystroke in the window (`keystrokes`). An active state without the watch cannot be
/// written, and a resting editor watches no key.
#[expect(
    clippy::large_enum_variant,
    reason = "one per editor, replaced at each pointer step; a box would allocate at each one"
)]
enum Tracked {
    Idle,
    Active {
        /// Never `Pointer::Idle` (`NoteState::track`).
        pointer: Pointer,
        keys: Subscription,
    },
}

impl Tracked {
    fn now(&self) -> Pointer {
        match self {
            Self::Idle => Pointer::Idle,
            Self::Active { pointer, .. } => *pointer,
        }
    }
}

/// Every keystroke in the editor's window, before it is dispatched (also one bound to an action,
/// which reaches no key-down listener, and one the note does not take): it ends a press or a
/// hold, and the record a second press acts on (`Input::KeyDown`).
fn keystrokes(window: &Window, cx: &mut Context<NoteState>) -> Subscription {
    let this = cx.weak_entity();
    let home = window.window_handle();
    cx.intercept_keystrokes(move |_, window, cx| {
        if window.window_handle() != home {
            return;
        }
        #[cfg(test)]
        KEYSTROKES.with(|count| count.set(count.get() + 1));
        if let Some(this) = this.upgrade() {
            this.update(cx, |this, cx| this.input(Input::KeyDown, window, cx));
        }
    })
}

/// Every keystroke in the editor's window, before it is dispatched: whether the one before it
/// was the editor's own Escape (`NoteState::after_escape`). Each keystroke disarms the Escape;
/// the editor's Escape action arms it again after. Kept for the editor's life, as Escape, then
/// Tab, needs no gesture.
fn escapes(window: &Window, cx: &mut Context<NoteState>) -> Subscription {
    let this = cx.weak_entity();
    let home = window.window_handle();
    cx.intercept_keystrokes(move |_, window, cx| {
        if window.window_handle() != home {
            return;
        }
        if let Some(this) = this.upgrade() {
            this.update(cx, |this, cx| {
                this.after_escape = std::mem::take(&mut this.escape_armed);
                if this.after_escape {
                    cx.notify();
                }
            });
        }
    })
}

/// A press while the button is held and the pointer within the slop (`Pointer::Pressed`): what
/// it is on, what it selects and its byte (`press_grip`), where it was made, its Shift and its
/// click count, and the frame it was read on.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Held {
    press: Press,
    grip: Stamped<Grip>,
    hit: Hit,
    origin: Point<Pixels>,
    shift: bool,
    clicks: usize,
    stamp: Stamped<FrameStamp>,
    /// The pressed byte is the open block's (`Held::drags`).
    source: bool,
    /// The open block at the press.
    seat: Option<Seat>,
}

impl Record {
    /// What a drag leaves for the press after it. In the open block, its press's record: a
    /// drag of a few characters, or none, is still a click the platform may count (the library
    /// clears nothing at a release). From drawn text, none: the release opened the blocks it
    /// touched, so its press's byte is no longer under the pointer (a press there that moves
    /// no more than 3 px is a click, and keeps its record).
    fn after_drag(self) -> Pointer {
        if self.source {
            Pointer::Released { record: self }
        } else {
            Pointer::Idle
        }
    }
}

impl Held {
    /// The press's record (`Record`).
    fn record(&self) -> Record {
        Record {
            at: self.hit.at,
            stamp: self.stamp,
            source: self.source,
            seat: self.seat,
        }
    }

    /// Whether the pointer at `position` makes the press a drag; `moved`: it moved with the
    /// button held (not only the release). In the open block any such move is a drag, also one
    /// back to the press's own place, as the library text area's drag takes every move with the
    /// button held (gpui-base `on_drag_move`). Elsewhere a press may move the click's allowance
    /// (`near`) and stay a press.
    fn drags(&self, position: Point<Pixels>, moved: bool) -> bool {
        if self.source {
            moved
        } else {
            !near(self.origin, position)
        }
    }
}

/// What a press selects and how a drag extends it, as in GPUI Kit's text area.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Grip {
    selection: Selection,
    unit: Option<SelectionUnit>,
}

/// Ask Kit for the word or line in the block under the pointer. At a paragraph
/// break the newline is outside the block. Keep a drag back into it in word mode.
fn unit_range(unit: SelectionUnit, model: &NoteModel, at: NoteByte) -> Option<Range<usize>> {
    let block = model.press_text(at);
    let projected = model
        .seat()
        .filter(|seat| seat.range() == block)
        .and_then(|_| model.projection());
    let text = projected.map_or(&model.source()[block.clone()], |map| map.text());
    let source = at.get() - block.start;
    let offset = projected.map_or(source, |map| map.shown(source));
    let found = match unit {
        SelectionUnit::Word if offset == text.len() && at.get() < model.source().len() => {
            offset..offset
        }
        SelectionUnit::Word => word_range_at(text, offset)?,
        SelectionUnit::Line => line_range_at(text, offset),
    };
    let range = match projected {
        Some(_) if found.is_empty() => source..source,
        Some(map) => map.source(found.start, false)..map.source(found.end, true),
        None => found,
    };
    Some(range.start + block.start..range.end + block.start)
}

/// What one paint of the editor showed (`NoteState::painted_frame`), with the words' revision
/// as its stamp: the open block, the window, and where the frame puts the words (`FrameStamp`).
/// The drawn rows and the text area's rows answer a point only while the model and the column
/// are these (`Answer`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shown {
    seat: Option<Seat>,
    window: NoteWindow,
    frame: FrameStamp,
}

/// Where the frame on screen puts the words, besides the blocks it shows as source: the column's
/// scroll and the document's place. A press's byte is the byte under its point while the words
/// and this are the same.
#[derive(Clone, Copy, Debug, PartialEq)]
struct FrameStamp {
    offset: Point<Pixels>,
    place: Place,
}

/// Where a paint put the document in the window: its top left corner and its width. Only a paint
/// moves it (a resize, a panel above it that grew), so between two paints it is the last paint's,
/// as the drawn rows and the text area's rows are; a paint that moves it is a frame that moved
/// under a held pointer (`NoteState::drag_frame`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Place {
    origin: Point<Pixels>,
    width: Pixels,
}

/// A pointer position belongs to the words on screen. At a soft wrap the
/// same byte is both the end of one row and the start of the next.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Hit {
    at: Stamped<NoteByte>,
    line_end: bool,
}

/// The editor's answer for a point: the byte there; nothing there (the frame on screen is the
/// model's, and it has no row to read); or not yet (the frame on screen is not of the model as
/// it is: the next paint is).
#[derive(Clone, Copy, Debug)]
enum Answer {
    At(Hit),
    Nothing,
    NotYet,
}

impl Answer {
    fn hit(self) -> Option<Hit> {
        match self {
            Self::At(hit) => Some(hit),
            Self::Nothing | Self::NotYet => None,
        }
    }
}

/// One move of the pointer's state (`NoteState::pointer`).
#[derive(Clone, Copy)]
enum Step<'a> {
    /// A left press; `true`: a Ctrl+press on a link in the open block (`field::link_press`),
    /// held as the link's.
    Down(Press, &'a gpui::MouseDownEvent, bool),
    /// The pointer moved; `held`: with the left button down.
    Moved(Point<Pixels>, bool),
    /// The left button came up here, anywhere in the window.
    Up(Point<Pixels>),
    /// The editor was painted at this time (inside the paint: no move of the model).
    Painted(std::time::Instant),
    /// After a paint that showed another frame than the pointer's state was worked out on: work
    /// it out again (a drag's head, a press that waited).
    Resolve,
    /// A key went down.
    Key,
    /// The words were taken whole (a load).
    Load,
    /// The text area lost the keyboard (to a control in the note, or out of the editor).
    Blur,
    /// The keyboard left the editor: its frame and everything in it (the editor was hidden, or
    /// a control elsewhere took it). A move of the keyboard inside the frame is none.
    Leave,
    /// The window stopped being the active one, or the pointer moved while the editor was not
    /// drawn: the release will not come here.
    Cancel,
}

/// How many paints a drag's release waits for a frame that answers (`Pointer::Releasing`); one
/// is enough unless the drawn rows are measured again then. After them the hold ends where it
/// is.
const RELEASE_PAINTS: u8 = 3;

#[cfg(test)]
thread_local! {
    /// How many keystrokes reached an editor's watch (`keystrokes`).
    pub(crate) static KEYSTROKES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many times the editor worked out the byte at a point (`NoteState::pointed`): a
    /// frame with the button held and the pointer at rest works out none.
    pub(crate) static POINTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many times a drag past the column's edge asked for the next frame (`drag_frame`).
    pub(crate) static FRAMES_ASKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The text area's rows: at least one, and as many as its words wrap to (it never scrolls).
const AREA_MIN_ROWS: usize = 1;
const AREA_MAX_ROWS: usize = usize::MAX;

/// Whether the text area's rows fit the type it is drawn in (`NoteState::frame`). gpui-base
/// 0.11.0's text area fits its rows (`auto_grow`) when its words or its width change, not when
/// only its font does (a table opened after a paragraph: `Mono` wraps to more rows), so it would
/// scroll inside, or end in empty rows. It wraps its words in a new type while the frame that
/// first draws it in that type is laid out, so its rows are fitted in the frame after.
#[derive(Clone, Copy, Default)]
enum AreaFit {
    /// Not drawn yet.
    #[default]
    Unknown,
    /// Drawn in this type, and its rows fitted to it.
    Fitted(Type),
    /// Drawn once in this type: its rows are fitted in the next frame.
    Waiting(Type),
}

impl AreaFit {
    /// The one move, for a frame that draws the text area in type `drawn` (`None`: not drawn):
    /// the state after it, and whether the rows are fitted now (to the type the frame before
    /// laid it out in).
    fn next(self, drawn: Option<Type>) -> (Self, bool) {
        let (now, fit) = match self {
            Self::Waiting(ty) => (Self::Fitted(ty), true),
            other => (other, false),
        };
        let now = match (now, drawn) {
            (Self::Fitted(was), Some(ty)) if was == ty => now,
            (_, Some(ty)) => Self::Waiting(ty),
            (now, None) => now,
        };
        (now, fit)
    }
}

/// The time the text area's own drag takes for one step of `AutoScroll::compute_delta`; a frame
/// scrolls by that speed times the time since the frame before, at most `LONGEST_FRAME`.
const SCROLL_STEP: std::time::Duration = std::time::Duration::from_millis(16);
const LONGEST_FRAME: std::time::Duration = std::time::Duration::from_millis(50);

/// Whether `b` is within a click's allowance of `a` (`field::past_slop`, the one allowance: a
/// press that moves no farther is a press, not a drag).
fn near(a: Point<Pixels>, b: Point<Pixels>) -> bool {
    !field::past_slop(a, b)
}

/// Where a left press on the note lands. The byte is worked out from the frame on screen
/// (`byte_at`) and carried into the DM's move (`Note::dm`), after a composition ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Press {
    /// On the note's words: a drawn block's, or the open block's.
    At,
    /// The room below the last block: the note's end.
    End,
    /// A control of a drawn block (a link, a task box, a Roll button): it acts at the release,
    /// unless the pointer moves past the slop first (then it is a drag).
    Control,
}

/// A run of Up and Down keys: the x it keeps, the row of the open block it last landed on (a
/// caret on a soft wrap boundary belongs to the row the run came to), and the selection it left.
/// It goes on only from the next input, while the model's selection is that one, in the same
/// words: any other input (a press, a native key, a blur), an edit or a program write voids it,
/// with no path having to clear it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Run {
    x: Pixels,
    landed: Option<(NoteByte, Seat, usize)>,
    selection: Selection,
    /// The input that made it (`NoteState::inputs`).
    input: u64,
    /// The run's last step: the byte it started from, the way it went, and whether it was
    /// clamped. A step the other way comes back to that byte (rule V6). It ends with the run.
    back: Option<(NoteByte, Toward, bool)>,
}

/// Every input to the note (`NoteState::input`): the one function every handler of the kit's
/// element calls.
/// Everything the painted geometry (the drawn rows, the text area's caret and rows) depends on,
/// besides the words its stamp names: a move uses that geometry only while the model holds the
/// same. One type, so a new dependency is one more field here, never a check forgotten.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Painted {
    seat: Option<Seat>,
    selection: Option<Selection>,
    /// The window (`NoteModel::window`).
    window: NoteWindow,
}

impl Painted {
    fn of(model: &NoteModel) -> Self {
        Self {
            seat: model.seat(),
            selection: model.selection(),
            window: model.window(),
        }
    }
}

/// The one order of a move of the DM's (`NoteState::dm`), alone in its module: only it makes a
/// `Sent`, so no move reaches `Note::dm` another way.
mod order {
    use super::{Context, Hit, NoteModel, NoteState, Window};

    /// The draft took what ended before a move of the DM's: made only by `NoteState::dm`, and
    /// asked for by `Note::dm`.
    pub(super) struct Sent(());

    impl NoteState {
        /// A move of the DM's, in the one order every move takes: a composition ends where it is and
        /// the model takes the text area (`Note::end`); those edits go to the draft, and the model
        /// takes its answer (`flush`: a carried edit, a sync that came meanwhile); then the move
        /// acts, on the words the draft holds (`Note::dm`). Only from the window's input.
        pub(super) fn dm<R>(
            &mut self,
            window: &mut Window,
            cx: &mut Context<Self>,
            act: impl FnOnce(&mut NoteModel, &mut Window, &mut Context<Self>) -> R,
        ) -> R {
            self.dm_at(None, window, cx, act)
        }

        pub(super) fn dm_at<R>(
            &mut self,
            pointer: Option<Hit>,
            window: &mut Window,
            cx: &mut Context<Self>,
            act: impl FnOnce(&mut NoteModel, &mut Window, &mut Context<Self>) -> R,
        ) -> R {
            self.note.end(window, cx);
            self.flush(window, cx);
            self.note.dm(Sent(()), pointer, window, cx, act)
        }
    }
}

pub(super) enum Input<'a> {
    /// A key of the note's key table.
    Key(Key),
    /// Any keystroke in the window, before it is dispatched: it ends a press or a hold, and
    /// the record a second press acts on.
    KeyDown,
    /// A left press on a drawn block (`Press::At` on its words, `Press::Control` on a
    /// control), or below the last block or on an empty note (`Press::End`).
    Press(Press, &'a gpui::MouseDownEvent),
    /// A press inside the open block, any button, before the text area sees it; `true`: a
    /// Ctrl+press on a link (`field::link_press`).
    PressInArea(&'a gpui::MouseDownEvent, bool),
    /// A drawn task box was pressed and released (or Enter or Space on it), and is still the
    /// same item in the state the DM saw (`TaskAct`).
    Task(TaskAct),
    /// Edit the reference behind a preview in the note that contains it.
    EditEmbed(Stamped<Range<usize>>),
    /// Edit a link’s displayed words without changing its destination.
    EditLabel(Stamped<Range<usize>>),
    /// The pointer moved anywhere in the window; `true`: with the left button held.
    PointerMoved(Point<Pixels>, bool),
    /// The left button came up here, anywhere in the window.
    PointerUp(Point<Pixels>),
    /// After a paint that showed another frame than the pointer's state was worked out on.
    Resolve,
    /// The window stopped being the active one.
    Cancel,
    /// The text area's input replaced bytes of its words, in this order (before its `Change`).
    Reported(&'a InputEditsEvent),
    /// The text area changed (an edit, a caret move, its notify).
    TextArea,
    /// The text area lost the keyboard.
    Blur,
    /// The keyboard left the editor (its frame and everything in it).
    Leave,
    /// The frame took the keyboard (Tab reached a note at rest).
    Focus,
}

/// A moved caret needs to be in view. A visible caret stays on its line
/// when the heights of the blocks above it change on a mode switch.
#[derive(Clone, Copy)]
pub(super) enum Reveal {
    Nearest,
    Keep(Pixels),
}

/// What a frame draws, taken from the state once per frame (`NoteState::frame`).
pub(super) struct Frame {
    pub input: Entity<TextareaState>,
    pub focused: bool,
    pub ty: Type,
    pub line: Pixels,
    /// The bytes of the note the hole in the drawn blocks takes.
    pub hole: Option<Range<usize>>,
    /// A new paragraph whose surrounding blank lines are not in the draft yet.
    pub fresh_line: Option<FreshLine>,
    /// The selected bytes the Reader shows on its rows (`NoteModel::drawn_selection`).
    pub selection: Vec<Range<usize>>,
    /// The whole note's words, and the window's start and end: the Reader draws the blocks
    /// that start in the window.
    pub words: SharedString,
    pub start: usize,
    pub end: usize,
    pub rules: std::rc::Rc<Vec<usize>>,
    pub press: Entity<LinkPress>,
    pub scroll: ScrollHandle,
    pub focus: FocusHandle,
    pub probe: SourceProbe,
    pub reveal: Option<Reveal>,
    /// The words this frame draws (`words`), stamped: a replace made from the matches drawn
    /// on them is refused once they change (`NoteState::replace`).
    pub drawn: Stamped<()>,
    pub tables: TableEditor,
    /// The headings that fold, and their press (`folds`).
    pub headings: super::super::markdown::HeadingFolds,
}

/// What one note's editor keeps: the model and its text area (`Note`, the only way to them),
/// and the state of the column around them.
pub struct NoteState {
    note: Note,
    passage: Option<(InputTarget, Range<usize>, std::time::Instant)>,
    pub(super) search: crate::gui::kit::FindHandle,
    input_hint: Option<Stamped<(Selection, &'static str)>>,
    /// The frame's own focus, so Tab reaches a note at rest.
    focus: FocusHandle,
    press: Entity<LinkPress>,
    /// The draft's revision the model's words are a copy of: `None` before the first snapshot
    /// and after a refused edit (the next snapshot is taken whole).
    cache: Option<BodyRevision>,
    /// The DM's edits go to the draft here (`NoteEditor::on_edit`).
    on_edit: Option<OnEdit>,
    /// Ctrl+Z and Ctrl+Y go to the draft here (`NoteEditor::on_step`).
    on_step: Option<OnStep>,
    /// The step this view just asked for, until it follows it: only the asking view takes a
    /// step's selection (`history::path`).
    asked: Option<BodyRevision>,
    /// A flush waits for the end of the event (`defer_flush`).
    flush_waits: bool,
    /// The mouse on the note: a held press, or the record a second press acts on, with the
    /// keystroke watch it keeps while it is not `Idle` (`Tracked`).
    pointer: Tracked,
    /// The run of Up and Down keys going on (`Run`).
    goal: Option<Stamped<Run>>,
    /// How many of the DM's inputs came, counted in one place (`input`): a run holds only from
    /// the input after it.
    inputs: u64,
    /// The links' routing (`NoteEditor::on_note_link`, `document`).
    links: Links,
    /// What the frame on screen was painted for: the words (the stamp), the seat and the
    /// selection. The probe and the text area's drawn caret answer for it only (`Painted`).
    painted: Option<Stamped<Painted>>,
    /// What the last paint of the editor showed: the frame a point is answered on (`Answer`).
    shown: Option<Stamped<Shown>>,
    /// Where the last paint put the document (`Place`).
    place: Place,
    /// The drawn blocks' byte of the note at a point (`Markdown::source_probe`).
    probe: SourceProbe,
    /// The column the note scrolls in: its own, or the caller's (`NoteEditor::scroll_in`).
    scroll: ScrollHandle,
    /// The blocks the caller manages, as the model last took them (`NoteEditor::managed`).
    managed: Option<splat_content_ui::note_editor::Managed>,
    /// The note's file, as the caller last gave it (`NoteEditor::file`): where a pasted or
    /// dropped image is saved beside (`links::attach`).
    file: Option<std::rc::Rc<std::path::Path>>,
    /// Only the visible part of this document accepts a drop, even while its
    /// parent page scrolls under a stationary pointer.
    drop_area: gpui::Bounds<Pixels>,
    /// Files or an entry held in the window now. This ends with the drag.
    held_drop: Option<HeldDrop>,
    /// The link picker (`links`): `[[`, `/` and Ctrl+K.
    links_state: links::Links,
    marks: crate::gui::kit::spelling::Marks,
    menu: Option<spelling::Menu>,
    /// What this view keeps of the note's heading folds between frames (`folds::Kept`).
    folded: folds::Kept,
    /// Whether the window's last keystroke was the editor's own Escape (`escapes`).
    pub(super) escape_armed: bool,
    /// Whether the keystroke before the one being dispatched was Escape: then Tab moves the
    /// keyboard on, also from a list item (`Key::Tab`).
    after_escape: bool,
    /// The type the text area was last drawn in (`frame`): its rows are fitted again in the
    /// frame after one in another type.
    area_fit: AreaFit,
    _subscriptions: Vec<Subscription>,
}

impl NoteState {
    pub(super) fn is_source(&self) -> bool {
        self.note.read().is_source()
    }

    pub(super) fn view(&self, formatted: impl FnOnce() -> super::Visual) -> super::View {
        if self.is_source() {
            super::View::Literal
        } else {
            super::View::Formatted(formatted())
        }
    }

    fn toggle_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pointer(Step::Key, window, cx);
        // Opening or hiding previews can change the height above the caret.
        // Keep its place only if the DM has not scrolled it out of view.
        let column = self.scroll.bounds();
        if let Some(caret) = self.caret_line(cx)
            && caret.bottom() > column.top()
            && caret.top() < column.bottom()
        {
            self.note.keep_at(caret.top() - column.top());
        }
        self.note.program(window, cx, NoteModel::toggle_source);
        self.source_changed(window, cx);
    }

    fn source_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.painted = None;
        self.shown = None;
        self.goal = None;
        self.press.update(cx, LinkPress::drop);
        self.defer_flush(window, cx);
        cx.notify();
    }

    pub(super) fn new(
        placeholder: SharedString,
        model: NoteModel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input =
            cx.new(|cx| TextareaState::new(window, cx).auto_grow(AREA_MIN_ROWS, AREA_MAX_ROWS));
        let focus = cx.focus_handle().tab_stop(true);
        let subscriptions = vec![
            cx.subscribe_in(
                &input,
                window,
                |this: &mut Self, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        this.input(Input::TextArea, window, cx);
                    }
                    InputEvent::Blur => {
                        this.input(Input::Blur, window, cx);
                    }
                    _ => {}
                },
            ),
            // What the input replaced, before the `Change` it makes (`Note::reported`).
            cx.subscribe_in(
                &input,
                window,
                |this: &mut Self, _, event: &InputEditsEvent, window, cx| {
                    this.input(Input::Reported(event), window, cx);
                },
            ),
            // A caret move changes no words and sends no event: the text area's notify says so.
            cx.observe_in(&input, window, |this: &mut Self, _, window, cx| {
                this.input(Input::TextArea, window, cx);
            }),
            // Escape, then Tab, leaves a list item (`Key::Tab`).
            escapes(window, cx),
            // Tab reached the note: open it and give the keyboard to the text area.
            cx.on_focus(&focus, window, |this: &mut Self, window, cx| {
                this.input(Input::Focus, window, cx);
            }),
            // The keyboard left the editor (from the frame of a note at rest, where no text
            // area has it, or from the text area): as the text area's blur. A move between the
            // frame and its text area is none.
            cx.on_focus_out(&focus, window, |this: &mut Self, _, window, cx| {
                this.input(Input::Leave, window, cx);
            }),
            // Another window took the mouse and the keyboard: a press or drag here ends.
            cx.observe_window_activation(window, |this: &mut Self, window, cx| {
                if !window.is_window_active() {
                    this.input(Input::Cancel, window, cx);
                }
            }),
        ];
        Self {
            note: Note::new(input, placeholder, model),
            search: Default::default(),
            input_hint: None,
            passage: None,
            focus,
            press: cx.new(|_| LinkPress::default()),
            cache: None,
            on_edit: None,
            on_step: None,
            asked: None,
            flush_waits: false,
            pointer: Tracked::Idle,
            goal: None,
            inputs: 0,
            links: Links::default(),
            painted: None,
            shown: None,
            place: Place::default(),
            probe: SourceProbe::default(),
            scroll: ScrollHandle::new(),
            managed: None,
            file: None,
            drop_area: Default::default(),
            held_drop: None,
            links_state: links::Links::default(),
            marks: Default::default(),
            menu: None,
            folded: folds::Kept::default(),
            escape_armed: false,
            after_escape: false,
            area_fit: AreaFit::default(),
            _subscriptions: subscriptions,
        }
    }

    /// The one dispatcher: every input to the note comes here, and each runs as the DM's move
    /// (`Note::dm`: a composition ends and the model takes the text area first) before the text
    /// area acts. True when the note took it (the text area does not act on it).
    pub(super) fn input(
        &mut self,
        input: Input<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // The text area's own notify, a pointer's move or release and the key-down before a key
        // are parts of an input, not inputs of their own.
        if !matches!(
            input,
            Input::KeyDown
                | Input::PointerMoved(..)
                | Input::PointerUp(_)
                | Input::Resolve
                | Input::Reported(_)
                | Input::TextArea
        ) {
            self.inputs += 1;
            self.input_hint = None;
        }
        let leaves = matches!(input, Input::Leave);
        if matches!(
            input,
            Input::Leave | Input::Press(..) | Input::PressInArea(..)
        ) {
            self.escape_armed = false;
        }
        if matches!(
            input,
            Input::KeyDown | Input::Press(..) | Input::Cancel | Input::Leave
        ) && matches!(self.menu, Some(spelling::Menu::Pressed(_)))
        {
            self.menu = None;
        }
        let took = self.dispatch(input, window, cx);
        // The window's input: the caller is free, so the edits go to the draft now.
        self.flush(window, cx);
        if leaves {
            self.links_close(cx);
        }
        self.links_check(cx);
        took
    }

    fn dispatch(&mut self, input: Input<'_>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match input {
            Input::Key(key) => {
                // A key ends a press or a hold first (the pointer's `Step::Key`; the window's
                // `KeyDown` did, unless the key came as an action alone). The key then acts on
                // the whole range.
                self.pointer(Step::Key, window, cx);
                // While the input method holds marked text, each key does what
                // `Key::while_composing` says.
                let key = if self.note.composing(window, cx) {
                    match key.while_composing() {
                        Some(key) => key,
                        None => return true,
                    }
                } else {
                    key
                };
                self.key(key, window, cx)
            }
            Input::KeyDown => self.pointer(Step::Key, window, cx),
            Input::Press(press, event) => self.pointer(Step::Down(press, event, false), window, cx),
            Input::PressInArea(event, link) => {
                if event.button == gpui::MouseButton::Left {
                    let took = self.pointer(Step::Down(Press::At, event, link), window, cx);
                    self.note
                        .input()
                        .update(cx, |input, cx| input.pause_blink_cursor(cx));
                    took
                } else {
                    // The text area's own menu: after the DM's move ended a composition and
                    // took its words.
                    self.dm(window, cx, |_, _, _| ());
                    false
                }
            }
            Input::Task(act) => {
                if let Some(at) = self.drawn(act.at()) {
                    self.task(at, window, cx);
                }
                true
            }
            Input::EditEmbed(ref target) | Input::EditLabel(ref target) => {
                let source = matches!(input, Input::EditEmbed(_));
                self.pointer(Step::Key, window, cx);
                let opened = self.dm(window, cx, |model, _, _| {
                    let range = model.read(target)?.clone();
                    if source && model.is_source() {
                        return None;
                    }
                    if model.is_source() != source {
                        model.toggle_source();
                    }
                    model.set_selection(model.select(range, false));
                    if !source {
                        // A whole table is literal. Only its individual cells
                        // can turn a bare wiki link into a link with an alias.
                        model.resume_cell();
                    }
                    Some(())
                });
                if opened.is_some() {
                    self.source_changed(window, cx);
                    self.focus_after_press(window, cx);
                }
                true
            }
            Input::PointerMoved(position, held) => {
                self.pointer(Step::Moved(position, held), window, cx)
            }
            Input::PointerUp(position) => self.pointer(Step::Up(position), window, cx),
            Input::Resolve => self.pointer(Step::Resolve, window, cx),
            Input::Cancel => self.pointer(Step::Cancel, window, cx),
            Input::Reported(event) => {
                self.note.reported(event, window, cx);
                false
            }
            Input::TextArea => {
                self.note.take(window, cx);
                false
            }
            Input::Blur | Input::Leave => {
                // The keyboard went elsewhere (Tab, a press on another control): a composition
                // ends where it is, in the note's words.
                self.dm(window, cx, |model, _, _| model.cancel_style());
                self.press.update(cx, LinkPress::drop);
                let step = if matches!(input, Input::Leave) {
                    Step::Leave
                } else {
                    Step::Blur
                };
                self.pointer(step, window, cx);
                false
            }
            Input::Focus => {
                let at_rest = self.note.read().seat().is_none();
                match self.pointer.now() {
                    // A press on a note at rest gave the frame the keyboard: its release opens
                    // the note, where it lands.
                    Pointer::Pressed(_)
                    | Pointer::Waiting { .. }
                    | Pointer::Dragging { .. }
                    | Pointer::Releasing { .. }
                        if at_rest => {}
                    Pointer::Idle
                    | Pointer::Pressed(_)
                    | Pointer::Waiting { .. }
                    | Pointer::Dragging { .. }
                    | Pointer::Releasing { .. }
                    | Pointer::Released { .. } => {
                        self.open_with_keyboard(window, cx);
                    }
                }
                false
            }
        }
    }

    /// A release inside this note takes the drop, wherever the last move was.
    pub(super) fn hold_drop(&mut self, held: HeldDrop, cx: &mut Context<Self>) {
        if self.held_drop.as_ref() != Some(&held) {
            let was_over = self.holds_drop();
            self.held_drop = Some(held);
            if was_over || self.holds_drop() {
                cx.notify();
            }
        }
    }

    /// Whether files from another program are held over the note now (its ring).
    pub(super) fn holds_drop(&self) -> bool {
        self.held_drop
            .as_ref()
            .is_some_and(|held| self.drop_area.contains(&held.at))
    }

    /// Whether a release at `at` drops held files on this note.
    pub(super) fn drops_at(&self, at: gpui::Point<gpui::Pixels>) -> bool {
        self.held_drop.is_some() && self.drop_area.contains(&at)
    }

    /// Hover and release use the same hit test as a click. Neither uses the selection.
    fn drop_target(
        &self,
        position: Point<Pixels>,
        cx: &App,
    ) -> Option<(NoteByte, gpui::Bounds<Pixels>)> {
        let model = self.note.read();
        let line = Type::Prose.line_px();
        let mark = |origin| gpui::Bounds::new(origin, gpui::size(px(0.), line));
        let hit = match self.pointed(position, cx) {
            Answer::At(hit) => hit,
            Answer::Nothing if model.window().start() == model.window().end() => {
                return Some((model.window().start(), mark(self.place.origin)));
            }
            Answer::Nothing | Answer::NotYet => return None,
        };
        if let Some((at, caret)) = self.probe.cell_caret(position) {
            return Some((model.byte(at), mark(caret)));
        }
        let at = *model.read(&hit.at)?;
        if let Some(offset) = model.seat().and_then(|seat| seat.seat(at)) {
            let offset = model.shown(offset);
            let input = self.note.input().read(cx);
            // A soft wrap has two caret positions for the same byte.
            if hit.line_end
                && let Some(previous) = model.display()?.text[..offset].chars().next_back()
                && let Some(mut last) =
                    input.range_to_bounds(&(offset - previous.len_utf8()..offset))
            {
                last.origin.x = last.right();
                return Some((at, last));
            }
            if let Some(caret) = input.range_to_bounds(&(offset..offset)) {
                return Some((at, caret));
            }
        }
        let origin = self.probe.point(at.get()).unwrap_or_else(|| {
            let y = self
                .probe
                .document_extent()
                .map_or(self.place.origin.y, |(top, bottom)| {
                    position.y.clamp(top, (bottom - line).max(top))
                });
            point(self.place.origin.x, y)
        });
        Some((at, mark(origin)))
    }

    /// The caller's snapshot, window and routing for this frame, then what the frame draws.
    pub(super) fn frame(
        &mut self,
        snapshot: &Snapshot,
        given: super::Given,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Frame {
        let super::Given {
            links,
            on_edit,
            on_step,
            on_move,
            scroll,
            managed,
            note_links,
            file,
        } = given;
        self.file = file;
        self.on_edit = on_edit;
        self.on_step = on_step;
        // Files held over the note end with their drag (it left the window, or ended).
        if self.held_drop.is_some() && !cx.has_active_drag() {
            self.held_drop = None;
        }
        self.note.on_move = on_move;
        self.links = links;
        if let Some(scroll) = scroll {
            self.scroll = scroll;
        }
        // The caller's managed blocks are segments of the model: a change splits it again, as
        // a program write (the DM's selection stays).
        let same = match (self.managed, managed) {
            (Some(was), Some(now)) => std::ptr::fn_addr_eq(was, now),
            (was, now) => was.is_none() && now.is_none(),
        };
        if !same {
            self.managed = managed;
            self.note
                .program(window, cx, |model| model.set_managed(managed));
        }
        self.follow(snapshot, window, cx);
        self.links_given(note_links.clone(), cx);
        note_links.resume_name(snapshot, &mut |place| {
            self.resume_name(&snapshot.words, place, window, cx)
        });
        let headings = self.keep_folds(snapshot, window, cx);
        // The drawn blocks this frame lays out are those of these words, this seat, this
        // selection and this window.
        let model = self.note.read();
        self.painted = Some(model.stamp(Painted::of(model)));
        self.marks = Default::default();
        // The bytes the hole in the drawn blocks takes: the seat's, and the empty line after its
        // last line ending, which the text area shows as its last row (an empty blank run at the
        // seat's end).
        let fresh_line = model.fresh_line();
        let hole = model.seat().map(|seat| {
            let range = model.active_table().unwrap_or_else(|| seat.range());
            // Two blank lines are one drawn row. If the insertion uses the
            // second line, the input and its padding replace that whole row.
            if fresh_line.is_some_and(|line| line.before.is_empty())
                && model.source()[..range.start].ends_with("\n\n")
            {
                return range.start - 1..range.end;
            }
            if !range.is_empty() && model.source()[..range.end].ends_with('\n') {
                range.start..range.end + 1
            } else {
                range
            }
        });
        let note_window = model.window();
        let (start, end) = (note_window.start().get(), note_window.end().get());
        let selection = model.drawn_selection();
        let (ty, line) = self.seat_type();
        // The text area's rows follow its type (`AreaFit`). The frame that fits them is asked
        // for as the next frame: a notify while the window draws asks for none.
        let (fit, now) = self.area_fit.next(hole.is_some().then_some(ty));
        self.area_fit = fit;
        if now {
            self.note.input().update(cx, |input, cx| {
                input.set_auto_grow(AREA_MIN_ROWS, AREA_MAX_ROWS, cx);
            });
        }
        if matches!(fit, AreaFit::Waiting(_)) {
            crate::gui::kit::refresh_next_frame(window);
        }
        Frame {
            input: self.note.input().clone(),
            focused: self.owns_keys(window, cx),
            ty,
            line,
            hole,
            fresh_line,
            selection,
            words: self.note.words(),
            start,
            end,
            rules: self.note.rules(),
            press: self.press.clone(),
            scroll: self.scroll.clone(),
            focus: self.focus.clone(),
            probe: self.probe.clone(),
            reveal: self.note.reveal(),
            drawn: model.stamp(()),
            tables: {
                let state = cx.entity();
                let stamp = model.stamp(());
                TableEditor {
                    owner: (state.entity_id(), model.revision()),
                    active: model.active_cell(),
                    input_height: if model.active_cell().is_some() {
                        line * self.note.input().read(cx).display_map().display_row_count() as f32
                    } else {
                        px(0.)
                    },
                    reveal: self.note.reveal().is_some(),
                    act: std::rc::Rc::new(move |cell, action, window, cx| {
                        state.update(cx, |state, cx| {
                            state.table_action(stamp, cell, action, window, cx);
                            if !state.flush(window, cx) {
                                state.links_state.refused = Some(
                                    "The table changed. Choose the row or column again.".into(),
                                );
                            }
                            cx.notify();
                        });
                    }),
                }
            },
            headings,
        }
    }

    pub(super) fn paint_passage(&self, window: &mut Window, cx: &App) {
        use super::super::markdown::found::{Match, Place};
        let Some((target, bytes, until)) = &self.passage else {
            return;
        };
        if std::time::Instant::now() >= *until || !target.current(self.note.read()) {
            return;
        }
        let Some(mut input) = self
            .find_input()
            .filter(|input| input.range.start < bytes.end && bytes.start < input.range.end)
        else {
            for bounds in self
                .probe
                .tint(self.note.read().source(), bytes.clone(), window)
            {
                window.paint_quad(gpui::fill(bounds, colors().found_current));
            }
            return;
        };
        // Find paints cell matches on the table itself. A passage in the
        // active cell marks the cell's own input.
        input.cell = None;
        let range = bytes.start.max(input.range.start)..bytes.end.min(input.range.end);
        if range.is_empty() {
            return;
        }
        let hit = Match {
            block: 0,
            anchor: range.start,
            place: Place::Source(range),
            source: None,
        };
        input.tint(&[hit], window.content_mask().bounds, cx, |_, bounds| {
            window.paint_quad(gpui::fill(bounds, colors().found_current));
        });
    }

    pub(super) fn find_input(&self) -> Option<super::super::markdown::found::Input> {
        let model = self.note.read();
        Some(super::super::markdown::found::Input {
            range: model.seat()?.range(),
            cell: model.active_cell(),
            projection: model.projection().cloned(),
            editor: self.note.input().clone(),
        })
    }

    /// The caller's read: the whole note's words and the selection, with the draft's revision
    /// they are a copy of (`None` while an edit waits).
    pub(super) fn read(&self) -> NoteRead {
        let model = self.note.read();
        // At rest, the caret at the window's start.
        let selection = model.selection().unwrap_or_else(|| model.caret(0));
        NoteRead {
            words: self.note.words(),
            selection: selection.range(),
            reversed: selection.reversed(),
            revision: self.cache.filter(|_| !self.note.has_edits()),
        }
    }

    /// The DM's edits go to the draft, oldest first, each at the revision the model's words are
    /// a copy of; the draft answers in the same call, and carries an edit from older words to
    /// its place now (never dropped; an `Exact` one, a press on a thing drawn on older words,
    /// makes no change). Then the model follows the draft's note (an own write after an edit, a
    /// carried edit's caret). Only from the window's input or the end of an event: never while
    /// the caller is calling the editor. True when every edit changed the words.
    pub(super) fn flush(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.flush_waits = false;
        if !self.note.has_edits() {
            return true;
        }
        let edits = self.note.take_edits();
        // `[[` or `/` typed opens the link picker (`links`), once the draft took the edit.
        let typed = edits
            .last()
            .and_then(history::Edit::typed)
            .map(str::to_owned);
        let (Some(cache), Some(on_edit)) = (self.cache, self.on_edit.clone()) else {
            // No draft, or no snapshot yet: nothing owns these words.
            self.cache = None;
            return false;
        };
        // Each edit goes at the revision the draft last gave; none is dropped. After a carried
        // edit (the model's words are of no revision any more), the model follows the draft from
        // the revision that edit was applied on: the words come whole from the snapshot, and the
        // carried write states the caret it left.
        let (mut base, mut follow_from, mut now, mut made) = (cache, None, None, true);
        for edit in edits {
            let Some(answer) = on_edit(edit, base, window, cx) else {
                self.cache = None;
                return false;
            };
            if let Some(applied) = answer.applied {
                made &= applied.made;
                if applied.carried && follow_from.is_none() {
                    follow_from = Some(applied.from);
                }
                base = applied.revision;
            } else {
                made = false;
            }
            now = Some(answer.now);
        }
        self.cache = Some(follow_from.unwrap_or(base));
        if let Some(now) = now {
            if self.cache == Some(now.revision) {
                // Own writes have already advanced the cache, so follow would skip them.
                self.links_state.follow(&now);
            } else {
                self.follow(&now, window, cx);
            }
        }
        self.links_typed(typed.as_deref(), cx);
        made
    }

    /// The edits go to the draft at the end of this event (a `NoteHandle` call: the caller is
    /// busy now).
    fn defer_flush(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.flush_waits || !self.note.has_edits() {
            return;
        }
        self.flush_waits = true;
        let state = cx.entity();
        window.defer(cx, move |window, cx| {
            state.update(cx, |state, cx| state.flush(window, cx));
        });
    }

    /// The model follows the draft's note: nothing while it holds that revision; else by the
    /// logged changes (`history::path`: the selection moves through them, or takes the one a
    /// write states), or whole when the log does not reach back (other words leave a caret and
    /// no old selection, `NoteModel::follow`; a pointer's record ended). Edits that wait go first.
    fn follow(&mut self, now: &Snapshot, window: &mut Window, cx: &mut Context<Self>) {
        let to = now.revision;
        if self.cache == Some(to) && !self.note.has_edits() {
            return;
        }
        // The text area's change not yet taken goes to the model first: an edit made on the
        // words the model holds, which goes to the draft before the model takes others.
        self.note.take_only(window, cx);
        if self.note.has_edits() {
            self.defer_flush(window, cx);
            return;
        }
        // While the input method holds marked text the view keeps the words the composition
        // began in (`Typing::Composing`): it ends as the DM's edit of those words, which the
        // draft carries to the words now (never dropped), and the view follows then (`flush`).
        if self.cache.is_some() && self.note.composing(window, cx) {
            return;
        }
        let asked = self.asked.take();
        let path = self
            .cache
            .and_then(|cache| history::path(now, cache, asked));
        let taken_whole = path.is_none();
        self.note.program(window, cx, |model| match &path {
            Some(changes) => model.follow(&now.words, Follow::Changes(changes)),
            None => model.follow(&now.words, Follow::Whole),
        });
        self.cache = Some(to);
        self.links_state.follow(now);
        // The frame on screen is of the words before (`painted`): drawn again, a press on it
        // reads these (a load of the same words changes the revision and nothing on screen).
        cx.notify();
        if taken_whole {
            self.pointer(Step::Load, window, cx);
        }
        self.press.update(cx, LinkPress::drop);
    }

    pub(super) fn source_byte(&self, byte: usize) -> Option<usize> {
        let model = self.note.read();
        let local = model
            .projection()
            .map_or(byte, |map| map.source(byte, false));
        Some(model.seat()?.start().get() + local)
    }

    /// Resolve the displayed character against the whole note, including link definitions.
    pub(super) fn link_at(
        &self,
        byte: usize,
        cx: &App,
    ) -> Option<super::super::markdown::LinkTarget> {
        self.source_link(self.source_byte(byte)?, cx)
    }

    fn source_link(&self, at: usize, cx: &App) -> Option<super::super::markdown::LinkTarget> {
        super::super::markdown_source::link_at(
            self.note.read().source(),
            at,
            self.links.from.as_ref(),
            cx,
        )
    }

    /// After a paint: the caret's line comes into view. No move of the model happens here
    /// (`note::painting`). True when the column scrolled.
    pub(super) fn after_paint(&mut self, cx: &mut Context<Self>) -> bool {
        note::painting(|| {
            let moved = self.bring_caret_into_view(Type::Prose.line_px(), cx);
            self.note.revealed();
            moved
        })
    }

    /// Byte `at` the drawn blocks gave, of the words they were laid out for (`painted`).
    fn drawn(&self, at: usize) -> Option<Stamped<NoteByte>> {
        let painted = self.painted.as_ref()?;
        Some(self.note.read().drawn(painted, at))
    }

    /// Where the frame on screen puts the words now: the column's scroll and where the last
    /// paint put the document (only a paint moves it), stamped with the words.
    fn stamp(&self) -> Stamped<FrameStamp> {
        self.note.read().stamp(FrameStamp {
            offset: self.scroll.offset(),
            place: self.place,
        })
    }

    /// The frame the editor would show now: the model's open block and window, and where it
    /// puts the words (`stamp`).
    fn showing(&self) -> Stamped<Shown> {
        let model = self.note.read();
        model.stamp(Shown {
            seat: model.seat(),
            window: model.window(),
            frame: FrameStamp {
                offset: self.scroll.offset(),
                place: self.place,
            },
        })
    }

    /// The note's byte under `position` in the frame on screen (`byte_at`), stamped with the
    /// words it is of; not yet while that frame does not show the model as it is now (a press,
    /// a key or a scroll since the last paint), or while its drawn rows are not where the next
    /// frame puts them (`SourceProbe::settled`: a resize, or rows measured for the first time).
    fn pointed(&self, position: Point<Pixels>, cx: &App) -> Answer {
        #[cfg(test)]
        POINTED.with(|count| count.set(count.get() + 1));
        if self.shown != Some(self.showing()) || !self.probe.settled() {
            return Answer::NotYet;
        }
        byte_at(
            self.note.read(),
            &self.probe,
            self.note.input().read(cx),
            (position, self.scroll.bounds()),
        )
        .map_or(Answer::Nothing, Answer::At)
    }

    /// Whether `position` is in the open block's text area's text bounds (`input_bounds`): the
    /// strip right of its rows, which the column clips, is in them. The host around the note
    /// (its frame's padding, the bar's lane past the text bounds) is not.
    pub(super) fn in_open_area(&self, position: Point<Pixels>, cx: &App) -> bool {
        self.note.read().seat().is_some()
            && self
                .note
                .input()
                .read(cx)
                .input_bounds()
                .contains(&position)
    }

    /// Whether a press's record still holds for the press after it: the same words, and the
    /// column not scrolled since. A record of a press on drawn text also needs the document
    /// where it was (its byte is acted on, so the words under the pointer must not have moved).
    /// One in the open block needs that block still open, alone (a drag's release that opened
    /// other blocks moved the words under the pointer); the second press reads its own byte.
    fn holds(&self, record: &Record) -> bool {
        let model = self.note.read();
        match model.read(&record.stamp) {
            Some(read) if record.source => {
                read.offset == self.scroll.offset() && model.seat() == record.seat
            }
            Some(_) => record.stamp == self.stamp(),
            None => false,
        }
    }

    /// Tab opens at the start. Keep a leading callout's fold button in the Tab
    /// order by offering a line before it. Only typing inserts that line.
    fn open_with_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use splat_content_ui::note_editor::callout::{Fold, callout};
        self.dm(window, cx, |model, _, _| {
            let at = model.window().start().get();
            if model.selection().is_none()
                && !model.is_source()
                && callout(&model.source()[at..]).is_some_and(|first| first.fold != Fold::None)
            {
                model.open_line(FreshLine {
                    at,
                    before: "",
                    then: "\n\n",
                });
            } else {
                model.open();
            }
        });
        self.keyboard_to_note(window, cx);
    }

    /// The keyboard goes to the note: the text area once open, else the frame.
    fn keyboard_to_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.note.read().seat().is_some() {
            let input = self.note.input().clone();
            input.update(cx, |input, cx| input.focus(window, cx));
        } else {
            self.focus.focus(window, cx);
        }
    }

    /// Whether the note's own keys are the DM's now: the keyboard is on the text area itself,
    /// or on the frame's own handle. A control inside a drawn block keeps its own keys.
    fn owns_keys(&self, window: &Window, cx: &App) -> bool {
        self.note
            .input()
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
            || self.focus.is_focused(window)
    }

    /// The one function of the pointer's moves (`Pointer`): every change of its state is made
    /// here, and every pair of state and step is named (a new state or step does not compile
    /// until each pair is decided). True when the note took the event: a press it handles, or
    /// the release that ends a drag (then no control under the pointer acts on it).
    fn pointer(&mut self, step: Step<'_>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        use Pointer::{Dragging, Idle, Pressed, Released, Releasing, Waiting};
        // A drag is over once the model holds no more: a key, a write or a load ended the hold
        // (the model's own fact, no flag here). A control the drag started on lets go.
        let was = match self.pointer.now() {
            Dragging { .. } | Releasing { .. } if !self.note.read().holding() => {
                self.probe.let_go(cx);
                Idle
            }
            was => was,
        };
        let (next, took) = match (was, step) {
            // The open block took this press in its capture phase; the drawn document then hears
            // it as a press on its hole (a control). The left button cannot go down twice while
            // it is held: the same press.
            (
                Pressed(Held { origin, .. }) | Waiting { origin, .. },
                Step::Down(Press::Control, event, _),
            ) if origin == event.position => (was, false),
            (
                Idle | Pressed(_) | Waiting { .. } | Released { .. },
                Step::Down(press, event, link),
            ) => {
                let next = self.press(press, was, (event, link), window, cx);
                (next, !matches!(press, Press::Control))
            }
            // A press while a drag holds (its release was not seen, or not worked out yet): the
            // hold ends first.
            // The drag's record goes on to this press, as after its release (`released`): the
            // platform's count says whether it is a second press.
            (
                Dragging { record, .. } | Releasing { record, .. },
                Step::Down(press, event, link),
            ) => {
                self.end_hold(window, cx);
                let next = self.press(press, record.after_drag(), (event, link), window, cx);
                (next, !matches!(press, Press::Control))
            }
            (Idle, Step::Moved(..) | Step::Up(_)) => (Idle, false),
            (Releasing { .. }, Step::Moved(..) | Step::Up(_)) => (was, false),
            (Pressed(held), Step::Moved(position, true)) if !held.drags(position, true) => {
                (was, false)
            }
            (Pressed(held), Step::Moved(position, true)) => {
                let next = self.drag_to(held.grip, held.record(), position, None, window, cx);
                // A drag from a control takes the keyboard to the note, as a press on words does.
                self.keyboard_to_note(window, cx);
                (next, false)
            }
            // The release (a move with the button up: one the window did not show here).
            (Pressed(held), Step::Up(_) | Step::Moved(_, false)) => {
                (self.click(held, window, cx), false)
            }
            // Once the release came, the press's place and its release's are kept: a later
            // move with the button up is a hover, not a drag.
            (Waiting { up: true, .. }, Step::Moved(..) | Step::Up(_)) => (was, false),
            (
                Waiting {
                    press,
                    origin,
                    shift,
                    clicks,
                    moved,
                    up: false,
                    ..
                },
                Step::Moved(position, held),
            ) => (
                Waiting {
                    press,
                    origin,
                    shift,
                    clicks,
                    pointer: position,
                    moved: moved || held,
                    up: !held,
                },
                false,
            ),
            (
                Waiting {
                    press,
                    origin,
                    shift,
                    clicks,
                    moved,
                    up: false,
                    ..
                },
                Step::Up(position),
            ) => (
                Waiting {
                    press,
                    origin,
                    shift,
                    clicks,
                    pointer: position,
                    moved,
                    up: true,
                },
                false,
            ),
            (
                Dragging {
                    grip,
                    record,
                    frame,
                    ..
                },
                Step::Moved(position, true),
            ) => (
                self.drag_to(grip, record, position, frame, window, cx),
                false,
            ),
            // The release: the hold ends after the next paint, at the byte under it there. A
            // release that ends a drag stops here: no control under the pointer acts on it.
            (Dragging { grip, record, .. }, Step::Up(position)) => {
                (self.release(grip, record, position, cx), true)
            }
            (Dragging { grip, record, .. }, Step::Moved(position, false)) => {
                (self.release(grip, record, position, cx), false)
            }
            (Released { .. }, Step::Moved(..) | Step::Up(_)) => (was, false),
            (
                Dragging {
                    grip,
                    record,
                    pointer,
                    resolved,
                    frame,
                },
                Step::Painted(now),
            ) => (
                self.drag_frame((grip, record), pointer, resolved, frame, now, window, cx),
                false,
            ),
            // A press that waited for this paint, or a release: worked out right after it.
            (Waiting { .. } | Releasing { .. }, Step::Painted(_)) => {
                self.resolve_after_paint(window, cx);
                (was, false)
            }
            (Idle | Pressed(_) | Released { .. }, Step::Painted(_)) => (was, false),
            (
                Dragging {
                    grip,
                    record,
                    pointer,
                    frame,
                    ..
                },
                Step::Resolve,
            ) => (
                self.drag_to(grip, record, pointer, frame, window, cx),
                false,
            ),
            (
                Releasing {
                    grip,
                    record,
                    pointer,
                    paints,
                },
                Step::Resolve,
            ) => (
                self.released(grip, record, pointer, paints, window, cx),
                false,
            ),
            (
                Waiting {
                    press,
                    origin,
                    shift,
                    clicks,
                    pointer,
                    moved,
                    up,
                },
                Step::Resolve,
            ) => (
                self.waited(
                    press,
                    (origin, shift, clicks),
                    (pointer, moved, up),
                    window,
                    cx,
                ),
                false,
            ),
            (Idle | Pressed(_) | Released { .. }, Step::Resolve) => (was, false),
            // A key ends a press (on words or on a control, as the Reader lets go of a held
            // control) and the record a second press reads.
            (Pressed(_) | Released { .. }, Step::Key) => (Idle, false),
            // A key during a hold: the hold ends first (its range becomes the selection and the
            // blocks it touches open), so the key acts on the whole range.
            (Dragging { .. } | Releasing { .. }, Step::Key) => {
                self.end_hold(window, cx);
                (Idle, false)
            }
            (Idle | Waiting { .. }, Step::Key) => (was, false),
            // The press ends without its release: a control held under it lets go too, so a
            // release the window still gets does not act on it.
            (Pressed(_), Step::Load | Step::Cancel) => {
                self.probe.let_go(cx);
                (Idle, false)
            }
            (Idle | Waiting { .. } | Released { .. }, Step::Load | Step::Cancel) => (Idle, false),
            // A drag's release will not come here: the window lost the pointer, or the keyboard
            // left the note (the editor was hidden, or another control took it). The hold ends
            // where it is, the keyboard stays where it went, and a control the drag started on
            // lets go. (A load ended the hold.)
            (
                Dragging { .. } | Releasing { .. },
                Step::Load | Step::Cancel | Step::Blur | Step::Leave,
            ) => {
                self.settle_hold(window, cx);
                self.probe.let_go(cx);
                (Idle, false)
            }
            // A press on a control takes the keyboard for itself: that press goes on.
            (Idle | Pressed(_) | Waiting { .. } | Released { .. }, Step::Blur) => (was, false),
            // The keyboard left the editor: a press ends without its release, and a control
            // held under it lets go, so a release elsewhere and a later hover act on nothing.
            (Pressed(_), Step::Leave) => {
                self.probe.let_go(cx);
                (Idle, false)
            }
            (Idle | Waiting { .. } | Released { .. }, Step::Leave) => (Idle, false),
        };
        self.track(next, window, cx);
        took
    }

    /// The pointer's next state, with the keystroke watch it keeps while not `Idle`: made when
    /// it leaves `Idle`, dropped when it comes back.
    fn track(&mut self, next: Pointer, window: &mut Window, cx: &mut Context<Self>) {
        let was = std::mem::replace(&mut self.pointer, Tracked::Idle);
        self.pointer = match (next, was) {
            (Pointer::Idle, _) => Tracked::Idle,
            (pointer, Tracked::Active { keys, .. }) => Tracked::Active { pointer, keys },
            (pointer, Tracked::Idle) => Tracked::Active {
                pointer,
                keys: keystrokes(window, cx),
            },
        };
    }

    /// Work the pointer's state out again right after this paint (`Step::Resolve`).
    fn resolve_after_paint(&self, window: &mut Window, cx: &mut Context<Self>) {
        let state = cx.entity();
        window.defer(cx, move |window, cx| {
            state.update(cx, |state, cx| state.input(Input::Resolve, window, cx));
        });
    }

    /// A press: what it selects and its byte (`press_grip`), and nothing more in the model; the
    /// text area or the frame takes the keyboard (a press on a control keeps it for the
    /// control). A second or third press at the place of a click, while the frame still puts the
    /// words where that click read them, acts on that click's byte, also before the paint after
    /// the click (the block it opened moved the words under the pointer). Else the byte under
    /// the press on the frame on screen; on a frame that does not show the model as it is, the
    /// press waits for the next paint (`Pointer::Waiting`).
    fn press(
        &mut self,
        press: Press,
        was: Pointer,
        (event, link): (&gpui::MouseDownEvent, bool),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Pointer {
        let origin = event.position;
        let stamp = self.stamp();
        // A second or third press is what the platform's click count says it is (the library
        // text area takes it so), while the record it acts on still holds: no scroll, load or
        // edit since, and the keyboard did not leave the note (that ended the record).
        let record = match was {
            Pointer::Released { record } if event.click_count >= 2 && self.holds(&record) => {
                Some(record)
            }
            Pointer::Idle
            | Pointer::Pressed(_)
            | Pointer::Waiting { .. }
            | Pointer::Dragging { .. }
            | Pointer::Releasing { .. }
            | Pointer::Released { .. } => None,
        };
        let answer = match (record, press) {
            // After a press on drawn text: that press's byte (the click opened the block, so
            // the words under the pointer moved).
            (
                Some(Record {
                    at, source: false, ..
                }),
                _,
            ) => Answer::At(Hit {
                at,
                line_end: false,
            }),
            (_, Press::End) => {
                let model = self.note.read();
                Answer::At(Hit {
                    at: model.stamp(model.byte(model.source().len())),
                    line_end: false,
                })
            }
            (_, Press::At | Press::Control) => self.pointed(origin, cx),
        };
        let pressed = match answer {
            Answer::At(pressed) => pressed,
            Answer::Nothing => return Pointer::Idle,
            Answer::NotYet => {
                return Pointer::Waiting {
                    press,
                    origin,
                    shift: event.modifiers.shift,
                    clicks: event.click_count,
                    pointer: origin,
                    moved: false,
                    up: false,
                };
            }
        };
        // A second or third press with no click before it to act on (a scroll, a key or an
        // edit came between) is a first press.
        let clicks = if record.is_some() {
            event.click_count
        } else {
            event.click_count.min(1)
        };
        let shift = event.modifiers.shift;
        match press {
            Press::Control => {}
            // The DM's move ends a composition (the pressed byte is carried across it); the
            // selection stays until the release.
            Press::At | Press::End => self.dm(window, cx, |_, _, _| ()),
        }
        let Some((grip, at)) = press_grip(self.note.read(), pressed.at, (clicks, shift)) else {
            return Pointer::Idle;
        };
        match press {
            Press::Control => {}
            Press::At | Press::End => self.keyboard_to_note(window, cx),
        }
        let model = self.note.read();
        // A Ctrl+press on a link is held as the link's control: within the click's allowance.
        let source = matches!(press, Press::At)
            && !link
            && model.seat().is_some_and(|seat| {
                model
                    .read(&at)
                    .is_some_and(|at| seat.start() <= *at && *at <= seat.end())
            });
        Pointer::Pressed(Held {
            press,
            grip,
            hit: Hit {
                at,
                line_end: pressed.line_end && pressed.at == at,
            },
            origin,
            shift,
            clicks,
            stamp,
            source,
            seat: model.seat(),
        })
    }

    /// A click's release (within the click's allowance (`near`) of the press): on a control, nothing (the control
    /// acts at the release); on words or below the last block, one move of the DM's: the press's
    /// selection (`Grip`: the caret at the pressed byte, read on the frame on screen at the
    /// press, where nothing opened since; Shift's range; a second press's word or a third
    /// press's line). The blocks it touches open, and the text area takes the keyboard. The
    /// column does not scroll to the caret: it is where the pointer is.
    fn click(&mut self, held: Held, window: &mut Window, cx: &mut Context<Self>) -> Pointer {
        let Held {
            press,
            grip,
            hit: pressed,
            shift,
            clicks,
            ..
        } = held;
        // The click's record keeps the frame its press was read on: a scroll while the button
        // was held makes the next press a first press.
        let record = held.record();
        match press {
            Press::Control => return Pointer::Released { record },
            Press::At | Press::End => {}
        }
        let hit = self.probe.cell(held.origin);
        let in_input = self
            .note
            .input()
            .read(cx)
            .input_bounds()
            .contains(&held.origin);
        // A divider has a row byte for dragging, but no cell to open on a click.
        if press == Press::At
            && !shift
            && clicks <= 1
            && !in_input
            && hit.is_none()
            && self.probe.on_cell_row(held.origin)
        {
            return Pointer::Released { record };
        }
        let pointer = (clicks <= 1).then_some(pressed);
        let placed = self.dm_at(pointer, window, cx, |model, _, _| {
            let selection = model.read(&grip)?.selection;
            let at = model.carry(&pressed.at)?;
            if !shift && clicks <= 1 && selection.range().is_empty() {
                if in_input && model.fresh_line().is_some() {
                    return Some(model.stamp(at));
                }
                if let Some((cell, offset)) = hit
                    && model.open_cell(cell, offset)
                {
                    return Some(model.stamp(model.byte(offset)));
                }
                model.set_typing_caret(selection.head);
            } else {
                model.set_selection(selection);
            }
            Some(model.stamp(at))
        });
        self.note.revealed();
        self.keyboard_to_note(window, cx);
        placed.map_or(Pointer::Idle, |at| Pointer::Released {
            record: Record { at, ..record },
        })
    }

    /// A press that waited for a paint (`Pointer::Waiting`): made now at its place, then the
    /// pointer's moves since and its release, if it came.
    fn waited(
        &mut self,
        press: Press,
        (origin, shift, clicks): (Point<Pixels>, bool, usize),
        (pointer, moved, up): (Point<Pixels>, bool, bool),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Pointer {
        use Pointer::{Dragging, Idle, Pressed, Released, Releasing, Waiting};
        let event = gpui::MouseDownEvent {
            button: gpui::MouseButton::Left,
            position: origin,
            modifiers: gpui::Modifiers {
                shift,
                ..Default::default()
            },
            click_count: clicks,
            first_mouse: false,
        };
        let next = match self.press(press, Idle, (&event, false), window, cx) {
            Pressed(held) if held.drags(pointer, moved) => {
                let next = self.drag_to(held.grip, held.record(), pointer, None, window, cx);
                self.keyboard_to_note(window, cx);
                next
            }
            next => next,
        };
        if !up {
            return next;
        }
        match next {
            Pressed(held) => self.click(held, window, cx),
            Dragging { grip, record, .. } => self.release(grip, record, pointer, cx),
            Waiting {
                press,
                origin,
                shift,
                clicks,
                ..
            } => Waiting {
                press,
                origin,
                shift,
                clicks,
                pointer,
                moved,
                up: true,
            },
            Idle | Releasing { .. } | Released { .. } => Idle,
        }
    }

    /// A drag's move: the model holds the selection the press made (`Grip`) with its head moved
    /// to the byte under `position` in the frame on screen (`byte_at`), by the library text
    /// area's rule (`extend_selection_range`), and the seat stays (`NoteModel::hold`): no block opens or closes,
    /// so that frame stays the one on screen. On a frame not yet drawn for the model, the head
    /// stays and the next paint works it out (`resolved` is `None`). The drag ends when the press
    /// is of no words now (a load or an edit). Past the column's top or bottom, the next paints
    /// scroll it (`drag_frame`).
    fn drag_to(
        &mut self,
        grip: Stamped<Grip>,
        record: Record,
        position: Point<Pixels>,
        frame: Option<std::time::Instant>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Pointer {
        let answer = self.pointed(position, cx);
        let resolved = match answer {
            Answer::At(_) | Answer::Nothing => Some(self.showing()),
            Answer::NotYet => None,
        };
        let held = self.note.hold(answer.hit(), window, cx, |model, head| {
            hold_to(model, &grip, head)
        });
        if held.is_none() {
            return Pointer::Idle;
        }
        // The head is under the pointer: the column does not scroll to the caret's line (only
        // toward a pointer past its edge).
        self.note.revealed();
        let past = gpui_base::AutoScroll::compute_delta(position.y, self.scroll.bounds()).is_some();
        if past || resolved.is_none() {
            // The next paint scrolls (`drag_frame`), or works the head out.
            cx.notify();
        }
        Pointer::Dragging {
            grip,
            record,
            pointer: position,
            resolved,
            frame: frame.filter(|_| past),
        }
    }

    /// A drag's release at `position`: the hold ends after the next paint (`Pointer::
    /// Releasing`), which is asked for now.
    fn release(
        &mut self,
        grip: Stamped<Grip>,
        record: Record,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> Pointer {
        cx.notify();
        Pointer::Releasing {
            grip,
            record,
            pointer: position,
            paints: 0,
        }
    }

    /// After the paint that followed a drag's release: the head goes to the byte under the
    /// release in the frame on screen, then the hold ends in one move of the DM's: its range,
    /// grown to take both marks of a pair or neither, is the selection, and the blocks it touches
    /// open (`NoteModel::end_hold`). The column does not scroll to it, unless the head's line is
    /// out of view (`after_paint`). A frame that cannot answer yet waits for another paint,
    /// `RELEASE_PAINTS` at most; then the head stays where the last move put it.
    fn released(
        &mut self,
        grip: Stamped<Grip>,
        record: Record,
        position: Point<Pixels>,
        paints: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Pointer {
        let answer = self.pointed(position, cx);
        if let Answer::NotYet = answer
            && paints + 1 < RELEASE_PAINTS
        {
            cx.notify();
            return Pointer::Releasing {
                grip,
                record,
                pointer: position,
                paints: paints + 1,
            };
        }
        self.note.hold(answer.hit(), window, cx, |model, head| {
            if model.holding() && head.is_some() {
                hold_to(model, &grip, head);
            }
        });
        self.end_hold(window, cx);
        record.after_drag()
    }

    /// The hold ends where it is, as a move of the DM's (`Note::dm` settles it: its range is the
    /// selection, and the blocks it touches open); the text area takes the keyboard. Nothing
    /// when no hold goes on.
    fn end_hold(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settle_hold(window, cx) {
            self.keyboard_to_note(window, cx);
        }
    }

    /// The hold ends where it is, as a move of the DM's, and the keyboard stays where it is (it
    /// went elsewhere). True when a hold went on.
    fn settle_hold(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.note.read().holding() {
            return false;
        }
        self.dm(window, cx, |_, _, _| ());
        self.remember_drag_folds();
        true
    }

    /// A paint of the editor during a drag (inside the paint: no move of the model). When this
    /// paint shows another frame than the head was read on (the wheel, a scroll frame, a resize),
    /// the head is read again after it (`Step::Resolve`); the hold opens no block, so a frame
    /// changes only by those. While the pointer is past the column's top or bottom, the column
    /// scrolls toward it by the text area's own drag speed times the time since the frame
    /// before, and asks for the next frame; at the column's end it stops. A pointer that moved
    /// while the editor was not drawn (it was hidden) ends the drag after this paint: the button
    /// may be up.
    #[allow(clippy::too_many_arguments)]
    fn drag_frame(
        &mut self,
        (grip, record): (Stamped<Grip>, Record),
        pointer: Point<Pixels>,
        resolved: Option<Stamped<Shown>>,
        frame: Option<std::time::Instant>,
        now: std::time::Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Pointer {
        let still = Pointer::Dragging {
            grip,
            record,
            pointer,
            resolved,
            frame: None,
        };
        if window.mouse_position() != pointer {
            let state = cx.entity();
            window.defer(cx, move |window, cx| {
                state.update(cx, |state, cx| state.input(Input::Cancel, window, cx));
            });
            return still;
        }
        if resolved != self.shown {
            self.resolve_after_paint(window, cx);
        }
        let Some(delta) = gpui_base::AutoScroll::compute_delta(pointer.y, self.scroll.bounds())
        else {
            return still;
        };
        let at = self.scroll.offset();
        let lowest = -self.scroll.max_offset().y;
        let toward_end = delta > px(0.0);
        if (toward_end && at.y <= lowest) || (!toward_end && at.y >= px(0.0)) {
            return still;
        }
        let since = frame
            .map_or(std::time::Duration::ZERO, |frame| {
                now.saturating_duration_since(frame)
            })
            .min(LONGEST_FRAME);
        let step = delta * (since.as_secs_f32() / SCROLL_STEP.as_secs_f32());
        let y = (at.y - step).min(px(0.0)).max(lowest);
        if y != at.y {
            self.scroll.set_offset(point(at.x, y));
        }
        #[cfg(test)]
        FRAMES_ASKED.with(|count| count.set(count.get() + 1));
        window.request_animation_frame();
        Pointer::Dragging {
            grip,
            record,
            pointer,
            resolved,
            frame: Some(now),
        }
    }

    /// The editor was painted with the document at `bounds`: what this paint shows is recorded
    /// (`Shown`, the frame a point is answered on: the open block and the window this frame laid
    /// out, read once when it was made, so a paint searches nothing in the note), then one step
    /// of the pointer's state (`Step::Painted`), inside the paint.
    pub(super) fn painted_frame(
        &mut self,
        bounds: gpui::Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.place = Place {
            origin: bounds.origin,
            width: bounds.size.width,
        };
        let frame = FrameStamp {
            offset: self.scroll.offset(),
            place: self.place,
        };
        self.shown = self.painted.map(|painted| {
            painted.map(|painted| Shown {
                seat: painted.seat,
                window: painted.window,
                frame,
            })
        });
        self.drop_area = bounds.intersect(&window.content_mask().bounds);
        if let Some(held) = &self.held_drop
            && self.drops_at(held.at)
            && let Some((_, caret)) = self.drop_target(held.at, cx)
        {
            field::paint_caret(caret, self.drop_area, window);
        }
        let now = cx.background_executor().now();
        note::painting(|| self.pointer(Step::Painted(now), window, cx));
    }

    /// PageUp or PageDown: the column scrolls by its height less one line. The caret stays.
    fn page(&mut self, toward: Toward, cx: &mut Context<Self>) {
        let line = Type::Prose.line_px();
        let step = (self.scroll.bounds().size.height - line).max(line);
        let offset = self.scroll.offset();
        let lowest = -self.scroll.max_offset().y;
        let y = match toward {
            Toward::Start => offset.y + step,
            Toward::End => offset.y - step,
        };
        self.scroll
            .set_offset(point(offset.x, y.min(px(0.0)).max(lowest)));
        cx.notify();
    }

    /// A press on a drawn task box whose `[` is at the drawn byte `at`: one byte changes, one
    /// Undo step, the selection stays, and the keyboard comes back to the note (the box is the
    /// note's own control, so Ctrl+Z after it is the note's). The drawn words hold the box in the
    /// state the DM saw (`Controls::task` refused it otherwise, as after a sync that ticked it
    /// between its paint and the press).
    fn task(&mut self, at: Stamped<NoteByte>, window: &mut Window, cx: &mut Context<Self>) {
        // The drawn words are the ones `Controls::task` found the box in, in the state the DM
        // saw: the box flips, at its byte carried into the words now.
        let edit = self.dm(window, cx, |model, _, _| {
            model.toggle_task(model.carry(&at)?)
        });
        if let Some(edit) = edit {
            self.note.edited(edit);
        }
        self.focus_after_press(window, cx);
    }

    /// Return to typing after the pressed control takes the keyboard.
    fn focus_after_press(&self, window: &mut Window, cx: &mut Context<Self>) {
        let state = cx.entity();
        window.defer(cx, move |window, cx| {
            state.update(cx, |state, cx| state.keyboard_to_note(window, cx));
        });
    }

    /// Keys and controls act only on the draft that drew their target.
    fn table_action(
        &mut self,
        stamp: Stamped<()>,
        cell: TableCell,
        action: TableAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(action, TableAction::Fallback) {
            let model = self.note.read();
            if model.read(&stamp).is_some() && model.active_cell() == Some(cell) {
                self.note.program(window, cx, NoteModel::table_source);
            }
            return;
        }
        let mut stale = false;
        let mut blocked = None;
        let edit = self.dm(window, cx, |model, _, _| {
            stale = model.read(&stamp).is_none();
            if stale {
                return None;
            }
            match action {
                TableAction::Insert(how) => model.insert_cell(cell, how).or_else(|| {
                    blocked = how.blocked(cell, model.table_at(cell.table)?.rectangular());
                    None
                }),
                TableAction::Delete(how) => model.delete_cell(cell, how),
                TableAction::Source | TableAction::Fallback => {
                    if model.active_cell() != Some(cell) {
                        model.open_cell(cell, 0);
                    }
                    model.table_source();
                    None
                }
            }
        });
        if let Some(reason) = blocked {
            self.hint_at_caret(reason, cx);
        }
        if stale {
            self.links_state.refused =
                Some("The table changed. Choose the row or column again.".into());
        }
        if let Some(edit) = edit {
            self.note.edited(edit)
        }
        self.keyboard_to_note(window, cx);
    }

    /// One key of the note's table (`KEYS`), as the DM's move. True when it stops here; else
    /// the text area acts on it natively, after the move (a widened seat, a ended composition).
    fn key(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match key {
            Key::Menu => {
                self.context_menu(None, window, cx) || self.key(Key::Table(None), window, cx)
            }
            Key::Table(how) => {
                let model = self.note.read();
                let Some(cell) = model.active_cell() else {
                    return false;
                };
                if let Some(how) = how {
                    self.table_action(model.stamp(()), cell, TableAction::Insert(how), window, cx);
                } else {
                    super::super::menu::open_popup(
                        table::menu_id((cx.entity_id(), model.revision()), cell),
                        window,
                        cx,
                    );
                }
                true
            }
            Key::FollowLink => {
                self.follow_link_at_caret(window, cx);
                true
            }
            Key::Fold(fold) => {
                self.dm(window, cx, |_, _, _| ());
                self.fold_key(fold, window, cx);
                true
            }
            Key::Native => {
                // Escape, End or a line break ends an untyped style.
                self.dm(window, cx, |model, _, _| model.cancel_style());
                false
            }
            Key::Edge(edge) => {
                self.dm(window, cx, |model, _, _| {
                    if model.active_cell().is_some() {
                        return false;
                    }
                    if let Some(line) = model.fresh_line() {
                        // Leaving a proposed row (including with Backspace)
                        // never deletes a neighbour's words.
                        let at = match edge.toward {
                            Toward::Start => {
                                line.at - usize::from(model.source()[..line.at].ends_with('\n'))
                            }
                            Toward::End if model.source()[line.at..].starts_with('\n') => {
                                line.at + 1
                            }
                            Toward::End => return true,
                        };
                        model.set_selection(model.caret(at));
                        return true;
                    }
                    if edge.reach == Reach::Line && model.widen_by_mark() {
                        return false;
                    }
                    if at_edge(model, edge) {
                        match edge.reach {
                            Reach::Words => model.widen_to_words(edge.toward),
                            Reach::Segment | Reach::Line => model.widen(edge.toward),
                        };
                    }
                    false
                })
            }
            Key::LineStart => {
                self.dm(window, cx, |model, _, _| model.widen_by_mark());
                false
            }
            Key::Vertical(toward, false) if self.note.read().active_cell().is_some() => {
                self.dm(window, cx, |model, _, _| {
                    model.move_cell(CellMove::Vertical(toward))
                })
            }
            Key::Vertical(toward, shift) => self.vertical(toward, shift, window, cx),
            Key::Step(back) => {
                // The text area's change first, then the draft's one typing history.
                self.dm(window, cx, |model, _, _| model.cancel_style());
                let now = self.on_step.clone().and_then(|step| step(back, window, cx));
                if let Some(now) = now {
                    // This view asked: it shows the step's selection (`history::path`).
                    self.asked = Some(now.revision);
                    self.follow(&now, window, cx);
                }
                true
            }
            Key::Whole(to) => {
                self.dm(window, cx, |model, _, _| {
                    let len = model.source().len();
                    let anchor = model
                        .selection()
                        .map_or(0, |selection| selection.anchor.get());
                    let selection = match to {
                        // As the text area does: the selection's direction stays.
                        Whole::All => model.select(
                            0..len,
                            model
                                .selection()
                                .is_some_and(|selection| selection.reversed()),
                        ),
                        Whole::Start => return model.move_to_edge(Toward::Start),
                        Whole::End => return model.move_to_edge(Toward::End),
                        Whole::SelectToStart => model.select(0..anchor, true),
                        Whole::SelectToEnd => model.select(anchor..len, false),
                    };
                    model.set_selection(selection);
                });
                // Even at the same byte the DM may have scrolled away.
                self.note.reveal_caret(cx);
                true
            }
            Key::Page(toward) => {
                self.dm(window, cx, |_, _, _| ());
                self.page(toward, cx);
                true
            }
            Key::Swallow => true,
            Key::Copy { cut } => {
                self.dm(window, cx, |_, _, _| ());
                let model = self.note.read();
                if cut {
                    let Some(markdown) = model.cut_markdown() else {
                        return false;
                    };
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(markdown));
                    return self.note.paste("", window, cx);
                }
                let hidden = self
                    .drag_folds()
                    .into_iter()
                    .flat_map(|sections| sections.iter().map(|(_, body)| body.clone()));
                let Some((text, metadata)) = model.copy_with_metadata(hidden) else {
                    return false;
                };
                cx.write_to_clipboard(gpui::ClipboardItem::new_string_with_metadata(
                    text, metadata,
                ));
                true
            }
            Key::Paste { plain } => self.paste(&mut cx.read_from_clipboard(), plain, window, cx),
            // Enter where no rule applies is the text area's line break; Ctrl+B, Ctrl+I,
            // Ctrl+] and Ctrl+[ do nothing there.
            Key::Markdown(MarkdownKey::Enter) if self.note.read().active_cell().is_some() => {
                let (took, stayed) = self.dm(window, cx, |model, _, _| {
                    let before = model.active_cell();
                    let took = model.move_cell(CellMove::Enter);
                    (took, before == model.active_cell())
                });
                if took && stayed {
                    self.hint_at_caret("Ctrl+Alt+Down adds a row.", cx);
                }
                took
            }
            Key::Markdown(key) => self.markdown_key(key, window, cx) || key != MarkdownKey::Enter,
            Key::Tab(back) => {
                // Escape, then Tab: the keyboard moves on, also from a list item. While the link
                // picker is open, Tab is the picker's (`links::tab_in` takes it first).
                if self.after_escape || self.links_state.is_open() {
                    return false;
                }
                if self.note.read().active_cell().is_some() {
                    return self.dm(window, cx, |model, _, _| {
                        model.move_cell(CellMove::Tab(back))
                    });
                }
                let key = if back {
                    MarkdownKey::Unnest
                } else {
                    MarkdownKey::Nest
                };
                // A list item that cannot go in or out keeps the keyboard; elsewhere Tab moves
                // it on, with one reading of the words.
                self.dm(window, cx, |model, _, _| model.in_list_item()) && {
                    self.markdown_key(key, window, cx);
                    true
                }
            }
        }
    }

    fn paste(
        &mut self,
        clipboard: &mut Option<gpui::ClipboardItem>,
        plain: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let text = clipboard.as_ref().and_then(|item| item.text());
        if !plain {
            if let Some(copied) = clipboard
                .as_ref()
                .and_then(|item| item.metadata())
                .and_then(|data| CopiedNote::read(text.as_deref(), data))
            {
                return match self.dm(window, cx, |model, _, _| copied.paste(model)) {
                    NotePaste::Link(edit) => {
                        self.note.edited(edit);
                        true
                    }
                    NotePaste::Words(words) => {
                        self.offer_table_source(words, window, cx)
                            || self.note.paste(words, window, cx)
                    }
                };
            }
            if let Some(images) = rich_paste::images(clipboard, text.as_deref()) {
                self.attach(images, window, cx);
                return true;
            }
            if let Some(text) = text.as_deref() {
                let reader = crate::gui::kit::markdown::KeyReader::of(cx);
                let (from, managed) = (self.links.from.clone(), self.managed);
                if let Some(edit) = self.dm(window, cx, |model, _, _| {
                    model.paste_link(text, |words, proposal| {
                        reader.accepts_link(words, proposal, from.as_ref(), managed)
                    })
                }) {
                    self.note.edited(edit);
                    return true;
                }
            }
            if let Some(words) = rich_paste::markdown(clipboard.as_ref()) {
                self.dm(window, cx, |_, _, _| ());
                return self.offer_table_source(&words, window, cx)
                    || self.note.paste(&words, window, cx);
            }
        }
        if text
            .as_deref()
            .is_some_and(|words| self.offer_table_source(words, window, cx))
        {
            return true;
        }
        self.dm(window, cx, |_, _, _| ());
        if plain && let Some(text) = text {
            super::super::markdown_source::paste_plain(self.note.input(), &text, window, cx);
        }
        plain
    }

    /// A multiline paste into a cell offers the table's source editor.
    fn offer_table_source(
        &mut self,
        words: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        words.contains(['\n', '\r']) && self.offer_cell_paste(words, window, cx)
    }

    /// A Markdown key's rule (`NoteModel::markdown_key`): true when it made its edit. The Reader
    /// decides whether the rule's edit is what it declares (`kit::markdown::keys`).
    fn markdown_key(
        &mut self,
        key: MarkdownKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let reader = crate::gui::kit::markdown::KeyReader::of(cx);
        let (from, managed) = (self.links.from.clone(), self.managed);
        let before = self.note.read().pending_style();
        let edit = self.dm(window, cx, |model, _, _| {
            model.markdown_key(key, |words, proposal| {
                reader.accepts(words, proposal, from.as_ref(), managed)
            })
        });
        if matches!(key, MarkdownKey::Strong | MarkdownKey::Emphasis) {
            let model = self.note.read();
            if edit.is_none() && before == model.pending_style() {
                self.hint_at_caret(self.style_reason(), cx);
            }
            cx.notify();
        }
        edit.map(|edit| self.note.edited(edit)).is_some()
    }

    fn hint_at_caret(&mut self, reason: &'static str, cx: &mut Context<Self>) {
        let model = self.note.read();
        self.input_hint = model.selection().map(|at| model.stamp((at, reason)));
        cx.notify();
    }

    fn style_reason(&self) -> &'static str {
        let model = self.note.read();
        let range = model.selection().map_or(0..0, Selection::range);
        let selected = &model.source()[range];
        if matches!(
            model.seat_kind(),
            Some(BlockKind::Code | BlockKind::Html | BlockKind::Managed)
        ) {
            "Select prose outside code or data."
        } else if selected.contains('\n') {
            "Select words in one paragraph."
        } else if selected.contains('|') && model.active_cell().is_none() {
            "Select words in one cell."
        } else if selected.trim().is_empty() {
            "Select text outside Markdown marks."
        } else {
            "Select words within one style or link."
        }
    }

    pub(super) fn caret_hint(&self, cx: &App) -> Option<(&'static str, Point<Pixels>)> {
        use crate::gui::theme::{S, XS};
        let model = self.note.read();
        let label = model.pending_style().or_else(|| {
            let (at, why) = model.read(self.input_hint.as_ref()?)?;
            (Some(*at) == model.selection()).then_some(*why)
        })?;
        let caret = self.caret_line(cx)?;
        let bounds = self.scroll.bounds();
        let top = if caret.top() - Type::Small.line_px() - XS >= bounds.top() {
            caret.top() - Type::Small.line_px() - XS
        } else {
            caret.bottom() + XS
        };
        let origin = point(caret.left() + S, top) - self.place.origin;
        Some((label, origin))
    }

    /// Edit match opens the matching paragraph or cell at its first character.
    /// Leave the bar open if settling the input changed the words in the meantime.
    pub(super) fn edit_match(
        &mut self,
        drawn: &Stamped<()>,
        at: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let moved = self.dm(window, cx, |model, _, _| {
            if model.read(drawn).is_none() || !model.window().holds(at) {
                return false;
            }
            model.jump_to(at);
            true
        });
        if moved {
            self.keyboard_to_note(window, cx);
            self.note.reveal_caret(cx);
        }
        moved
    }

    /// The find's replace (Ctrl+H, `kit::find::Replacer`): `ranges`, drawn on the words
    /// `drawn` stamps, become `with`, as one edit of the DM's through the note's one edit path
    /// (one Undo step). Refused whole, before any edit, when the words changed since they were
    /// drawn; else the ranges still a match of `query` are replaced, and it says how many.
    pub(super) fn replace(
        &mut self,
        drawn: &Stamped<()>,
        query: &crate::gui::kit::find::Needle,
        ranges: &[std::ops::Range<usize>],
        with: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> crate::gui::kit::find::Replaced {
        use crate::gui::kit::find::Replaced;
        self.inputs += 1;
        let Some(replaced) = self.dm(window, cx, |model, _, _| {
            // Settling the input can commit a composition. Check the revision
            // here, on the same words that would take the replacement.
            model.read(drawn)?;
            Some(model.replace_matches(ranges, with, |words, range| {
                query.matches(words, range.clone()).first() == Some(range)
            }))
        }) else {
            return Replaced::Changed;
        };
        let (count, after) = replaced.made.map_or((0, None), |(edit, count)| {
            let after = edit.after().map(|selection| selection.head.get());
            self.note.edited(edit);
            (count, after)
        });
        // A replacement is exact. The draft refuses it if the words have changed.
        let made = self.flush(window, cx);
        cx.notify();
        if made {
            Replaced::Done {
                count,
                after,
                kept_cells: replaced.kept_cells,
                kept_links: replaced.kept_links,
            }
        } else {
            Replaced::Changed
        }
    }

    /// Ctrl+Enter: with the caret inside a link's source, follow it (as Ctrl+click does); else
    /// nothing, and no line is added. The link resolves against the whole note.
    fn follow_link_at_caret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.dm(window, cx, |model, _, _| {
            model.selection().map(|s| s.head.get())
        });
        let at = self
            .links_state
            .just_written(self.note.read())
            .and_then(|end| end.checked_sub(1))
            .or(at);
        if let Some(at) = at
            && let Some(target) = self.source_link(at, cx)
        {
            if field::missing_link(&target, &self.links, cx) {
                self.change_link(at, window, cx);
                return;
            }
            let links = self.links.clone();
            field::follow_link(target, &links, window, cx);
        }
    }

    /// Up or Down, with Shift or not: Splat moves the caret, the text area never does. The
    /// target is the stop nearest the run's x on the row above or below: inside the open block,
    /// the text area's row there; past its edge, the drawn row beside it (`SourceProbe::
    /// row_beside`); past the note's edge, the caret stays and the run keeps its x (Shift: the
    /// note's start or end).
    /// The run keeps one x from its first key. The move is made in this event, in one step,
    /// against the frame on screen (the text area's rows and the drawn blocks' rows are one
    /// space); when that frame is not of these words and this seat, a fallback the model can
    /// give. True when the note is open (it stops here).
    fn vertical(
        &mut self,
        toward: Toward,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let input = self.note.input().clone();
        let (probe, painted, goal, inputs) =
            (self.probe.clone(), self.painted, self.goal, self.inputs);
        let moved = self.dm(window, cx, |model, _, cx| {
            let (Some(selection), Some(seat), Some(view)) =
                (model.selection(), model.seat(), model.display())
            else {
                return Vertical::AtRest;
            };
            let text = view.text.to_owned();
            let input = input.read(cx);
            // The run goes on only from the selection it left, in the same words.
            let kept = goal
                .as_ref()
                .and_then(|goal| model.read(goal))
                .copied()
                .filter(|run| run.selection == selection && run.input + 1 == inputs);
            // The frame on screen: its drawn rows answer while it is of these words and this
            // seat; the text area's drawn caret only while it is of this selection too. Else (a
            // key since the paint) the model's position and fallbacks.
            let painted = painted.as_ref().and_then(|painted| model.read(painted));
            let laid = painted.is_some_and(|painted| painted.seat == Some(seat));
            let caret_laid = painted == Some(&Painted::of(model));
            // The text area's layout is of other words or another seat (a write before the
            // frame): the model's hard lines, total over the note.
            if !laid {
                return hard_line(model, toward, shift);
            }
            let up = toward == Toward::Start;
            let started = selection.head;
            let range = view.selection.range();
            // V1: the move starts from the head where it is drawn, with a selection too; a plain
            // move from a selection starts a run (its own x) and leaves a caret.
            let collapse = !shift && !range.is_empty();
            let from = view.selection.head.get();
            let landed_row = kept
                .and_then(|run| run.landed)
                .filter(|(head, at, _)| {
                    *at == seat && seat.seat(*head).map(|byte| model.shown(byte)) == Some(from)
                })
                .map(|(_, _, row)| row);
            let map = input.display_map();
            // The caret as the text area drew it (on a soft wrap it is on the row its key left it
            // on, its end or the next one's start), while the move starts from it.
            // Not for a plain move from a selection (no caret is drawn at a selection's head),
            // and only while the frame was painted for this selection, or the drawn caret lies on
            // the head's own row by the text area's layout (either side of a soft wrap).
            let on_head_row = |caret: &gpui::Bounds<Pixels>| {
                let row_top = |range: Range<usize>| input.range_to_bounds(&range).map(|b| b.top());
                let before = text[..floor_boundary(&text, from)]
                    .chars()
                    .next_back()
                    .map_or(0, char::len_utf8);
                [row_top(from..from), row_top(from - before..from)]
                    .into_iter()
                    .flatten()
                    .any(|top| (f32::from(top) - f32::from(caret.top())).abs() < 1.0)
            };
            let drawn = (!collapse)
                .then(|| input.prepaint_caret_geometry())
                .flatten()
                .map(|caret| caret.cursor_bounds())
                .filter(|caret| caret_laid || on_head_row(caret));
            let drawn_row = drawn.and_then(|caret| {
                let line = f32::from(input.line_height()?).max(1.0);
                let rows = f32::from(caret.top() - input.input_bounds().top()) / line;
                Some(rows.round().max(0.0) as usize)
            });
            let row = landed_row
                .or(drawn_row.filter(|row| *row < map.display_row_count()))
                .unwrap_or_else(|| display_row(map, &text, from));
            // The caret's x as the text area measures it: after the letter before it on its row
            // (a blank that hangs past a soft wrap is measured where its glyph is, past the drawn
            // caret), else where the caret is drawn.
            let before = text[..floor_boundary(&text, from)]
                .chars()
                .next_back()
                .filter(|letter| *letter != '\n')
                .map(char::len_utf8);
            let after_letter = before
                .filter(|_| drawn_row.is_some_and(|row| display_row(map, &text, from - 1) == row))
                .and_then(|len| input.range_to_bounds(&(from - len..from)))
                .map(|letter| letter.right());
            // Rule V6: a step the other way, with no clamp on either step, comes back to the byte
            // the last step started from, where it is a stop of the row (`pick`).
            let back = kept
                .filter(|_| !collapse)
                .and_then(|run| run.back)
                .filter(|(_, last, clamped)| *last != toward && !clamped)
                .map(|(from, _, _)| from);
            let x = match kept {
                Some(run) if !collapse => Some(run.x),
                _ => after_letter
                    .or(drawn.map(|caret| caret.left()))
                    .or_else(|| byte_x(input, &text, from)),
            };
            // No x from the layout on screen: the model's hard lines.
            let Some(x) = x else {
                return hard_line(model, toward, shift);
            };
            let rows = map.display_row_count();
            let next = if up {
                row.checked_sub(1)
            } else {
                Some(row + 1).filter(|row| *row < rows)
            };
            let mut clamped = true;
            let (target, landed) = match next {
                Some(next) => {
                    let back = back
                        .and_then(|back| seat.seat(back))
                        .map(|byte| model.shown(byte));
                    let (at, _, edge) = closest_on_row(input, map, &text, next, x, back);
                    clamped = edge;
                    (seat.note(model.input_caret(at)), Some(next))
                }
                None => match model.neighbour(toward).cloned() {
                    Some(beside) => {
                        // The open block's first or last row, as the text area drew it (an
                        // empty block has no row bounds: its text area's).
                        let area = input.input_bounds();
                        let edge = if up {
                            input
                                .range_to_bounds(&(0..0))
                                .map_or(area.top(), |first| first.top())
                        } else {
                            input
                                .range_to_bounds(&(text.len()..text.len()))
                                .map_or(area.bottom(), |last| last.bottom())
                        };
                        // Rule V2 and V3: of the drawn row beside the open block in the frame
                        // on screen, the stop nearest the run's x. Not laid out for these words:
                        // by the model's lines, a blank run's nearest line start, else the
                        // neighbour's near end.
                        let beside_row = laid
                            .then(|| probe.row_beside(edge, !up, seat.range()))
                            .flatten();
                        let drawn = beside_row
                            .as_ref()
                            .and_then(|row| nearest_stop(model, row, x, back))
                            .map(|(at, edge)| {
                                clamped = edge;
                                at
                            });
                        if !shift
                            && beside.kind == BlockKind::Table
                            && let (Some(row), Some(at)) = (&beside_row, drawn)
                            && let Some((_, left)) = row.stops.iter().find(|stop| stop.0 == at)
                            && let Some((cell, _)) =
                                probe.cell(point(*left, (row.top + row.bottom) / 2.))
                            && cell.table == beside.text.start
                            && model.open_cell(cell, at)
                        {
                            return Vertical::Moved(None);
                        }
                        let at = drawn.unwrap_or_else(|| match (beside.kind, up) {
                            (BlockKind::Blank, true) => {
                                let source = model.source();
                                let body = source[..beside.text.end]
                                    .strip_suffix('\n')
                                    .map_or(beside.text.end, str::len);
                                source[..body]
                                    .rfind('\n')
                                    .map_or(0, |newline| newline + 1)
                                    .max(beside.text.start)
                            }
                            (_, true) => beside.text.end,
                            // A list item's mark stays drawn: its stop is its words' start.
                            (_, false) => beside
                                .mark
                                .as_ref()
                                .map_or(beside.text.start, |mark| mark.end),
                        });
                        (model.byte(at), None)
                    }
                    None if shift => (model.byte(if up { 0 } else { model.source().len() }), None),
                    // The note's first or last row: the caret stays at the head (a plain key
                    // from a selection leaves a caret there), and the run keeps its x.
                    None => (selection.head, Some(row)),
                },
            };
            land_vertical(model, selection, target, shift);
            let landed = landed
                .filter(|_| model.seat() == Some(seat))
                .map(|row| (target, seat, row));
            let selection = model.selection().unwrap_or(selection);
            Vertical::Moved(Some(model.stamp(Run {
                x,
                landed,
                selection,
                input: inputs,
                back: Some((started, toward, clamped)),
            })))
        });
        match moved {
            Vertical::Moved(run) => {
                self.goal = run;
                true
            }
            Vertical::AtEdge => {
                self.goal = None;
                true
            }
            Vertical::AtRest => false,
        }
    }

    /// Position the input before the scroll column places its children.
    pub(super) fn keep_caret(&self, top: Pixels, bounds: gpui::Bounds<Pixels>, cx: &mut App) {
        if let Some(view) = self.note.read().display() {
            let input = self.note.input().read(cx);
            let (ty, line) = self.seat_type();
            let head = view.selection.head.get();
            // When a cell becomes a whole table, the input still wraps at
            // the old cell width until its own prepaint. Use the new width now.
            let row = if input.input_bounds().size.width == bounds.size.width {
                display_row(input.display_map(), view.text, head)
            } else {
                let width = (bounds.size.width - super::LIBRARY_WRAP_MARGIN).max(px(1.));
                let text = input.display_map().text().clone();
                let mut map = library::DisplayMap::new(ty.font(), ty.size_px(), Some(width));
                map.set_text(&text, cx);
                display_row(&map, view.text, head)
            };
            let y = self.scroll.bounds().top() + top - bounds.top() - line * row as f32;
            self.scroll.set_offset(point(self.scroll.offset().x, y));
        }
    }

    fn caret_line(&self, cx: &App) -> Option<gpui::Bounds<Pixels>> {
        let head = self.note.read().display()?.selection.head.get();
        self.note.input().read(cx).range_to_bounds(&(head..head))
    }

    /// Keep a visible line in place on a mode switch. After a move leave
    /// one line above and below the caret.
    fn bring_caret_into_view(&mut self, line: gpui::Pixels, cx: &App) -> bool {
        // During a hold the head is under the pointer: the edge scroll moves the column.
        if self.note.read().holding() {
            return false;
        }
        let Some(caret) = self.caret_line(cx) else {
            return false;
        };
        let column = self.scroll.bounds();
        let offset = self.scroll.offset();
        let (top, bottom) = (caret.top() - line, caret.bottom() + line);
        let y = match self.note.reveal() {
            Some(Reveal::Keep(at)) => offset.y + (column.top() + at - caret.top()),
            Some(Reveal::Nearest) if top < column.top() => offset.y + (column.top() - top),
            Some(Reveal::Nearest) if bottom > column.bottom() => {
                offset.y - (bottom - column.bottom())
            }
            _ => return false,
        };
        let y = y.clamp(-self.scroll.max_offset().y, px(0.0));
        if y == offset.y {
            return false;
        }
        self.scroll.set_offset(point(offset.x, y));
        true
    }

    /// The type and line of the seat's words, as the Reader sets them. In written spacing
    /// a code block uses the prose line, including the lines that hold its fences.
    fn seat_type(&self) -> (Type, Pixels) {
        if let Some(cell) = self.note.read().active_cell() {
            let ty = if cell.row == 0 {
                Type::StatLabel
            } else {
                Type::Stat
            };
            return (ty, ty.line_px());
        }
        let ty = match self.note.read().seat_kind() {
            Some(BlockKind::Heading(level)) => {
                pulldown_cmark::HeadingLevel::try_from(level as usize)
                    .map_or(Type::Prose, |level| {
                        super::super::markdown::heading_type(level, false)
                    })
            }
            Some(BlockKind::Table) => Type::Mono,
            Some(BlockKind::Code) => return (Type::Mono, Type::Prose.line_px()),
            _ => self.note.prose,
        };
        (ty, ty.line_px())
    }
}

/// What Up or Down did. There is no value for a key taken with nothing done.
enum Vertical {
    /// The caret moved, and the run that goes on from it (`None`: a fallback, which keeps no
    /// x; the next key starts a run).
    Moved(Option<Stamped<Run>>),
    /// The caret is on the note's first or last line, and stays (Shift: the note's start or
    /// end).
    AtEdge,
    /// The note is at rest: the key is not the note's.
    AtRest,
}

/// Both the drawn row and hard-line paths place the same kind of caret or selection.
fn land_vertical(model: &mut NoteModel, from: Selection, head: NoteByte, shift: bool) {
    if shift {
        model.set_selection(Selection { head, ..from });
    } else if head != from.head {
        model.set_typing_caret(model.past_managed(from.head, head));
    } else if from.anchor != head {
        model.set_selection(model.caret(head.get()));
    }
}

/// The model's fallback for Up and Down, total over the note's lines: the hard line above or
/// below the head, at the same column in characters, clipped to that line's length. A plain
/// move lands at or after a list item's mark. On the note's first or last line the caret
/// stays (Shift: it goes to the note's start or end).
fn hard_line(model: &mut NoteModel, toward: Toward, shift: bool) -> Vertical {
    let Some(selection) = model.selection() else {
        return Vertical::AtRest;
    };
    let source = model.source();
    let head = floor_boundary(source, selection.head.get());
    let start = source[..head].rfind('\n').map_or(0, |newline| newline + 1);
    // Hidden heading and inline marks do not occupy columns. With no
    // painted row, count the characters the input actually shows.
    let column = match (model.seat(), model.projection()) {
        (Some(seat), Some(map)) if start >= seat.start().get() => {
            let from = map.shown(start - seat.start().get());
            let to = map.shown(head - seat.start().get());
            map.text()[from..to].chars().count()
        }
        _ => source[start..head].chars().count(),
    };
    // The window's first line is the first line there is (the window starts at a line start).
    let line = match toward {
        Toward::Start => (start > model.window().start().get()).then(|| {
            let end = start - 1;
            source[..end].rfind('\n').map_or(0, |newline| newline + 1)..end
        }),
        // The window's last line is the last line there is (the window ends at a line end).
        Toward::End => source[head..]
            .find('\n')
            .map(|newline| head + newline + 1)
            .filter(|begin| *begin <= model.window().end().get())
            .map(|begin| {
                begin
                    ..source[begin..]
                        .find('\n')
                        .map_or(source.len(), |next| begin + next)
            }),
    };
    let target = match line {
        Some(line) => {
            let text = &source[line.start..line.end];
            let at = line.start
                + text
                    .char_indices()
                    .nth(column)
                    .map_or(text.len(), |(at, _)| at);
            if shift {
                at
            } else {
                at.max(model.line_words_start(line.start))
            }
        }
        None if shift => match toward {
            Toward::Start => 0,
            Toward::End => source.len(),
        },
        None => {
            if !shift && !selection.range().is_empty() {
                model.set_selection(model.caret(head));
            }
            return Vertical::AtEdge;
        }
    };
    land_vertical(model, selection, model.byte(target), shift);
    Vertical::Moved(None)
}

/// The one place a press's selection (`Grip`) and byte are chosen, before what was pressed
/// decides anything, as the library text area chooses them at its press: from the pressed byte
/// `pressed` (in the words it was stamped for), a caret there; with Shift, the range from the
/// selection's anchor (the window's start at rest) to it; for a second press (`clicks`, the
/// platform's count, which `NoteState::press` trusts only while its record holds), the word
/// there, and for a third, its line. A drag keeps that unit whole. `None` for stale words.
fn press_grip(
    model: &NoteModel,
    pressed: Stamped<NoteByte>,
    (clicks, shift): (usize, bool),
) -> Option<(Stamped<Grip>, Stamped<NoteByte>)> {
    let at = model.carry(&pressed)?;
    let unit = match clicks {
        0 | 1 => None,
        2 => Some(SelectionUnit::Word),
        _ => Some(SelectionUnit::Line),
    };
    let (selection, unit) = match unit {
        Some(unit) => match unit_range(unit, model, at) {
            Some(range) => (model.select(range, false), Some(unit)),
            None => (model.caret(at.get()), None),
        },
        None if shift => {
            let anchor = model
                .selection()
                .map_or(model.window().start(), |s| s.anchor);
            (Selection { anchor, head: at }, None)
        }
        None => (model.caret(at.get()), None),
    };
    Some((model.stamp(Grip { selection, unit }), model.stamp(at)))
}

/// The hold a drag makes from its press's selection (`grip`): the model's held selection (the
/// press's own when the hold starts) with its head moved to `head` by the library text area's
/// rule (`extend_selection_range`), or as it is when there is no byte to read. `None` when the press is of
/// other words: the drag is over.
fn hold_to(model: &mut NoteModel, grip: &Stamped<Grip>, head: Option<NoteByte>) -> Option<()> {
    let grip = *model.read(grip)?;
    let held = model
        .holding()
        .then(|| model.selection())
        .flatten()
        .unwrap_or(grip.selection);
    let selection = match head {
        None => held,
        Some(head) => {
            let (offset, original) = if let Some(unit) = grip.unit {
                let range = grip.selection.range();
                let offset = unit.snap(range.clone(), head.get(), |at| {
                    unit_range(unit, model, model.byte(at))
                });
                (offset, Some(range))
            } else {
                (head.get(), None)
            };
            let (range, reversed) = TextareaState::extend_selection_range(
                held.range(),
                held.reversed(),
                offset,
                original,
            );
            model.select(range, reversed)
        }
    };
    model.hold(selection.anchor, selection.head);
    Some(())
}

/// Rule P, the one answer to "the note's byte at this point", for a press and a drag: in the
/// frame on screen (`painted`), in window coordinates. In the open block Kit returns
/// the byte and caret side. Elsewhere use the drawn blocks (`SourceProbe::at`). Left or
/// right of a row, its start or end; above the document's top, the window's start; below its
/// bottom, the note's end. Inside the document but past the column's top or bottom (`column`),
/// the row at that edge of the column: only the rows near the view are built, and the edge
/// scroll brings the next ones. The screen's order is the note's, so a point above the open
/// block is never past its start, and one below it never before its end. `None` while the frame
/// on screen is not of these words and this window, and on the painted open block once another
/// opened since the paint (its rows are laid out again). It costs the drawn blocks' hits and one
/// row of the text area.
fn byte_at(
    model: &NoteModel,
    probe: &SourceProbe,
    input: &TextareaState,
    (position, column): (Point<Pixels>, gpui::Bounds<Pixels>),
) -> Option<Hit> {
    let drawn_hit = |at| Hit {
        at: model.stamp(model.byte(at)),
        line_end: false,
    };
    let area = model.seat().map(|seat| (seat, input.input_bounds()));
    let drawn = probe.document_extent();
    let top = [drawn.map(|(top, _)| top), area.map(|area| area.1.top())]
        .into_iter()
        .flatten()
        .min()?;
    let bottom = [
        drawn.map(|(_, bottom)| bottom),
        area.map(|area| area.1.bottom()),
    ]
    .into_iter()
    .flatten()
    .max()?;
    let y = position.y;
    if y < top {
        return Some(drawn_hit(model.window().start().get()));
    }
    if y >= bottom {
        return Some(drawn_hit(model.source().len()));
    }
    // Inside the document, the pointer reads the column's part of it that is shown.
    let shown = top.max(column.top())..bottom.min(column.bottom());
    let y = if shown.start < shown.end {
        y.clamp(shown.start, shown.end - px(0.5))
    } else {
        y
    };
    let position = point(position.x, y);
    let Some((seat, bounds)) = area else {
        return probe.at(position).map(drawn_hit);
    };
    if bounds.top() <= y
        && y < bounds.bottom()
        && (model.active_cell().is_none() || bounds.contains(&position))
    {
        let (offset, line_end) = input.index_for_mouse_position(position);
        let at = model.byte(seat.note(model.input_caret(offset)).get());
        return Some(Hit {
            at: model.stamp(at),
            line_end,
        });
    }
    let (start, end) = (seat.start().get(), seat.end().get());
    let at = probe.at(position);
    Some(drawn_hit(if y < bounds.top() {
        at.map_or(start, |at| at.min(start))
    } else {
        at.map_or(end, |at| at.max(end))
    }))
}

/// Whether the selection is at the seat's edge for this key (the model's view of it).
fn at_edge(model: &NoteModel, edge: Edge) -> bool {
    let Some(view) = model.display() else {
        return false;
    };
    let range = view.selection.range();
    let head = view.selection.head.get();
    // A word key reaches past the edge when only blanks lie between the head and it.
    let beyond = match edge.toward {
        Toward::Start => slice(view.text, 0..head),
        Toward::End => slice(view.text, head..view.text.len()),
    };
    let at = match edge.reach {
        Reach::Segment | Reach::Line => beyond.is_empty(),
        Reach::Words => beyond.trim().is_empty(),
    };
    match edge.test {
        Test::Caret => range.is_empty() && at,
        Test::Head => at,
    }
}

/// The stop a vertical step takes on a drawn row: of its stops that are positions the model
/// allows (`NoteModel::byte`), the one `pick` takes, and whether the step was clamped.
fn nearest_stop(
    model: &NoteModel,
    row: &DrawnRow,
    x: Pixels,
    back: Option<NoteByte>,
) -> Option<(usize, bool)> {
    let stops: Vec<(usize, Pixels)> = row
        .stops
        .iter()
        .copied()
        .filter(|(at, _)| model.byte(*at).get() == *at)
        .collect();
    pick(&stops, x, back.map(NoteByte::get))
}

/// The one choice of a vertical step's stop on a row, the open block's or a drawn one: the
/// byte the run's last step started from (`back`), where it is one of the row's `stops` and
/// this step is not clamped (rule V6, which wins over V3 on a row a block drew anew between
/// the two steps); else the stop nearest `x` (rule V3; of two as near, the first). With it,
/// whether the step is clamped: every stop lies on one side of `x`, or the row has one stop.
fn pick(stops: &[(usize, Pixels)], x: Pixels, back: Option<usize>) -> Option<(usize, bool)> {
    let clamped = stops.len() < 2
        || stops.iter().all(|stop| stop.1 < x - px(0.5))
        || stops.iter().all(|stop| stop.1 > x + px(0.5));
    let far = |stop: &&(usize, Pixels)| f32::from((stop.1 - x).abs());
    let at = back
        .filter(|back| !clamped && stops.iter().any(|stop| stop.0 == *back))
        .or_else(|| {
            stops
                .iter()
                .min_by(|a, b| far(a).total_cmp(&far(b)))
                .map(|stop| stop.0)
        })?;
    Some((at, clamped))
}

/// The display row of byte `at` of `text` (a caret on a soft wrap boundary is on the row that
/// starts there).
pub(super) fn display_row(map: &library::DisplayMap, text: &str, at: usize) -> usize {
    let at = floor_boundary(text, at);
    let line = text[..at].matches('\n').count();
    let column = at - text[..at].rfind('\n').map_or(0, |newline| newline + 1);
    map.buffer_pos_to_display_pos(library::BufferPoint::new(line, column))
        .row
}

/// The byte of `text` at a buffer point (line and byte column).
fn point_byte(text: &str, line: usize, column: usize) -> usize {
    let start = if line == 0 {
        0
    } else {
        text.match_indices('\n')
            .nth(line - 1)
            .map_or(text.len(), |(at, _)| at + 1)
    };
    floor_boundary(text, start + column)
}

/// Where the caret at byte `at` is drawn: its x, as the text area places a caret there.
fn byte_x(input: &TextareaState, text: &str, at: usize) -> Option<Pixels> {
    let at = floor_boundary(text, at);
    // A line's start: the text's left edge (an empty line has no glyph to measure).
    if at == 0 || text[..at].ends_with('\n') {
        return Some(input.input_bounds().left());
    }
    // After the letter before it on its row: that letter's right edge (a blank that hangs past a
    // soft wrap is measured where it is drawn, as the text area measures its caret).
    let before = text[..at].chars().next_back().map_or(0, char::len_utf8);
    let map = input.display_map();
    if display_row(map, text, at - before) == display_row(map, text, at) {
        return input
            .range_to_bounds(&(at - before..at))
            .map(|letter| letter.right());
    }
    input.range_to_bounds(&(at..at)).map(|caret| caret.left())
}

/// The byte on display row `row` whose caret place is closest to `x`, as the text area places a
/// caret on a row: before the first glyph whose middle lies past `x`, else the row's end; or the
/// run's `back` byte (`pick`). True when it is the row's end at a soft wrap (the caret belongs to
/// this row there); then true when the step is clamped (`pick`).
pub(super) fn closest_on_row(
    input: &TextareaState,
    map: &library::DisplayMap,
    text: &str,
    row: usize,
    x: Pixels,
    back: Option<usize>,
) -> (usize, bool, bool) {
    let start_point = map.display_pos_to_buffer_pos(library::DisplayPoint::new(row, 0));
    let start = point_byte(text, start_point.line, start_point.col);
    let line_end = text[start..]
        .find('\n')
        .map_or(text.len(), |newline| start + newline);
    let (end, wrapped) = if row + 1 < map.display_row_count() {
        let next = map.display_pos_to_buffer_pos(library::DisplayPoint::new(row + 1, 0));
        if next.line == start_point.line {
            (point_byte(text, next.line, next.col).min(line_end), true)
        } else {
            (line_end, false)
        }
    } else {
        (line_end, false)
    };
    // As GPUI places a caret on a line (`closest_index_for_x`): the first glyph whose left edge
    // is at or past `x`, or the one before it when that is nearer (a tie goes before); past the
    // last glyph's left edge, the row's end. A row of one byte: its end past its middle.
    // Each letter's caret stop (its left edge as the caret is drawn there; a letter's own
    // bounds can be missing where its styles split).
    let glyphs: Vec<(usize, gpui::Bounds<Pixels>)> = text[start..end]
        .char_indices()
        .filter_map(|(offset, letter)| {
            let at = start + offset;
            let left = input.range_to_bounds(&(at..at))?;
            let right = input
                .range_to_bounds(&(at..at + letter.len_utf8()))
                .map_or(left.right(), |bounds| bounds.right());
            Some((
                at,
                gpui::Bounds::from_corners(left.origin, point(right, left.bottom())),
            ))
        })
        .collect();
    // Rule V3: the caret stop nearest `x` (a tie goes to the earlier stop), the row's end among
    // them; rule V4: a row that goes on after a soft wrap has no end stop of its own (the text
    // area draws that byte at the next row's start), so its last letter's stop is the last.
    let end_x = glyphs.last().map(|(_, bounds)| bounds.right()).or_else(|| {
        input
            .range_to_bounds(&(start..start))
            .map(|caret| caret.left())
    });
    let mut stops: Vec<(usize, Pixels)> = glyphs
        .iter()
        .map(|(at, bounds)| (*at, bounds.left()))
        .collect();
    if !wrapped || stops.is_empty() {
        stops.extend(end_x.map(|end_x| (end, end_x)));
    }
    let (at, clamped) = pick(&stops, x, back).unwrap_or((end, true));
    (at, false, clamped)
}

/// A key that acts on the whole note.
#[derive(Clone, Copy, Debug)]
pub(super) enum Whole {
    All,
    Start,
    End,
    SelectToStart,
    SelectToEnd,
}

/// When a key at the seat's edge must reach the next segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Test {
    /// Nothing selected, the caret at the edge (a move or a delete by one character or word).
    Caret,
    /// The selection's head at the edge (a Shift form, or a word move).
    Head,
}

/// What a character or word key at the seat's edge reaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reach {
    /// The next segment.
    Segment,
    /// Past blank runs to the next words (a word move or delete).
    Words,
    /// The line's start: the seat's item mark first (`NoteModel::widen_by_mark`), then the
    /// next segment (a delete to the line's start).
    Line,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Edge {
    toward: Toward,
    test: Test,
    reach: Reach,
}

/// What a key of the note does, as the DM's move (`NoteState::key`).
#[derive(Clone, Copy, Debug)]
pub(super) enum Key {
    Menu,
    Table(Option<Insert>),
    /// The text area acts on it, after the move ended a composition and took the view.
    Native,
    /// A character or word key: at the seat's edge the seat widens by the next segment first,
    /// and the text area acts on it. At the words' start of an item whose mark the seat does
    /// not show, it widens by the mark first (`NoteModel::widen`): the key acts on the mark as
    /// the plain editor's does, and the mark shows while the selection is in it.
    Edge(Edge),
    /// Home or Shift+Home: the line's start, an item's mark too, as in the plain editor: the
    /// seat takes the mark it does not show first (`NoteModel::widen_by_mark`).
    LineStart,
    /// Up or Down (Shift: the head moves): Splat's own (`NoteState::vertical`).
    Vertical(Toward, bool),
    /// Undo (`true`) or Redo: the model's.
    Step(bool),
    Whole(Whole),
    /// PageUp or PageDown: the column scrolls.
    Page(Toward),
    /// More carets than one: the note has one selection.
    Swallow,
    /// Ctrl+Enter: follow the link at the caret, resolved against the whole note; elsewhere
    /// nothing (no line is added).
    FollowLink,
    /// Enter, Ctrl+B or Ctrl+I: the rule's one edit (`NoteModel::markdown_key`); where no rule
    /// applies, Enter is the text area's line break.
    Markdown(MarkdownKey),
    Copy {
        cut: bool,
    },
    /// Ctrl+V: a URL over selected words makes them a link (`NoteModel::paste_link`), one Undo
    /// step; else the text area pastes. Ctrl+Shift+V (`plain`): the text goes in as typed.
    Paste {
        plain: bool,
    },
    /// Ctrl+Shift+[ (`true`): the section the caret is in folds under its heading;
    /// Ctrl+Shift+]: the heading at the caret opens (`folds`).
    Fold(bool),
    /// Tab, or Shift+Tab (`true`). In a list item, the list's: the item goes one level in or
    /// out (`MarkdownKey::Nest`), or nothing happens where it cannot. Elsewhere, and right after
    /// Escape, the keyboard moves on to the next control (or the one before).
    Tab(bool),
}

impl Key {
    /// The key while the input method holds marked text (`NoteState::dispatch`). A Markdown key
    /// that rewrites the words is taken and does nothing (`None`): the composition goes on, as
    /// in a plain text area. Enter is the text area's line break. Every other key acts as
    /// always (Tab too: it leaves the note, or nests a list item); `Note::dm` ends the
    /// composition first.
    const fn while_composing(self) -> Option<Self> {
        match self {
            Self::Markdown(MarkdownKey::Enter) => Some(Self::Native),
            Self::Markdown(_) => None,
            key => Some(key),
        }
    }
}

const fn edge(toward: Toward, test: Test, reach: Reach) -> Key {
    Key::Edge(Edge {
        toward,
        test,
        reach,
    })
}

/// Take action `A` before the text area, as the note's key `key`: only while the note's own
/// input has the keyboard (`owns_keys`); else it goes on to the control that has it (a typed
/// roll field, a link in a drawn block).
fn take<A: Action>(frame: Div, state: &Entity<NoteState>, key: Key) -> Div {
    let state = state.clone();
    frame.capture_action(move |_: &A, window, cx| {
        if !state.read(cx).owns_keys(window, cx)
            && !(matches!(key, Key::Menu)
                && state.read(cx).probe.context_link(None, window).is_some())
        {
            return;
        }
        // The link picker's keys first, while it is open (`links::key`).
        if links::key(&state, key, window, cx) {
            cx.stop_propagation();
            return;
        }
        if state.update(cx, |state, cx| state.input(Input::Key(key), window, cx)) {
            cx.stop_propagation();
        }
    })
}

/// Take Tab (`forward`) or Shift+Tab, action `A`, before the text area while the note's own
/// input has the keyboard: into the NPC card while it is open (`links::tab_in`).
fn tab_in<A: Action>(frame: Div, state: &Entity<NoteState>, forward: bool) -> Div {
    let state = state.clone();
    frame.capture_action(move |_: &A, window, cx| {
        if state.read(cx).owns_keys(window, cx) && links::tab_in(&state, forward, window, cx) {
            cx.stop_propagation();
        }
    })
}

/// What the drag carries and the pointer's position at its last move.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct HeldDrop {
    pub(super) what: Dropped,
    pub(super) at: gpui::Point<gpui::Pixels>,
}

/// What a drag held over a note carries: files from another program (images), or an entry
/// dragged from a list (its link).
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Dropped {
    Files(gpui::ExternalPaths),
    Entry(crate::gui::kit::drag::Entry),
}

pub(super) fn drop_held(
    state: &Entity<NoteState>,
    position: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    state.update(cx, |state, cx| {
        let Some(held) = state.held_drop.take() else {
            return;
        };
        state.dm(window, cx, |_, _, _| ());
        let Some((at, _)) = state.drop_target(position, cx) else {
            state.links_state.refused = Some("The note changed. Drop it again.".to_owned());
            cx.notify();
            return;
        };
        let place = state.note.read().drop_place(at);
        match held.what {
            Dropped::Files(paths) => {
                let images = paths
                    .paths()
                    .iter()
                    .map(|path| super::NewImage::File(path.clone()))
                    .collect();
                state.attach_at(place, images, window, cx);
            }
            Dropped::Entry(entry) => state.drop_entry(&entry, place, window, cx),
        }
    });
}

pub(super) fn link_open(state: &Entity<NoteState>, cx: &App) -> bool {
    state.read(cx).links_state.is_open()
}

/// The result lines of the notes the link picker made, with their Undo (`links`).
pub(super) fn made_lines(
    state: &Entity<NoteState>,
    id: &gpui::ElementId,
    cx: &App,
) -> Option<gpui::AnyElement> {
    links::made_lines(state, id, cx)
}

/// The link picker's layer, while it is open (`links`).
pub(super) fn link_layer(
    state: &Entity<NoteState>,
    id: &gpui::ElementId,
    short: bool,
    window: &mut Window,
    cx: &mut App,
) -> Option<gpui::AnyElement> {
    links::layer(state, id, short, window, cx)
}

/// The note's keys: every key the note handles, each to its move. Each goes through the DM's
/// move (`Note::dm`), so a composition ends and the model takes the view before any key acts.
pub(super) fn keys(frame: Div, state: &Entity<NoteState>) -> Div {
    use Reach::{Line, Segment, Words};
    use Test::{Caret, Head};
    use Toward::{End, Start};
    use gpui_base::actions as base;
    let toggle = state.clone();
    let frame = frame.capture_action(move |_: &super::ToggleNoteSource, window, cx| {
        // A heading fold belongs to its own editor too. If its control goes
        // away in Source, keep the keyboard with the same note.
        toggle.update(cx, |state, cx| {
            let typing = state.owns_keys(window, cx);
            if !typing && state.links_state.is_open() {
                return;
            }
            state.toggle_source(window, cx);
            if !typing {
                state.keyboard_to_note(window, cx);
            }
        });
        cx.stop_propagation();
    });
    let table = state.clone();
    let frame = frame.capture_key_down(move |event, window, cx| {
        let key = &event.keystroke;
        if super::super::key_table::find(
            super::KEYS,
            &key.key,
            key.modifiers,
            key.modifiers.secondary(cx),
        ) != Some(super::NoteKeyAct::Insert)
            || !table.read(cx).owns_keys(window, cx)
            || table.read(cx).note.read().active_cell().is_none()
        {
            return;
        }
        let Some(how) = table::insertion(&key.key) else {
            return;
        };
        if table.update(cx, |state, cx| {
            state.input(Input::Key(Key::Table(Some(how))), window, cx)
        }) {
            cx.stop_propagation();
        }
    });
    let frame = take::<super::TableMenu>(frame, state, Key::Menu);
    let frame = take::<library::MoveLeft>(frame, state, edge(Start, Caret, Segment));
    let frame = take::<library::MoveRight>(frame, state, edge(End, Caret, Segment));
    let frame = take::<base::SelectLeft>(frame, state, edge(Start, Head, Segment));
    let frame = take::<base::SelectRight>(frame, state, edge(End, Head, Segment));
    let frame = take::<library::Backspace>(frame, state, edge(Start, Caret, Segment));
    let frame = take::<library::Delete>(frame, state, edge(End, Caret, Segment));
    let frame = take::<library::DeleteToBeginningOfLine>(frame, state, edge(Start, Caret, Line));
    let frame = take::<library::DeleteToEndOfLine>(frame, state, edge(End, Caret, Segment));
    let frame = take::<library::MoveToPreviousWord>(frame, state, edge(Start, Head, Words));
    let frame = take::<library::MoveToNextWord>(frame, state, edge(End, Head, Words));
    let frame = take::<library::SelectToPreviousWordStart>(frame, state, edge(Start, Head, Words));
    let frame = take::<library::SelectToNextWordEnd>(frame, state, edge(End, Head, Words));
    let frame = take::<library::DeleteToPreviousWordStart>(frame, state, edge(Start, Caret, Words));
    let frame = take::<library::DeleteToNextWordEnd>(frame, state, edge(End, Caret, Words));
    let frame = take::<library::MoveUp>(frame, state, Key::Vertical(Start, false));
    let frame = take::<library::MoveDown>(frame, state, Key::Vertical(End, false));
    let frame = take::<base::SelectUp>(frame, state, Key::Vertical(Start, true));
    let frame = take::<base::SelectDown>(frame, state, Key::Vertical(End, true));
    let frame = take::<library::MoveHome>(frame, state, Key::LineStart);
    let frame = take::<library::MoveEnd>(frame, state, Key::Native);
    let frame = take::<library::MoveToStartOfLine>(frame, state, Key::LineStart);
    let frame = take::<library::MoveToEndOfLine>(frame, state, Key::Native);
    let frame = take::<library::SelectToStartOfLine>(frame, state, Key::LineStart);
    let frame = take::<library::SelectToEndOfLine>(frame, state, Key::Native);
    let frame = take::<library::Copy>(frame, state, Key::Copy { cut: false });
    let frame = take::<library::Cut>(frame, state, Key::Copy { cut: true });
    // Escape closes the link picker and leaves the words; else the text area's.
    let escapes = state.clone();
    let frame = frame.capture_action(move |_: &library::Escape, window, cx| {
        if !escapes.read(cx).owns_keys(window, cx) {
            return;
        }
        // Escape, then Tab, moves on (`Key::Tab`).
        if links::escape(&escapes, window, cx) {
            cx.stop_propagation();
        } else {
            escapes.update(cx, |state, cx| {
                if state.note.composing(window, cx) {
                    return;
                }
                state.dm(window, cx, |model, _, _| {
                    model.cancel_style();
                    if let Some(selection) = model.selection()
                        && !selection.range().is_empty()
                    {
                        let cell = model.active_cell();
                        model.set_selection(model.caret(selection.head.get()));
                        if cell.is_some() {
                            model.resume_cell();
                        }
                    }
                });
                state.escape_armed = true;
                cx.notify();
            });
        }
    });
    let frame = take::<library::Escape>(frame, state, Key::Native);
    // Ctrl+K links selected words or changes the link under the caret. While an input
    // method composes, the key is the composition's: nothing ends it.
    let selects = state.clone();
    let frame = frame.capture_action(move |_: &crate::gui::ToggleLookup, window, cx| {
        if !selects.read(cx).owns_keys(window, cx) {
            return;
        }
        if selects.update(cx, |state, cx| state.note.composing(window, cx))
            || selects.update(cx, |state, cx| {
                state.dm(window, cx, |_, _, _| ());
                state.links_selection(false, cx)
            })
        {
            cx.stop_propagation();
        }
    });
    let frame = take::<library::Paste>(frame, state, Key::Paste { plain: false });
    let frame = take::<PastePlain>(frame, state, Key::Paste { plain: true });
    // Tab and Shift+Tab go into the NPC card while it is open (`links::tab_in`); else they
    // are a list item's (`Key::Tab`); else on, out of the note.
    let frame = tab_in::<library::IndentInline>(frame, state, true);
    let frame = tab_in::<library::OutdentInline>(frame, state, false);
    let frame = take::<library::IndentInline>(frame, state, Key::Tab(false));
    let frame = take::<library::OutdentInline>(frame, state, Key::Tab(true));
    let frame = take::<library::Indent>(frame, state, Key::Markdown(MarkdownKey::Nest));
    let frame = take::<library::Outdent>(frame, state, Key::Markdown(MarkdownKey::Unnest));
    let frame = take::<library::Undo>(frame, state, Key::Step(true));
    let frame = take::<library::Redo>(frame, state, Key::Step(false));
    let frame = take::<library::SelectAll>(frame, state, Key::Whole(Whole::All));
    let frame = take::<library::MoveToStart>(frame, state, Key::Whole(Whole::Start));
    let frame = take::<library::MoveToEnd>(frame, state, Key::Whole(Whole::End));
    let frame = take::<library::SelectToStart>(frame, state, Key::Whole(Whole::SelectToStart));
    let frame = take::<library::SelectToEnd>(frame, state, Key::Whole(Whole::SelectToEnd));
    let frame = take::<library::MovePageUp>(frame, state, Key::Page(Start));
    let frame = take::<library::MovePageDown>(frame, state, Key::Page(End));
    let frame = take::<gpui_base::input::AddCursorAbove>(frame, state, Key::Swallow);
    let frame = take::<gpui_base::input::AddCursorBelow>(frame, state, Key::Swallow);
    let frame = take::<super::FoldSection>(frame, state, Key::Fold(true));
    let frame = take::<super::OpenSection>(frame, state, Key::Fold(false));
    let frame = take::<ToggleStrong>(frame, state, Key::Markdown(MarkdownKey::Strong));
    let frame = take::<ToggleEmphasis>(frame, state, Key::Markdown(MarkdownKey::Emphasis));
    // Enter: a list, a task list or a quote goes on (`markdown_keys`), else a new line natively;
    // Shift+Enter a new line natively; Ctrl+Enter follows the link at the caret, or does nothing.
    let state = state.clone();
    frame.capture_action(move |action: &library::Enter, window, cx| {
        if !state.read(cx).owns_keys(window, cx) {
            return;
        }
        let key = if action.secondary {
            Key::FollowLink
        } else if action.shift {
            Key::Native
        } else {
            Key::Markdown(MarkdownKey::Enter)
        };
        if links::key(&state, key, window, cx) {
            cx.stop_propagation();
            return;
        }
        if state.update(cx, |state, cx| state.input(Input::Key(key), window, cx)) {
            cx.stop_propagation();
        }
    })
}

impl NoteHandle {
    /// Keep this editor while a file, NPC or spelling result belongs to it.
    pub(crate) fn has_results(&self, window: &Window, cx: &App) -> bool {
        self.0.read(cx).links_state.has_results(cx)
            || crate::gui::kit::spelling::result(self.0.entity_id(), window, cx) != (None, None)
    }

    /// A note editor's state. `placeholder` shows in the text area while the note is empty.
    pub fn new(placeholder: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> Self {
        let placeholder = placeholder.into();
        Self(cx.new(|cx| NoteState::new(placeholder, NoteModel::new(""), window, cx)))
    }

    /// The state of an editor that shows the note's part (the Notes panel, a section tile):
    /// where `rule` finds it in the words, read again each time they change; wider while the
    /// caret is outside it (`NoteModel::window`, `NoteModel::window_end`). Every byte the editor
    /// takes and gives is still a byte of the whole note.
    pub fn part(
        placeholder: impl Into<SharedString>,
        rule: PartRule,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let placeholder = placeholder.into();
        Self(
            cx.new(|cx| {
                NoteState::new(placeholder, NoteModel::new("").with_part(rule), window, cx)
            }),
        )
    }

    /// The words shown and the selection, from one revision of the model, with the draft's
    /// revision they are a copy of.
    pub fn read(&self, cx: &App) -> NoteRead {
        self.0.read(cx).read()
    }

    pub(crate) fn search(&self, cx: &App) -> crate::gui::kit::FindHandle {
        self.0.read(cx).search.clone()
    }

    #[cfg(test)]
    pub(crate) fn folds(&self, cx: &App) -> splat_content_ui::note_editor::folds::FoldOwner {
        self.0.read(cx).fold_owner()
    }

    /// Use the same projection as the open block's Find marks. Its source selection
    /// distinguishes identical phrases, even in different parts of the same note.
    pub(in crate::gui::kit) fn find_selection(
        &self,
        cx: &App,
    ) -> Option<(gpui::EntityId, Range<usize>, String)> {
        let model = self.0.read(cx).note.read();
        let range = model.selection()?.range();
        let display = model.display()?;
        let words = display.text.get(display.selection.range())?;
        (words.len() <= 512 && !words.contains(['\r', '\n']) && !words.trim().is_empty())
            .then(|| (self.0.entity_id(), range, words.to_owned()))
    }

    pub(crate) fn story_title(
        &self,
        words: &str,
        task: crate::sessions::StoryTask,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        self.focus(window, cx);
        self.0.update(cx, |state, cx| {
            if state.note.composing(window, cx) {
                return false;
            }
            state.dm(window, cx, |_, _, _| ());
            state.story_title(words, task, cx)
        })
    }

    /// Change the link under a source byte supplied by the review list.
    pub(crate) fn change_link(&self, at: usize, window: &mut Window, cx: &mut App) -> bool {
        self.0
            .update(cx, |state, cx| state.change_link(at, window, cx))
    }

    /// Open the editor's link picker at the caret or over a one-line selection.
    pub fn pick_link(&self, window: &mut Window, cx: &mut App) -> bool {
        self.focus(window, cx);
        self.0.update(cx, |state, cx| {
            if state.note.composing(window, cx) {
                return false;
            }
            state.dm(window, cx, |_, _, _| ());
            state.links_selection(true, cx)
        })
    }

    /// Insert the note `key`'s link here: at the caret, over the words selected on one line
    /// (they are the words it shows), or at the end of a note at rest; as one step of its own,
    /// which one Ctrl+Z takes back. The one "insert this link at this place" for every caller
    /// (the link picker's rows write the same way). Why it wrote none, in the DM's words.
    pub fn insert_link(
        &self,
        key: &super::NoteKey,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<(), String> {
        self.0
            .update(cx, |state, cx| state.insert_link(key, window, cx))
    }

    /// The editor's window on the note, bytes of the whole note: from where it starts to its
    /// last byte (`NoteModel::window`).
    pub fn window(&self, cx: &App) -> Range<usize> {
        let window = self.0.read(cx).note.read().window();
        window.start().get()..window.end().get()
    }

    /// The caret, as a byte of the words shown (0 at rest).
    pub fn caret(&self, cx: &App) -> usize {
        self.read(cx).caret()
    }

    /// Keep the insertion point in sight when a new pane takes part of the editor's height.
    pub(crate) fn reveal_caret(&self, cx: &mut App) {
        self.0.update(cx, |state, cx| state.note.reveal_caret(cx));
    }

    /// Toggle Markdown in this view only.
    pub fn toggle_source(&self, window: &mut Window, cx: &mut App) {
        self.0
            .update(cx, |state, cx| state.toggle_source(window, cx));
    }

    pub fn is_source(&self, cx: &App) -> bool {
        self.0.read(cx).is_source()
    }

    /// Put the caret at byte `at` of the words shown (clipped), opening the note.
    pub fn set_caret(&self, at: usize, window: &mut Window, cx: &mut App) {
        self.select_with_direction(at..at, false, window, cx);
    }

    /// Show the target in its cell when jumping into a formatted table.
    pub(crate) fn jump_to(&self, at: usize, window: &mut Window, cx: &mut App) {
        self.0.update(cx, |state, cx| {
            state.note.program(window, cx, |model| model.jump_to(at));
            state.note.reveal_caret(cx);
            state.defer_flush(window, cx);
        });
    }

    /// Show a passage without selecting it. The highlight goes away as soon as
    /// the caret or words change, or after a short interval.
    pub(crate) fn show_passage(&self, bytes: Range<usize>, window: &mut Window, cx: &mut App) {
        self.jump_to(bytes.start, window, cx);
        self.mark_passage(bytes, window, cx);
        self.0.update(cx, |state, _| state.note.keep_at(px(0.)));
    }

    /// A heading link lets the Markdown reader place the heading. Its mark
    /// follows that row even when the insertion point is in the body below.
    pub(crate) fn mark_passage(&self, bytes: Range<usize>, window: &mut Window, cx: &mut App) {
        const MARK: std::time::Duration = std::time::Duration::from_secs(2);
        self.0.update(cx, |state, _| {
            state.note.revealed();
            state.passage = Some((
                InputTarget::of(state.note.read()),
                bytes,
                std::time::Instant::now() + MARK,
            ));
        });
        window
            .spawn(cx, async move |cx| {
                cx.background_executor().timer(MARK).await;
                let _ = cx.update(|window, _| window.refresh());
            })
            .detach();
    }

    /// Like Ctrl+End, stop inside the last cell if the window ends in a table.
    pub(crate) fn move_to_end(&self, window: &mut Window, cx: &mut App) {
        self.0.update(cx, |state, cx| {
            state
                .note
                .program(window, cx, |model| model.move_to_edge(Toward::End));
            state.defer_flush(window, cx);
        });
    }

    /// Show a line for the first insertion without editing the note.
    pub fn open_line(&self, line: FreshLine, window: &mut Window, cx: &mut App) {
        self.0.update(cx, |state, cx| {
            state
                .note
                .program(window, cx, |model| model.open_line(line));
            state.note.reveal_caret(cx);
            state.defer_flush(window, cx);
        });
    }

    /// Insert words typed elsewhere at the caret end of a selection. The caller
    /// takes the edit directly, only while the editor shows its current draft.
    pub fn at_caret(
        &self,
        revision: BodyRevision,
        words: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<history::Edit> {
        self.0.update(cx, |state, cx| {
            if state.read().revision? != revision {
                return None;
            }
            state.note.program(window, cx, |model| {
                let selection = model.selection()?;
                if !selection.range().is_empty() {
                    model.set_selection(model.caret(selection.head.get()));
                }
                Note::insert(model, words)
            })
        })
    }

    /// Select the bytes `range` of the words shown (clipped), opening the note.
    pub fn select(&self, range: Range<usize>, window: &mut Window, cx: &mut App) {
        self.select_with_direction(range, false, window, cx);
    }

    /// Select the bytes `range`, the caret at its start when `reversed`, opening the note.
    pub fn select_with_direction(
        &self,
        range: Range<usize>,
        reversed: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.0.update(cx, |state, cx| {
            state.note.program(window, cx, |model| {
                model.set_selection(model.select(range, reversed));
            });
            state.defer_flush(window, cx);
        });
    }

    /// Follow the draft's note now rather than at the next draw: the same catch-up the editor
    /// makes when it is drawn with it.
    pub fn follow(&self, now: &Snapshot, window: &mut Window, cx: &mut App) {
        self.0.update(cx, |state, cx| state.follow(now, window, cx));
    }

    /// Where the character at byte `at` of the note was last drawn in the text area, in window
    /// coordinates (its line's height, no width). `None` while it is not in the open seat.
    pub fn bounds_at(&self, at: usize, cx: &App) -> Option<gpui::Bounds<gpui::Pixels>> {
        let state = self.0.read(cx);
        let model = state.note.read();
        // A byte above the window or below it is drawn nowhere.
        if !model.window().holds(at) {
            return None;
        }
        let at = model.shown(model.seat()?.seat(model.byte(at))?);
        state.note.input().read(cx).range_to_bounds(&(at..at))
    }

    /// Where the caret was last drawn, in window coordinates.
    pub fn caret_bounds(&self, cx: &App) -> Option<gpui::Bounds<gpui::Pixels>> {
        self.bounds_at(self.caret(cx), cx)
    }

    /// Whether files from another program are held over the note now (tests).
    #[cfg(test)]
    pub(crate) fn holds_drop(&self, cx: &App) -> bool {
        self.0.read(cx).holds_drop()
    }

    /// The rows the open link picker lists, or `None` while it is closed or lists none
    /// (tests).
    #[cfg(test)]
    pub(crate) fn link_rows(&self, cx: &mut App) -> Option<usize> {
        let state = self.0.read(cx);
        if !state.links_open_now() {
            return None;
        }
        let list = state.links_rows()?;
        Some(list.count(cx))
    }

    /// Enter on the open picker's list as the frame on screen drew it, with no frame of the
    /// editor first (tests: a press on a row drawn before a change). The pick acts at the end of
    /// the event.
    #[cfg(test)]
    pub(crate) fn link_press_active(&self, window: &mut Window, cx: &mut App) {
        let Some(list) = self.0.read(cx).links_rows() else {
            return;
        };
        let enter = gpui::Keystroke::parse("enter").expect("a key");
        list.key(&enter, window, cx);
    }

    /// Whether the note is at rest: no caret was placed in it yet.
    pub fn at_rest(&self, cx: &App) -> bool {
        self.0.read(cx).note.read().selection().is_none()
    }

    /// The note's first Escape collapses this selection before its host leaves the text.
    pub(crate) fn has_selection(&self, cx: &App) -> bool {
        self.0
            .read(cx)
            .note
            .read()
            .selection()
            .is_some_and(|s| !s.range().is_empty())
    }

    /// Whether the note has the keyboard: its text area, or at rest its frame.
    pub fn focused(&self, window: &Window, cx: &App) -> bool {
        self.0.read(cx).owns_keys(window, cx)
    }

    /// Whether the input method holds a composition (marked text) in its text area: the
    /// composed letters reach the note only when it ends, through this editor, so a page keeps
    /// the editor drawn until then.
    pub fn composing(&self, window: &mut Window, cx: &mut App) -> bool {
        self.0
            .update(cx, |state, cx| state.note.composing(window, cx))
    }

    /// Give it the keyboard, opening at the first editable position when at rest.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.0.update(cx, |state, cx| {
            state.note.program(window, cx, |model| model.open());
            state.keyboard_to_note(window, cx);
            state.defer_flush(window, cx);
        });
    }

    /// The text area's own input handler, for a host that takes words for this note while the
    /// keyboard is on the host (the shell's page area beside the Notes panel): a key's character,
    /// a paste, and an input method's composition from its first marked text to its commit go
    /// through the same text area as when it holds the keyboard, so the note owns them. The host
    /// gives the note the keyboard (`focus`) before it writes.
    pub fn input_handler(&self, cx: &App) -> gpui::ElementInputHandler<TextareaState> {
        let input = self.0.read(cx).note.input().clone();
        let bounds = input.read(cx).input_bounds();
        gpui::ElementInputHandler::new(bounds, input)
    }

    /// Wait for the page to finish updating before the draft takes a paste.
    /// Never give a later selection either the rich paste or its plain text.
    pub(crate) fn paste_from_page(
        &self,
        mut item: Option<gpui::ClipboardItem>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let target = InputTarget::of(self.0.read(cx).note.read());
        let note = self.clone();
        window.defer(cx, move |window, cx| {
            use gpui::InputHandler as _;
            let current = note.0.update(cx, |state, cx| {
                state.dm(window, cx, |model, _, _| target.current(model))
            });
            if !current {
                return;
            }
            note.focus(window, cx);
            let took = note.0.update(cx, |state, cx| {
                let took = state.paste(&mut item, false, window, cx);
                state.flush(window, cx);
                took
            });
            if !took && let Some(words) = item.and_then(|item| item.text()) {
                let words = splat_content_ui::note_editor::normalise_line_endings(&words);
                note.input_handler(cx)
                    .replace_text_in_range(None, &words, window, cx);
            }
        });
    }

    /// Start or go on with an input method's composition at the caret (tests).
    #[cfg(test)]
    pub fn compose(&self, text: &str, window: &mut Window, cx: &mut App) {
        let input = self.0.read(cx).note.input().clone();
        input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, text, None, window, cx);
        });
    }

    /// Commit the composition as `text` (tests).
    #[cfg(test)]
    pub fn commit(&self, text: &str, window: &mut Window, cx: &mut App) {
        let input = self.0.read(cx).note.input().clone();
        input.update(cx, |input, cx| {
            input.replace_text_in_range(None, text, window, cx);
        });
    }

    /// The model, for tests.
    #[cfg(test)]
    pub(crate) fn model<R>(&self, cx: &App, read: impl FnOnce(&NoteModel) -> R) -> R {
        read(self.0.read(cx).note.read())
    }

    /// The caret as the text area drew it in the last frame, for tests (rule V).
    #[cfg(test)]
    pub(crate) fn drawn_caret(&self, cx: &App) -> Option<gpui::Bounds<Pixels>> {
        let state = self.0.read(cx);
        state.note.read().seat()?;
        let input = state.note.input().read(cx);
        input
            .prepaint_caret_geometry()
            .map(|caret| caret.cursor_bounds())
    }

    /// A drag across a table selects whole rows, even when its cells can be edited.
    #[cfg(test)]
    pub(crate) fn drawn_stops(&self, cx: &App) -> Vec<(usize, Pixels, Pixels, (usize, usize))> {
        self.stops_for(super::super::markdown::RowStops::Selection, cx)
    }

    /// Every caret stop of the drawn document in the last frame, for tests (rule V): a byte,
    /// the x of its caret, the top of its row, and the row's name (its block's source start and
    /// its line in the block: a row's identity across a re-seat, where its y can move). In the
    /// open block, from the text area (a byte on a soft wrap has two stops: the row's end and
    /// the next row's start); elsewhere, from the drawn document.
    #[cfg(test)]
    pub(super) fn stops_for(
        &self,
        kind: super::super::markdown::RowStops,
        cx: &App,
    ) -> Vec<(usize, Pixels, Pixels, (usize, usize))> {
        let state = self.0.read(cx);
        let model = state.note.read();
        let source = model.source();
        let segments = splat_content_ui::note_editor::segments(source);
        let block_of = |at: usize| {
            segments[segments
                .partition_point(|segment| segment.text.start <= at)
                .saturating_sub(1)]
            .text
            .start
        };
        let input = state.note.input().read(cx);
        let seat = model.seat();
        let text = model
            .display()
            .map(|view| view.text.to_owned())
            .unwrap_or_default();
        let map = input.display_map();
        let mut stops = Vec::new();
        // The open block's rows, from the text area.
        let seat_bytes = seat.map_or(0..0, |seat| seat.start().get()..seat.end().get() + 1);
        for at in seat_bytes.filter(|at| source.is_char_boundary(*at)) {
            let Some(seat) = seat else { break };
            let block = block_of(at);
            let local = model.shown(SeatByte::new(at - seat.start().get()));
            if let Some(map) = model.projection()
                && ![map.source(local, true), map.source(local, false)]
                    .contains(&(at - seat.start().get()))
            {
                continue;
            }
            let first = display_row(
                map,
                &text,
                model.shown(SeatByte::new(block.saturating_sub(seat.start().get()))),
            );
            if let Some(caret) = input.range_to_bounds(&(local..local)) {
                let row = display_row(map, &text, local) - first
                    + model.active_cell().map_or(0, |cell| cell.row);
                stops.push((at, caret.left(), caret.top(), (block, row)));
            }
            // A soft wrap: the row before ends here too.
            if local > 0 && !text[..local].ends_with('\n') {
                let before = text[..local].chars().next_back().map_or(0, char::len_utf8);
                let row = display_row(map, &text, local - before);
                if display_row(map, &text, local) != row
                    && let Some(letter) = input.range_to_bounds(&(local - before..local))
                {
                    stops.push((at, letter.right(), letter.top(), (block, row - first)));
                }
            }
        }
        // The drawn rows outside the open block, from the probe: a row's block is its first
        // stop's, and its line in the block is how many rows of the block are above it.
        let in_seat =
            |at: usize| seat.is_some_and(|seat| seat.start().get() <= at && at <= seat.end().get());
        let drawn: Vec<_> = state
            .probe
            .rows(kind)
            .into_iter()
            .filter_map(|row| {
                let stops: Vec<_> = row
                    .stops
                    .into_iter()
                    .filter(|(at, _)| model.byte(*at).get() == *at && !in_seat(*at))
                    .collect();
                let first = stops.iter().map(|stop| stop.0).min()?;
                Some((block_of(first), row.top, stops))
            })
            .collect();
        for (block, top, row) in &drawn {
            let mut above: Vec<f32> = drawn
                .iter()
                .filter(|other| other.0 == *block && other.1 < *top - px(0.5))
                .map(|other| f32::from(other.1))
                .collect();
            above.sort_by(f32::total_cmp);
            above.dedup_by(|a, b| (*a - *b).abs() < 0.5);
            for (at, x) in row {
                stops.push((*at, *x, *top, (*block, above.len())));
            }
        }
        stops
    }

    /// Where the caret at byte `at` of a drawn block is drawn, for tests.
    #[cfg(test)]
    pub(crate) fn drawn_point(&self, at: usize, cx: &App) -> Option<Point<Pixels>> {
        self.0.read(cx).probe.point(at)
    }

    /// Every caret place of the drawn words in the last layout, row by row (top, bottom, and
    /// each place's source bytes on its two sides and its x), for tests.
    #[cfg(test)]
    #[allow(clippy::type_complexity)]
    pub(crate) fn drawn_carets(
        &self,
        cx: &App,
    ) -> Vec<(Pixels, Pixels, Vec<(usize, usize, Pixels)>, bool)> {
        self.0.read(cx).probe.carets()
    }

    /// The drawn document's rows in the last layout, for tests.
    #[cfg(test)]
    pub(crate) fn drawn_rows(&self, cx: &App) -> Vec<DrawnRow> {
        self.0
            .read(cx)
            .probe
            .rows(super::super::markdown::RowStops::Selection)
    }

    /// The list items' drawn marks in the last layout, each with its line's start, for tests.
    #[cfg(test)]
    pub(crate) fn drawn_marks(&self, cx: &App) -> Vec<(gpui::Bounds<Pixels>, usize)> {
        self.0.read(cx).probe.marks()
    }

    /// The boxes the Reader paints to show `range` of `words` selected, from the last layout
    /// (`SourceProbe::tint`), for tests.
    #[cfg(test)]
    pub(crate) fn tint(
        &self,
        words: &str,
        range: Range<usize>,
        window: &Window,
        cx: &App,
    ) -> Vec<gpui::Bounds<Pixels>> {
        self.0.read(cx).probe.tint(words, range, window)
    }

    /// The frame's own focus handle, for tests.
    #[cfg(test)]
    pub(crate) fn frame_focus(&self, cx: &App) -> FocusHandle {
        self.0.read(cx).focus.clone()
    }

    /// The column's scroll handle, for tests.
    #[cfg(test)]
    pub(crate) fn scroll(&self, cx: &App) -> ScrollHandle {
        self.0.read(cx).scroll.clone()
    }

    /// Where each section heading of the open block ends, for tests.
    #[cfg(test)]
    pub(crate) fn rules(&self, cx: &App) -> Vec<usize> {
        self.0.read(cx).note.rules().as_ref().clone()
    }

    /// The text the open block's styles were made from, for tests.
    #[cfg(test)]
    pub(crate) fn styled(&self, cx: &App) -> String {
        self.0.read(cx).note.styled().to_owned()
    }

    /// The text area, for tests.
    #[cfg(test)]
    pub(crate) fn input(&self, cx: &App) -> Entity<TextareaState> {
        self.0.read(cx).note.input().clone()
    }
}
