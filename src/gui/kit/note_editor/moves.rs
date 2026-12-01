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
use super::super::markdown::{DrawnRow, SourceProbe};
use super::super::markdown_source::{ToggleEmphasis, ToggleStrong};
use super::{NoteHandle, NoteRead, OnEdit, OnMove, OnStep};
use crate::gui::theme::{Type, colors};
use gpui::{
    Action, App, AppContext as _, Context, Div, Entity, EntityInputHandler as _, FocusHandle,
    Focusable as _, InteractiveElement, Pixels, Point, ScrollHandle, SharedString, Subscription,
    Window, point, prelude::*, px,
};
use gpui_component::input::{self as library, InputEvent, TextareaState};
use note::Note;
use splat_content_ui::note_editor::history::{self, BodyRevision, Snapshot};
use splat_content_ui::note_editor::markdown_keys::MarkdownKey;
use splat_content_ui::note_editor::{
    BlockKind, Follow, NoteByte, NoteModel, PartRule, Seat, SeatByte, Selection, Stamped, Toward,
    floor_boundary, slice,
};
use std::ops::Range;

#[path = "note_owner.rs"]
mod note;
#[cfg(test)]
pub(crate) use note::SET_VALUES;

/// The mouse on the note: the one state of every press and drag (`NoteState::pointer` is its
/// one function of moves, and it names every pair of state and step). The editor owns every
/// drag: a left press in the open block is the editor's, and it prevents the default, so the text
/// area's own press returns at once (gpui-base's `on_mouse_down`), and its own drag starts only
/// from that press. A press records its byte, so a second and third press act on the pressed
/// character even though opening the block moved the layout under the pointer. Each byte is
/// stamped with the words it is of: a load or an edit makes it of no words, and that ends the
/// drag.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pointer {
    Idle,
    /// The button is held after a press at byte `at`, made at `origin`, and the pointer is still
    /// within `CLICK_SLOP` of it. A move past it starts a drag from `anchor` (`press_anchor`).
    /// It owns the selection only while it is `owned`, the one the press left.
    Pressed {
        anchor: Stamped<NoteByte>,
        at: Stamped<NoteByte>,
        origin: Point<Pixels>,
        owned: Option<Selection>,
    },
    /// A left press came while the frame on screen did not show the model as it is (`Answer::
    /// NotYet`): it is made at the next paint, at `origin`; `pointer` is where the pointer went
    /// since, and `up` whether the button came up. `release`: a drag's release that was still
    /// settling when the press came (`Settling`); the next paints work it out first, so the press
    /// acts on the frame that shows that drag's selection.
    Waiting {
        press: Press,
        origin: Point<Pixels>,
        shift: bool,
        clicks: usize,
        pointer: Point<Pixels>,
        up: bool,
        release: Option<Release>,
    },
    /// The button is held and the pointer moved past the slop: the selection runs from `anchor`
    /// to the byte under the pointer in the frame on screen (`byte_at`), never kept. `pointer` is
    /// where the pointer last was; `resolved` the frame the head was worked out on (`None`: not
    /// yet): a paint that shows another frame works it out again at `pointer`, also when the
    /// drag's own selection opened or closed blocks there (`rounds` times at most, `ROUNDS`). So
    /// the head is the byte under the pointer on a frame that shows that head's selection,
    /// however many frames came between the moves. The drag owns the selection only while it is
    /// `owned`, the one it set. While the pointer is past the column's top or bottom, each paint
    /// scrolls the column toward it and asks for the next frame; `frame` is when the last such
    /// paint was.
    Dragging {
        anchor: Stamped<NoteByte>,
        pointer: Point<Pixels>,
        resolved: Option<Stamped<Shown>>,
        owned: Option<Selection>,
        frame: Option<std::time::Instant>,
        rounds: u8,
    },
    /// The button came up at `pointer`: the next paints work the head out there again, by the
    /// rule of `Dragging`, then the drag is over. A release waits for at least one paint after
    /// it, as a paint can move the document under the pointer (a narrower column) though no
    /// paint came between the last move and the release.
    Settling {
        anchor: Stamped<NoteByte>,
        pointer: Point<Pixels>,
        owned: Option<Selection>,
        rounds: u8,
    },
    /// The button is up after a press: a second press near `origin` acts on `at`, while the
    /// frame on screen is still `shown` (no scroll, load or edit since). A key, an edit or a move
    /// past `CLICK_SLOP` ends it.
    Released {
        at: Stamped<NoteByte>,
        origin: Point<Pixels>,
        shown: Stamped<Shown>,
    },
}

/// A drag's release still to be worked out (`Pointer::Settling`), kept by a press that waits
/// (`Pointer::Waiting`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Release {
    anchor: Stamped<NoteByte>,
    pointer: Point<Pixels>,
    owned: Option<Selection>,
    rounds: u8,
}

/// What one paint of the editor showed (`NoteState::painted_frame`), with the words' revision
/// as its stamp: the open block, the window, the column's scroll and where the document was
/// (`Place`). The drawn rows and the text area's rows answer a point only while the model and the
/// column are these (`Answer`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shown {
    seat: Option<Seat>,
    window: NoteByte,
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

/// The editor's answer for a point: the byte there; nothing there (the frame on screen is the
/// model's, and it has no row to read); or not yet (the frame on screen is not of the model as
/// it is: the next paint is).
#[derive(Clone, Copy, Debug)]
enum Answer {
    At(Stamped<NoteByte>),
    Nothing,
    NotYet,
}

/// One move of the pointer's state (`NoteState::pointer`).
#[derive(Clone, Copy)]
enum Step<'a> {
    /// A left press.
    Down(Press, &'a gpui::MouseDownEvent),
    /// The pointer moved; `held`: with the left button down.
    Moved(Point<Pixels>, bool),
    /// The left button came up here, anywhere in the window.
    Up(Point<Pixels>),
    /// The editor was painted at this time (inside the paint: no move of the model).
    Painted(std::time::Instant),
    /// After a paint that showed another frame than the pointer's state was worked out on: work
    /// it out again (a drag's head, a release's, a press that waited).
    Resolve,
    /// A key went down.
    Key,
    /// The words were taken whole (a load).
    Load,
    /// The text area lost the keyboard (the editor was hidden, or another control took it).
    Blur,
    /// The window stopped being the active one: the release will not come here.
    Cancel,
}

/// How far the pointer may move and still be at the place of the press before: a press, not a
/// drag (as GPUI's own drag threshold, a few pixels).
const CLICK_SLOP: Pixels = px(3.0);

/// How many times a drag's head is worked out again at one pointer because its own selection
/// opened or closed blocks under it (`Pointer::Dragging`): it settles in one or two; a head that
/// would open and close blocks without end stops here.
const ROUNDS: u8 = 4;

#[cfg(test)]
thread_local! {
    /// How many times the editor worked out the byte at a point (`NoteState::pointed`): a
    /// frame with the button held and the pointer at rest works out none.
    pub(crate) static POINTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many times `ROUNDS` stopped a head that was still changing: its own selection had
    /// opened or closed blocks under the pointer again. A walk asserts none, so a layout that
    /// does not settle is seen, not hidden by the cap.
    pub(crate) static CAPPED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many times a drag past the column's edge asked for the next frame (`drag_frame`).
    pub(crate) static FRAMES_ASKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Counts a head that `ROUNDS` stopped while it was still changing (`CAPPED`).
fn capped() {
    #[cfg(test)]
    CAPPED.with(|count| count.set(count.get() + 1));
}

/// The time the text area's own drag takes for one step of `AutoScroll::compute_delta`; a frame
/// scrolls by that speed times the time since the frame before, at most `LONGEST_FRAME`.
const SCROLL_STEP: std::time::Duration = std::time::Duration::from_millis(16);
const LONGEST_FRAME: std::time::Duration = std::time::Duration::from_millis(50);

fn near(a: Point<Pixels>, b: Point<Pixels>) -> bool {
    (a.x - b.x).abs().max((a.y - b.y).abs()) <= CLICK_SLOP
}

/// The word of `text` that holds byte `at` (its Unicode word bounds). At a word's end, before
/// a space, that word.
fn word_at(text: &str, at: usize) -> Range<usize> {
    use unicode_segmentation::UnicodeSegmentation as _;
    let words: Vec<Range<usize>> = text
        .split_word_bound_indices()
        .map(|(start, word)| start..start + word.len())
        .collect();
    let blank = |range: &Range<usize>| text[range.clone()].trim().is_empty();
    let here = words.iter().find(|range| range.contains(&at));
    let before = words.iter().find(|range| range.end == at && !blank(range));
    match (here, before) {
        (Some(here), Some(before)) if blank(here) => before.clone(),
        (Some(here), _) => here.clone(),
        (None, Some(before)) => before.clone(),
        (None, None) => at..at,
    }
}

/// The source line of `text` that holds byte `at`, without its line break.
fn line_at(text: &str, at: usize) -> Range<usize> {
    let at = floor_boundary(text, at);
    let start = text[..at].rfind('\n').map_or(0, |newline| newline + 1);
    let end = text[at..]
        .find('\n')
        .map_or(text.len(), |newline| at + newline);
    start..end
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
    window: NoteByte,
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

pub(super) enum Input<'a> {
    /// A key of the note's key table.
    Key(Key),
    /// Any key down: it ends the record a second press acts on.
    KeyDown,
    /// A left press on a drawn block (`Press::At` on its words, `Press::Control` on a
    /// control), or below the last block or on an empty note (`Press::End`).
    Press(Press, &'a gpui::MouseDownEvent),
    /// A press inside the open block, any button, before the text area sees it.
    PressInArea(&'a gpui::MouseDownEvent),
    /// A drawn task box whose `[` is at this source byte was pressed and released (or Enter or
    /// Space on it); `true`: it was drawn done.
    Task(usize, bool),
    /// The pointer moved anywhere in the window; `true`: with the left button held.
    PointerMoved(Point<Pixels>, bool),
    /// The left button came up here, anywhere in the window.
    PointerUp(Point<Pixels>),
    /// After a paint that showed another frame than the pointer's state was worked out on.
    Resolve,
    /// The window stopped being the active one.
    Cancel,
    /// The text area changed (an edit, a caret move, its notify).
    TextArea,
    /// The text area lost the keyboard.
    Blur,
    /// The frame took the keyboard (Tab reached a note at rest).
    Focus,
}

/// What a frame draws, taken from the state once per frame (`NoteState::frame`).
pub(super) struct Frame {
    pub input: Entity<TextareaState>,
    pub focused: bool,
    pub ty: Type,
    /// The bytes of the note the hole in the drawn blocks takes.
    pub hole: Option<Range<usize>>,
    /// The whole note's words, and the window's start: the Reader draws from there on.
    pub words: SharedString,
    pub start: usize,
    pub rules: std::rc::Rc<Vec<usize>>,
    pub press: Entity<LinkPress>,
    pub scroll: ScrollHandle,
    pub focus: FocusHandle,
    pub probe: SourceProbe,
    pub reveal: bool,
}

/// What one note's editor keeps: the model and its text area (`Note`, the only way to them),
/// and the state of the column around them.
pub struct NoteState {
    note: Note,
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
    /// The mouse on the note: a held press, or the record a second press acts on.
    pointer: Pointer,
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
    _subscriptions: Vec<Subscription>,
}

impl NoteState {
    pub(super) fn new(
        placeholder: SharedString,
        part: Option<PartRule>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, usize::MAX));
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
            // A caret move changes no words and sends no event: the text area's notify says so.
            cx.observe_in(&input, window, |this: &mut Self, _, window, cx| {
                this.input(Input::TextArea, window, cx);
            }),
            // Tab reached the note: open it and give the keyboard to the text area.
            cx.on_focus(&focus, window, |this: &mut Self, window, cx| {
                this.input(Input::Focus, window, cx);
            }),
            // Another window took the mouse and the keyboard: a press or drag here ends.
            cx.observe_window_activation(window, |this: &mut Self, window, cx| {
                if !window.is_window_active() {
                    this.input(Input::Cancel, window, cx);
                }
            }),
        ];
        Self {
            note: Note::new(input, placeholder, part),
            focus,
            press: cx.new(|_| LinkPress::default()),
            cache: None,
            on_edit: None,
            on_step: None,
            asked: None,
            flush_waits: false,
            pointer: Pointer::Idle,
            goal: None,
            inputs: 0,
            links: Links::default(),
            painted: None,
            shown: None,
            place: Place::default(),
            probe: SourceProbe::default(),
            scroll: ScrollHandle::new(),
            managed: None,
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
                | Input::TextArea
        ) {
            self.inputs += 1;
        }
        let took = self.dispatch(input, window, cx);
        // The window's input: the caller is free, so the edits go to the draft now.
        self.flush(window, cx);
        took
    }

    fn dispatch(&mut self, input: Input<'_>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match input {
            Input::Key(key) => {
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
            Input::Press(press, event) => self.pointer(Step::Down(press, event), window, cx),
            Input::PressInArea(event) => {
                if event.button == gpui::MouseButton::Left {
                    self.pointer(Step::Down(Press::At, event), window, cx)
                } else {
                    // The text area's own menu: after the DM's move ended a composition and
                    // took its words.
                    self.note.dm(window, cx, |_, _, _| ());
                    false
                }
            }
            Input::Task(at, done) => {
                if let Some(at) = self.drawn(at) {
                    self.task(at, done, window, cx);
                }
                true
            }
            Input::PointerMoved(position, held) => {
                self.pointer(Step::Moved(position, held), window, cx)
            }
            Input::PointerUp(position) => self.pointer(Step::Up(position), window, cx),
            Input::Resolve => self.pointer(Step::Resolve, window, cx),
            Input::Cancel => self.pointer(Step::Cancel, window, cx),
            Input::TextArea => {
                self.note.take(window, cx);
                false
            }
            Input::Blur => {
                // The keyboard went elsewhere (Tab, a press on another control): a composition
                // ends where it is, in the note's words.
                self.note.dm(window, cx, |_, _, _| ());
                self.press.update(cx, LinkPress::drop);
                self.pointer(Step::Blur, window, cx);
                false
            }
            Input::Focus => {
                self.open_with_keyboard(window, cx);
                false
            }
        }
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
        } = given;
        self.on_edit = on_edit;
        self.on_step = on_step;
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
        // The drawn blocks this frame lays out are those of these words, this seat, this
        // selection and this window.
        let model = self.note.read();
        self.painted = Some(model.stamp(Painted::of(model)));
        // The bytes the hole in the drawn blocks takes: the seat's, and the empty line after its
        // last line ending, which the text area shows as its last row (an empty blank run at the
        // seat's end).
        let hole = model.seat().map(|seat| {
            let range = seat.range();
            if !range.is_empty() && model.source()[..range.end].ends_with('\n') {
                range.start..range.end + 1
            } else {
                range
            }
        });
        let start = model.window().get();
        Frame {
            input: self.note.input().clone(),
            focused: self.owns_keys(window, cx),
            ty: self.seat_type(),
            hole,
            words: self.note.words(),
            start,
            rules: self.note.rules(),
            press: self.press.clone(),
            scroll: self.scroll.clone(),
            focus: self.focus.clone(),
            probe: self.probe.clone(),
            reveal: self.note.reveal(),
        }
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
    /// its place now (never dropped). Then the model follows the draft's note (an own write after
    /// an edit, a carried edit's caret). Only from the window's input or the end of an event: never
    /// while the caller is calling the editor.
    pub(super) fn flush(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.flush_waits = false;
        if !self.note.has_edits() {
            return;
        }
        let edits = self.note.take_edits();
        let (Some(cache), Some(on_edit)) = (self.cache, self.on_edit.clone()) else {
            // No draft, or no snapshot yet: nothing owns these words.
            self.cache = None;
            return;
        };
        // Each edit goes at the revision the draft last gave; none is dropped. After a carried
        // edit (the model's words are of no revision any more), the model follows the draft from
        // the revision that edit was applied on: the words come whole from the snapshot, and the
        // carried write states the caret it left.
        let (mut base, mut follow_from, mut now) = (cache, None, None);
        for edit in edits {
            let Some(answer) = on_edit(edit, base, window, cx) else {
                self.cache = None;
                return;
            };
            if let Some(applied) = answer.applied {
                if applied.carried && follow_from.is_none() {
                    follow_from = Some(applied.from);
                }
                base = applied.revision;
            }
            now = Some(answer.now);
        }
        self.cache = Some(follow_from.unwrap_or(base));
        if let Some(now) = now {
            self.follow(&now, window, cx);
        }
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
        let asked = self.asked.take();
        let path = self
            .cache
            .and_then(|cache| history::path(now, cache, asked));
        // Words taken whole (a load, or a view too far behind) while the input method holds
        // marked text would move the composition off the words it was made in: wait. Its commit
        // is the DM's edit, which the draft carries to the words now (never dropped), and the
        // view follows then (`flush`).
        if path.is_none() && self.cache.is_some() && self.note.composing(window, cx) {
            return;
        }
        let taken_whole = path.is_none();
        self.note.program(window, cx, |model| match &path {
            Some(changes) => model.follow(&now.words, Follow::Changes(changes)),
            None => model.follow(&now.words, Follow::Whole),
        });
        self.cache = Some(to);
        // The frame on screen is of the words before (`painted`): drawn again, a press on it
        // reads these (a load of the same words changes the revision and nothing on screen).
        cx.notify();
        if taken_whole {
            self.pointer(Step::Load, window, cx);
        }
        self.press.update(cx, LinkPress::drop);
    }

    /// The whole note and where the open block's words start in it (a link resolves against
    /// it).
    pub(super) fn whole_text(&self) -> (String, usize) {
        let model = self.note.read();
        let start = model.seat().map_or(0, |seat| seat.start().get());
        (model.source().to_owned(), start)
    }

    /// After a paint: the caret's line comes into view. No move of the model happens here
    /// (`note::painting`). True when the column scrolled.
    pub(super) fn after_paint(&mut self, cx: &mut Context<Self>) -> bool {
        note::painting(|| {
            let moved = self.bring_caret_into_view(Type::Prose.line(), cx);
            self.note.revealed();
            moved
        })
    }

    /// Byte `at` the drawn blocks gave, of the words they were laid out for (`painted`).
    fn drawn(&self, at: usize) -> Option<Stamped<NoteByte>> {
        let painted = self.painted.as_ref()?;
        Some(self.note.read().drawn(painted, at))
    }

    /// The frame the editor would show now: the model's open block and window, and the
    /// column's scroll, stamped with the words; the document where the last paint put it (only a
    /// paint moves it).
    fn showing(&self) -> Stamped<Shown> {
        let model = self.note.read();
        model.stamp(Shown {
            seat: model.seat(),
            window: model.window(),
            offset: self.scroll.offset(),
            place: self.place,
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
        let model = self.note.read();
        let input = self.note.input().read(cx);
        match byte_at(model, &self.probe, input, (position, self.scroll.bounds())) {
            Some(at) => Answer::At(model.stamp(at)),
            None => Answer::Nothing,
        }
    }

    /// Open at byte 0 when at rest, and give the text area the keyboard.
    fn open_with_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.note.dm(window, cx, |model, _, _| model.open());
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
        use Pointer::{Dragging, Idle, Pressed, Released, Settling, Waiting};
        // A press or a drag owns the selection only while it is the one it set: when a key, the
        // app or an edit set another, it is over, and nothing more changes.
        let selection = self.note.read().selection();
        let was = match self.pointer {
            Pressed { owned, .. } | Dragging { owned, .. } | Settling { owned, .. }
                if owned != selection =>
            {
                Idle
            }
            was => was,
        };
        let (next, took) = match (was, step) {
            // The open block took this press in its capture phase; the drawn document then hears
            // it as a press on its hole (a control). The left button cannot go down twice while
            // it is held: the same press.
            (
                Pressed { origin, .. } | Waiting { origin, .. },
                Step::Down(Press::Control, event),
            ) if origin == event.position => (was, false),
            (
                Idle
                | Pressed { .. }
                | Waiting { .. }
                | Dragging { .. }
                | Settling { .. }
                | Released { .. },
                Step::Down(press, event),
            ) => {
                let next = self.press(press, was, event, window, cx);
                (next, !matches!(press, Press::Control))
            }
            (Idle, Step::Moved(..) | Step::Up(_)) => (Idle, false),
            (Pressed { origin, .. }, Step::Moved(position, true)) if near(origin, position) => {
                (was, false)
            }
            (Pressed { anchor, .. }, Step::Moved(position, true)) => {
                let next = self.drag_to(anchor, position, (None, 0), window, cx);
                // A drag from a control takes the keyboard to the note, as a press on words does.
                self.keyboard_to_note(window, cx);
                (next, false)
            }
            // The release (a move with the button up: one the window did not show here).
            (Pressed { at, origin, .. }, Step::Up(_) | Step::Moved(_, false)) => (
                Released {
                    at,
                    origin,
                    shown: self.showing(),
                },
                false,
            ),
            (
                Waiting {
                    press,
                    origin,
                    shift,
                    clicks,
                    up,
                    release,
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
                    up: up || !held,
                    release,
                },
                false,
            ),
            (
                Waiting {
                    press,
                    origin,
                    shift,
                    clicks,
                    release,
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
                    up: true,
                    release,
                },
                false,
            ),
            (Dragging { anchor, frame, .. }, Step::Moved(position, true)) => (
                self.drag_to(anchor, position, (frame, 0), window, cx),
                false,
            ),
            // The head is the byte under the release; on a frame not yet drawn, or one its own
            // selection changes, the next paints work it out (`settle`).
            (
                Dragging {
                    anchor,
                    pointer,
                    frame,
                    rounds,
                    ..
                },
                Step::Up(position),
            ) => {
                let rounds = if position == pointer { rounds } else { 0 };
                let next = self.drag_to(anchor, position, (frame, rounds), window, cx);
                (self.settle(next, false, cx), true)
            }
            (Dragging { .. }, Step::Moved(_, false)) => (Idle, false),
            (Settling { .. }, Step::Moved(..) | Step::Up(_)) => (was, false),
            (Released { origin, .. }, Step::Moved(position, _)) if !near(origin, position) => {
                (Idle, false)
            }
            (Released { .. }, Step::Moved(..) | Step::Up(_)) => (was, false),
            (
                Dragging {
                    anchor,
                    pointer,
                    resolved,
                    owned,
                    frame,
                    rounds,
                },
                Step::Painted(now),
            ) => (
                self.drag_frame(
                    anchor,
                    pointer,
                    (resolved, owned, rounds),
                    frame,
                    now,
                    window,
                    cx,
                ),
                false,
            ),
            // A release or a press that waited for this paint: worked out right after it.
            (Settling { .. } | Waiting { .. }, Step::Painted(_)) => {
                let state = cx.entity();
                window.defer(cx, move |window, cx| {
                    state.update(cx, |state, cx| state.input(Input::Resolve, window, cx));
                });
                (was, false)
            }
            (Idle | Pressed { .. } | Released { .. }, Step::Painted(_)) => (was, false),
            (
                Dragging {
                    anchor,
                    pointer,
                    frame,
                    rounds,
                    ..
                },
                Step::Resolve,
            ) => (
                self.drag_to(anchor, pointer, (frame, rounds), window, cx),
                false,
            ),
            (
                Settling {
                    anchor,
                    pointer,
                    rounds,
                    ..
                },
                Step::Resolve,
            ) => {
                let next = self.drag_to(anchor, pointer, (None, rounds), window, cx);
                (self.settle(next, true, cx), false)
            }
            // A drag's release that the press found still settling is worked out first (while the
            // selection is still the one it set), then the press after the paint that shows it.
            (
                Waiting {
                    press,
                    origin,
                    shift,
                    clicks,
                    pointer,
                    up,
                    release: Some(release),
                },
                Step::Resolve,
            ) => {
                let release = if release.owned == selection {
                    let next = self.drag_to(
                        release.anchor,
                        release.pointer,
                        (None, release.rounds),
                        window,
                        cx,
                    );
                    match self.settle(next, true, cx) {
                        Settling {
                            anchor,
                            pointer,
                            owned,
                            rounds,
                        } => Some(Release {
                            anchor,
                            pointer,
                            owned,
                            rounds,
                        }),
                        Idle
                        | Pressed { .. }
                        | Waiting { .. }
                        | Dragging { .. }
                        | Released { .. } => None,
                    }
                } else {
                    None
                };
                cx.notify();
                (
                    Waiting {
                        press,
                        origin,
                        shift,
                        clicks,
                        pointer,
                        up,
                        release,
                    },
                    false,
                )
            }
            (
                Waiting {
                    press,
                    origin,
                    shift,
                    clicks,
                    pointer,
                    up,
                    release: None,
                },
                Step::Resolve,
            ) => (
                self.waited(press, (origin, shift, clicks), (pointer, up), window, cx),
                false,
            ),
            (Idle | Pressed { .. } | Released { .. }, Step::Resolve) => (was, false),
            // A key ends a press (on words or on a control, as the Reader lets go of a held
            // control) and the record a second press reads.
            (Pressed { .. } | Released { .. }, Step::Key) => (Idle, false),
            // A key during a drag: a selection it sets ends it (above).
            (Idle | Waiting { .. } | Dragging { .. } | Settling { .. }, Step::Key) => (was, false),
            (
                Idle
                | Pressed { .. }
                | Waiting { .. }
                | Dragging { .. }
                | Settling { .. }
                | Released { .. },
                Step::Load | Step::Cancel,
            ) => {
                // The press ends without its release: a control held under it lets go too, so
                // a release the window still gets does not act on it.
                self.probe.let_go(cx);
                (Idle, false)
            }
            // The keyboard left the note during a drag: the editor was hidden, or another
            // control took it; the release will not come here, and a control the drag started
            // on lets go. A press on a control takes the keyboard for itself: that press goes on.
            (Dragging { .. } | Settling { .. }, Step::Blur) => {
                self.probe.let_go(cx);
                (Idle, false)
            }
            // A drag's release that a waiting press kept ends as the drag would.
            (
                Waiting {
                    release: Some(_), ..
                },
                Step::Blur,
            ) => (
                match was {
                    Waiting {
                        press,
                        origin,
                        shift,
                        clicks,
                        pointer,
                        up,
                        ..
                    } => Waiting {
                        press,
                        origin,
                        shift,
                        clicks,
                        pointer,
                        up,
                        release: None,
                    },
                    other => other,
                },
                false,
            ),
            (Idle | Pressed { .. } | Waiting { .. } | Released { .. }, Step::Blur) => (was, false),
        };
        self.pointer = next;
        took
    }

    /// The press's anchor and byte, for every press (`press_anchor`), then what the press does:
    /// on a control, nothing more (the control acts at the release); on words or below the last
    /// block, the caret, the Shift selection, or a second or third press's word or line. The text
    /// area takes the keyboard. On a frame that does not show the model as it is, the press waits
    /// for the next paint (`Pointer::Waiting`).
    fn press(
        &mut self,
        press: Press,
        was: Pointer,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Pointer {
        let origin = event.position;
        let answer = match press {
            Press::End => {
                let model = self.note.read();
                Answer::At(model.stamp(model.byte(model.source().len())))
            }
            Press::At | Press::Control => self.pointed(origin, cx),
        };
        let pressed = match answer {
            Answer::At(pressed) => pressed,
            Answer::Nothing => return Pointer::Idle,
            Answer::NotYet => {
                // A drag's release still settling is kept, and worked out first.
                let release = match was {
                    Pointer::Settling {
                        anchor,
                        pointer,
                        owned,
                        rounds,
                    } => Some(Release {
                        anchor,
                        pointer,
                        owned,
                        rounds,
                    }),
                    Pointer::Waiting { release, .. } => release,
                    Pointer::Idle
                    | Pointer::Pressed { .. }
                    | Pointer::Dragging { .. }
                    | Pointer::Released { .. } => None,
                };
                return Pointer::Waiting {
                    press,
                    origin,
                    shift: event.modifiers.shift,
                    clicks: event.click_count,
                    pointer: origin,
                    up: false,
                    release,
                };
            }
        };
        // A press before it counts only while the frame on screen is the one it was made on.
        let before = match was {
            Pointer::Released { at, origin, shown } if shown == self.showing() => {
                Some((at, origin))
            }
            Pointer::Idle
            | Pointer::Pressed { .. }
            | Pointer::Waiting { .. }
            | Pointer::Dragging { .. }
            | Pointer::Settling { .. }
            | Pointer::Released { .. } => None,
        };
        let Some((anchor, at)) = press_anchor(self.note.read(), pressed, event, before) else {
            return Pointer::Idle;
        };
        match press {
            Press::Control => {
                return Pointer::Pressed {
                    anchor,
                    at,
                    origin,
                    owned: self.note.read().selection(),
                };
            }
            Press::At | Press::End => {}
        }
        let placed = self.note.dm(window, cx, |model, _, _| {
            let (anchor, at) = (model.carry(&anchor)?, model.carry(&at)?);
            let selection = match event.click_count {
                0 | 1 => {
                    let (anchor, head) = (anchor.get(), at.get());
                    model.select(anchor.min(head)..anchor.max(head), head < anchor)
                }
                2 => model.select(word_at(model.source(), anchor.get()), false),
                _ => model.select(line_at(model.source(), anchor.get()), false),
            };
            model.set_selection(selection);
            Some((model.stamp(anchor), model.stamp(at), model.selection()))
        });
        // The caret is where the pointer is: the column does not scroll to its line (as for a
        // drag's head), so a move that comes before or after the next paint reads one frame.
        self.note.revealed();
        self.keyboard_to_note(window, cx);
        placed.map_or(Pointer::Idle, |(anchor, at, owned)| Pointer::Pressed {
            anchor,
            at,
            origin,
            owned,
        })
    }

    /// A press that waited for a paint (`Pointer::Waiting`): made now at its place, then the
    /// pointer's moves since and its release, if it came.
    fn waited(
        &mut self,
        press: Press,
        (origin, shift, clicks): (Point<Pixels>, bool, usize),
        (pointer, up): (Point<Pixels>, bool),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Pointer {
        use Pointer::{Dragging, Idle, Pressed, Released, Settling, Waiting};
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
        let next = match self.press(press, Idle, &event, window, cx) {
            Pressed { anchor, origin, .. } if !near(origin, pointer) => {
                self.drag_to(anchor, pointer, (None, 0), window, cx)
            }
            next => next,
        };
        if !up {
            return next;
        }
        match next {
            Pressed { at, origin, .. } => Released {
                at,
                origin,
                shown: self.showing(),
            },
            Waiting {
                press,
                origin,
                shift,
                clicks,
                release,
                ..
            } => Waiting {
                press,
                origin,
                shift,
                clicks,
                pointer,
                up: true,
                release,
            },
            Dragging { .. } => self.settle(next, true, cx),
            Idle | Settling { .. } | Released { .. } => Idle,
        }
    }

    /// After a drag's release was worked out (`next`, from `drag_to`): the drag is over once the
    /// head was worked out on a frame painted after the release (`painted`: this is right after a
    /// paint) and its selection leaves that frame as it is; else the next paints work it out
    /// again at the release (`Settling`), by the rule of `Pointer::Dragging`: `ROUNDS` times at
    /// most for blocks its own selection opened or closed.
    fn settle(&self, next: Pointer, painted: bool, cx: &mut Context<Self>) -> Pointer {
        match next {
            Pointer::Dragging {
                anchor,
                pointer,
                resolved,
                owned,
                rounds,
                ..
            } => {
                let rounds = match resolved {
                    None => Some(rounds),
                    Some(resolved) if resolved != self.showing() && rounds < ROUNDS => {
                        Some(rounds + 1)
                    }
                    // The frame on screen showed this head, but a paint since the release may
                    // still move the document under the pointer.
                    Some(_) if !painted => Some(rounds),
                    Some(resolved) => {
                        if resolved != self.showing() {
                            capped();
                        }
                        None
                    }
                };
                match rounds {
                    Some(rounds) => {
                        cx.notify();
                        Pointer::Settling {
                            anchor,
                            pointer,
                            owned,
                            rounds,
                        }
                    }
                    None => Pointer::Idle,
                }
            }
            Pointer::Idle
            | Pointer::Pressed { .. }
            | Pointer::Waiting { .. }
            | Pointer::Settling { .. }
            | Pointer::Released { .. } => Pointer::Idle,
        }
    }

    /// A drag's move: the head goes to the byte under `position` in the frame on screen
    /// (`byte_at`), the anchor stays, and the blocks the selection touches open (the seat). On a
    /// frame not yet drawn for the model, the head stays and the next paint works it out
    /// (`resolved` is `None`). The drag ends when the anchor is of no words now (a load). Past the
    /// column's top or bottom, the next paints scroll it (`drag_frame`).
    fn drag_to(
        &mut self,
        anchor: Stamped<NoteByte>,
        position: Point<Pixels>,
        (frame, rounds): (Option<std::time::Instant>, u8),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Pointer {
        let answer = self.pointed(position, cx);
        let resolved = match answer {
            Answer::At(_) | Answer::Nothing => Some(self.showing()),
            Answer::NotYet => None,
        };
        let held = self.note.dm(window, cx, |model, _, _| {
            let anchor = model.read(&anchor).copied()?;
            let head = match answer {
                Answer::At(head) => model.carry(&head),
                Answer::Nothing | Answer::NotYet => None,
            };
            if let Some(head) = head {
                let (anchor, head) = (anchor.get(), head.get());
                let selection = model.select(anchor.min(head)..anchor.max(head), head < anchor);
                if model.selection() != Some(selection) {
                    model.set_selection(selection);
                }
            }
            Some(())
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
            anchor,
            pointer: position,
            resolved,
            owned: self.note.read().selection(),
            frame: frame.filter(|_| past),
            rounds,
        }
    }

    /// A paint of the editor during a drag (inside the paint: no move of the model). When this
    /// paint shows another frame than the head was worked out on (the wheel, a key, a scroll
    /// frame, a block that opened), the head is worked out again after it (`Step::Resolve`).
    /// While the pointer is past the column's top or bottom, the column scrolls toward it by the
    /// text area's own drag speed times the time since the frame before, and asks for the next
    /// frame; at the column's end it stops. A pointer that moved while the editor was not drawn
    /// (it was hidden) ends the drag: the button may be up.
    #[allow(clippy::too_many_arguments)]
    fn drag_frame(
        &mut self,
        anchor: Stamped<NoteByte>,
        pointer: Point<Pixels>,
        (resolved, owned, rounds): (Option<Stamped<Shown>>, Option<Selection>, u8),
        frame: Option<std::time::Instant>,
        now: std::time::Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Pointer {
        if window.mouse_position() != pointer {
            return Pointer::Idle;
        }
        // The head again after this paint when it was not worked out, or when the words, the
        // window, the scroll or the document's place changed under the pointer since; and when
        // only the blocks its own selection opened or closed did, `ROUNDS` times at most at this
        // pointer (a head worked out again there could open and close blocks without end).
        let model = self.note.read();
        let worked = resolved.and_then(|resolved| model.read(&resolved).copied());
        let shown = self.shown.and_then(|shown| model.read(&shown).copied());
        let (again, rounds) = match (worked, shown) {
            (Some(worked), Some(shown)) if worked == shown => (false, rounds),
            (Some(worked), Some(shown))
                if Shown {
                    seat: shown.seat,
                    ..worked
                } == shown =>
            {
                if rounds == ROUNDS {
                    capped();
                }
                (rounds < ROUNDS, rounds.saturating_add(1))
            }
            _ => (true, 0),
        };
        if again {
            let state = cx.entity();
            window.defer(cx, move |window, cx| {
                state.update(cx, |state, cx| state.input(Input::Resolve, window, cx));
            });
        }
        let still = Pointer::Dragging {
            anchor,
            pointer,
            resolved,
            owned,
            frame: None,
            rounds,
        };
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
            anchor,
            pointer,
            resolved,
            owned,
            frame: Some(now),
            rounds,
        }
    }

    /// The editor was painted with the document at `bounds`: what this paint shows is recorded
    /// (`Shown`, the frame a point is answered on), then one step of the pointer's state
    /// (`Step::Painted`), inside the paint.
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
        self.shown = Some(self.showing());
        let now = cx.background_executor().now();
        note::painting(|| self.pointer(Step::Painted(now), window, cx));
    }

    /// PageUp or PageDown: the column scrolls by its height less one line. The caret stays.
    fn page(&mut self, toward: Toward, cx: &mut Context<Self>) {
        let line = Type::Prose.line();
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

    /// A press on a drawn task box whose `[` is at the drawn byte `at`, drawn `done` or not: one
    /// byte changes, one Undo step, the selection stays, and the keyboard comes back to the note
    /// (the box is the note's own control, so Ctrl+Z after it is the note's). The box goes to the
    /// state the DM pressed for: nothing changes when it is there already (a sync ticked it
    /// between the press and its release).
    fn task(
        &mut self,
        at: Stamped<NoteByte>,
        done: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let edit = self.note.dm(window, cx, |model, _, _| {
            let at = model.carry(&at)?;
            let shown = matches!(
                model.source().get(at.get()..at.get() + 3),
                Some("[x]" | "[X]")
            );
            (shown == done).then(|| model.toggle_task(at)).flatten()
        });
        if let Some(edit) = edit {
            self.note.edited(edit);
        }
        // After the box's own press, which focuses it.
        let state = cx.entity();
        window.defer(cx, move |window, cx| {
            state.update(cx, |state, cx| state.keyboard_to_note(window, cx));
        });
    }

    /// One key of the note's table (`KEYS`), as the DM's move. True when it stops here; else
    /// the text area acts on it natively, after the move (a widened seat, a ended composition).
    fn key(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match key {
            Key::FollowLink => {
                self.follow_link_at_caret(window, cx);
                true
            }
            Key::Native => {
                self.note.dm(window, cx, |_, _, _| ());
                false
            }
            Key::Edge(edge) => {
                self.note.dm(window, cx, |model, _, _| {
                    if at_edge(model, edge) {
                        match edge.reach {
                            Reach::Words => model.widen_to_words(edge.toward),
                            Reach::Segment => model.widen(edge.toward),
                        };
                    }
                });
                false
            }
            Key::Vertical(toward, shift) => self.vertical(toward, shift, window, cx),
            Key::Step(back) => {
                // The text area's change first, then the draft's one typing history.
                self.note.dm(window, cx, |_, _, _| ());
                self.flush(window, cx);
                let now = self.on_step.clone().and_then(|step| step(back, window, cx));
                if let Some(now) = now {
                    // This view asked: it shows the step's selection (`history::path`).
                    self.asked = Some(now.revision);
                    self.follow(&now, window, cx);
                }
                true
            }
            Key::Whole(to) => {
                self.note.dm(window, cx, |model, _, _| {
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
                        Whole::Start => model.caret(0),
                        Whole::End => model.caret(len),
                        Whole::SelectToStart => model.select(0..anchor, true),
                        Whole::SelectToEnd => model.select(anchor..len, false),
                    };
                    model.set_selection(selection);
                });
                true
            }
            Key::Page(toward) => {
                self.note.dm(window, cx, |_, _, _| ());
                self.page(toward, cx);
                true
            }
            Key::Swallow => true,
            Key::Markdown(key) => {
                let edit = self
                    .note
                    .dm(window, cx, |model, _, _| model.markdown_key(key));
                match edit {
                    Some(edit) => {
                        self.note.edited(edit);
                        true
                    }
                    // Enter where no rule applies is the text area's line break; Ctrl+B and
                    // Ctrl+I do nothing there.
                    None => key != MarkdownKey::Enter,
                }
            }
        }
    }

    /// Ctrl+Enter: with the caret inside a link's source, follow it (as Ctrl+click does); else
    /// nothing, and no line is added. The link resolves against the whole note.
    fn follow_link_at_caret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.note.dm(window, cx, |model, _, _| {
            let head = model.selection()?.head.get();
            super::super::markdown_source::link_at(model.source(), head)
        });
        if let Some(target) = target {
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
        let moved = self.note.dm(window, cx, |model, _, cx| {
            let (Some(selection), Some(seat), Some(view)) =
                (model.selection(), model.seat(), model.view())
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
            let range = view.selection.range();
            // V1: the move starts from the head where it is drawn, with a selection too; a plain
            // move from a selection starts a run (its own x) and leaves a caret.
            let collapse = !shift && !range.is_empty();
            let from = view.selection.head.get();
            let landed_row = kept
                .and_then(|run| run.landed)
                .filter(|(head, at, _)| {
                    *at == seat && seat.seat(*head).map(SeatByte::get) == Some(from)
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
            let (target, landed) = match next {
                Some(next) => {
                    let (at, _) = closest_on_row(input, map, &text, next, x);
                    (seat.note(SeatByte::new(at)), Some(next))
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
                        let drawn = laid
                            .then(|| probe.row_beside(edge, !up, seat.range()))
                            .flatten()
                            .and_then(|row| nearest_stop(model, &row, x));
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
                            (_, false) => beside.text.start,
                        });
                        (model.byte(at), None)
                    }
                    None if shift => (model.byte(if up { 0 } else { model.source().len() }), None),
                    // The note's first or last row: the caret stays at the head (a plain key
                    // from a selection leaves a caret there), and the run keeps its x.
                    None => (selection.head, Some(row)),
                },
            };
            let next = if shift {
                let (anchor, head) = (selection.anchor.get(), target.get());
                model.select(anchor.min(head)..anchor.max(head), head < anchor)
            } else {
                model.caret(target.get())
            };
            model.set_selection(next);
            let landed = landed
                .filter(|_| model.seat() == Some(seat))
                .map(|row| (target, seat, row));
            let selection = model.selection().unwrap_or(next);
            Vertical::Moved(Some(model.stamp(Run {
                x,
                landed,
                selection,
                input: inputs,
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

    /// Scroll the column so the caret's line, with a line above and below, is in view.
    fn bring_caret_into_view(&mut self, line: gpui::Pixels, cx: &App) -> bool {
        let Some(view) = self.note.read().view() else {
            return false;
        };
        let head = view.selection.head.get();
        let Some(caret) = self.note.input().read(cx).range_to_bounds(&(head..head)) else {
            return false;
        };
        let column = self.scroll.bounds();
        let offset = self.scroll.offset();
        let (top, bottom) = (caret.top() - line, caret.bottom() + line);
        let y = if top < column.top() {
            offset.y + (column.top() - top)
        } else if bottom > column.bottom() {
            offset.y - (bottom - column.bottom())
        } else {
            return false;
        };
        self.scroll.set_offset(point(offset.x, y.min(px(0.0))));
        true
    }

    /// The type of the seat's words: a heading's own when the seat is one heading, `Mono` for
    /// one table, else `Prose`, as the Reader sets them.
    fn seat_type(&self) -> Type {
        match self.note.read().seat_kind() {
            Some(BlockKind::Heading(level)) => {
                pulldown_cmark::HeadingLevel::try_from(level as usize)
                    .map_or(Type::Prose, |level| {
                        super::super::markdown::heading_type(level, false)
                    })
            }
            Some(BlockKind::Table) => Type::Mono,
            _ => Type::Prose,
        }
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

/// The model's fallback for Up and Down, total over the note's lines: the hard line above or
/// below the head, at the same column in characters, clipped to that line's length. On the
/// note's first or last line the caret stays (Shift: it goes to the note's start or end).
fn hard_line(model: &mut NoteModel, toward: Toward, shift: bool) -> Vertical {
    let Some(selection) = model.selection() else {
        return Vertical::AtRest;
    };
    let source = model.source();
    let head = floor_boundary(source, selection.head.get());
    let start = source[..head].rfind('\n').map_or(0, |newline| newline + 1);
    let column = source[start..head].chars().count();
    // The window's first line is the first line there is (the window starts at a line start).
    let line = match toward {
        Toward::Start => (start > model.window().get()).then(|| {
            let end = start - 1;
            source[..end].rfind('\n').map_or(0, |newline| newline + 1)..end
        }),
        Toward::End => source[head..].find('\n').map(|newline| {
            let begin = head + newline + 1;
            begin
                ..source[begin..]
                    .find('\n')
                    .map_or(source.len(), |next| begin + next)
        }),
    };
    let target = match line {
        Some(line) => {
            let text = &source[line.clone()];
            line.start
                + text
                    .char_indices()
                    .nth(column)
                    .map_or(text.len(), |(at, _)| at)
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
    let next = if shift {
        let anchor = selection.anchor.get();
        model.select(anchor.min(target)..anchor.max(target), target < anchor)
    } else {
        model.caret(target)
    };
    model.set_selection(next);
    Vertical::Moved(None)
}

/// The one place a press's anchor and byte are chosen, before what was pressed decides
/// anything: the pressed byte `pressed` (in the words it was stamped for); with Shift, the
/// selection's anchor (the window's start at rest); for a second or third press at the place of
/// the press `before` (still on the frame it was made on), that press's byte, as anchor and byte
/// both (its word or line is selected, and a drag from it selects by character); else the
/// pressed byte. `None` when the pressed byte is of other words.
fn press_anchor(
    model: &NoteModel,
    pressed: Stamped<NoteByte>,
    event: &gpui::MouseDownEvent,
    before: Option<(Stamped<NoteByte>, Point<Pixels>)>,
) -> Option<(Stamped<NoteByte>, Stamped<NoteByte>)> {
    let at = model.carry(&pressed)?;
    let first = before
        .filter(|(_, origin)| event.click_count >= 2 && near(*origin, event.position))
        .and_then(|(kept, _)| model.read(&kept).copied());
    let (anchor, at) = match (event.click_count >= 2, event.modifiers.shift) {
        (true, _) => {
            let first = first.unwrap_or(at);
            (first, first)
        }
        (false, true) => {
            let anchor = model
                .selection()
                .map_or(model.window(), |selection| selection.anchor);
            (model.byte(anchor.get()), at)
        }
        (false, false) => (at, at),
    };
    Some((model.stamp(anchor), model.stamp(at)))
}

/// Rule P, the one answer to "the note's byte at this point", for a press and a drag: in the
/// frame on screen (`painted`), in window coordinates. In the open block, the text area's row at
/// that height and its stop nearest the pointer's x, as Up and Down place a caret on a row
/// (`closest_on_row`); elsewhere, the drawn blocks' byte there (`SourceProbe::at`). Left or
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
) -> Option<NoteByte> {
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
        return Some(model.byte(model.window().get()));
    }
    if y >= bottom {
        return Some(model.byte(model.source().len()));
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
        return probe.at(position).map(|at| model.byte(at));
    };
    if bounds.top() <= y && y < bounds.bottom() {
        let text = model.view()?.text;
        let map = input.display_map();
        let line = input.line_height()?.max(px(1.0));
        let row = ((y - bounds.top()) / line).floor().max(0.0) as usize;
        let row = row.min(map.display_row_count().saturating_sub(1));
        let (at, _) = closest_on_row(input, map, text, row, position.x);
        return Some(model.byte(seat.note(SeatByte::new(at)).get()));
    }
    let (start, end) = (seat.start().get(), seat.end().get());
    let at = probe.at(position);
    Some(model.byte(if y < bounds.top() {
        at.map_or(start, |at| at.min(start))
    } else {
        at.map_or(end, |at| at.max(end))
    }))
}

/// Whether the selection is at the seat's edge for this key (the model's view of it).
fn at_edge(model: &NoteModel, edge: Edge) -> bool {
    let Some(view) = model.view() else {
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
        Reach::Segment => beyond.is_empty(),
        Reach::Words => beyond.trim().is_empty(),
    };
    match edge.test {
        Test::Caret => range.is_empty() && at,
        Test::Head => at,
    }
}

/// Rule V3 on a drawn row: of its stops that are positions the model allows (`NoteModel::byte`),
/// the one nearest `x`; of two as near, the first.
fn nearest_stop(model: &NoteModel, row: &DrawnRow, x: Pixels) -> Option<usize> {
    row.stops
        .iter()
        .filter(|(at, _)| model.byte(*at).get() == *at)
        .fold(None, |best: Option<(usize, f32)>, (at, stop)| {
            let far = (f32::from(*stop) - f32::from(x)).abs();
            match best {
                Some((_, near)) if near <= far => best,
                _ => Some((*at, far)),
            }
        })
        .map(|(at, _)| at)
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
/// caret on a row: before the first glyph whose middle lies past `x`, else the row's end. True
/// when it is the row's end at a soft wrap (the caret belongs to this row there).
pub(super) fn closest_on_row(
    input: &TextareaState,
    map: &library::DisplayMap,
    text: &str,
    row: usize,
    x: Pixels,
) -> (usize, bool) {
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
    let nearest = stops
        .into_iter()
        .min_by(|a, b| {
            let far = |stop: &(usize, Pixels)| f32::from((stop.1 - x).abs());
            far(a).total_cmp(&far(b))
        })
        .map_or(end, |(at, _)| at);
    (nearest, false)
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
    /// The text area acts on it, after the move ended a composition and took the view.
    Native,
    /// A character or word key: at the seat's edge the seat widens by the next segment first,
    /// and the text area acts on it.
    Edge(Edge),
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
}

impl Key {
    /// The key while the input method holds marked text (`NoteState::dispatch`). A Markdown key
    /// that rewrites the words is taken and does nothing (`None`): the composition goes on, as
    /// in a plain text area. Enter is the text area's line break. Every other key acts as
    /// always; `Note::dm` ends the composition first.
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
        if !state.read(cx).owns_keys(window, cx) {
            return;
        }
        if state.update(cx, |state, cx| state.input(Input::Key(key), window, cx)) {
            cx.stop_propagation();
        }
    })
}

/// The note's keys: every key the note handles, each to its move. Each goes through the DM's
/// move (`Note::dm`), so a composition ends and the model takes the view before any key acts.
pub(super) fn keys(frame: Div, state: &Entity<NoteState>) -> Div {
    use Reach::{Segment, Words};
    use Test::{Caret, Head};
    use Toward::{End, Start};
    use gpui_base::actions as base;
    let frame = take::<library::MoveLeft>(frame, state, edge(Start, Caret, Segment));
    let frame = take::<library::MoveRight>(frame, state, edge(End, Caret, Segment));
    let frame = take::<base::SelectLeft>(frame, state, edge(Start, Head, Segment));
    let frame = take::<base::SelectRight>(frame, state, edge(End, Head, Segment));
    let frame = take::<library::Backspace>(frame, state, edge(Start, Caret, Segment));
    let frame = take::<library::Delete>(frame, state, edge(End, Caret, Segment));
    let frame = take::<library::DeleteToBeginningOfLine>(frame, state, edge(Start, Caret, Segment));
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
    let frame = take::<library::MoveHome>(frame, state, Key::Native);
    let frame = take::<library::MoveEnd>(frame, state, Key::Native);
    let frame = take::<library::MoveToStartOfLine>(frame, state, Key::Native);
    let frame = take::<library::MoveToEndOfLine>(frame, state, Key::Native);
    let frame = take::<library::SelectToStartOfLine>(frame, state, Key::Native);
    let frame = take::<library::SelectToEndOfLine>(frame, state, Key::Native);
    let frame = take::<library::Cut>(frame, state, Key::Native);
    let frame = take::<library::Paste>(frame, state, Key::Native);
    let frame = take::<library::Indent>(frame, state, Key::Native);
    let frame = take::<library::Outdent>(frame, state, Key::Native);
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
        if state.update(cx, |state, cx| state.input(Input::Key(key), window, cx)) {
            cx.stop_propagation();
        }
    })
}

impl NoteHandle {
    /// A note editor's state. `placeholder` shows in the text area while the note is empty.
    pub fn new(placeholder: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> Self {
        let placeholder = placeholder.into();
        Self(cx.new(|cx| NoteState::new(placeholder, None, window, cx)))
    }

    /// The state of an editor that shows the note's part (the Notes panel): from where `rule`
    /// finds it in the words, read again each time they change; higher while the caret is
    /// higher (`NoteModel::window`). Every byte the editor takes and gives is still a byte of
    /// the whole note.
    pub fn part(
        placeholder: impl Into<SharedString>,
        rule: PartRule,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let placeholder = placeholder.into();
        Self(cx.new(|cx| NoteState::new(placeholder, Some(rule), window, cx)))
    }

    /// The words shown and the selection, from one revision of the model, with the draft's
    /// revision they are a copy of.
    pub fn read(&self, cx: &App) -> NoteRead {
        self.0.read(cx).read()
    }

    /// Where the editor's window on the note starts, a byte of the whole note.
    pub fn window(&self, cx: &App) -> usize {
        self.0.read(cx).note.read().window().get()
    }

    /// The caret, as a byte of the words shown (0 at rest).
    pub fn caret(&self, cx: &App) -> usize {
        self.read(cx).caret()
    }

    /// Put the caret at byte `at` of the words shown (clipped), opening the note.
    pub fn set_caret(&self, at: usize, window: &mut Window, cx: &mut App) {
        self.select_with_direction(at..at, false, window, cx);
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
        // A byte above the window is drawn nowhere.
        if at < model.window().get() {
            return None;
        }
        let at = model.seat()?.seat(model.byte(at))?;
        state
            .note
            .input()
            .read(cx)
            .range_to_bounds(&(at.get()..at.get()))
    }

    /// Where the caret was last drawn, in window coordinates.
    pub fn caret_bounds(&self, cx: &App) -> Option<gpui::Bounds<gpui::Pixels>> {
        self.bounds_at(self.caret(cx), cx)
    }

    /// Whether the note has the keyboard: its text area, or at rest its frame.
    pub fn focused(&self, window: &Window, cx: &App) -> bool {
        self.0.read(cx).owns_keys(window, cx)
    }

    /// Give it the keyboard, opening it at byte 0 when at rest.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.0.update(cx, |state, cx| {
            state.note.program(window, cx, |model| model.open());
            state.keyboard_to_note(window, cx);
            state.defer_flush(window, cx);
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

    /// Every caret stop of the drawn document in the last frame, for tests (rule V): a byte,
    /// the x of its caret, the top of its row, and the row's name (its block's source start and
    /// its line in the block: a row's identity across a re-seat, where its y can move). In the
    /// open block, from the text area (a byte on a soft wrap has two stops: the row's end and
    /// the next row's start); elsewhere, from the drawn document.
    #[cfg(test)]
    pub(crate) fn drawn_stops(&self, cx: &App) -> Vec<(usize, Pixels, Pixels, (usize, usize))> {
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
            .view()
            .map(|view| view.text.to_owned())
            .unwrap_or_default();
        let map = input.display_map();
        let mut stops = Vec::new();
        // The open block's rows, from the text area.
        let seat_bytes = seat.map_or(0..0, |seat| seat.start().get()..seat.end().get() + 1);
        for at in seat_bytes.filter(|at| source.is_char_boundary(*at)) {
            let Some(seat) = seat else { break };
            let block = block_of(at);
            let local = at - seat.start().get();
            let first = display_row(
                map,
                &text,
                block.max(seat.start().get()) - seat.start().get(),
            );
            if let Some(caret) = input.range_to_bounds(&(local..local)) {
                let row = display_row(map, &text, local) - first;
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
            .rows()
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

    /// The note's byte at `position` in the frame on screen: the editor's one answer for a
    /// press and a drag (`byte_at`), for tests.
    #[cfg(test)]
    pub(crate) fn byte_at_point(&self, position: Point<Pixels>, cx: &App) -> Option<usize> {
        let state = self.0.read(cx);
        match state.pointed(position, cx) {
            Answer::At(at) => state.note.read().read(&at).map(|at| at.get()),
            Answer::Nothing | Answer::NotYet => None,
        }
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
        self.0.read(cx).probe.rows()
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
