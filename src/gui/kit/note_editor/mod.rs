//! The note editor. The Reader draws every block of the note except the open one, which is a text
//! area in its place. Each edit goes to the caller's draft, which owns the words and their Undo.
use super::button::element_name;
use super::field::{self, Links};
use super::markdown::{Landing, Markdown, Previews, ProseSize, TaskEnd, View, Visual};
use super::{Chord, KeyRow, find, properties, target};
use crate::gui::theme::{FOCUS_WIDTH, HAIRLINE_WIDTH, NOTE_MEASURE, S, Type};
use crate::gui::theme::{TypeExt as _, TypeFace as _, XS, colors};
use crate::lookup::{NoteFile, card::Destination};
use gpui::{
    Action, AnyElement, App, Div, DragMoveEvent, ElementId, Entity, MouseButton, MouseDownEvent,
    Pixels, ScrollHandle, SharedString, Window, div, point, prelude::*, px, size,
};
use gpui_component::Sizable as _;
use gpui_component::input::Textarea;
use pointer::{Dropped, Press};
use splat_content_ui::note_editor::history::{Applied, BodyRevision, Edit, Snapshot};
use splat_note_editor::{Managed, NoteModel};
use state::{Ed, Frame, NoteState, edit, event};
use std::ops::Range;
use std::rc::Rc;

mod choices;
mod commands;
mod folds;
mod handle;
mod keys;
mod link_layer;
mod link_source;
mod links;
mod page;
mod pointer;
mod results;
mod spelling;
mod state;
#[cfg(test)]
pub(crate) mod tests;

pub(crate) use link_source::NoteRoll;
pub use link_source::{
    Attached, EntryName, Made, MadeFile, MadeKind, MadeStep, NamePlace, NewImage, NewNote, NoteKey,
    NoteLink, NoteLinks, NpcAction, NpcCard,
};

pub const EMPTY_HINT: &str = "Nothing written yet. Type [[ to link a note, or / for commands.";
const LIBRARY_WRAP_MARGIN: Pixels = px(10.0);

type OnEdit = Rc<dyn Fn(Edit, BodyRevision, &mut Window, &mut App) -> Option<EditAnswer>>;
type OnStep = Rc<dyn Fn(bool, &mut Window, &mut App) -> Option<Snapshot>>;
type OnMove = Rc<dyn Fn(&mut Window, &mut App)>;

pub(crate) fn frame_inset() -> Pixels {
    XS + FOCUS_WIDTH
}

pub struct EditAnswer {
    pub applied: Option<Applied>,
    pub now: Snapshot,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteRead {
    pub words: SharedString,
    pub selection: Range<usize>,
    pub reversed: bool,
    /// `None` while an edit waits for the draft.
    pub revision: Option<BodyRevision>,
}

impl NoteRead {
    pub fn caret(&self) -> usize {
        if self.reversed {
            self.selection.start
        } else {
            self.selection.end
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct NoteHandle(Entity<NoteState>);

#[derive(Clone, Copy, PartialEq)]
enum Height {
    Content,
    Fill,
    Card,
    Rows(usize),
}

impl Height {
    fn fills(self) -> bool {
        matches!(self, Self::Fill | Self::Card)
    }
}

#[derive(Clone, Default)]
struct Host {
    links: Links,
    on_edit: Option<OnEdit>,
    on_step: Option<OnStep>,
    on_move: Option<OnMove>,
    managed: Option<Managed>,
    /// The note's file, where its images go.
    file: Option<Rc<std::path::Path>>,
    /// Ctrl+Enter with no link at the caret is a key of the page.
    page_takes_ctrl_enter: bool,
}

#[derive(IntoElement)]
pub struct NoteEditor {
    id: ElementId,
    snapshot: Snapshot,
    note_links: NoteLinks,
    host: Host,
    scroll: Option<ScrollHandle>,
    handle: Option<NoteHandle>,
    name: Option<SharedString>,
    height: Height,
    visual: Visual,
    rolls: Option<uuid::Uuid>,
    entry: Option<SharedString>,
    marked_by_caller: bool,
    /// The editor draws its own search bar.
    search_bar: bool,
    separate_results: bool,
    typed_here: bool,
    in_tile: bool,
    size: ProseSize,
    prose_measure: Pixels,
    landing: Option<Landing>,
    find: Option<find::FindHandle>,
    above: Option<AnyElement>,
}

pub(crate) fn tile(
    id: ElementId,
    snapshot: Snapshot,
    links: NoteLinks,
    size: ProseSize,
) -> NoteEditor {
    NoteEditor::new(id, snapshot, links)
        .marked_by_caller()
        .in_tile(size)
}

impl NoteEditor {
    pub fn new(id: impl Into<ElementId>, snapshot: Snapshot, note_links: NoteLinks) -> Self {
        Self {
            id: id.into(),
            snapshot,
            note_links,
            host: Host::default(),
            scroll: None,
            handle: None,
            name: None,
            height: Height::Content,
            visual: Visual::default(),
            rolls: None,
            entry: None,
            marked_by_caller: false,
            search_bar: true,
            separate_results: false,
            typed_here: false,
            in_tile: false,
            size: ProseSize::Usual,
            prose_measure: NOTE_MEASURE,
            landing: None,
            find: None,
            above: None,
        }
    }

    properties! {
        name(text),
        entry(text),
        typed_here(bool),
        marked_by_caller,
        /// The caller draws the results itself (`NoteHandle::result_lines`).
        separate_results,
    }

    /// The DM moved the caret without an edit.
    pub fn on_move(mut self, act: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.host.on_move = Some(Rc::new(act));
        self
    }

    pub fn handle(mut self, handle: &NoteHandle) -> Self {
        self.handle = Some(handle.clone());
        self
    }

    pub fn fill(mut self) -> Self {
        self.height = Height::Fill;
        self
    }

    /// A card marks the active editor itself. Its Find row moves when the DM pans.
    pub(crate) fn fill_card(mut self) -> Self {
        self.height = Height::Card;
        self.marked_by_caller()
    }

    /// Ctrl+Enter opens the link at the caret. With no link there, and after a link that the DM
    /// just picked, it goes on to the page.
    pub(crate) fn page_takes_ctrl_enter(mut self, takes: bool) -> Self {
        self.host.page_takes_ctrl_enter = takes;
        self
    }

    pub fn rows(mut self, rows: usize) -> Self {
        self.height = Height::Rows(rows);
        self
    }

    /// The top of the page that this editor scrolls: `page` stands above the text in the same
    /// column. It is no part of the note, and a change of its height moves no line that the DM
    /// types or reads. For an editor that scrolls by itself (`fill`, `rows`).
    pub(crate) fn above(mut self, page: impl IntoElement) -> Self {
        self.above = Some(page.into_any_element());
        self
    }

    pub fn on_note_link(mut self, act: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.host.links.on_note = Some(Rc::new(act));
        self
    }

    pub(crate) fn previews(mut self, previews: Previews) -> Self {
        self.visual.previews = Some(previews);
        self
    }

    pub(crate) fn task_end(mut self, end: Option<TaskEnd>) -> Self {
        self.visual.task_end = end;
        self
    }

    pub(crate) fn on_embed(
        mut self,
        act: impl Fn(&NoteFile, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.visual.on_embed = Some(Rc::new(act));
        self
    }

    pub(crate) fn on_destination(
        mut self,
        act: impl Fn(&Destination, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.visual.on_destination = Some(Rc::new(act));
        self
    }

    pub fn on_table(
        mut self,
        act: impl Fn(crate::roll_table::TableAct, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.host.links.on_table = Some(Rc::new(act));
        self
    }

    pub fn on_edit(
        mut self,
        act: impl Fn(Edit, BodyRevision, &mut Window, &mut App) -> Option<EditAnswer> + 'static,
    ) -> Self {
        self.host.on_edit = Some(Rc::new(act));
        self
    }

    /// Undo (`true`) and Redo of the draft.
    pub fn on_step(
        mut self,
        act: impl Fn(bool, &mut Window, &mut App) -> Option<Snapshot> + 'static,
    ) -> Self {
        self.host.on_step = Some(Rc::new(act));
        self
    }

    pub fn document(mut self, file: impl Into<Option<NoteFile>>) -> Self {
        self.host.links.from = file.into();
        self
    }

    pub fn rolls_of(mut self, id: impl Into<Option<uuid::Uuid>>) -> Self {
        self.rolls = id.into();
        self
    }

    /// The page's own column scrolls the note.
    pub fn scroll_in(mut self, scroll: &ScrollHandle) -> Self {
        self.scroll = Some(scroll.clone());
        self
    }

    pub fn lands(mut self, landing: &Landing) -> Self {
        self.landing = Some(landing.clone());
        self
    }

    pub(super) fn in_tile(mut self, size: ProseSize) -> Self {
        (self.in_tile, self.size) = (true, size);
        self.measure(size.measure())
    }

    /// The width of the lines, for a place that gives them another one than a note has.
    pub(crate) fn measure(mut self, measure: Pixels) -> Self {
        self.prose_measure = measure;
        self
    }

    pub fn find(mut self, find: &find::FindHandle) -> Self {
        self.find = Some(find.clone());
        self.search_bar = false;
        self
    }

    pub(crate) fn search_in(mut self, find: &find::FindHandle) -> Self {
        self.find = Some(find.clone());
        self
    }

    pub fn file(mut self, path: impl Into<Rc<std::path::Path>>) -> Self {
        self.host.file = Some(path.into());
        self
    }

    pub fn managed(mut self, managed: Managed) -> Self {
        self.host.managed = Some(managed);
        self
    }

    fn part(&self, part: &'static str) -> ElementId {
        ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), part.into())
    }

    fn area(&self, state: &Entity<NoteState>, frame: &Frame, cx: &mut App) -> AnyElement {
        let editor = state.read(cx);
        let (input, line) = (editor.input.clone(), frame.line);
        let side = gpui_component::Size::XSmall.input_px();
        let ends = editor
            .open_seat()
            .zip(editor.model.selection())
            .map_or(field::SelectionEnds::BOTH, |(seat, selection)| {
                field::SelectionEnds::in_part(&selection.range(), &seat.range())
            });
        let textarea = Textarea::new(&input)
            .appearance(false)
            .aria_label(self.name.clone().unwrap_or_default())
            .with_size(gpui_component::Size::XSmall)
            .w_full()
            .font(frame.ty.font())
            .text_size(frame.size)
            .line_height(line);
        let (marks, links, repairs) = (state.clone(), state.clone(), state.clone());
        let whole: field::LinkAt = Rc::new(move |at, cx| {
            let state = links.read(cx);
            state.source_link(state.source_byte(at)?, cx)
        });
        let (presses, area_input, follows) = (state.clone(), input.clone(), whole.clone());
        let area = div()
            .relative()
            .ml(-side - frame.hang)
            .mr(-(side + LIBRARY_WRAP_MARGIN))
            .ty(frame.ty)
            .text_size(frame.size)
            .line_height(line)
            .text_color(colors().text)
            .when_some(frame.room, Styled::min_h)
            // The text area lays out a placeholder on one line. Let the note wrap its own hint.
            .when(
                !editor.placeholder.is_empty()
                    && editor.words.is_empty()
                    && input.read(cx).value().is_empty(),
                |area| {
                    area.child(
                        super::secondary_text(editor.placeholder.clone())
                            .absolute()
                            .left(side)
                            .right(side + LIBRARY_WRAP_MARGIN),
                    )
                },
            )
            .child(textarea)
            .children(editor.view_stays.then(|| {
                let state = state.clone();
                super::on_prepaint(move |_, window, cx| {
                    window.take_autoscroll();
                    state.update(cx, |state, _| state.view_stays = false);
                })
            }))
            .child(super::on_paint(move |_, window, cx| {
                marks.update(cx, |state, cx| state.paint_spelling(window, cx));
            }))
            .child(field::caret_mark(input.clone(), ends))
            .capture_any_mouse_down(move |down, window, cx| {
                if presses.read(cx).off_open_row(down.position.y) {
                    return window.prevent_default();
                }
                let (left, follow) = (down.button == MouseButton::Left, down.modifiers);
                if !left || follow.secondary(cx) {
                    edit(&presses, window, cx, |_| ());
                }
                if left {
                    // The press that follows a link leaves the caret and the selection.
                    let link = field::link_press(&area_input, &follows, down, window, cx);
                    let press = link.map_or(Press::At, |_| Press::Control);
                    event(&presses, window, cx, |ed| ed.pointer_down(press, down));
                    claim_press(window, cx);
                }
            });
        let area = field::follow_links_in(
            area,
            &input,
            self.host.links.clone(),
            whole,
            Some(Rc::new(move |byte, window, cx| {
                edit(&repairs, window, cx, |ed| {
                    if let Some(at) = ed.source_byte(byte) {
                        ed.change_link(at);
                    }
                });
            })),
        );
        let (above, below) = state.read(cx).model.fresh_gaps();
        let blank = self.size.line(Type::Prose);
        div()
            .w_full()
            .when(above, |frame| frame.pt(blank))
            .when(below, |frame| frame.pb(blank))
            .child(area)
            .into_any_element()
    }

    /// The note as the Reader draws it, with the open block's text area in its place.
    fn document_view(
        &self,
        state: &Entity<NoteState>,
        frame: Frame,
        find: &find::FindHandle,
        area: Option<AnyElement>,
        cx: &mut App,
    ) -> AnyElement {
        let editor = state.read(cx);
        let (model, words) = (&editor.model, editor.words.clone());
        let drawn = model.stamp(());
        let Range { start, end } = editor.window();
        let view = if model.is_source() {
            View::Literal
        } else {
            let mut visual = self.visual.clone().at(editor.read().revision);
            if visual.task_end.is_some() {
                let input = editor.input.read(cx);
                visual.task_input = (!input.is_composing()).then(|| input.value());
            }
            let edits = state.clone();
            visual.edit_embed = Some(Rc::new(move |range, window, cx| {
                edit(&edits, window, cx, |ed| {
                    if let Some(range) = ed.now_range(&range) {
                        ed.edit_range(range, true);
                    }
                });
            }));
            View::Formatted(visual)
        };
        let fresh = model
            .fresh_line()
            .filter(|line| line.at == start && start < end);
        let seat = frame.hole.filter(|_| fresh.is_none());
        let nested = model.is_nested();
        let (repairs, presses, ticks) = (state.clone(), state.clone(), state.clone());
        let (replacing, editing) = (state.downgrade(), state.downgrade());
        let links = &self.host.links;
        let mut reader = Markdown::new(self.part("document"), words)
            .start(start)
            .end(end)
            .editor(view)
            .on_missing_link(move |at, window, cx| {
                edit(&repairs, window, cx, |ed| {
                    if let Some(at) = ed.now(at) {
                        ed.change_link(at.get());
                    }
                });
            })
            .document(links.from.clone())
            .rolls_of(self.rolls)
            .jump_in(&editor.scroll)
            .find(find)
            .find_input(editor.find_input())
            .passage(editor.passage(cx))
            .replace(find::Replacer {
                editor: state.entity_id(),
                edit: Rc::new(move |found, window, cx| {
                    let editor = editing.upgrade();
                    editor.is_some_and(|editor| {
                        edit(&editor, window, cx, |ed| ed.edit_match(&drawn, found))
                    })
                }),
                apply: Rc::new(move |query, ranges, with, window, cx| {
                    let editor = replacing.upgrade();
                    editor.map_or(find::Replaced::Changed, |editor| {
                        edit(&editor, window, cx, |ed| {
                            ed.replace(&drawn, query, ranges, with)
                        })
                    })
                }),
            })
            .source_probe(&editor.probe)
            .spelling(Some(editor.marks.clone()))
            .table_editor(frame.tables)
            .heading_folds(frame.headings)
            .on_press_source(move |at, down, window, cx| {
                let press = at.map_or(Press::Control, |_| Press::At);
                event(&presses, window, cx, |ed| ed.pointer_down(press, down));
            })
            .on_task_press(move |act, window, cx| {
                edit(&ticks, window, cx, |ed| ed.toggle_task(act.at));
            })
            .on_table_rc(links.on_table.clone())
            .selection(model)
            .sized(self.size)
            .prose_width(self.prose_measure)
            .wide_tables();
        if self.in_tile {
            reader = reader.tile_editor();
        }
        if let Some(line) = frame.writing {
            reader = reader.writing(line);
        }
        if model.has_fresh_room() {
            reader = reader.fresh();
        }
        if let Some(landing) = &self.landing {
            reader = reader.lands(landing);
        }
        if let Some(entry) = self.entry.clone() {
            reader = reader.entry(entry);
        }
        if let Some(managed) = self.host.managed {
            reader = reader.managed(managed);
        }
        if let Some(on_note) = links.on_note.clone() {
            reader = reader.on_own_note(move |note, window, cx| on_note(note, window, cx));
        }
        match (seat, area) {
            // The text area has the keys, and the page draws its block.
            (None, Some(area)) if model.covered() => {
                let keys = div().absolute().w_full().h_0().overflow_hidden();
                let page = div().relative().w_full();
                page.child(keys.child(area))
                    .child(reader)
                    .into_any_element()
            }
            (None, Some(area)) => {
                let column = super::v_flex().w_full();
                let line = div().w_full().max_w(self.prose_measure).child(area);
                column.child(line).child(reader).into_any_element()
            }
            (Some(seat), Some(area)) => reader.hole(seat, area, nested).into_any_element(),
            _ => reader.into_any_element(),
        }
    }

    /// The part that has the note's keyboard and takes its presses.
    fn keyed(
        &self,
        part: Div,
        state: &Entity<NoteState>,
        find: &find::FindHandle,
        at_rest: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        let editor = state.read(cx);
        let mut context = field::input_context(NOTE_EDITOR, editor.input.read(cx).is_composing());
        if !self.snapshot.steps && !editor.input.read(cx).is_composing() {
            context.add(field::UNEDITED);
        }
        if editor.picker.open.is_some() {
            context.add("LinkPicker");
        } else if editor.escape_armed {
            context.add("NoteEscaped");
        }
        if !self.in_tile && editor.picker.open.is_none() {
            context.add(NOTE_LEVELS);
        }
        let right = state.clone();
        let (search, replace) = (find.clone(), find.clone());
        let (reading, editing) = (NoteHandle(state.clone()), NoteHandle(state.clone()));
        let part = part
            .key_context(context)
            .track_focus(&editor.focus.clone().tab_stop(at_rest))
            .ty(Type::Prose)
            .text_size(self.size.text(Type::Prose))
            .line_height(self.size.line(Type::Prose))
            .text_color(colors().text)
            .on_mouse_down(MouseButton::Left, press_beside(state))
            .capture_any_mouse_down(move |down, window, cx| {
                if down.button == MouseButton::Right
                    && event(&right, window, cx, |ed| {
                        ed.land();
                        ed.context_menu(Some(down.position))
                    })
                {
                    claim_press(window, cx);
                    cx.stop_propagation();
                }
            })
            .on_action(move |_: &find::Find, window, cx| {
                search.in_editor(|cx| reading.find_selection(cx), false, window, cx);
            })
            .on_action(move |_: &find::FindReplace, window, cx| {
                replace.in_editor(|cx| editing.find_selection(cx), true, window, cx);
            });
        keys::keys(part, state, self.in_tile)
            .children(link_layer::layer(state, &self.id, window, cx))
    }

    fn with_search(&self, frame: Div, find: &find::FindHandle) -> Div {
        let (fill, scrolls) = (self.height.fills(), self.height != Height::Content);
        let frame = frame.when(fill, |frame| frame.flex_1().min_h_0());
        let column = super::v_flex()
            .w_full()
            .when(fill, |column| column.h_full());
        let column = column.child(frame);
        if !find.is_open() {
            return column;
        }

        let bar = super::FindBar::new(self.part("find"), find)
            .editable()
            .placeholder("Find in note");
        let (start, end) = (
            super::layer::scroll_room_start(frame_inset()),
            super::layer::room_end(),
        );
        let row = div().relative().w_full().pt(S).child(bar);
        let row = match self.height {
            Height::Fill => row.child(super::results::keep_tools_clear()),
            Height::Card => row.child(super::results::keep_clear()),
            // The page scrolls the whole field clear.
            Height::Content | Height::Rows(_) => row,
        };
        column
            .relative()
            .when(scrolls, |column| column.child(start))
            .child(row)
            .when(scrolls, |column| column.child(end))
    }
}

/// A press that nothing in the note took goes to the row at its height.
fn press_beside(
    state: &Entity<NoteState>,
) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + Clone + 'static {
    let state = state.clone();
    move |down, window, cx| {
        if !window.default_prevented() && state.read(cx).beside_rows(down.position.y) {
            event(&state, window, cx, |ed| ed.pointer_down(Press::At, down));
            claim_press(window, cx);
        }
    }
}

/// Keeps what a drag brings over the editor, and draws its caret.
fn holds<T: Clone + 'static>(
    state: &Entity<NoteState>,
    what: fn(T) -> Dropped,
) -> impl Fn(&DragMoveEvent<T>, &mut Window, &mut App) + 'static {
    let state = state.clone();
    move |event, _, cx| {
        let what = what(event.drag(cx).clone());
        state.update(cx, |state, cx| {
            state.hold_drop(what, event.event.position, cx)
        });
    }
}

/// Keeps a press from the text area and from the window's own text selection.
fn claim_press(window: &mut Window, cx: &mut App) {
    window.prevent_default();
    gpui_component::GlobalState::init(cx);
    gpui_component::GlobalState::suppress_text_selection(cx);
}

/// Follows the pointer in the whole window: a drag goes on past the editor's edge.
fn watch(state: &Entity<NoteState>) -> impl IntoElement + use<> {
    let state = state.clone();
    super::on_paint(move |bounds, window, cx| {
        state.update(cx, |s, cx| Ed { s, window, cx }.painted_frame(bounds));
        let (moves, ups) = (state.clone(), state.clone());
        window.on_mouse_event(move |moved: &gpui::MouseMoveEvent, phase, window, cx| {
            if phase.capture() && moves.read(cx).selecting() && !cx.has_active_drag() {
                let held = moved.pressed_button == Some(MouseButton::Left);
                event(&moves, window, cx, |ed| {
                    ed.pointer_moved(moved.position, held)
                });
            }
        });
        window.on_mouse_event(move |up: &gpui::MouseUpEvent, phase, window, cx| {
            if phase.capture() && ups.update(cx, |state, _| state.page_pressed(false)) {
                window.refresh();
            }
            if !phase.capture() || up.button != MouseButton::Left {
                return;
            }
            let at = up.position;
            let drops = cx.has_active_drag();
            if drops && !ups.read(cx).drops_at(at) {
                return;
            }
            let took = event(&ups, window, cx, |ed| {
                if !drops {
                    return ed.pointer_up(at);
                }
                ed.cx.stop_active_drag(ed.window);
                ed.drop_held(at);
                true
            });
            if took {
                cx.stop_propagation();
            }
        });
    })
}

fn keep_place(state: &Entity<NoteState>, cx: &App) -> Option<impl IntoElement + use<>> {
    let editor = state.read(cx);
    let (reveal, page) = (editor.reveal.is_some(), editor.page.is_some());
    let caret = editor.visible_caret(cx).is_some();
    let (state, scroll) = (state.clone(), editor.scroll.clone());
    let previous = scroll.bounds().size;
    (reveal || page || caret).then(|| {
        super::on_paint(move |_, window, cx| {
            let now = scroll.bounds().size;
            let smaller = now.height < previous.height || now.width < previous.width;
            let smaller = caret && smaller;
            if (reveal || page || smaller)
                && state.update(cx, |state, cx| state.after_paint(smaller, window, cx))
            {
                super::refresh_next_frame(window);
            }
        })
    })
}

fn caret_hint(state: &NoteState, window: &mut Window, cx: &App) -> Option<Div> {
    let (label, at) = state.caret_hint(cx)?;
    let width = super::measure::width(window, Type::Small, label) + S;
    let last = state.scroll.bounds().size.width - width;
    let hint = div().absolute().top(at.y).left(at.x.min(last).max(px(0.)));
    let hint = hint.px(XS).bg(colors().selected);
    Some(hint.child(super::text(Type::Small, colors().text, label)))
}

/// A note that is a page has no box. While the DM writes, the text cursor shows the keyboard.
/// `marked`: a line beside the text shows it. What stands above the text has no line.
fn page_frame(marked: Option<&Entity<NoteState>>, inset: Pixels) -> Div {
    let mark = marked.cloned().map(|state| {
        super::on_paint(move |mut line, window, cx| {
            let page = state.read(cx).page.as_ref();
            let top = page.map_or(line.top(), page::Page::text_top);
            let top = top.clamp(line.top(), line.bottom());
            line.size = size(FOCUS_WIDTH, line.bottom() - top);
            line.origin = point(line.left() + inset - frame_inset(), top);
            window.paint_quad(gpui::fill(line, colors().focus));
        })
    });
    div()
        .child(super::markdown::select::field())
        .relative()
        .flex()
        .items_center()
        .min_h(Type::Prose.line_px())
        .px(inset)
        .children(mark)
}

impl RenderOnce for NoteEditor {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = match &self.handle {
            Some(handle) => handle.0.clone(),
            None => window.use_keyed_state(self.id.clone(), cx, |window, cx| {
                NoteState::new(SharedString::default(), NoteModel::new(""), window, cx)
            }),
        };
        let (fill, scrolls) = (self.height.fills(), self.height != Height::Content);
        let (frame, room, find) = state.update(cx, |s, cx| {
            let mut editor = Ed { s, window, cx };
            let find = self.find.clone().unwrap_or(editor.search.clone());
            let bar = self.search_bar && find.is_open();
            (editor.frame(&self), editor.room_below(scrolls, bar), find)
        });
        let above = self.above.take();
        let editor = state.read(cx);
        let scroll = editor.scroll.clone();
        let (focused, at_rest) = (editor.owns_keys(window, cx), editor.model.seat().is_none());
        let empty = editor.words.is_empty() && at_rest;
        let in_page = self.scroll.is_some() && !scrolls;
        let line = self.size.line(Type::Prose);
        let menu = spelling::context_layer(&state, &frame.tables, self.in_tile, window, cx);
        let words = if empty {
            let hint = if editor.placeholder.is_empty() {
                EMPTY_HINT.into()
            } else {
                editor.placeholder.clone()
            };
            super::secondary_text(hint).into_any_element()
        } else {
            let area = (!at_rest).then(|| self.area(&state, &frame, cx));
            self.document_view(&state, frame, &find, area, cx)
        };
        let view = scroll.bounds().size.height;
        let room = match (in_page, scrolls) {
            (true, _) => px(0.),
            // The column fills the view for clicks. Only the hint can need a scroll.
            (_, true) if empty && above.is_none() => px(0.),
            (_, true) => room.max(line),
            _ => line,
        };
        let below = div().flex_1().min_h(room);
        let mut column = super::v_flex().child(words).child(below);
        if above.is_some() {
            column = column.flex_grow(1.);
        } else if scrolls || self.in_tile {
            column = column.min_h(view);
        }
        let editor = state.read(cx);
        let hints = menu.is_none().then(|| editor.link_hints(cx));
        let hint = (focused && menu.is_none()).then(|| caret_hint(editor, window, cx));
        let content = div()
            .id(self.part("drop"))
            .relative()
            .w_full()
            .when(above.is_some(), |content| {
                content.flex().flex_col().flex_grow(1.)
            })
            .cursor_text()
            .on_drag_move(holds(&state, Dropped::Files))
            .on_drag_move(holds(&state, Dropped::Entry))
            .child(column)
            .children(hints.into_iter().flatten())
            .children(hint.flatten())
            .children(menu)
            .child(watch(&state))
            .children(keep_place(&state, cx));
        let one_page = above.is_some();
        let content = match above {
            None => content.into_any_element(),
            Some(above) => {
                let page = state.read(cx).page.as_ref();
                let room = page.map_or(px(0.), page::Page::room);
                let least = page.map_or(view, |page| page.least_height(view));
                let (placed, pressed) = (state.clone(), state.clone());
                let placed = super::on_prepaint(move |bounds, window, cx| {
                    placed.update(cx, |state, cx| state.page_placed(bounds, window, cx));
                });
                let above = div().relative().w_full().flex_none().pb(room).child(above);
                let above = above.capture_any_mouse_down(move |_, _, cx| {
                    pressed.update(cx, |state, _| state.page_pressed(true));
                });
                let text = div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .flex_grow(1.)
                    .flex_shrink(0.);
                let text = self.keyed(text.child(content), &state, &find, at_rest, window, cx);
                super::v_flex()
                    .w_full()
                    .min_h(least)
                    .child(above.child(placed))
                    .child(text)
                    .into_any_element()
            }
        };
        let mut column = if scrolls {
            let id = self.part("column");
            let probe = (!empty).then(|| state.read(cx).probe.clone());
            super::scroll_column(id, content)
                .writing_room(move || {
                    room + probe.as_ref().map_or(px(0.), |probe| probe.blank_end())
                })
                .tracked(&scroll)
                .into_any_element()
        } else {
            content
        };
        let mut results = None;
        if !self.separate_results {
            let lines = NoteHandle(state.clone()).result_lines(&self.id, window, cx);
            if let (made, spelled) = lines
                && (made.is_some() || spelled.is_some())
            {
                let made = made.map(|made| div().pt(S).child(made));
                results = Some(super::v_flex().w_full().children(made).children(spelled));
            }
        }
        if fill && let Some(lines) = results.take() {
            let lines = super::scroll_column(self.part("results"), lines).fit();
            let below = super::v_flex().max_h(gpui::relative(0.4)).min_h_0();
            column = super::v_flex()
                .size_full()
                .child(div().flex_1().min_h_0().child(column))
                .child(
                    below
                        .relative()
                        .child(lines)
                        .child(super::results::keep_messages_clear()),
                )
                .into_any_element();
        }
        let editor = state.read(cx);
        let (keys, drop) = (focused || self.typed_here, editor.holds_drop());
        let frame = if in_page || fill {
            // The mark stands in the inset.
            let own = !self.marked_by_caller;
            let inset = if fill && own { frame_inset() } else { px(0.) };
            let marked = (keys && at_rest) || drop;
            // The margin of the page is outside the frame, up to the reach of a splitter.
            let margin = div().absolute().top_0().bottom_0().w(frame_inset() + S);
            let margin = margin.left(inset - frame_inset() - S);
            let margin = margin.on_mouse_down(MouseButton::Left, press_beside(&state));
            page_frame((marked && own).then_some(&state), inset).children(own.then_some(margin))
        } else {
            field::frame(keys || drop, line, false)
                .px(frame_inset() - HAIRLINE_WIDTH)
                .py(FOCUS_WIDTH - HAIRLINE_WIDTH)
        };
        let frame = match self.height {
            Height::Content => frame,
            Height::Fill | Height::Card => frame.h_full(),
            Height::Rows(rows) => frame.h(line * rows as f32 + S).flex_none(),
        };
        let frame = frame.items_start().w_full().child(column);
        // The page shows the whole field while the DM types in it. After a resize the text area asks
        // for the line of the caret only, and the room below that line is a part of the field too.
        // Of a field that is higher than the page, the line of the caret is what counts.
        let rows = matches!(self.height, Height::Rows(_));
        let typed = state.read(cx).reveal.is_some();
        let shown = (focused && rows).then(|| {
            super::on_prepaint(move |inside, window, _| {
                let asked = window.take_autoscroll();
                let own = asked.is_some_and(|part| part.intersects(&inside));
                let whole = (typed || own).then(|| inside.dilate(HAIRLINE_WIDTH));
                let view = window.content_mask().bounds.size.height;
                let whole = whole.filter(|whole| asked.is_none() || whole.size.height <= view);
                if let Some(target) = whole.or(asked) {
                    window.request_autoscroll(target);
                }
            })
        });
        let frame = frame.children(shown);
        // The controls above the text are no part of the note, nor of its keys.
        let mut frame = match one_page {
            true => frame,
            false => self.keyed(frame, &state, &find, at_rest, window, cx),
        };
        if self.search_bar {
            frame = self.with_search(frame, &find);
        }
        let frame = target(frame, self.name.clone().unwrap_or_default());
        let frame = target(frame, element_name(&self.id)).into_any_element();
        let column = super::v_flex().w_full();
        match results {
            None => frame,
            Some(lines) => column.child(frame).child(lines).into_any_element(),
        }
    }
}

gpui::actions!(
    note_editor,
    [ToggleNoteSource, FoldSection, OpenSection, TableMenu]
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteKeyAct {
    Source,
    Fold,
    Open,
    TableMenu,
    Insert,
    Level,
    /// Another binding has the key: for the shortcut list only.
    Other,
}

use Chord::{Ctrl, CtrlAltArrows, CtrlShift, CtrlZeroToFour, Plain, Shift};
use NoteKeyAct as Act;

const NOTE_EDITOR: &str = "NoteEditor";
const LINK_PICKER: &str = "LinkPicker";
const NOTE_LEVELS: &str = "NoteLevels";

const FOLD_KEYS: &[Chord] = &[
    CtrlShift("["),
    #[cfg(target_os = "linux")]
    Ctrl("{"),
];
const OPEN_KEYS: &[Chord] = &[
    CtrlShift("]"),
    #[cfg(target_os = "linux")]
    Ctrl("}"),
];

pub const KEYS: &[KeyRow<NoteKeyAct>] = &[
    KeyRow::new(Act::Other, &[Ctrl("b")], "Toggle bold"),
    KeyRow::new(Act::Other, &[Ctrl("i")], "Toggle italic"),
    KeyRow::new(
        Act::Level,
        &[CtrlZeroToFour],
        "Plain text, or heading 1 to 4",
    ),
    KeyRow::new(Act::Other, &[Ctrl("k")], "Link words or change a link"),
    KeyRow::new(Act::Other, &[Ctrl("enter")], "Open the link at the caret"),
    KeyRow::new(
        Act::Source,
        &[Ctrl("e")],
        "Switch between Markdown and Formatted",
    ),
    KeyRow::new(Act::Insert, &[CtrlAltArrows], "Add a table row or column"),
    KeyRow::new(Act::TableMenu, &[Shift("f10")], "Open the menu here"),
    KeyRow::new(Act::Fold, FOLD_KEYS, "Fold the section at the caret"),
    KeyRow::new(Act::Open, OPEN_KEYS, "Open the section at the caret"),
    KeyRow::new(Act::Other, &[Plain("tab"), Ctrl("]")], "Nest the list item"),
    KeyRow::new(Act::Other, &[Shift("tab"), Ctrl("[")], "Move the item out"),
    KeyRow::new(Act::Other, &[Plain("escape")], "Let Tab leave the note"),
    KeyRow::new(
        Act::Other,
        &[Plain("/")],
        "Add a link, note, image or format",
    ),
    KeyRow::new(Act::Other, &[Plain("[[")], "Find a note to link"),
    KeyRow::new(Act::Other, &[CtrlShift("v")], "Paste as plain text"),
    KeyRow::new(Act::Other, &[CtrlShift("z")], "Redo the last edit"),
];

pub fn bindings(cx: &App) -> Vec<gpui::KeyBinding> {
    let act = |key| {
        let action: Box<dyn Action> = match key {
            Act::Source => Box::new(ToggleNoteSource),
            Act::TableMenu => Box::new(TableMenu),
            Act::Fold => Box::new(FoldSection),
            Act::Open => Box::new(OpenSection),
            _ => return Vec::new(),
        };
        vec![(action, Some(NOTE_EDITOR))]
    };
    super::key_table::bindings(KEYS, act, cx)
}

/// The note with the keyboard takes Ctrl with a digit for the level of a line (`keys::keys`).
pub fn takes_level_keys(window: &Window) -> bool {
    crate::gui::kit::field::in_context(NOTE_LEVELS, window)
}

/// An open link picker takes Escape before the page does.
pub fn link_picker_has_keyboard(window: &Window) -> bool {
    crate::gui::kit::field::in_context(LINK_PICKER, window)
}
