//! Editable pipe tables. A cell is a range in the note, never a second copy of its words.
use super::{
    BlockKind, Edit, Exact, Mode, ModeMove, NoteByte, NoteModel, Replacement, Seat, Selection,
    Toward, ViewSelection, owner,
};
use std::{borrow::Cow, ops::Range};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Cell {
    pub table: usize,
    pub row: usize,
    pub column: usize,
}

impl Cell {
    /// Keep cleared edge cells explicit and a trailing backslash clear of the next pipe.
    pub(super) fn padding(
        self,
        source: &str,
        range: Range<usize>,
        text: &str,
    ) -> (&'static str, &'static str) {
        let blank = text.trim_matches([' ', '\t']).is_empty();
        let left = &source[..range.start];
        let right = &source[range.end..];
        let lead =
            if blank && self.column == 0 && !left.trim_end_matches([' ', '\t']).ends_with('|') {
                "|"
            } else {
                ""
            };
        let trail = if blank && !right.trim_start_matches([' ', '\t']).starts_with('|') {
            "|"
        } else if text.ends_with('\\') && right.starts_with('|') {
            " "
        } else {
            ""
        };
        (lead, trail)
    }
}

/// A pipe and its escape are one unit. Keep both ends of the selection with the text.
pub(super) fn cell_text<'a>(
    old: &str,
    mut text: Cow<'a, str>,
    selection: &mut ViewSelection,
    replaced: Option<&Range<usize>>,
) -> Cow<'a, str> {
    let mut shift = |at, delta| {
        for offset in [&mut selection.anchor, &mut selection.head] {
            if offset.0 > at {
                offset.0 = offset.0.saturating_add_signed(delta);
            }
        }
    };
    // Backspace or Delete over either half of an escaped pipe removes the pair.
    if let Some(range) = replaced
        && range.len() == 1
        && old.len() == text.len() + 1
        && let Some(left) = old.get(..range.start)
        && text.starts_with(left)
        && old.get(range.end..) == Some(&text[left.len()..])
        && let Some(other) = [range.start, range.start.saturating_sub(1)]
            .into_iter()
            .find(|&at| old.as_bytes()[at..].starts_with(b"\\|"))
    {
        text.to_mut().remove(other);
        shift(other, -1);
    }
    escape_pipes(text, shift)
}

/// A pasted link and ordinary cell input must both stay in one column.
pub(super) fn escape_pipes(
    text: Cow<'_, str>,
    mut shift: impl FnMut(usize, isize),
) -> Cow<'_, str> {
    if !text.contains('|') {
        return text;
    }
    let mut escaped = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch == '|' && !escaped.ends_with('\\') {
            shift(escaped.len(), 1);
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    Cow::Owned(escaped)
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
            Self::Left | Self::Right if !rectangular => Some("Edit uneven rows as source."),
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
struct Slot {
    padded: Range<usize>,
    words: Range<usize>,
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

fn separators(line: &str) -> impl Iterator<Item = usize> {
    line.match_indices('|')
        .map(|(at, _)| at)
        .filter(move |&at| !line[..at].ends_with('\\'))
}

/// Source slots including padding. Like the Markdown parser, skip one optional outer
/// pipe and treat a pipe immediately after a backslash as part of the cell.
fn slots(row: &str, start: usize) -> Vec<Slot> {
    let line = row.trim_end_matches(['\n', '\r']);
    let bytes = line.as_bytes();
    let lead = line.len() - line.trim_start_matches([' ', '\t']).len();
    let mut from = lead + usize::from(bytes.get(lead) == Some(&b'|'));
    let slot = |from: usize, to: usize| {
        let padded = start + from..start + to;
        let raw = &line[from..to];
        let trimmed = raw.trim_matches([' ', '\t']);
        let lead = if trimmed.is_empty() {
            raw.len() / 2
        } else {
            raw.len() - raw.trim_start_matches([' ', '\t']).len()
        };
        let at = padded.start + lead;
        Slot {
            padded,
            words: at..at + trimmed.len(),
        }
    };
    let mut slots = Vec::new();
    for bar in separators(line).skip_while(move |&at| at < from) {
        slots.push(slot(from, bar));
        from = bar + 1;
    }
    if !line[from..].trim_matches([' ', '\t']).is_empty() {
        slots.push(slot(from, line.len()));
    }
    slots
}

pub(super) fn excess(row: &str, start: usize, head: usize) -> Vec<Range<usize>> {
    slots(row, start)
        .into_iter()
        .skip(head)
        .map(|slot| slot.words)
        .collect()
}

impl Table {
    /// Called for a parsed table segment. Only explicit cells have a place to edit.
    pub fn read(words: &str, range: Range<usize>) -> Option<Self> {
        let text = words.get(range.clone())?;
        let first = text.lines().next()?;
        let prefix = &first[..first.len() - first.trim_start_matches([' ', '\t', '>']).len()];
        let mut at = range.start;
        let mut lines = Vec::new();
        for line in text.lines() {
            let raw = line.strip_prefix(prefix)?;
            let slots = slots(raw, at + prefix.len());
            if slots.is_empty() {
                return None;
            }
            lines.push(Row {
                line: at..at + line.len(),
                slots,
            });
            at += line.len() + 1;
        }
        let n = lines.get(1)?.slots.len();
        if n == 0
            || lines[0].slots.len() != n
            || lines[1].slots.iter().any(|slot| {
                let rule = words[slot.padded.clone()].trim().trim_matches(':');
                rule.is_empty() || !rule.bytes().all(|b| b == b'-')
            })
        {
            return None;
        }
        Some(Self {
            range,
            lines,
            prefix: prefix.into(),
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
        if cell.table != self.range.start {
            return None;
        }
        Some(self.row(cell.row)?.slots.get(cell.column)?.words.clone())
    }
    pub(super) fn at(&self, at: usize) -> Option<Cell> {
        self.slot_at(at).map(|(cell, _)| cell)
    }
    fn slot_at(&self, at: usize) -> Option<(Cell, &Slot)> {
        let line = self.lines.partition_point(|row| row.line.end < at);
        if line == 1 {
            return None;
        }
        let row = self.lines.get(line)?;
        let column = row.slots.partition_point(|slot| slot.padded.end < at);
        let slot = row.slots.get(column)?;
        (slot.padded.start <= at).then(|| (self.cell(line.saturating_sub(1), column), slot))
    }

    /// Replace is an exact substitution. Skip a cell if it would need an
    /// escape or extra padding to keep its boundaries. Check its hits together
    /// because several deletions can empty one cell.
    pub(super) fn keep_matches(
        &self,
        source: &str,
        ranges: &[Range<usize>],
        with: &str,
        safe: &mut Vec<Range<usize>>,
    ) {
        if with.contains('\n') {
            return;
        }
        let start = safe.len();
        let mut check_rows = false;
        for group in ranges.chunk_by(|a, b| self.at(a.start) == self.at(b.start)) {
            let Some((cell, slot)) = self.slot_at(group[0].start) else {
                continue;
            };
            let words = &slot.words;
            if group[0].start < words.start || group[group.len() - 1].end > words.end {
                continue;
            }
            let next = super::replaced_text(source, words.clone(), group, with);
            if separators(&next).next().is_none()
                && cell.padding(source, words.clone(), &next) == ("", "")
            {
                check_rows |= cell.column == 0
                    && !source[..words.start]
                        .trim_end_matches([' ', '\t'])
                        .ends_with('|');
                safe.extend_from_slice(group);
            }
        }
        // Without a leading pipe the first word could turn a row into a quote,
        // list or heading. Check the resulting table once, never per match.
        if check_rows {
            use pulldown_cmark::{Event, Tag};
            let text = super::replaced_text(source, self.range.clone(), &safe[start..], with);
            let rows = super::parse(&text)
                .filter(|(event, _)| matches!(event, Event::Start(Tag::TableHead | Tag::TableRow)))
                .count();
            if rows != self.rows() {
                safe.truncate(start);
            }
        }
    }

    fn delete(&self, words: &str, cell: Cell, how: Delete) -> Option<(String, usize, usize)> {
        self.words(cell)?;
        let mut text = String::new();
        match how {
            Delete::Row if cell.row > 0 => {
                let previous = self.lines[cell.row].line.end;
                let removed = self.row(cell.row)?.line.end;
                text.push_str(&words[self.range.start..previous]);
                text.push_str(&words[removed..self.range.end]);
                Some((text, cell.row.min(self.rows() - 2), 0))
            }
            Delete::Column if self.columns() > 1 && self.rectangular() => {
                for row in &self.lines {
                    let left = row.slots.first()?.padded.start;
                    let right = row.slots.last()?.padded.end;
                    let cut = &row.slots[cell.column].padded;
                    // Keep the neighbouring cells' padding and alignment marks. Add
                    // an outer bar on an exposed edge, so an empty cell, list mark
                    // or single remaining column still parses as a table.
                    text.push_str(&words[row.line.start..left]);
                    if cell.column == 0 {
                        if !text.ends_with('|') {
                            text.push('|');
                        }
                        text.push_str(&words[cut.end + 1..right]);
                    } else {
                        text.push_str(&words[left..cut.start - 1]);
                        text.push_str(&words[cut.end..right]);
                    }
                    if cell.column + 1 == self.columns()
                        && !words[right..row.line.end].starts_with('|')
                    {
                        text.push('|');
                    }
                    text.push_str(&words[right..row.line.end]);
                    if row.line.end < self.range.end {
                        text.push('\n');
                    }
                }
                Some((text, cell.row, cell.column.min(self.columns() - 2)))
            }
            _ => None,
        }
    }

    fn insert(&self, words: &str, cell: Cell, how: Insert) -> Option<(String, usize, usize)> {
        self.words(cell)?;
        if how.blocked(cell, self.rectangular()).is_some() {
            return None;
        }
        let mut text = String::new();
        match how {
            Insert::Above | Insert::Below => {
                let row = cell.row + usize::from(how == Insert::Below);
                let at = self.lines[row].line.end;
                text.push_str(&words[self.range.start..at]);
                text.push('\n');
                text.push_str(&self.prefix);
                text.push_str(&empty_row(self.columns()));
                text.push_str(&words[at..self.range.end]);
                Some((text, row, 0))
            }
            Insert::Left | Insert::Right => {
                let column = cell.column + usize::from(how == Insert::Right);
                let mut from = self.range.start;
                for (i, row) in self.lines.iter().enumerate() {
                    let blank = if i == 1 { " --- " } else { "  " };
                    if let Some(next) = row.slots.get(column) {
                        text.push_str(&words[from..next.padded.start]);
                        if column == 0 && !text.ends_with('|') {
                            text.push('|')
                        }
                        text.push_str(blank);
                        text.push('|');
                        from = next.padded.start;
                    } else {
                        let end = row.slots.last()?.padded.end;
                        text.push_str(&words[from..end]);
                        if text.ends_with('\\') {
                            text.push(' ')
                        }
                        text.push('|');
                        text.push_str(blank);
                        if !words[end..row.line.end].starts_with('|') {
                            text.push('|')
                        }
                        from = end;
                    }
                }
                text.push_str(&words[from..self.range.end]);
                Some((text, 0, column))
            }
        }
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
        // Bound the work a short command can request before building any rows.
        (rows > 0 && columns > 0 && rows.checked_mul(columns)? <= 10_000)
            .then_some(Self { rows, columns })
    }

    pub fn rows(self) -> usize {
        self.rows
    }

    pub fn columns(self) -> usize {
        self.columns
    }

    fn markdown(self) -> String {
        let row = empty_row(self.columns);
        format!(
            "{row}\n|{}{}",
            " --- |".repeat(self.columns),
            format!("\n{row}").repeat(self.rows - 1)
        )
    }
}

impl NoteModel {
    pub fn table_at(&self, at: usize) -> Option<Table> {
        let segment = &self.segments[owner(&self.segments, at)];
        (segment.kind == BlockKind::Table)
            .then(|| Table::read(&self.source, segment.text.clone()))?
    }

    pub fn active_table(&self) -> Option<Range<usize>> {
        let cell = self.active_cell()?;
        Some(
            self.segments[owner(&self.segments, cell.table)]
                .text
                .clone(),
        )
    }

    pub fn active_cell(&self) -> Option<Cell> {
        self.seat()?.cell
    }

    pub fn open_cell(&mut self, cell: Cell, at: usize) -> bool {
        let Some(table) = self.table_at(cell.table) else {
            return false;
        };
        let Some(range) = table.words(cell) else {
            return false;
        };
        self.open_in(&table, at.clamp(range.start, range.end));
        self.active_cell() == Some(cell)
    }

    fn open_in(&mut self, table: &Table, at: usize) {
        self.since = super::Since::Move;
        self.go_in(ModeMove::Open(self.caret(at)), Some(table));
    }

    /// Jump to existing words. A section can point at the leading pipe,
    /// while a search points inside the matching cell. Keep a table the
    /// DM is already editing as source in that view.
    pub fn jump_to(&mut self, at: usize) {
        let caret = self.caret(at);
        let at = caret.head.0;
        if !self.is_source()
            && let Some(table) = self.table_at(at)
            && self.seat().is_none_or(|seat| seat.range() != table.range)
        {
            let cell = if at == table.range.start {
                Some(table.cell(0, 0))
            } else {
                table.at(at).filter(|cell| cell.column < table.columns())
            };
            if let Some(words) = cell.and_then(|cell| table.words(cell)) {
                self.open_in(&table, at.clamp(words.start, words.end));
                return;
            }
        }
        self.set_selection(caret);
    }

    /// Ctrl+Home and Ctrl+End go to the first or last editable word. The
    /// outer pipes of a formatted table are outside every cell.
    pub fn move_to_edge(&mut self, toward: Toward) {
        let edge = match toward {
            Toward::Start => self.window().start.0,
            Toward::End => self.window().end.0,
        };
        if !self.is_source()
            && let Some(table) = self.table_at(edge)
            && table.rectangular()
        {
            let cell = match toward {
                Toward::Start => table.cell(0, 0),
                Toward::End => table.cell(table.rows() - 1, table.columns() - 1),
            };
            if let Some(words) = table.words(cell) {
                self.open_in(&table, edge.clamp(words.start, words.end));
                return;
            }
        }
        self.set_selection(self.caret(edge));
    }

    pub fn table_source(&mut self) {
        self.go_in(ModeMove::Settle, None);
    }

    /// Keep a cell open only while the selection fits in that cell of this table.
    pub(super) fn fit_cell(&mut self, table: &Table) {
        let Mode::Open { selection, seat } = self.mode else {
            return;
        };
        let range = selection.range();
        let Some((next, slot)) = table
            .slot_at(range.start)
            .filter(|&(cell, _)| table.at(range.end) == Some(cell))
        else {
            return;
        };
        if seat.range() != table.range {
            return;
        }
        let words = &slot.words;
        self.mode = Mode::Open {
            selection,
            seat: Seat {
                cell: Some(next),
                start: NoteByte(words.start.min(range.start)),
                end: NoteByte(words.end.max(range.end)),
            },
        };
    }

    pub fn move_cell(&mut self, how: Move) -> bool {
        let Some((cell, view)) = self.active_cell().zip(self.view()) else {
            return false;
        };
        let Some(table) = self.table_at(cell.table) else {
            return false;
        };
        let (row, col) = (cell.row, cell.column);
        let n = table.columns();
        let next = match how {
            Move::Tab(back) => {
                let Some(i) = (row * n + col).checked_add_signed(if back { -1 } else { 1 }) else {
                    return false;
                };
                table.cell(i / n, i % n)
            }
            Move::Vertical(toward)
                if (row == 0 && toward == Toward::Start)
                    || (row + 1 == table.rows() && toward == Toward::End) =>
            {
                let at = if toward == Toward::Start {
                    table.range.start.checked_sub(1)
                } else {
                    Some(table.range.end + 1)
                };
                if let Some(at) =
                    at.filter(|&at| self.window().start.0 <= at && at <= self.window().end.0)
                {
                    self.set_selection(self.caret(at));
                }
                return true;
            }
            Move::Vertical(Toward::Start) => table.cell(row - 1, col),
            Move::Vertical(Toward::End) | Move::Enter => table.cell(row + 1, col),
        };
        let Some(range) = table.words(next) else {
            return !matches!(how, Move::Tab(_));
        };
        let offset = if matches!(how, Move::Tab(_)) {
            0
        } else {
            let pos = view.text[..view.selection.head.0].chars().count();
            self.source[range.clone()]
                .char_indices()
                .nth(pos)
                .map_or(range.len(), |(i, _)| i)
        };
        self.open_in(&table, range.start + offset);
        true
    }

    pub fn create_table(&mut self, range: Range<usize>, size: Size) -> Option<Edit> {
        let table = size.markdown();
        self.source.get(range.clone())?.strip_prefix('/')?;
        let left = &self.source[..range.start];
        let right = &self.source[range.end..];
        if !(left.is_empty() || left.ends_with('\n'))
            || !(right.is_empty() || right.starts_with('\n'))
        {
            return None;
        }
        let lead = if !left.is_empty() && !left.ends_with("\n\n") {
            "\n"
        } else {
            ""
        };
        let trail = if right.len() > 1 && !right.starts_with("\n\n") {
            "\n"
        } else {
            ""
        };
        let start = range.start + lead.len();
        self.table_edit(range, format!("{lead}{table}{trail}"), start + 2)
    }

    pub fn insert_cell(&mut self, cell: Cell, how: Insert) -> Option<Edit> {
        let table = self.table_at(cell.table)?;
        let edit = table.insert(&self.source, cell, how)?;
        self.resize_table(&table, edit)
    }

    pub fn delete_cell(&mut self, cell: Cell, how: Delete) -> Option<Edit> {
        let table = self.table_at(cell.table)?;
        let edit = table.delete(&self.source, cell, how)?;
        self.resize_table(&table, edit)
    }

    fn resize_table(&mut self, table: &Table, (new, r, c): (String, usize, usize)) -> Option<Edit> {
        let next = Table::read(&new, 0..new.len())?;
        let at = next.words(next.cell(r, c))?.start;
        self.table_edit(table.range.clone(), new, table.range.start + at)
    }

    fn table_edit(&mut self, range: Range<usize>, text: String, at: usize) -> Option<Edit> {
        let before = self.selection().unwrap_or_else(|| self.caret(range.start));
        let after = Selection::of(at..at, false);
        let replacement = Replacement {
            range,
            text,
            before,
            after,
        };
        self.replace_bytes(replacement.range.clone(), &replacement.text);
        self.since = super::Since::Move;
        self.go_in(ModeMove::Open(self.clip(after)), None);
        self.resume_cell();
        Some(Edit::Exact(Exact::Table(replacement)))
    }

    pub fn resume_cell(&mut self) {
        if let Some(selection) = self.selection()
            && let Some(table) = self.table_at(selection.head.0)
        {
            self.go_in(ModeMove::Settle, Some(&table));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::note_editor::{Taken, history::Versions};

    #[test]
    fn cell_edits_preserve_padding_and_use_the_note_history() {
        let original = "Before\n\n| Watch   | Post | Signal |\n| :---    | --- | ---: |\n| Second  | AB | Two bells |\n\nAfter";
        let mut note = NoteModel::new(original);
        let table = note.table_at(8).unwrap();
        let post = table.cell(1, 1);
        assert!(note.open_cell(post, original.find("AB").unwrap() + 1));
        assert!(!note.widen_by_mark(), "Home must stay in the cell");
        assert!(
            !note.widen(Toward::Start),
            "keep the row before the cell out"
        );
        assert!(!note.widen(Toward::End), "keep the rest of the row out");
        assert_eq!(note.view().unwrap().text, "AB");
        let Taken::Edited(pipe) = note.take_view("A|B", ViewSelection::of(2..2, false), Some(1..1))
        else {
            panic!("cell replacement")
        };
        note.settle();
        assert_eq!(note.source(), original.replace("AB", r"A\|B"));
        assert_eq!(note.view().unwrap().selection.range(), 3..3);
        let mut draft = original.to_string();
        let mut history = Versions::default();
        let old = history.revision();
        history.edit(&mut draft, old, pipe);
        let mut erased = NoteModel::new(note.source());
        erased.open_cell(post, 0);
        erased.take_view("A\\B", ViewSelection::of(2..2, false), Some(2..3));
        assert_eq!(erased.source(), original);
        let saved = draft.clone();
        let insert = note.insert_cell(post, Insert::Right).unwrap();
        assert_eq!(
            note.source(),
            "Before\n\n| Watch   | Post |  | Signal |\n| :---    | --- | --- | ---: |\n| Second  | A\\|B |  | Two bells |\n\nAfter"
        );
        assert_eq!(note.active_cell(), Some(table.cell(0, 2)));
        assert!(!history.edit(&mut draft, old, insert.clone()).made);
        assert_eq!(draft, saved);
        history.edit(&mut draft, history.revision(), insert);
        assert_eq!(draft, note.source());
        history.undo(&mut draft).unwrap();
        assert_eq!(draft, saved);
        history.redo(&mut draft).unwrap();
        assert_eq!(draft, note.source());
        assert!(note.move_cell(Move::Enter));
        assert_eq!(note.active_cell(), Some(table.cell(1, 2)));
        assert!(note.move_cell(Move::Tab(true)));
        assert_eq!(note.view().unwrap().text, r"A\|B");
        assert!(note.move_cell(Move::Vertical(Toward::Start)));
        assert_eq!(note.view().unwrap().text, "Post");
        assert!(note.move_cell(Move::Tab(false)));
        assert_eq!(note.active_cell(), Some(table.cell(0, 2)));

        let mut bare =
            NoteModel::new("[Jack](jon.md) | Promise\n--- | ---\nOrr | Wait\n\n[ref]: keep.md");
        let first = bare.table_at(0).unwrap().cell(0, 0);
        assert!(bare.open_cell(first, 0));
        assert_eq!(
            bare.display().unwrap().text,
            "Jack",
            "format the first header without a leading pipe"
        );
        let grid = "| Name | Promise |\n| --- | --- |\n| Jack | Return |";
        let mut only = NoteModel::new(grid);
        only.open();
        assert_eq!(
            only.view().unwrap().text,
            "Name",
            "focus enters the first cell"
        );
        only.set_typing_caret(only.byte(grid.len()));
        assert_eq!(only.view().unwrap().text, "Return", "click below the table");
        only.table_source();
        only.set_typing_caret(only.byte(grid.len()));
        assert_eq!(
            only.view().unwrap().text,
            grid,
            "keep explicit source editing"
        );
        only.set_selection(only.select(0..grid.len(), false));
        only.move_to_edge(Toward::End);
        assert_eq!(
            only.view().unwrap().text,
            "Return",
            "leave Select all in a table-only note"
        );
        only.toggle_source();
        only.move_to_edge(Toward::Start);
        assert_eq!(
            only.view().unwrap().text,
            grid,
            "Source reaches the outer pipe"
        );
    }

    #[test]
    fn insert_keeps_optional_bars_and_the_header_rule() {
        for prefix in ["", "> "] {
            let source = ["A|B", ":---|---:", "a|b", "c|d"]
                .map(|line| format!("{prefix}{line}"))
                .join("\n");
            let mut smaller = NoteModel::new(source.clone());
            let t = smaller.table_at(0).unwrap();
            assert!(smaller.delete_cell(t.cell(0, 0), Delete::Row).is_none());
            smaller.delete_cell(t.cell(1, 0), Delete::Row).unwrap();
            smaller.delete_cell(t.cell(1, 0), Delete::Column).unwrap();
            assert_eq!(
                smaller.source(),
                format!("{prefix}|B\n{prefix}|---:\n{prefix}|d")
            );
            assert!(smaller.table_at(0).unwrap().rectangular());
            assert!(smaller.delete_cell(t.cell(0, 0), Delete::Column).is_none());
            let mut note = NoteModel::new(source);
            let t = note.table_at(0).unwrap();
            assert!(note.insert_cell(t.cell(0, 0), Insert::Above).is_none());
            note.insert_cell(t.cell(1, 1), Insert::Above).unwrap();
            assert_eq!(
                note.source().lines().nth(2).unwrap(),
                format!("{prefix}|  |  |")
            );
            note.insert_cell(t.cell(0, 0), Insert::Left).unwrap();
            note.insert_cell(t.cell(0, 2), Insert::Right).unwrap();
            assert_eq!(
                note.source().lines().nth(1).unwrap(),
                format!("{prefix}| --- |:---|---:| --- |")
            );
            assert!(note.table_at(0).unwrap().rectangular());
        }
        for (source, column, edit, expected) in [
            ("|A|B|", 0, "A\\", "|A\\ |B|"),
            ("A | B", 0, "", "| | B"),
            ("A | B", 1, "", "A | |"),
        ] {
            let mut note = NoteModel::new(format!("{source}\n|---|---|\n|a|b|"));
            let t = note.table_at(0).unwrap();
            assert!(note.open_cell(t.cell(0, column), 0));
            note.take_view(edit, ViewSelection::of(edit.len()..edit.len(), false), None);
            note.settle();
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
    fn sizes_count_the_header_and_keep_adjacent_prose() {
        assert!(Size::checked(0, 1).is_none());
        assert!(Size::checked(100, 100).is_some());
        assert!(Size::checked(1, 10_001).is_none());
        assert!(Size::checked(usize::MAX, 2).is_none());
        for (rows, columns) in [(1, 1), (1, 3), (3, 1), (4, 3)] {
            let mut note = NoteModel::new("Before\n/table\nAfter");
            note.create_table(7..13, Size::checked(rows, columns).unwrap())
                .unwrap();
            assert!(note.source().starts_with("Before\n\n|"));
            assert!(note.source().ends_with("|\n\nAfter"));
            let t = note.table_at(8).unwrap();
            assert_eq!((t.rows(), t.columns()), (rows, columns));
            assert_eq!(note.active_cell(), Some(t.cell(0, 0)));
            assert_eq!(note.view().unwrap().text, "");
        }
    }
}
