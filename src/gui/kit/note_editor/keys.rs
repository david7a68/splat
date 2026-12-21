//! The keys of a note. A key at the edge of the open block opens the next block before the text
//! area acts on it. Up and Down keep their column over the whole note.
use super::field;
use super::state::{NoteState, Reveal, target};
use super::{NoteHandle, NoteKeyAct, links};
use crate::gui::kit::markdown::{KeyReader, table};
use crate::gui::kit::markdown_source::{PastePlain, ToggleEmphasis, ToggleStrong, paste_plain};
use crate::gui::kit::{find, key_table, menu, rich_paste};
use crate::gui::theme::{Type, TypeFace as _};
use gpui::{
    Action, App, ClipboardItem, Context, Div, Entity, InteractiveElement as _, Window, point, px,
};
use gpui_component::input as library;
use splat_content_ui::note_editor::history::Edit;
use splat_content_ui::note_editor::markdown_keys::MarkdownKey;
use splat_content_ui::note_editor::table::{Cell, Insert, Move};
use splat_content_ui::note_editor::{
    BlockKind, CopiedNote, NoteByte, NoteModel, NotePaste, Selection, Stamped, Toward, slice,
};
use std::ops::Range;
use std::rc::Rc;

pub(super) const TABLE_CHANGED: &str = "The table changed. Choose the row or column again.";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reach {
    Letter,
    Word,
    Line,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Whole {
    All,
    Start,
    End,
    SelectToStart,
    SelectToEnd,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Key {
    Menu,
    Table(Insert),
    Native,
    /// Toward, how far, and whether it acts with words selected.
    Edge(Toward, Reach, bool),
    LineStart,
    Vertical(Toward, bool),
    Step(bool),
    Whole(Whole),
    Page(Toward),
    Swallow,
    FollowLink,
    Markdown(MarkdownKey),
    Copy,
    Cut,
    Paste,
    PastePlain,
    Fold(bool),
    Tab(bool),
}

impl NoteState {
    /// `true`: the text area does not act on the key too.
    pub(super) fn key(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.end_hold(window, cx);
        self.last_click = None;
        self.hint = None;
        let escaped = std::mem::take(&mut self.escape_armed);
        let goal = self.goal.take();
        let key = match key {
            Key::Markdown(MarkdownKey::Enter) if self.composing(window, cx) => Key::Native,
            Key::Markdown(_) if self.composing(window, cx) => return true,
            key => key,
        };
        let cell = self.model.active_cell();
        match key {
            Key::Menu => {
                if self.context_menu(None, window, cx) {
                    return true;
                }
                let Some(cell) = cell else { return false };
                let owner = (cx.entity_id(), self.model.revision());
                menu::open_popup(table::menu_id(owner, cell), window, cx);
                true
            }
            Key::Table(how) => {
                let Some(cell) = cell else { return false };
                let drawn = self.model.stamp(());
                self.table_action(drawn, cell, table::Action::Insert(how), window, cx);
                true
            }
            Key::FollowLink => {
                self.follow_link_at_caret(window, cx);
                true
            }
            Key::Fold(fold) => {
                self.dm(window, cx, |_, _, _| ());
                self.fold_key(fold, window, cx);
                true
            }
            Key::Native => {
                self.dm(window, cx, |model, _, _| model.cancel_style());
                false
            }
            Key::Edge(toward, reach, selected) => self.dm(window, cx, |model, _, _| {
                edge(model, toward, reach, selected)
            }),
            Key::LineStart => {
                self.dm(window, cx, |model, _, _| model.widen_by_mark());
                false
            }
            Key::Vertical(toward, false) if cell.is_some() => self.dm(window, cx, |model, _, _| {
                model.move_cell(Move::Vertical(toward))
            }),
            Key::Vertical(toward, shift) => self.vertical(toward, shift, goal, window, cx),
            Key::Step(back) => {
                self.dm(window, cx, |model, _, _| model.cancel_style());
                let step = self.on_step.clone();
                if let Some(now) = step.and_then(|step| step(back, window, cx)) {
                    self.asked = Some(now.revision);
                    self.follow(&now, window, cx);
                }
                true
            }
            Key::Whole(to) => {
                self.dm(window, cx, |model, _, _| {
                    let len = model.source().len();
                    let selection = model.selection();
                    let anchor = selection.map_or(0, |selection| selection.anchor.get());
                    let reversed = selection.is_some_and(Selection::reversed);
                    let selection = match to {
                        Whole::All => model.select(0..len, reversed),
                        Whole::Start => return model.move_to_edge(Toward::Start),
                        Whole::End => return model.move_to_edge(Toward::End),
                        Whole::SelectToStart => model.select(0..anchor, true),
                        Whole::SelectToEnd => model.select(anchor..len, false),
                    };
                    model.set_selection(selection);
                });
                self.reveal_caret(cx);
                true
            }
            Key::Page(toward) => {
                self.dm(window, cx, |_, _, _| ());
                let line = Type::Prose.line_px();
                let step = (self.scroll.bounds().size.height - line).max(line);
                let (at, lowest) = (self.scroll.offset(), -self.scroll.max_offset().y);
                let y = if toward == Toward::Start {
                    at.y + step
                } else {
                    at.y - step
                };
                self.scroll.set_offset(point(at.x, y.clamp(lowest, px(0.))));
                cx.notify();
                true
            }
            Key::Swallow => true,
            Key::Copy => {
                self.dm(window, cx, |_, _, _| ());
                let hidden = self.drag_folds().into_iter().flat_map(|sections| {
                    let bodies = sections.iter().map(|(_, body)| body.clone());
                    bodies.collect::<Vec<_>>()
                });
                let Some((text, metadata)) = self.model.copy_with_metadata(hidden) else {
                    return false;
                };
                cx.write_to_clipboard(ClipboardItem::new_string_with_metadata(text, metadata));
                true
            }
            Key::Cut => {
                self.dm(window, cx, |_, _, _| ());
                let Some(markdown) = self.model.cut_markdown() else {
                    return false;
                };
                cx.write_to_clipboard(ClipboardItem::new_string(markdown));
                self.paste_words("", window, cx)
            }
            Key::Paste => self.paste(&mut cx.read_from_clipboard(), window, cx),
            Key::PastePlain => {
                let text = cx.read_from_clipboard().and_then(|item| item.text());
                if let Some(text) = text
                    && !self.offer_cell_paste(&text, window, cx)
                {
                    self.dm(window, cx, |_, _, _| ());
                    paste_plain(&self.input, &text, window, cx);
                }
                true
            }
            Key::Markdown(MarkdownKey::Enter) if cell.is_some() => {
                self.dm(window, cx, |model, _, _| model.move_cell(Move::Enter))
            }
            Key::Markdown(key) => self.markdown_key(key, window, cx) || key != MarkdownKey::Enter,
            Key::Tab(_) if escaped || self.picker.is_open() => false,
            Key::Tab(back) if cell.is_some() => {
                self.dm(window, cx, |model, _, _| model.move_cell(Move::Tab(back)))
            }
            Key::Tab(back) => {
                let key = if back {
                    MarkdownKey::Unnest
                } else {
                    MarkdownKey::Nest
                };
                let item = self.dm(window, cx, |model, _, _| model.in_list_item());
                if item {
                    self.markdown_key(key, window, cx);
                }
                item
            }
        }
    }

    fn markdown_key(
        &mut self,
        key: MarkdownKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let reader = KeyReader::of(cx);
        let (from, managed) = (self.links.from.clone(), self.managed);
        let before = self.model.pending_style();
        let edit = self.dm(window, cx, |model, _, _| {
            model.markdown_key(key, |words, proposal| {
                reader.accepts(words, proposal, from.as_ref(), managed)
            })
        });
        if matches!(key, MarkdownKey::Strong | MarkdownKey::Emphasis) {
            if edit.is_none() && before == self.model.pending_style() {
                self.say_at_caret(super::spelling::NO_STYLE, cx);
            }
            cx.notify();
        }
        self.edited(edit)
    }

    /// `false`: the text area pastes the words.
    pub(super) fn paste(
        &mut self,
        clipboard: &mut Option<ClipboardItem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let text = clipboard.as_ref().and_then(|item| item.text());
        let copied = clipboard.as_ref().and_then(|item| item.metadata());
        if let Some(copied) = copied.and_then(|data| CopiedNote::read(text.as_deref(), data)) {
            return match self.dm(window, cx, |model, _, _| copied.paste(model)) {
                NotePaste::Link(edit) => self.edited(Some(edit)),
                NotePaste::Words(words) => {
                    self.offer_cell_paste(words, window, cx) || self.paste_words(words, window, cx)
                }
            };
        }
        if let Some(images) = rich_paste::images(clipboard, text.as_deref()) {
            self.attach(images, window, cx);
            return true;
        }
        if let Some(text) = text.as_deref() {
            let reader = KeyReader::of(cx);
            let (from, managed) = (self.links.from.clone(), self.managed);
            let link = self.dm(window, cx, |model, _, _| {
                model.paste_link(text, |words, proposal| {
                    reader.accepts_link(words, proposal, from.as_ref(), managed)
                })
            });
            if self.edited(link) {
                return true;
            }
        }
        if let Some(words) = rich_paste::markdown(clipboard.as_ref()) {
            self.dm(window, cx, |_, _, _| ());
            return self.offer_cell_paste(&words, window, cx)
                || self.paste_words(&words, window, cx);
        }
        if text.is_some_and(|words| self.offer_cell_paste(&words, window, cx)) {
            return true;
        }
        self.dm(window, cx, |_, _, _| ());
        false
    }

    pub(super) fn table_action(
        &mut self,
        drawn: Stamped<()>,
        cell: Cell,
        action: table::Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use table::Action::{Delete, Fallback, Insert, Source};
        if matches!(action, Fallback) {
            if self.model.read(&drawn).is_some() && self.model.active_cell() == Some(cell) {
                self.program(window, cx, NoteModel::table_source);
            }
            return;
        }
        let (mut stale, mut blocked) = (false, None);
        let edit = self.dm(window, cx, |model, _, _| {
            stale = model.read(&drawn).is_none();
            match action {
                _ if stale => None,
                Insert(how) => model.insert_cell(cell, how).or_else(|| {
                    blocked = how.blocked(cell, model.table_at(cell.table)?.rectangular());
                    None
                }),
                Delete(how) => model.delete_cell(cell, how),
                Source | Fallback => {
                    if model.active_cell() != Some(cell) {
                        model.open_cell(cell, 0);
                    }
                    model.table_source();
                    None
                }
            }
        });
        if let Some(reason) = blocked {
            self.say_at_caret(reason, cx);
        }
        if stale {
            self.picker.refused = Some(TABLE_CHANGED.to_owned());
        }
        self.edited(edit);
        self.keyboard_to_note(window, cx);
    }

    pub(super) fn toggle_task(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.model.stamp(self.model.byte(at));
        let edit = self.dm(window, cx, |model, _, _| {
            model.toggle_task(model.carry(&at)?)
        });
        self.edited(edit);
        cx.defer_in(window, Self::keyboard_to_note);
    }

    /// Selects a range drawn in the note: an embed as source, a link's label as formatted words.
    pub(super) fn edit_range(
        &mut self,
        range: &Stamped<Range<usize>>,
        source: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let opened = self.dm(window, cx, |model, _, _| {
            let range = model.read(range)?.clone();
            if source && model.is_source() {
                return None;
            }
            if model.is_source() != source {
                model.toggle_source();
            }
            model.set_selection(model.select(range, false));
            if !source {
                model.resume_cell();
            }
            Some(())
        });
        if opened.is_some() {
            self.source_changed(window, cx);
            cx.defer_in(window, Self::keyboard_to_note);
        }
    }

    pub(super) fn edit_match(
        &mut self,
        drawn: &Stamped<()>,
        at: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let moved = self.dm(window, cx, |model, _, _| {
            let found = model.read(drawn).is_some() && model.window().holds(at);
            if found {
                model.jump_to(at);
            }
            found
        });
        if moved {
            self.keyboard_to_note(window, cx);
            self.reveal_caret(cx);
        }
        moved
    }

    pub(super) fn replace(
        &mut self,
        drawn: &Stamped<()>,
        query: &find::Needle,
        ranges: &[Range<usize>],
        with: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> find::Replaced {
        let replaced = self.dm(window, cx, |model, _, _| {
            model.read(drawn)?;
            Some(model.replace_matches(ranges, with, |words, range| {
                query.matches(words, range.clone()).first() == Some(range)
            }))
        });
        let Some(replaced) = replaced else {
            return find::Replaced::Changed;
        };
        let (edit, count) = replaced.made.unzip();
        let after = edit.as_ref().and_then(Edit::after);
        self.edited(edit);
        cx.notify();
        if !self.flush(window, cx) {
            return find::Replaced::Changed;
        }
        find::Replaced::Done {
            count: count.unwrap_or(0),
            after: after.map(|selection| selection.head.get()),
            kept_cells: replaced.kept_cells,
            kept_links: replaced.kept_links,
        }
    }

    fn follow_link_at_caret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dm(window, cx, |_, _, _| ());
        let written = self.picker.just_written(&self.model);
        let at = written.and_then(|end| end.checked_sub(1));
        let caret = self.model.selection().map(|now| now.head.get());
        let Some(at) = at.or(caret) else { return };
        let Some(target) = self.source_link(at, cx) else {
            return;
        };
        if field::missing_link(&target, &self.links, cx) {
            self.change_link(at, window, cx);
        } else {
            field::follow_link(target, &self.links.clone(), window, cx);
        }
    }

    fn vertical(
        &mut self,
        toward: Toward,
        shift: bool,
        goal: Option<super::state::Goal>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.dm(window, cx, |_, _, _| ());
        let Some(selection) = self.model.selection() else {
            return false;
        };
        let now = self.model.stamp(Some(selection));
        let collapse = !shift && !selection.range().is_empty();
        let goal = goal.filter(|goal| goal.1 == now && !collapse);
        let goal = goal.map(|goal| goal.0);
        let to = self
            .beside_row(toward, shift, goal, cx)
            .unwrap_or_else(|| (hard_line(&self.model, toward), None, None));
        let (head, x, cell) = to;
        self.dm(window, cx, |model, _, _| {
            if let Some((cell, at)) = cell
                && model.open_cell(cell, at)
            {
                return;
            }
            let edge = match toward {
                Toward::Start if shift => model.byte(0),
                Toward::End if shift => model.byte(model.source().len()),
                _ => selection.head,
            };
            let head = head.unwrap_or(edge);
            if shift {
                model.set_selection(Selection { head, ..selection });
            } else if head != selection.head {
                model.set_typing_caret(model.past_managed(selection.head, head));
            } else if collapse {
                model.set_selection(model.caret(head.get()));
            }
        });
        let now = self.model.stamp(self.model.selection());
        self.goal = x.filter(|_| cell.is_none()).map(|x| (x, now));
        true
    }

    /// The byte one drawn row up or down, the column to keep, and the table cell to open there.
    /// `None`: this block is not laid out yet.
    #[allow(clippy::type_complexity)]
    fn beside_row(
        &self,
        toward: Toward,
        shift: bool,
        goal: Option<gpui::Pixels>,
        cx: &App,
    ) -> Option<(
        Option<NoteByte>,
        Option<gpui::Pixels>,
        Option<(Cell, usize)>,
    )> {
        let (model, input) = (&self.model, self.input.read(cx));
        let (seat, view) = (model.seat()?, model.display()?);
        let painted = *model.read(self.painted.as_ref()?)?;
        if painted.0 != Some(seat) {
            return None;
        }
        let up = toward == Toward::Start;
        let head = view.selection.head.get();
        let drawn = input
            .prepaint_caret_geometry()
            .filter(|_| painted.1 == model.selection());
        let caret = drawn
            .map(|caret| caret.cursor_bounds())
            .or_else(|| input.range_to_bounds(&(head..head)))?;
        let (area, line) = (input.input_bounds(), input.line_height()?);
        let x = goal.unwrap_or(caret.left());
        let row = f32::from((caret.top() - area.top()) / line).round();
        let next = if up { row - 1. } else { row + 1. };
        if next >= 0. && next < input.display_map().display_row_count() as f32 {
            let y = area.top() + line * (next + 0.5);
            let (mut at, line_end) = input.index_for_mouse_position(point(x, y));
            if line_end {
                // The end of a wrapped row is the start of the next one.
                at -= view.text[..at]
                    .chars()
                    .next_back()
                    .map_or(0, char::len_utf8);
            }
            return Some((Some(seat.note(model.input_caret(at))), Some(x), None));
        }
        let Some(beside) = model.neighbour(toward) else {
            return Some((None, Some(x), None));
        };
        let edge = if up { area.top() } else { area.bottom() };
        let row = self.probe.row_beside(edge, !up, seat.range());
        let stop = row.as_ref().and_then(|row| {
            let stops = row.stops.iter();
            stops
                .filter(|(at, _)| model.byte(*at).get() == *at)
                .min_by(|a, b| f32::from((a.1 - x).abs()).total_cmp(&(b.1 - x).abs().into()))
        });
        let table = !shift && beside.kind == BlockKind::Table;
        let cell = row.as_ref().zip(stop).filter(|_| table);
        let cell = cell.and_then(|(row, (at, left))| {
            let (cell, _) = self.probe.cell(point(*left, (row.top + row.bottom) / 2.))?;
            (cell.table == beside.text.start).then_some((cell, *at))
        });
        let at = stop.map_or_else(
            || match (&beside.mark, up) {
                (_, true) => beside.text.end,
                (Some(mark), false) => mark.end,
                (None, false) => beside.text.start,
            },
            |stop| stop.0,
        );
        Some((Some(model.byte(at)), Some(x), cell))
    }
}

/// A line up or down by its column of letters, for a block that is not laid out yet.
fn hard_line(model: &NoteModel, toward: Toward) -> Option<NoteByte> {
    let (source, head) = (model.source(), model.selection()?.head.get());
    let line_start = |at: usize| source[..at].rfind('\n').map_or(0, |newline| newline + 1);
    let start = line_start(head);
    let to = match toward {
        Toward::Start => line_start(start.checked_sub(1)?),
        Toward::End => head + source[head..].find('\n')? + 1,
    };
    let line = source[to..].split('\n').next()?;
    let column = source[start..head].chars().count();
    let at = line
        .char_indices()
        .nth(column)
        .map_or(line.len(), |at| at.0);
    Some(model.byte((to + at).max(model.line_words_start(to))))
}

/// Opens the block past the edge that a key acts over. `true`: the caret moved already.
fn edge(model: &mut NoteModel, toward: Toward, reach: Reach, selected: bool) -> bool {
    if model.active_cell().is_some() {
        return false;
    }
    if let Some(line) = model.fresh_line() {
        let (before, after) = model.source().split_at(line.at);
        let at = match toward {
            Toward::Start => line.at - usize::from(before.ends_with('\n')),
            Toward::End => line.at + usize::from(after.starts_with('\n')),
        };
        if toward == Toward::Start || at > line.at {
            model.set_selection(model.caret(at));
        }
        return true;
    }
    if reach == Reach::Line && model.widen_by_mark() {
        return false;
    }
    let Some(view) = model.display() else {
        return false;
    };
    let head = view.selection.head.get();
    let beyond = match toward {
        Toward::Start => slice(view.text, 0..head),
        Toward::End => slice(view.text, head..view.text.len()),
    };
    let at_edge = beyond.is_empty() || (reach == Reach::Word && beyond.trim().is_empty());
    if at_edge && (selected || view.selection.range().is_empty()) {
        if reach == Reach::Word {
            model.widen_to_words(toward);
        } else {
            model.widen(toward);
        }
    }
    false
}

fn on_key(state: &Entity<NoteState>, key: Key, window: &mut Window, cx: &mut App) {
    let editor = state.read(cx);
    let owns = editor.owns_keys(window, cx)
        || (key == Key::Menu && editor.probe.context_link(None, window).is_some());
    let took = owns
        && (links::key(state, key, window, cx)
            || state.update(cx, |state, cx| {
                state.input(window, cx, |state, window, cx| state.key(key, window, cx))
            }));
    if took {
        cx.stop_propagation();
    }
}

fn take<A: Action>(frame: Div, state: &Entity<NoteState>, key: Key) -> Div {
    let state = state.clone();
    frame.capture_action(move |_: &A, window, cx| on_key(&state, key, window, cx))
}

fn tab<A: Action>(frame: Div, state: &Entity<NoteState>, back: bool) -> Div {
    let state = state.clone();
    frame.capture_action(move |_: &A, window, cx| {
        if state.read(cx).owns_keys(window, cx) && links::tab_in(&state, !back, window, cx) {
            cx.stop_propagation();
        } else {
            on_key(&state, Key::Tab(back), window, cx);
        }
    })
}

fn escape(state: &Entity<NoteState>, window: &mut Window, cx: &mut App) {
    if !state.read(cx).owns_keys(window, cx) {
        return;
    }
    if links::escape(state, window, cx) {
        return cx.stop_propagation();
    }
    state.update(cx, |state, cx| {
        if state.composing(window, cx) {
            return state.dm(window, cx, |_, _, _| ());
        }
        state.input(window, cx, |state, window, cx| {
            state.key(Key::Native, window, cx);
            state.dm(window, cx, |model, _, _| {
                let selection = model.selection().filter(|now| !now.range().is_empty());
                if let Some(selection) = selection {
                    let cell = model.active_cell();
                    model.set_selection(model.caret(selection.head.get()));
                    if cell.is_some() {
                        model.resume_cell();
                    }
                }
            });
        });
        state.escape_armed = true;
        cx.notify();
    });
}

pub(super) fn keys(frame: Div, state: &Entity<NoteState>) -> Div {
    use Reach::{Letter, Line, Word};
    use Toward::{End, Start};
    use gpui_base::actions as base;
    let (toggles, inserts) = (state.clone(), state.clone());
    let (escapes, selects, enters) = (state.clone(), state.clone(), state.clone());
    let frame = frame
        .capture_action(move |_: &super::ToggleNoteSource, window, cx| {
            toggles.update(cx, |state, cx| {
                let typing = state.owns_keys(window, cx);
                if typing || !state.picker.is_open() {
                    state.toggle_source(window, cx);
                    state.keyboard_to_note(window, cx);
                }
            });
            cx.stop_propagation();
        })
        .capture_key_down(move |event, window, cx| {
            let (key, held) = (&event.keystroke.key, &event.keystroke.modifiers);
            let found = key_table::find(super::KEYS, key, *held, held.secondary(cx));
            if found == Some(NoteKeyAct::Insert)
                && let Some(how) = table::insertion(key)
            {
                on_key(&inserts, Key::Table(how), window, cx);
            }
        })
        .capture_action(move |_: &library::Escape, window, cx| escape(&escapes, window, cx))
        .capture_action(move |_: &crate::gui::ToggleLookup, window, cx| {
            let took = selects.update(cx, |state, cx| {
                state.owns_keys(window, cx)
                    && (state.composing(window, cx) || {
                        state.dm(window, cx, |_, _, _| ());
                        state.links_selection(false, cx)
                    })
            });
            if took {
                cx.stop_propagation();
            }
        })
        .capture_action(move |action: &library::Enter, window, cx| {
            let key = match action {
                action if action.secondary => Key::FollowLink,
                action if action.shift => Key::Native,
                _ => Key::Markdown(MarkdownKey::Enter),
            };
            on_key(&enters, key, window, cx);
        });
    let frame = take::<super::TableMenu>(frame, state, Key::Menu);
    let frame = take::<library::MoveLeft>(frame, state, Key::Edge(Start, Letter, false));
    let frame = take::<library::MoveRight>(frame, state, Key::Edge(End, Letter, false));
    let frame = take::<base::SelectLeft>(frame, state, Key::Edge(Start, Letter, true));
    let frame = take::<base::SelectRight>(frame, state, Key::Edge(End, Letter, true));
    let frame = take::<library::Backspace>(frame, state, Key::Edge(Start, Letter, false));
    let frame = take::<library::Delete>(frame, state, Key::Edge(End, Letter, false));
    let (line_back, line_on) = (Key::Edge(Start, Line, false), Key::Edge(End, Letter, false));
    let frame = take::<library::DeleteToBeginningOfLine>(frame, state, line_back);
    let frame = take::<library::DeleteToEndOfLine>(frame, state, line_on);
    let (word_back, word_on) = (Key::Edge(Start, Word, true), Key::Edge(End, Word, true));
    let frame = take::<library::MoveToPreviousWord>(frame, state, word_back);
    let frame = take::<library::MoveToNextWord>(frame, state, word_on);
    let frame = take::<library::SelectToPreviousWordStart>(frame, state, word_back);
    let frame = take::<library::SelectToNextWordEnd>(frame, state, word_on);
    let (word_back, word_on) = (Key::Edge(Start, Word, false), Key::Edge(End, Word, false));
    let frame = take::<library::DeleteToPreviousWordStart>(frame, state, word_back);
    let frame = take::<library::DeleteToNextWordEnd>(frame, state, word_on);
    let frame = take::<library::MoveUp>(frame, state, Key::Vertical(Start, false));
    let frame = take::<library::MoveDown>(frame, state, Key::Vertical(End, false));
    let frame = take::<base::SelectUp>(frame, state, Key::Vertical(Start, true));
    let frame = take::<base::SelectDown>(frame, state, Key::Vertical(End, true));
    let frame = take::<library::MoveHome>(frame, state, Key::LineStart);
    let frame = take::<library::MoveToStartOfLine>(frame, state, Key::LineStart);
    let frame = take::<library::SelectToStartOfLine>(frame, state, Key::LineStart);
    let frame = take::<library::MoveEnd>(frame, state, Key::Native);
    let frame = take::<library::MoveToEndOfLine>(frame, state, Key::Native);
    let frame = take::<library::SelectToEndOfLine>(frame, state, Key::Native);
    let frame = take::<library::Copy>(frame, state, Key::Copy);
    let frame = take::<library::Cut>(frame, state, Key::Cut);
    let frame = take::<library::Paste>(frame, state, Key::Paste);
    let frame = take::<PastePlain>(frame, state, Key::PastePlain);
    let frame = tab::<library::IndentInline>(frame, state, false);
    let frame = tab::<library::OutdentInline>(frame, state, true);
    let frame = take::<library::Indent>(frame, state, Key::Markdown(MarkdownKey::Nest));
    let frame = take::<library::Outdent>(frame, state, Key::Markdown(MarkdownKey::Unnest));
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
    let frame = take::<super::FoldSection>(frame, state, Key::Fold(true));
    let frame = take::<super::OpenSection>(frame, state, Key::Fold(false));
    let frame = take::<ToggleStrong>(frame, state, Key::Markdown(MarkdownKey::Strong));
    take::<ToggleEmphasis>(frame, state, Key::Markdown(MarkdownKey::Emphasis))
}
