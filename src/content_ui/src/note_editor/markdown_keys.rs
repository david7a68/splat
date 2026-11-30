//! The keys that rewrite Markdown around the selection: Enter goes on with a list, a task list or
//! a quote, and Ctrl+B and Ctrl+I put strong and emphasis marks around words or take them away.
//! Each is one pure function of the words and the selection ([`markdown_key`]), which gives the
//! key's one edit or nothing (the key then does what it does without these rules). The note editor
//! (`NoteModel::markdown_key`) and the plain Markdown source field call the same function, so the
//! two editors cannot disagree.
//!
//! The Reader's parse decides, never a text pattern (`Reading`): which list item or quote holds
//! the caret, its parent item, and whether the caret is in code, HTML, a table or a comment. A key
//! acts only where the Reader agrees with its result: Enter where the list gets one more item (an
//! empty item: one fewer, or it moves out one level) and no block before the caret's line changes
//! kind; a mark key where the same key on its result gives back the words.
use super::history::{Edit, Joining};
use super::{READER_OPTIONS, Selection, floor_boundary};
use pulldown_cmark::{Event, Parser, TagEnd};
use std::ops::Range;

/// A key that rewrites the Markdown around the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkdownKey {
    /// Enter (not Shift+Enter): a list, a task list or a quote goes on, or ends on an empty line.
    Enter,
    /// Ctrl+B: `**` around the words, or taken away.
    Strong,
    /// Ctrl+I: `*` around the words, or taken away.
    Emphasis,
}

/// The edit `key` makes on `words` with the bytes `selection` selected (`reversed`: the caret at
/// its start), as one step of its own (`Joining::Alone`); `None` when the key's rule does not
/// apply, and the key does what it does without it.
pub fn markdown_key(
    key: MarkdownKey,
    words: &str,
    selection: Range<usize>,
    reversed: bool,
) -> Option<Edit> {
    let end = floor_boundary(words, selection.end.max(selection.start));
    let selection = floor_boundary(words, selection.start.min(selection.end)).min(end)..end;
    let reading = Reading::of(words);
    let (range, text, after) = match key {
        MarkdownKey::Enter => enter(&reading, selection.clone())?,
        MarkdownKey::Strong => toggle(&reading, selection.clone(), 2)?,
        MarkdownKey::Emphasis => toggle(&reading, selection.clone(), 1)?,
    };
    Some(Edit::Replace {
        range,
        text,
        before: Selection::of(selection, reversed),
        after: Selection::of(after.clone(), reversed && !after.is_empty()),
        joining: Joining::Alone,
    })
}

/// A rule's result: the bytes `range` become the text, and the selection after it.
type Rewrite = (Range<usize>, String, Range<usize>);

/// A block's kind as the Reader reads it (with a heading's level and a list's numbering).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Tag(TagEnd),
    Rule,
}

const ITEM: Kind = Kind::Tag(TagEnd::Item);
const PARAGRAPH: Kind = Kind::Tag(TagEnd::Paragraph);

impl Kind {
    const fn quote(self) -> bool {
        matches!(self, Self::Tag(TagEnd::BlockQuote(_)))
    }

    /// A list item or a quote: a block with marks at the start of its lines.
    const fn container(self) -> bool {
        matches!(self, Self::Tag(TagEnd::Item | TagEnd::BlockQuote(_)))
    }

    /// Source no rule may change: code, an HTML block, a table.
    const fn verbatim(self) -> bool {
        matches!(
            self,
            Self::Tag(TagEnd::CodeBlock | TagEnd::HtmlBlock | TagEnd::Table)
        )
    }
}

/// The block-level tags (the parse's inline tags and a table's rows are inside these).
const fn block_tag(end: TagEnd) -> bool {
    matches!(
        end,
        TagEnd::Paragraph
            | TagEnd::Heading(_)
            | TagEnd::BlockQuote(_)
            | TagEnd::CodeBlock
            | TagEnd::HtmlBlock
            | TagEnd::List(_)
            | TagEnd::Item
            | TagEnd::Table
    )
}

/// One block of the parse.
#[derive(Clone, Debug)]
struct Block {
    /// A list item's marker, a quote's `>`, or where the parse starts any other block. (The
    /// parse's range of an item or a quote can start at the blanks or quote marks before its
    /// marker, or at the line break before those.)
    start: usize,
    end: usize,
    kind: Kind,
    /// The block it is in.
    parent: Option<usize>,
}

/// The Reader's parse of the words (`READER_OPTIONS`): what every rule here reads.
struct Reading<'a> {
    words: &'a str,
    /// Every block, each before the blocks in it.
    blocks: Vec<Block>,
    /// Inline HTML and comments: no rule changes them.
    inline_html: Vec<Range<usize>>,
    /// Each task box (`[ ]`, `[x]`).
    tasks: Vec<Range<usize>>,
}

impl<'a> Reading<'a> {
    fn of(words: &'a str) -> Self {
        let mut blocks: Vec<Block> = Vec::new();
        let mut inline_html = Vec::new();
        let mut tasks = Vec::new();
        let mut open: Vec<usize> = Vec::new();
        for (event, range) in Parser::new_ext(words, READER_OPTIONS).into_offset_iter() {
            let kind = match event {
                Event::Start(tag) if block_tag(tag.to_end()) => Kind::Tag(tag.to_end()),
                Event::End(end) if block_tag(end) => {
                    open.pop();
                    continue;
                }
                Event::Rule => Kind::Rule,
                Event::InlineHtml(_) => {
                    inline_html.push(range);
                    continue;
                }
                Event::TaskListMarker(_) => {
                    tasks.push(range);
                    continue;
                }
                _ => continue,
            };
            let skip: &[u8] = if kind == ITEM {
                b" \t\n>"
            } else if kind.quote() {
                b" \t\n"
            } else {
                b""
            };
            let start = range.start
                + words.as_bytes()[range.clone()]
                    .iter()
                    .take_while(|byte| skip.contains(byte))
                    .count();
            blocks.push(Block {
                start,
                end: range.end,
                kind,
                parent: open.last().copied(),
            });
            if kind != Kind::Rule {
                open.push(blocks.len() - 1);
            }
        }
        Self {
            words,
            blocks,
            inline_html,
            tasks,
        }
    }

    /// Whether bytes `range` touch source no rule may change. A caret is in a code block, an
    /// HTML block or a table where a letter typed there would be: from its first byte to the end
    /// of its last line (a fence not closed yet runs to the end of the words, so its last line is
    /// the one the DM is typing).
    fn verbatim(&self, range: &Range<usize>) -> bool {
        let words = self.words;
        let mut blocks = self.blocks.iter().filter(|b| b.kind.verbatim());
        if !range.is_empty() {
            let overlaps = |held: Range<usize>| held.start < range.end && range.start < held.end;
            return self.inline_html.iter().any(|held| overlaps(held.clone()))
                || blocks.any(|b| overlaps(b.start..b.end));
        }
        let at = range.start;
        let line_start = at == 0 || words[..at].ends_with('\n');
        self.inline_html
            .iter()
            .any(|held| held.start < at && at < held.end)
            || blocks.any(|b| b.start <= at && (at < b.end || (at == b.end && !line_start)))
    }

    /// Whether block `b` holds a part of the line `line`: it starts on the line or before it, and
    /// goes on past the line's start.
    const fn holds(b: &Block, line: &Range<usize>) -> bool {
        b.start <= line.end && b.end > line.start
    }

    /// The innermost block that holds byte `at`.
    fn deepest(&self, at: usize) -> Option<usize> {
        self.blocks
            .iter()
            .rposition(|b| b.start <= at && at < b.end)
    }

    /// The list item or quote that block `i` is in.
    fn container_around(&self, i: usize) -> Option<usize> {
        let mut at = self.blocks[i].parent;
        while let Some(parent) = at {
            if self.blocks[parent].kind.container() {
                return Some(parent);
            }
            at = self.blocks[parent].parent;
        }
        None
    }

    /// The list item that list item `i` is nested in.
    fn parent_item(&self, i: usize) -> Option<usize> {
        let list = self.blocks[i].parent?;
        let parent = self.blocks[list].parent?;
        (self.blocks[parent].kind == ITEM).then_some(parent)
    }

    /// The marks of the line that starts at `line`: those of the innermost list item or quote
    /// (only a quote with `quotes_only`) whose marks are on it, with that block.
    fn line_marks(&self, line: usize, quotes_only: bool) -> Option<(usize, Marks)> {
        let span = line..line_end(self.words, line);
        let mut at = self
            .blocks
            .iter()
            .rposition(|b| b.kind.container() && Self::holds(b, &span));
        while let Some(i) = at {
            let kind = self.blocks[i].kind;
            if (kind.quote() || !quotes_only)
                && let Some(marks) = self.marks(i, &span)
            {
                return Some((i, marks));
            }
            at = self.container_around(i);
        }
        None
    }

    /// The marks of list item or quote `i` on the line `line`: an item's on its first line, a
    /// quote's `>` at its depth on any line that has it.
    fn marks(&self, i: usize, line: &Range<usize>) -> Option<Marks> {
        let (words, b) = (self.words, &self.blocks[i]);
        let bytes = words.as_bytes();
        let blanks = |mut at: usize| {
            while at < line.end && blank(bytes[at]) {
                at += 1;
            }
            at
        };
        let on_line = line.start <= b.start && b.start < line.end;
        if b.kind == ITEM {
            if !on_line {
                return None;
            }
            let marker = b.start;
            let digits = bytes[marker..line.end]
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .count();
            let after = match bytes[marker] {
                b'-' | b'*' | b'+' => marker + 1,
                _ if digits > 0 => marker + digits + 1,
                _ => return None,
            };
            let next = if digits == 0 {
                words[marker..after].to_owned()
            } else {
                let number: u64 = words[marker..marker + digits].parse().ok()?;
                format!("{}{}", number.saturating_add(1), &words[after - 1..after])
            };
            let gap = blanks(after);
            let task = self
                .tasks
                .iter()
                .find(|task| task.start == gap)
                .map(|task| task.start..blanks(task.end));
            return Some(Marks {
                end: task.as_ref().map_or(gap, |task| task.end),
                lead: format!(
                    "{}{next}{}",
                    as_blanks(&words[line.start..marker]),
                    or_space(&words[after..gap])
                ),
                task,
            });
        }
        let mark = if on_line {
            b.start
        } else {
            // A later line of the quote: its `>` is the one at its depth.
            let depth = 1 + std::iter::successors(self.container_around(i), |&at| {
                self.container_around(at)
            })
            .filter(|&at| self.blocks[at].kind.quote())
            .count();
            let mut at = line.start;
            let mut seen = 0;
            loop {
                at = blanks(at);
                if at >= line.end || bytes[at] != b'>' {
                    return None;
                }
                seen += 1;
                if seen == depth {
                    break at;
                }
                at += 1;
            }
        };
        let end = mark + 1 + usize::from(mark + 1 < line.end && blank(bytes[mark + 1]));
        Some(Marks {
            end,
            lead: as_blanks(&words[line.start..end]),
            task: None,
        })
    }

    /// The kinds of the blocks that start before byte `line`, in order. A paragraph in a list
    /// item is the item's (a loose list has one where a tight list has none).
    fn shape_before(&self, line: usize) -> Vec<(usize, Kind)> {
        self.blocks
            .iter()
            .filter(|b| {
                b.start < line
                    && !(b.kind == PARAGRAPH
                        && b.parent
                            .is_some_and(|parent| self.blocks[parent].kind == ITEM))
            })
            .map(|b| (b.start, b.kind))
            .collect()
    }

    /// The block here that is block `i` of `before`: the same start and kind (the words before
    /// it are the same in both).
    fn same(&self, before: &Reading, i: usize) -> Option<usize> {
        let b = &before.blocks[i];
        self.blocks
            .iter()
            .position(|new| new.start == b.start && new.kind == b.kind)
    }

    /// The items of list `list`.
    fn items_of(&self, list: usize) -> impl Iterator<Item = &Block> {
        self.blocks
            .iter()
            .filter(move |b| b.parent == Some(list) && b.kind == ITEM)
    }

    /// Whether list `list` of `before` has exactly one item more here, and one of its items
    /// starts on the line that starts at `line`.
    fn list_grew(&self, before: &Reading, list: usize, line: usize) -> bool {
        self.same(before, list).is_some_and(|new| {
            self.items_of(new).count() == before.items_of(list).count() + 1
                && self
                    .items_of(new)
                    .any(|item| line_start(self.words, item.start) == line)
        })
    }

    fn items(&self) -> usize {
        self.blocks.iter().filter(|b| b.kind == ITEM).count()
    }

    /// The line number of each list item on a line after line `line`, with how many lists it
    /// is in.
    fn items_after(&self, line: usize) -> Vec<(usize, usize)> {
        let breaks: Vec<usize> = self.words.match_indices('\n').map(|(at, _)| at).collect();
        let lists = |mut at: Option<usize>| {
            let mut lists = 0;
            while let Some(i) = at {
                lists += usize::from(matches!(self.blocks[i].kind, Kind::Tag(TagEnd::List(_))));
                at = self.blocks[i].parent;
            }
            lists
        };
        self.blocks
            .iter()
            .filter(|b| b.kind == ITEM)
            .map(|b| (breaks.partition_point(|at| *at < b.start), lists(b.parent)))
            .filter(|(number, _)| *number > line)
            .collect()
    }

    /// Where the words of the line that starts at `line` begin: after its list item's or quote's
    /// marks and a heading's `#` marks. No mark key puts marks before them.
    fn words_start(&self, line: usize) -> usize {
        let end = line_end(self.words, line);
        let at = self
            .line_marks(line, false)
            .map_or(line, |(_, marks)| marks.end);
        let heading = self.blocks.iter().any(|b| {
            matches!(b.kind, Kind::Tag(TagEnd::Heading(_))) && (line..=end).contains(&b.start)
        });
        let rest = &self.words.as_bytes()[at..end];
        let blanks = rest.iter().take_while(|b| blank(**b)).count();
        let hashes = rest[blanks..].iter().take_while(|b| **b == b'#').count();
        if heading
            && (1..=6).contains(&hashes)
            && rest.get(blanks + hashes).is_none_or(|b| blank(*b))
        {
            let after = rest[blanks + hashes..]
                .iter()
                .take_while(|b| blank(**b))
                .count();
            at + blanks + hashes + after
        } else {
            at
        }
    }

    /// Whether the parse reads the line that holds byte `at` as a rule.
    fn rule_on_line(&self, at: usize) -> bool {
        let line = line_start(self.words, at)..line_end(self.words, at);
        self.blocks
            .iter()
            .any(|b| b.kind == Kind::Rule && Self::holds(b, &line))
    }
}

/// A line's marks.
struct Marks {
    /// Where the marks end (after a task box and the blanks after it).
    end: usize,
    /// What a line after it starts with, without a task box: the blanks and quote marks before
    /// the marker (another list item's marker on the line as blanks), the same bullet or the
    /// next number, and the same blanks after it; for a quote, its marks.
    lead: String,
    /// The task box and the blanks after it.
    task: Option<Range<usize>>,
}

impl Marks {
    /// The marks of a new line after this one: an empty task box where the line has one.
    fn next(&self, words: &str) -> String {
        match &self.task {
            Some(task) => format!(
                "{}[ ]{}",
                self.lead,
                or_space(&words[task.start + 3..task.end])
            ),
            None => self.lead.clone(),
        }
    }
}

/// The start of the line that holds byte `at`.
fn line_start(words: &str, at: usize) -> usize {
    words[..at].rfind('\n').map_or(0, |n| n + 1)
}

/// The end of the line that holds byte `at` (before its `\n`).
fn line_end(words: &str, at: usize) -> usize {
    words[at..].find('\n').map_or(words.len(), |n| at + n)
}

const fn blank(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t')
}

/// A line's start before a marker, with every mark that is not a blank or a quote mark (an outer
/// list item's marker on the same line) as one blank each.
fn as_blanks(lead: &str) -> String {
    lead.chars()
        .map(|c| {
            if matches!(c, ' ' | '\t' | '>') {
                c
            } else {
                ' '
            }
        })
        .collect()
}

const fn or_space(blanks: &str) -> &str {
    if blanks.is_empty() { " " } else { blanks }
}

/// Enter. With the caret after the marks of the line's list item or quote (a selection on that
/// line is replaced first): on a line with words after the marks, the line splits at the caret
/// and the new line starts with the same marks (the next number, an empty task box); on a line
/// with no words after them, the marks are taken away, or a nested item moves out one level.
///
/// The Reader must agree with the result, else `None` (the native line break): the list that
/// held the caret's item has one more item, on the new line (an empty item: one item fewer, or
/// one more in its parent's list, on the caret's line); a quote holds the new line (an empty
/// quote line: no longer); and every block that starts before the caret's line keeps its kind.
fn enter(reading: &Reading, selection: Range<usize>) -> Option<Rewrite> {
    let words = reading.words;
    let start = line_start(words, selection.start);
    let end = line_end(words, selection.start);
    if selection.end > end || reading.verbatim(&selection) {
        return None;
    }
    let (holder, marks) = reading.line_marks(start, false)?;
    if selection.start < marks.end {
        return None;
    }
    let item = reading.blocks[holder].kind == ITEM;
    let empty = words[marks.end..selection.start].trim().is_empty()
        && words[selection.end..end].trim().is_empty();
    let parent = (empty && item)
        .then(|| reading.parent_item(holder))
        .flatten();
    let rewrite: Rewrite = if empty {
        let text = match parent {
            Some(parent) => {
                let at = reading.blocks[parent].start;
                let lead = reading
                    .marks(parent, &(line_start(words, at)..line_end(words, at)))?
                    .lead;
                let task = marks.task.as_ref().map_or("", |task| &words[task.clone()]);
                format!("{lead}{task}")
            }
            None => String::new(),
        };
        let caret = start + text.len();
        (start..end, text, caret..caret)
    } else {
        let text = format!("\n{}", marks.next(words));
        let caret = selection.start + text.len();
        (selection.clone(), text, caret..caret)
    };
    let mut new = words.to_owned();
    new.replace_range(rewrite.0.clone(), &rewrite.1);
    let after = Reading::of(&new);
    let next_line = selection.start + 1;
    // One item more, the same or one fewer: no words after the caret become items of their own.
    let (was, now) = (reading.items(), after.items());
    let agrees = match (empty, item, parent) {
        (false, true, _) => {
            now == was + 1 && after.list_grew(reading, reading.blocks[holder].parent?, next_line)
        }
        (false, false, _) => {
            now == was
                && after.same(reading, holder).is_some_and(|quote| {
                    Reading::holds(&after.blocks[quote], &(next_line..next_line))
                })
        }
        (true, true, Some(parent)) => {
            now == was && after.list_grew(reading, reading.blocks[parent].parent?, start)
        }
        (true, true, None) => {
            now + 1 == was
                && !after
                    .blocks
                    .iter()
                    .any(|b| b.kind == ITEM && line_start(&new, b.start) == start)
        }
        (true, false, _) => {
            now == was
                && after
                    .same(reading, holder)
                    .is_none_or(|quote| !Reading::holds(&after.blocks[quote], &(start..start)))
        }
    };
    // The items below keep their depth: no words after the caret move into the new item.
    let line = words[..start].matches('\n').count();
    let added = usize::from(!empty);
    let below: Vec<_> = (reading.items_after(line).into_iter())
        .map(|(number, lists)| (number + added, lists))
        .collect();
    (agrees
        && after.items_after(line + added) == below
        && after.shape_before(start) == reading.shape_before(start))
    .then_some(rewrite)
}

/// Ctrl+B (`mark` 2) or Ctrl+I (1) on the selection in one block (`toggle_marks`). The key acts
/// only where pressing it again gives back the words (`toggle_marks` on its result), so twice is
/// always the words before: an edit that would change what a line is (a `*` taken from a line's
/// start that leaves a list marker, a pair the parse reads as code or a comment) cannot be taken
/// back so, and is refused.
fn toggle(reading: &Reading, selection: Range<usize>, mark: usize) -> Option<Rewrite> {
    let words = reading.words;
    let (range, text, after) = toggle_marks(reading, selection.clone(), mark)?;
    let mut new = words.to_owned();
    new.replace_range(range.clone(), &text);
    let (back_range, back_text, _) = toggle_marks(&Reading::of(&new), after.clone(), mark)?;
    let mut back = new.clone();
    back.replace_range(back_range, &back_text);
    if back != words {
        return None;
    }
    Some((range, text, after))
}

/// Whether the caret at `at` is on a line of stars alone (after its quote marks), touching them.
fn on_stars(reading: &Reading, at: usize) -> bool {
    let words = reading.words;
    star_line(reading, at) && (words[..at].ends_with('*') || words[at..].starts_with('*'))
}

/// The marks' edit for `toggle` (`*` runs, see `wrapped`).
fn toggle_marks(reading: &Reading, selection: Range<usize>, mark: usize) -> Option<Rewrite> {
    let words = reading.words;
    if reading.verbatim(&selection) {
        return None;
    }
    if selection.is_empty() {
        // A line of stars alone is a rule or an empty item to the parse, and the keys' own
        // pairs make such lines (`****` on an empty line): with the caret on those stars, the
        // key acts on them as anywhere. Elsewhere on a rule it does nothing.
        let stars = on_stars(reading, selection.start);
        if !stars && reading.rule_on_line(selection.start) {
            return None;
        }
        return pair(reading, selection.start, mark, stars);
    }
    // The words the marks go around: no blanks at their ends, and no line's marks.
    let (mut from, mut to) = (selection.start, selection.end);
    while from < to {
        let marks = reading.words_start(line_start(words, from));
        let next = words[from..].chars().next().filter(|c| c.is_whitespace());
        if from < marks {
            from = marks;
        } else if let Some(c) = next {
            from += c.len_utf8();
        } else {
            break;
        }
    }
    while from < to {
        let start = line_start(words, to);
        let last = words[..to]
            .chars()
            .next_back()
            .filter(|c| c.is_whitespace());
        if let Some(c) = last {
            to -= c.len_utf8();
        } else if to <= reading.words_start(start) && start < to {
            to = start;
        } else {
            break;
        }
    }
    if from >= to {
        return None;
    }
    // The words are in one paragraph, heading or list item's own text, as the parse reads it.
    let block = reading.deepest(from)?;
    let kind = reading.blocks[block].kind;
    if reading.deepest(to - 1) != Some(block)
        || !(kind == PARAGRAPH || kind == ITEM || matches!(kind, Kind::Tag(TagEnd::Heading(_))))
    {
        return None;
    }
    // The `*` runs at each end: from the words outward and inward.
    let star = |at: usize| words.as_bytes().get(at) == Some(&b'*');
    let (mut outer_start, mut inner_start) = (from, from);
    while outer_start > 0 && star(outer_start - 1) {
        outer_start -= 1;
    }
    while inner_start < to && star(inner_start) {
        inner_start += 1;
    }
    let (mut inner_end, mut outer_end) = (to, to);
    while inner_end > inner_start && star(inner_end - 1) {
        inner_end -= 1;
    }
    while star(outer_end) {
        outer_end += 1;
    }
    // Marks next to a blank are no emphasis to Markdown: words inside the runs that start or
    // end with one get no marks, and lose none.
    let inner = &words[inner_start..inner_end];
    if inner.is_empty()
        || inner.starts_with(char::is_whitespace)
        || inner.ends_with(char::is_whitespace)
    {
        return None;
    }
    let run = (inner_start - outer_start).min(outer_end - inner_end);
    let (a, b) = (inner_start, inner_end);
    let ends = |map: &dyn Fn(usize) -> usize| map(selection.start)..map(selection.end);
    if wrapped(run, mark) {
        // The marks nearest the words go.
        let map = |p: usize| {
            if p <= a - mark {
                p
            } else if p <= a {
                a - mark
            } else if p <= b {
                p - mark
            } else if p <= b + mark {
                b - mark
            } else {
                p - 2 * mark
            }
        };
        Some((a - mark..b + mark, inner.to_owned(), ends(&map)))
    } else {
        // The marks go next to the words; a selection end at the words stays with them.
        let map = |p: usize| {
            if p < a {
                p
            } else if p <= b {
                p + mark
            } else {
                p + 2 * mark
            }
        };
        let marks = "*".repeat(mark);
        Some((a..b, format!("{marks}{inner}{marks}"), ends(&map)))
    }
}

/// Whether a run of `run` stars on each side holds `mark` (one star for emphasis, two for
/// strong). Three stars are both; so the bit of `mark` in `run` says it, and adding or taking
/// `mark` stars flips only that bit: pressing the key twice gives back the words.
fn wrapped(run: usize, mark: usize) -> bool {
    run & mark != 0
}

/// Whether the line that holds byte `at` is stars and blanks alone after its quote marks, or
/// after all its marks (an item's words that are a rule).
fn star_line(reading: &Reading, at: usize) -> bool {
    let (words, start) = (reading.words, line_start(reading.words, at));
    let end = line_end(words, at);
    [true, false].into_iter().any(|quotes_only| {
        let marks = reading
            .line_marks(start, quotes_only)
            .map_or(start, |(_, marks)| marks.end);
        let rest = &words[marks.min(end)..end];
        rest.contains('*') && rest.bytes().all(|b| b == b'*' || blank(b))
    })
}

/// Ctrl+B or Ctrl+I with no selection: a pair of marks with the caret between them; with the
/// caret between an empty pair, the pair goes. Not inside a line's marks, except with the caret
/// on a line of stars alone (`stars`, see `toggle`).
fn pair(reading: &Reading, at: usize, mark: usize, stars: bool) -> Option<Rewrite> {
    let words = reading.words;
    if !stars && at < reading.words_start(line_start(words, at)) {
        return None;
    }
    let star = |at: usize| words.as_bytes().get(at) == Some(&b'*');
    let (mut before, mut after) = (at, at);
    while before > 0 && star(before - 1) {
        before -= 1;
    }
    while star(after) {
        after += 1;
    }
    if wrapped((at - before).min(after - at), mark) {
        let caret = at - mark;
        Some((at - mark..at + mark, String::new(), caret..caret))
    } else {
        let caret = at + mark;
        Some((at..at, "*".repeat(2 * mark), caret..caret))
    }
}

#[cfg(test)]
mod tests;
