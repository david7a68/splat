//! The pointer in a note: a press places the caret, a drag selects, more clicks take a word or a
//! paragraph, and a file or an entry drops at the caret drawn for it.
use super::field;
use super::state::NoteState;
use crate::gui::theme::{Type, TypeFace as _};
use gpui::{App, Bounds, Context, Entity, MouseDownEvent, Pixels, Point, Window, point, px, size};
use gpui_base::input::{SelectionUnitKind as Unit, line_range_at, word_range_at};
use gpui_component::input::TextareaState;
use splat_content_ui::note_editor::{NoteByte, NoteModel, Selection, Stamped};
use std::ops::Range;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub(super) enum Pointer {
    Idle,
    Pressed(Held),
    Dragging {
        grip: Stamped<Grip>,
        at: Point<Pixels>,
        scrolled: Pixels,
        frame: Option<Instant>,
    },
}

#[derive(Clone, Copy)]
pub(super) struct Held {
    press: Press,
    grip: Stamped<Grip>,
    hit: Hit,
    origin: Point<Pixels>,
    shift: bool,
    clicks: usize,
}

/// Where a press landed: on the note's words, below them, or on a control drawn in them.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Press {
    At,
    End,
    Control,
}

/// What a drag extends: the selection at the press, by whole words or lines after more clicks.
#[derive(Clone, Copy)]
pub(super) struct Grip {
    selection: Selection,
    unit: Option<Unit>,
}

#[derive(Clone, Copy)]
pub(super) struct Hit {
    pub at: Stamped<NoteByte>,
    pub line_end: bool,
}

#[derive(Clone)]
pub(super) struct HeldDrop {
    pub what: Dropped,
    pub at: Point<Pixels>,
}

#[derive(Clone)]
pub(super) enum Dropped {
    Files(gpui::ExternalPaths),
    Entry(crate::gui::kit::drag::Entry),
}

impl NoteState {
    pub(super) fn selecting(&self) -> bool {
        !matches!(self.pointer, Pointer::Idle)
    }

    pub(super) fn pointer_down(
        &mut self,
        press: Press,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Pointer::Pressed(held) = self.pointer
            && press == Press::Control
            && held.origin == event.position
        {
            return;
        }
        self.end_hold(window, cx);
        self.pointer = Pointer::Idle;
        self.escape_armed = false;
        self.menu = None;
        // The first click can open a block and move the words: a second click is on the same byte.
        let again = self.last_click.take().filter(|_| event.click_count > 1);
        let again = again.filter(|at| self.model.read(at).is_some());
        let clicks = again.map_or(1, |_| event.click_count);
        let hit = match (again, press) {
            (Some(at), _) => Some(self.hit(self.model.read(&at).map_or(0, |at| at.get()))),
            (None, Press::End) => Some(self.hit(self.model.source().len())),
            (None, _) => self.pointed(event.position, cx),
        };
        let Some(mut hit) = hit else { return };
        if press != Press::Control {
            self.dm(window, cx, |_, _, _| ());
        }
        let shift = event.modifiers.shift;
        let Some(at) = self.model.carry(&hit.at) else {
            return;
        };
        let grip = self.model.stamp(grip(&self.model, at, clicks, shift));
        hit.at = self.model.stamp(at);
        if press != Press::Control {
            self.keyboard_to_note(window, cx);
            self.input
                .update(cx, |input, cx| input.pause_blink_cursor(cx));
        }
        let origin = event.position;
        self.pointer = Pointer::Pressed(Held {
            press,
            grip,
            hit,
            origin,
            shift,
            clicks,
        });
    }

    pub(super) fn pointer_moved(
        &mut self,
        position: Point<Pixels>,
        held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.pointer {
            Pointer::Idle => {}
            _ if !held => {
                self.pointer_up(position, window, cx);
            }
            Pointer::Pressed(held) if !field::past_slop(held.origin, position) => {}
            Pointer::Pressed(Held { grip, .. }) => {
                self.drag_to(grip, position, None, window, cx);
                self.keyboard_to_note(window, cx);
            }
            Pointer::Dragging { grip, frame, .. } => {
                self.drag_to(grip, position, frame, window, cx);
            }
        }
    }

    /// `true`: the release ended a selection by the pointer.
    pub(super) fn pointer_up(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match self.pointer {
            Pointer::Idle => false,
            Pointer::Pressed(held) => {
                self.pointer = Pointer::Idle;
                self.click(held, window, cx);
                false
            }
            Pointer::Dragging { grip, .. } => {
                self.drag_to(grip, position, None, window, cx);
                self.end_hold(window, cx);
                true
            }
        }
    }

    fn click(&mut self, held: Held, window: &mut Window, cx: &mut Context<Self>) {
        self.last_click = Some(held.hit.at);
        if held.press == Press::Control {
            return;
        }
        let place = held.clicks == 1 && !held.shift;
        let cell = self.probe.cell(held.origin);
        let in_input = self.in_open_area(held.origin, cx);
        if held.press == Press::At
            && place
            && !in_input
            && cell.is_none()
            && self.probe.on_cell_row(held.origin)
        {
            return;
        }
        let pointer = (held.clicks == 1).then_some(held.hit);
        self.last_click = self.dm_at(pointer, window, cx, |model, _, _| {
            let selection = model.read(&held.grip)?.selection;
            let at = model.carry(&held.hit.at)?;
            if !place {
                model.set_selection(selection);
            } else if in_input && model.fresh_line().is_some() {
            } else if let Some((cell, offset)) = cell
                && model.open_cell(cell, offset)
            {
                return Some(model.stamp(model.byte(offset)));
            } else {
                model.set_typing_caret(selection.head);
            }
            Some(model.stamp(at))
        });
        self.reveal = None;
        self.keyboard_to_note(window, cx);
    }

    fn drag_to(
        &mut self,
        grip: Stamped<Grip>,
        at: Point<Pixels>,
        frame: Option<Instant>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = (self.model.revision(), self.model.selection());
        let hit = self.pointed(at, cx);
        let head = hit.and_then(|hit| self.model.carry(&hit.at));
        if hold_to(&mut self.model, &grip, head).is_none() {
            return self.cancel_pointer(window, cx);
        }
        self.show(before, hit, window, cx);
        self.reveal = None;
        let scrolled = self.scroll.offset().y;
        self.pointer = Pointer::Dragging {
            grip,
            at,
            scrolled,
            frame,
        };
        cx.notify();
    }

    /// Ends a selection by the pointer where it is, and opens the blocks it touches.
    pub(super) fn end_hold(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pointer = Pointer::Idle;
        if self.model.holding() {
            self.dm(window, cx, |_, _, _| ());
            self.remember_drag_folds();
            self.keyboard_to_note(window, cx);
        }
    }

    pub(super) fn cancel_pointer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.last_click = None;
        if !self.selecting() {
            return;
        }
        self.pointer = Pointer::Idle;
        if self.model.holding() {
            self.dm(window, cx, |_, _, _| ());
            self.remember_drag_folds();
        }
        self.probe.let_go(cx);
    }

    /// Each painted frame: where the note is, the caret of a drop, and the scroll of a drag past
    /// the column's edge.
    pub(super) fn painted_frame(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.origin = bounds.origin;
        self.drop_area = bounds.intersect(&window.content_mask().bounds);
        if let Some(held) = self.held_drop.as_ref().filter(|_| self.holds_drop())
            && let Some((_, caret)) = self.drop_target(held.at, cx)
        {
            field::paint_caret(caret, self.drop_area, window);
        }
        let Pointer::Dragging {
            grip,
            at,
            scrolled,
            frame,
        } = &mut self.pointer
        else {
            return;
        };
        let (now, offset) = (cx.background_executor().now(), self.scroll.offset());
        let last = frame.take();
        if let Some(delta) = gpui_base::AutoScroll::compute_delta(at.y, self.scroll.bounds()) {
            let since = last.map_or(Duration::ZERO, |last| now.saturating_duration_since(last));
            let steps = since.min(Duration::from_millis(50)).as_secs_f32() / 0.016;
            let lowest = -self.scroll.max_offset().y;
            if (delta > px(0.) && offset.y > lowest) || (delta < px(0.) && offset.y < px(0.)) {
                let y = (offset.y - delta * steps).clamp(lowest, px(0.));
                self.scroll.set_offset(point(offset.x, y));
                *frame = Some(now);
                window.request_animation_frame();
            }
        }
        if *scrolled != offset.y {
            let (grip, at, frame) = (*grip, *at, *frame);
            cx.defer_in(window, move |state, window, cx| {
                if matches!(state.pointer, Pointer::Dragging { .. }) {
                    state.drag_to(grip, at, frame, window, cx);
                }
            });
        }
    }

    pub(super) fn in_open_area(&self, position: Point<Pixels>, cx: &App) -> bool {
        let bounds = self.input.read(cx).input_bounds();
        self.model.seat().is_some() && bounds.contains(&position)
    }

    fn hit(&self, at: usize) -> Hit {
        let at = self.model.stamp(self.model.byte(at));
        let line_end = false;
        Hit { at, line_end }
    }

    /// The byte of the note under a point: of the open block, else of the drawn block nearest.
    pub(super) fn pointed(&self, position: Point<Pixels>, cx: &App) -> Option<Hit> {
        let (model, input, column) = (&self.model, self.input.read(cx), self.scroll.bounds());
        let area = model.seat().map(|seat| (seat, input.input_bounds()));
        let drawn = self.probe.document_extent();
        let open = area.map(|(_, area)| (area.top(), area.bottom()));
        let (top, bottom) = match (drawn, open) {
            (Some(a), Some(b)) => (a.0.min(b.0), a.1.max(b.1)),
            (a, b) => a.or(b)?,
        };
        if position.y < top {
            return Some(self.hit(self.window().start));
        }
        if position.y >= bottom {
            return Some(self.hit(model.source().len()));
        }
        let (top, bottom) = (top.max(column.top()), bottom.min(column.bottom()));
        let y = if top < bottom {
            position.y.clamp(top, bottom - px(0.5))
        } else {
            position.y
        };
        let position = point(position.x, y);
        let Some((seat, bounds)) = area else {
            return self.probe.at(position).map(|at| self.hit(at));
        };
        if bounds.top() <= y
            && y < bounds.bottom()
            && (model.active_cell().is_none() || bounds.contains(&position))
        {
            let (offset, line_end) = input.index_for_mouse_position(position);
            let at = seat.note(model.input_caret(offset)).get();
            return Some(Hit {
                line_end,
                ..self.hit(at)
            });
        }
        let at = self.probe.at(position);
        Some(self.hit(if y < bounds.top() {
            let start = seat.start().get();
            at.map_or(start, |at| at.min(start))
        } else {
            let end = seat.end().get();
            at.map_or(end, |at| at.max(end))
        }))
    }

    pub(super) fn hold_drop(
        &mut self,
        what: Dropped,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let was_over = self.holds_drop();
        self.held_drop = Some(HeldDrop { what, at });
        if was_over || self.holds_drop() {
            cx.notify();
        }
    }

    pub(super) fn holds_drop(&self) -> bool {
        let held = self.held_drop.as_ref();
        held.is_some_and(|held| self.drop_area.contains(&held.at))
    }

    pub(super) fn drops_at(&self, at: Point<Pixels>) -> bool {
        self.held_drop.is_some() && self.drop_area.contains(&at)
    }

    /// The note's byte for a drop at a point, and the caret to draw there.
    pub(super) fn drop_target(
        &self,
        position: Point<Pixels>,
        cx: &App,
    ) -> Option<(NoteByte, Bounds<Pixels>)> {
        let (model, line) = (&self.model, Type::Prose.line_px());
        let mark = |origin| Bounds::new(origin, size(px(0.), line));
        let Some(hit) = self.pointed(position, cx) else {
            let window = model.window();
            return (window.start() == window.end())
                .then(|| (window.start(), mark(self.origin)));
        };
        if let Some((at, caret)) = self.probe.cell_caret(position) {
            return Some((model.byte(at), mark(caret)));
        }
        let at = *model.read(&hit.at)?;
        if let Some(offset) = model.seat().and_then(|seat| seat.seat(at)) {
            let (offset, input) = (model.shown(offset), self.input.read(cx));
            if hit.line_end
                && let Some(last) = model.display()?.text[..offset].chars().next_back()
                && let Some(mut last) = input.range_to_bounds(&(offset - last.len_utf8()..offset))
            {
                last.origin.x = last.right();
                return Some((at, last));
            }
            if let Some(caret) = input.range_to_bounds(&(offset..offset)) {
                return Some((at, caret));
            }
        }
        let origin = self.probe.point(at.get()).unwrap_or_else(|| {
            let extent = self.probe.document_extent();
            let y = extent.map_or(self.origin.y, |(top, bottom)| {
                position.y.clamp(top, (bottom - line).max(top))
            });
            point(self.origin.x, y)
        });
        Some((at, mark(origin)))
    }

    /// A release over the editor drops what it holds there.
    pub(super) fn drop_held(
        state: &Entity<Self>,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        state.update(cx, |state, cx| {
            let Some(held) = state.held_drop.take() else {
                return;
            };
            state.dm(window, cx, |_, _, _| ());
            cx.notify();
            let Some((at, _)) = state.drop_target(position, cx) else {
                state.picker.refused = Some("The note changed. Drop it again.".to_owned());
                return;
            };
            let place = state.model.drop_place(at);
            match held.what {
                Dropped::Files(paths) => {
                    let files = paths.paths().iter().cloned();
                    let images = files.map(super::NewImage::File).collect();
                    state.attach_at(place, images, window, cx);
                }
                Dropped::Entry(entry) => state.drop_entry(&entry, place, window, cx),
            }
        });
    }
}

fn unit_range(unit: Unit, model: &NoteModel, at: NoteByte) -> Option<Range<usize>> {
    let block = model.press_text(at);
    let open = model.seat().is_some_and(|seat| seat.range() == block);
    let map = model.projection().filter(|_| open);
    let text = map.map_or(&model.source()[block.clone()], |map| map.text());
    let source = at.get() - block.start;
    let offset = map.map_or(source, |map| map.shown(source));
    let found = match unit {
        Unit::Word if offset == text.len() && at.get() < model.source().len() => offset..offset,
        Unit::Word => word_range_at(text, offset)?,
        Unit::Line => line_range_at(text, offset),
    };
    let range = match map {
        Some(_) if found.is_empty() => source..source,
        Some(map) => map.source(found.start, false)..map.source(found.end, true),
        None => found,
    };
    Some(range.start + block.start..range.end + block.start)
}

fn grip(model: &NoteModel, at: NoteByte, clicks: usize, shift: bool) -> Grip {
    let unit = match clicks {
        1 => None,
        2 => Some(Unit::Word),
        _ => Some(Unit::Line),
    };
    if let Some(unit) = unit
        && let Some(range) = unit_range(unit, model, at)
    {
        let (selection, unit) = (model.select(range, false), Some(unit));
        return Grip { selection, unit };
    }
    let anchor = match model.selection().filter(|_| shift) {
        Some(selection) => selection.anchor,
        None if shift => model.window().start(),
        None => at,
    };
    let selection = Selection { anchor, head: at };
    Grip {
        selection,
        unit: None,
    }
}

fn hold_to(model: &mut NoteModel, grip: &Stamped<Grip>, head: Option<NoteByte>) -> Option<()> {
    let grip = *model.read(grip)?;
    let held = model.selection().filter(|_| model.holding());
    let mut held = held.unwrap_or(grip.selection);
    if let Some(head) = head {
        let original = grip.unit.map(|_| grip.selection.range());
        let offset = match (grip.unit, &original) {
            (Some(unit), Some(range)) => unit.snap(range.clone(), head.get(), |at| {
                unit_range(unit, model, model.byte(at))
            }),
            _ => head.get(),
        };
        let (range, reversed) = TextareaState::extend_selection_range(
            held.range(),
            held.reversed(),
            offset,
            original,
        );
        held = model.select(range, reversed);
    }
    model.hold(held.anchor, held.head);
    Some(())
}
