//! One editor's state. `take` reads the text area into the model and `sync` shows the model in
//! the text area. Every act of the DM goes through `edit`, which ends a composition and a drag first.
use super::field;
use super::pointer::{Hit, Pointer};
use super::{Host, NoteEditor, NoteRead};
use crate::gui::kit::markdown::{
    HeadingFolds, LinkTarget, SourceProbe, found, heading_type, table,
};
use crate::gui::kit::markdown_source;
use crate::gui::theme::{S, Type, TypeFace as _, XS, colors};
use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, Entity, EntityInputHandler as _,
    FocusHandle, Focusable as _, Pixels, Point, ScrollHandle, SharedString, Subscription, Window,
    div, point, prelude::*, px,
};
use gpui_component::input::{InputEvent, TextareaState};
use splat_content_ui::note_editor::history::{
    self, BodyRevision, Change, Edit, Joining, Placement, Snapshot,
};
use splat_content_ui::note_editor::table::Cell;
use splat_content_ui::note_editor::{
    BlockKind, FreshLine, Managed, NoteByte, NoteModel, Revision, Seat, Selection, Stamped, Taken,
    Toward, ViewSelection,
};
use std::ops::{Deref, DerefMut, Range};
use std::rc::Rc;
use std::time::Instant;

/// What a waiting act was offered for: it runs only while this still holds.
pub(super) type Target = Stamped<(Option<Selection>, Option<Cell>, bool)>;

pub(super) fn target(model: &NoteModel) -> Target {
    model.stamp((model.selection(), model.active_cell(), model.is_source()))
}

pub(super) const LINK_HINT: &str = "Click to edit. Ctrl+click or Ctrl+Enter to open the link.";

pub(super) const CHOOSE_HINT: &str = "Ctrl+click or Ctrl+Enter to choose a destination.";

/// The column that Up and Down keep, for the selection that the last step gave.
#[derive(Clone, Copy)]
pub(super) struct Goal {
    pub x: Pixels,
    pub at: Stamped<Option<Selection>>,
    /// Where the last step came from, and its way. A step back goes to the same byte.
    pub back: (NoteByte, Toward),
}

#[derive(Clone, Copy)]
pub(super) enum Reveal {
    /// The byte's line stays this far below the column's top.
    Keep(usize, Pixels),
    Nearest,
}

pub(super) struct Frame {
    pub ty: Type,
    pub line: Pixels,
    pub hole: Option<Range<usize>>,
    pub tables: table::Editor,
    pub headings: HeadingFolds,
}

pub struct NoteState {
    pub(super) model: NoteModel,
    pub(super) input: Entity<TextareaState>,
    placeholder: SharedString,
    placeholder_shown: bool,
    composed: bool,
    seated: Option<(Seat, Revision)>,
    styled: SharedString,
    pub(super) skip_spelling: Vec<Range<usize>>,
    shown_links: Vec<(Range<usize>, LinkTarget)>,
    prose: Type,
    pub(super) rules: Rc<Vec<usize>>,
    pub(super) words: SharedString,
    pub(super) reveal: Option<Reveal>,
    pub(super) edits: Vec<Edit>,
    pub(super) host: Host,
    pub(super) cache: Option<BodyRevision>,
    pub(super) asked: Option<BodyRevision>,
    flush_waits: bool,
    passage: Option<(Target, Range<usize>, Instant)>,
    pub(super) search: crate::gui::kit::FindHandle,
    pub(super) hint: Option<Stamped<(Selection, &'static str)>>,
    pub(super) focus: FocusHandle,
    pub(super) pointer: Pointer,
    /// Where the last click was in the note's content, and its byte.
    pub(super) last_click: Option<(Point<Pixels>, Stamped<NoteByte>)>,
    pub(super) goal: Option<Goal>,
    pub(super) painted: Option<Stamped<(Option<Seat>, Option<Selection>)>>,
    pub(super) probe: SourceProbe,
    pub(super) scroll: ScrollHandle,
    pub(super) origin: Point<Pixels>,
    pub(super) drop_area: Bounds<Pixels>,
    pub(super) held_drop: Option<super::pointer::HeldDrop>,
    pub(super) picker: super::links::Links,
    pub(super) marks: crate::gui::kit::spelling::Marks,
    pub(super) menu: Option<super::spelling::Popup>,
    pub(super) folded: super::folds::Kept,
    pub(super) escape_armed: bool,
    fitted: Option<Type>,
    refit: bool,
    _subscriptions: [Subscription; 5],
}

/// The state with its window, for the length of one event.
pub(super) struct Ed<'a, 'b> {
    pub s: &'a mut NoteState,
    pub window: &'a mut Window,
    pub cx: &'a mut Context<'b, NoteState>,
}

impl Deref for Ed<'_, '_> {
    type Target = NoteState;
    fn deref(&self) -> &NoteState {
        self.s
    }
}

impl DerefMut for Ed<'_, '_> {
    fn deref_mut(&mut self) -> &mut NoteState {
        self.s
    }
}

/// Runs an act of the DM. A composition and a drag end first, so the act reads its places in the
/// words as they are now.
pub(super) fn edit<R>(
    state: &Entity<NoteState>,
    window: &mut Window,
    cx: &mut App,
    act: impl FnOnce(&mut Ed) -> R,
) -> R {
    event(state, window, cx, |ed| {
        ed.settle();
        act(ed)
    })
}

/// Runs an event in which a composition or a drag can go on. Then it sends the edits to the draft
/// and checks the link picker.
pub(super) fn event<R>(
    state: &Entity<NoteState>,
    window: &mut Window,
    cx: &mut App,
    act: impl FnOnce(&mut Ed) -> R,
) -> R {
    state.update(cx, |state, cx| state.event(window, cx, act))
}

/// Runs an act of the host. Its edits go to the draft at the end of the event.
pub(super) fn host<R>(
    state: &Entity<NoteState>,
    window: &mut Window,
    cx: &mut App,
    act: impl FnOnce(&mut Ed) -> R,
) -> R {
    state.update(cx, |s, cx| {
        let mut ed = Ed { s, window, cx };
        let result = act(&mut ed);
        ed.defer_flush();
        result
    })
}

impl NoteState {
    pub(super) fn new(
        placeholder: SharedString,
        model: NoteModel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, usize::MAX));
        let focus = cx.focus_handle().tab_stop(true);
        let _subscriptions = [
            cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
                InputEvent::Change => this.event(window, cx, |ed| ed.text_area(true)),
                InputEvent::Blur => this.event(window, cx, |ed| ed.left(ed.model.holding())),
                _ => {}
            }),
            cx.observe_in(&input, window, |this, _, window, cx| {
                this.event(window, cx, |ed| ed.text_area(false));
            }),
            cx.on_focus(&focus, window, |this, window, cx| {
                if this.model.seat().is_some() || !this.selecting() {
                    this.event(window, cx, |ed| ed.open_with_keyboard());
                }
            }),
            cx.on_focus_out(&focus, window, |this, _, window, cx| {
                this.escape_armed = false;
                this.event(window, cx, |ed| {
                    ed.left(true);
                    ed.links_close();
                });
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    this.event(window, cx, |ed| ed.cancel_pointer());
                }
            }),
        ];
        Self {
            model,
            input,
            placeholder,
            placeholder_shown: false,
            composed: false,
            seated: None,
            styled: SharedString::default(),
            skip_spelling: Vec::new(),
            shown_links: Vec::new(),
            prose: Type::Prose,
            rules: Rc::default(),
            words: SharedString::default(),
            reveal: None,
            edits: Vec::new(),
            host: Host::default(),
            cache: None,
            asked: None,
            flush_waits: false,
            passage: None,
            search: Default::default(),
            hint: None,
            focus,
            pointer: Pointer::Idle,
            last_click: None,
            goal: None,
            painted: None,
            probe: SourceProbe::default(),
            scroll: ScrollHandle::new(),
            origin: Point::default(),
            drop_area: Default::default(),
            held_drop: None,
            picker: Default::default(),
            marks: Default::default(),
            menu: None,
            folded: Default::default(),
            escape_armed: false,
            fitted: None,
            refit: false,
            _subscriptions,
        }
    }

    pub(super) fn event<R>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut Ed) -> R,
    ) -> R {
        let mut ed = Ed {
            s: self,
            window,
            cx,
        };
        let result = act(&mut ed);
        ed.flush();
        ed.links_check();
        result
    }

    fn in_text_area(&self, cx: &App) -> (SharedString, ViewSelection) {
        let input = self.input.read(cx);
        let selection = ViewSelection::of(input.selected_range(), input.is_selection_reversed());
        (input.value(), selection)
    }

    pub(super) fn insert(model: &mut NoteModel, words: &str) -> Option<Edit> {
        model.cancel_style();
        let view = model.display()?;
        let range = view.selection.range();
        let end = range.start + words.len();
        let mut text = view.text.to_owned();
        text.replace_range(range.clone(), words);
        let taken = model.take_display(&text, ViewSelection::of(end..end, false), Some(range));
        let Taken::Edited(mut edit) = taken else {
            return None;
        };
        edit.joining = Joining::Alone;
        Some(edit)
    }

    pub(super) fn edited(&mut self, edit: Option<Edit>) -> bool {
        let made = edit.is_some();
        self.edits.extend(edit);
        made
    }

    pub(super) fn window(&self) -> Range<usize> {
        let window = self.model.window();
        window.start().get()..window.end().get()
    }

    fn seat_type(&self) -> (Type, Pixels) {
        let ty = match (self.model.active_cell(), self.model.seat_kind()) {
            (Some(Cell { row: 0, .. }), _) => Type::StatLabel,
            (Some(_), _) => Type::Stat,
            (_, Some(BlockKind::Heading(level))) => {
                let level = pulldown_cmark::HeadingLevel::try_from(level as usize);
                level.map_or(Type::Prose, |level| heading_type(level, false))
            }
            (_, Some(BlockKind::Table)) => Type::Mono,
            (_, Some(BlockKind::Code)) => return (Type::Mono, Type::Prose.line_px()),
            _ => self.prose,
        };
        (ty, ty.line_px())
    }

    fn hole(&self) -> Option<Range<usize>> {
        let (model, source) = (&self.model, self.model.source());
        let seat = model.seat()?.range();
        let Range { start, end } = model.active_table().unwrap_or(seat);
        let fresh = model
            .fresh_line()
            .is_some_and(|line| line.before.is_empty());
        Some(if fresh && source[..start].ends_with("\n\n") {
            start - 1..end
        } else {
            start..end + usize::from(start < end && source[..end].ends_with('\n'))
        })
    }

    pub(super) fn read(&self) -> NoteRead {
        let model = &self.model;
        let selection = model.selection().unwrap_or_else(|| model.caret(0));
        NoteRead {
            words: self.words.clone(),
            selection: selection.range(),
            reversed: selection.reversed(),
            revision: self.cache.filter(|_| self.edits.is_empty()),
        }
    }

    pub(super) fn source_byte(&self, byte: usize) -> Option<usize> {
        let map = self.model.projection();
        let local = map.map_or(byte, |map| map.source(byte, false));
        let at = self.model.seat()?.start().get() + local;
        Some(self.model.byte(at).get())
    }

    /// Where a byte of the drawn words is in the words now. It is the only way from a place on
    /// screen to a place in the note.
    pub(super) fn now(&self, at: usize) -> Option<NoteByte> {
        let model = &self.model;
        model.carry(&model.drawn(self.painted.as_ref()?, at))
    }

    pub(super) fn now_range(&self, range: &Range<usize>) -> Option<Range<usize>> {
        let now = self.now(range.start)?.get()..self.now(range.end)?.get();
        (now.len() == range.len()).then_some(now)
    }

    pub(super) fn now_cell(&self, cell: Cell) -> Option<Cell> {
        let table = self.now(cell.table)?.get();
        Some(Cell { table, ..cell })
    }

    pub(super) fn source_link(&self, at: usize, cx: &App) -> Option<LinkTarget> {
        markdown_source::link_at(self.model.source(), at, self.host.links.from.as_ref(), cx)
    }

    pub(super) fn find_input(&self) -> Option<found::Input> {
        Some(found::Input {
            range: self.model.seat()?.range(),
            cell: self.model.active_cell(),
            projection: self.model.projection().cloned(),
            editor: self.input.clone(),
        })
    }

    pub(super) fn mark_passage(&mut self, bytes: Range<usize>, until: Instant) {
        self.reveal = None;
        self.passage = Some((target(&self.model), bytes, until));
    }

    pub(super) fn paint_passage(&self, window: &mut Window, cx: &App) {
        let Some((kept, bytes, until)) = &self.passage else {
            return;
        };
        if cx.background_executor().now() >= *until || *kept != target(&self.model) {
            return;
        }
        let color = colors().found_current;
        let open =
            |input: &found::Input| input.range.start < bytes.end && bytes.start < input.range.end;
        let Some(mut input) = self.find_input().filter(open) else {
            for bounds in self.probe.tint(self.model.source(), bytes.clone(), window) {
                window.paint_quad(gpui::fill(bounds, color));
            }
            return;
        };
        input.cell = None;
        let range = bytes.start.max(input.range.start)..bytes.end.min(input.range.end);
        let hit = found::Match {
            block: 0,
            anchor: range.start,
            place: found::Place::Source(range),
            source: None,
        };
        input.tint(&[hit], window.content_mask().bounds, cx, |_, bounds| {
            window.paint_quad(gpui::fill(bounds, color));
        });
    }

    pub(super) fn owns_keys(&self, window: &Window, cx: &App) -> bool {
        self.input.read(cx).focus_handle(cx).is_focused(window) || self.focus.is_focused(window)
    }

    /// Where a byte is in the text area.
    pub(super) fn bounds_at(&self, at: usize, cx: &App) -> Option<Bounds<Pixels>> {
        let model = &self.model;
        if !model.window().holds(at) {
            return None;
        }
        let at = model.shown(model.seat()?.seat(model.byte(at))?);
        self.input.read(cx).range_to_bounds(&(at..at))
    }

    fn top_of(&self, at: usize, cx: &App) -> Option<Pixels> {
        let open = self.bounds_at(at, cx).map(|line| line.top());
        open.or_else(|| self.probe.row_top(at))
    }

    /// What to bring into view after changes that state no selection: what waits already, else
    /// the first line in view that they leave whole. A note at its top stays there.
    fn hold_view(&self, changes: &[(Change, Option<Placement>)], cx: &App) -> Option<Reveal> {
        let kept = |range| {
            let changes = changes.iter();
            changes.fold(range, |range, (change, _)| change.covering(range))
        };
        match self.reveal {
            Some(Reveal::Keep(at, top)) => return Some(Reveal::Keep(kept(at..at).start, top)),
            Some(Reveal::Nearest) => return self.reveal,
            None => {}
        }
        let (column, source) = (self.scroll.bounds(), self.model.source());
        let (input, area) = (self.input.read(cx), self.input.read(cx).input_bounds());
        if self.origin.y >= column.top() {
            return None;
        }
        let rows = (0..).map(|row| column.top() + Type::Prose.line_px() * row as f32);
        let mut rows = rows.take_while(|y| *y < column.bottom());
        rows.find_map(|y| {
            let place = point(column.center().x, y);
            let at = if self.hole().is_some() && area.top() <= y && y < area.bottom() {
                self.source_byte(input.index_for_mouse_position(place).0)?
            } else {
                self.now(self.probe.at(place)?)?.get()
            };
            let start = source[..at].rfind('\n').map_or(0, |end| end + 1);
            let line = start..source[at..].find('\n').map_or(source.len(), |end| at + end);
            let top = self.top_of(start, cx)? - column.top();
            let now = kept(line.clone());
            (!line.is_empty() && now.len() == line.len()).then_some(Reveal::Keep(now.start, top))
        })
    }

    pub(super) fn caret_line(&self, cx: &App) -> Option<Bounds<Pixels>> {
        let head = self.model.display()?.selection.head.get();
        self.input.read(cx).range_to_bounds(&(head..head))
    }

    pub(super) fn visible_caret(&self, cx: &App) -> Option<Bounds<Pixels>> {
        let column = self.scroll.bounds();
        self.caret_line(cx).filter(|caret| {
            !self.selecting() && caret.bottom() > column.top() && caret.top() < column.bottom()
        })
    }

    /// After a paint, brings the caret into the column's view. `true`: the column moved.
    pub(super) fn after_paint(&mut self, cx: &App) -> bool {
        let reveal = self.reveal.take().unwrap_or(Reveal::Nearest);
        if self.refit {
            self.reveal = Some(reveal);
        }
        let (column, offset) = (self.scroll.bounds(), self.scroll.offset());
        let line = Type::Prose.line_px();
        let caret = self.caret_line(cx).filter(|_| !self.model.holding());
        let caret = caret.map(|caret| (caret.top() - line, caret.bottom() + line));
        let y = match (reveal, caret) {
            (Reveal::Keep(at, top), _) => match self.top_of(at, cx) {
                Some(now) => offset.y + column.top() + top - now,
                None => return false,
            },
            (_, Some((top, _))) if top < column.top() => offset.y + column.top() - top,
            (_, Some((_, bottom))) if bottom > column.bottom() => {
                offset.y - (bottom - column.bottom())
            }
            _ => return false,
        };
        let y = y.clamp(-self.scroll.max_offset().y, px(0.));
        self.scroll.set_offset(point(offset.x, y));
        y != offset.y
    }

    /// The words beside the caret, and where they go in the editor's content.
    pub(super) fn caret_hint(&self, cx: &App) -> Option<(&'static str, Point<Pixels>)> {
        let label = self.model.pending_style().or_else(|| {
            let (at, words) = self.model.read(self.hint.as_ref()?)?;
            (Some(*at) == self.model.selection()).then_some(*words)
        })?;
        let caret = self.caret_line(cx)?;
        let above = caret.top() - Type::Small.line_px() - XS;
        let top = if above >= self.scroll.bounds().top() {
            above
        } else {
            caret.bottom() + XS
        };
        Some((label, point(caret.left() + S, top) - self.origin))
    }

    pub(super) fn link_hints(&self, cx: &App) -> Vec<AnyElement> {
        let mut hints = Vec::new();
        let view = self
            .model
            .display()
            .filter(|_| !self.shown_links.is_empty());
        let (input, column) = (self.input.read(cx), self.scroll.bounds());
        let lines = view.and_then(|view| field::AreaLines::visible(input, column, view.text.len()));
        let Some(lines) = lines else { return hints };
        for (range, target) in &self.shown_links {
            let range = range.start.max(lines.shown.start)..range.end.min(lines.shown.end);
            if range.is_empty() {
                continue;
            }
            let links = &self.host.links;
            let target = markdown_source::resolve(target.clone(), links.from.as_ref(), cx);
            let missing = target.is_some_and(|target| field::missing_link(&target, links, cx));
            let words = if missing { CHOOSE_HINT } else { LINK_HINT };
            lines.each(input, &range, |bounds| {
                let at = bounds.origin - self.origin;
                let hint = div().id(("note-link-hint", hints.len())).absolute();
                let hint = hint.left(at.x).top(at.y);
                let hint = hint.w(bounds.size.width).h(bounds.size.height);
                let tip = crate::gui::kit::tooltip::line_tip(words.into(), bounds);
                hints.push(hint.tooltip(tip).into_any_element());
            });
        }
        hints
    }
}

impl Ed<'_, '_> {
    fn text_area(&mut self, reported: bool) {
        self.take(reported);
        if !self.composed && !self.model.holding() {
            self.act(false, None, |_| ());
        }
    }

    fn left(&mut self, pointer: bool) {
        if pointer {
            self.cancel_pointer();
        }
        self.dm(NoteModel::stop_waiting);
    }

    pub(super) fn area<R>(
        &mut self,
        act: impl FnOnce(&mut TextareaState, &mut Window, &mut Context<TextareaState>) -> R,
    ) -> R {
        let input = &self.s.input;
        input.update(self.cx, |input, cx| act(input, self.window, cx))
    }

    pub(super) fn composing(&mut self) -> bool {
        self.area(|input, window, cx| input.marked_text_range(window, cx).is_some())
    }

    /// Nothing is taken while an input method composes. `reported`: the DM edited the text, maybe
    /// with the same words over the selected ones.
    fn take(&mut self, reported: bool) {
        let before = self.model.selection();
        if self.composing() {
            self.composed = true;
            return;
        }
        let composed = std::mem::take(&mut self.composed);
        let (text, selection) = self.in_text_area(self.cx);
        let Some(view) = self.model.display() else {
            return;
        };
        let (selected, caret) = (view.selection.range(), selection.range().end);
        let after = selected.end..selected.end;
        let over = reported && !selected.is_empty() && selection.range() == after;
        let edited = over || view.text != text.as_ref();
        let typed = selected.start..caret;
        let replaced = edited.then(|| replaced(view.text, &text, selected, caret));
        let covered = |range: &Range<usize>| text.len() + range.len() == view.text.len();
        if composed && replaced.as_ref().is_some_and(covered) {
            // A cancelled composition gives back the words that it covered.
            return self.sync(None);
        }
        if replaced.is_some() && self.model.holding() {
            self.sync(None);
            return self.type_over(text.get(typed).unwrap_or_default());
        }
        if replaced.as_ref().is_some_and(|range| !range.is_empty())
            && let Some(mark) = text.get(typed)
            && self.surround(mark)
        {
            return;
        }
        match self.model.take_display(&text, selection, replaced) {
            Taken::Edited(edit) => {
                self.seated = self.model.seat().map(|seat| (seat, self.model.revision()));
                self.words = SharedString::from(self.model.source().to_owned());
                self.edits.push(edit);
                self.pointer = Pointer::Idle;
                self.last_click = None;
                self.escape_armed = false;
                self.reveal_caret();
            }
            _ if self.model.selection() != before => {
                self.reveal_caret();
                self.moved();
            }
            _ => {}
        }
    }

    /// A mark typed over selected words goes around them, or nowhere. `[[` links them, as Ctrl+K
    /// does. `false`: the letter takes their place.
    fn surround(&mut self, mark: &str) -> bool {
        let before = (self.model.revision(), self.model.selection());
        let first = (mark == "[").then(|| self.model.unbracket()).flatten();
        let links = first.is_some();
        let Some(edit) = first.map(Some).or_else(|| self.model.surround(mark)) else {
            return false;
        };
        let made = self.edited(edit);
        self.show(before, None);
        if links {
            self.links_selection(false);
        } else if !made {
            self.say_at_caret(super::spelling::NO_STYLE);
        }
        true
    }

    /// Words typed in a drag go over all that it selected.
    pub(super) fn type_over(&mut self, words: &str) {
        self.settle();
        self.area(|input, window, cx| input.replace_text_in_range(None, words, window, cx));
        self.take(true);
    }

    fn moved(&mut self) {
        if let Some(on_move) = self.host.on_move.clone() {
            on_move(self.window, self.cx);
        }
    }

    pub(super) fn dm<R>(&mut self, act: impl FnOnce(&mut NoteModel) -> R) -> R {
        self.dm_at(None, act)
    }

    pub(super) fn dm_at<R>(
        &mut self,
        pointer: Option<Hit>,
        act: impl FnOnce(&mut NoteModel) -> R,
    ) -> R {
        self.commit();
        self.flush();
        self.act(true, pointer, act)
    }

    /// Ends a composition and a drag. Only then does an act read its places.
    pub(super) fn settle(&mut self) {
        if self.end_drag() {
            self.keyboard_to_note();
        }
    }

    /// Also ends a composition. `true`: a drag went on until now.
    pub(super) fn end_drag(&mut self) -> bool {
        let held = self.model.holding();
        self.dm(|_| ());
        if held {
            self.pointer = Pointer::Idle;
            self.remember_drag_folds();
        }
        held
    }

    /// A change by the app: the caret's move is not told to the host.
    pub(super) fn program<R>(&mut self, act: impl FnOnce(&mut NoteModel) -> R) -> R {
        self.commit();
        self.act(false, None, act)
    }

    /// The composed letters land in the note.
    pub(super) fn commit(&mut self) {
        if self.composing() {
            self.composed = true;
            self.area(|input, window, cx| input.unmark_text(window, cx));
        }
        self.take(false);
    }

    fn act<R>(
        &mut self,
        dm: bool,
        pointer: Option<Hit>,
        act: impl FnOnce(&mut NoteModel) -> R,
    ) -> R {
        let before = (self.model.revision(), self.model.selection());
        let held = self.model.holding();
        self.model.settle();
        let result = act(&mut self.model);
        let moved = held || self.model.selection() != before.1;
        self.show(before, pointer);
        if dm && moved && self.model.revision() == before.0 {
            self.moved();
        }
        result
    }

    pub(super) fn show(
        &mut self,
        (revision, selection): (Revision, Option<Selection>),
        pointer: Option<Hit>,
    ) {
        if self.model.revision() != revision && self.words.as_ref() != self.model.source() {
            self.words = SharedString::from(self.model.source().to_owned());
            self.cx.notify();
        }
        if self.model.selection() != selection {
            self.reveal_caret();
        }
        self.sync(pointer);
    }

    pub(super) fn reveal_caret(&mut self) {
        self.reveal = Some(Reveal::Nearest);
        self.cx.notify();
    }

    /// The only code that writes the text area's words or selection.
    fn sync(&mut self, pointer: Option<Hit>) {
        let Some(view) = self.s.model.display() else {
            return;
        };
        let (wanted, shown) = (view.selection, SharedString::from(view.text.to_owned()));
        let empty = self.model.source().is_empty();
        if empty != self.placeholder_shown {
            self.placeholder_shown = empty;
            let words = empty.then(|| self.placeholder.clone());
            let words = words.unwrap_or_default();
            self.area(|input, window, cx| input.set_placeholder(words, window, cx));
        }
        let (text, selection) = self.in_text_area(self.cx);
        let key = self.model.seat().map(|seat| (seat, self.model.revision()));
        let reseat = text != shown || self.seated != key;
        if reseat {
            let words = shown.clone();
            self.area(|input, window, cx| input.set_value(words, window, cx));
            self.seated = key;
        }
        if reseat || text != self.styled {
            self.restyle(shown);
        }
        let line_end = pointer.and_then(|hit| {
            let head = self.model.selection()?.head;
            (self.model.stamp(head) == hit.at).then_some(hit.line_end)
        });
        if reseat || selection != wanted || line_end.is_some() {
            let (range, reversed) = (wanted.range(), wanted.reversed());
            let line_end = line_end.unwrap_or(false);
            self.area(|input, _, cx| {
                input.set_selected_range_with_affinity(range, reversed, line_end, cx);
            });
        }
    }

    fn restyle(&mut self, text: SharedString) {
        let state = &mut *self.s;
        let (source, start) = state.model.style_source();
        let mut style = markdown_source::style_from(source, start);
        state.shown_links.clear();
        if source.contains(['[', '<']) {
            let links = markdown_source::link_ranges(source);
            let links = links.filter(|(range, _)| range.start >= start);
            let links = links.map(|(at, target)| (at.start - start..at.end - start, target));
            state.shown_links.extend(links);
        }
        if let Some(map) = state.model.projection() {
            let project = |range: &mut Range<usize>| {
                *range = map.shown(range.start)..map.shown(range.end);
                range.start < range.end
            };
            style
                .decorations
                .retain_mut(|look| project(&mut look.range));
            style.skip_spelling.retain_mut(project);
            state.shown_links.retain_mut(|(range, _)| project(range));
            for rule in &mut style.rules {
                *rule = map.shown(*rule);
            }
        }
        state.skip_spelling = style.skip_spelling;
        state.styled = text;
        state.prose = style.prose;
        state.rules = Rc::new(style.rules);
        self.area(|input, _, cx| input.set_decorations(style.decorations, cx));
    }

    pub(super) fn paste_words(&mut self, words: &str) -> bool {
        let edit = self.program(|model| NoteState::insert(model, words));
        self.edited(edit)
    }

    /// Sends the waiting edits to the draft and follows its answer. `false`: not all were made.
    pub(super) fn flush(&mut self) -> bool {
        self.flush_waits = false;
        if self.edits.is_empty() {
            return true;
        }
        let edits = std::mem::take(&mut self.edits);
        let typed = edits.last().and_then(Edit::typed).map(str::to_owned);
        let (Some(mut base), Some(on_edit)) = (self.cache.take(), self.host.on_edit.clone()) else {
            return false;
        };
        let (mut from, mut now, mut made) = (None, None, true);
        for edit in edits {
            let Some(answer) = on_edit(edit, base, self.window, self.cx) else {
                return false;
            };
            made &= answer.applied.as_ref().is_some_and(|applied| applied.made);
            if let Some(applied) = answer.applied {
                if applied.carried {
                    from = from.or(Some(applied.from));
                }
                base = applied.revision;
            }
            now = Some(answer.now);
        }
        self.cache = Some(from.unwrap_or(base));
        if let Some(now) = now {
            if self.cache == Some(now.revision) {
                self.picker.follow(&now);
            } else {
                self.follow(&now);
            }
        }
        self.links_typed(typed.as_deref());
        made
    }

    pub(super) fn defer_flush(&mut self) {
        if self.flush_waits || self.edits.is_empty() {
            return;
        }
        self.flush_waits = true;
        self.cx.defer_in(self.window, |s, window, cx| {
            Ed { s, window, cx }.flush();
        });
    }

    pub(super) fn follow(&mut self, now: &Snapshot) {
        if self.cache == Some(now.revision) && self.edits.is_empty() {
            return;
        }
        self.take(false);
        if !self.edits.is_empty() {
            return self.defer_flush();
        }
        if self.cache.is_some() && self.composing() {
            return;
        }
        let asked = self.asked.take();
        let path = self
            .cache
            .and_then(|cache| history::path(now, cache, asked));
        // Another note's words, or a file that moved: no selection goes on to them.
        let known = path.is_some();
        let path = path.unwrap_or_else(|| {
            let changes = history::changes_between(self.model.source(), &now.words);
            changes.into_iter().map(|change| (change, None)).collect()
        });
        // Only a selection that a change states moves the view.
        let stated = path.iter().any(|(_, stated)| stated.is_some());
        let view = (!stated).then(|| self.hold_view(&path, self.cx));
        self.program(|model| {
            if let Some(selection) = model.selection().filter(|_| !known) {
                model.set_selection(model.caret(selection.head.get()));
            }
            model.follow(&now.words, &path);
        });
        if let Some(view) = view {
            self.reveal = view;
        }
        self.cache = Some(now.revision);
        self.picker.follow(now);
        if !known {
            self.pointer = Pointer::Idle;
            self.last_click = None;
            self.s.probe.let_go(self.cx);
        }
        self.cx.notify();
    }

    pub(super) fn frame(&mut self, given: &NoteEditor) -> Frame {
        let before = std::mem::replace(&mut self.host, given.host.clone());
        if let Some(scroll) = &given.scroll {
            self.scroll = scroll.clone();
        }
        if !self.cx.has_active_drag() {
            self.held_drop = None;
        }
        let place = |managed: Option<Managed>| managed.map(|managed| managed as usize);
        if place(before.managed) != place(self.host.managed) {
            self.program(|model| model.set_managed(given.host.managed));
        }
        self.follow(&given.snapshot);
        self.links_given(given.note_links.clone());
        given.note_links.resume_name(&given.snapshot, &mut |place| {
            self.resume_name(&given.snapshot.words, place)
        });
        let headings = self.keep_folds(&given.snapshot);
        self.marks = Default::default();
        let model = &self.model;
        self.painted = Some(model.stamp((model.seat(), model.selection())));
        let (hole, (ty, line)) = (self.hole(), self.seat_type());
        // The text area counts its rows in the font of its last layout: fit it once more after a
        // frame in a new font.
        if std::mem::take(&mut self.refit) {
            self.area(|input, _, cx| input.set_auto_grow(1, usize::MAX, cx));
        }
        if hole.is_some() && self.fitted != Some(ty) {
            self.fitted = Some(ty);
            self.refit = true;
            crate::gui::kit::refresh_next_frame(self.window);
        }
        let (state, drawn) = (self.cx.entity(), self.model.stamp(()));
        let active = self.model.active_cell();
        let rows = self.input.read(self.cx).display_map().display_row_count();
        let tables = table::Editor {
            owner: (state.entity_id(), self.model.revision()),
            active,
            input_height: line * active.map_or(0, |_| rows) as f32,
            reveal: self.reveal.is_some(),
            act: Rc::new(move |cell, action, window, cx| {
                event(&state, window, cx, |ed| ed.table_press(drawn, cell, action));
            }),
        };
        Frame {
            ty,
            line,
            hole,
            tables,
            headings,
        }
    }

    pub(super) fn toggle_source(&mut self) {
        if self.model.holding() {
            self.settle();
        }
        if let Some(caret) = self.visible_caret(self.cx) {
            let top = caret.top() - self.scroll.bounds().top();
            let at = self.read().caret();
            self.reveal.get_or_insert(Reveal::Keep(at, top));
        }
        self.program(NoteModel::toggle_source);
        self.source_changed();
    }

    pub(super) fn source_changed(&mut self) {
        self.painted = None;
        self.goal = None;
        self.defer_flush();
        self.cx.notify();
    }

    pub(super) fn keyboard_to_note(&mut self) {
        if self.model.seat().is_some() {
            self.area(|input, window, cx| input.focus(window, cx));
        } else {
            self.s.focus.focus(self.window, self.cx);
        }
    }

    fn open_with_keyboard(&mut self) {
        use splat_content_ui::note_editor::callout::{Fold, callout};
        self.dm(|model| {
            let at = model.window().start().get();
            let first = callout(&model.source()[at..]).filter(|first| first.fold != Fold::None);
            if first.is_some() && model.selection().is_none() && !model.is_source() {
                let (before, then) = ("", "\n\n");
                model.open_line(FreshLine { at, before, then });
            } else {
                model.open();
            }
        });
        self.keyboard_to_note();
    }

    pub(super) fn say_at_caret(&mut self, words: &'static str) {
        let selection = self.model.selection();
        self.hint = selection.map(|at| self.model.stamp((at, words)));
        self.cx.notify();
    }
}

/// The bytes of `old` that an edit replaced to give `new`, with the caret after the edit.
fn replaced(old: &str, new: &str, selected: Range<usize>, caret: usize) -> Range<usize> {
    let rest = new.strip_prefix(&old[..selected.start]);
    if rest.is_some_and(|rest| rest.ends_with(&old[selected.end..])) {
        return selected;
    }
    let after = new.get(caret..).filter(|after| old.ends_with(after));
    let after = after.map_or(0, str::len);
    let (old, new) = (&old[..old.len() - after], &new[..new.len() - after]);
    let same = old.chars().zip(new.chars()).take_while(|(a, b)| a == b);
    same.map(|(c, _)| c.len_utf8()).sum()..old.len()
}
