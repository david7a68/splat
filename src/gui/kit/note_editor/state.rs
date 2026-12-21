//! One editor's state. `take` reads the text area into the model and `sync` shows the model in
//! the text area. Every act of the DM goes through `dm`, which ends a composition first.
use super::field::{self, LinkPress, Links};
use super::pointer::{Hit, Pointer};
use super::{NoteRead, OnEdit, OnMove, OnStep};
use crate::gui::kit::markdown::{HeadingFolds, SourceProbe, found, table};
use crate::gui::theme::{S, Type, TypeFace as _, XS, colors};
use gpui::{
    App, AppContext as _, Bounds, Context, Entity, EntityInputHandler as _, FocusHandle,
    Focusable as _, Pixels, Point, ScrollHandle, SharedString, Subscription, Window, point, px,
};
use gpui_component::input::{InputEvent, TextareaState};
use splat_content_ui::note_editor::history::{self, BodyRevision, Edit, Joining, Snapshot};
use splat_content_ui::note_editor::table::Cell;
use splat_content_ui::note_editor::{
    BlockKind, Follow, FreshLine, Managed, NoteModel, Revision, Seat, Selection, Stamped, Taken,
    ViewSelection,
};
use std::ops::Range;
use std::rc::Rc;

/// What a waiting act was offered for: it runs only while this still holds.
pub(super) type Target = Stamped<(Option<Selection>, Option<Cell>, bool)>;

/// The column that Up and Down keep, and the selection that it belongs to.
pub(super) type Goal = (Pixels, Stamped<Option<Selection>>);

pub(super) fn target(model: &NoteModel) -> Target {
    model.stamp((model.selection(), model.active_cell(), model.is_source()))
}

#[derive(Clone, Copy)]
pub(super) enum Reveal {
    Nearest,
    Keep(Pixels),
}

pub(super) struct Frame {
    pub focused: bool,
    pub ty: Type,
    pub line: Pixels,
    pub hole: Option<Range<usize>>,
    pub fresh_line: Option<FreshLine>,
    pub window: Range<usize>,
    pub drawn: Stamped<()>,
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
    pub(super) shown_links: Vec<(Range<usize>, crate::markdown_view::LinkTarget)>,
    prose: Type,
    pub(super) rules: Rc<Vec<usize>>,
    pub(super) words: SharedString,
    pub(super) reveal: Option<Reveal>,
    pub(super) edits: Vec<Edit>,
    pub(super) on_edit: Option<OnEdit>,
    pub(super) on_step: Option<OnStep>,
    pub(super) on_move: Option<OnMove>,
    pub(super) cache: Option<BodyRevision>,
    pub(super) asked: Option<BodyRevision>,
    flush_waits: bool,
    passage: Option<(Target, Range<usize>, std::time::Instant)>,
    pub(super) search: crate::gui::kit::FindHandle,
    pub(super) hint: Option<Stamped<(Selection, &'static str)>>,
    pub(super) focus: FocusHandle,
    pub(super) press: Entity<LinkPress>,
    pub(super) pointer: Pointer,
    pub(super) last_click: Option<Stamped<splat_content_ui::note_editor::NoteByte>>,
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

impl NoteState {
    pub(super) fn new(
        placeholder: SharedString,
        model: NoteModel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, usize::MAX));
        let focus = cx.focus_handle().tab_stop(true);
        let subscriptions =
            [
                cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
                    match event {
                        InputEvent::Change => this.input(window, cx, Self::text_area),
                        InputEvent::Blur => this.input(window, cx, |this, window, cx| {
                            this.left(this.model.holding(), window, cx);
                        }),
                        _ => {}
                    }
                }),
                cx.observe_in(&input, window, |this, _, window, cx| {
                    this.input(window, cx, Self::text_area);
                }),
                cx.on_focus(&focus, window, |this, window, cx| {
                    this.input(window, cx, |this, window, cx| {
                        if this.model.seat().is_some() || !this.selecting() {
                            this.open_with_keyboard(window, cx);
                        }
                    });
                }),
                cx.on_focus_out(&focus, window, |this, _, window, cx| {
                    this.escape_armed = false;
                    this.input(window, cx, |this, window, cx| this.left(true, window, cx));
                    this.links_close(cx);
                }),
                cx.observe_window_activation(window, |this, window, cx| {
                    if !window.is_window_active() {
                        this.input(window, cx, Self::cancel_pointer);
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
            _subscriptions: subscriptions,
        }
    }

    /// Runs one event, then sends its edits to the draft and checks the link picker.
    pub(super) fn input<R>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) -> R,
    ) -> R {
        let result = act(self, window, cx);
        self.flush(window, cx);
        self.links_check(cx);
        result
    }

    fn text_area(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.take(window, cx);
        if !self.composed && !self.model.holding() {
            self.act(false, None, window, cx, |_, _, _| ());
        }
    }

    fn left(&mut self, pointer: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.dm(window, cx, |model, _, _| model.cancel_style());
        self.press.update(cx, LinkPress::drop);
        if pointer {
            self.cancel_pointer(window, cx);
        }
    }

    pub(super) fn composing(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.input.update(cx, |input, cx| {
            input.marked_text_range(window, cx).is_some()
        })
    }

    fn in_text_area(&self, cx: &App) -> (SharedString, ViewSelection) {
        let input = self.input.read(cx);
        let selection = ViewSelection::of(input.selected_range(), input.is_selection_reversed());
        (input.value(), selection)
    }

    /// Nothing is taken while an input method composes.
    fn take(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.model.selection();
        if self.composing(window, cx) {
            self.composed = true;
            return;
        }
        let composed = std::mem::take(&mut self.composed);
        let (text, selection) = self.in_text_area(cx);
        let Some(view) = self.model.display() else {
            return;
        };
        let replaced = (view.text != text.as_ref()).then(|| {
            let (selected, caret) = (view.selection.range(), selection.range().end);
            replaced(view.text, &text, selected, caret)
        });
        let old = view.text.len();
        if composed
            && replaced
                .as_ref()
                .is_some_and(|range| text.len() + range.len() == old)
        {
            // A cancelled composition gives back the words that it covered.
            return self.sync(None, window, cx);
        }
        match self.model.take_display(&text, selection, replaced) {
            Taken::Edited(edit) => {
                self.seated = self.model.seat().map(|seat| (seat, self.model.revision()));
                self.words = SharedString::from(self.model.source().to_owned());
                self.edits.push(edit);
                self.pointer = Pointer::Idle;
                self.last_click = None;
                self.escape_armed = false;
                self.reveal_caret(cx);
            }
            _ if self.model.selection() != before => {
                self.reveal_caret(cx);
                if let Some(on_move) = self.on_move.clone() {
                    on_move(window, cx);
                }
            }
            _ => {}
        }
    }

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
        self.end_composition(window, cx);
        self.take(window, cx);
        self.flush(window, cx);
        self.act(true, pointer, window, cx, act)
    }

    /// A change by the app: the caret's move is not told to the host.
    pub(super) fn program<R>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut NoteModel) -> R,
    ) -> R {
        self.end_composition(window, cx);
        self.take(window, cx);
        self.act(false, None, window, cx, |model, _, _| act(model))
    }

    fn end_composition(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.composing(window, cx) {
            self.composed = true;
            self.input
                .update(cx, |input, cx| input.unmark_text(window, cx));
        }
    }

    fn act<R>(
        &mut self,
        dm: bool,
        pointer: Option<Hit>,
        window: &mut Window,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut NoteModel, &mut Window, &mut Context<Self>) -> R,
    ) -> R {
        let before = (self.model.revision(), self.model.selection());
        let held = self.model.holding();
        self.model.settle();
        let result = act(&mut self.model, window, cx);
        let moved = held || self.model.selection() != before.1;
        self.show(before, pointer, window, cx);
        if dm
            && moved
            && self.model.revision() == before.0
            && let Some(on_move) = self.on_move.clone()
        {
            on_move(window, cx);
        }
        result
    }

    pub(super) fn show(
        &mut self,
        (revision, selection): (Revision, Option<Selection>),
        pointer: Option<Hit>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.model.revision() != revision && self.words.as_ref() != self.model.source() {
            self.words = SharedString::from(self.model.source().to_owned());
            cx.notify();
        }
        if self.model.selection() != selection {
            self.reveal_caret(cx);
        }
        self.sync(pointer, window, cx);
    }

    pub(super) fn reveal_caret(&mut self, cx: &mut Context<Self>) {
        self.reveal = Some(Reveal::Nearest);
        cx.notify();
    }

    /// The only code that writes the text area's words or selection.
    fn sync(&mut self, pointer: Option<Hit>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.model.display() else {
            return;
        };
        let empty = self.model.source().is_empty();
        if empty != self.placeholder_shown {
            self.placeholder_shown = empty;
            let words = if empty {
                self.placeholder.clone()
            } else {
                SharedString::default()
            };
            self.input
                .update(cx, |input, cx| input.set_placeholder(words, window, cx));
        }
        let (text, selection) = self.in_text_area(cx);
        let key = self.model.seat().map(|seat| (seat, self.model.revision()));
        let reseat = text.as_ref() != view.text || self.seated != key;
        let wanted = view.selection;
        if reseat {
            let text = SharedString::from(view.text.to_owned());
            self.input
                .update(cx, |input, cx| input.set_value(text.clone(), window, cx));
            self.restyle(text, cx);
            self.seated = key;
        } else if text != self.styled {
            self.restyle(text, cx);
        }
        let line_end = pointer.and_then(|hit| {
            let head = self.model.selection()?.head;
            (self.model.stamp(head) == hit.at).then_some(hit.line_end)
        });
        if reseat || selection != wanted || line_end.is_some() {
            let (range, reversed) = (wanted.range(), wanted.reversed());
            self.input.update(cx, |input, cx| {
                input.set_selected_range_with_affinity(
                    range,
                    reversed,
                    line_end.unwrap_or(false),
                    cx,
                );
            });
        }
    }

    fn restyle(&mut self, text: SharedString, cx: &mut Context<Self>) {
        let (source, start) = self.model.style_source();
        let mut style = crate::gui::kit::markdown_source::style_from(source, start);
        self.shown_links.clear();
        if source.contains(['[', '<']) {
            self.shown_links.extend(
                crate::gui::kit::markdown_source::link_ranges(source)
                    .filter(|(range, _)| range.start >= start)
                    .map(|(range, target)| (range.start - start..range.end - start, target)),
            );
        }
        if let Some(map) = self.model.projection() {
            let project = |range: &mut Range<usize>| {
                *range = map.shown(range.start)..map.shown(range.end);
                range.start < range.end
            };
            style
                .decorations
                .retain_mut(|look| project(&mut look.range));
            style.skip_spelling.retain_mut(project);
            self.shown_links.retain_mut(|(range, _)| project(range));
            for rule in &mut style.rules {
                *rule = map.shown(*rule);
            }
        }
        self.skip_spelling = style.skip_spelling;
        self.styled = text;
        self.prose = style.prose;
        self.rules = Rc::new(style.rules);
        self.input
            .update(cx, |input, cx| input.set_decorations(style.decorations, cx));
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

    pub(super) fn paste_words(
        &mut self,
        words: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let edit = self.program(window, cx, |model| Self::insert(model, words));
        self.edited(edit)
    }

    pub(super) fn edited(&mut self, edit: Option<Edit>) -> bool {
        let made = edit.is_some();
        self.edits.extend(edit);
        made
    }

    /// Sends the waiting edits to the draft and follows its answer. `false`: not all were made.
    pub(super) fn flush(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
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
            let Some(answer) = on_edit(edit, base, window, cx) else {
                return false;
            };
            if let Some(applied) = answer.applied {
                made &= applied.made;
                if applied.carried {
                    from = from.or(Some(applied.from));
                }
                base = applied.revision;
            } else {
                made = false;
            }
            now = Some(answer.now);
        }
        self.cache = Some(from.unwrap_or(base));
        if let Some(now) = now {
            if self.cache == Some(now.revision) {
                self.picker.follow(&now);
            } else {
                self.follow(&now, window, cx);
            }
        }
        self.links_typed(typed.as_deref(), cx);
        made
    }

    /// Sends the edits at the end of the event: the host itself is calling the editor.
    pub(super) fn defer_flush(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.flush_waits || self.edits.is_empty() {
            return;
        }
        self.flush_waits = true;
        cx.defer_in(window, |state, window, cx| {
            state.flush(window, cx);
        });
    }

    pub(super) fn follow(&mut self, now: &Snapshot, window: &mut Window, cx: &mut Context<Self>) {
        if self.cache == Some(now.revision) && self.edits.is_empty() {
            return;
        }
        self.take(window, cx);
        if !self.edits.is_empty() {
            return self.defer_flush(window, cx);
        }
        if self.cache.is_some() && self.composing(window, cx) {
            return;
        }
        let asked = self.asked.take();
        let path = self
            .cache
            .and_then(|cache| history::path(now, cache, asked));
        self.program(window, cx, |model| {
            let how = path.as_deref().map_or(Follow::Whole, Follow::Changes);
            model.follow(&now.words, how);
        });
        self.cache = Some(now.revision);
        self.picker.follow(now);
        if path.is_none() {
            self.pointer = Pointer::Idle;
            self.last_click = None;
            self.probe.let_go(cx);
        }
        self.press.update(cx, LinkPress::drop);
        cx.notify();
    }

    pub(super) fn frame(
        &mut self,
        snapshot: &Snapshot,
        given: super::Given,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Frame {
        self.file = given.file;
        self.on_edit = given.on_edit;
        self.on_step = given.on_step;
        self.on_move = given.on_move;
        self.links = given.links;
        if let Some(scroll) = given.scroll {
            self.scroll = scroll;
        }
        if !cx.has_active_drag() {
            self.held_drop = None;
        }
        if self.managed.map(|managed| managed as usize)
            != given.managed.map(|managed| managed as usize)
        {
            self.managed = given.managed;
            self.program(window, cx, |model| model.set_managed(given.managed));
        }
        self.follow(snapshot, window, cx);
        self.links_given(given.note_links.clone(), cx);
        given.note_links.resume_name(snapshot, &mut |place| {
            self.resume_name(&snapshot.words, place, window, cx)
        });
        let headings = self.keep_folds(snapshot, window, cx);
        self.marks = Default::default();
        let model = &self.model;
        self.painted = Some(model.stamp((model.seat(), model.selection())));
        let fresh_line = model.fresh_line();
        let hole = model.seat().map(|seat| {
            let Range { start, end } = model.active_table().unwrap_or_else(|| seat.range());
            let source = model.source();
            if fresh_line.is_some_and(|line| line.before.is_empty())
                && source[..start].ends_with("\n\n")
            {
                start - 1..end
            } else if start < end && source[..end].ends_with('\n') {
                start..end + 1
            } else {
                start..end
            }
        });
        let (ty, line) = self.seat_type();
        // The text area counts its rows in the font of its last layout: fit it once more after a
        // frame in a new font.
        if std::mem::take(&mut self.refit) {
            self.input
                .update(cx, |input, cx| input.set_auto_grow(1, usize::MAX, cx));
        }
        if hole.is_some() && self.fitted != Some(ty) {
            self.fitted = Some(ty);
            self.refit = true;
            crate::gui::kit::refresh_next_frame(window);
        }
        let (state, drawn) = (cx.entity(), self.model.stamp(()));
        let active = self.model.active_cell();
        let rows = self.input.read(cx).display_map().display_row_count();
        Frame {
            focused: self.owns_keys(window, cx),
            ty,
            line,
            hole,
            fresh_line,
            window: self.window(),
            drawn,
            tables: table::Editor {
                owner: (state.entity_id(), self.model.revision()),
                active,
                input_height: line * active.map_or(0, |_| rows) as f32,
                reveal: self.reveal.is_some(),
                act: Rc::new(move |cell, action, window, cx| {
                    state.update(cx, |state, cx| {
                        state.table_action(drawn, cell, action, window, cx);
                        if !state.flush(window, cx) {
                            state.picker.refused = Some(super::keys::TABLE_CHANGED.into());
                        }
                        cx.notify();
                    });
                }),
            },
            headings,
        }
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
                pulldown_cmark::HeadingLevel::try_from(level as usize)
                    .map_or(Type::Prose, |level| {
                        crate::gui::kit::markdown::heading_type(level, false)
                    })
            }
            (_, Some(BlockKind::Table)) => Type::Mono,
            (_, Some(BlockKind::Code)) => return (Type::Mono, Type::Prose.line_px()),
            _ => self.prose,
        };
        (ty, ty.line_px())
    }

    pub(super) fn is_source(&self) -> bool {
        self.model.is_source()
    }

    pub(super) fn toggle_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.end_hold(window, cx);
        if let Some(caret) = self.visible_caret(cx) {
            let top = caret.top() - self.scroll.bounds().top();
            self.reveal.get_or_insert(Reveal::Keep(top));
        }
        self.program(window, cx, NoteModel::toggle_source);
        self.source_changed(window, cx);
    }

    pub(super) fn source_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.painted = None;
        self.goal = None;
        self.press.update(cx, LinkPress::drop);
        self.defer_flush(window, cx);
        cx.notify();
    }

    pub(super) fn read(&self) -> NoteRead {
        let selection = self
            .model
            .selection()
            .unwrap_or_else(|| self.model.caret(0));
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

    pub(super) fn source_link(
        &self,
        at: usize,
        cx: &App,
    ) -> Option<crate::markdown_view::LinkTarget> {
        let from = self.links.from.as_ref();
        crate::gui::kit::markdown_source::link_at(self.model.source(), at, from, cx)
    }

    pub(super) fn find_input(&self) -> Option<found::Input> {
        Some(found::Input {
            range: self.model.seat()?.range(),
            cell: self.model.active_cell(),
            projection: self.model.projection().cloned(),
            editor: self.input.clone(),
        })
    }

    pub(super) fn mark_passage(&mut self, bytes: Range<usize>, until: std::time::Instant) {
        self.reveal = None;
        self.passage = Some((target(&self.model), bytes, until));
    }

    pub(super) fn paint_passage(&self, window: &mut Window, cx: &App) {
        let Some((kept, bytes, until)) = &self.passage else {
            return;
        };
        if std::time::Instant::now() >= *until || *kept != target(&self.model) {
            return;
        }
        let color = colors().found_current;
        let input = self
            .find_input()
            .filter(|input| input.range.start < bytes.end && bytes.start < input.range.end);
        let Some(mut input) = input else {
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

    pub(super) fn keyboard_to_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.model.seat().is_some() {
            self.input.update(cx, |input, cx| input.focus(window, cx));
        } else {
            self.focus.focus(window, cx);
        }
    }

    pub(super) fn owns_keys(&self, window: &Window, cx: &App) -> bool {
        self.input.read(cx).focus_handle(cx).is_focused(window) || self.focus.is_focused(window)
    }

    fn open_with_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use splat_content_ui::note_editor::callout::{Fold, callout};
        self.dm(window, cx, |model, _, _| {
            let at = model.window().start().get();
            if model.selection().is_none()
                && !model.is_source()
                && callout(&model.source()[at..]).is_some_and(|first| first.fold != Fold::None)
            {
                let (before, then) = ("", "\n\n");
                model.open_line(FreshLine { at, before, then });
            } else {
                model.open();
            }
        });
        self.keyboard_to_note(window, cx);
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
    pub(super) fn after_paint(&mut self, cx: &mut Context<Self>) -> bool {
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

    pub(super) fn say_at_caret(&mut self, words: &'static str, cx: &mut Context<Self>) {
        let selection = self.model.selection();
        self.hint = selection.map(|at| self.model.stamp((at, words)));
        cx.notify();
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
    pub(super) fn link_hints(&self, cx: &App) -> Vec<gpui::AnyElement> {
        use gpui::{InteractiveElement as _, IntoElement as _, StatefulInteractiveElement as _};
        use gpui::{Styled as _, div};
        let (links, input) = (&self.shown_links, self.input.read(cx));
        let view = self.model.display().filter(|_| !links.is_empty());
        let Some(lines) = view.and_then(|view| {
            field::AreaLines::visible(input, self.scroll.bounds(), view.text.len())
        }) else {
            return Vec::new();
        };
        let mut hints = Vec::new();
        for (range, target) in links {
            let range = range.start.max(lines.shown.start)..range.end.min(lines.shown.end);
            if range.is_empty() {
                continue;
            }
            lines.each(input, &range, |bounds| {
                let at = bounds.origin - self.origin;
                let (target, links) = (target.clone(), self.links.clone());
                hints.push(
                    div()
                        .id(("note-link-hint", hints.len()))
                        .absolute()
                        .left(at.x)
                        .top(at.y)
                        .w(bounds.size.width)
                        .h(bounds.size.height)
                        .tooltip(move |window, cx| {
                            let from = links.from.as_ref();
                            let target =
                                crate::gui::kit::markdown_source::resolve(target.clone(), from, cx);
                            let missing =
                                target.is_some_and(|to| field::missing_link(&to, &links, cx));
                            let hint = if missing {
                                "Ctrl+click or Ctrl+Enter to choose a destination."
                            } else {
                                "Click to edit. Ctrl+click or Ctrl+Enter to open."
                            };
                            crate::gui::kit::tooltip::line_tip(hint.into(), bounds)(window, cx)
                        })
                        .into_any_element(),
                );
            });
        }
        hints
    }
}

/// The bytes of `old` that an edit replaced to give `new`, with the caret after the edit.
fn replaced(old: &str, new: &str, selected: Range<usize>, caret: usize) -> Range<usize> {
    let kept = old
        .get(..selected.start)
        .zip(old.get(selected.end..))
        .is_some_and(|(before, after)| {
            new.strip_prefix(before)
                .is_some_and(|rest| rest.ends_with(after))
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
