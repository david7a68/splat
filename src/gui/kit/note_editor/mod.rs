//! The note editor. The Reader draws every block of the note except the open one, which is a text
//! area in its place. Each edit goes to the caller's draft, which owns the words and their Undo.
use super::button::element_name;
use super::field::{self, LinkPress, Links};
use super::markdown::{Landing, Markdown, Previews, View, Visual};
use super::{Chord, KeyRow, event_handler, find, target};
use crate::gui::theme::{FOCUS_WIDTH, HAIRLINE_WIDTH, PANEL_MIN_WIDTH, S, Type, TypeExt as _};
use crate::gui::theme::{RADIUS_CONTROL, TypeFace as _, XS, colors};
use crate::lookup::{NoteFile, card::Destination};
use gpui::{
    Action, AnyElement, App, Div, DragMoveEvent, ElementId, Entity, MouseButton, MouseDownEvent,
    Pixels, ScrollHandle, SharedString, Window, div, prelude::*, px,
};
use gpui_component::Sizable as _;
use gpui_component::input::Textarea;
use pointer::{Dropped, Press};
use splat_content_ui::note_editor::history::{Applied, BodyRevision, Edit, Snapshot};
use splat_content_ui::note_editor::{Managed, NoteModel};
use state::{Ed, Frame, NoteState, edit};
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
mod pointer;
mod results;
mod spelling;
mod state;
#[cfg(test)]
pub(crate) mod tests;

pub use link_source::{
    Attached, BEST, EntryName, LinkSource, Made, MadeFile, MadeKind, NamePlace, NewImage, NewNote,
    NoteKey, NoteLink, NoteLinks, NpcAction, NpcCard,
};

pub const EMPTY_HINT: &str = "Nothing written yet. Type [[ to link a note, or / for commands.";
/// The room that the text area keeps at its right edge.
const LIBRARY_WRAP_MARGIN: Pixels = px(10.0);

type OnEdit = Rc<dyn Fn(Edit, BodyRevision, &mut Window, &mut App) -> Option<EditAnswer>>;
type OnStep = Rc<dyn Fn(bool, &mut Window, &mut App) -> Option<Snapshot>>;
type OnMove = Rc<dyn Fn(&mut Window, &mut App)>;
type ResumeTask = Rc<dyn Fn(&str, usize, &mut App) -> bool>;

/// From the editor's edge to its words.
pub(crate) fn frame_inset() -> Pixels {
    XS + FOCUS_WIDTH
}

/// What the draft did with an edit, and its words now.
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
    Rows(usize),
}

#[derive(IntoElement)]
pub struct NoteEditor {
    id: ElementId,
    snapshot: Snapshot,
    note_links: NoteLinks,
    links: Links,
    on_edit: Option<OnEdit>,
    on_step: Option<OnStep>,
    on_move: Option<OnMove>,
    scroll: Option<ScrollHandle>,
    managed: Option<Managed>,
    file: Option<Rc<std::path::Path>>,
    handle: Option<NoteHandle>,
    name: Option<SharedString>,
    height: Height,
    visual: Visual,
    resume_task: Option<ResumeTask>,
    rolls: Option<uuid::Uuid>,
    entry: Option<SharedString>,
    marked_by_caller: bool,
    /// The editor's own search bar, and whether it stacks in a narrow note.
    search_bar: Option<bool>,
    separate_results: bool,
    typed_here: bool,
    in_tile: bool,
    prose_measure: Option<Pixels>,
    landing: Option<Landing>,
    find: Option<find::FindHandle>,
}

impl NoteEditor {
    pub fn new(id: impl Into<ElementId>, snapshot: Snapshot, note_links: NoteLinks) -> Self {
        Self {
            id: id.into(),
            snapshot,
            note_links,
            links: Links::default(),
            on_edit: None,
            on_step: None,
            on_move: None,
            scroll: None,
            managed: None,
            file: None,
            handle: None,
            name: None,
            height: Height::Content,
            visual: Visual::default(),
            resume_task: None,
            rolls: None,
            entry: None,
            marked_by_caller: false,
            search_bar: Some(true),
            separate_results: false,
            typed_here: false,
            in_tile: false,
            prose_measure: None,
            landing: None,
            find: None,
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

    event_handler!(
        /// The DM moved the caret without an edit.
        on_move()
    );

    pub fn handle(mut self, handle: &NoteHandle) -> Self {
        self.handle = Some(handle.clone());
        self
    }

    pub fn fill(mut self) -> Self {
        self.height = Height::Fill;
        self
    }

    pub fn rows(mut self, rows: usize) -> Self {
        self.height = Height::Rows(rows);
        self
    }

    /// Takes a press on an open task that has an unfinished title.
    pub(crate) fn resume_task(
        mut self,
        resume: impl Fn(&str, usize, &mut App) -> bool + 'static,
    ) -> Self {
        self.resume_task = Some(Rc::new(resume));
        self
    }

    pub fn on_note_link(mut self, act: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.links.on_note = Some(Rc::new(act));
        self
    }

    pub(crate) fn previews(mut self, previews: Previews) -> Self {
        self.visual.previews = Some(previews);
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
        self.links.on_table = Some(Rc::new(act));
        self
    }

    pub fn on_edit(
        mut self,
        act: impl Fn(Edit, BodyRevision, &mut Window, &mut App) -> Option<EditAnswer> + 'static,
    ) -> Self {
        self.on_edit = Some(Rc::new(act));
        self
    }

    /// Undo (`true`) and Redo of the draft.
    pub fn on_step(
        mut self,
        act: impl Fn(bool, &mut Window, &mut App) -> Option<Snapshot> + 'static,
    ) -> Self {
        self.on_step = Some(Rc::new(act));
        self
    }

    pub fn document(mut self, file: impl Into<Option<NoteFile>>) -> Self {
        self.links.from = file.into();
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

    pub(crate) fn prose_width(mut self, measure: Pixels) -> Self {
        self.prose_measure = Some(measure);
        self
    }

    pub(super) fn in_tile(mut self, measure: Pixels) -> Self {
        self.in_tile = true;
        self.prose_width(measure)
    }

    /// The caller draws the search bar.
    pub fn find(mut self, find: &find::FindHandle) -> Self {
        self.find = Some(find.clone());
        self.search_bar = None;
        self
    }

    pub(crate) fn search_in(mut self, find: &find::FindHandle, stack_if_narrow: bool) -> Self {
        self.find = Some(find.clone());
        self.search_bar = Some(stack_if_narrow);
        self
    }

    /// The note's file, where its images go.
    pub fn file(mut self, path: impl Into<Rc<std::path::Path>>) -> Self {
        self.file = Some(path.into());
        self
    }

    pub fn managed(mut self, managed: Managed) -> Self {
        self.managed = Some(managed);
        self
    }

    fn part(&self, part: &'static str) -> ElementId {
        ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), part.into())
    }

    /// The open block: the text area, its spelling marks and its links.
    fn area(
        &self,
        state: &Entity<NoteState>,
        frame: &Frame,
        rules: bool,
        cx: &mut App,
    ) -> AnyElement {
        let editor = state.read(cx);
        let (input, line) = (editor.input.clone(), frame.line);
        let side = gpui_component::Size::XSmall.input_px();
        let gap = super::markdown::SECTION_RULE_GAP + HAIRLINE_WIDTH;
        let rules = rules.then(|| field::section_rules(input.clone(), editor.rules.clone(), gap));
        let press = editor.press.clone();
        let textarea = Textarea::new(&input)
            .appearance(false)
            .aria_label(self.name.clone().unwrap_or_default())
            .with_size(gpui_component::Size::XSmall)
            .w_full()
            .font(frame.ty.font())
            .text_size(frame.ty.size_px())
            .line_height(line);
        let (marks, links, repairs) = (state.clone(), state.clone(), state.clone());
        let area = div()
            .relative()
            .ml(-side)
            .mr(-(side + LIBRARY_WRAP_MARGIN))
            .when_some(self.prose_measure, |area, measure| {
                area.max_w(measure + side * 2.0 + LIBRARY_WRAP_MARGIN)
            })
            .ty(frame.ty)
            .line_height(line)
            .text_color(colors().text)
            .child(textarea)
            .child(super::on_paint(move |_, window, cx| {
                marks.update(cx, |state, cx| state.paint_spelling(window, cx));
            }))
            .children(rules)
            .child(field::caret_mark(field::area_caret(input.clone())))
            .capture_any_mouse_down(on(state, |ed, event: &MouseDownEvent| {
                if event.button == MouseButton::Left {
                    ed.pointer_down(Press::At, event);
                    claim_press(ed.window, ed.cx);
                } else {
                    ed.settle();
                }
            }));
        let area = field::follow_links_in(
            area,
            &input,
            &press,
            self.links.clone(),
            Rc::new(move |at, cx| {
                let state = links.read(cx);
                state.source_link(state.source_byte(at)?, cx)
            }),
            Some(Rc::new(move |byte, window, cx| {
                edit(&repairs, window, cx, |ed| {
                    if let Some(at) = ed.source_byte(byte) {
                        ed.change_link(at);
                    }
                });
            })),
        );
        let Some(fresh) = state.read(cx).model.fresh_line() else {
            return area.into_any_element();
        };
        let blank = Type::Prose.line_px();
        div()
            .w_full()
            .when(fresh.at > 0, |frame| frame.pt(blank))
            .when(!fresh.then.is_empty(), |frame| frame.pb(blank))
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
        rules: bool,
        cx: &mut App,
    ) -> AnyElement {
        let editor = state.read(cx);
        let (model, words) = (&editor.model, editor.words.clone());
        let drawn = model.stamp(());
        let selection = model.drawn_selection();
        let Range { mut start, end } = editor.window();
        let body = self.visual.previews.as_ref().map(|items| items.body_start);
        let mut shown = frame.hole.iter().chain(&selection);
        if let Some(body) = body.filter(|body| shown.all(|part| part.start >= *body)) {
            start = start.max(body);
        }
        let view = if model.is_source() {
            View::Literal
        } else {
            let mut visual = self.visual.clone().at(editor.read().revision);
            let edits = state.clone();
            visual.edit_embed = Some(Rc::new(move |range, window, cx| {
                edit(&edits, window, cx, |ed| {
                    ed.edit_range(&drawn.map(|()| range), true)
                });
            }));
            View::Formatted(visual)
        };
        let fresh = model
            .fresh_line()
            .filter(|line| line.at == start && start < end);
        let seat = frame.hole.filter(|_| fresh.is_none());
        let (repairs, presses, ticks) = (state.clone(), state.clone(), state.clone());
        let (replacing, editing) = (state.downgrade(), state.downgrade());
        let resume = self.resume_task.clone().map(|act| (act, words.clone()));
        let links = &self.links;
        let mut reader = Markdown::new(self.part("document"), words)
            .start(start)
            .end(end)
            .editor(view)
            .on_missing_link(move |at, window, cx| {
                edit(&repairs, window, cx, |ed| ed.change_link(at));
            })
            .document(links.from.clone())
            .rolls_of(self.rolls)
            .jump_in(&editor.scroll)
            .find(find)
            .find_input(editor.find_input())
            .replace(find::Replacer {
                editor: state.entity_id(),
                edit: Rc::new(move |at, window, cx| {
                    let editor = editing.upgrade();
                    editor.is_some_and(|editor| {
                        edit(&editor, window, cx, |ed| ed.edit_match(&drawn, at))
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
            .spelling(editor.marks.clone())
            .table_editor(frame.tables)
            .heading_folds(frame.headings)
            .on_press_source(move |at, event, window, cx| {
                let press = at.map_or(Press::Control, |_| Press::At);
                edit(&presses, window, cx, |ed| ed.pointer_down(press, event));
            })
            .on_task_press(move |act, window, cx| {
                let resumed = !act.done()
                    && resume
                        .as_ref()
                        .is_some_and(|(resume, words)| resume(words, act.at(), cx));
                if !resumed {
                    edit(&ticks, window, cx, |ed| ed.toggle_task(act.at()));
                }
            })
            .on_table_rc(links.on_table.clone())
            .selections(selection);
        reader = match self.prose_measure {
            Some(measure) => reader.prose_width(measure).wide_tables(),
            None => reader.full_width(),
        };
        if let Some(landing) = &self.landing {
            reader = reader.lands(landing);
        }
        if let Some(entry) = self.entry.clone() {
            reader = reader.entry(entry);
        }
        if let Some(managed) = self.managed {
            reader = reader.managed(managed);
        }
        if !rules {
            reader = reader.unruled_headings();
        }
        if let Some(on_note) = links.on_note.clone() {
            reader = reader.on_own_note(move |note, window, cx| on_note(note, window, cx));
        }
        match (seat, area) {
            (None, Some(area)) => {
                let column = super::v_flex().w_full();
                column.child(area).child(reader).into_any_element()
            }
            (Some(seat), Some(area)) => reader.hole(seat, area).into_any_element(),
            _ => reader.into_any_element(),
        }
    }

    /// The search bar above the note.
    fn with_search(&self, frame: Div, find: &find::FindHandle, narrow: bool) -> Div {
        let (fill, scrolls) = (self.height == Height::Fill, self.height != Height::Content);
        let frame = if fill {
            frame.flex_1().min_h_0()
        } else {
            frame
        };
        let column = super::v_flex()
            .w_full()
            .when(fill, |column| column.h_full());
        let column = column.child(frame);
        if !find.is_open() {
            return column;
        }

        let bar = super::FindBar::new(self.part("find"), find)
            .editable()
            .placeholder("Find in note")
            .stacked(narrow);
        let (start, end) = (
            super::layer::scroll_room_start(frame_inset()),
            super::layer::room_end(),
        );
        column
            .relative()
            .when(scrolls, |column| column.child(start))
            .child(div().w_full().pt(S).child(bar))
            .when(scrolls, |column| column.child(end))
    }
}

/// An event handler that runs as one event of the editor.
fn on<E>(
    state: &Entity<NoteState>,
    act: impl Fn(&mut Ed, &E) + 'static,
) -> impl Fn(&E, &mut Window, &mut App) + 'static {
    let state = state.clone();
    move |event, window, cx| edit(&state, window, cx, |ed| act(ed, event))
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
        window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, window, cx| {
            if phase.capture() && moves.read(cx).selecting() && !cx.has_active_drag() {
                let held = event.pressed_button == Some(MouseButton::Left);
                edit(&moves, window, cx, |ed| {
                    ed.pointer_moved(event.position, held)
                });
            }
        });
        window.on_mouse_event(move |event: &gpui::MouseUpEvent, phase, window, cx| {
            if !phase.capture() || event.button != MouseButton::Left {
                return;
            }
            let at = event.position;
            let drops = cx.has_active_drag();
            if drops && !ups.read(cx).drops_at(at) {
                return;
            }
            let took = edit(&ups, window, cx, |ed| {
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

/// Brings the caret into view after a move of it, and when the column gets smaller.
fn keep_caret(state: &Entity<NoteState>, cx: &App) -> Option<impl IntoElement + use<>> {
    let editor = state.read(cx);
    let reveal = editor.reveal.is_some();
    let (state, scroll) = (state.clone(), editor.scroll.clone());
    let previous = scroll.bounds().size;
    (reveal || editor.visible_caret(cx).is_some()).then(|| {
        super::on_paint(move |_, window, cx| {
            let now = scroll.bounds().size;
            let smaller = now.height < previous.height || now.width < previous.width;
            if (reveal || smaller) && state.update(cx, |state, cx| state.after_paint(cx)) {
                super::refresh_next_frame(window);
            }
        })
    })
}

/// The words beside the caret (`Bold`, or why a key did nothing).
fn caret_hint(state: &NoteState, window: &mut Window, cx: &App) -> Option<Div> {
    let (label, at) = state.caret_hint(cx)?;
    let width = super::measure::width(window, Type::Small, label) + S;
    let last = state.scroll.bounds().size.width - width;
    let hint = div().absolute().top(at.y).left(at.x.min(last).max(px(0.)));
    let hint = hint.px(XS).bg(colors().selected);
    Some(hint.child(super::text(Type::Small, colors().text, label)))
}

/// The frame of a note that is part of a page: the focus mark only.
fn page_frame(focused: bool) -> Div {
    let mark = div()
        .absolute()
        .inset(-XS)
        .rounded(RADIUS_CONTROL)
        .border(FOCUS_WIDTH)
        .border_color(colors().focus);
    div()
        .child(super::markdown::select::field())
        .relative()
        .flex()
        .items_center()
        .min_h(Type::Prose.line_px())
        .children(focused.then_some(mark))
}

impl RenderOnce for NoteEditor {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = match &self.handle {
            Some(handle) => handle.0.clone(),
            None => window.use_keyed_state(self.id.clone(), cx, |window, cx| {
                NoteState::new(SharedString::default(), NoteModel::new(""), window, cx)
            }),
        };
        let frame = state.update(cx, |s, cx| Ed { s, window, cx }.frame(&self));
        let editor = state.read(cx);
        let find = self.find.clone().unwrap_or(editor.search.clone());
        let (scroll, focus) = (editor.scroll.clone(), editor.focus.clone());
        let rules = !self.in_tile && editor.model.is_source();
        let empty = editor.words.is_empty() && frame.hole.is_none();
        let (focused, at_rest) = (editor.owns_keys(window, cx), frame.hole.is_none());
        let (fill, scrolls) = (self.height == Height::Fill, self.height != Height::Content);
        let in_page = self.scroll.is_some() && !scrolls;
        let line = Type::Prose.line_px();
        let menu = spelling::context_layer(&state, &frame.tables, window, cx);
        let press_end = || {
            on(&state, |ed, event: &MouseDownEvent| {
                ed.pointer_down(Press::End, event)
            })
        };
        let words = if empty {
            div()
                .on_mouse_down(MouseButton::Left, press_end())
                .child(super::secondary_text(EMPTY_HINT))
                .into_any_element()
        } else {
            let area = (!at_rest).then(|| self.area(&state, &frame, rules, cx));
            self.document_view(&state, frame, &find, area, rules, cx)
        };
        let below = div().flex_1().min_h(if in_page { px(0.) } else { line });
        let mut column = super::v_flex()
            .child(words)
            .child(below.on_mouse_down(MouseButton::Left, press_end()));
        if scrolls || self.in_tile {
            column = column.min_h(scroll.bounds().size.height);
        }
        let editor = state.read(cx);
        let hints = menu.is_none().then(|| editor.link_hints(cx));
        let hint = (focused && menu.is_none()).then(|| caret_hint(editor, window, cx));
        let (files, entries, passage) = (state.clone(), state.clone(), state.clone());
        let content = div()
            .id(self.part("drop"))
            .relative()
            .w_full()
            .cursor_text()
            .on_drag_move(move |event: &DragMoveEvent<gpui::ExternalPaths>, _, cx| {
                let what = Dropped::Files(event.drag(cx).clone());
                files.update(cx, |state, cx| {
                    state.hold_drop(what, event.event.position, cx)
                });
            })
            .on_drag_move(move |event: &DragMoveEvent<super::drag::Entry>, _, cx| {
                let what = Dropped::Entry(event.drag(cx).clone());
                entries.update(cx, |state, cx| {
                    state.hold_drop(what, event.event.position, cx)
                });
            })
            .child(super::on_paint(move |_, window, cx| {
                passage.read(cx).paint_passage(window, cx);
            }))
            .child(column)
            .children(hints.into_iter().flatten())
            .children(keep_caret(&state, cx))
            .children(hint.flatten())
            .children(menu)
            .child(watch(&state));
        let mut column = if scrolls {
            let id = self.part("column");
            super::scroll::scroll_column_with(id, &scroll, content).into_any_element()
        } else {
            content.into_any_element()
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
                .child(below.child(lines))
                .into_any_element();
        }
        let editor = state.read(cx);
        let marked = focused || self.typed_here || editor.holds_drop();
        let context = if editor.picker.open.is_some() {
            "NoteEditor LinkPicker"
        } else if editor.escape_armed {
            "NoteEditor NoteEscaped"
        } else {
            NOTE_EDITOR
        };
        let frame = if in_page {
            page_frame(marked && !self.marked_by_caller)
        } else {
            field::frame(marked, line, fill)
                .px(frame_inset() - HAIRLINE_WIDTH)
                .py(FOCUS_WIDTH - HAIRLINE_WIDTH)
        };
        let frame = match self.height {
            Height::Content => frame,
            Height::Fill => frame.h_full(),
            Height::Rows(rows) => frame.h(line * rows as f32 + S).flex_none(),
        };
        let (padding, right) = (state.clone(), state.clone());
        let (search, replace) = (find.clone(), find.clone());
        let (reading, editing) = (NoteHandle(state.clone()), NoteHandle(state.clone()));
        let frame = frame
            .key_context(context)
            .track_focus(&focus.tab_stop(at_rest))
            .items_start()
            .w_full()
            .ty(Type::Prose)
            .text_color(colors().text)
            .child(column)
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                let free = !window.default_prevented();
                if free && padding.read(cx).in_open_area(event.position, cx) {
                    edit(&padding, window, cx, |ed| ed.pointer_down(Press::At, event));
                    claim_press(window, cx);
                }
            })
            .capture_any_mouse_down(move |event, window, cx| {
                if event.button == MouseButton::Right
                    && edit(&right, window, cx, |ed| {
                        ed.context_menu(Some(event.position))
                    })
                {
                    claim_press(window, cx);
                    cx.stop_propagation();
                }
            })
            .on_action(move |_: &find::Find, window, cx| {
                search.in_editor(&reading, false, window, cx);
            })
            .on_action(move |_: &find::FindReplace, window, cx| {
                replace.in_editor(&editing, true, window, cx);
            });
        let short = matches!(self.height, Height::Rows(_));
        let mut frame = keys::keys(frame, &state)
            .children(link_layer::layer(&state, &self.id, short, window, cx));
        if let Some(stacks) = self.search_bar {
            let narrow = scroll.bounds().size.width < PANEL_MIN_WIDTH;
            frame = self.with_search(frame, &find, stacks && narrow);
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
    Bold,
    Italic,
    Link,
    Follow,
    Source,
    Fold,
    Open,
    Nest,
    Unnest,
    TableMenu,
    Insert,
    /// Taken as a typed word or by the text area: for the shortcut list only.
    Typed,
}

use Chord::{Ctrl, CtrlAltArrows, CtrlShift, Plain, Shift};
use NoteKeyAct as Act;

const NOTE_EDITOR: &str = "NoteEditor";
const LINK_PICKER: &str = "LinkPicker";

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
    KeyRow::new(Act::Bold, &[Ctrl("b")], "Toggle bold"),
    KeyRow::new(Act::Italic, &[Ctrl("i")], "Toggle italic"),
    KeyRow::new(
        Act::Link,
        &[Ctrl("k")],
        "Link words or change the link at the caret",
    ),
    KeyRow::new(
        Act::Follow,
        &[Ctrl("enter")],
        "Follow the link at the caret",
    ),
    KeyRow::new(
        Act::Source,
        &[Ctrl("e")],
        "Switch between Source and Formatted",
    ),
    KeyRow::new(
        Act::Insert,
        &[CtrlAltArrows],
        "Insert a table row or column there",
    ),
    KeyRow::new(
        Act::TableMenu,
        &[Shift("f10")],
        "Open the menu of the words or the cell",
    ),
    KeyRow::new(
        Act::Fold,
        FOLD_KEYS,
        "Fold the section the caret is in under its heading",
    ),
    KeyRow::new(
        Act::Open,
        OPEN_KEYS,
        "Open the folded section of the heading at the caret",
    ),
    KeyRow::new(
        Act::Nest,
        &[Plain("tab"), Ctrl("]")],
        "Move a list item one level in",
    ),
    KeyRow::new(
        Act::Unnest,
        &[Shift("tab"), Ctrl("[")],
        "Move a list item one level out",
    ),
    KeyRow::new(
        Act::Typed,
        &[Plain("escape")],
        "End the selection. Tab then leaves the note",
    ),
    KeyRow::new(
        Act::Typed,
        &[Plain("/")],
        "Add a link, a new note, an NPC, an image or a table",
    ),
    KeyRow::new(Act::Typed, &[Plain("[[")], "Find a note to link"),
    KeyRow::new(Act::Typed, &[CtrlShift("v")], "Paste as plain text"),
    KeyRow::new(Act::Typed, &[CtrlShift("z")], "Redo the last edit"),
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

/// An open link picker takes Escape before the page does.
pub fn link_picker_has_keyboard(window: &Window) -> bool {
    let stack = window.context_stack();
    stack.iter().any(|context| context.contains(LINK_PICKER))
}
