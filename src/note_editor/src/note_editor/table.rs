//! Editable pipe tables. A cell is a range in the note, never a copy of its words.
use super::{
    BlockKind, Edit, Event, NoteByte, NoteModel, Seat, Selection, Tag, Toward, line_end,
    line_start, markdown_keys, parse, replaced_text,
};
use std::ops::Range;

use splat_content_ui::note_editor::cells::{BLANKS, Slot, slots};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Cell {
    pub table: usize,
    pub row: usize,
    pub column: usize,
}

impl Cell {
    fn padding(
        self,
        source: &str,
        range: Range<usize>,
        text: &str,
    ) -> (&'static str, &'static str) {
        let blank = text.trim_matches(BLANKS).is_empty();
        let left = source[..range.start].trim_end_matches(BLANKS);
        let right = &source[range.end..];
        let lead = if blank && self.column == 0 && !left.ends_with('|') {
            "|"
        } else {
            ""
        };
        let trail = if blank && !right.trim_start_matches(BLANKS).starts_with('|') {
            "|"
        } else if text.ends_with('\\') && right.starts_with('|') {
            " "
        } else {
            ""
        };
        (lead, trail)
    }

    pub(super) fn fit(
        self,
        source: &str,
        seat: Range<usize>,
        range: &mut Range<usize>,
        added: &mut String,
        selection: &mut Selection,
    ) -> (&'static str, &'static str) {
        let old = &source[seat.clone()];
        let halves = [range.start, range.start.saturating_sub(1)];
        if added.is_empty()
            && range.len() == 1
            && let Some(bar) = halves
                .into_iter()
                .find(|&at| old.as_bytes()[at..].starts_with(b"\\|"))
        {
            *range = bar..bar + 2;
            *selection = Selection::caret(bar);
        }
        let (left, right) = (&old[..range.start], &old[range.end..]);
        *added = escape_pipes(left, added, |at| {
            *selection = selection.map(|byte| byte + usize::from(byte > range.start + at));
        });
        let end = if added.is_empty() { left } else { &*added };
        if right.starts_with('|') && !end.ends_with('\\') {
            added.push('\\');
        }
        self.padding(source, seat, &format!("{left}{added}{right}"))
    }
}

pub(super) fn escape_pipes(left: &str, text: &str, mut escaped: impl FnMut(usize)) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        let before = if out.is_empty() { left } else { &out };
        if ch == '|' && !before.ends_with('\\') {
            escaped(out.len());
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Insert {
    Above,
    Below,
    Left,
    Right,
}

impl Insert {
    pub fn blocked(self, cell: Cell, rectangular: bool) -> Option<&'static str> {
        match self {
            Self::Above if cell.row == 0 => Some("The header must stay first."),
            Self::Left | Self::Right if !rectangular => Some("Edit uneven rows as Markdown."),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delete {
    Row,
    Column,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Tab(bool),
    Vertical(Toward),
    Enter,
}

#[derive(Clone, Debug)]
struct Row {
    line: Range<usize>,
    slots: Vec<Slot>,
}

#[derive(Clone, Debug)]
pub struct Table {
    pub range: Range<usize>,
    lines: Vec<Row>,
    prefix: String,
}

impl Table {
    pub fn read(words: &str, range: Range<usize>) -> Option<Self> {
        let text = words.get(range.clone())?;
        let quoted = text.trim_start_matches([' ', '\t', '>']);
        let prefix = &text[..text.len() - quoted.len()];
        let mut at = range.start;
        let mut lines = Vec::new();
        for line in text.lines() {
            let slots = slots(line.strip_prefix(prefix)?, at + prefix.len());
            if slots.is_empty() {
                return None;
            }
            let end = at + line.len();
            lines.push(Row {
                line: at..end,
                slots,
            });
            at = end + 1;
        }
        let rules = &lines.get(1)?.slots;
        let is_rule = |slot: &Slot| {
            let rule = words[slot.words.clone()].trim_matches(':');
            !rule.is_empty() && rule.bytes().all(|b| b == b'-')
        };
        (lines[0].slots.len() == rules.len() && rules.iter().all(is_rule)).then(|| Self {
            range,
            prefix: prefix.into(),
            lines,
        })
    }

    pub fn rows(&self) -> usize {
        self.lines.len() - 1
    }

    pub fn columns(&self) -> usize {
        self.lines[0].slots.len()
    }

    pub fn rectangular(&self) -> bool {
        self.lines
            .iter()
            .all(|line| line.slots.len() == self.columns())
    }

    pub fn cell(&self, row: usize, column: usize) -> Cell {
        Cell {
            table: self.range.start,
            row,
            column,
        }
    }

    fn row(&self, row: usize) -> Option<&Row> {
        self.lines.get(row.checked_add(usize::from(row > 0))?)
    }

    pub fn words(&self, cell: Cell) -> Option<Range<usize>> {
        let row = self
            .row(cell.row)
            .filter(|_| cell.table == self.range.start)?;
        Some(row.slots.get(cell.column)?.words.clone())
    }

    pub(super) fn at(&self, at: usize) -> Option<Cell> {
        self.slot_at(at).map(|(cell, _)| cell)
    }

    /// The words of the one cell that has both places.
    pub(super) fn holding(&self, one: usize, other: usize) -> Option<Range<usize>> {
        let words = self.words(self.at(one)?)?;
        let has = |at| words.start <= at && at <= words.end;
        (has(one) && has(other)).then_some(words)
    }

    pub(super) fn seat(&self, block: Seat, selection: Selection) -> Option<Seat> {
        let range = selection.range();
        let (cell, slot) = self.slot_at(range.start)?;
        (block.range() == self.range && self.at(range.end) == Some(cell)).then(|| Seat {
            cell: Some(cell),
            start: NoteByte(slot.words.start.min(range.start)),
            end: NoteByte(slot.words.end.max(range.end)),
        })
    }

    fn slot_at(&self, at: usize) -> Option<(Cell, &Slot)> {
        let line = self.lines.partition_point(|row| row.line.end < at);
        let row = self.lines.get(line).filter(|_| line != 1)?;
        let column = row.slots.partition_point(|slot| slot.padded.end < at);
        let slot = row
            .slots
            .get(column)
            .filter(|slot| slot.padded.start <= at)?;
        Some((self.cell(line.saturating_sub(1), column), slot))
    }

    pub(super) fn keep_matches(
        &self,
        source: &str,
        ranges: &[Range<usize>],
        with: &str,
        safe: &mut Vec<Range<usize>>,
    ) {
        let start = safe.len();
        let row_at = |range: &Range<usize>| Some(self.at(range.start)?.row);
        for group in ranges.chunk_by(|a, b| row_at(a) == row_at(b)) {
            if let Some(row) = row_at(&group[0]).and_then(|row| self.row(row)) {
                let next = replaced_text(source, row.line.clone(), group, with);
                let cells = next
                    .strip_prefix(&self.prefix)
                    .map(|next| slots(next, 0).len());
                if !next.contains('\n') && cells == Some(row.slots.len()) {
                    safe.extend_from_slice(group);
                }
            }
        }
        // Without a first bar the new word could make a row a quote, a list or a heading.
        let text = replaced_text(source, self.range.clone(), &safe[start..], with);
        let rows = parse(&text)
            .filter(|(event, _)| matches!(event, Event::Start(Tag::TableHead | Tag::TableRow)));
        if rows.count() != self.rows() {
            safe.truncate(start);
        }
    }

    /// The table with a blank column before `column`, or without that column.
    fn with_column(&self, words: &str, column: usize, insert: bool) -> String {
        let row = |(line, row): (usize, &Row)| {
            let cells = row.slots.iter().map(|slot| slot.padded.clone());
            let mut cells: Vec<_> = cells.map(|cell| words[cell].to_owned()).collect();
            if !insert {
                cells.remove(column);
            } else {
                cells.insert(column, if line == 1 { " --- " } else { "  " }.to_owned());
            }
            for cell in cells.iter_mut().filter(|cell| cell.ends_with('\\')) {
                cell.push(' ');
            }
            format!("{}|{}|", self.prefix, cells.join("|"))
        };
        let rows: Vec<_> = self.lines.iter().enumerate().map(row).collect();
        rows.join("\n")
    }
}

fn empty_row(columns: usize) -> String {
    format!("|{}", "  |".repeat(columns))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    rows: usize,
    columns: usize,
}

impl Size {
    pub const DEFAULT: Self = Self {
        rows: 3,
        columns: 3,
    };

    pub fn checked(rows: usize, columns: usize) -> Option<Self> {
        (1..=10_000)
            .contains(&rows.checked_mul(columns)?)
            .then_some(Self { rows, columns })
    }

    pub fn rows(self) -> usize {
        self.rows
    }

    pub fn columns(self) -> usize {
        self.columns
    }
}

impl NoteModel {
    pub fn table_at(&self, at: usize) -> Option<Table> {
        let segment = self.owner(at);
        (segment.kind == BlockKind::Table)
            .then(|| Table::read(&self.source, segment.text.clone()))?
    }

    /// The table at `at`, when a press opens a cell of it. One that is open as Markdown stays so.
    pub(super) fn cells_at(&self, at: usize) -> Option<Table> {
        self.table_at(at).filter(|table| {
            !self.source_view && self.seat().is_none_or(|seat| seat.range() != table.range)
        })
    }

    pub fn active_table(&self) -> Option<Range<usize>> {
        Some(self.owner(self.active_cell()?.table).text.clone())
    }

    pub fn active_cell(&self) -> Option<Cell> {
        self.seat()?.cell
    }

    pub fn open_cell(&mut self, cell: Cell, at: usize) -> bool {
        self.table_at(cell.table)
            .is_some_and(|table| self.open_in(&table, cell, at))
    }

    fn open_in(&mut self, table: &Table, cell: Cell, at: usize) -> bool {
        let Some(words) = table.words(cell) else {
            return false;
        };
        let caret = self.caret(at.clamp(words.start, words.end));
        self.moved();
        self.go_in(caret, Some(table));
        self.active_cell() == Some(cell)
    }

    pub fn jump_to(&mut self, at: usize) {
        let caret = self.caret(at);
        let at = caret.head.0;
        let opened = self.cells_at(at).is_some_and(|table| {
            let cell = if at == table.range.start {
                Some(table.cell(0, 0))
            } else {
                table.at(at).filter(|cell| cell.column < table.columns())
            };
            cell.is_some_and(|cell| self.open_in(&table, cell, at))
        });
        if !opened {
            self.set_selection(caret);
        }
    }

    pub fn move_to_edge(&mut self, toward: Toward) {
        let window = self.window();
        let edge = match toward {
            Toward::Start => window.start.0,
            Toward::End => window.end.0,
        };
        let first = toward == Toward::Start && !self.source_view;
        let table = self
            .table_at(edge)
            .filter(|table| first && table.rectangular());
        if table.is_some_and(|table| self.open_in(&table, table.cell(0, 0), edge)) {
            return;
        }
        match self.line_under_table().filter(|_| toward == Toward::End) {
            Some(line) => self.open_line(line),
            None => self.set_selection(self.caret(edge)),
        }
    }

    /// The last cell of a table, for a place past its final pipe.
    pub(in crate::note_editor) fn open_last_cell(&mut self, past: usize) -> bool {
        let table = self.cells_at(past);
        let table = table.filter(|table| table.rectangular() && table.range.end <= past);
        table.is_some_and(|table| {
            let last = table.cell(table.rows() - 1, table.columns() - 1);
            self.open_in(&table, last, past)
        })
    }

    pub fn table_source(&mut self) {
        if let Some(selection) = self.selection() {
            self.go_in(selection, None);
        }
    }

    /// `false`: Tab or Enter has no cell to go to.
    pub fn move_cell(&mut self, how: Move) -> bool {
        let Some((cell, view)) = self.active_cell().zip(self.view()) else {
            return false;
        };
        let Some(table) = self.table_at(cell.table) else {
            return false;
        };
        let columns = table.columns();
        let chars = view.text[..view.selection.head.0].chars().count();
        // A row can have fewer cells than the header.
        let has = |cell: &Cell| table.words(*cell).is_some();
        let on_row = |row| {
            let mut cells = (0..=cell.column).rev().map(|at| table.cell(row, at));
            cells.find(has)
        };
        let next = match how {
            Move::Tab(back) => {
                let at = |at| table.cell(at / columns, at % columns);
                let now = cell.row * columns + cell.column;
                match back {
                    true => (0..now).rev().map(at).find(has),
                    false => (now + 1..table.rows() * columns).map(at).find(has),
                }
            }
            Move::Vertical(Toward::Start) => cell.row.checked_sub(1).and_then(on_row),
            Move::Vertical(Toward::End) | Move::Enter => on_row(cell.row + 1),
        };
        let tab = matches!(how, Move::Tab(_));
        if let Some((next, words)) = next.and_then(|next| Some((next, table.words(next)?))) {
            let mut places = self.source[words.clone()].char_indices();
            let place = places.nth(if tab { 0 } else { chars });
            let at = place.map_or(words.end, |(at, _)| words.start + at);
            return self.open_in(&table, next, at);
        }
        let Move::Vertical(toward) = how else {
            return false;
        };
        if let Some(line) = self.line_beyond(toward) {
            self.open_line(line);
            return true;
        }
        let beyond = match toward {
            Toward::Start => table.range.start.checked_sub(1),
            Toward::End => Some(table.range.end + 1),
        };
        if let Some(at) = beyond.filter(|&at| self.window().holds(at)) {
            self.set_selection(self.caret(at));
        }
        true
    }

    /// Tab or Enter in the last row, with no cell to go to. The table gets a row. Enter in an empty
    /// row ends the table, as in an empty item of a list: a line for a paragraph takes its place.
    pub fn end_row(&mut self, how: Move) -> Option<Edit> {
        let cell = self.active_cell()?;
        let table = self.table_at(cell.table)?;
        let Row { line, slots } = table.row(cell.row)?;
        let empty = cell.row > 0 && slots.iter().all(|slot| slot.words.is_empty());
        if how == Move::Enter && empty {
            let (lines, text, after) =
                markdown_keys::plain_lines(&self.source, line.clone(), &table.prefix, "");
            let after = Selection::of(after, false);
            return Some(self.write(Edit::alone(lines, text, self.selection()?, after)));
        }
        let column = if how == Move::Enter { cell.column } else { 0 };
        self.add_row(&table, cell.row + 1, column)
    }

    fn add_row(&mut self, table: &Table, row: usize, column: usize) -> Option<Edit> {
        let line = format!("\n{}{}", table.prefix, empty_row(table.columns()));
        let mut text = self.source[table.range.clone()].to_owned();
        text.insert_str(table.lines[row].line.end - table.range.start, &line);
        self.resize_table(table, text, row, column)
    }

    pub fn create_table(&mut self, range: Range<usize>, size: Size) -> Option<Edit> {
        let row = empty_row(size.columns);
        let rule = " --- |".repeat(size.columns);
        let rows = format!("\n{row}").repeat(size.rows - 1);
        let (range, text, at) = self.in_place(range, &format!("{row}\n|{rule}{rows}"))?;
        Some(self.table_edit(range, text, at + 2))
    }

    /// The Markdown of a block in place of the command that made it, with the caret at its end.
    pub fn create_block(&mut self, range: Range<usize>, markdown: &str) -> Option<Edit> {
        let (range, text, at) = self.in_place(range, markdown)?;
        let after = Selection::caret(at + markdown.len());
        Some(self.write(Edit::alone(range, text, self.selection()?, after)))
    }

    /// A block in place of a `/` command that is alone on its line, and where it starts.
    fn in_place(&self, range: Range<usize>, text: &str) -> Option<(Range<usize>, String, usize)> {
        self.source.get(range.clone())?.strip_prefix('/')?;
        let line = line_start(&self.source, range.start)..line_end(&self.source, range.end);
        let (range, text, at) = markdown_keys::plain_lines(&self.source, range, "", text);
        (line == range).then_some((range, text, at.start))
    }

    pub fn insert_cell(&mut self, cell: Cell, how: Insert) -> Option<Edit> {
        let table = self.table_at(cell.table)?;
        table.words(cell)?;
        if how.blocked(cell, table.rectangular()).is_some() {
            return None;
        }
        match how {
            Insert::Above | Insert::Below => {
                let row = cell.row + usize::from(how == Insert::Below);
                self.add_row(&table, row, 0)
            }
            Insert::Left | Insert::Right => {
                let column = cell.column + usize::from(how == Insert::Right);
                let text = table.with_column(&self.source, column, true);
                self.resize_table(&table, text, 0, column)
            }
        }
    }

    pub fn delete_cell(&mut self, cell: Cell, how: Delete) -> Option<Edit> {
        let table = self.table_at(cell.table)?;
        table.words(cell)?;
        match how {
            Delete::Row if cell.row > 0 => {
                let row = table.lines[cell.row].line.end..table.row(cell.row)?.line.end;
                let mut text = self.source[table.range.clone()].to_owned();
                text.replace_range(
                    row.start - table.range.start..row.end - table.range.start,
                    "",
                );
                self.resize_table(&table, text, cell.row.min(table.rows() - 2), 0)
            }
            Delete::Column if table.columns() > 1 && table.rectangular() => {
                let text = table.with_column(&self.source, cell.column, false);
                let column = cell.column.min(table.columns() - 2);
                self.resize_table(&table, text, cell.row, column)
            }
            _ => None,
        }
    }

    fn resize_table(
        &mut self,
        table: &Table,
        text: String,
        row: usize,
        column: usize,
    ) -> Option<Edit> {
        let next = Table::read(&text, 0..text.len())?;
        let at = next.words(next.cell(row, column))?.start;
        Some(self.table_edit(table.range.clone(), text, table.range.start + at))
    }

    fn table_edit(&mut self, range: Range<usize>, text: String, at: usize) -> Edit {
        let before = self.selection();
        let before = before.unwrap_or_else(|| self.caret(range.start));
        self.replace_bytes(range.clone(), &text);
        self.moved();
        self.go_in(self.caret(at), None);
        self.resume_cell();
        Edit {
            cell: true,
            ..Edit::exact(range, text, before, Selection::caret(at))
        }
    }

    /// A press selects words where they are drawn: in their cell, or in a table that is open as
    /// Markdown. An act that needs the words as formatted opens the cell (`resume_cell`).
    pub fn select_in_cell(&mut self, selection: Selection) {
        let cell = self.cells_at(selection.head.0).is_some();
        self.set_selection(selection);
        if cell {
            self.resume_cell();
        }
    }

    pub fn resume_cell(&mut self) {
        if let Some(selection) = self.selection()
            && let Some(table) = self.table_at(selection.head.0)
        {
            self.go_in(selection, Some(&table));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::note_editor::{Taken, ViewSelection};

    fn type_in(note: &mut NoteModel, words: &str, caret: usize) -> Edit {
        let taken = note.take_display(words, ViewSelection::of(caret..caret, false), None);
        note.settle();
        let Taken::Edited(edit) = taken else {
            panic!("an edit of the cell")
        };
        edit
    }

    #[test]
    fn a_drag_in_a_cell_opens_it_and_keeps_a_table_open_as_markdown() {
        let words = "Ash\n\n| Post | Signal |\n| --- | --- |\n| North gate | Bell |";
        let at = words.find("gate").unwrap();
        let hold = |note: &mut NoteModel| {
            note.hold(NoteByte(at), NoteByte(at + 4));
            note.end_hold(None);
            assert_eq!(note.selection().unwrap().range(), at..at + 4);
        };
        let mut note = NoteModel::new(words);
        hold(&mut note);
        assert_eq!(
            note.active_cell().map(|cell| (cell.row, cell.column)),
            Some((1, 0))
        );
        note.table_source();
        hold(&mut note);
        assert_eq!(note.active_cell(), None);
        // The menu of a right click goes there too.
        note.select_in_cell(note.caret(at));
        assert_eq!(note.active_cell(), None);
        note.jump_to(0);
        note.select_in_cell(note.caret(at));
        assert!(note.active_cell().is_some());
    }

    #[test]
    fn a_cell_edit_changes_only_its_cell_and_steps_back() {
        let original = "Before\n\n| Watch   | Post |\n| :---    | --- |\n| Second  | AB |\n\nAfter";
        let mut note = NoteModel::new(original);
        let table = note.table_at(8).unwrap();
        let post = table.cell(1, 1);
        assert!(note.open_cell(post, original.find("AB").unwrap() + 1));
        assert!(!note.widen_by_mark() && !note.widen(Toward::Start) && !note.widen(Toward::End));
        let mut draft = splat_content_ui::note_draft::NoteBody::new(original);
        let old = draft.revision();
        draft.edit(old, type_in(&mut note, "A|B", 2));
        let piped = original.replace("AB", r"A\|B");
        assert_eq!((note.source(), draft.as_str()), (&*piped, &*piped));
        assert_eq!(note.view().unwrap().selection.range(), 3..3);
        let insert = note.insert_cell(post, Insert::Right).unwrap();
        assert_eq!(
            note.source(),
            "Before\n\n| Watch   | Post |  |\n| :---    | --- | --- |\n| Second  | A\\|B |  |\n\nAfter"
        );
        assert_eq!(note.active_cell(), Some(table.cell(0, 2)));
        assert!(!draft.edit(old, insert.clone()).made, "made on older words");
        draft.edit(draft.revision(), insert);
        assert_eq!(draft.as_str(), note.source());
        assert!(draft.step(true) && draft.as_str() == piped);
        for (go, cell) in [
            (Move::Enter, table.cell(1, 2)),
            (Move::Tab(true), post),
            (Move::Vertical(Toward::Start), table.cell(0, 1)),
            (Move::Tab(false), table.cell(0, 2)),
        ] {
            assert!(note.move_cell(go));
            assert_eq!(note.active_cell(), Some(cell), "{go:?}");
        }
    }

    #[test]
    fn a_row_or_column_edit_keeps_the_other_cells() {
        for prefix in ["", "> "] {
            let quoted = |lines: &str| lines.replace('/', &format!("\n{prefix}"));
            let source = quoted("/A|B/:---|---:/a|b/c|d");
            let table = |note: &NoteModel| note.table_at(1).unwrap();
            let mut note = NoteModel::new(source.clone());
            let t = table(&note);
            assert!(note.delete_cell(t.cell(0, 0), Delete::Row).is_none());
            note.delete_cell(t.cell(1, 0), Delete::Row).unwrap();
            note.delete_cell(t.cell(1, 0), Delete::Column).unwrap();
            assert_eq!(note.source(), quoted("/|B|/|---:|/|d|"));
            assert!(note.delete_cell(t.cell(0, 0), Delete::Column).is_none());
            let mut note = NoteModel::new(source);
            assert!(note.insert_cell(t.cell(0, 0), Insert::Above).is_none());
            note.insert_cell(t.cell(1, 1), Insert::Above).unwrap();
            note.insert_cell(t.cell(0, 0), Insert::Left).unwrap();
            note.insert_cell(t.cell(0, 2), Insert::Right).unwrap();
            assert_eq!(
                note.source(),
                quoted(
                    "/|  |A|B|  |/| --- |:---|---:| --- |/|  |  |  |  |/|  |a|b|  |/|  |c|d|  |"
                )
            );
        }
        for (source, column, edit, expected) in [
            ("|A|B|", 0, "A\\", "|A\\ |B|"),
            ("|A\\|x|B|", 0, "A\\x", "|Ax|B|"),
            ("A | B", 0, "", "| | B"),
            ("A | B", 1, "", "A | |"),
        ] {
            let mut note = NoteModel::new(format!("{source}\n|---|---|\n|a|b|"));
            let t = note.table_at(0).unwrap();
            assert!(note.open_cell(t.cell(0, column), 0));
            type_in(&mut note, edit, edit.len());
            assert_eq!(note.source().lines().next().unwrap(), expected);
            assert_eq!(note.active_cell(), Some(t.cell(0, column)));
        }
        let mut uneven = NoteModel::new("|a|b|\n|---|---|\n|one|two|three|");
        let t = uneven.table_at(0).unwrap();
        assert!(uneven.delete_cell(t.cell(0, 0), Delete::Column).is_none());
        assert!(uneven.insert_cell(t.cell(0, 0), Insert::Left).is_none());
        assert!(uneven.insert_cell(t.cell(0, 0), Insert::Below).is_some());
        assert!(uneven.source().ends_with("|one|two|three|"));
    }

    #[test]
    fn a_new_table_stands_between_the_words() {
        for (rows, columns) in [(0, 1), (1, 10_001), (usize::MAX, 2)] {
            assert!(Size::checked(rows, columns).is_none());
        }
        for (rows, columns) in [(1, 1), (4, 3)] {
            let mut note = NoteModel::new("Before\n/table\nAfter");
            let size = Size::checked(rows, columns).unwrap();
            note.create_table(7..13, size).unwrap();
            let words = note.source();
            assert!(words.starts_with("Before\n\n|") && words.ends_with("|\n\nAfter"));
            let t = note.table_at(8).unwrap();
            assert_eq!((t.rows(), t.columns()), (rows, columns));
            assert_eq!(note.active_cell(), Some(t.cell(0, 0)));
        }
    }
}
