//! The keys that rewrite Markdown around the selection: Enter goes on with a list, a task list or
//! a quote, Ctrl+B and Ctrl+I put strong and emphasis marks around words or take them away, and
//! Tab and Shift+Tab nest a list item under the item above it or move it one level out.
//! Each is one pure function of the words and the selection ([`markdown_key`]), which gives the
//! key's one edit or nothing (the key then does what it does without these rules). The note editor
//! (`NoteModel::markdown_key`) and the plain Markdown source field call the same function, so the
//! two editors use the same rules. Only an open table cell lets the keys style its words.
//!
//! The parse decides, never a text pattern (`Reading`, from the one parse of a note's words,
//! `note_editor::parse`): which list item or quote holds the caret, its parent item, and whether
//! the caret is in code, HTML, a table or a comment. A rule proposes its edit with what it
//! declares the edit changes in what the Reader draws (`Proposal`, `Declared`); the editor,
//! which has the Reader and the campaign's index, checks the Reader's own blocks before and
//! after (`kit::markdown::keys`) and makes the edit only where nothing else changes.
use super::history::Replacement;
use super::{Selection, floor_boundary, parse};
use pulldown_cmark::{Event, LinkType, Tag, TagEnd};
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
    /// Tab or Ctrl+]: the list items the selection is on go one level in, under the item above
    /// them.
    Nest,
    /// Shift+Tab or Ctrl+[: the list items the selection is on go one level out, after their
    /// parent item.
    Unnest,
}

/// What a key's edit changes in what the Reader draws, by the rule's own word: the editor's
/// guard (`kit::markdown::keys`) compares the Reader's blocks before and after the edit with it,
/// and the key acts only where nothing else changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Declared {
    /// Enter in a list item with words: the selection's words go, and a new item of the same
    /// list at the same level starts at the caret, with the words after it.
    NewItem,
    /// Enter in a quote: the selection's words go, and the quote's words go on on a new line
    /// at the edit's start.
    NewLine,
    /// A blank line inside a quoted paragraph splits that paragraph in the same quote.
    SplitQuote,
    /// Enter on an empty list item: the item goes; the items after it in its list count one
    /// less.
    ItemGone,
    /// Enter on an empty nested list item: it is one level out, an item of its parent item's
    /// list right after the parent; the items after it in that list count one more.
    ItemOut,
    /// Enter on an empty quote line: the quote no longer holds the line.
    QuoteEnds,
    /// Ctrl+B (`strong`) or Ctrl+I on words: the words at bytes `before` of the words before
    /// the edit are the words at bytes `after` of the words after it, every one of them with the
    /// key's style `on` (or off) after it. Bold words that the campaign knows are a link to
    /// Lookup (the Reader's rule).
    Style {
        before: Range<usize>,
        after: Range<usize>,
        strong: bool,
        on: bool,
    },
    /// Ctrl+B or Ctrl+I with a caret: an empty pair of marks put in or taken away. Its stars
    /// show as they are, or as a rule on a line of their own.
    Pair,
    /// Tab or Shift+Tab (`out`) in a list item: the list items that start in bytes `moved` of
    /// the words before the edit are one level deeper (or one level out), with everything in
    /// them; the numbers of the items of the list at bytes `list` (the outermost, before the
    /// edit) may change. Nothing else changes, and the words of a code block stay exact.
    Nest {
        moved: Range<usize>,
        out: bool,
        list: Range<usize>,
    },
}

/// A key's edit as its rule proposes it, with what it declares it changes (`Declared`). The
/// edit is a [`Replacement`], one step of its own by its type: no other kind of edit, and no
/// other joining, can be proposed.
///
/// ```compile_fail
/// use splat_content_ui::note_editor::history::{Edit, Exact};
/// use splat_content_ui::note_editor::markdown_keys::{Declared, Proposal};
/// // A proposal that is not a replace: `edit` takes a `Replacement`, not an `Edit`.
/// let _ = Proposal {
///     edit: Edit::Exact(Exact::SetTask { at: 0, done: true }),
///     declared: Declared::Pair,
/// };
/// ```
///
/// ```
/// use splat_content_ui::note_editor::history::{Edit, Joining};
/// use splat_content_ui::note_editor::markdown_keys::{MarkdownKey, markdown_key};
/// let proposal = markdown_key(MarkdownKey::Strong, "ash", 0..3, false).expect("Ctrl+B acts");
/// assert!(matches!(
///     proposal.edit.into_edit(false),
///     Edit::Replace { joining: Joining::Alone, .. }
/// ));
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Proposal {
    pub edit: Replacement,
    pub declared: Declared,
}

/// The edit `key` proposes on `words` with the bytes `selection` selected (`reversed`: the caret
/// at its start), as one step of its own (`Joining::Alone`), with what it declares; `None` when
/// the key's rule does not apply, and the key does what it does without it. The editor makes
/// the edit only where the Reader agrees (`kit::markdown::keys`).
pub fn markdown_key(
    key: MarkdownKey,
    words: &str,
    selection: Range<usize>,
    reversed: bool,
) -> Option<Proposal> {
    let end = floor_boundary(words, selection.end.max(selection.start));
    let selection = floor_boundary(words, selection.start.min(selection.end)).min(end)..end;
    propose(key, words, Selection::of(selection, reversed), None)
}

/// Only an open cell permits a style inside a table. Keep the whole note in the
/// parse so that reference links and escaped pipes still mean what they did.
pub(super) fn propose(
    key: MarkdownKey,
    words: &str,
    before: Selection,
    cell: Option<Range<usize>>,
) -> Option<Proposal> {
    let selection = before.range();
    if let Some(cell) = &cell
        && (!matches!(key, MarkdownKey::Strong | MarkdownKey::Emphasis)
            || selection.is_empty()
            || selection.start < cell.start
            || selection.end > cell.end)
    {
        return None;
    }
    let reading = Reading::of(words);
    let ((range, text, after), declared) = match key {
        MarkdownKey::Enter => enter(&reading, selection.clone())?,
        MarkdownKey::Strong => toggle(&reading, selection, 2, cell.is_some())?,
        MarkdownKey::Emphasis => toggle(&reading, selection, 1, cell.is_some())?,
        MarkdownKey::Nest => nest(&reading, &selection, false)?,
        MarkdownKey::Unnest => nest(&reading, &selection, true)?,
    };
    if cell.is_some_and(|cell| range.start < cell.start || range.end > cell.end) {
        return None;
    }
    Some(Proposal {
        edit: Replacement {
            range,
            text,
            before,
            after: Selection::of(after, before.reversed()),
        },
        declared,
    })
}

/// Bytes `range` of `words`, grown so that the drawn rows show what a key acts on: a range read
/// on drawn words never ends inside hidden markup, but it can end at a pair's inner edge, and
/// then it would hold one mark of the pair and not the other. Read from the parse
/// (`Reading`), never from a text pattern; it only grows, and a second time changes nothing.
///
/// - An inline pair (a link, a wikilink, an image, an emphasis, a strong, a strikethrough, a
///   code span): a range that holds a byte of one of its marks holds the whole pair.
/// - An HTML block or comment, and each of `wholes` (the blocks the caller draws as one, a
///   figure's or a managed block's source): an end inside one moves to its edge, so the range
///   holds it whole.
/// - A table: an end inside a row moves to that row's start or end (the Reader shows a table's
///   rows selected whole).
///
/// List marks and heading marks start lines; they are no pairs, and no rule moves an end there.
/// An empty range (a caret) stays as it is.
pub fn select_drawn(words: &str, range: Range<usize>, wholes: &[Range<usize>]) -> Range<usize> {
    select_pairs(words, range, wholes, false)
}

/// The active editor's projection can keep the target with the part of a
/// label left behind by Cut. Preserve the pointer's stop within the label.
pub(super) fn select_editing(
    words: &str,
    range: Range<usize>,
    wholes: &[Range<usize>],
) -> Range<usize> {
    select_pairs(words, range, wholes, true)
}

fn select_pairs(
    words: &str,
    range: Range<usize>,
    wholes: &[Range<usize>],
    editing: bool,
) -> Range<usize> {
    let end = floor_boundary(words, range.end.max(range.start));
    let mut range = floor_boundary(words, range.start.min(range.end)).min(end)..end;
    if range.is_empty() {
        return range;
    }
    let reading = Reading::of(words);
    let blocks: Vec<Range<usize>> = reading
        .nodes
        .iter()
        .filter(|node| node.kind == Kind::Tag(TagEnd::HtmlBlock))
        .map(|node| node.start..node.end)
        .chain(wholes.iter().cloned())
        .collect();
    let tables: Vec<Range<usize>> = reading
        .nodes
        .iter()
        .filter(|node| node.kind == Kind::Tag(TagEnd::Table))
        .map(|node| node.start..node.end)
        .collect();
    let inside = |at: usize, block: &Range<usize>| block.start < at && at < block.end;
    // Each rule only grows the range, so this ends; a range that one rule grew may meet
    // another (a link's edge inside a table row).
    loop {
        let before = range.clone();
        let meets = |marks: Range<usize>, range: &Range<usize>| {
            marks.start < range.end && range.start < marks.end
        };
        for InlinePair { outer, inner, link } in &reading.pairs {
            if editing && *link && (inside(range.start, inner) || inside(range.end, inner)) {
                continue;
            }
            if meets(outer.start..inner.start, &range) || meets(inner.end..outer.end, &range) {
                range = range.start.min(outer.start)..range.end.max(outer.end);
            }
        }
        for block in &blocks {
            if inside(range.start, block) {
                range.start = block.start;
            }
            if inside(range.end, block) {
                range.end = block.end;
            }
        }
        for table in &tables {
            // The row of the table that holds byte `at`: its source line, inside the table.
            let row = |at: usize| {
                line_start(words, at).max(table.start)..line_end(words, at).min(table.end)
            };
            if inside(range.start, table) {
                let row = row(range.start);
                if inside(range.start, &row) {
                    range.start = row.start;
                }
            }
            if inside(range.end, table) {
                let row = row(range.end);
                if inside(range.end, &row) {
                    range.end = row.end;
                }
            }
        }
        if range == before {
            return range;
        }
    }
}

/// A rule's result: the bytes `range` become the text, and the selection after it.
type Rewrite = (Range<usize>, String, Range<usize>);

/// What an element of the reading is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A block (with a heading's level and a list's numbering), a table's part, a link or an
    /// image.
    Tag(TagEnd),
    /// Inline HTML or a comment.
    Html,
    /// A task box, done or not.
    Task(bool),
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

    /// The only rule that can act in a table styles a selection in one open cell.
    const fn verbatim(self, cell: bool) -> bool {
        matches!(self, Self::Tag(TagEnd::CodeBlock | TagEnd::HtmlBlock))
            || (!cell && matches!(self, Self::Tag(TagEnd::Table)))
    }
}

/// The tags the reading holds as elements; emphasis, strong and strikethrough are no element.
const fn element_tag(end: TagEnd) -> bool {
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
            | TagEnd::TableHead
            | TagEnd::TableRow
            | TagEnd::TableCell
            | TagEnd::Link
            | TagEnd::Image
    )
}

/// One element of the reading.
#[derive(Clone, Debug)]
struct Node {
    /// A list item's marker, a quote's `>`, or where the parse starts any other element. (The
    /// parse's range of an item or a quote can start at the blanks or quote marks before its
    /// marker, or at the line break before those.)
    start: usize,
    /// After its last byte that is not blank.
    end: usize,
    /// Where the parse ends it, with the blanks after its words; a block, at least the end of its
    /// last line.
    reach: usize,
    kind: Kind,
    /// The element it is in.
    parent: Option<usize>,
}

struct InlinePair {
    outer: Range<usize>,
    inner: Range<usize>,
    link: bool,
}

/// The Reader's parse of the words (`note_editor::parse`): what every rule here reads.
struct Reading<'a> {
    words: &'a str,
    /// Every element, each before the elements in it.
    nodes: Vec<Node>,
    /// Every inline pair (a link, an image, an emphasis, a strong, a strikethrough, a code
    /// span): its bytes, and the bytes between its two marks (`select_drawn`).
    pairs: Vec<InlinePair>,
    /// The tables the words would hold with each link's `|` escaped (`\|`, as Obsidian needs it
    /// in a table row). These include ordinary tables when a link elsewhere has an alias.
    escaped_tables: Vec<Range<usize>>,
}

impl<'a> Reading<'a> {
    fn of(words: &'a str) -> Self {
        let mut nodes: Vec<Node> = Vec::new();
        let mut open: Vec<usize> = Vec::new();
        let mut pairs = Vec::new();
        // The inline pairs open at the event: each one's bytes, and the bytes of what is in it
        // so far.
        let mut inlines: Vec<(Range<usize>, Option<Range<usize>>)> = Vec::new();
        let paired = |end: TagEnd| {
            matches!(
                end,
                TagEnd::Emphasis
                    | TagEnd::Strong
                    | TagEnd::Strikethrough
                    | TagEnd::Link
                    | TagEnd::Image
            )
        };
        // A tight list's item holds its words with no paragraph, a loose one's in a paragraph:
        // the reading gives a tight item's words a paragraph of their own, so a list reads the
        // same tight or loose, as the Reader shows its words the same way. The paragraph open
        // here, and the furthest byte of its words.
        let mut tight: Option<(usize, usize)> = None;
        // The `|` of each `[[target|words]]` link that is not escaped.
        let mut potholes = Vec::new();
        for (event, range) in parse(words) {
            if let Event::Start(Tag::Link {
                link_type: LinkType::WikiLink { has_pothole: true },
                ..
            }) = &event
                && let Some(bar) = words[range.clone()].find('|')
                && !words[..range.start + bar].ends_with('\\')
            {
                potholes.push(range.start + bar);
            }
            match &event {
                Event::End(end) if paired(*end) => {
                    if let Some((outer, inner)) = inlines.pop() {
                        let inner = inner.unwrap_or(outer.end..outer.end);
                        pairs.push(InlinePair {
                            outer,
                            inner,
                            link: *end == TagEnd::Link,
                        });
                    }
                }
                _ => {
                    // What an open pair holds: from its first event to its last one's end.
                    for (_, inner) in &mut inlines {
                        *inner = Some(match inner.take() {
                            Some(held) => held.start.min(range.start)..held.end.max(range.end),
                            None => range.clone(),
                        });
                    }
                    match &event {
                        Event::Start(tag) if paired(tag.to_end()) => {
                            inlines.push((range.clone(), None));
                        }
                        // A code span's marks are the backtick runs at its two ends.
                        Event::Code(_) => {
                            let code = &words.as_bytes()[range.clone()];
                            let open = code.iter().take_while(|byte| **byte == b'`').count();
                            let close = code[open..]
                                .iter()
                                .rev()
                                .take_while(|byte| **byte == b'`')
                                .count();
                            let inner = range.start + open..range.end - close;
                            pairs.push(InlinePair {
                                outer: range.clone(),
                                inner,
                                link: false,
                            });
                        }
                        _ => {}
                    }
                }
            }
            let inline = match &event {
                Event::Start(tag) => matches!(
                    tag.to_end(),
                    TagEnd::Emphasis
                        | TagEnd::Strong
                        | TagEnd::Strikethrough
                        | TagEnd::Link
                        | TagEnd::Image
                ),
                Event::End(_) | Event::Rule | Event::Html(_) => false,
                _ => true,
            };
            if let Some((paragraph, reach)) = tight
                && open.last() == Some(&paragraph)
                && !inline
                && !matches!(&event, Event::End(end) if !element_tag(*end))
            {
                // A block starts, or the item ends: the item's words end here.
                let start = nodes[paragraph].start;
                nodes[paragraph].end = start.max(start + words[start..reach].trim_end().len());
                nodes[paragraph].reach = reach.max(line_end(words, nodes[paragraph].end));
                open.pop();
                tight = None;
            }
            if inline && tight.is_none() && open.last().is_some_and(|&i| nodes[i].kind == ITEM) {
                nodes.push(Node {
                    start: range.start,
                    end: range.start,
                    reach: range.start,
                    kind: PARAGRAPH,
                    parent: open.last().copied(),
                });
                open.push(nodes.len() - 1);
                tight = Some((nodes.len() - 1, range.end));
            }
            if let Some((_, reach)) = &mut tight {
                *reach = (*reach).max(range.end);
            }
            let kind = match event {
                Event::Start(tag) => {
                    let end = tag.to_end();
                    if !element_tag(end) {
                        continue;
                    }
                    Kind::Tag(end)
                }
                Event::End(end) => {
                    if element_tag(end) {
                        open.pop();
                    }
                    continue;
                }
                Event::InlineHtml(_) => Kind::Html,
                Event::TaskListMarker(done) => Kind::Task(done),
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
            // An element ends at its last byte that is not blank: the blank lines after it are
            // the parse's to give to it or to the next one.
            let end = start.max(range.start + words[range.clone()].trim_end().len());
            // A block reaches to the end of its last line (the blanks there are its).
            let inline = matches!(
                kind,
                Kind::Tag(TagEnd::Link | TagEnd::Image) | Kind::Html | Kind::Task(_)
            );
            let reach = if inline {
                range.end
            } else {
                range.end.max(line_end(words, end))
            };
            nodes.push(Node {
                start,
                end,
                reach,
                kind,
                parent: open.last().copied(),
            });
            if matches!(kind, Kind::Tag(_)) {
                open.push(nodes.len() - 1);
            }
        }
        Self {
            words,
            nodes,
            pairs,
            escaped_tables: escaped_tables(words, &potholes),
        }
    }

    /// Whether bytes `range` touch source no rule may change. A caret is in a code block, an
    /// HTML block or a table where a letter typed there would be: from its first byte to the end
    /// of its last line (a fence not closed yet runs to the end of the words, so its last line is
    /// the one the DM is typing); and inside inline HTML or a comment.
    fn verbatim(&self, range: &Range<usize>, cell: bool) -> bool {
        let words = self.words;
        let mut inline = self.nodes.iter().filter(|n| n.kind == Kind::Html);
        // The extra parse protects table-like paragraphs, not a cell the
        // original parse already placed in a real table.
        let escaped = if cell {
            &[][..]
        } else {
            self.escaped_tables.as_slice()
        };
        let mut blocks = self
            .nodes
            .iter()
            .filter(|n| n.kind.verbatim(cell))
            .map(|n| n.start..n.end)
            .chain(escaped.iter().cloned());
        if !range.is_empty() {
            let overlaps = |n: Range<usize>| n.start < range.end && range.start < n.end;
            return inline.any(|n| overlaps(n.start..n.end)) || blocks.any(overlaps);
        }
        let at = range.start;
        let line_start = at == 0 || words[..at].ends_with('\n');
        inline.any(|n| n.start < at && at < n.end)
            || blocks.any(|n| n.start <= at && (at < n.end || (at == n.end && !line_start)))
    }

    /// Whether element `b` holds a part of the line `line`: it starts on the line or before it,
    /// and goes on past the line's start.
    const fn holds(b: &Node, line: &Range<usize>) -> bool {
        b.start <= line.end && b.end > line.start
    }

    /// The list item or quote that block `i` is in.
    fn container_around(&self, i: usize) -> Option<usize> {
        let mut at = self.nodes[i].parent;
        while let Some(parent) = at {
            if self.nodes[parent].kind.container() {
                return Some(parent);
            }
            at = self.nodes[parent].parent;
        }
        None
    }

    /// The list item that list item `i` is nested in.
    fn parent_item(&self, i: usize) -> Option<usize> {
        let list = self.nodes[i].parent?;
        let parent = self.nodes[list].parent?;
        (self.nodes[parent].kind == ITEM).then_some(parent)
    }

    /// The innermost list item that holds a part of the line with byte `at`: on an item's
    /// marker line, that item, not its parent.
    fn item_at(&self, at: usize) -> Option<usize> {
        let line = line_start(self.words, at)..line_end(self.words, at);
        self.nodes
            .iter()
            .rposition(|b| b.kind == ITEM && Self::holds(b, &line))
    }

    /// The blanks before list item `i`'s marker on its line; `None` when something else is
    /// there (a quote's `>`, the marker of an item on the same line).
    fn indent(&self, i: usize) -> Option<&'a str> {
        let marker = self.nodes[i].start;
        let indent = &self.words[line_start(self.words, marker)..marker];
        indent.bytes().all(blank).then_some(indent)
    }

    /// The items of list `list`, in order.
    fn items_of(&self, list: usize) -> impl Iterator<Item = usize> + '_ {
        (0..self.nodes.len())
            .filter(move |&i| self.nodes[i].kind == ITEM && self.nodes[i].parent == Some(list))
    }

    /// The byte after list item `i`'s marker (its bullet, or the `.` or `)` after its number).
    fn delimiter(&self, i: usize) -> Option<u8> {
        let bytes = self.words.as_bytes();
        let marker = self.nodes[i].start;
        let digits = bytes[marker..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        bytes.get(marker + digits).copied()
    }

    /// List item `i`'s number and the bytes of its digits, when it is a numbered item.
    fn number(&self, i: usize) -> Option<(u64, Range<usize>)> {
        let marker = self.nodes[i].start;
        let digits = self.words.as_bytes()[marker..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        let number = self.words[marker..marker + digits].parse().ok()?;
        Some((number, marker..marker + digits))
    }

    /// The marks of the line that starts at `line`: those of the innermost list item or quote
    /// (only a quote with `quotes_only`) whose marks are on it, with that block.
    fn line_marks(&self, line: usize, quotes_only: bool) -> Option<(usize, Marks)> {
        let span = line..line_end(self.words, line);
        let mut at = self
            .nodes
            .iter()
            .rposition(|b| b.kind.container() && Self::holds(b, &span));
        while let Some(i) = at {
            let kind = self.nodes[i].kind;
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
        let (words, b) = (self.words, &self.nodes[i]);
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
                .nodes
                .iter()
                .find(|n| matches!(n.kind, Kind::Task(_)) && n.start == gap)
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
            .filter(|&at| self.nodes[at].kind.quote())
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

    /// Where the words of the line that starts at `line` begin: after its list item's or quote's
    /// marks and a heading's `#` marks. No mark key puts marks before them.
    fn words_start(&self, line: usize) -> usize {
        let end = line_end(self.words, line);
        let at = self
            .line_marks(line, false)
            .map_or(line, |(_, marks)| marks.end);
        let heading = self.nodes.iter().any(|b| {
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
}

/// The tables of `words` with a `\` put in before each of `potholes` (the `|` of a
/// `[[target|words]]` link), in bytes of `words`. Without the `\` the `|` is a cell's bar, as
/// Obsidian reads it too, so a table row with such a link has a cell more than its delimiter
/// row and the parse reads the lines as a paragraph; the DM writes `\|` to make it the table
/// Obsidian shows, and a key that wrote marks into those lines would leave them in that table.
/// Empty with no such link: one parse more only for a note that has one (issue 994).
fn escaped_tables(words: &str, potholes: &[usize]) -> Vec<Range<usize>> {
    if potholes.is_empty() {
        return Vec::new();
    }
    let mut escaped = String::with_capacity(words.len() + potholes.len());
    let mut last = 0;
    for &bar in potholes {
        escaped.push_str(&words[last..bar]);
        escaped.push('\\');
        last = bar;
    }
    escaped.push_str(&words[last..]);
    // A byte of the escaped words in the words: the `\` before pothole `k` is at its byte
    // plus `k`, so the escaped bytes of the `\`s rise, and a search finds those before `at`.
    let slashes: Vec<usize> = potholes
        .iter()
        .enumerate()
        .map(|(k, bar)| bar + k)
        .collect();
    let back = |at: usize| at - slashes.partition_point(|&slash| slash < at);
    parse(&escaped)
        .filter(|(event, _)| matches!(event, Event::Start(Tag::Table(_))))
        .map(|(_, range)| {
            let end = range.start + escaped[range.clone()].trim_end().len();
            back(range.start)..back(end)
        })
        .collect()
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
/// What it declares (`Declared`): a new item, a quote's new line, the item gone, the item one
/// level out, or the quote ending before the line.
fn enter(reading: &Reading, selection: Range<usize>) -> Option<(Rewrite, Declared)> {
    let words = reading.words;
    let start = line_start(words, selection.start);
    let end = line_end(words, selection.start);
    if selection.end > end || reading.verbatim(&selection, false) {
        return None;
    }
    let first_marks = |i: usize| {
        let at = reading.nodes[i].start;
        reading.marks(i, &(line_start(words, at)..line_end(words, at)))
    };
    let paragraph = reading
        .nodes
        .iter()
        .find(|p| p.kind == PARAGRAPH && p.start <= selection.start && p.end > start);
    // A later paragraph takes its item's marks. A soft break in the first paragraph
    // keeps the usual rule for the marks on the caret's line.
    let continuation = paragraph.and_then(|p| {
        let item = p.parent?;
        let node = &reading.nodes[item];
        (node.kind == ITEM && node.start < line_start(words, p.start)).then_some(item)
    });
    let (holder, marks) = if let Some(item) = continuation {
        if words[start..selection.start].trim().is_empty() {
            return None;
        }
        (item, first_marks(item)?)
    } else {
        reading.line_marks(start, false)?
    };
    if selection.start < marks.end {
        return None;
    }
    let node = &reading.nodes[holder];
    if continuation.is_none()
        && words[marks.end..selection.start].trim().is_empty()
        && words[selection.end..end].trim().is_empty()
    {
        let (text, declared) = if node.kind.quote() {
            // Keep the item when the quote starts on its marker line.
            let keep = reading.container_around(holder).is_some_and(|outer| {
                reading.nodes[outer].kind == ITEM && reading.nodes[outer].start >= start
            });
            let prefix = if keep { &words[start..node.start] } else { "" };
            (prefix.to_owned(), Declared::QuoteEnds)
        } else if let Some(parent) = reading.parent_item(holder) {
            let lead = first_marks(parent)?.lead;
            let task = marks.task.as_ref().map_or("", |task| &words[task.clone()]);
            (format!("{lead}{task}"), Declared::ItemOut)
        } else {
            (String::new(), Declared::ItemGone)
        };
        let caret = start + text.len();
        return Some(((start..end, text, caret..caret), declared));
    }

    let declared = if node.kind == ITEM {
        Declared::NewItem
    } else if selection.end == end
        && paragraph.is_some_and(|p| p.parent == Some(holder) && p.end > end)
    {
        Declared::SplitQuote
    } else {
        Declared::NewLine
    };
    // An empty marker cannot interrupt a paragraph. Separate the list in the same
    // edit so that a dash cannot turn the paragraph into a heading.
    let next = marks.next(words);
    let (from, text) = if node.kind == ITEM
        && selection.start == marks.end
        && marks.task.is_none()
        && reading
            .nodes
            .iter()
            .any(|p| p.kind == PARAGRAPH && p.parent.is_none() && p.reach == start)
    {
        (
            start,
            format!("\n{}\n{next}", &words[start..selection.start]),
        )
    } else {
        (selection.start, format!("\n{next}"))
    };
    let caret = from + text.len();
    Some(((from..selection.end, text, caret..caret), declared))
}

/// Whether the selection starts in a list item: there Tab and Shift+Tab are the list's keys
/// (`MarkdownKey::Nest`), also where an item cannot go in or out.
pub fn in_list_item(words: &str, selection: Range<usize>) -> bool {
    let at = floor_boundary(words, selection.start.min(selection.end));
    Reading::of(words).item_at(at).is_some()
}

/// Tab (`out` false) or Shift+Tab. The items the selection is on (from the item of its start's
/// line to the item of its end's line, as items of one list) go one level in: the first one's
/// marker lines up with the items already nested in the item above it, or goes one indent
/// deeper (a tab, or blanks to the words of the item above where the note indents with blanks
/// or a tab is too short); everything in the items moves with them. Or they go one level out, to
/// their parent item's indent; the items after them in their list are then theirs. A numbered
/// item that starts a list counts from 1, one that joins a numbered list counts on from it.
/// Not in a quote, not on a line with another item's marker before its own, not changing code,
/// HTML or a comment of several lines, not where a line of the items lacks the first item's
/// indent, and not out of a parent that holds more after the list (that would become the moved
/// item's). The edit holds only the bytes it changes; it
/// declares the outermost list, whose numbers may change.
fn nest(reading: &Reading, selection: &Range<usize>, out: bool) -> Option<(Rewrite, Declared)> {
    let (words, nodes) = (reading.words, &reading.nodes);
    // The items of one list that hold the selection's ends: each end's item, or the item it is in.
    let chain = |at: usize| {
        std::iter::successors(reading.item_at(at), |&i| reading.parent_item(i)).collect::<Vec<_>>()
    };
    // A selection's end item is the item of its last character: a selection that ends at the
    // start of a line holds nothing of that line's item.
    let end = if selection.is_empty() {
        selection.end
    } else {
        words[..selection.end]
            .char_indices()
            .next_back()
            .map_or(selection.start, |(at, _)| at)
    };
    let ends = chain(end);
    let (first, last) = chain(selection.start).into_iter().find_map(|first| {
        ends.iter()
            .find(|&&last| nodes[last].parent == nodes[first].parent)
            .map(|&last| (first, last))
    })?;
    if nodes[last].start < nodes[first].start {
        return None;
    }
    let list = nodes[first].parent?;
    // Not in a quote: its marks would need the indent after them.
    if std::iter::successors(Some(list), |&at| nodes[at].parent).any(|at| nodes[at].kind.quote()) {
        return None;
    }
    let old = reading.indent(first)?;
    // The new indent of the first item's marker, and its new number.
    let (new, number) = if out {
        let parent = reading.parent_item(first)?;
        // What the parent holds after the list would be the last moved item's: no move.
        if nodes[parent].end > nodes[list].end {
            return None;
        }
        // The number after the parent's, as the Reader counts it (from its list's start), where
        // the item joins the parent's list: a numbered parent, the same delimiter. Else 1, for
        // a list of its own.
        let outer: Vec<usize> = reading.items_of(nodes[parent].parent?).collect();
        let number = reading.number(first).map(|(_, digits)| {
            let next = reading
                .number(*outer.first()?)
                .filter(|_| reading.delimiter(parent) == reading.delimiter(first))
                .and_then(|(start, _)| {
                    let index = outer.iter().position(|&i| i == parent)?;
                    reading.number(parent)?;
                    Some(start.saturating_add(index as u64 + 1))
                });
            Some((next.unwrap_or(1), digits))
        });
        let number = number.flatten();
        (reading.indent(parent)?.to_owned(), number)
    } else {
        let above = reading
            .items_of(list)
            .take_while(|&i| nodes[i].start < nodes[first].start)
            .last()?;
        let nested = (0..nodes.len()).rev().find(|&i| {
            nodes[i].parent == Some(above) && matches!(nodes[i].kind, Kind::Tag(TagEnd::List(_)))
        });
        let joined = nested.and_then(|list| {
            let items: Vec<usize> = reading.items_of(list).collect();
            Some((list, *items.first()?, items.len()))
        });
        let new = match joined {
            Some((_, nested_first, _)) => reading.indent(nested_first)?.to_owned(),
            None => {
                let items = line_start(words, nodes[first].start)..line_end(words, nodes[last].end);
                format!("{old}{}", indent_unit(reading, above, &words[items]))
            }
        };
        // The number after the nested list's last item, as the Reader counts it (its start and
        // its count), where the item joins that list: it is the last thing in the item above,
        // with the same delimiter. Else 1, for a list of its own.
        let number = reading.number(first).map(|(_, digits)| {
            let next = joined
                .filter(|&(list, nested_first, _)| {
                    nodes[list].end == nodes[above].end
                        && reading.delimiter(nested_first) == reading.delimiter(first)
                })
                .and_then(|(_, nested_first, count)| {
                    let (start, _) = reading.number(nested_first)?;
                    Some(start.saturating_add(count as u64))
                })
                .unwrap_or(1);
            (next, digits)
        });
        (new, number)
    };
    if new == old {
        return None;
    }
    let moved = line_start(words, nodes[first].start)..line_end(words, nodes[last].end);
    // The outermost list: the items whose numbers the move changes are in it.
    let outer = std::iter::successors(Some(list), |&at| nodes[at].parent)
        .filter(|&at| matches!(nodes[at].kind, Kind::Tag(TagEnd::List(_))))
        .last()?;
    let outer = line_start(words, nodes[outer].start)..line_end(words, nodes[outer].end);
    // A number with more or fewer digits moves its item's words: the lines the item holds keep
    // their place under them, blanks added or taken after their indent.
    let wider = number.as_ref().map_or(0, |(number, digits)| {
        number.to_string().len() as isize - digits.len() as isize
    });
    // Going out, the items after the moved ones in their list become the last one's. Going
    // out alone with a wider or narrower number, they keep their place under its words. Where
    // they start a list of their own (no list of their marker ends it), a numbered list of
    // them starts at 1: one
    // that starts at another number could not start under its words.
    let after_it = out && first == last && wider != 0;
    let restart = out
        .then(|| {
            reading
                .items_of(list)
                .find(|&i| nodes[i].start > nodes[last].start)
        })
        .flatten()
        .filter(|&next| {
            !(0..nodes.len()).any(|i| {
                nodes[i].parent == Some(last)
                    && matches!(nodes[i].kind, Kind::Tag(TagEnd::List(_)))
                    && nodes[i].end == nodes[last].end
                    && reading
                        .items_of(i)
                        .next()
                        .is_some_and(|item| reading.delimiter(item) == reading.delimiter(next))
            })
        })
        .and_then(|i| {
            let (number, digits) = reading.number(i)?;
            (number != 1).then_some((i, digits))
        });
    let through = [
        Some(moved.end),
        after_it.then(|| line_end(words, nodes[list].end)),
        restart
            .as_ref()
            .map(|(i, _)| line_end(words, nodes[*i].end)),
    ]
    .into_iter()
    .flatten()
    .max()
    .unwrap_or(moved.end);
    // The blanks a line's indent gains (or loses) for the numbers' change of width.
    let gains = |at: usize| {
        let mut gains = 0;
        if (nodes[first].start < at && at < nodes[first].end) || (after_it && at > moved.end) {
            gains += wider;
        }
        if let Some((i, digits)) = &restart
            && nodes[*i].start < at
            && at < nodes[*i].end
        {
            gains += 1 - digits.len() as isize;
        }
        gains
    };
    // A wider first number can push the words past a tab stop. A restarted number only
    // shrinks, so the lines under it need no extra room for that number.
    let words_at = number.as_ref().map_or(0, |(n, digits)| {
        let gap = &words[digits.end + 1..];
        let len = gap.bytes().take_while(|&b| blank(b)).count();
        column(&format!("{new}{n}.{}", or_space(&gap[..len])))
    });
    // The edits, in order: each line of the items takes the new indent in place of the old
    // one, with the blanks it gains; the first item's number; the restarted item's. A line of
    // the items without the old indent (a lazy line, a child indented another way) would leave
    // its place in the items: no move. Nor where a tab after the indent would stop at another
    // column relative to the line's start.
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let mut at = moved.start;
    while at <= through {
        let end = line_end(words, at);
        let held = at > moved.end;
        let gains = gains(at);
        if !words[at..end].trim().is_empty() && (!held || gains != 0) {
            // A following line stays in place. Its tabs can span the first item's indent
            // even when that indent is written with spaces.
            let prefix = if words[at..end].starts_with(old) {
                old
            } else if held && words[at..end].starts_with('\t') {
                ""
            } else {
                return None;
            };
            let (mut from, mut to) = (
                at + prefix.len(),
                if held { prefix.to_owned() } else { new.clone() },
            );
            let rest = &words[from..end];
            let tabs_reach = gains != 0 && rest.starts_with('\t') && {
                let len = rest.bytes().take_while(|&b| blank(b)).count();
                column(&format!("{to}{}", &rest[..len])) >= words_at
            };
            if gains > 0 && !tabs_reach {
                to.push_str(&" ".repeat(gains as usize));
            } else if gains < 0 {
                from += words[from..end]
                    .bytes()
                    .take(gains.unsigned_abs())
                    .take_while(|&b| b == b' ')
                    .count();
            }
            if !tabs_reach
                && column(&words[at..from]) % 4 != column(&to) % 4
                && words[from..end].contains('\t')
            {
                return None;
            }
            if words[at..from] != to {
                edits.push((at..from, to));
            }
        }
        if at == moved.start
            && let Some((number, digits)) = &number
        {
            edits.push((digits.clone(), number.to_string()));
        }
        if let Some((_, digits)) = &restart
            && (at..end).contains(&digits.start)
        {
            edits.push((digits.clone(), "1".to_owned()));
        }
        at = end + 1;
    }
    // Check only the changed indents and numbers. A following item's number can restart
    // before a comment without changing any byte of it. The edits are in source order,
    // so each protected range needs just one binary search, even where ranges overlap.
    let blocks = nodes
        .iter()
        .filter(|node| matches!(node.kind, Kind::Tag(TagEnd::CodeBlock | TagEnd::HtmlBlock)))
        // A block owns its first line's indent too, but not an item marker before it.
        .map(|node| {
            let start = line_start(words, node.start);
            if words[start..node.start].bytes().all(blank) {
                start..node.end
            } else {
                node.start..node.end
            }
        });
    let inline = nodes
        .iter()
        .filter(|node| node.kind == Kind::Html)
        .map(|node| node.start..node.end)
        .chain(super::comments::comments(words))
        .filter(|range| words[range.clone()].contains('\n'));
    for range in blocks.chain(inline) {
        let first =
            edits.partition_point(|(edit, _)| edit.start < range.start && edit.end <= range.start);
        if edits
            .get(first)
            .is_some_and(|(edit, _)| edit.start < range.end)
        {
            return None;
        }
    }
    // The edit holds the changed bytes only, so a selection elsewhere in the list stays.
    let range = edits.first()?.0.start..edits.last()?.0.end;
    let mut text = String::new();
    let mut from = range.start;
    for (edit, with) in &edits {
        text.push_str(&words[from..edit.start]);
        text.push_str(with);
        from = edit.end;
    }
    text.push_str(&words[from..range.end]);
    if text == words[range.clone()] {
        return None;
    }
    // A byte of the words before in the words after: one inside an indent goes after the new
    // one, one inside a number after the new number, but at its start before it. A selection's
    // end at the start of an indent stays before it: the line is not in the selection.
    let map = |p: usize, end: bool| {
        let mut delta = 0_isize;
        for (edit, with) in &edits {
            if p < edit.start {
                break;
            }
            let start = (edit.start as isize + delta) as usize;
            if p <= edit.end {
                return if p == edit.start
                    && (end || (edit.start != edit.end && words.as_bytes()[p].is_ascii_digit()))
                {
                    start
                } else {
                    start + with.len()
                };
            }
            delta += with.len() as isize - edit.len() as isize;
        }
        (p as isize + delta) as usize
    };
    let after = map(selection.start, false)..map(selection.end, !selection.is_empty());
    Some((
        (range, text, after),
        Declared::Nest {
            moved,
            out,
            list: outer,
        },
    ))
}

/// The column after `blanks` at a line's start, a tab stopping at the next multiple of 4.
fn column(blanks: &str) -> usize {
    blanks
        .chars()
        .fold(0, |at, c| if c == '\t' { at / 4 * 4 + 4 } else { at + 1 })
}

/// One indent deeper than list item `above`, for `items` nested under it with no list there yet:
/// blanks to the words of `above`; a tab where a line of the items is indented with one, or
/// where `above`'s list nests its items with tabs (a list that nests none follows the note's
/// nested items), but not where a tab is too short to reach those words.
fn indent_unit(reading: &Reading, above: usize, items: &str) -> String {
    let (words, nodes) = (reading.words, &reading.nodes);
    let marker = nodes[above].start;
    let bytes = words.as_bytes();
    let mut text = marker;
    while text < bytes.len() && !blank(bytes[text]) && bytes[text] != b'\n' {
        text += 1;
    }
    while text < bytes.len() && blank(bytes[text]) {
        text += 1;
    }
    let width = text - marker;
    // A tab after `above`'s indent that stops short of its words is too short.
    let lead = reading.indent(above).unwrap_or_default();
    let short = column(&format!("{lead}\t")) < column(lead) + width;
    // How the lists nest: as `above`'s outermost list's nested items do, else as the note's.
    let outer = std::iter::successors(nodes[above].parent, |&at| nodes[at].parent)
        .filter(|&at| matches!(nodes[at].kind, Kind::Tag(TagEnd::List(_))))
        .last()
        .map_or(0..words.len(), |list| nodes[list].start..nodes[list].end);
    let nested = |within: Range<usize>| {
        (0..nodes.len())
            .filter(|&i| nodes[i].kind == ITEM && within.contains(&nodes[i].start))
            .filter(|&i| reading.parent_item(i).is_some())
            .filter_map(|i| reading.indent(i).filter(|indent| !indent.is_empty()))
            .map(|indent| !indent.contains('\t'))
            .next()
    };
    // A line of the moved items indented with a tab keeps its place only under a tab.
    let tabbed = items.lines().skip(1).any(|line| {
        line.chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .any(|c| c == '\t')
    });
    let blanks = !tabbed
        && nested(outer)
            .or_else(|| nested(0..words.len()))
            .unwrap_or(true);
    if blanks || short || words[marker..text].contains('\t') {
        " ".repeat(width)
    } else {
        "\t".to_owned()
    }
}

/// Ctrl+B (`mark` 2) or Ctrl+I (1) on the selection (`toggle_marks`). The key acts only where
/// pressing it again gives back the words (`toggle_marks` on its result), so twice is always
/// the words before.
fn toggle(
    reading: &Reading,
    selection: Range<usize>,
    mark: usize,
    cell: bool,
) -> Option<(Rewrite, Declared)> {
    let words = reading.words;
    let ((range, text, after), declared) = toggle_marks(reading, selection, mark, cell)?;
    let mut new = words.to_owned();
    new.replace_range(range.clone(), &text);
    let reading_after = Reading::of(&new);
    let ((back_range, back_text, _), _) = toggle_marks(&reading_after, after.clone(), mark, cell)?;
    let mut back = new.clone();
    back.replace_range(back_range, &back_text);
    if back != words {
        return None;
    }
    Some(((range, text, after), declared))
}

/// Whether the caret at `at` is on a line of stars alone (after its quote marks), touching them.
fn on_stars(reading: &Reading, at: usize) -> bool {
    let words = reading.words;
    star_line(reading, at) && (words[..at].ends_with('*') || words[at..].starts_with('*'))
}

/// The marks' edit for `toggle` (`*` runs, see `wrapped`).
fn toggle_marks(
    reading: &Reading,
    selection: Range<usize>,
    mark: usize,
    cell: bool,
) -> Option<(Rewrite, Declared)> {
    let words = reading.words;
    if reading.verbatim(&selection, cell) {
        return None;
    }
    if selection.is_empty() {
        // A line of stars alone is a rule or an empty item to the parse, and the keys' own
        // pairs make such lines (`****` on an empty line): with the caret on those stars, the
        // key acts on them as anywhere.
        let stars = on_stars(reading, selection.start);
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
        let declared = Declared::Style {
            before: a..b,
            after: a - mark..b - mark,
            strong: mark == 2,
            on: false,
        };
        Some(((a - mark..b + mark, inner.to_owned(), ends(&map)), declared))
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
        let declared = Declared::Style {
            before: a..b,
            after: a + mark..b + mark,
            strong: mark == 2,
            on: true,
        };
        Some((
            (a..b, format!("{marks}{inner}{marks}"), ends(&map)),
            declared,
        ))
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
fn pair(reading: &Reading, at: usize, mark: usize, stars: bool) -> Option<(Rewrite, Declared)> {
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
        Some((
            (at - mark..at + mark, String::new(), caret..caret),
            Declared::Pair,
        ))
    } else {
        let caret = at + mark;
        Some(((at..at, "*".repeat(2 * mark), caret..caret), Declared::Pair))
    }
}

/// A URL pasted over selected words, as the rule proposes it (`link_over`): its one edit, the
/// URL the link must go to, and the bytes of the link's label in the words after the edit. The
/// editor makes the edit only where the Reader draws that one link (`KeyReader::accepts_link`).
#[derive(Clone, Debug)]
pub struct LinkProposal {
    pub edit: Replacement,
    pub url: String,
    pub label: Range<usize>,
}

/// A URL pasted over selected words: the words become a link to it, `[words](url)`, as one
/// edit, the caret after the link. `None` (the paste then puts the text in as it is) when nothing
/// is selected, the selection runs over a line break or touches source no rule may change (code,
/// HTML, a table, a comment), or the pasted text is not one address the Reader follows
/// (`super::web_link`). A URL with a bracket in it goes in angle brackets, so the link ends where
/// the URL does. The Reader still has the last word: a label that the words cut short, or a link
/// inside another, is refused there.
pub fn link_over(
    words: &str,
    selection: Range<usize>,
    reversed: bool,
    pasted: &str,
) -> Option<LinkProposal> {
    let end = floor_boundary(words, selection.end.max(selection.start));
    let range = floor_boundary(words, selection.start.min(selection.end)).min(end)..end;
    let url = pasted.trim();
    let selected = &words[range.clone()];
    let in_comment = || {
        super::comments::comments(words)
            .iter()
            .any(|comment| comment.start < range.end && range.start < comment.end)
    };
    if range.is_empty()
        || !super::web_link(url)
        || url
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '<' || c == '>')
        || selected.contains(['\n', '\r'])
        || Reading::of(words).verbatim(&range, false)
        || in_comment()
    {
        return None;
    }
    let target = if url.contains(['(', ')']) {
        format!("<{url}>")
    } else {
        url.to_owned()
    };
    let text = format!("[{selected}]({target})");
    let caret = range.start + text.len();
    let label = range.start + 1..range.start + 1 + selected.len();
    Some(LinkProposal {
        edit: Replacement {
            before: Selection::of(range.clone(), reversed),
            after: Selection::of(caret..caret, false),
            range,
            text,
        },
        url: url.to_owned(),
        label,
    })
}

#[cfg(any(test, feature = "test-support"))]
pub mod samples;
#[cfg(test)]
mod tests;
