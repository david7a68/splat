//! Editable pipe tables. A cell is a range in the note, never a copy of its words.
use super::{
    BlockKind, Edit, Event, Mode, ModeMove, NoteByte, NoteModel, Seat, Selection, Since, Tag,
    Toward, parse, replaced_text,
};
use std::ops::Range;

const BLANKS: [char; 2] = [' ', '\t'];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Cell {
    pub table: usize,
    pub row: usize,
    pub column: usize,
}

impl Cell {
    /// What must go around the cell's new words: a bar keeps a blank cell at an edge without
    /// one, and a blank keeps a last backslash off the next bar.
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

    /// Keep an edit of the cell in the cell: the bars typed are escaped, and one half of an
    /// escaped bar goes with the other. Gives the cell's padding.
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

/// `text` with each bar escaped, to go after `left` in a cell. `escaped` gets the byte of each
/// backslash put in.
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
    /// To the next cell, or back to the one before.
    Tab(bool),
    Vertical(Toward),
    Enter,
}

/// A cell between its bars, and its words in it.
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
    /// The quote marks before each row.
    prefix: String,
}

fn separators(line: &str) -> impl Iterator<Item = usize> {
    line.match_indices('|')
        .map(|(at, _)| at)
        .filter(move |&at| !line[..at].ends_with('\\'))
}

/// The cells of a row that starts at byte `start`, as the parser cuts them: a first bar is
/// optional, and nothing after the last bar is a cell.
fn slots(row: &str, start: usize) -> Vec<Slot> {
    let line = row.trim_end_matches(['\n', '\r']);
    let lead = line.len() - line.trim_start_matches(BLANKS).len();
    let mut from = lead + usize::from(line[lead..].starts_with('|'));
    let mut ends: Vec<usize> = separators(line).filter(|&bar| bar >= from).collect();
    let last = ends.last().map_or(from, |bar| bar + 1);
    if !line[last..].trim_matches(BLANKS).is_empty() {
        ends.push(line.len());
    }
    let slot = |to: usize| {
        let raw = &line[from..to];
        let words = raw.trim_matches(BLANKS);
        let lead = if words.is_empty() {
            raw.len() / 2
        } else {
            raw.len() - raw.trim_start_matches(BLANKS).len()
        };
        let at = start + from + lead;
        let padded = start + from..start + to;
        from = to + 1;
        Slot {
            padded,
            words: at..at + words.len(),
        }
    };
    ends.into_iter().map(slot).collect()
}

/// The words of a row's cells past the table's `head` columns. The parser drops them and the
/// Reader draws them.
pub fn excess(row: &str, start: usize, head: usize) -> Vec<Range<usize>> {
    let extra = slots(row, start).into_iter().skip(head);
    extra.map(|slot| slot.words).collect()
}

impl Table {
    /// The table at `range`, which the parser found.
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

    /// Keep the matches in each cell whose replacement needs no escape and no padding.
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
            let next = replaced_text(source, words.clone(), group, with);
            if separators(&next).next().is_none()
                && cell.padding(source, words.clone(), &next) == ("", "")
            {
                let left = source[..words.start].trim_end_matches(BLANKS);
                check_rows |= cell.column == 0 && !left.ends_with('|');
                safe.extend_from_slice(group);
            }
        }
        // Without a first bar the new word could make a row a quote, a list or a heading.
        if check_rows {
            let text = replaced_text(source, self.range.clone(), &safe[start..], with);
            let rows = parse(&text)
                .filter(|(event, _)| matches!(event, Event::Start(Tag::TableHead | Tag::TableRow)));
            if rows.count() != self.rows() {
                safe.truncate(start);
            }
        }
    }

    /// The table with a column put in or taken out. The other cells keep their padding, and an
    /// edge that the edit touches gets a bar.
    fn with_column(&self, words: &str, column: usize, insert: bool) -> String {
        let mut text = String::new();
        for (i, row) in self.lines.iter().enumerate() {
            let mut cells: Vec<String> = row
                .slots
                .iter()
                .map(|slot| words[slot.padded.clone()].to_owned())
                .collect();
            let left = row.slots[0].padded.start;
            let right = row.slots[cells.len() - 1].padded.end;
            text.push_str(&words[row.line.start..left]);
            if column == 0 && !text.ends_with('|') {
                text.push('|');
            }
            let last = column + 1 >= cells.len() + usize::from(insert);
            if insert {
                if column > 0 && cells[column - 1].ends_with('\\') {
                    cells[column - 1].push(' ');
                }
                cells.insert(column, if i == 1 { " --- " } else { "  " }.to_owned());
            } else {
                cells.remove(column);
            }
            text.push_str(&cells.join("|"));
            if last && !words[right..row.line.end].starts_with('|') {
                text.push('|');
            }
            text.push_str(&words[right..row.line.end]);
            text.push('\n');
        }
        text.pop();
        text
    }
}

fn empty_row(columns: usize) -> String {
    format!("|{}", "  |".repeat(columns))
}

/// The size of a table that a command makes, with its header row.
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

    /// `None` for no cells and for more than 10,000.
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

    pub fn active_table(&self) -> Option<Range<usize>> {
        Some(self.owner(self.active_cell()?.table).text.clone())
    }

    pub fn active_cell(&self) -> Option<Cell> {
        self.seat()?.cell
    }

    /// Open a cell with the caret at the byte in it nearest to `at`.
    pub fn open_cell(&mut self, cell: Cell, at: usize) -> bool {
        self.table_at(cell.table)
            .is_some_and(|table| self.open_in(&table, cell, at))
    }

    fn open_in(&mut self, table: &Table, cell: Cell, at: usize) -> bool {
        let Some(words) = table.words(cell) else {
            return false;
        };
        let caret = self.caret(at.clamp(words.start, words.end));
        self.since = Since::Move;
        self.go_in(ModeMove::Open(caret), Some(table));
        self.active_cell() == Some(cell)
    }

    /// Put the caret at existing words: in their cell, unless the DM edits this table as source.
    pub fn jump_to(&mut self, at: usize) {
        let caret = self.caret(at);
        let at = caret.head.0;
        let table = self.table_at(at).filter(|table| {
            !self.source_view && self.seat().is_none_or(|seat| seat.range() != table.range)
        });
        let opened = table.is_some_and(|table| {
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

    /// Go to the first or the last words of the window.
    pub fn move_to_edge(&mut self, toward: Toward) {
        let window = self.window();
        let edge = match toward {
            Toward::Start => window.start.0,
            Toward::End => window.end.0,
        };
        let table = self
            .table_at(edge)
            .filter(|table| !self.source_view && table.rectangular());
        let opened = table.is_some_and(|table| {
            let cell = match toward {
                Toward::Start => table.cell(0, 0),
                Toward::End => table.cell(table.rows() - 1, table.columns() - 1),
            };
            self.open_in(&table, cell, edge)
        });
        if !opened {
            self.set_selection(self.caret(edge));
        }
    }

    /// Show the open cell's whole table as Markdown.
    pub fn table_source(&mut self) {
        self.go_in(ModeMove::Settle, None);
    }

    /// Narrow the seat to a cell when the selection is in one cell of this table.
    pub(super) fn fit_cell(&mut self, table: &Table) {
        if let Mode::Open { selection, seat } = &mut self.mode {
            let range = selection.range();
            if seat.range() == table.range
                && let Some((cell, slot)) = table.slot_at(range.start)
                && table.at(range.end) == Some(cell)
            {
                *seat = Seat {
                    cell: Some(cell),
                    start: NoteByte(slot.words.start.min(range.start)),
                    end: NoteByte(slot.words.end.max(range.end)),
                };
            }
        }
    }

    /// Move from the open cell. False when there is no cell that way for Tab.
    pub fn move_cell(&mut self, how: Move) -> bool {
        let Some((cell, view)) = self.active_cell().zip(self.view()) else {
            return false;
        };
        let Some(table) = self.table_at(cell.table) else {
            return false;
        };
        let columns = table.columns();
        let chars = view.text[..view.selection.head.0].chars().count();
        let next = match how {
            Move::Tab(back) => {
                let at = cell.row * columns + cell.column;
                at.checked_add_signed(if back { -1 } else { 1 })
                    .map(|at| table.cell(at / columns, at % columns))
            }
            Move::Vertical(Toward::Start) => cell
                .row
                .checked_sub(1)
                .map(|row| table.cell(row, cell.column)),
            Move::Vertical(Toward::End) if cell.row + 1 == table.rows() => None,
            Move::Vertical(Toward::End) | Move::Enter => {
                Some(table.cell(cell.row + 1, cell.column))
            }
        };
        let words = next.and_then(|next| table.words(next));
        if let Some((next, words)) = next.zip(words) {
            let column = match how {
                Move::Tab(_) => Some(0),
                _ => self.source[words.clone()]
                    .char_indices()
                    .nth(chars)
                    .map(|(at, _)| at),
            };
            let at = words.start + column.unwrap_or(words.len());
            return self.open_in(&table, next, at);
        }
        if let (Move::Vertical(toward), None) = (how, next) {
            let beyond = match toward {
                Toward::Start => table.range.start.checked_sub(1),
                Toward::End => Some(table.range.end + 1),
            };
            if let Some(at) = beyond.filter(|&at| self.window().holds(at)) {
                self.set_selection(self.caret(at));
            }
        }
        !matches!(how, Move::Tab(_))
    }

    /// Put an empty table in the place of the command at `range`, which is alone on its line.
    pub fn create_table(&mut self, range: Range<usize>, size: Size) -> Option<Edit> {
        self.source.get(range.clone())?.strip_prefix('/')?;
        let left = &self.source[..range.start];
        let right = &self.source[range.end..];
        if !(left.is_empty() || left.ends_with('\n'))
            || !(right.is_empty() || right.starts_with('\n'))
        {
            return None;
        }
        let gap = |needed: bool| if needed { "\n" } else { "" };
        let lead = gap(!left.is_empty() && !left.ends_with("\n\n"));
        let trail = gap(right.len() > 1 && !right.starts_with("\n\n"));
        let row = empty_row(size.columns);
        let rule = " --- |".repeat(size.columns);
        let rows = format!("\n{row}").repeat(size.rows - 1);
        let at = range.start + lead.len() + 2;
        Some(self.table_edit(range, format!("{lead}{row}\n|{rule}{rows}{trail}"), at))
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
                let line = format!("\n{}{}", table.prefix, empty_row(table.columns()));
                let mut text = self.source[table.range.clone()].to_owned();
                text.insert_str(table.lines[row].line.end - table.range.start, &line);
                self.resize_table(&table, text, row, 0)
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
        self.since = Since::Move;
        self.go_in(ModeMove::Open(self.caret(at)), None);
        self.resume_cell();
        Edit {
            cell: true,
            ..Edit::exact(range, text, before, Selection::caret(at))
        }
    }

    /// Open the cell at the selection.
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
    use crate::note_editor::{Taken, ViewSelection};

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
        let Taken::Edited(pipe) =
            note.take_display("A|B", ViewSelection::of(2..2, false), Some(1..1))
        else {
            panic!("cell replacement")
        };
        note.settle();
        assert_eq!(note.source(), original.replace("AB", r"A\|B"));
        assert_eq!(note.view().unwrap().selection.range(), 3..3);
        let mut draft = crate::note_draft::NoteBody::new(&original);
        let old = draft.revision();
        draft.edit(old, pipe);
        let mut erased = NoteModel::new(note.source());
        erased.open_cell(post, 0);
        erased.take_display("A\\B", ViewSelection::of(2..2, false), Some(2..3));
        assert_eq!(erased.source(), original);
        let saved = draft.to_string();
        let insert = note.insert_cell(post, Insert::Right).unwrap();
        assert_eq!(
            note.source(),
            "Before\n\n| Watch   | Post |  | Signal |\n| :---    | --- | --- | ---: |\n| Second  | A\\|B |  | Two bells |\n\nAfter"
        );
        assert_eq!(note.active_cell(), Some(table.cell(0, 2)));
        assert!(!draft.edit(old, insert.clone()).made);
        assert_eq!(draft.as_str(), saved);
        draft.edit(draft.revision(), insert);
        assert_eq!(draft.as_str(), note.source());
        assert!(draft.step(true));
        assert_eq!(draft.as_str(), saved);
        assert!(draft.step(false));
        assert_eq!(draft.as_str(), note.source());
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
            note.take_display(edit, ViewSelection::of(edit.len()..edit.len(), false), None);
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
