//! The pointer in a note: a press places the caret, a drag selects, more clicks take a word or a
//! paragraph, and a file or an entry drops at the caret drawn for it.
use super::field;
use super::state::{Ed, Goal, NoteState};
use crate::gui::theme::Type;
use gpui::{App, Bounds, Context, MouseDownEvent, Pixels, Point, point, px, size};
use gpui_base::input::{SelectionUnitKind as Unit, line_range_at, word_range_at};
use gpui_component::input::TextareaState;
use splat_note_editor::{NoteByte, NoteModel, Selection, Stamped, Toward};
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
    /// The origin, or the place in the nearest cell for a press beside a table.
    at: Point<Pixels>,
    shift: bool,
    clicks: usize,
}

/// Where a press landed: on the note, or on a control drawn in it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Press {
    At,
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

    /// A point belongs to the row that is drawn there. The text area of an empty line beside a
    /// heading is higher than its row, and stands over the rows beside it.
    pub(super) fn off_open_row(&self, y: Pixels) -> bool {
        self.probe.open_row().is_some_and(|row| !row.contains(&y))
    }

    /// The heights at which the text area has the byte.
    pub(super) fn open_heights(&self, cx: &App) -> Option<Range<Pixels>> {
        self.open_seat()?;
        let area = self.input.read(cx).input_bounds();
        let (top, bottom) = (area.top(), area.bottom());
        let row = self.probe.open_row().unwrap_or(top..bottom);
        Some(top.max(row.start)..bottom.min(row.end))
    }

    pub(super) fn in_open_area(&self, position: Point<Pixels>, cx: &App) -> bool {
        let heights = self.open_heights(cx);
        let area = self.input.read(cx).input_bounds();
        heights.is_some_and(|open| open.contains(&position.y)) && area.contains(&position)
    }

    /// The height has a row of the note, or the free place below the last one.
    pub(super) fn beside_rows(&self, y: Pixels) -> bool {
        self.drop_area.top() <= y && y < self.drop_area.bottom()
    }

    fn hit(&self, at: usize) -> Hit {
        let at = self.model.stamp(self.model.byte(at));
        let line_end = false;
        Hit { at, line_end }
    }

    /// A press beside the cells of a table row is in the nearest cell of the row.
    fn in_cell(&self, position: Point<Pixels>, cx: &App) -> Point<Pixels> {
        let open = self.model.active_cell().and(self.model.seat());
        let before = open.zip(self.probe.at(position).and_then(|row| self.now(row)));
        let before = before.map(|(open, row)| row.get()..open.start().get());
        let before = before.and_then(|before| self.model.source().get(before));
        let open = before.filter(|before| !before.contains('\n'));
        let open = open.map(|_| self.input.read(cx).input_bounds());
        self.probe.in_cell(position, open).unwrap_or(position)
    }

    /// The heights of the `drawn` rows, with the open block.
    fn extent(&self, drawn: Option<(Pixels, Pixels)>, cx: &App) -> Option<(Pixels, Pixels)> {
        let open = self.open_heights(cx).map(|open| (open.start, open.end));
        match (drawn, open) {
            (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.max(b.1))),
            (a, b) => a.or(b),
        }
    }

    /// The letter of a closed table cell under a point.
    fn pointed_cell(&self, position: Point<Pixels>) -> Option<Hit> {
        let (_, at) = self.probe.cell(position)?;
        Some(self.hit(self.now(at)?.get()))
    }

    /// The byte of the note under a point: of the open block, else of the drawn block nearest.
    fn pointed(&self, position: Point<Pixels>, cx: &App) -> Option<Hit> {
        let (model, input, column) = (&self.model, self.input.read(cx), self.scroll.bounds());
        let area = self.open_seat().map(|seat| (seat, input.input_bounds()));
        let open = self.open_heights(cx);
        let (top, bottom) = self.extent(self.probe.document_extent(), cx)?;
        if position.y < top {
            return Some(self.hit(self.window().start));
        }
        if position.y >= bottom {
            return Some(self.hit(model.source().len()));
        }
        let (top, bottom) = (top.max(column.top()), bottom.min(column.bottom()));
        let y = position.y.min(bottom - px(0.5)).max(top);
        let position = point(position.x, y);
        let drawn = match self.probe.at(position) {
            Some(at) => Some(self.now(at)?.get()),
            None => None,
        };
        let Some(((seat, bounds), open)) = area.zip(open) else {
            return drawn.map(|at| self.hit(at));
        };
        let beside = open.contains(&y);
        if beside && (model.active_cell().is_none() || bounds.contains(&position)) {
            let (offset, line_end) = input.index_for_mouse_position(position);
            let Hit { at, .. } = self.hit(seat.note(model.input_caret(offset)).get());
            return Some(Hit { at, line_end });
        }
        let (start, end) = (seat.start().get(), seat.end().get());
        Some(self.hit(if y < open.start {
            drawn.map_or(start, |at| at.min(start))
        } else {
            drawn.map_or(end, |at| at.max(end))
        }))
    }

    pub(super) fn holds_drop(&self) -> bool {
        let held = self.held_drop.as_ref();
        held.is_some_and(|held| self.drop_area.contains(&held.at))
    }

    pub(super) fn hold_drop(&mut self, what: Dropped, at: Point<Pixels>, cx: &mut Context<Self>) {
        let was = self.holds_drop();
        self.held_drop = Some(HeldDrop { what, at });
        if was || self.holds_drop() {
            cx.notify();
        }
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
        let (model, line) = (&self.model, self.size.line(Type::Prose));
        let mark = |origin| Bounds::new(origin, size(px(0.), line));
        let Some(hit) = self.pointed(position, cx) else {
            let window = model.window();
            let empty = window.start() == window.end();
            return empty.then(|| (window.start(), mark(self.origin)));
        };
        if let Some((at, caret)) = self.probe.cell_caret(position) {
            return Some((self.now(at)?, mark(caret)));
        }
        let at = *model.read(&hit.at)?;
        if let Some(offset) = self.open_seat().and_then(|seat| seat.seat(at)) {
            let (offset, input) = (model.shown(offset), self.input.read(cx));
            // The end of a wrapped row has the byte of the next row's start.
            if hit.line_end
                && let Some(last) = model.display()?.text[..offset].chars().next_back()
                && let Some(last) = input.range_to_bounds(&(offset - last.len_utf8()..offset))
            {
                let end = point(last.left().max(last.right()), last.top());
                return Some((at, Bounds::new(end, size(px(0.), input.line_height()?))));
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
}

impl Ed<'_, '_> {
    pub(super) fn pointer_down(&mut self, press: Press, event: &MouseDownEvent) {
        let origin = event.position;
        // The innermost part that a press is on takes it.
        if matches!(self.pointer, Pointer::Pressed(held) if held.origin == origin) {
            return;
        }
        // A double click belongs to what took its first press: a menu item that opened this note.
        if event.click_count > 1 && !self.took_press {
            return super::claim_press(self.window, self.cx);
        }
        if self.model.dragging() {
            self.settle();
        }
        if press != Press::Control {
            self.commit();
        }
        self.pointer = Pointer::Idle;
        self.escape_armed = false;
        self.menu = None;
        // The first click can open a block and move the words: a second click at the same place of
        // the content is on the same byte.
        let place = origin - self.origin;
        let again = self.last_click.take().filter(|_| event.click_count > 1);
        let again = again.filter(|(at, _)| !field::past_slop(*at, place));
        let again = again.and_then(|(_, at)| self.model.read(&at).copied());
        let clicks = again.map_or(1, |_| event.click_count);
        let at = self.in_cell(origin, self.cx);
        let hit = match again {
            Some(at) => Some(self.hit(at.get())),
            None => {
                let cell = self.pointed_cell(at);
                cell.or_else(|| self.pointed(at, self.cx))
            }
        };
        let mut hit = hit.unwrap_or_else(|| self.hit(self.model.source().len()));
        if press != Press::Control {
            self.settle();
        }
        let Some(byte) = self.model.carry(&hit.at) else {
            return;
        };
        let shift = event.modifiers.shift;
        let grip = self.model.stamp(grip(&self.model, byte, clicks, shift));
        hit.at = self.model.stamp(byte);
        if press != Press::Control {
            self.keyboard_to_note();
            self.area(|input, _, cx| input.pause_blink_cursor(cx));
        }
        self.pointer = Pointer::Pressed(Held {
            press,
            grip,
            hit,
            origin,
            at,
            shift,
            clicks,
        });
    }

    pub(super) fn pointer_moved(&mut self, position: Point<Pixels>, held: bool) {
        match self.pointer {
            Pointer::Idle => {}
            _ if !held => {
                self.pointer_up(position);
            }
            Pointer::Pressed(held) if !field::past_slop(held.origin, position) => {}
            Pointer::Pressed(Held { grip, .. }) => {
                self.drag_to(grip, position, None);
                self.keyboard_to_note();
            }
            Pointer::Dragging { grip, frame, .. } => self.drag_to(grip, position, frame),
        }
    }

    /// `true`: the release ended a selection by the pointer.
    pub(super) fn pointer_up(&mut self, position: Point<Pixels>) -> bool {
        self.took_press = match self.pointer {
            Pointer::Idle => false,
            Pointer::Pressed(held) => held.press != Press::Control,
            Pointer::Dragging { .. } => true,
        };
        match self.pointer {
            Pointer::Idle => false,
            Pointer::Pressed(held) => {
                self.pointer = Pointer::Idle;
                self.click(held);
                false
            }
            Pointer::Dragging { grip, .. } => {
                self.drag_to(grip, position, None);
                self.settle();
                true
            }
        }
    }

    fn click(&mut self, held: Held) {
        let origin = held.origin - self.origin;
        self.last_click = Some((origin, held.hit.at));
        let place = held.clicks == 1 && !held.shift;
        if held.press == Press::Control {
            return;
        }
        let in_input = self.in_open_area(held.at, self.cx);
        let cell = self.probe.cell(held.at);
        let cell = cell.and_then(|(cell, at)| Some((self.now_cell(cell)?, self.now(at)?)));
        let pointer = (held.clicks == 1).then_some(held.hit);
        let clicked = self.dm_at(pointer, |model| {
            let selection = model.read(&held.grip)?.selection;
            let at = model.carry(&held.hit.at)?;
            if !place {
                model.set_selection(selection);
            } else if in_input && model.fresh_line().is_some() {
            } else if let Some((cell, offset)) = cell
                && model.open_cell(cell, offset.get())
            {
                return Some(model.stamp(offset));
            } else if selection.head == model.window().end()
                && let Some(line) = model.line_under_table()
            {
                model.open_line(line);
            } else {
                model.set_typing_caret(selection.head);
            }
            Some(model.stamp(at))
        });
        self.last_click = clicked.map(|at| (origin, at));
        self.reveal = None;
        self.keyboard_to_note();
    }

    fn drag_to(&mut self, grip: Stamped<Grip>, at: Point<Pixels>, frame: Option<Instant>) {
        let before = (self.model.revision(), self.model.selection());
        // A drag that starts in the open cell stays in it.
        let open = self.model.active_cell().and(self.model.seat());
        let anchor = self.model.read(&grip).map(|grip| grip.selection.anchor);
        let own = open
            .zip(anchor)
            .is_some_and(|(cell, at)| cell.seat(at).is_some());
        let cell = self.pointed_cell(at).filter(|_| !own);
        let hit = cell.or_else(|| self.pointed(at, self.cx));
        let head = hit.and_then(|hit| self.model.carry(&hit.at));
        if hold_to(&mut self.model, &grip, head).is_none() {
            return self.cancel_pointer();
        }
        self.show(before, hit);
        self.reveal = None;
        let scrolled = self.scroll.offset().y;
        self.pointer = Pointer::Dragging {
            grip,
            at,
            scrolled,
            frame,
        };
        self.cx.notify();
    }

    pub(super) fn cancel_pointer(&mut self) {
        self.last_click = None;
        // A note that is not drawn sees no release, so its answer ends with the keyboard.
        self.took_press = false;
        if !self.selecting() {
            return;
        }
        self.end_drag();
        self.pointer = Pointer::Idle;
        self.s.probe.let_go(self.cx);
    }

    /// Puts the caret at a point of the page that Page Up or Page Down gave, as a click does. Above
    /// or below the rows, it goes in the first or the last one.
    fn turn_page(&mut self) {
        let at = self.turned.take();
        let at = at.and_then(|at| self.model.read(&at).copied());
        let rows = self.extent(self.probe.rows_extent(), self.cx);
        let Some((at, (top, bottom))) = at.zip(rows) else {
            return;
        };
        let at = point(at.x, at.y.min(bottom - px(0.5)).max(top));
        let press = MouseDownEvent {
            position: at,
            click_count: 1,
            ..Default::default()
        };
        self.pointer_down(Press::At, &press);
        self.pointer_up(at);
        self.last_click = None;
        if let Some(now) = self.model.selection() {
            let (x, back) = (at.x, (now.head, Toward::End));
            let at = self.model.stamp(Some(now));
            self.goal = Some(Goal { x, at, back });
        }
    }

    /// Each painted frame: where the note is, the caret of a drop or of a new page, and the
    /// scroll of a drag past the column's edge.
    pub(super) fn painted_frame(&mut self, bounds: Bounds<Pixels>) {
        self.origin = bounds.origin;
        self.drop_area = bounds.intersect(&self.window.content_mask().bounds);
        if self.turned.is_some() {
            self.cx.defer_in(self.window, |s, window, cx| {
                Ed { s, window, cx }.turn_page();
            });
        }
        if let Some(held) = self.held_drop.as_ref().filter(|_| self.holds_drop())
            && let Some((_, caret)) = self.drop_target(held.at, self.cx)
        {
            field::paint_caret(caret, self.s.drop_area, self.window);
        }
        let (now, offset) = (self.cx.background_executor().now(), self.scroll.offset());
        let (column, lowest) = (self.scroll.bounds(), -self.scroll.max_offset().y);
        let Pointer::Dragging {
            grip,
            at,
            scrolled,
            frame,
        } = &mut self.s.pointer
        else {
            return;
        };
        let last = frame.take();
        if let Some(delta) = gpui_base::AutoScroll::compute_delta(at.y, column) {
            let since = last.map_or(Duration::ZERO, |last| now.saturating_duration_since(last));
            let steps = since.min(Duration::from_millis(50)).as_secs_f32() / 0.016;
            if (delta > px(0.) && offset.y > lowest) || (delta < px(0.) && offset.y < px(0.)) {
                let y = (offset.y - delta * steps).clamp(lowest, px(0.));
                self.s.scroll.set_offset(point(offset.x, y));
                *frame = Some(now);
                self.window.request_animation_frame();
            }
        }
        if *scrolled != offset.y {
            let (grip, at, frame) = (*grip, *at, *frame);
            self.cx.defer_in(self.window, move |s, window, cx| {
                if matches!(s.pointer, Pointer::Dragging { .. }) {
                    Ed { s, window, cx }.drag_to(grip, at, frame);
                }
            });
        }
    }

    pub(super) fn drop_held(&mut self, position: Point<Pixels>) {
        let Some(held) = self.held_drop.take() else {
            return;
        };
        self.land();
        let target = self.drop_target(position, self.cx);
        self.settle();
        self.cx.notify();
        let Some((at, _)) = target else {
            self.picker.refused = Some("The note changed. Drop it again.".to_owned());
            return;
        };
        let place = self.model.drop_place(at);
        match held.what {
            Dropped::Files(paths) => {
                let files = paths.paths().iter().cloned();
                self.attach_at(place, files.map(super::NewImage::File).collect());
            }
            Dropped::Entry(entry) => self.drop_entry(&entry, place),
        }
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
    let (selection, unit) = (Selection { anchor, head: at }, None);
    Grip { selection, unit }
}

fn hold_to(model: &mut NoteModel, grip: &Stamped<Grip>, head: Option<NoteByte>) -> Option<()> {
    let grip = *model.read(grip)?;
    let held = model.selection().filter(|_| model.dragging());
    let mut held = held.unwrap_or(grip.selection);
    if let Some(head) = head {
        let original = grip.unit.map(|_| grip.selection.range());
        let offset = match (grip.unit, &original) {
            (Some(unit), Some(range)) => unit.snap(range.clone(), head.get(), |at| {
                unit_range(unit, model, model.byte(at))
            }),
            _ => head.get(),
        };
        let (range, reversed) =
            TextareaState::extend_selection_range(held.range(), held.reversed(), offset, original);
        held = model.select(range, reversed);
    }
    model.hold(held.anchor, held.head);
    Some(())
}
