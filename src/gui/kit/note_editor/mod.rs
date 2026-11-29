//! The note editor: one document. Every block is drawn as the Reader draws it, except the block
//! or blocks that the selection is in (the seat), which show as Markdown source in the text
//! area. The caret is one byte of the whole note, and the arrow keys move through the note as
//! through one text.
//!
//! ```ignore
//! kit::NoteEditor::new(("note", id), words)
//!     .handle(&handle)                     // the caller's state (`NoteHandle`)
//!     .fill()
//!     .on_change(cx.listener(|root, words: &str, _, cx| root.edited(words)))
//! ```
//!
//! The note's bytes are the model (`splat_content_ui::note_editor::NoteModel`). Two paths, one
//! each way, join it to the text area: `NoteState::sync` is the only code that writes the text
//! area's words or selection, and only where they differ from what the model says it must show;
//! `NoteState::take` is the only way the model learns from the text area, and it does nothing
//! when the text area holds what the model holds. So a re-seat is never taken as an edit, and a
//! caret move never changes a word.
//!
//! A key at the seat's edge would stop there or do the wrong thing: the edge keys (`edges`) are
//! taken before the text area sees them, only while the note's own input has the keyboard. When
//! a segment lies beyond the edge, a character or word key widens the seat by it, the text area
//! takes the wider text, the key acts natively, and the seat settles back to the segments the
//! selection touches. Up and Down cross at once: the drawn block beside answers where the goal x
//! lies on its row (`Markdown::source_probe`). Undo and Redo are the model's. Every move of the
//! DM's goes through one entry (`NoteState::dm`), which ends a composition first.
//!
//! A new note is at rest: the whole note is drawn and no text area is shown. A press, a placed
//! caret, `focus` or Tab opens it; it never goes back to rest, so the seat stays open while
//! the keyboard is elsewhere.
use super::field::{self, LinkPress, Links};
use super::markdown::{Markdown, SourceProbe};
use super::{button::element_name, target};
use crate::gui::theme::{Type, TypeExt, colors};
use gpui::{
    Action, AnyElement, App, AppContext as _, Context, Div, ElementId, Entity,
    EntityInputHandler as _, FocusHandle, Focusable as _, InteractiveElement, IntoElement,
    ParentElement, Pixels, Point, RenderOnce, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled, Subscription, Window, div, point, prelude::*, px,
};
use gpui_component::Sizable as _;
use gpui_component::input::{self as library, InputEvent, Textarea, TextareaState};
use note::Note;
use splat_content_ui::note_editor::{
    BlockKind, NoteByte, NoteModel, Seat, SeatByte, Stamped, Toward, floor_boundary, slice,
};
use std::ops::Range;
use std::rc::Rc;

mod note;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
pub(crate) use note::SET_VALUES;

type OnChange = Rc<dyn Fn(&NoteRead, &mut Window, &mut App)>;

/// The mouse on the note. A press records its byte, so a second and third press act on the
/// pressed character even though opening the block moved the layout under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pointer {
    Idle,
    /// The button is held after a press at byte `at`, made at `origin`: a move selects from `at`.
    Held {
        at: Stamped<NoteByte>,
        origin: Point<Pixels>,
    },
    /// The button is up: a second press near `origin` acts on `at`. A key, an edit or a move
    /// past `CLICK_SLOP` ends it.
    Released {
        at: Stamped<NoteByte>,
        origin: Point<Pixels>,
    },
}

/// The room gpui-base's text area keeps at the right of its text: it wraps at its text bounds less
/// this (`RIGHT_MARGIN` in its `element.rs`, private). The open block's text area is that much
/// wider, so it wraps at the Reader's width (`wrap_sweep` proves it).
const LIBRARY_WRAP_MARGIN: Pixels = px(10.0);

/// How far the pointer may move and still be at the place of the press before.
const CLICK_SLOP: Pixels = px(3.0);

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
    let end = if text[start..end].ends_with('\r') {
        end - 1
    } else {
        end
    };
    start..end
}

/// A caller's read of the note: the words and the selection (bytes of the whole note, the caret
/// at the range's start when `reversed`) from one revision of the model. At rest, the caret at 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteRead {
    pub words: SharedString,
    pub selection: Range<usize>,
    pub reversed: bool,
}

impl NoteRead {
    /// The caret's byte.
    pub fn caret(&self) -> usize {
        if self.reversed {
            self.selection.start
        } else {
            self.selection.end
        }
    }
}

/// Where a press on the note lands. A handler brings only this; the byte is worked out inside
/// the DM's move (`Note::dm`), after a composition ended.
#[derive(Clone, Copy, Debug)]
enum Press {
    /// A byte the drawn blocks gave, of the words they were laid out for.
    Drawn(Stamped<NoteByte>),
    /// The note's end (the room below the last block).
    End,
}

/// A run of Up and Down keys: the x it keeps, and the row of the open block it last landed on (a
/// caret on a soft wrap boundary belongs to the row the run came to).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Run {
    x: Pixels,
    landed: Option<(NoteByte, Seat, usize)>,
}

/// What one note's editor keeps: the model and its text area (`Note`, the only way to them),
/// and the state of the column around them.
pub struct NoteState {
    note: Note,
    /// The frame's own focus, so Tab reaches a note at rest.
    focus: FocusHandle,
    press: Entity<LinkPress>,
    /// The words the editor and its caller last agreed on.
    last: SharedString,
    /// The editor has taken the caller's words once.
    shown: bool,
    /// The mouse on the note: a held press, or the record a second press acts on.
    pointer: Pointer,
    /// The run of Up and Down keys going on; any other key, an edit or a press ends it.
    goal: Option<Stamped<Run>>,
    /// An Up or Down that goes on once the open block is laid out (`vertical`).
    pending: Option<Toward>,
    /// The seat when the drawn blocks were last laid out: the probe answers for it only.
    painted: Option<Stamped<Option<Seat>>>,
    /// The drawn blocks' source byte at a point (`Markdown::source_probe`).
    probe: SourceProbe,
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

/// A note editor's state that the caller keeps (`NoteEditor::handle`): it reads the note and
/// places the caret and writes words, all in bytes of the whole note. Keep one per note.
#[derive(Clone)]
pub struct NoteHandle(Entity<NoteState>);

impl NoteState {
    fn new(placeholder: SharedString, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, usize::MAX));
        let focus = cx.focus_handle().tab_stop(true);
        let subscriptions = vec![
            cx.subscribe_in(
                &input,
                window,
                |this: &mut Self, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => this.note.take(window, cx),
                    InputEvent::Blur => this.press.update(cx, LinkPress::drop),
                    _ => {}
                },
            ),
            // A caret move changes no words and sends no event: the text area's notify says so.
            cx.observe_in(&input, window, |this: &mut Self, _, window, cx| {
                this.note.take(window, cx);
            }),
            // Tab reached the note: open it and give the keyboard to the text area.
            cx.on_focus(&focus, window, |this: &mut Self, window, cx| {
                this.open_with_keyboard(window, cx);
            }),
        ];
        Self {
            note: Note::new(input, placeholder),
            focus,
            press: cx.new(|_| LinkPress::default()),
            last: SharedString::default(),
            shown: false,
            pointer: Pointer::Idle,
            goal: None,
            pending: None,
            painted: None,
            probe: SourceProbe::default(),
            scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    /// Byte `at` the drawn blocks gave, of the words they were laid out for (`painted`).
    fn drawn(&self, at: usize) -> Option<Stamped<NoteByte>> {
        let painted = self.painted.as_ref()?;
        Some(self.note.read().drawn(painted, at))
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

    /// The caller's value and its load (the draft's generation): words the program changed, or
    /// another load of them, are written (`NoteModel::write`).
    fn follow(
        &mut self,
        value: &SharedString,
        load: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shown && *value == self.last && load == self.note.read().load() {
            return;
        }
        let fresh = self
            .note
            .program(window, cx, |model| model.write(value, load, None));
        if fresh {
            self.pointer = Pointer::Idle;
            self.goal = None;
        }
        self.last = value.clone();
        self.shown = true;
        self.press.update(cx, LinkPress::drop);
    }

    /// A press on the note (a drawn word, the room below it): the caret goes there and its block
    /// opens; held, a move selects from there. With Shift, the selection extends there. A second
    /// press at the place of the first selects the word around the first press's byte, a third
    /// that byte's line, while the words are those it was made on. The text area takes the
    /// keyboard.
    fn pointer_down(
        &mut self,
        press: Press,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.goal = None;
        let before = self.pointer;
        let next = self.note.dm(window, cx, |model, _, _| {
            let at = match press {
                Press::Drawn(kept) => model.carry(&kept)?,
                Press::End => model.byte(model.source().len()),
            };
            if let Pointer::Released { at: kept, origin } = before
                && event.click_count >= 2
                && near(origin, event.position)
                && let Some(first) = model.read(&kept).copied()
            {
                let source = model.source();
                let range = if event.click_count == 2 {
                    word_at(source, first.get())
                } else {
                    line_at(source, first.get())
                };
                model.set_selection(model.select(range, false));
                return Some(Pointer::Released { at: kept, origin });
            }
            if event.modifiers.shift {
                let anchor = model
                    .selection()
                    .map_or(0, |selection| selection.anchor.get());
                let at = at.get();
                model.set_selection(model.select(anchor.min(at)..anchor.max(at), at < anchor));
                return Some(Pointer::Idle);
            }
            model.set_selection(model.caret(at.get()));
            Some(Pointer::Held {
                at: model.stamp(at),
                origin: event.position,
            })
        });
        self.pointer = next.unwrap_or(Pointer::Idle);
        self.keyboard_to_note(window, cx);
    }

    /// A press in the open block: with the key that adds a caret or starts a column selection,
    /// one caret at the pressed character (the note has one selection); a second or third press
    /// at the place of a press on a drawn word, the first press's byte. True when it is taken.
    fn press_in_area(
        &mut self,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.modifiers.alt {
            self.pointer = Pointer::Idle;
            self.goal = None;
            let input = self.note.input().clone();
            self.note.dm(window, cx, |model, window, cx| {
                if let Some(at) = view_byte_at(model, &input, event.position, window, cx) {
                    model.set_selection(model.caret(at.get()));
                }
            });
            self.keyboard_to_note(window, cx);
            return true;
        }
        match self.pointer {
            Pointer::Released { at, origin }
                if event.click_count >= 2 && near(origin, event.position) =>
            {
                self.pointer_down(Press::Drawn(at), event, window, cx);
                true
            }
            _ => {
                self.pointer = Pointer::Idle;
                false
            }
        }
    }

    /// The pointer moved. Held: the selection runs from the pressed byte to the character under
    /// the pointer, inside the block the press opened. Released: a move past the slop ends the
    /// record.
    fn pointer_moved(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.pointer {
            Pointer::Held { at, .. } => {
                let input = self.note.input().clone();
                let held = self.note.dm(window, cx, |model, window, cx| {
                    let at = model.read(&at).copied()?;
                    if let Some(head) = view_byte_at(model, &input, position, window, cx) {
                        let (at, head) = (at.get(), head.get());
                        let selection = model.select(at.min(head)..at.max(head), head < at);
                        if model.selection() != Some(selection) {
                            model.set_selection(selection);
                        }
                    }
                    Some(())
                });
                if held.is_none() {
                    self.pointer = Pointer::Idle;
                }
            }
            Pointer::Released { origin, .. } if !near(origin, position) => {
                self.pointer = Pointer::Idle;
            }
            _ => {}
        }
    }

    /// The button came up: a held press becomes the record a second press acts on.
    fn pointer_up(&mut self) {
        if let Pointer::Held { at, origin } = self.pointer {
            self.pointer = Pointer::Released { at, origin };
        }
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

    /// A press on a drawn task box whose `[` is at the drawn byte `at`: one byte changes, one
    /// Undo step, the selection stays, and the keyboard comes back to the note (the box is the
    /// note's own control, so Ctrl+Z after it is the note's).
    fn task(&mut self, at: Stamped<NoteByte>, window: &mut Window, cx: &mut Context<Self>) {
        self.note.dm(window, cx, |model, _, _| {
            if let Some(at) = model.carry(&at) {
                model.toggle_task(at);
            }
        });
        // After the box's own press, which focuses it.
        let state = cx.entity();
        window.defer(cx, move |window, cx| {
            state.update(cx, |state, cx| state.keyboard_to_note(window, cx));
        });
    }

    /// One key of the note's table (`KEYS`), as the DM's move. True when it stops here; else
    /// the text area acts on it natively, after the move (a widened seat, a ended composition).
    fn key(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.pending = None;
        if !matches!(key, Key::Vertical(..)) {
            self.goal = None;
        }
        match key {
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
                self.note.dm(
                    window,
                    cx,
                    |model, _, _| {
                        if back { model.undo() } else { model.redo() }
                    },
                );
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
    fn follow_link_at_caret(&mut self, links: &Links, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.note.dm(window, cx, |model, _, _| {
            let head = model.selection()?.head.get();
            super::markdown_source::link_at(model.source(), head)
        });
        if let Some(target) = target {
            field::follow_link(target, links, window, cx);
        }
    }

    /// Up or Down, with Shift or not: Splat moves the caret, the text area never does. The
    /// target is the byte at the run's x on the row above or below: inside the open block, the
    /// text area's row there; past its edge, the drawn block beside (`SourceProbe`), or a blank
    /// run's nearest line; past the note's edge, the same row (Shift: the note's start or end).
    /// The run keeps one x from its first key. True when the note is open (it stops here).
    fn vertical(
        &mut self,
        toward: Toward,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let input = self.note.input().clone();
        let (probe, painted, goal) = (self.probe.clone(), self.painted, self.goal);
        let run = self.note.dm(window, cx, |model, window, cx| {
            let (selection, seat, view) = (model.selection()?, model.seat()?, model.view()?);
            let text = view.text.to_owned();
            let input = input.read(cx);
            let kept = goal.as_ref().and_then(|goal| model.read(goal)).copied();
            let up = toward == Toward::Start;
            let range = view.selection.range();
            // Plain Up or Down with a selection starts from just outside it, with its own x.
            let collapse = !shift && !range.is_empty();
            let from = if !collapse {
                view.selection.head.get()
            } else {
                // As the text area does, in the whole note: Up from the grapheme before the one
                // before the selection, Down from its end.
                let source = model.source();
                let range = selection.range();
                let at = if up {
                    before_grapheme(source, ceil_boundary(source, range.start.saturating_sub(1)))
                } else {
                    after_grapheme(source, floor_boundary(source, range.end.saturating_sub(1)))
                };
                match seat.seat(model.byte(at)) {
                    Some(at) => at.get(),
                    None => {
                        // Outside the open block: the caret goes there now, and the move goes on
                        // from it once its block is laid out.
                        model.set_selection(model.caret(at));
                        return Some(Err(()));
                    }
                }
            };
            let landed_row = kept
                .and_then(|run| run.landed)
                .filter(|(head, at, _)| {
                    *at == seat && seat.seat(*head).map(SeatByte::get) == Some(from)
                })
                .map(|(_, _, row)| row);
            let map = input.display_map();
            let row = landed_row.unwrap_or_else(|| display_row(map, &text, from));
            let x = match kept {
                Some(run) if !collapse => Some(run.x),
                _ => byte_x(input, &text, from),
            }?;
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
                        let near_end = if up {
                            beside.text.end
                        } else {
                            beside.text.start
                        };
                        // Half a line past the open block's first or last row (an empty
                        // block has no row bounds: its text area's).
                        let half = Type::Prose.line() / 2.0;
                        let area = input.input_bounds();
                        let edge_y = Some(if up {
                            input
                                .range_to_bounds(&(0..0))
                                .map_or(area.top(), |first| first.top())
                                - half
                        } else {
                            input
                                .range_to_bounds(&(text.len()..text.len()))
                                .map_or(area.bottom(), |last| last.bottom())
                                + half
                        });
                        let laid = painted.as_ref().and_then(|painted| model.read(painted))
                            == Some(&Some(seat));
                        let at = match (beside.kind, edge_y) {
                            (BlockKind::Blank, _) => {
                                blank_line_at(model.source(), near_end, x - area.left(), window)
                            }
                            (_, Some(y)) if laid => probe
                                .at(point(x, y))
                                .filter(|at| beside.text.start <= *at && *at <= beside.text.end)
                                .map(|at| {
                                    // At the text's left edge, a line's start: the blanks a
                                    // drawn line does not show come before its first letter.
                                    let source = model.source();
                                    let at = floor_boundary(source, at);
                                    let line =
                                        source[..at].rfind('\n').map_or(0, |newline| newline + 1);
                                    let blanks = source[line..at]
                                        .chars()
                                        .all(|letter| letter == ' ' || letter == '\t');
                                    let end = source[at..]
                                        .find(['\r', '\n'])
                                        .map_or(source.len(), |found| at + found);
                                    let trailing = at < end
                                        && source[at..end]
                                            .chars()
                                            .all(|letter| letter == ' ' || letter == '\t');
                                    if blanks && x <= area.left() {
                                        line.max(beside.text.start)
                                    } else if trailing {
                                        // Past a row's last letter, the blanks after it are not
                                        // drawn: the row's words are measured with them.
                                        let row = probe
                                            .at(point(area.left(), y))
                                            .filter(|row| *row <= at)
                                            .unwrap_or(line);
                                        row + blank_line_at_from(
                                            source,
                                            row,
                                            end,
                                            x - area.left(),
                                            window,
                                        )
                                    } else {
                                        at
                                    }
                                })
                                .unwrap_or(near_end),
                            _ => near_end,
                        };
                        (model.byte(at), None)
                    }
                    None if shift => (model.byte(if up { 0 } else { model.source().len() }), None),
                    None => {
                        let (at, _) = closest_on_row(input, map, &text, row, x);
                        (seat.note(SeatByte::new(at)), Some(row))
                    }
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
            Some(Ok(model.stamp(Run { x, landed })))
        });
        let open = self.note.read().seat().is_some();
        match run {
            Some(Err(())) => {
                self.goal = None;
                // The next frame lays the block out, and after its paint the move goes on.
                self.pending = Some(toward);
                cx.notify();
            }
            run => self.goal = run.and_then(Result::ok),
        }
        open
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
                        super::markdown::heading_type(level, false)
                    })
            }
            Some(BlockKind::Table) => Type::Mono,
            _ => Type::Prose,
        }
    }
}

/// The note's byte under `position` in the open block, as the text area lays it out; off its
/// text, the seat's nearer edge.
fn view_byte_at(
    model: &NoteModel,
    input: &Entity<TextareaState>,
    position: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> Option<NoteByte> {
    let seat = model.seat()?;
    let text = model.view()?.text.to_owned();
    let bounds = input.read(cx).input_bounds();
    let unit = input.update(cx, |input, cx| {
        input.character_index_for_point(position, window, cx)
    });
    let byte = match unit {
        Some(unit) => note::byte_of_unit(&text, unit),
        None if position.y < bounds.top() => 0,
        None => text.len(),
    };
    Some(model.byte(seat.note(SeatByte::new(byte)).get()))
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

/// The smallest character boundary of `text` at or after `at`.
fn ceil_boundary(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at += 1;
    }
    at
}

/// The grapheme boundary of `text` before `at` (0 at the start).
fn before_grapheme(text: &str, at: usize) -> usize {
    use unicode_segmentation::UnicodeSegmentation as _;
    slice(text, 0..at)
        .grapheme_indices(true)
        .next_back()
        .map_or(0, |(start, _)| start)
}

/// The grapheme boundary of `text` after `at` (its length at the end).
fn after_grapheme(text: &str, at: usize) -> usize {
    use unicode_segmentation::UnicodeSegmentation as _;
    let at = floor_boundary(text, at);
    text[at..]
        .graphemes(true)
        .next()
        .map_or(text.len(), |grapheme| at + grapheme.len())
}

/// The byte of a blank run's line (the one holding `at`) at `x` from the text's left edge: a
/// blank line's spaces and tabs are not drawn, so they are measured in the open block's type,
/// and the caret placed among them as GPUI places it on a line (`closest_index_for_x`).
fn blank_line_at(source: &str, at: usize, x: Pixels, window: &Window) -> usize {
    let at = floor_boundary(source, at);
    let start = source[..at].rfind('\n').map_or(0, |newline| newline + 1);
    let end = source[start..]
        .find(['\r', '\n'])
        .map_or(source.len(), |found| start + found);
    start + blank_line_at_from(source, start, end, x, window)
}

/// The offset in `source[start..end]` at `x` from its left edge, measured in the open block's
/// type and placed as GPUI places a caret on a line.
fn blank_line_at_from(source: &str, start: usize, end: usize, x: Pixels, window: &Window) -> usize {
    let blanks = slice(source, start..end);
    if blanks.is_empty() {
        return 0;
    }
    let ty = Type::Prose;
    let mut font = gpui::font(ty.family());
    font.weight = ty.weight();
    let run = gpui::TextRun {
        len: blanks.len(),
        font,
        color: colors().text,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window.text_system().shape_line(
        SharedString::from(blanks.to_owned()),
        ty.size(),
        &[run],
        None,
    );
    floor_boundary(blanks, line.closest_index_for_x(x))
}

/// The display row of byte `at` of `text` (a caret on a soft wrap boundary is on the row that
/// starts there).
fn display_row(map: &library::DisplayMap, text: &str, at: usize) -> usize {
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
fn closest_on_row(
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
    let line_end = if text[start..line_end].ends_with('\r') {
        line_end - 1
    } else {
        line_end
    };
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
    let glyphs: Vec<(usize, gpui::Bounds<Pixels>)> = text[start..end]
        .char_indices()
        .filter_map(|(offset, letter)| {
            let at = start + offset;
            Some((at, input.range_to_bounds(&(at..at + letter.len_utf8()))?))
        })
        .collect();
    let Some(origin) = glyphs.first().map(|(_, bounds)| bounds.left()) else {
        return (end, wrapped);
    };
    let x = x - origin;
    let mut before = (start, px(0.0));
    for (at, bounds) in &glyphs {
        let left = bounds.left() - origin;
        if left >= x {
            return (
                if left - x < x - before.1 {
                    *at
                } else {
                    before.0
                },
                false,
            );
        }
        before = (*at, left);
    }
    if end - start == 1 {
        let width = glyphs[0].1.right() - origin;
        return if x > width / 2.0 {
            (end, wrapped)
        } else {
            (start, false)
        };
    }
    (end, wrapped)
}

/// A key that acts on the whole note.
#[derive(Clone, Copy, Debug)]
enum Whole {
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
struct Edge {
    toward: Toward,
    test: Test,
    reach: Reach,
}

/// What a key of the note does, as the DM's move (`NoteState::key`).
#[derive(Clone, Copy, Debug)]
enum Key {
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
        if state.update(cx, |state, cx| state.key(key, window, cx)) {
            cx.stop_propagation();
        }
    })
}

/// The note's keys: every key the note handles, each to its move. Each goes through the DM's
/// move (`Note::dm`), so a composition ends and the model takes the view before any key acts.
fn keys(frame: Div, state: &Entity<NoteState>, links: Links) -> Div {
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
        if action.secondary {
            state.update(cx, |state, cx| {
                state.follow_link_at_caret(&links, window, cx)
            });
            cx.stop_propagation();
        } else {
            state.update(cx, |state, cx| state.key(Key::Native, window, cx));
        }
    })
}

impl NoteHandle {
    /// A note editor's state. `placeholder` shows in the text area while the note is empty.
    pub fn new(placeholder: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> Self {
        let placeholder = placeholder.into();
        Self(cx.new(|cx| NoteState::new(placeholder, window, cx)))
    }

    /// The words and the selection, from one revision of the model. It can be read from the
    /// change handler.
    pub fn read(&self, cx: &App) -> NoteRead {
        self.0.read(cx).note.now()
    }

    /// The caret, as a byte of the whole note (0 at rest).
    pub fn caret(&self, cx: &App) -> usize {
        self.read(cx).caret()
    }

    /// Put the caret at byte `at` of the note (clipped), opening it.
    pub fn set_caret(&self, at: usize, window: &mut Window, cx: &mut App) {
        self.select_with_direction(at..at, false, window, cx);
    }

    /// Select the bytes `range` (clipped), opening the note.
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
        });
    }

    /// The caller's words and their load (the draft's generation), now rather than at the next
    /// draw: the same write the editor makes when it is drawn with them (`NoteEditor::load`).
    pub fn follow(
        &self,
        words: impl Into<SharedString>,
        load: u64,
        window: &mut Window,
        cx: &mut App,
    ) {
        let words = words.into();
        self.0
            .update(cx, |state, cx| state.follow(&words, load, window, cx));
    }

    /// Show `words` now as the note's own edit (a command's result, words put in at the caret),
    /// with `selection` (the caret at its start when `reversed`) as the write leaves it: one Undo
    /// step that Ctrl+Z takes back and Redo gives again, selection and all.
    pub fn show_words(
        &self,
        words: impl Into<SharedString>,
        selection: Range<usize>,
        reversed: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let words = words.into();
        self.0.update(cx, |state, cx| {
            state.note.program(window, cx, |model| {
                model.write(&words, model.load(), Some((selection, reversed)));
            });
            state.last = words;
            state.shown = true;
            state.press.update(cx, LinkPress::drop);
        });
    }

    /// Where the character at byte `at` of the note was last drawn in the text area, in window
    /// coordinates (its line's height, no width). `None` while it is not in the open seat.
    pub fn bounds_at(&self, at: usize, cx: &App) -> Option<gpui::Bounds<gpui::Pixels>> {
        let state = self.0.read(cx);
        let model = state.note.read();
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
        self.0
            .update(cx, |state, cx| state.open_with_keyboard(window, cx));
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

    /// The text area, for tests.
    #[cfg(test)]
    pub(crate) fn input(&self, cx: &App) -> Entity<TextareaState> {
        self.0.read(cx).note.input().clone()
    }
}

/// One note as one document: drawn blocks, and the seat as source (see the module).
#[derive(IntoElement)]
pub struct NoteEditor {
    id: ElementId,
    value: SharedString,
    handle: Option<NoteHandle>,
    name: Option<SharedString>,
    fill: bool,
    links: Links,
    load: u64,
    on_change: Option<OnChange>,
    document: Option<uuid::Uuid>,
}

impl NoteEditor {
    pub fn new(id: impl Into<ElementId>, value: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            value: value.into(),
            handle: None,
            name: None,
            fill: false,
            links: Links::default(),
            // Not the load a new state's model starts at (0): the first words are a load.
            load: 1,
            on_change: None,
            document: None,
        }
    }

    /// Use the caller's state (`NoteHandle`) in place of one kept under the id.
    pub fn handle(mut self, handle: &NoteHandle) -> Self {
        self.handle = Some(handle.clone());
        self
    }

    /// The accessible name.
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// As tall as its parent; the note scrolls inside it.
    pub fn fill(mut self) -> Self {
        self.fill = true;
        self
    }

    /// A followed note link (a press on a drawn one, Ctrl+click in the source) goes to the
    /// caller, with the note it names. Other links keep the Reader's own routing.
    pub fn on_note_link(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.links.on_note = Some(Rc::new(handler));
        self
    }

    /// Which load of the words these are: the draft's generation. In one load a change of the
    /// value is the note's own write (one Undo step); a new load ends the note's history and
    /// everything kept from its words, whether or not the words differ.
    pub fn load(mut self, generation: u64) -> Self {
        self.load = generation;
        self
    }

    /// The DM's edit: the words and the selection after it, from one read.
    pub fn on_change(
        mut self,
        handler: impl Fn(&NoteRead, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    /// The note these words are, so its links resolve from it.
    pub fn document(mut self, id: impl Into<Option<uuid::Uuid>>) -> Self {
        self.document = id.into();
        self.links.from = self.document;
        self
    }
}

impl RenderOnce for NoteEditor {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = match &self.handle {
            Some(handle) => handle.0.clone(),
            None => window.use_keyed_state(self.id.clone(), cx, |window, cx| {
                NoteState::new(SharedString::default(), window, cx)
            }),
        };
        let (value, load, on_change) = (self.value.clone(), self.load, self.on_change.clone());
        state.update(cx, |state, cx| {
            state.note.set_on_change(on_change);
            state.follow(&value, load, window, cx);
            // The drawn blocks this frame lays out are those of this seat and these words.
            let model = state.note.read();
            state.painted = Some(model.stamp(model.seat()));
        });
        let read = state.read(cx);
        let input = read.note.input().clone();
        let focused = read.owns_keys(window, cx);
        let name = self.name.clone().unwrap_or_default();
        let ty = read.seat_type();
        // The bytes the hole in the drawn blocks takes: the seat's, and the empty line after its
        // last line ending, which the text area shows as its last row (an empty blank run at the
        // seat's end).
        let seat = read.note.read().seat().map(|seat| {
            let range = seat.range();
            if !range.is_empty() && read.note.read().source()[..range.end].ends_with('\n') {
                range.start..range.end + 1
            } else {
                range
            }
        });
        let (words, rules, press, scroll, focus) = (
            read.note.words(),
            read.note.rules(),
            read.press.clone(),
            read.scroll.clone(),
            read.focus.clone(),
        );
        let probe = read.probe.clone();
        let reveal = read.note.reveal();
        let pending = read.pending.is_some();
        let watching = read.pointer != Pointer::Idle;
        let at_rest = seat.is_none();
        let area = seat.as_ref().map(|_| {
            // The smallest size has no padding above or below its lines; its padding at the
            // sides is taken back by the margins below, so the words start and wrap where
            // the Reader's do.
            let textarea = Textarea::new(&input)
                .appearance(false)
                .aria_label(name.clone())
                .with_size(gpui_component::Size::XSmall)
                .w_full()
                .text_size(ty.size())
                .line_height(ty.line())
                .font_family(ty.family());
            let side = gpui_component::Size::XSmall.input_px();
            let area = div()
                .relative()
                .ml(-side)
                .mr(-(side + LIBRARY_WRAP_MARGIN))
                .ty(ty)
                .text_color(colors().text)
                .child(textarea)
                .child(field::section_rules(
                    input.clone(),
                    rules,
                    super::markdown::SECTION_RULE_GAP + crate::gui::theme::HAIRLINE_WIDTH,
                ));
            // A press with the key that adds a caret or starts a column selection: one caret.
            // A second or third press at the place of a press on a drawn word: the first press's
            // byte, not the character the opened block moved under the pointer.
            let again = state.clone();
            let area = area.capture_any_mouse_down(move |event, window, cx| {
                if again.update(cx, |state, cx| state.press_in_area(event, window, cx)) {
                    cx.stop_propagation();
                }
            });
            // Ctrl+click resolves the link against the whole note (a reference defined in
            // another block).
            let whole = state.clone();
            let whole: field::WholeText = Rc::new(move |cx: &App| {
                let model = whole.read(cx).note.read();
                let start = model.seat().map_or(0, |seat| seat.start().get());
                (model.source().to_owned(), start)
            });
            field::follow_links_in(area, &input, &press, self.links.clone(), Some(whole))
                .into_any_element()
        });
        let empty = words.is_empty() && seat.is_none();
        let column = if empty {
            // An empty note at rest: one muted line; a press opens it.
            let opener = state.clone();
            div()
                .on_mouse_down(gpui::MouseButton::Left, move |event, window, cx| {
                    opener.update(cx, |state, cx| {
                        state.pointer_down(Press::End, event, window, cx);
                    });
                })
                .child(super::text(
                    Type::Small,
                    colors().muted,
                    "Nothing written yet.",
                ))
                .into_any_element()
        } else {
            document(
                &self.id,
                words,
                seat,
                area,
                &self.links,
                self.document,
                (&state, &probe, &scroll),
            )
        };
        // The room below the last block: a press puts the caret at the note's end.
        let below = {
            let state = state.clone();
            div().flex_1().min_h(Type::Prose.line()).on_mouse_down(
                gpui::MouseButton::Left,
                move |event, window, cx| {
                    state.update(cx, |state, cx| {
                        state.pointer_down(Press::End, event, window, cx);
                    });
                },
            )
        };
        // At least as tall as the column was last laid out, so the room below the last block
        // takes a press.
        let room = scroll.bounds().size.height;
        let column = div()
            .min_h(room)
            .flex()
            .flex_col()
            .child(column)
            .child(below);
        // While a press is held or recorded, the pointer's moves and the release anywhere in
        // the window.
        let watch = watching.then(|| {
            let state = state.clone();
            gpui::canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    let moves = state.clone();
                    window.on_mouse_event(
                        move |event: &gpui::MouseMoveEvent, phase, window, cx| {
                            if phase.capture() {
                                moves.update(cx, |state, cx| {
                                    state.pointer_moved(event.position, window, cx)
                                });
                            }
                        },
                    );
                    let ups = state.clone();
                    window.on_mouse_event(move |_: &gpui::MouseUpEvent, phase, _, cx| {
                        if phase.capture() {
                            ups.update(cx, |state, _| state.pointer_up());
                        }
                    });
                },
            )
            .absolute()
            .size_0()
        });
        // After the selection changed, the caret's line comes into view once it is laid out.
        let after = reveal.then(|| {
            let state = state.clone();
            gpui::canvas(
                |_, _, _| {},
                move |_, _, window, cx| {
                    let moved = state.update(cx, |state, cx| {
                        let moved = state.bring_caret_into_view(Type::Prose.line(), cx);
                        state.note.revealed();
                        moved
                    });
                    if moved {
                        window.on_next_frame(|window, _| window.refresh());
                    }
                },
            )
            .absolute()
            .size_0()
        });
        // An Up or Down that waited for its block's layout goes on after this paint.
        let go_on = pending.then(|| {
            let state = state.clone();
            gpui::canvas(
                |_, _, _| {},
                move |_, _, window, cx| {
                    state.update(cx, |state, cx| {
                        if let Some(toward) = state.pending.take() {
                            state.vertical(toward, false, window, cx);
                        }
                    });
                },
            )
            .absolute()
            .size_0()
        });
        let content = div()
            .relative()
            .w_full()
            .cursor_text()
            .child(column)
            .children(after)
            .children(go_on)
            .children(watch);
        // Filling its parent, the note scrolls in the kit's column: its bar has a lane of its
        // own, so no word runs under it.
        let column = if self.fill {
            super::scroll::scroll_column_with(
                ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "column".into()),
                &scroll,
                content,
            )
            .into_any_element()
        } else {
            content.into_any_element()
        };
        // The frame is a Tab stop at rest; once open, Tab goes to the text area and the drawn
        // links in their order, not back through the frame.
        let mut frame = field::frame(focused, Type::Prose.line())
            .key_context("NoteEditor")
            .track_focus(&focus.clone().tab_stop(at_rest))
            .items_start()
            .w_full()
            .ty(Type::Prose)
            .text_color(colors().text)
            .child(column);
        if self.fill {
            frame = frame.h_full();
        }
        // A key ends the record a second press acts on; a key other than Up and Down ends the
        // column a run of them keeps.
        let keyed = state.clone();
        frame = frame.capture_key_down(move |event, _, cx| {
            let vertical = matches!(event.keystroke.key.as_str(), "up" | "down");
            keyed.update(cx, |state, _| {
                if matches!(state.pointer, Pointer::Released { .. }) {
                    state.pointer = Pointer::Idle;
                }
                if !vertical {
                    state.goal = None;
                }
            });
        });
        frame = keys(frame, &state, self.links.clone());
        let frame = target(frame, name);
        target(frame, element_name(&self.id))
    }
}

/// The note drawn as one document: the Reader in written spacing, the seat's text area in the
/// hole where its blocks would be. A press on a drawn word opens it there; a press on a task box
/// toggles it; Up and Down ask it where a row's character lies (`SourceProbe`).
fn document(
    id: &ElementId,
    words: SharedString,
    seat: Option<Range<usize>>,
    area: Option<AnyElement>,
    links: &Links,
    from: Option<uuid::Uuid>,
    (state, probe, scroll): (&Entity<NoteState>, &SourceProbe, &ScrollHandle),
) -> AnyElement {
    let id = ElementId::NamedChild(std::sync::Arc::new(id.clone()), "document".into());
    let (pressed, ticked) = (state.clone(), state.clone());
    let mut reader = Markdown::new(id, words)
        .written()
        .full_width()
        .document(from)
        // Its links are Tab stops that come into the note's view.
        .jump_in(scroll)
        .source_probe(probe)
        .on_press_source(move |at, event, window, cx| {
            pressed.update(cx, |state, cx| {
                if let Some(at) = state.drawn(at) {
                    state.pointer_down(Press::Drawn(at), event, window, cx);
                }
            });
        })
        .on_task_press(move |at, window, cx| {
            ticked.update(cx, |state, cx| {
                if let Some(at) = state.drawn(at) {
                    state.task(at, window, cx);
                }
            });
        });
    // A note link goes to the caller by the note it names (the Reader's typed routing); every
    // other link keeps the Reader's own.
    if let Some(on_note) = links.on_note.clone() {
        reader = reader.on_note(move |note, window, cx| on_note(note, window, cx));
    }
    match (seat, area) {
        (Some(seat), Some(area)) => reader.hole(seat, area),
        _ => reader,
    }
    .into_any_element()
}
