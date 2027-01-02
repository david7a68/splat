//! One editor's state. `take` reads the text area into the model and `sync` shows the model in
//! the text area. Every act of the DM goes through `edit`, which ends a composition and a drag first.
use super::field;
use super::pointer::{Hit, Pointer};
use super::{Host, NoteEditor, NoteRead};
use crate::gui::kit::markdown::{
    HeadingFolds, LinkTarget, ProseSize, SourceProbe, found, heading_type, link_index_of, table,
};
use crate::gui::kit::markdown_source;
use crate::gui::theme::{S, Type, TypeFace as _, XS};
use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, Entity, EntityInputHandler as _,
    FocusHandle, Focusable as _, Pixels, Point, ScrollHandle, SharedString, Subscription, Window,
    div, point, prelude::*, px, size,
};
use gpui_component::input::{InputEvent, TextDecoration, TextareaState, WrappingIndent};
use splat_content_ui::note_editor::history::{
    self, BodyRevision, Change, Edit, Placement, Snapshot,
};
use splat_content_ui::note_editor::{common, line_end, line_start};
use splat_note_editor::table::Cell;
use splat_note_editor::{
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

pub(super) const LINK_HINT: &str =
    "Click to edit. Ctrl+Enter opens the link, and Ctrl+click opens it beside.";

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
    /// Keep the byte's line at this height in the column. Layout itself can change the
    /// scroll offset before we place the line, so remember the place before layout.
    Keep {
        at: usize,
        top: Pixels,
        from: Pixels,
    },
    /// The byte's line comes to the column's top, and a line of the first screen moves nothing.
    Passage(usize),
    Nearest,
    /// The caret after an edit.
    Written,
    /// The caret at the start of the text, with what stands above it when both fit.
    Start,
}

pub(super) struct Frame {
    pub ty: Type,
    pub size: Pixels,
    pub line: Pixels,
    /// The blanks that stand left of the open code.
    pub hang: Pixels,
    pub hole: Option<Range<usize>>,
    /// The least height of the open text.
    pub room: Option<Pixels>,
    pub writing: Option<usize>,
    pub tables: table::Editor,
    pub headings: HeadingFolds,
}

/// The empty room below the text, in the last frame.
#[derive(Default)]
pub(super) struct Below {
    view: Pixels,
    room: Pixels,
    /// The bar of Find is below the view.
    bar: bool,
    /// The bar closed: the view gets its room.
    grows: bool,
    /// The room when the DM last wrote.
    wrote: Pixels,
    /// The part that the text did not stand on before the frame. Only writing scrolls into it.
    pub free: Pixels,
}

pub struct NoteState {
    pub(super) model: NoteModel,
    pub(super) input: Entity<TextareaState>,
    pub(super) placeholder: SharedString,
    composed: bool,
    seated: Option<(Seat, Revision)>,
    /// The words with their styles, and the notes that their links could lead to.
    styled: (SharedString, Option<u64>),
    pub(super) skip_spelling: Vec<Range<usize>>,
    /// The words of links to notes that are not there.
    pub(super) missing: Vec<Range<usize>>,
    shown_links: Vec<(Range<usize>, LinkTarget)>,
    /// The words that have their own ground. The page paints it, below the marks of Find.
    grounds: Vec<(Range<usize>, gpui::Hsla)>,
    prose: Type,
    pub(super) words: SharedString,
    pub(super) reveal: Option<Reveal>,
    /// The text area asks for its caret when it gets the keyboard. Its next frame drops that.
    pub(super) view_stays: bool,
    /// The text ends a page that this column scrolls (`NoteEditor::above`).
    pub(super) page: Option<super::page::Page>,
    pub(super) edits: Vec<Edit>,
    pub(super) host: Host,
    pub(super) cache: Option<BodyRevision>,
    pub(super) asked: Option<BodyRevision>,
    flush_waits: bool,
    passage: Option<(Target, Range<usize>, Option<Instant>)>,
    pub(super) search: crate::gui::kit::FindHandle,
    pub(super) hint: Option<Stamped<(Selection, &'static str)>>,
    pub(super) focus: FocusHandle,
    pub(super) pointer: Pointer,
    /// Where the last click was in the note's content, and its byte.
    pub(super) last_click: Option<(Point<Pixels>, Stamped<NoteByte>)>,
    /// The words of the note took the press of the last release, and the note kept the keyboard.
    pub(super) took_press: bool,
    pub(super) goal: Option<Goal>,
    /// Where Page Up or Page Down puts the caret once the page is drawn at its new place.
    pub(super) turned: Option<Stamped<Point<Pixels>>>,
    pub(super) painted: Option<Stamped<(Option<Seat>, Option<Selection>)>>,
    pub(super) probe: SourceProbe,
    /// The empty line that waits for words. The last frame before a press gives it.
    writing: Option<Stamped<NoteByte>>,
    pub(super) scroll: ScrollHandle,
    pub(super) below: Below,
    pub(super) origin: Point<Pixels>,
    pub(super) drop_area: Bounds<Pixels>,
    pub(super) held_drop: Option<super::pointer::HeldDrop>,
    pub(super) picker: super::links::Links,
    /// The wrong words of this frame. Their lines are hidden while the DM does not write here.
    pub(super) marks: crate::gui::kit::spelling::Marks,
    pub(super) menu: Option<super::spelling::Popup>,
    pub(super) folded: super::folds::Kept,
    pub(super) escape_armed: bool,
    fitted: Option<(Type, Pixels, WrappingIndent)>,
    pub(super) size: ProseSize,
    pub(super) refit: bool,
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
                InputEvent::Blur => this.event(window, cx, |ed| ed.left(ed.model.dragging())),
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
            composed: false,
            seated: None,
            styled: Default::default(),
            missing: Vec::new(),
            grounds: Vec::new(),
            skip_spelling: Vec::new(),
            shown_links: Vec::new(),
            prose: Type::Prose,
            words: SharedString::default(),
            reveal: None,
            view_stays: false,
            page: None,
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
            took_press: false,
            goal: None,
            turned: None,
            painted: None,
            probe: SourceProbe::default(),
            writing: None,
            scroll: ScrollHandle::new(),
            below: Default::default(),
            origin: Point::default(),
            drop_area: Default::default(),
            held_drop: None,
            picker: Default::default(),
            marks: Default::default(),
            menu: None,
            folded: Default::default(),
            escape_armed: false,
            fitted: None,
            size: ProseSize::Usual,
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

    pub(super) fn edited(&mut self, edit: Option<Edit>) -> bool {
        let made = edit.is_some();
        self.edits.extend(edit);
        made
    }

    pub(super) fn window(&self) -> Range<usize> {
        let window = self.model.window();
        window.start().get()..window.end().get()
    }

    /// The type of the open text, with its size and its line.
    fn seat_type(&self) -> (Type, Pixels, Pixels) {
        let cell = |ty: Type| (ty, ty.size_px(), ty.line_px());
        let ty = match (self.model.active_cell(), self.model.seat_kind()) {
            (Some(Cell { row: 0, .. }), _) => return cell(Type::StatLabel),
            (Some(_), _) => return cell(Type::Stat),
            (_, Some(BlockKind::Heading(level))) => {
                let level = pulldown_cmark::HeadingLevel::try_from(level as usize);
                level.map_or(Type::Prose, heading_type)
            }
            (_, Some(BlockKind::Table)) => Type::Mono,
            (_, Some(BlockKind::Code)) => {
                let size = self.size.text(Type::Mono);
                return (Type::Mono, size, self.size.line(Type::Prose));
            }
            _ => self.prose,
        };
        (ty, self.size.text(ty), self.size.line(ty))
    }

    /// The blanks before the first letter of the open code.
    fn code_indent(&self) -> usize {
        let model = &self.model;
        let code = !model.is_source() && model.seat_kind() == Some(BlockKind::Code);
        let shown = model.display().filter(|_| code);
        shown.map_or(0, |shown| {
            shown.text.bytes().take_while(|&c| c == b' ').count()
        })
    }

    /// The block that the page shows as the text area.
    pub(super) fn open_seat(&self) -> Option<Seat> {
        self.model.seat().filter(|_| !self.model.covered())
    }

    fn hole(&self) -> Option<Range<usize>> {
        let (model, source) = (&self.model, self.model.source());
        let seat = self.open_seat()?.range();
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
            range: self.open_seat()?.range(),
            cell: self.model.active_cell(),
            projection: self.model.projection().cloned(),
            editor: self.input.clone(),
            grounds: self.grounds.clone(),
        })
    }

    pub(super) fn mark_passage(&mut self, bytes: Range<usize>, until: Option<Instant>) {
        self.reveal = None;
        self.passage = Some((target(&self.model), bytes, until));
    }

    /// A mark with an end goes with the caret too. The mark of a search has none: it stays while the
    /// text is the one that was searched.
    pub(super) fn passage(&self, cx: &App) -> Option<Range<usize>> {
        let (kept, bytes, until) = self.passage.as_ref()?;
        let shows = match until {
            Some(until) => cx.background_executor().now() < *until && *kept == target(&self.model),
            None => self.model.read(kept).is_some(),
        };
        shows.then(|| bytes.clone())
    }

    pub(super) fn owns_keys(&self, window: &Window, cx: &App) -> bool {
        self.input.read(cx).focus_handle(cx).is_focused(window) || self.focus.is_focused(window)
    }

    fn input_byte(&self, at: usize) -> Option<usize> {
        let model = &self.model;
        if !model.window().holds(at) {
            return None;
        }
        Some(model.shown(self.open_seat()?.seat(model.byte(at))?))
    }

    /// Where a byte is in the text area.
    pub(super) fn bounds_at(&self, at: usize, cx: &App) -> Option<Bounds<Pixels>> {
        let at = self.input_byte(at)?;
        self.input.read(cx).range_to_bounds(&(at..at))
    }

    pub(super) fn top_of(&self, at: usize, cx: &App) -> Option<Pixels> {
        let open = self
            .input_byte(at)
            .and_then(|at| field::AreaLines::top(self.input.read(cx), at));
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
            Some(Reveal::Keep { at, top, from }) => {
                return Some(Reveal::Keep {
                    at: kept(at..at).start,
                    top,
                    from,
                });
            }
            Some(Reveal::Passage(at)) => return Some(Reveal::Passage(kept(at..at).start)),
            Some(Reveal::Nearest | Reveal::Written | Reveal::Start) => return self.reveal,
            None => {}
        }
        let line = self.line_in_view(kept, cx);
        line.map(|(at, top)| self.keep_line(at, top))
    }

    /// The first line in view that `kept` leaves whole: where it is then, and how far it is below
    /// the column's top. A note at its top has none.
    pub(super) fn line_in_view(
        &self,
        kept: impl Fn(Range<usize>) -> Range<usize>,
        cx: &App,
    ) -> Option<(usize, Pixels)> {
        let below_top = self.origin.y < self.scroll.bounds().top();
        below_top.then(|| self.first_line(kept, cx)).flatten()
    }

    /// As [`Self::line_in_view`], also in a note at its top.
    pub(super) fn first_line(
        &self,
        kept: impl Fn(Range<usize>) -> Range<usize>,
        cx: &App,
    ) -> Option<(usize, Pixels)> {
        let (column, source) = (self.scroll.bounds(), self.model.source());
        let (input, open) = (self.input.read(cx), self.open_heights(cx));
        let rows = (0..).map(|row| column.top() + self.size.line(Type::Prose) * row as f32);
        let mut rows = rows.take_while(|y| *y < column.bottom());
        rows.find_map(|y| {
            let place = point(column.center().x, y);
            let at = if open.as_ref().is_some_and(|open| open.contains(&y)) {
                self.source_byte(input.index_for_mouse_position(place).0)?
            } else {
                self.now(self.probe.at(place)?)?.get()
            };
            let line = line_start(source, at)..line_end(source, at);
            let top = self.top_of(line.start, cx)? - column.top();
            let now = kept(line.clone());
            (!line.is_empty() && now.len() == line.len()).then_some((now.start, top))
        })
    }

    pub(super) fn caret_line(&self, cx: &App) -> Option<Bounds<Pixels>> {
        if self.model.covered() {
            let at = self.probe.point(self.model.selection()?.head.get())?;
            return Some(Bounds::new(at, size(px(0.), self.size.line(Type::Prose))));
        }
        let head = self.model.display()?.selection.head.get();
        self.input.read(cx).range_to_bounds(&(head..head))
    }

    pub(super) fn visible_caret(&self, cx: &App) -> Option<Bounds<Pixels>> {
        let column = self.scroll.bounds();
        self.caret_line(cx).filter(|caret| {
            !self.selecting() && caret.bottom() > column.top() && caret.top() < column.bottom()
        })
    }

    /// The words beside the caret, and where they go in the editor's content.
    pub(super) fn caret_hint(&self, cx: &App) -> Option<(&'static str, Point<Pixels>)> {
        let hint = self.hint.as_ref().and_then(|hint| self.model.read(hint));
        let hint = hint.filter(|(at, _)| Some(*at) == self.model.selection());
        let label = hint.map_or_else(|| self.model.pending_style(), |(_, words)| Some(*words))?;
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
            .filter(|_| !self.shown_links.is_empty() && !self.model.covered());
        let (input, column) = (self.input.read(cx), self.scroll.bounds());
        let lines = view.and_then(|view| field::AreaLines::visible(input, column, view.text.len()));
        let Some(lines) = lines else { return hints };
        for (range, target) in &self.shown_links {
            if range.end <= lines.shown.start || range.start >= lines.shown.end {
                continue;
            }
            let links = &self.host.links;
            let Some(target) = markdown_source::resolve(target.clone(), links.from.as_ref(), cx)
            else {
                continue;
            };
            let missing = field::missing_link(&target, links, cx);
            let words = if missing { CHOOSE_HINT } else { LINK_HINT };
            lines.each(input, range, |bounds| {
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

/// A number for the notes of the campaign. It changes when a link can lead to another note.
fn note_names(cx: &App) -> Option<u64> {
    link_index_of(cx).map(|index| index.generation())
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
            // Closed words under a phrase open while the DM composes it. Then it takes their place.
            if !std::mem::replace(&mut self.composed, true) && self.shows_hidden() {
                self.hint = None;
            }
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
        // Each way to write in the text area ends here: keys, an input method and a page.
        if replaced.is_some() && self.shows_hidden() {
            return self.sync(None);
        }
        let shown = (self.model.revision(), before);
        match self.model.type_display(&text, selection, replaced) {
            Taken::Edited(edit) => {
                self.seated = self.model.seat().map(|seat| (seat, self.model.revision()));
                self.edits.push(edit);
                self.pointer = Pointer::Idle;
                self.last_click = None;
                self.escape_armed = false;
                self.reveal_caret();
                self.show(shown, None);
            }
            Taken::Linked(edit) => {
                self.edits.push(edit);
                self.show(shown, None);
                self.links_selection(false);
            }
            Taken::Refused(reason) => {
                self.show(shown, None);
                self.say_at_caret(reason);
            }
            _ if self.model.selection() != before => {
                self.reveal_caret();
                self.moved();
            }
            _ => {}
        }
    }

    /// Words typed over drawn blocks go in place of all that is selected.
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

    /// The same, but a selection at rest stays as the page draws it. For an act that starts from a
    /// place on the page.
    pub(super) fn land(&mut self) {
        if self.model.resting() {
            self.commit();
        } else {
            self.settle();
        }
    }

    /// Also ends a composition. `true`: a drag went on until now.
    pub(super) fn end_drag(&mut self) -> bool {
        let held = self.model.dragging();
        self.dm(|_| ());
        if held {
            self.pointer = Pointer::Idle;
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
        let held = self.model.dragging();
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
            if self.model.revision() != revision {
                self.reveal = Some(Reveal::Written);
            }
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
        let (text, selection) = self.in_text_area(self.cx);
        let key = self.model.seat().map(|seat| (seat, self.model.revision()));
        let reseat = text != shown || self.seated != key;
        if reseat {
            if self.seated.is_some() {
                let (start, suffix) = common(&text, &shown);
                let range = start..text.len() - suffix;
                let words = &shown[start..shown.len() - suffix];
                self.area(|input, window, cx| input.set_value_in(range, words, window, cx));
            } else {
                self.area(|input, window, cx| input.set_value(shown.clone(), window, cx));
            }
            self.seated = key;
        }
        if reseat || text != self.styled.0 {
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
        state.missing.clear();
        let (source, start) = state.model.style_source();
        let mut style = markdown_source::style_from(source, start);
        state.shown_links.clear();
        if source.contains(['[', '<']) || source.contains("://") {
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
            // The words of a link look as the reader draws them.
            let links = &state.host.links;
            for (range, target) in &state.shown_links {
                let to = markdown_source::resolve(target.clone(), links.from.as_ref(), self.cx);
                let missing = to
                    .as_ref()
                    .is_some_and(|to| field::missing_link(to, links, self.cx));
                let own = |look: &&mut TextDecoration| {
                    range.start <= look.range.start && look.range.end <= range.end
                };
                for look in style.decorations.iter_mut().filter(own) {
                    if to.is_some() {
                        markdown_source::link_words(&mut look.style, missing);
                    } else {
                        look.style.color = None;
                    }
                }
                if missing {
                    state.missing.push(range.clone());
                }
            }
        }
        state.grounds.clear();
        for look in &mut style.decorations {
            let ground = look.style.background_color.take();
            let ground = ground.map(|color| (look.range.clone(), color));
            state.grounds.extend(ground);
        }
        state.skip_spelling = style.skip_spelling;
        state.styled = (text, note_names(self.cx));
        state.prose = style.prose;
        self.area(|input, _, cx| input.set_decorations(style.decorations, cx));
    }

    pub(super) fn paste_words(&mut self, words: &str) -> bool {
        let edit = self.program(|model| model.insert(words));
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
        let at = Some(crate::design::ResultOrder::letter());
        field::set_typed(at, &self.s.focus, self.window, self.cx);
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
        // A heading can match the title halfway through typing it. Keep the line visible
        // at this editor's caret, including the selection its own Undo or Redo restores.
        let old = self.model.header();
        let source = self.model.is_source();
        let covered = |s: Selection| !source && (old..now.header).contains(&s.range().start);
        // Hiding the line during a drag would move the rows and invalidate the grip.
        let keep_header = old == now.header
            || self.model.selection().is_some_and(covered)
            || (!source && old < now.header && self.selecting());
        if keep_header && self.cache == Some(now.revision) && self.edits.is_empty() {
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
        if !known {
            self.seated = None;
        }
        let path = path.unwrap_or_else(|| {
            let changes = history::changes_between(self.model.source(), &now.words);
            changes.into_iter().map(|change| (change, None)).collect()
        });
        let header = match path.last() {
            Some((_, Some(at))) if asked == Some(now.revision) && covered(at.selection) => old,
            _ => now.header,
        };
        // Only a selection that a change states moves the view.
        let stated = path.iter().any(|(_, stated)| stated.is_some());
        let view = (!stated).then(|| self.hold_view(&path, self.cx));
        // Hiding the title moves the paragraph between clicks without changing its words.
        let click = self
            .last_click
            .filter(|_| !source && old < header && self.cache == Some(now.revision))
            .and_then(|(point, byte)| Some((point, *self.model.read(&byte)?)));
        self.program(|model| {
            if let Some(selection) = model.selection().filter(|_| !known) {
                model.set_selection(model.caret(selection.head.get()));
            }
            model.follow(&now.words, header, &path);
        });
        if let Some(view) = view {
            self.reveal = view;
        }
        self.cache = Some(now.revision);
        self.picker.follow(now);
        self.last_click = click
            .filter(|(_, byte)| self.model.window().holds(byte.get()))
            .map(|(point, byte)| (point, self.model.stamp(byte)));
        if !known {
            self.pointer = Pointer::Idle;
        }
        self.cx.notify();
    }

    /// The empty room below the text. When the keyboard leaves, the room that the text stands on
    /// stays, so the text keeps its place, also when the bar of Find closes below it. Another
    /// larger view starts without it, and so does a note that fits the view.
    pub(super) fn room_below(&mut self, scrolls: bool, bar: bool) -> Pixels {
        let (view, scroll) = (self.scroll.bounds().size.height, self.scroll.offset().y);
        let (line, most) = (self.size.line(Type::Prose), super::page::writing_room(view));
        let longest = self.scroll.max_offset().y;
        let (hidden, room) = ((longest + scroll).max(px(0.)), self.below.room);
        let fits = longest <= (room - line).max(px(0.));
        let used = match scrolls && scroll < px(0.) && !fits {
            true => (room - hidden).max(px(0.)),
            false => px(0.),
        };
        let writes = self.model.seat().is_some() && self.owns_keys(self.window, self.cx);
        let closed = std::mem::replace(&mut self.below.bar, bar) && !bar;
        let grown = std::mem::replace(&mut self.below.grows, closed);
        let room = match scrolls && writes {
            // The view of the last frame can be lower than this one: the bar of Find closes.
            true => std::mem::replace(&mut self.below.wrote, most).max(most),
            // The next frame takes away what the text does not stand on.
            false if closed && used > px(0.) => used + most,
            false if view > self.below.view && !grown => px(0.),
            false => used,
        };
        let free = room.max(line) - used.max(line);
        (self.below.view, self.below.room, self.below.free) = (view, room, free);
        room
    }

    pub(super) fn frame(&mut self, given: &NoteEditor) -> Frame {
        let before = std::mem::replace(&mut self.host, given.host.clone());
        self.size = given.size;
        if let Some(scroll) = &given.scroll {
            self.scroll = scroll.clone();
        }
        let page = given.above.is_some();
        // Changing from a plan to the full note can move the typed line
        // below the view even when the editor gets taller.
        if self.page.is_some()
            && !page
            && self.visible_caret(self.cx).is_some()
            && self.owns_keys(self.window, self.cx)
        {
            self.reveal.get_or_insert(Reveal::Nearest);
        }
        self.page = page.then(|| self.page.take().unwrap_or_default());
        self.s.page_scrolled(self.window, self.cx);
        if !self.cx.has_active_drag() {
            self.held_drop = None;
        }
        let place = |managed: Option<Managed>| managed.map(|managed| managed as usize);
        if place(before.managed) != place(self.host.managed) {
            // The words stay, so a passage that shows before the first frame keeps its mark.
            let kept = self.passage(self.cx).is_some();
            self.program(|model| model.set_managed(given.host.managed));
            let now = target(&self.model);
            self.passage = self.passage.take().filter(|_| kept);
            if let Some((shown, ..)) = &mut self.passage {
                *shown = now;
            }
        }
        self.follow(&given.snapshot);
        self.links_given(given.note_links.clone());
        given.note_links.resume_name(&given.snapshot, &mut |place| {
            self.resume_name(&given.snapshot.words, place)
        });
        if !self.composing() && self.model.rest() {
            self.sync(None);
        }
        if self.styled.1 != note_names(self.cx) {
            self.restyle(self.styled.0.clone());
        }
        let headings = self.keep_folds(&given.snapshot);
        let menu = super::spelling::menu_id(&self.cx.entity());
        let menu = crate::gui::kit::menu::is_open(&menu, self.window, self.cx);
        let marked = menu || self.owns_keys(self.window, self.cx);
        self.marks = crate::gui::kit::spelling::Marks::default().hidden(!marked);
        // The rows keep their heights while the pointer is held, so a drag selects what it points at.
        if !self.selecting() {
            let line = self.model.writing_line();
            self.writing = line.map(|line| self.model.stamp(line));
        }
        let model = &self.model;
        let writing = self.writing.and_then(|line| model.carry(&line));
        let writing = writing.map(NoteByte::get);
        let now = model.stamp((model.seat(), model.selection()));
        let last = self.s.painted.replace(now);
        let same = last.is_some_and(|last| self.model.read(&last).is_some());
        let (hole, (ty, size, line)) = (self.hole(), self.seat_type());
        let fresh = hole.as_ref().filter(|_| self.model.has_fresh_room());
        let writing = fresh.map_or(writing, |hole| Some(hole.start));
        // The drawn block does not indent the rows of a wrapped line. It draws code in a list
        // without the indent of the item, so in open code these blanks hang at the left.
        let hang = " ".repeat(self.code_indent());
        let hang = crate::gui::kit::measure::shaped(self.window, ty.font(), size, &hang);
        let wraps = match hang > px(0.) {
            true => WrappingIndent::Same,
            false => WrappingIndent::None,
        };
        // The text area counts its rows in the font of its last layout: fit it once more after a
        // frame in a new font.
        if std::mem::take(&mut self.refit) {
            self.area(|input, _, cx| input.set_auto_grow(1, usize::MAX, cx));
        }
        if hole.is_some() && self.fitted != Some((ty, size, wraps)) {
            self.fitted = Some((ty, size, wraps));
            self.area(|input, window, cx| input.set_wrapping_indent(wraps, window, cx));
            self.refit = true;
            crate::gui::kit::refresh_next_frame(self.window);
        }
        let (state, drawn) = (self.cx.entity(), self.model.stamp(()));
        let active = self.model.active_cell();
        let rows = self.input.read(self.cx).display_map().display_row_count();
        // Blocks that open together are the lines of one text. The text takes the height that the
        // blocks have, so nothing below it moves.
        let several = same && active.is_none() && self.model.seat_kind().is_none();
        let room = hole.as_ref().filter(|_| several);
        let room = room.and_then(|hole| self.probe.apart(hole));
        let line = room.map_or(line, |room| (room / rows as f32).clamp(size, line));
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
            size,
            line,
            hang,
            hole,
            room,
            writing,
            tables,
            headings,
        }
    }

    pub(super) fn toggle_source(&mut self) {
        self.land();
        if let Some(caret) = self.visible_caret(self.cx) {
            let top = caret.top() - self.scroll.bounds().top();
            let at = self.read().caret();
            let view = self.keep_line(at, top);
            self.reveal.get_or_insert(view);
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
