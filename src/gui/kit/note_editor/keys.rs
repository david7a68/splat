//! The keys of a note. A key at the edge of the open block opens the next block before the text
//! area acts on it. Up and Down keep their column over the whole note.
use super::field;
use super::pointer::Pointer;
use super::state::{Ed, Goal, NoteState, Reveal, edit, event};
use super::{NoteKeyAct, links};
use crate::gui::kit::markdown::table;
use crate::gui::kit::markdown_source::{PastePlain, ToggleEmphasis, ToggleStrong};
use crate::gui::kit::{find, key_table, rich_paste};
use crate::gui::theme::Type;
use gpui::{
    Action, App, ClipboardItem, Div, Entity, InteractiveElement as _, Pixels, Window, point, px,
};
use gpui_component::input as library;
use splat_content_ui::note_editor::line_start;
use splat_note_editor::markdown_keys::MarkdownKey;
use splat_note_editor::table::{Cell, Insert, Move};
use splat_note_editor::{
    BlockKind, CopiedNote, NO_STYLE, NoteByte, NoteModel, NotePaste, Refused, Selection, Stamped,
    Taken, Toward, slice,
};
use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reach {
    Letter,
    Word,
    Line,
}

/// What a key does with the words that it goes over.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Over {
    Move,
    Select,
    Delete,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Key {
    Menu,
    Table(Insert),
    Native,
    Line,
    Edge(Toward, Reach, Over),
    Backspace(Reach),
    LineStart,
    Vertical(Toward, bool),
    Step(bool),
    All,
    /// To the note's start or end, with or without a selection.
    Whole(Toward, bool),
    Page(Toward),
    Swallow,
    FollowLink,
    Markdown(MarkdownKey),
    Copy,
    Cut,
    Paste,
    PastePlain,
    LookUp,
    Fold(bool),
    Tab(bool),
}

pub(super) const KEEPS_MARK: &str = "This mark must stay. Other lines would change without it.";
pub(super) const KEEPS_NUMBER: &str =
    "This mark must stay. Without it, the list would show another number here.";
pub(super) const NO_HEADING: &str =
    "Choose lines of text. Code, tables and tasks cannot be headings.";
pub(super) const KEEPS_LEVEL: &str =
    "This item must stay at its level. Other lines would change with it.";

/// Where Up or Down goes: the byte, the column to keep, and the table cell to open there.
type Beside = (Option<NoteByte>, Option<Pixels>, Option<(Cell, usize)>);

/// The selected words as a search of Lookup.
pub(super) fn search_words(model: &NoteModel) -> Option<String> {
    let view = model.display()?;
    let selected = view.text.get(view.selection.range())?;
    crate::lookup::search_words(selected).map(str::to_owned)
}

impl Ed<'_, '_> {
    /// `true`: the text area does not act on the key too.
    pub(super) fn key(&mut self, key: Key) -> bool {
        self.last_click = None;
        self.hint = None;
        let escaped = std::mem::take(&mut self.escape_armed);
        let (goal, turned) = (self.goal.take(), self.turned.take());
        let key = match key {
            Key::Markdown(MarkdownKey::Enter) if self.composing() => Key::Native,
            Key::Markdown(_) if self.composing() => return true,
            key => key,
        };
        use Over::Select;
        match key {
            Key::Menu | Key::Page(_) | Key::Vertical(..) | Key::Edge(_, _, Select) => self.land(),
            _ => self.settle(),
        }
        self.pointer = Pointer::Idle;
        let takes = matches!(
            key,
            Key::Cut
                | Key::Paste
                | Key::PastePlain
                | Key::Backspace(_)
                | Key::Edge(_, _, Over::Delete)
                | Key::Line
                | Key::Markdown(MarkdownKey::Enter)
        );
        if takes && self.shows_hidden() {
            return true;
        }
        let cell = self.model.active_cell();
        let out = matches!(
            key,
            Key::Backspace(_)
                | Key::Tab(true)
                | Key::Step(true)
                | Key::Markdown(MarkdownKey::Enter | MarkdownKey::Unnest)
        );
        if out && self.dm(NoteModel::end_nested) {
            self.cx.notify();
            return true;
        }
        match key {
            Key::Menu => self.context_menu(None),
            Key::Table(how) => {
                let Some(cell) = cell else { return false };
                self.table_action(Some(cell), table::Action::Insert(how));
                true
            }
            Key::FollowLink => {
                let kept = self.composing() || self.picker.open.is_some();
                self.follow_link_at_caret() || kept || !self.host.page_takes_ctrl_enter
            }
            Key::Fold(fold) => {
                self.fold_key(fold);
                true
            }
            Key::Native | Key::Line => {
                self.dm(NoteModel::stop_waiting);
                false
            }
            Key::Edge(toward, reach, Select) if self.model.resting() => {
                let to = self.model.step(toward, reach == Reach::Word);
                self.dm(|model| to.map(|to| model.set_selection(to)));
                true
            }
            Key::Edge(toward, reach, over) => self.dm(|model| edge(model, toward, reach, over)),
            Key::Backspace(reach) => {
                if self.dm(|model| model.takes_mark()) {
                    // The letters of a hidden mark never go one by one.
                    self.markdown_key(MarkdownKey::Unmark);
                    return true;
                }
                self.dm(|model| edge(model, Toward::Start, reach, Over::Delete))
            }
            Key::LineStart => {
                self.dm(|model| model.is_source() && model.widen_by_mark());
                false
            }
            Key::Vertical(toward, false) if cell.is_some() => {
                self.dm(|model| model.move_cell(Move::Vertical(toward)))
            }
            Key::Vertical(toward, shift) => self.vertical(toward, shift, goal),
            Key::Step(back) => {
                self.dm(NoteModel::stop_waiting);
                let step = self.host.on_step.clone();
                if let Some(now) = step.and_then(|step| step(back, self.window, self.cx)) {
                    self.asked = Some(now.revision);
                    self.follow(&now);
                }
                true
            }
            Key::Whole(toward, false) => {
                self.dm(|model| model.move_to_edge(toward));
                self.reveal_caret();
                if toward == Toward::Start {
                    self.reveal = Some(Reveal::Start);
                }
                true
            }
            Key::All | Key::Whole(..) => {
                self.dm(|model| {
                    let (now, len) = (model.selection(), model.source().len());
                    let anchor = now.map_or(0, |now| now.anchor.get());
                    model.set_selection(match key {
                        Key::Whole(Toward::Start, _) => model.select(0..anchor, true),
                        Key::Whole(..) => model.select(anchor..len, false),
                        _ => model.select(0..len, now.is_some_and(Selection::reversed)),
                    });
                });
                self.reveal_caret();
                true
            }
            Key::Page(toward) => {
                let (line, column) = (self.size.line(Type::Prose), self.scroll.bounds());
                let step = (column.size.height - line).max(line);
                let (at, lowest) = (self.scroll.offset(), -self.scroll.max_offset().y);
                let step = if toward == Toward::Start { step } else { -step };
                let y = (at.y + step).clamp(lowest, px(0.));
                self.scroll.set_offset(point(at.x, y));
                let caret = self.visible_caret(self.cx).map(|caret| caret.center());
                let from = turned.and_then(|at| self.model.read(&at).copied());
                let from = from.or(caret).unwrap_or(column.center());
                let now = self.model.stamp(self.model.selection());
                let goal = goal.filter(|goal| goal.at == now);
                // At an end of the note the caret goes the part of the way that the page cannot.
                let to = from.y + (y - at.y) - step;
                let to = to
                    .min(column.bottom() - line / 2.)
                    .max(column.top() + line / 2.);
                let to = point(goal.map_or(from.x, |goal| goal.x), to);
                self.turned = Some(self.model.stamp(to));
                self.cx.notify();
                true
            }
            Key::Swallow => true,
            Key::Copy => {
                let Some((text, metadata)) = self.model.copy_with_metadata() else {
                    return false;
                };
                let item = ClipboardItem::new_string_with_metadata(text, metadata);
                self.cx.write_to_clipboard(item);
                true
            }
            Key::Cut => {
                let Some(markdown) = self.model.cut_markdown() else {
                    return false;
                };
                let item = ClipboardItem::new_string(markdown);
                self.cx.write_to_clipboard(item);
                self.paste_words("")
            }
            Key::Paste => {
                let mut item = self.cx.read_from_clipboard();
                self.paste(&mut item)
            }
            Key::PastePlain => {
                let text = self.cx.read_from_clipboard().and_then(|item| item.text());
                if let Some(text) = text
                    && !self.offer_cell_paste(&text)
                {
                    self.paste_words(&text);
                }
                true
            }
            Key::LookUp => {
                let Some(words) = search_words(&self.model) else {
                    return false;
                };
                self.window
                    .dispatch_action(Box::new(crate::gui::LookUp(words.into())), self.cx);
                true
            }
            Key::Markdown(MarkdownKey::Enter) if cell.is_some() => {
                self.next_cell(Move::Enter);
                true
            }
            Key::Markdown(key) => self.markdown_key(key) || key != MarkdownKey::Enter,
            Key::Tab(_) if escaped || self.picker.open.is_some() => false,
            Key::Tab(true) if cell.is_some() => self.dm(|model| model.move_cell(Move::Tab(true))),
            Key::Tab(_) if cell.is_some() => self.next_cell(Move::Tab(false)),
            Key::Tab(back) => {
                let item = self.dm(|model| model.in_list_item());
                if item && back {
                    self.markdown_key(MarkdownKey::Unnest);
                } else if item {
                    self.markdown_key(MarkdownKey::Nest);
                }
                item
            }
        }
    }

    pub(super) fn markdown_key(&mut self, key: MarkdownKey) -> bool {
        let made = self.dm(|model| model.markdown_key(key));
        let reason = made.as_ref().err().and_then(|refused| match key {
            MarkdownKey::Strong | MarkdownKey::Emphasis => Some(NO_STYLE),
            MarkdownKey::Unmark | MarkdownKey::Level(0) => Some(match refused {
                Refused::Number => KEEPS_NUMBER,
                Refused::Words => KEEPS_MARK,
            }),
            MarkdownKey::Level(_) => Some(NO_HEADING),
            MarkdownKey::Nest | MarkdownKey::Unnest => Some(KEEPS_LEVEL),
            _ => None,
        });
        if let Some(reason) = reason {
            self.say_at_caret(reason);
        }
        self.cx.notify();
        let done = made.is_ok();
        self.edited(made.ok().flatten());
        done
    }

    /// `false`: the text area pastes the words.
    pub(super) fn paste(&mut self, clipboard: &mut Option<ClipboardItem>) -> bool {
        let text = clipboard.as_ref().and_then(|item| item.text());
        let copied = clipboard.as_ref().and_then(|item| item.metadata());
        if let Some(copied) = copied.and_then(|data| CopiedNote::read(text.as_deref(), data)) {
            return match self.dm(|model| copied.paste(model)) {
                NotePaste::Link(edit) => self.edited(Some(edit)),
                NotePaste::Words(words) => self.offer_cell_paste(words) || self.paste_words(words),
            };
        }
        if let Some(images) = rich_paste::images(clipboard, text.as_deref()) {
            self.attach_at(self.model.insert_place(), images);
            return true;
        }
        match self.dm(|model| model.paste_link(text.as_deref()?)) {
            Some(Taken::Edited(edit)) => return self.edited(Some(edit)),
            Some(Taken::Refused(reason)) => {
                self.say_at_caret(reason);
                return true;
            }
            _ => {}
        }
        if let Some(words) = rich_paste::markdown(clipboard.as_ref()) {
            return self.offer_cell_paste(&words) || self.paste_words(&words);
        }
        text.is_some_and(|words| self.offer_cell_paste(&words) || self.paste_words(&words))
    }

    /// An act on a cell drawn for the words of `drawn`. Its row's number holds in those words only,
    /// or with the DM's own composition in them.
    pub(super) fn table_press(&mut self, drawn: Stamped<()>, cell: Cell, action: table::Action) {
        let same = self.model.read(&drawn).is_some();
        if matches!(action, table::Action::Fallback) {
            if same && self.model.active_cell() == Some(cell) {
                self.program(NoteModel::table_source);
            }
            return;
        }
        self.settle();
        self.table_action(self.now_cell(cell).filter(|_| same), action);
    }

    /// Tab or Enter in a cell. `false`: the table cannot get a row.
    fn next_cell(&mut self, how: Move) -> bool {
        if self.dm(|model| model.move_cell(how)) {
            return true;
        }
        let edit = self.dm(|model| model.end_row(how));
        self.cx.notify();
        self.edited(edit)
    }

    fn table_action(&mut self, cell: Option<Cell>, action: table::Action) {
        use table::Action::{Delete, Fallback, Insert, Source};
        let mut blocked = None;
        let edit = self.dm(|model| {
            let cell = cell?;
            Some(match action {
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
            })
        });
        if let Some(reason) = blocked {
            self.say_at_caret(reason);
        }
        let changed = edit.is_none();
        self.edited(edit.flatten());
        self.keyboard_to_note();
        if !self.flush() || changed {
            let refused = "The table changed. Choose the row or column again.";
            self.picker.refused = Some(refused.to_owned());
        }
        self.cx.notify();
    }

    pub(super) fn toggle_task(&mut self, at: usize) {
        let at = self.now(at);
        let edit = at.and_then(|at| self.dm(|model| model.toggle_task(at)));
        self.edited(edit);
        self.keyboard_to_note_soon();
    }

    fn keyboard_to_note_soon(&mut self) {
        self.cx.defer_in(self.window, |s, window, cx| {
            Ed { s, window, cx }.keyboard_to_note();
        });
    }

    /// Selects a range drawn in the note: an embed as source, a link's label as formatted words.
    pub(super) fn edit_range(&mut self, range: Range<usize>, source: bool) {
        let opened = self.dm(|model| {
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
            self.source_changed();
            self.keyboard_to_note_soon();
        }
    }

    pub(super) fn edit_match(&mut self, drawn: &Stamped<()>, found: Range<usize>) -> bool {
        let moved = self.dm(|model| {
            let holds = model.read(drawn).is_some() && model.window().holds(found.start);
            if holds {
                model.jump_to(found.start);
                let cell = model.active_cell();
                model.set_selection(model.select(found, false));
                if cell.is_some() {
                    model.resume_cell();
                }
            }
            holds
        });
        if moved {
            self.keyboard_to_note();
            self.reveal_caret();
        }
        moved
    }

    pub(super) fn replace(
        &mut self,
        drawn: &Stamped<()>,
        query: &find::Needle,
        ranges: &[Range<usize>],
        with: &str,
    ) -> find::Replaced {
        let replaced = self.dm(|model| {
            model.read(drawn)?;
            Some(model.replace_matches(ranges, with, |words, range| {
                query.matches(words, range.clone()).first() == Some(range)
            }))
        });
        let Some(replaced) = replaced else {
            return find::Replaced::Changed;
        };
        let (edit, count) = replaced.unzip();
        let after = edit.as_ref().map(|edit| edit.after);
        self.edited(edit);
        self.cx.notify();
        if !self.flush() {
            return find::Replaced::Changed;
        }
        find::Replaced::Done {
            count: count.unwrap_or(0),
            after: after.map(|selection| selection.head.get()),
        }
    }

    /// `false`: no link is at the caret.
    fn follow_link_at_caret(&mut self) -> bool {
        // After a pick the DM goes on: the page has the key, and a caret in the link opens it.
        let written = self.picker.just_written(&self.model);
        let written = written.filter(|_| !self.host.page_takes_ctrl_enter);
        let at = written.and_then(|end| end.checked_sub(1));
        let caret = self.model.selection().map(|now| now.head.get());
        let link = |at| Some((at, self.source_link(at, self.cx)?));
        let Some((at, target)) = at.or(caret).and_then(link) else {
            return false;
        };
        if field::missing_link(&target, &self.host.links, self.cx) {
            self.change_link(at);
        } else {
            field::follow_link(target, &self.s.host.links, self.window, self.cx);
        }
        true
    }

    fn vertical(&mut self, toward: Toward, shift: bool, goal: Option<Goal>) -> bool {
        let Some(selection) = self.model.selection() else {
            return false;
        };
        let now = self.model.stamp(Some(selection));
        let collapse = !shift && !selection.range().is_empty();
        let goal = goal.filter(|goal| goal.at == now && !collapse);
        let to = self.beside_row(toward, shift, goal, self.cx);
        let (head, x, cell) = to.unwrap_or_else(|| (hard_line(&self.model, toward), None, None));
        let row = head.and_then(|head| self.model.seat()?.seat(head));
        let line = self.model.line_beyond(toward);
        if let Some(line) = line.filter(|_| !shift && row.is_none()) {
            self.dm(|model| model.open_line(line));
            return true;
        }
        self.dm(|model| {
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
        let at = self.model.stamp(self.model.selection());
        let back = (selection.head, toward);
        self.goal = x.filter(|_| cell.is_none()).map(|x| Goal { x, at, back });
        true
    }
}

impl NoteState {
    /// `None`: this block is not laid out yet.
    fn beside_row(
        &self,
        toward: Toward,
        shift: bool,
        goal: Option<Goal>,
        cx: &App,
    ) -> Option<Beside> {
        let (model, input) = (&self.model, self.input.read(cx));
        let (seat, view) = (model.seat()?, model.display()?);
        if model.covered() {
            return None;
        }
        let painted = *model.read(self.painted.as_ref()?)?;
        if painted.0 != Some(seat) {
            return None;
        }
        let up = toward == Toward::Start;
        let head = view.selection.head.get();
        let drawn = input.prepaint_caret_geometry();
        let caret = drawn
            .filter(|_| painted.1 == model.selection())
            .map(|caret| caret.cursor_bounds())
            .or_else(|| input.range_to_bounds(&(head..head)))?;
        let (area, line) = (input.input_bounds(), input.line_height()?);
        let x = goal.map_or(caret.left(), |goal| goal.x);
        let back = goal.filter(|goal| goal.back.1 != toward);
        let back = back.map(|goal| goal.back.0);
        let row = ((caret.top() - area.top()) / line).round();
        let next = if up { row - 1. } else { row + 1. };
        if next >= 0. && next < input.display_map().display_row_count() as f32 {
            let y = area.top() + line * (next + 0.5);
            let back = back.filter(|at| {
                let at = seat.seat(*at).map(|at| model.shown(at));
                let caret = at.and_then(|at| input.range_to_bounds(&(at..at)));
                caret.is_some_and(|caret| caret.top() <= y && y < caret.bottom())
            });
            if back.is_some() {
                return Some((back, Some(x), None));
            }
            let (mut at, line_end) = input.index_for_mouse_position(point(x, y));
            if line_end {
                // The end of a wrapped row is the start of the next one.
                let last = view.text[..at].chars().next_back();
                at -= last.map_or(0, char::len_utf8);
            }
            return Some((Some(seat.note(model.input_caret(at))), Some(x), None));
        }
        let Some(beside) = model.neighbour(toward) else {
            return Some((None, Some(x), None));
        };
        // An open empty line beside a heading is higher than its row.
        let row = self.probe.row_beside(area.center().y, !up, seat.range());
        let away = |stop: &(usize, Pixels)| f32::from((stop.1 - x).abs());
        let stop = row.as_ref().and_then(|row| {
            let stops = row.stops.iter();
            let stops = stops.filter(|(at, _)| model.byte(*at).get() == *at);
            let same = back.and_then(|at| stops.clone().find(|stop| stop.0 == at.get()));
            same.or_else(|| stops.min_by(|a, b| away(a).total_cmp(&away(b))))
        });
        let table = !shift && beside.kind == BlockKind::Table;
        let cell = row.as_ref().zip(stop).filter(|_| table);
        let cell = cell.and_then(|(row, (at, left))| {
            let (cell, _) = self.probe.cell(point(*left, (row.top + row.bottom) / 2.))?;
            (cell.table == beside.text.start).then_some((cell, *at))
        });
        let mark = beside.mark.as_ref().map(|mark| mark.end);
        let start = mark.unwrap_or(beside.text.start);
        let near = if up { beside.text.end } else { start };
        let at = stop.map_or(near, |stop| stop.0);
        Some((Some(model.byte(at)), Some(x), cell))
    }
}

/// A line up or down by its column of letters, for a block that is not laid out yet.
fn hard_line(model: &NoteModel, toward: Toward) -> Option<NoteByte> {
    let (source, head) = (model.source(), model.selection()?.head.get());
    let start = line_start(source, head);
    let to = match toward {
        Toward::Start => line_start(source, start.checked_sub(1)?),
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
fn edge(model: &mut NoteModel, toward: Toward, reach: Reach, over: Over) -> bool {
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
            model.set_typing_caret(model.byte(at));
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
    let selected = over == Over::Select || (over == Over::Move && reach == Reach::Word);
    if at_edge && (selected || view.selection.range().is_empty()) {
        if over == Over::Move && toward == Toward::Start && model.step_over_mark() {
            return reach == Reach::Letter;
        }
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
    if !owns {
        return;
    }
    let picker = links::key(state, key, window, cx);
    if picker || event(state, window, cx, |ed| ed.key(key)) {
        // Only the picker and Follow link use Enter as a command. Newlines can repeat.
        if key == Key::FollowLink || (picker && key == Key::Markdown(MarkdownKey::Enter)) {
            key_table::submitted(window, cx);
        }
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

/// Escape closes the picker, else ends the selection. Tab then leaves the note.
fn escape(state: &Entity<NoteState>, window: &mut Window, cx: &mut App) {
    if !state.read(cx).owns_keys(window, cx) {
        return;
    }
    let closed = event(state, window, cx, |ed| {
        if ed.composing() {
            ed.settle();
            return false;
        }
        if ed.picker.open.is_some() {
            ed.links_close();
            return true;
        }
        ed.key(Key::Native);
        ed.dm(|model| {
            let selection = model.selection().filter(|now| !now.range().is_empty());
            if let Some(selection) = selection {
                let cell = model.active_cell();
                model.set_selection(model.caret(selection.head.get()));
                if cell.is_some() {
                    model.resume_cell();
                }
            }
        });
        ed.escape_armed = true;
        ed.cx.notify();
        false
    });
    if closed {
        cx.stop_propagation();
    }
}

/// `in_tile`: the DM screen keeps Ctrl with a digit for its grids.
pub(super) fn keys(frame: Div, state: &Entity<NoteState>, in_tile: bool) -> Div {
    use Over::{Delete, Move, Select};
    use Reach::{Letter, Line, Word};
    use Toward::{End, Start};
    use gpui_base::actions as base;
    let (toggles, inserts) = (state.clone(), state.clone());
    let (escapes, selects, enters) = (state.clone(), state.clone(), state.clone());
    let frame = frame
        .capture_action(move |_: &super::ToggleNoteSource, window, cx| {
            edit(&toggles, window, cx, |ed| {
                if ed.owns_keys(ed.window, ed.cx) || !ed.picker.open.is_some() {
                    ed.toggle_source();
                    ed.keyboard_to_note();
                }
            });
            cx.stop_propagation();
        })
        .capture_key_down(move |down, window, cx| {
            let (key, held) = (&down.keystroke.key, &down.keystroke.modifiers);
            let typed = down.keystroke.key_char.as_ref();
            let typed = typed.filter(|_| inserts.read(cx).model.holding());
            if let Some(typed) = typed.filter(|_| !held.control && !held.alt && !held.platform) {
                event(&inserts, window, cx, |ed| ed.type_over(typed));
                return cx.stop_propagation();
            }
            let found = key_table::find(super::KEYS, key, *held, held.secondary(cx));
            if let Some(how) = table::insertion(key).filter(|_| found == Some(NoteKeyAct::Insert)) {
                on_key(&inserts, Key::Table(how), window, cx);
            }
            let level = key.parse().ok().filter(|_| !in_tile);
            if let Some(level) = level.filter(|_| found == Some(NoteKeyAct::Level)) {
                on_key(
                    &inserts,
                    Key::Markdown(MarkdownKey::Level(level)),
                    window,
                    cx,
                );
            }
        })
        .capture_action(move |_: &library::Escape, window, cx| escape(&escapes, window, cx))
        .capture_action(move |_: &crate::gui::ToggleLookup, window, cx| {
            let took = event(&selects, window, cx, |ed| {
                ed.owns_keys(ed.window, ed.cx) && (ed.composing() || ed.links_selection(false))
            });
            if took {
                cx.stop_propagation();
            }
        })
        .capture_action(move |action: &library::Enter, window, cx| {
            let key = match action {
                action if action.secondary => Key::FollowLink,
                action if action.shift => Key::Line,
                _ => Key::Markdown(MarkdownKey::Enter),
            };
            on_key(&enters, key, window, cx);
        });
    let frame = take::<super::TableMenu>(frame, state, Key::Menu);
    let frame = take::<library::MoveLeft>(frame, state, Key::Edge(Start, Letter, Move));
    let frame = take::<library::MoveRight>(frame, state, Key::Edge(End, Letter, Move));
    let frame = take::<base::SelectLeft>(frame, state, Key::Edge(Start, Letter, Select));
    let frame = take::<base::SelectRight>(frame, state, Key::Edge(End, Letter, Select));
    let frame = take::<library::Backspace>(frame, state, Key::Backspace(Letter));
    let frame = take::<library::Delete>(frame, state, Key::Edge(End, Letter, Delete));
    let line_on = Key::Edge(End, Letter, Delete);
    let frame = take::<library::DeleteToBeginningOfLine>(frame, state, Key::Backspace(Line));
    let frame = take::<library::DeleteToEndOfLine>(frame, state, line_on);
    let (word_back, word_on) = (Key::Edge(Start, Word, Move), Key::Edge(End, Word, Move));
    let frame = take::<library::MoveToPreviousWord>(frame, state, word_back);
    let frame = take::<library::MoveToNextWord>(frame, state, word_on);
    let (word_back, word_on) = (Key::Edge(Start, Word, Select), Key::Edge(End, Word, Select));
    let frame = take::<library::SelectToPreviousWordStart>(frame, state, word_back);
    let frame = take::<library::SelectToNextWordEnd>(frame, state, word_on);
    let word_on = Key::Edge(End, Word, Delete);
    let frame = take::<library::DeleteToPreviousWordStart>(frame, state, Key::Backspace(Word));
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
    let frame = take::<crate::gui::LookUpSelection>(frame, state, Key::LookUp);
    let frame = tab::<library::IndentInline>(frame, state, false);
    let frame = tab::<library::OutdentInline>(frame, state, true);
    let frame = take::<library::Indent>(frame, state, Key::Markdown(MarkdownKey::Nest));
    let frame = take::<library::Outdent>(frame, state, Key::Markdown(MarkdownKey::Unnest));
    let frame = take::<library::Undo>(frame, state, Key::Step(true));
    let frame = take::<library::Redo>(frame, state, Key::Step(false));
    let frame = take::<library::SelectAll>(frame, state, Key::All);
    let frame = take::<library::MoveToStart>(frame, state, Key::Whole(Start, false));
    let frame = take::<library::MoveToEnd>(frame, state, Key::Whole(End, false));
    let frame = take::<library::SelectToStart>(frame, state, Key::Whole(Start, true));
    let frame = take::<library::SelectToEnd>(frame, state, Key::Whole(End, true));
    let frame = take::<library::MovePageUp>(frame, state, Key::Page(Start));
    let frame = take::<library::MovePageDown>(frame, state, Key::Page(End));
    let frame = take::<gpui_base::input::AddCursorAbove>(frame, state, Key::Swallow);
    let frame = take::<gpui_base::input::AddCursorBelow>(frame, state, Key::Swallow);
    let frame = take::<super::FoldSection>(frame, state, Key::Fold(true));
    let frame = take::<super::OpenSection>(frame, state, Key::Fold(false));
    let frame = take::<ToggleStrong>(frame, state, Key::Markdown(MarkdownKey::Strong));
    take::<ToggleEmphasis>(frame, state, Key::Markdown(MarkdownKey::Emphasis))
}
