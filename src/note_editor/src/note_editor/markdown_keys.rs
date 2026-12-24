//! The keys that rewrite Markdown around the selection. Each rule is a function of the words and
//! the selection. The editor makes the edit only where the Reader agrees (`reader`).
use super::history::Edit;
use super::projection::Marks as Inline;
use super::reader::{EMPHASIS, STRONG, applied, read, same};
use super::{
    Selection, callout::callout, common, floor_boundary, is_block, line_end, line_start, parse,
};
use pulldown_cmark::{Event, Tag, TagEnd};
use std::collections::{HashMap, HashSet};
use std::iter::successors;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkdownKey {
    Enter,
    Strong,
    Emphasis,
    Nest,
    Unnest,
    /// Backspace at the first letter of a heading, a quote or an item. The caret chooses only the
    /// line.
    Unmark,
    /// The selected lines are headings of this level. `0`: the innermost mark around them goes.
    Level(u8),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Declared {
    /// Enter in a list item with words: a new item after it in the same list.
    NewItem,
    /// The item goes: its words and its own items stay, one level further out. `restarts`: the
    /// items after it begin again with their own number.
    ItemGone {
        restarts: bool,
    },
    TaskGone,
    /// Each heading is a paragraph, or the item that its words look like.
    HeadingGone,
    /// Each line is a heading of this level.
    Heading(u8),
    /// The quote in the bytes `inside` goes, with the `mark` of a callout. What it holds stays.
    QuoteGone {
        inside: Range<usize>,
        mark: Range<usize>,
    },
    /// Enter on an empty nested item: it follows its parent item.
    ItemOut,
    /// Enter in a quote: a new line, or the end of the quote.
    QuoteLine,
    /// The words `before` the edit are the words `after` it, with the key's `style` on or off. A
    /// second `typed` mark can make another style of the first, or none.
    Style {
        before: Range<usize>,
        after: Range<usize>,
        style: usize,
        on: bool,
        typed: bool,
    },
    /// The words `own` are new, in the style `stars`.
    Words {
        own: Range<usize>,
        stars: usize,
    },
    /// The mark at each end of the edit shows as a letter.
    Letters,
    /// The words of the edit are one link to this address.
    Link(String),
    /// Two marks with nothing between them, which show as letters.
    Pair,
    /// Tab or Shift+Tab: the items in the bytes `moved` are one level deeper or further out. Going
    /// `out`, the last one takes the next items of its list as its own.
    Nest {
        moved: Range<usize>,
        out: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Proposal {
    pub edit: Edit,
    pub declared: Declared,
}

pub fn markdown_key(
    key: MarkdownKey,
    words: &str,
    selection: Range<usize>,
    reversed: bool,
) -> Option<Proposal> {
    let selection = Selection::of(selection, reversed).clipped(words);
    propose(key, words, selection, None)
}

pub(super) fn propose(
    key: MarkdownKey,
    words: &str,
    before: Selection,
    cell: Option<Range<usize>>,
) -> Option<Proposal> {
    let selection = before.range();
    let style = matches!(key, MarkdownKey::Strong | MarkdownKey::Emphasis);
    if let Some(cell) = &cell
        && (!style || selection.start < cell.start || selection.end > cell.end)
    {
        return None;
    }
    let reading = Reading::of(words);
    let ((range, text, after), declared) = match key {
        MarkdownKey::Enter => enter(&reading, selection)?,
        MarkdownKey::Strong => toggle(&reading, selection, STRONG, cell.is_some())?,
        MarkdownKey::Emphasis => toggle(&reading, selection, EMPHASIS, cell.is_some())?,
        MarkdownKey::Nest => nest(&reading, selection, false)?,
        MarkdownKey::Unnest => nest(&reading, selection, true)?,
        MarkdownKey::Unmark => match reading.marked(selection.start)? {
            i if reading.nodes[i].kind.quote() => unquote(&reading, i)?,
            i if reading.nodes[i].kind == ITEM => unmark(&reading, selection.start)?,
            i => {
                let words = title(&reading, i).start;
                unhead(&reading, &[i], &(words..words))?
            }
        },
        MarkdownKey::Level(0) => {
            let headings = headings(&reading, &selection);
            plain(&reading, selection.clone())
                .or_else(|| unhead(&reading, &headings, &selection))?
        }
        MarkdownKey::Level(level) => head(&reading, &selection, level)?,
    };
    if cell.is_some_and(|cell| range.start < cell.start || range.end > cell.end) {
        return None;
    }
    Some(Proposal {
        edit: Edit::alone(range, text, before, Selection::of(after, before.reversed())),
        declared,
    })
}

/// `range`, grown to hold both marks of an inline pair or neither, table rows whole, and HTML
/// blocks and each of `wholes` whole.
pub fn select_drawn(words: &str, range: Range<usize>, wholes: &[Range<usize>]) -> Range<usize> {
    let mut range = Selection::of(range, false).clipped(words).range();
    if range.is_empty() {
        return range;
    }
    let inline = Inline::read(words, None);
    let mut blocks = [wholes, &inline.unlabelled].concat();
    for (event, block) in parse(words) {
        let text = words[block.clone()].trim_end();
        match event {
            Event::Start(Tag::HtmlBlock) => blocks.push(block.start..block.start + text.len()),
            Event::Code(_) if text.contains('\n') => blocks.push(block),
            Event::Start(Tag::Table(_)) => {
                let mut start = block.start;
                for row in text.split('\n') {
                    blocks.push(start..start + row.len());
                    start += row.len() + 1;
                }
            }
            _ => {}
        }
    }
    let inside = |at: usize, block: &Range<usize>| block.start < at && at < block.end;
    loop {
        let before = range.clone();
        for pair in &inline.pairs {
            let (outer, inner) = (&pair.outer, &pair.inner);
            let meets = |mark: Range<usize>| mark.start < range.end && range.start < mark.end;
            if meets(outer.start..inner.start) || meets(inner.end..outer.end) {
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
        if range == before {
            return range;
        }
    }
}

type Rewrite = (Range<usize>, String, Range<usize>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Tag(TagEnd),
    Html,
    Task,
}

const ITEM: Kind = Kind::Tag(TagEnd::Item);
const PARAGRAPH: Kind = Kind::Tag(TagEnd::Paragraph);

impl Kind {
    const fn quote(self) -> bool {
        matches!(self, Self::Tag(TagEnd::BlockQuote(_)))
    }

    const fn heading(self) -> bool {
        matches!(self, Self::Tag(TagEnd::Heading(_)))
    }

    const fn list(self) -> bool {
        matches!(self, Self::Tag(TagEnd::List(_)))
    }

    fn container(self) -> bool {
        self == ITEM || self.quote()
    }
}

#[derive(Clone, Debug)]
struct Node {
    start: usize,
    end: usize,
    kind: Kind,
    parent: Option<usize>,
}

/// The number of an item: its place, its list, the one in the file and the one that the note shows.
struct Number {
    digits: Range<usize>,
    list: Option<usize>,
    number: u64,
    shown: u64,
}

struct Marks {
    end: usize,
    lead: String,
    task: Option<Range<usize>>,
}

struct Reading<'a> {
    words: &'a str,
    nodes: Vec<Node>,
}

impl<'a> Reading<'a> {
    fn of(words: &'a str) -> Self {
        let mut nodes: Vec<Node> = Vec::new();
        let mut open = Vec::new();
        for (event, range) in parse(words) {
            let kind = match event {
                Event::Start(tag) if is_block(&tag) => Kind::Tag(tag.to_end()),
                Event::Start(_) => {
                    open.push(None);
                    continue;
                }
                Event::End(_) => {
                    open.pop();
                    continue;
                }
                Event::InlineHtml(_) => Kind::Html,
                Event::TaskListMarker(_) => Kind::Task,
                _ => continue,
            };
            // The parse can start an item or a quote at the blanks and marks before its own.
            let raw = &words[range.clone()];
            let lead = match kind {
                ITEM => raw.trim_start_matches([' ', '\t', '\n', '>']),
                _ if kind.quote() => raw.trim_start_matches([' ', '\t', '\n']),
                _ => raw,
            };
            let start = range.end - lead.len();
            nodes.push(Node {
                start,
                end: start.max(range.start + raw.trim_end().len()),
                kind,
                parent: open.iter().rev().find_map(|&node| node),
            });
            if matches!(kind, Kind::Tag(_)) {
                open.push(Some(nodes.len() - 1));
            }
        }
        Self { words, nodes }
    }

    fn line(&self, at: usize) -> Range<usize> {
        line_start(self.words, at)..line_end(self.words, at)
    }

    fn verbatim(&self, range: &Range<usize>, cell: bool) -> bool {
        let line_start = line_start(self.words, range.start) == range.start;
        self.nodes.iter().any(|n| {
            let block = match n.kind {
                Kind::Html => false,
                Kind::Tag(TagEnd::CodeBlock | TagEnd::HtmlBlock) => true,
                Kind::Tag(TagEnd::Table) if !cell => true,
                _ => return false,
            };
            let at = range.start;
            if !range.is_empty() {
                n.start < range.end && at < n.end
            } else if block {
                n.start <= at && (at < n.end || (at == n.end && !line_start))
            } else {
                n.start < at && at < n.end
            }
        })
    }

    fn around(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        successors(self.nodes[i].parent, |&at| self.nodes[at].parent)
    }

    fn parent_item(&self, i: usize) -> Option<usize> {
        let parent = self.nodes[self.nodes[i].parent?].parent?;
        (self.nodes[parent].kind == ITEM).then_some(parent)
    }

    fn holder(&self, line: &Range<usize>, wanted: fn(Kind) -> bool) -> Option<usize> {
        self.nodes
            .iter()
            .rposition(|b| wanted(b.kind) && b.start <= line.end && b.end > line.start)
    }

    /// The innermost heading, quote or item that starts on the line of `at`.
    fn marked(&self, at: usize) -> Option<usize> {
        let line = self.line(at);
        self.nodes.iter().rposition(|n| {
            (n.kind.container() || n.kind.heading()) && (line.start..=line.end).contains(&n.start)
        })
    }

    /// The same, or else the quote or the item that the line goes on in.
    fn mark_around(&self, at: usize) -> Option<usize> {
        let around = || self.holder(&self.line(at), Kind::container);
        self.marked(at).or_else(around)
    }

    fn item_at(&self, at: usize) -> Option<usize> {
        self.holder(&self.line(at), |kind| kind == ITEM)
    }

    /// What stands before the marker of item `i`: blanks and the marks of a quote.
    fn indent(&self, i: usize) -> Option<&'a str> {
        let marker = self.nodes[i].start;
        let indent = &self.words[line_start(self.words, marker)..marker];
        after_indent(indent).is_empty().then_some(indent)
    }

    fn items_of(&self, list: usize) -> Vec<usize> {
        (0..self.nodes.len())
            .filter(|&i| self.nodes[i].kind == ITEM && self.nodes[i].parent == Some(list))
            .collect()
    }

    fn nested_list(&self, i: usize) -> Option<usize> {
        self.nodes
            .iter()
            .rposition(|node| node.parent == Some(i) && node.kind.list())
    }

    fn number(&self, i: usize) -> Option<(u64, Range<usize>, u8)> {
        let marker = self.nodes[i].start;
        let rest = &self.words[marker..];
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let number = rest[..digits].parse().ok()?;
        Some((
            number,
            marker..marker + digits,
            *rest.as_bytes().get(digits)?,
        ))
    }

    /// The digits of the item after `i` in its list, and the number that the note shows there.
    fn next_number(&self, i: usize) -> Option<(Range<usize>, String)> {
        let items = self.items_of(self.nodes[i].parent?);
        let next = items.iter().position(|&item| item == i)? + 1;
        let start = self.nodes[*items.get(next)?].start;
        let mut numbers = self.numbers().into_iter();
        let next = numbers.find(|next| next.digits.start == start)?;
        Some((next.digits, next.shown.to_string()))
    }

    /// The items that have a number, in their order.
    fn numbers(&self) -> Vec<Number> {
        let mut lists = HashMap::new();
        let items = self.nodes.iter().enumerate();
        let items = items.filter(|(_, node)| node.kind == ITEM);
        let numbers = items.filter_map(|(i, node)| {
            let (number, digits, _) = self.number(i)?;
            let next = lists.entry(node.parent).or_insert(number);
            let shown = *next;
            *next = next.saturating_add(1);
            Some(Number {
                digits,
                list: node.parent,
                number,
                shown,
            })
        });
        numbers.collect()
    }

    fn line_marks(&self, line: Range<usize>) -> Option<(usize, Marks)> {
        let first = self.holder(&line, Kind::container)?;
        std::iter::once(first)
            .chain(
                self.around(first)
                    .filter(|&i| self.nodes[i].kind.container()),
            )
            .find_map(|i| Some((i, self.marks(i, &line)?)))
    }

    fn marks(&self, i: usize, line: &Range<usize>) -> Option<Marks> {
        let (words, node) = (self.words, &self.nodes[i]);
        let on_line = line.start <= node.start && node.start < line.end;
        let past_blanks = |at: usize| {
            let rest = &words[at..line.end];
            line.end - rest.trim_start_matches([' ', '\t']).len()
        };
        if node.kind == ITEM {
            if !on_line {
                return None;
            }
            let (next, after) = match self.number(i) {
                Some((number, digits, mark)) => (
                    format!("{}{}", number.saturating_add(1), char::from(mark)),
                    digits.end + 1,
                ),
                None => (words[node.start..=node.start].to_owned(), node.start + 1),
            };
            let gap = past_blanks(after);
            let task = self
                .nodes
                .iter()
                .find(|n| n.kind == Kind::Task && n.start == gap);
            let task = task.map(|task| task.start..past_blanks(task.end));
            let before = as_blanks(&words[line.start..node.start]);
            return Some(Marks {
                end: task.as_ref().map_or(gap, |task| task.end),
                lead: format!("{before}{next}{}", or_space(&words[after..gap])),
                task,
            });
        }
        let mark = if on_line {
            node.start
        } else {
            let outer = self.around(i).filter(|&at| self.nodes[at].kind.quote());
            let mut mark = past_blanks(line.start);
            for _ in outer {
                words[mark..line.end].starts_with('>').then_some(())?;
                mark = past_blanks(mark + 1);
            }
            words[mark..line.end].starts_with('>').then_some(mark)?
        };
        let spaced = words[mark + 1..line.end].starts_with([' ', '\t']);
        let end = mark + 1 + usize::from(spaced);
        Some(Marks {
            end,
            lead: as_blanks(&words[line.start..end]),
            task: None,
        })
    }

    fn words_start(&self, at: usize) -> usize {
        let line = self.line(at);
        let marks = self.line_marks(line.clone());
        let start = marks.map_or(line.start, |(_, marks)| marks.end);
        let heading = self
            .nodes
            .iter()
            .any(|b| b.kind.heading() && (line.start..=line.end).contains(&b.start));
        let rest = self.words[start..line.end].trim_start_matches([' ', '\t']);
        let title = rest.trim_start_matches('#');
        if heading
            && title.len() < rest.len()
            && (title.is_empty() || title.starts_with([' ', '\t']))
        {
            line.end - title.trim_start_matches([' ', '\t']).len()
        } else {
            start
        }
    }
}

fn as_blanks(lead: &str) -> String {
    lead.replace(|c| !matches!(c, ' ' | '\t' | '>'), " ")
}

const fn or_space(blanks: &str) -> &str {
    if blanks.is_empty() { " " } else { blanks }
}

fn enter(reading: &Reading, selection: Range<usize>) -> Option<(Rewrite, Declared)> {
    let (words, nodes) = (reading.words, &reading.nodes);
    let Range { start, end } = reading.line(selection.start);
    if selection.end > end || reading.verbatim(&selection, false) {
        return None;
    }
    let first_marks = |i: usize| reading.marks(i, &reading.line(nodes[i].start));
    let mut paragraphs = nodes.iter().filter(|p| p.kind == PARAGRAPH);
    let paragraph = paragraphs.find(|p| p.start <= selection.start && p.end > start);
    let later = paragraph.and_then(|p| {
        let item = p.parent.filter(|&item| nodes[item].kind == ITEM)?;
        (nodes[item].start < line_start(words, p.start)).then_some(item)
    });
    let (holder, marks) = match later {
        Some(_) if words[start..selection.start].trim().is_empty() => return None,
        Some(item) => (item, first_marks(item)?),
        None => reading.line_marks(start..end)?,
    };
    if selection.start < marks.end {
        return None;
    }
    let node = &nodes[holder];
    let empty = |range: Range<usize>| words[range].trim().is_empty();
    if later.is_none() && empty(marks.end..selection.start) && empty(selection.end..end) {
        if let Some(parent) = reading.parent_item(holder).filter(|_| node.kind == ITEM) {
            let task = marks.task.map_or("", |task| &words[task]);
            let text = first_marks(parent)?.lead + task;
            let caret = start + text.len();
            return Some(((start..end, text, caret..caret), Declared::ItemOut));
        }
        let mut outer = reading
            .around(holder)
            .filter(|&i| nodes[i].kind.container());
        let outer = outer.next().map(|i| &nodes[i]);
        // A quote that starts on its item's marker line leaves the item.
        if node.kind.quote() && outer.is_some_and(|item| item.kind == ITEM && item.start >= start) {
            let (text, caret) = (words[start..node.start].to_owned(), node.start);
            return Some(((start..end, text, caret..caret), Declared::QuoteLine));
        }
        let (quote, declared) = match node.kind {
            ITEM => (
                quote_marks(&words[start..node.start]),
                Declared::ItemGone { restarts: true },
            ),
            _ => ("", Declared::QuoteLine),
        };
        return Some((plain_lines(words, start..end, quote, ""), declared));
    }
    let task = marks.task.as_ref();
    let task = task.map(|task| format!("[ ]{}", or_space(&words[task.start + 3..task.end])));
    let next = format!("\n{}{}", marks.lead, task.unwrap_or_default());
    // An empty marker right under a paragraph would make it a heading.
    let under_words = node.kind == ITEM
        && selection.start == marks.end
        && marks.task.is_none()
        && nodes.iter().any(|p| {
            p.kind == PARAGRAPH && p.parent.is_none() && line_end(words, p.end) + 1 == start
        });
    let (from, text) = if under_words {
        (start, format!("\n{}{next}", &words[start..selection.start]))
    } else {
        (selection.start, next)
    };
    let caret = from + text.len();
    let declared = if node.kind == ITEM {
        Declared::NewItem
    } else {
        Declared::QuoteLine
    };
    Some(((from..selection.end, text, caret..caret), declared))
}

/// The marks of the quote around a list item, from what stands before its marker.
fn quote_marks(lead: &str) -> &str {
    let end = lead.rfind('>').map_or(0, |at| at + 1);
    &lead[..end + usize::from(lead[end..].starts_with(' ') && end > 0)]
}

/// The line without the blanks and the marks of a quote at its start.
pub(super) fn after_indent(line: &str) -> &str {
    line.trim_start_matches([' ', '\t', '>'])
}

/// Whether the line at `at` holds no words. The marks of a quote are no words.
pub(super) fn bare_line(words: &str, at: usize) -> bool {
    after_indent(&words[line_start(words, at)..line_end(words, at)]).is_empty()
}

/// Puts `text` after `lead` in place of whole `lines`, with the caret before it. A blank line parts
/// it from the words above and below, which would take it in. The mark of an item in `lead` parts it
/// from the words above.
pub(super) fn plain_lines(words: &str, lines: Range<usize>, lead: &str, text: &str) -> Rewrite {
    let blank = as_blanks(lead);
    let blank = blank.trim_end();
    let marked = !after_indent(lead).is_empty();
    let (mut lead, mut trail) = (lead.to_owned(), String::new());
    if lines.start > 0 && !marked && !bare_line(words, lines.start - 1) {
        lead.insert_str(0, &format!("{blank}\n"));
    }
    if lines.end < words.len() && !bare_line(words, lines.end + 1) {
        trail = format!("\n{blank}");
    }
    let caret = lines.start + lead.len();
    (lines, format!("{lead}{text}{trail}"), caret..caret)
}

/// The ends of the innermost mark on the line of `at`: the first letter after it is there. The title
/// of a callout starts after the `[!kind]`.
pub(super) fn mark_ends(words: &str, at: usize) -> Vec<usize> {
    let reading = Reading::of(words);
    let Some(i) = reading.marked(at) else {
        return Vec::new();
    };
    let (node, line) = (&reading.nodes[i], reading.line(at));
    if node.kind.heading() {
        let raw = &words[node.start..line.end];
        return vec![line.end - raw.trim_start_matches('#').len()];
    }
    let mark = reading.marks(i, &line).map(|marks| marks.end);
    let title = node.kind.quote().then(|| callout_mark(&reading, i).end);
    let title = title.filter(|&title| title < line.end);
    mark.into_iter().chain(title).collect()
}

/// The `[!kind]` of the callout `i` with the blanks after it, or nothing.
fn callout_mark(reading: &Reading, i: usize) -> Range<usize> {
    let node = &reading.nodes[i];
    let mark = callout(&reading.words[node.start..node.end]).map_or(0..0, |callout| {
        let title = callout.title.map_or(callout.line_end, |title| title.start);
        callout.marker.start..title
    });
    node.start + mark.start..node.start + mark.end
}

/// The words of heading `i`, without its marks or the line under it.
fn title(reading: &Reading, i: usize) -> Range<usize> {
    let node = &reading.nodes[i];
    let raw = &reading.words[node.start..node.end];
    if let Some((title, _)) = raw.rsplit_once('\n') {
        return node.start..node.start + title.len();
    }
    let title = raw.trim_start_matches('#');
    let marks = raw.len() - title.len();
    let bare = title.trim_end_matches('#');
    let closed = bare.is_empty() || bare.ends_with([' ', '\t']);
    let title = if closed { bare } else { title }.trim_end_matches([' ', '\t']);
    let words = title.trim_start_matches([' ', '\t']);
    let end = node.start + marks + title.len();
    end - words.len()..end
}

/// Bytes of the note, in their order, and what goes in their place.
type Cuts = Vec<(Range<usize>, String)>;

/// All `cuts` as one. The selection stays at its letters.
fn rewrite(words: &str, cuts: &Cuts, selection: &Range<usize>) -> Option<Rewrite> {
    let range = cuts.first()?.0.start..cuts.last()?.0.end;
    let (mut text, mut at) = (String::new(), range.start);
    for (cut, new) in cuts {
        text = text + &words[at..cut.start] + new;
        at = cut.end;
    }
    let place = |at: usize| {
        let before = cuts.iter().take_while(|(cut, _)| cut.start <= at);
        before.fold(at, |to, (cut, new)| {
            to + new.len() - (cut.end.min(at) - cut.start)
        })
    };
    Some((range, text, place(selection.start)..place(selection.end)))
}

/// Takes the marks of these `headings`, or the lines under them. A blank line parts each one from
/// the words above and below, which would take it in.
fn unhead(
    reading: &Reading,
    headings: &[usize],
    selection: &Range<usize>,
) -> Option<(Rewrite, Declared)> {
    let words = reading.words;
    let lines = |i: usize| {
        let node = &reading.nodes[i];
        line_start(words, node.start)..line_end(words, node.end)
    };
    let lead = |i: usize| &words[lines(i).start..reading.nodes[i].start];
    // The mark of an item parts it from the words above.
    let marked = |i: usize| !after_indent(lead(i)).is_empty();
    let mut cuts = Cuts::new();
    for (nth, &i) in headings.iter().enumerate() {
        let (own, title, start) = (lines(i), title(reading, i), reading.nodes[i].start);
        let blank = format!("{}\n", as_blanks(lead(i)).trim_end());
        if own.start > 0 && !marked(i) && !bare_line(words, own.start - 1) {
            cuts.push((own.start..own.start, blank.clone()));
        }
        cuts.push((start..title.start, String::new()));
        cuts.push((title.end..own.end, String::new()));
        let below = own.end + 1;
        // A heading directly below brings its own blank line, or is the next item.
        let parted = |&next: &usize| lines(next).start == below && (marked(i) || !marked(next));
        let parted = headings.get(nth + 1).is_some_and(parted);
        if own.end < words.len() && !parted && !bare_line(words, below) {
            cuts.push((below..below, blank));
        }
    }
    let made = rewrite(words, &cuts, selection)?;
    Some((made, Declared::HeadingGone))
}

/// Makes each selected line a heading of this `level`, in the item or the quote that it is in.
fn head(reading: &Reading, selection: &Range<usize>, level: u8) -> Option<(Rewrite, Declared)> {
    let words = reading.words;
    let mark = format!("{} ", "#".repeat(level.into()));
    let mut cuts = Cuts::new();
    let mut next = Some(line_start(words, selection.start));
    while let Some(at) = next {
        let line = reading.line(at);
        let own = reading.marked(line.start);
        let own = own.filter(|&i| reading.nodes[i].kind.heading());
        let (range, text) = match own {
            Some(i) => {
                let node = &reading.nodes[i];
                (node.start..line_end(words, node.end), title(reading, i))
            }
            None => {
                let start = reading.words_start(line.start);
                let text = words[start..line.end].trim_start_matches([' ', '\t']);
                let text = line.end - text.len()..line.end;
                (text.clone(), text)
            }
        };
        // A selection that ends at the start of a line does not hold that line.
        next = Some(range.end + 1).filter(|next| *next < selection.end);
        let only = cuts.is_empty() && next.is_none();
        if text.is_empty() && !only {
            continue;
        }
        if words[text.clone()].contains('\n') || reading.verbatim(&range, false) {
            return None;
        }
        cuts.push((range.start..text.start, mark.clone()));
        cuts.push((text.end..range.end, String::new()));
    }
    let made = rewrite(words, &cuts, selection)?;
    Some((made, Declared::Heading(level)))
}

/// The headings of the selected lines.
fn headings(reading: &Reading, selection: &Range<usize>) -> Vec<usize> {
    let (words, end) = (reading.words, selection.end.max(selection.start + 1));
    let held = |node: &Node| {
        line_start(words, node.start) < end && selection.start <= line_end(words, node.end)
    };
    let nodes = reading.nodes.iter().enumerate();
    let held = nodes.filter(|(_, node)| node.kind.heading() && held(node));
    held.map(|(i, _)| i).collect()
}

/// Takes the innermost mark around the line: of a quote or an item. `None` for a heading.
fn plain(reading: &Reading, selection: Range<usize>) -> Option<(Rewrite, Declared)> {
    let i = reading.mark_around(selection.start)?;
    let node = &reading.nodes[i];
    if selection.end > line_end(reading.words, node.end) {
        return None;
    }
    match node.kind {
        ITEM => unlist(reading, node.start),
        kind if kind.quote() => unquote(reading, i),
        _ => None,
    }
}

/// The level of the heading at `at`, and 0 for words without a mark. `None`: a quote or an item.
pub(super) fn level(words: &str, at: usize) -> Option<u8> {
    let reading = Reading::of(words);
    match reading.mark_around(at).map(|i| reading.nodes[i].kind) {
        None => Some(0),
        Some(Kind::Tag(TagEnd::Heading(level))) => Some(level as u8),
        Some(_) => None,
    }
}

/// Whether no line of the selection has a mark that `Level(0)` could take.
pub(super) fn unmarked(words: &str, selection: &Range<usize>) -> bool {
    let reading = Reading::of(words);
    let held =
        |node: &Node| node.start <= selection.end && selection.start <= line_end(words, node.end);
    let marks = |node: &Node| node.kind.container() || node.kind.heading();
    !reading.verbatim(selection, false)
        && !reading.nodes.iter().any(|node| marks(node) && held(node))
}

/// The first letter after the marks of the line at `at`.
pub(super) fn words_start(words: &str, at: usize) -> usize {
    Reading::of(words).words_start(at)
}

/// Where `at` is after `edit`, which takes the mark of a quote or of an item. Its caret is at the
/// first of these lines.
pub(super) fn beside_marks(words: &str, new: &str, edit: &Edit, at: usize) -> usize {
    let (caret, at) = (edit.after.head.get(), at.max(words_start(words, at)));
    let above = words[edit.range.start.min(at)..at].matches('\n').count();
    let next = |line: &usize| Some(line_end(new, *line) + 1).filter(|line| *line <= new.len());
    let first = Some(line_start(new, caret));
    let line = successors(first, next).nth(above).unwrap_or(new.len());
    let (rest, end) = (&words[at..line_end(words, at)], line_end(new, line));
    // `at` can be in the mark of a callout, which goes.
    let kept = |&len: &usize| {
        rest.get(..len)
            .is_some_and(|rest| new[line..end].ends_with(rest))
    };
    let rest = (0..=rest.len()).rev().find(kept).unwrap_or(0);
    (end - rest).max(if above == 0 { caret } else { line })
}

/// Takes the mark of quote `i` from each of its lines. The quotes around it and in it stay.
fn unquote(reading: &Reading, i: usize) -> Option<(Rewrite, Declared)> {
    let (words, node) = (reading.words, &reading.nodes[i]);
    let mark = callout_mark(reading, i);
    let start = line_start(words, node.start);
    let lines = start..line_end(words, node.end);
    let first = reading.marks(i, &reading.line(node.start))?.end;
    let mut at = line_end(words, node.start);
    let mut text = words[first.max(mark.end)..at].to_owned();
    for line in words[at..lines.end].split('\n').skip(1) {
        let own = at + 1..at + 1 + line.len();
        at = own.end;
        text.push('\n');
        // A line without a mark goes on with the paragraph above it.
        let rest = match reading.marks(i, &own) {
            Some(marks) => {
                let before = own.start..own.start + words[own.start..marks.end].rfind('>')?;
                text.push_str(&words[before]);
                marks.end
            }
            None => own.start,
        };
        text.push_str(&words[rest..own.end]);
    }
    let made = plain_lines(words, lines, &words[start..node.start], &text);
    let inside = node.start..node.end;
    Some((made, Declared::QuoteGone { inside, mark }))
}

impl Proposal {
    /// The edit with the right numbers. A key that only takes a mark away writes no digit.
    pub(super) fn with_numbers(self, words: &str) -> Option<Edit> {
        match self.declared {
            Declared::HeadingGone | Declared::TaskGone | Declared::QuoteGone { .. } => {
                Some(self.edit)
            }
            _ => numbered(words, &self.edit),
        }
    }
}

/// The edit with the numbers that the note shows. A list that held another number is the DM's: its
/// items keep their numbers, also where they move. Right under words Markdown takes only a list that
/// starts at 1, and a wider number can put the lines under an item outside it. Then fewer numbers
/// change: the first way that keeps each item in its place.
pub(super) fn numbered(words: &str, edit: &Edit) -> Option<Edit> {
    let after = applied(words, edit);
    let from = edit.range.start;
    let (old, new) = (Reading::of(words).numbers(), Reading::of(&after).numbers());
    let place = |words: &str| {
        let mut shown = read(words);
        shown.iter_mut().for_each(|shown| shown.number = None);
        shown
    };
    let placed = place(&after);
    let chosen = old.iter().filter(|item| item.number != item.shown);
    let chosen: HashSet<_> = chosen.map(|item| item.list).collect();
    // `first`: the first item of a new list keeps the DM's number too. `others`: the other lists
    // count on.
    let ways = [(true, true), (true, false), (false, true), (false, false)];
    ways.into_iter().find_map(|(first, others)| {
        let (mut lists, mut wrong) = (HashMap::new(), Vec::new());
        // A key makes or takes only the first item from there on: the others keep their order.
        for (left, item) in (0..new.len()).rev().zip(&new) {
            let was = old.iter().rev().nth(left);
            let was = was.filter(|was| was.digits.start >= from);
            let next: Option<u64> = lists.get(&item.list).copied();
            let own = was.filter(|was| chosen.contains(&was.list) && (first || next.is_some()));
            let number = match own.map(|own| own.number).or(next.filter(|_| others)) {
                Some(number) if item.digits.start >= from => number,
                _ => item.number,
            };
            lists.insert(item.list, next.unwrap_or(number).saturating_add(1));
            if number != item.number {
                wrong.push((&item.digits, number.to_string()));
            }
        }
        let last = wrong.last().map_or(0, |(last, _)| last.end);
        let tail = after.len() - last.max(from + edit.text.len());
        let (mut whole, mut selection) = (after.clone(), edit.after);
        for (digits, number) in wrong.into_iter().rev() {
            whole.replace_range(digits.clone(), &number);
            selection = selection.map(|at| match at < digits.end {
                true => at,
                false => at - digits.len() + number.len(),
            });
        }
        same(&placed, &place(&whole), None).then(|| Edit {
            range: from..words.len() - tail,
            text: whole[from..whole.len() - tail].to_owned(),
            after: selection,
            ..edit.clone()
        })
    })
}

/// Takes the task box from the item of the line. Without one, a nested item goes one level out.
fn unmark(reading: &Reading, at: usize) -> Option<(Rewrite, Declared)> {
    let (item, marks) = reading.line_marks(reading.line(at))?;
    if let Some(Range { start, end }) = marks.task {
        let made = (start..end, String::new(), start..start);
        return Some((made, Declared::TaskGone));
    }
    reading.parent_item(item)?;
    // The next items of its list would become its own. Only Shift+Tab does that.
    let last = *reading.items_of(reading.nodes[item].parent?).last()? == item;
    last.then(|| nest(reading, marks.end..marks.end, true))?
}

/// Takes the mark from the item of the line: it becomes a paragraph where it is.
fn unlist(reading: &Reading, at: usize) -> Option<(Rewrite, Declared)> {
    let words = reading.words;
    let line = reading.line(at);
    let (item, marks) = reading.line_marks(line.clone())?;
    let (node, at) = (&reading.nodes[item], marks.end);
    if node.kind != ITEM {
        return None;
    }
    let nested = reading.parent_item(item).is_some();
    let own = &words[line.start..node.start];
    let last = line_end(words, node.end);
    let mut text = words[at..line.end].to_owned();
    for line in words[line.end..last].split('\n').skip(1) {
        // A line can have the marks of its quote with other blanks than the first line has.
        let mut inside = line.strip_prefix(own).unwrap_or_else(|| {
            own.matches('>').fold(line, |rest, _| {
                let quoted = rest.trim_start_matches([' ', '\t']).strip_prefix('>');
                quoted.unwrap_or(rest)
            })
        });
        let mut room = at - node.start;
        inside = inside.trim_start_matches(|c| {
            let blank = room > 0 && matches!(c, ' ' | '\t');
            room = if c == '\t' { 0 } else { room.saturating_sub(1) };
            blank
        });
        let lead = if inside.is_empty() {
            own.trim_end()
        } else {
            own
        };
        text.push('\n');
        text.push_str(lead);
        text.push_str(inside);
    }
    let (mut lines, empty) = (line.start..last, text.is_empty() && !nested);
    let caret;
    if empty {
        quote_marks(own).clone_into(&mut text);
        caret = lines.start + text.len()..lines.start + text.len();
    } else {
        (lines, text, caret) = plain_lines(words, lines, own, &text);
    }
    // The next item begins a list of its own, with the number that it had. Over an empty line the
    // list goes on.
    let first = reading.items_of(node.parent?)[0] == item;
    let next = reading.next_number(item).filter(|_| first || !empty);
    if let Some((digits, number)) = next {
        text.push_str(&words[lines.end..digits.start]);
        text.push_str(&number);
        lines.end = digits.end;
    }
    Some(((lines, text, caret), Declared::ItemGone { restarts: false }))
}

pub fn in_list_item(words: &str, selection: Range<usize>) -> bool {
    let at = floor_boundary(words, selection.start.min(selection.end));
    Reading::of(words).item_at(at).is_some()
}

fn nest(reading: &Reading, selection: Range<usize>, out: bool) -> Option<(Rewrite, Declared)> {
    let (words, nodes) = (reading.words, &reading.nodes);
    let chain =
        |at| successors(reading.item_at(at), |&i| reading.parent_item(i)).collect::<Vec<_>>();
    let last_char = words[..selection.end].char_indices().next_back();
    let end = last_char.map_or(0, |(at, _)| at).max(selection.start);
    let ends = chain(end);
    let (first, last) = chain(selection.start).into_iter().find_map(|first| {
        let mut ends = ends.iter();
        let last = ends.find(|&&last| nodes[last].parent == nodes[first].parent)?;
        Some((first, *last))
    })?;
    let list = nodes[first].parent?;
    let siblings = reading.items_of(list);
    let old = reading.indent(first)?;
    let moved = line_start(words, nodes[first].start)..line_end(words, nodes[last].end);
    let (new, joined) = if out {
        let parent = reading.parent_item(first)?;
        let items = reading.items_of(nodes[parent].parent?);
        let before = items.iter().filter(|&&i| i <= parent).count();
        (reading.indent(parent)?.to_owned(), Some((items[0], before)))
    } else {
        let above = *siblings.iter().rfind(|&&i| i < first)?;
        match reading.nested_list(above) {
            Some(nested) => {
                let items = reading.items_of(nested);
                let ends = nodes[nested].end == nodes[above].end;
                let indent = reading.indent(items[0])?.to_owned();
                (indent, ends.then_some((items[0], items.len())))
            }
            None => (old.to_owned() + &unit(reading, above), None),
        }
    };
    let number = reading.number(first).map(|(_, digits, mark)| {
        let count = joined.and_then(|(head, before)| {
            let (start, _, joined_mark) = reading.number(head)?;
            (joined_mark == mark).then(|| start.saturating_add(before as u64))
        });
        (digits, count.unwrap_or(1).to_string())
    });
    // Going out, the items after the moved ones become a list of the last one's, and only a
    // list that starts at 1 can start right under words.
    let next = siblings.iter().find(|&&i| out && i > last);
    let restart = next
        .filter(|_| reading.nested_list(last).is_none())
        .and_then(|&next| Some((reading.number(next)?.1, "1".to_owned())));
    let wider = number.as_ref().map_or(0, |(digits, number)| {
        number.len().saturating_sub(digits.len())
    });
    let through = line_end(words, nodes[if out { list } else { last }].end);
    let mut text = String::new();
    let mut at = moved.start;
    for line in words[moved.start..through].split_inclusive('\n') {
        let own = at..at + line.len();
        at = own.end;
        if after_indent(line.trim_end()).is_empty() {
            text.push_str(line);
            continue;
        }
        let mut rest = line.strip_prefix(old)?;
        let inside = own.start < moved.end;
        text.push_str(if inside { &new } else { old });
        // The words of an item with a wider number start further right, with all it holds.
        let under = own.start > nodes[first].start && (own.start < nodes[first].end || !inside);
        if under && !rest.starts_with('\t') {
            text.push_str(&" ".repeat(wider));
        }
        let mut numbers = [&number, &restart].into_iter().flatten();
        if let Some((digits, number)) = numbers.find(|(digits, _)| own.contains(&digits.start)) {
            text.push_str(number);
            rest = &rest[digits.len()..];
        }
        text.push_str(rest);
    }
    let was = &words[moved.start..through];
    if was == text {
        return None;
    }
    let whole = [&words[..moved.start], &text, &words[through..]].concat();
    // A place keeps its distance to the end of its line.
    let place = |at: usize| {
        let line = words[moved.start..at].matches('\n').count();
        let before = whole[moved.start..].split_inclusive('\n').take(line);
        let start = moved.start + before.map(str::len).sum::<usize>();
        let rest = line_end(words, at) - at;
        let whole_lines = !selection.is_empty() && line_start(words, at) == at;
        let kept = line_end(&whole, start).saturating_sub(rest);
        if whole_lines { start } else { start.max(kept) }
    };
    let (prefix, suffix) = common(was, &text);
    let edit = moved.start + prefix..through - suffix;
    let text = text[prefix..text.len() - suffix].to_owned();
    let after = place(selection.start)..place(selection.end);
    Some(((edit, text, after), Declared::Nest { moved, out }))
}

/// One indent deeper than item `above`: a tab in a note that indents with tabs, where it reaches
/// the words of `above`, else blanks to those words.
fn unit(reading: &Reading, above: usize) -> String {
    let start = reading.nodes[above].start;
    let rest = &reading.words[start..line_end(reading.words, start)];
    let marker = rest.find([' ', '\t']).unwrap_or(rest.len());
    let text = rest[marker..].trim_start_matches([' ', '\t']);
    let width = rest.len() - text.len();
    let spaces = reading.indent(above).is_none_or(|lead| lead.contains(' '));
    if width <= 4 && !spaces && reading.words.contains("\n\t") {
        "\t".to_owned()
    } else {
        " ".repeat(width)
    }
}

/// Put `mark` stars around the selection or take them away, where the key pressed again gives
/// back the words.
fn toggle(
    reading: &Reading,
    selection: Range<usize>,
    mark: usize,
    cell: bool,
) -> Option<(Rewrite, Declared)> {
    let apply = |words: &str, (range, text, _): &Rewrite| {
        [&words[..range.start], text, &words[range.end..]].concat()
    };
    let made = toggle_marks(reading, selection, mark, cell)?;
    let new = apply(reading.words, &made.0);
    let (back, _) = toggle_marks(&Reading::of(&new), made.0.2.clone(), mark, cell)?;
    (apply(&new, &back) == reading.words).then_some(made)
}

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
    let stars_before = |at: usize| at - words[..at].trim_end_matches('*').len();
    let stars_after = |at: usize| words[at..].len() - words[at..].trim_start_matches('*').len();
    // Two stars are strong and one is emphasis: three are both.
    let wrapped = |run: usize| run & mark != 0;
    if selection.is_empty() {
        let at = selection.start;
        if at < reading.words_start(at) {
            return None;
        }
        let (range, text, caret) = if wrapped(stars_before(at).min(stars_after(at))) {
            (at - mark..at + mark, String::new(), at - mark)
        } else {
            (at..at, "*".repeat(2 * mark), at + mark)
        };
        return Some(((range, text, caret..caret), Declared::Pair));
    }
    // Neither blanks at the ends nor the marks of a line go inside the stars.
    let (mut from, mut to) = (selection.start, selection.end);
    loop {
        let marks = reading.words_start(from).max(from);
        let next = to - words.get(marks..to)?.trim_start().len();
        if next == from {
            break;
        }
        from = next;
    }
    loop {
        to = from + words[from..to].trim_end().len();
        let start = line_start(words, to);
        if to > reading.words_start(to) || start <= from {
            break;
        }
        to = start;
    }
    let a = (from + stars_after(from)).min(to);
    let b = (to - stars_before(to)).max(a);
    let inner = &words[a..b];
    if inner.trim() != inner || inner.is_empty() {
        return None;
    }
    let on = !wrapped(stars_before(a).min(stars_after(b)));
    let (range, text, start) = if on {
        let marks = "*".repeat(mark);
        (a..b, format!("{marks}{inner}{marks}"), a + mark)
    } else {
        (a - mark..b + mark, inner.to_owned(), a - mark)
    };
    let map = |p: usize| match on {
        true => p + mark * (usize::from(p >= a) + usize::from(p > b)),
        false => p - (p.clamp(a - mark, a) + mark - a) - (p.clamp(b, b + mark) - b),
    };
    let declared = Declared::Style {
        before: a..b,
        after: start..start + inner.len(),
        style: mark,
        on,
        typed: false,
    };
    Some((
        (range, text, map(selection.start)..map(selection.end)),
        declared,
    ))
}

#[cfg(test)]
pub(crate) mod tests;
