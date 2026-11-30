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
/// one function of moves). The editor owns every drag: a left press in the open block is the
/// editor's, and it prevents the default, so the text area's own press returns at once
/// (gpui-base's `on_mouse_down`), and its own drag starts only from that press. A press records its
/// byte, so a second and third press act on the pressed character even though opening the
/// block moved the layout under the pointer. Each byte is stamped with the words it is of: a
/// load or an edit makes it of no words, and that ends the drag.
#[derive(Debug)]
enum Pointer {
    Idle,
    /// The button is held after a press at byte `at`, made at `origin`, and the pointer is still
    /// within `CLICK_SLOP` of it. A move past it starts a drag from `anchor` (the pressed byte;
    /// with Shift, the selection's anchor before the press).
    Pressed {
        anchor: Stamped<NoteByte>,
        at: Stamped<NoteByte>,
        origin: Point<Pixels>,
    },
    /// The button is held and the pointer moved past the slop: the selection runs from `anchor`
    /// to the byte under the pointer (`byte_at`), worked out at each move and scroll tick, never
    /// kept. `pointer` is where the pointer last was; while it is past the column's top or
    /// bottom, `scroll` ticks the column toward it (dropped, it stops).
    Dragging {
        anchor: Stamped<NoteByte>,
        pointer: Point<Pixels>,
        scroll: Option<gpui::Task<()>>,
    },
    /// The button is up after a press: a second press near `origin` acts on `at`. A key, an
    /// edit or a move past `CLICK_SLOP` ends it.
    Released {
        at: Stamped<NoteByte>,
        origin: Point<Pixels>,
    },
}

/// One move of the pointer's state (`NoteState::pointer`).
enum Step<'a> {
    /// A left press.
    Down(Press, &'a gpui::MouseDownEvent),
    /// The pointer moved; `held`: with the left button down.
    Moved(Point<Pixels>, bool),
    /// The left button came up, anywhere in the window.
    Up,
    /// The column's scroll tick while a drag is past its top or bottom.
    Tick,
    /// A key went down.
    Key,
    /// The words were taken whole (a load).
    Load,
}

/// How far the pointer may move and still be at the place of the press before: a press, not a
/// drag (as GPUI's own drag threshold, a few pixels).
const CLICK_SLOP: Pixels = px(3.0);

#[cfg(test)]
thread_local! {
    /// How many times the editor worked out the byte at a point (`NoteState::pointed`): a
    /// frame with the button held and the pointer at rest works out none.
    pub(crate) static POINTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How often the column scrolls while a drag is past its edge (each frame at 60 a second).
const DRAG_TICK: std::time::Duration = std::time::Duration::from_millis(16);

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
#[derive(Clone, Copy, Debug)]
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
    /// The left button came up anywhere in the window.
    PointerUp,
    /// The column's scroll tick while a drag is past its edge.
    Tick,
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
    pub watching: bool,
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
                | Input::PointerUp
                | Input::Tick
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
            Input::Key(key) => self.key(key, window, cx),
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
            Input::PointerUp => self.pointer(Step::Up, window, cx),
            Input::Tick => self.pointer(Step::Tick, window, cx),
            Input::TextArea => {
                self.note.take(window, cx);
                false
            }
            Input::Blur => {
                // The keyboard went elsewhere (Tab, a press on another control): a composition
                // ends where it is, in the note's words.
                self.note.dm(window, cx, |_, _, _| ());
                self.press.update(cx, LinkPress::drop);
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
            watching: !matches!(self.pointer, Pointer::Idle),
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

    /// The note's byte under `position` in the frame on screen (`byte_at`), stamped with the
    /// words it is of.
    fn pointed(&self, position: Point<Pixels>, cx: &App) -> Option<Stamped<NoteByte>> {
        #[cfg(test)]
        POINTED.with(|count| count.set(count.get() + 1));
        let model = self.note.read();
        let input = self.note.input().read(cx);
        let at = byte_at(model, self.painted.as_ref(), &self.probe, input, position)?;
        Some(model.stamp(at))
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
    /// here. True when the note took the event: a press it handles, or the release that ends a
    /// drag (then no control under the pointer acts on it).
    fn pointer(&mut self, step: Step<'_>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let was = std::mem::replace(&mut self.pointer, Pointer::Idle);
        let idle = matches!(was, Pointer::Idle);
        let (next, took) = match (was, step) {
            // The open block took this press in its capture phase; the drawn document then hears
            // it as a press on its hole (a control). The left button cannot go down twice while
            // it is held: the same press.
            (Pointer::Pressed { anchor, at, origin }, Step::Down(Press::Control, event))
                if origin == event.position =>
            {
                (Pointer::Pressed { anchor, at, origin }, false)
            }
            (_, Step::Down(Press::Control, event)) => {
                // The control acts at the release; the note only records where the press was,
                // so a move past the slop selects from there.
                let next = self
                    .pointed(event.position, cx)
                    .map_or(Pointer::Idle, |at| Pointer::Pressed {
                        anchor: at,
                        at,
                        origin: event.position,
                    });
                (next, false)
            }
            (was, Step::Down(press, event)) => {
                (self.pointer_down(press, &was, event, window, cx), true)
            }
            (Pointer::Pressed { anchor, at, origin }, Step::Moved(position, true))
                if near(origin, position) =>
            {
                (Pointer::Pressed { anchor, at, origin }, false)
            }
            (Pointer::Pressed { anchor, .. }, Step::Moved(position, true)) => {
                let next = self.drag_to(anchor, position, None, window, cx);
                // A drag from a control takes the keyboard to the note, as a press on words does.
                self.keyboard_to_note(window, cx);
                (next, false)
            }
            (Pointer::Dragging { anchor, scroll, .. }, Step::Moved(position, true)) => {
                (self.drag_to(anchor, position, scroll, window, cx), false)
            }
            // The release (also one the window did not see: a move with the button up).
            (Pointer::Pressed { at, origin, .. }, Step::Up | Step::Moved(_, false)) => {
                (Pointer::Released { at, origin }, false)
            }
            (Pointer::Dragging { .. }, Step::Up | Step::Moved(_, false)) => (Pointer::Idle, true),
            (
                Pointer::Dragging {
                    anchor,
                    pointer,
                    scroll,
                },
                Step::Tick,
            ) => (self.drag_tick(anchor, pointer, scroll, window, cx), false),
            (Pointer::Released { origin, .. }, Step::Moved(position, _))
                if !near(origin, position) =>
            {
                (Pointer::Idle, false)
            }
            (Pointer::Released { .. }, Step::Key) | (_, Step::Load) => (Pointer::Idle, false),
            (was, _) => (was, false),
        };
        self.pointer = next;
        // The window's pointer listeners are drawn while a press is held or recorded.
        if idle != matches!(self.pointer, Pointer::Idle) {
            cx.notify();
        }
        took
    }

    /// A left press on the note's words, in the open block or below the last block: the caret
    /// goes there and its block opens; held, a move selects from there. With Shift, the
    /// selection extends there, and a move goes on from its anchor. A second press at the place
    /// of the first selects the word around the first press's byte, a third that byte's line,
    /// while the words are those it was made on (else this press's byte); held, a move selects
    /// by character from that byte. The text area takes the keyboard.
    fn pointer_down(
        &mut self,
        press: Press,
        was: &Pointer,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Pointer {
        let pressed = match press {
            Press::End => {
                let model = self.note.read();
                Some(model.stamp(model.byte(model.source().len())))
            }
            _ => self.pointed(event.position, cx),
        };
        let origin = event.position;
        let next = self.note.dm(window, cx, |model, _, _| {
            let at = model.carry(&pressed?)?;
            if event.click_count >= 2 {
                let first = match was {
                    Pointer::Released { at: kept, origin } if near(*origin, event.position) => {
                        model.read(kept).copied()
                    }
                    _ => None,
                }
                .unwrap_or(at);
                let source = model.source();
                let range = if event.click_count == 2 {
                    word_at(source, first.get())
                } else {
                    line_at(source, first.get())
                };
                model.set_selection(model.select(range, false));
                let first = model.stamp(first);
                return Some(Pointer::Pressed {
                    anchor: first,
                    at: first,
                    origin,
                });
            }
            let anchor = if event.modifiers.shift {
                let anchor = model
                    .selection()
                    .map_or(0, |selection| selection.anchor.get());
                let head = at.get();
                model
                    .set_selection(model.select(anchor.min(head)..anchor.max(head), head < anchor));
                model.byte(anchor)
            } else {
                model.set_selection(model.caret(at.get()));
                at
            };
            Some(Pointer::Pressed {
                anchor: model.stamp(anchor),
                at: model.stamp(at),
                origin,
            })
        });
        self.keyboard_to_note(window, cx);
        next.unwrap_or(Pointer::Idle)
    }

    /// A drag's move: the head goes to the byte under `position` in the frame on screen
    /// (`byte_at`), the anchor stays, and the blocks the selection touches open (the seat). A
    /// frame not yet drawn for the seat now answers nothing: the next move reads the new layout.
    /// The drag ends when the anchor is of no words now (a load, an edit). While the pointer is
    /// past the column's top or bottom, the column ticks toward it (`drag_tick`).
    fn drag_to(
        &mut self,
        anchor: Stamped<NoteByte>,
        position: Point<Pixels>,
        scroll: Option<gpui::Task<()>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Pointer {
        let head = self.pointed(position, cx);
        let held = self.note.dm(window, cx, |model, _, _| {
            let anchor = model.read(&anchor).copied()?;
            if let Some(head) = head.and_then(|head| model.carry(&head)) {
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
        let scroll = if past {
            scroll.or_else(|| Some(self.ticks(window, cx)))
        } else {
            None
        };
        Pointer::Dragging {
            anchor,
            pointer: position,
            scroll,
        }
    }

    /// A tick while a drag's pointer is past the column's top or bottom: the head follows the
    /// pointer in the frame on screen, then the column scrolls one step toward it (as fast as the
    /// text area's own drag scrolls, `AutoScroll::compute_delta`); the next tick reads the frame
    /// drawn after the scroll. At the column's end the ticks stop; a move starts them again.
    fn drag_tick(
        &mut self,
        anchor: Stamped<NoteByte>,
        pointer: Point<Pixels>,
        scroll: Option<gpui::Task<()>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Pointer {
        let next = self.drag_to(anchor, pointer, scroll, window, cx);
        let Some(delta) = gpui_base::AutoScroll::compute_delta(pointer.y, self.scroll.bounds())
        else {
            return next;
        };
        let offset = self.scroll.offset();
        let lowest = -self.scroll.max_offset().y;
        let y = (offset.y - delta).min(px(0.0)).max(lowest);
        match next {
            Pointer::Dragging {
                anchor, pointer, ..
            } if y == offset.y => Pointer::Dragging {
                anchor,
                pointer,
                scroll: None,
            },
            next => {
                self.scroll.set_offset(point(offset.x, y));
                cx.notify();
                next
            }
        }
    }

    /// The column's ticks while a drag is past its edge (`Step::Tick`): they stop when the task
    /// is dropped.
    fn ticks(&self, window: &Window, cx: &mut Context<Self>) -> gpui::Task<()> {
        cx.spawn_in(window, async move |state, cx| {
            loop {
                cx.background_executor().timer(DRAG_TICK).await;
                let alive = state.update_in(cx, |state, window, cx| {
                    state.input(Input::Tick, window, cx);
                });
                if alive.is_err() {
                    break;
                }
            }
        })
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

/// Rule P, the one answer to "the note's byte at this point", for a press and a drag: in the
/// frame on screen (`painted`), in window coordinates. In the open block, the text area's row at
/// that height and its stop nearest the pointer's x, as Up and Down place a caret on a row
/// (`closest_on_row`); elsewhere, the drawn blocks' byte there (`SourceProbe::at`). Left or
/// right of a row, its start or end; above the first row shown, the window's start; below the
/// last, the note's end. The screen's order is the note's, so a point above the open block is
/// never past its start, and one below it never before its end. `None` while the frame on screen
/// is not of these words, this seat and this window (a block opened since the paint). It costs
/// the drawn blocks' hits and one row of the text area.
fn byte_at(
    model: &NoteModel,
    painted: Option<&Stamped<Painted>>,
    probe: &SourceProbe,
    input: &TextareaState,
    position: Point<Pixels>,
) -> Option<NoteByte> {
    let painted = model.read(painted?)?;
    if painted.seat != model.seat() || painted.window != model.window() {
        return None;
    }
    let area = model
        .seat()
        .zip(model.view())
        .map(|(seat, view)| (seat, view.text, input.input_bounds()));
    let drawn = probe.extent();
    let top = [drawn.map(|(top, _)| top), area.map(|area| area.2.top())]
        .into_iter()
        .flatten()
        .min()?;
    let bottom = [
        drawn.map(|(_, bottom)| bottom),
        area.map(|area| area.2.bottom()),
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
    let Some((seat, text, bounds)) = area else {
        return probe.at(position).map(|at| model.byte(at));
    };
    if bounds.top() <= y && y < bounds.bottom() {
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
    // Enter: a new line natively; Ctrl+Enter follows the link at the caret, or does nothing.
    let state = state.clone();
    frame.capture_action(move |action: &library::Enter, window, cx| {
        if !state.read(cx).owns_keys(window, cx) {
            return;
        }
        let key = if action.secondary {
            Key::FollowLink
        } else {
            Key::Native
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
        let at = state.pointed(position, cx)?;
        state.note.read().read(&at).map(|at| at.get())
    }

    /// Where the caret at byte `at` of a drawn block is drawn, for tests.
    #[cfg(test)]
    pub(crate) fn drawn_point(&self, at: usize, cx: &App) -> Option<Point<Pixels>> {
        self.0.read(cx).probe.point(at)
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
