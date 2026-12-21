//! One editor's state. `take` reads the text area into the model and `sync` shows the model in
//! the text area. Every act of the DM goes through `dm`, which ends a composition first.
use super::field::{self, LinkPress, Links};
use super::pointer::{Hit, Pointer};
use super::{NoteEditor, NoteRead, OnEdit, OnMove, OnStep};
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
use splat_content_ui::note_editor::history::{self, BodyRevision, Edit, Joining, Snapshot};
use splat_content_ui::note_editor::table::Cell;
use splat_content_ui::note_editor::{
    BlockKind, Follow, FreshLine, Managed, NoteByte, NoteModel, Revision, Seat, Selection, Stamped,
    Taken, ViewSelection,
};
use std::ops::{Deref, DerefMut, Range};
use std::rc::Rc;
use std::time::Instant;

/// What a waiting act was offered for: it runs only while this still holds.
pub(super) type Target = Stamped<(Option<Selection>, Option<Cell>, bool)>;

pub(super) fn target(model: &NoteModel) -> Target {
    model.stamp((model.selection(), model.active_cell(), model.is_source()))
}

/// The column that Up and Down keep, and the selection that it belongs to.
pub(super) type Goal = (Pixels, Stamped<Option<Selection>>);

#[derive(Clone, Copy)]
pub(super) enum Reveal {
    Nearest,
    Keep(Pixels),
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
    on_edit: Option<OnEdit>,
    pub(super) on_step: Option<OnStep>,
    on_move: Option<OnMove>,
    pub(super) cache: Option<BodyRevision>,
    pub(super) asked: Option<BodyRevision>,
    flush_waits: bool,
    passage: Option<(Target, Range<usize>, Instant)>,
    pub(super) search: crate::gui::kit::FindHandle,
    pub(super) hint: Option<Stamped<(Selection, &'static str)>>,
    pub(super) focus: FocusHandle,
    pub(super) press: Entity<LinkPress>,
    pub(super) pointer: Pointer,
    pub(super) last_click: Option<Stamped<NoteByte>>,
    pub(super) goal: Option<Goal>,
    pub(super) painted: Option<Stamped<(Option<Seat>, Option<Selection>)>>,
    pub(super) links: Links,
    pub(super) probe: SourceProbe,
    pub(super) scroll: ScrollHandle,
    pub(super) managed: Option<Managed>,
    pub(super) file: Option<Rc<std::path::Path>>,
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

/// Runs one event, then sends its edits to the draft and checks the link picker.
pub(super) fn edit<R>(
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
                InputEvent::Change => this.event(window, cx, |ed| ed.text_area()),
                InputEvent::Blur => this.event(window, cx, |ed| ed.left(ed.model.holding())),
                _ => {}
            }),
            cx.observe_in(&input, window, |this, _, window, cx| {
                this.event(window, cx, |ed| ed.text_area());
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
            on_edit: None,
            on_step: None,
            on_move: None,
            cache: None,
            asked: None,
            flush_waits: false,
            passage: None,
            search: Default::default(),
            hint: None,
            focus,
            press: cx.new(|_| LinkPress::default()),
            pointer: Pointer::Idle,
            last_click: None,
            goal: None,
            painted: None,
            links: Links::default(),
            probe: SourceProbe::default(),
            scroll: ScrollHandle::new(),
            managed: None,
            file: None,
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
        let view = model.display()?;
        let range = view.selection.range();
        let end = range.start + words.len();
        let mut text = view.text.to_owned();
        text.replace_range(range.clone(), words);
        let taken = model.take_display(&text, ViewSelection::of(end..end, false), Some(range));
        let Taken::Edited(mut edit) = taken else {
            return None;
        };
        if let Edit::Replace { joining, .. } = &mut edit {
            *joining = Joining::Alone;
        }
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

    /// The bytes of the note that the text area draws in place of the Reader's rows.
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

    /// The note's byte for a byte of the text area.
    pub(super) fn source_byte(&self, byte: usize) -> Option<usize> {
        let map = self.model.projection();
        let local = map.map_or(byte, |map| map.source(byte, false));
        Some(self.model.seat()?.start().get() + local)
    }

    pub(super) fn source_link(&self, at: usize, cx: &App) -> Option<LinkTarget> {
        markdown_source::link_at(self.model.source(), at, self.links.from.as_ref(), cx)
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
        if Instant::now() >= *until || *kept != target(&self.model) {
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
        let Some(caret) = self.caret_line(cx).filter(|_| !self.model.holding()) else {
            return false;
        };
        let (column, offset) = (self.scroll.bounds(), self.scroll.offset());
        let line = Type::Prose.line_px();
        let (top, bottom) = (caret.top() - line, caret.bottom() + line);
        let y = match reveal {
            Reveal::Keep(at) => offset.y + column.top() + at - caret.top(),
            Reveal::Nearest if top < column.top() => offset.y + column.top() - top,
            Reveal::Nearest if bottom > column.bottom() => offset.y - (bottom - column.bottom()),
            Reveal::Nearest => return false,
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

    /// Hover hints over the links of the open block.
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
            let target = markdown_source::resolve(target.clone(), self.links.from.as_ref(), cx);
            let missing = target.is_some_and(|to| field::missing_link(&to, &self.links, cx));
            let words = if missing {
                "Ctrl+click or Ctrl+Enter to choose a destination."
            } else {
                "Click to edit. Ctrl+click or Ctrl+Enter to open."
            };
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
    fn text_area(&mut self) {
        self.take();
        if !self.composed && !self.model.holding() {
            self.act(false, None, |_| ());
        }
    }

    fn left(&mut self, pointer: bool) {
        self.dm(NoteModel::cancel_style);
        self.s.press.update(self.cx, LinkPress::drop);
        if pointer {
            self.cancel_pointer();
        }
    }

    pub(super) fn composing(&mut self) -> bool {
        self.s.input.update(self.cx, |input, cx| {
            input.marked_text_range(self.window, cx).is_some()
        })
    }

    /// Nothing is taken while an input method composes.
    fn take(&mut self) {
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
        let replaced = (view.text != text.as_ref()).then(|| {
            let (selected, caret) = (view.selection.range(), selection.range().end);
            replaced(view.text, &text, selected, caret)
        });
        let covered = |range: &Range<usize>| text.len() + range.len() == view.text.len();
        if composed && replaced.as_ref().is_some_and(covered) {
            // A cancelled composition gives back the words that it covered.
            return self.sync(None);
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

    fn moved(&mut self) {
        if let Some(on_move) = self.on_move.clone() {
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
        self.end_composition();
        self.take();
        self.flush();
        self.act(true, pointer, act)
    }

    /// Ends a composition and a selection by the pointer, before a read of the model.
    pub(super) fn settle(&mut self) {
        self.dm(|_| ());
    }

    /// A change by the app: the caret's move is not told to the host.
    pub(super) fn program<R>(&mut self, act: impl FnOnce(&mut NoteModel) -> R) -> R {
        self.end_composition();
        self.take();
        self.act(false, None, act)
    }

    fn end_composition(&mut self) {
        if self.composing() {
            self.composed = true;
            self.s
                .input
                .update(self.cx, |input, cx| input.unmark_text(self.window, cx));
        }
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
            let words = self.placeholder.clone();
            let words = if empty {
                words
            } else {
                SharedString::default()
            };
            self.s.input.update(self.cx, |input, cx| {
                input.set_placeholder(words, self.window, cx);
            });
        }
        let (text, selection) = self.in_text_area(self.cx);
        let key = self.model.seat().map(|seat| (seat, self.model.revision()));
        let reseat = text != shown || self.seated != key;
        if reseat {
            self.s.input.update(self.cx, |input, cx| {
                input.set_value(shown.clone(), self.window, cx);
            });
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
            self.s.input.update(self.cx, |input, cx| {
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
        state.input.update(self.cx, |input, cx| {
            input.set_decorations(style.decorations, cx)
        });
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
        let (Some(mut base), Some(on_edit)) = (self.cache.take(), self.on_edit.clone()) else {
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
        self.take();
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
        self.program(|model| {
            let how = path.as_deref().map_or(Follow::Whole, Follow::Changes);
            model.follow(&now.words, how);
        });
        self.cache = Some(now.revision);
        self.picker.follow(now);
        if path.is_none() {
            self.pointer = Pointer::Idle;
            self.last_click = None;
            self.s.probe.let_go(self.cx);
        }
        self.s.press.update(self.cx, LinkPress::drop);
        self.cx.notify();
    }

    /// Takes what the host gives this frame.
    pub(super) fn frame(&mut self, given: &NoteEditor) -> Frame {
        self.file = given.file.clone();
        self.on_edit = given.on_edit.clone();
        self.on_step = given.on_step.clone();
        self.on_move = given.on_move.clone();
        self.links = given.links.clone();
        if let Some(scroll) = &given.scroll {
            self.scroll = scroll.clone();
        }
        if !self.cx.has_active_drag() {
            self.held_drop = None;
        }
        let place = |managed: Option<Managed>| managed.map(|managed| managed as usize);
        if place(self.managed) != place(given.managed) {
            self.managed = given.managed;
            self.program(|model| model.set_managed(given.managed));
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
            let input = &self.s.input;
            input.update(self.cx, |input, cx| input.set_auto_grow(1, usize::MAX, cx));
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
                edit(&state, window, cx, |ed| {
                    ed.table_action(drawn, cell, action)
                });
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
        self.end_hold();
        if let Some(caret) = self.visible_caret(self.cx) {
            let top = caret.top() - self.scroll.bounds().top();
            self.reveal.get_or_insert(Reveal::Keep(top));
        }
        self.program(NoteModel::toggle_source);
        self.source_changed();
    }

    pub(super) fn source_changed(&mut self) {
        self.painted = None;
        self.goal = None;
        self.s.press.update(self.cx, LinkPress::drop);
        self.defer_flush();
        self.cx.notify();
    }

    pub(super) fn keyboard_to_note(&mut self) {
        if self.model.seat().is_some() {
            let input = &self.s.input;
            input.update(self.cx, |input, cx| input.focus(self.window, cx));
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
    let around = old.get(..selected.start).zip(old.get(selected.end..));
    let kept = around.is_some_and(|(before, after)| {
        let rest = new.strip_prefix(before);
        rest.is_some_and(|rest| rest.ends_with(after))
    });
    if kept {
        return selected;
    }
    let same = |(a, b): &(char, char)| a == b;
    let after = new.get(caret..).filter(|after| old.ends_with(after));
    let after = after.map_or_else(
        || {
            let pairs = old.chars().rev().zip(new.chars().rev());
            pairs.take_while(same).map(|(c, _)| c.len_utf8()).sum()
        },
        str::len,
    );
    let (old, new) = (&old[..old.len() - after], &new[..new.len() - after]);
    let pairs = old.chars().zip(new.chars()).take_while(same);
    pairs.map(|(c, _)| c.len_utf8()).sum()..old.len()
}
