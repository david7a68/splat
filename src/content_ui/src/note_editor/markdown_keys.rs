//! The keys that rewrite Markdown around the selection: Enter goes on with a list, a task list or
//! a quote, and Ctrl+B and Ctrl+I put strong and emphasis marks around words or take them away.
//! Each is one pure function of the words and the selection ([`markdown_key`]), which gives the
//! key's one edit or nothing (the key then does what it does without these rules). The note editor
//! (`NoteModel::markdown_key`) and the plain Markdown source field call the same function, so the
//! two editors cannot disagree.
//!
//! The parse decides what a line's marks are: a list marker starts a line only on a list item's
//! first line, and no rule acts in a code block, a table, an HTML block or a comment.
use super::history::{Edit, Joining};
use super::{BlockKind, Segment, Selection, floor_boundary, owner, split};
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
    let blocks = Blocks::of(words);
    let (range, text, after) = match key {
        MarkdownKey::Enter => enter(words, &blocks, selection.clone())?,
        MarkdownKey::Strong => toggle(words, &blocks, selection.clone(), 2)?,
        MarkdownKey::Emphasis => toggle(words, &blocks, selection.clone(), 1)?,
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

/// The parse of the words that the rules read: the segments, and the bytes that hold source
/// no rule may change (code, tables, HTML and comments, inline ones too).
struct Blocks {
    segments: Vec<Segment>,
    verbatim: Vec<Range<usize>>,
}

impl Blocks {
    fn of(words: &str) -> Self {
        let split = split(words);
        Self {
            segments: split.segments,
            verbatim: split.verbatim,
        }
    }

    /// The segment that holds byte `at`.
    fn segment(&self, at: usize) -> &Segment {
        &self.segments[owner(&self.segments, at)]
    }

    /// Whether bytes `range` (a caret when empty) touch source no rule may change.
    fn verbatim(&self, range: &Range<usize>) -> bool {
        self.verbatim.iter().any(|held| {
            if range.is_empty() {
                held.start < range.start && range.start < held.end
            } else {
                held.start < range.end && range.start < held.end
            }
        })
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

fn blank(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t')
}

/// How wide blanks are: a tab goes to the next multiple of four.
fn width(blanks: &str) -> usize {
    blanks
        .bytes()
        .fold(0, |w, b| if b == b'\t' { w + 4 - w % 4 } else { w + 1 })
}

/// A list item's marker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Marker {
    Bullet(u8),
    Ordered { number: u64, delimiter: u8 },
}

impl Marker {
    /// The marker of the item after this one: the same bullet, or the next number.
    fn next(self) -> String {
        match self {
            Self::Bullet(bullet) => char::from(bullet).to_string(),
            Self::Ordered { number, delimiter } => {
                format!("{}{}", number.saturating_add(1), char::from(delimiter))
            }
        }
    }
}

/// A list item's marks on its first line, in bytes of the line.
#[derive(Clone, Debug)]
struct List {
    /// The blanks before the marker.
    indent: Range<usize>,
    marker: Marker,
    /// The blanks after the marker.
    gap: Range<usize>,
    /// The task box with the blanks after it, when the item has one.
    task: Option<Range<usize>>,
}

/// What starts a line, in bytes of the line: quote marks (with the blanks before and after
/// each), then a list item's marks.
#[derive(Clone, Debug)]
struct Marks {
    /// Where the quote marks end.
    quote: usize,
    list: Option<List>,
    /// Where all the marks end.
    end: usize,
}

/// The marks of `line`; a list marker counts only when the line starts a list item (`item`).
fn marks(line: &str, item: bool) -> Marks {
    let b = line.as_bytes();
    let skip = |mut at: usize| {
        while at < b.len() && blank(b[at]) {
            at += 1;
        }
        at
    };
    let mut quote = 0;
    loop {
        let at = skip(quote);
        if b.get(at) != Some(&b'>') {
            break;
        }
        quote = at + 1;
        if b.get(quote).is_some_and(|byte| blank(*byte)) {
            quote += 1;
        }
    }
    let list = item.then(|| list(line, quote)).flatten();
    let end = list.as_ref().map_or(quote, |list| {
        list.task.as_ref().map_or(list.gap.end, |task| task.end)
    });
    Marks { quote, list, end }
}

/// A list item's marks in `line` from byte `from`.
fn list(line: &str, from: usize) -> Option<List> {
    let b = line.as_bytes();
    let skip = |mut at: usize| {
        while at < b.len() && blank(b[at]) {
            at += 1;
        }
        at
    };
    let start = skip(from);
    let (marker, after) = match *b.get(start)? {
        bullet @ (b'-' | b'*' | b'+') => (Marker::Bullet(bullet), start + 1),
        b'0'..=b'9' => {
            let digits = b[start..].iter().take_while(|b| b.is_ascii_digit()).count();
            let delimiter = *b.get(start + digits)?;
            if digits > 9 || !matches!(delimiter, b'.' | b')') {
                return None;
            }
            let number = line[start..start + digits].parse().ok()?;
            (Marker::Ordered { number, delimiter }, start + digits + 1)
        }
        _ => return None,
    };
    // A marker is followed by a blank or ends the line.
    if after < b.len() && !blank(b[after]) {
        return None;
    }
    let gap = after..skip(after);
    let task = match line.get(gap.end..gap.end + 3) {
        Some("[ ]" | "[x]" | "[X]")
            if !gap.is_empty() && (gap.end + 3 == b.len() || blank(b[gap.end + 3])) =>
        {
            Some(gap.end..skip(gap.end + 3))
        }
        _ => None,
    };
    Some(List {
        indent: from..start,
        marker,
        gap,
        task,
    })
}

/// The marks of the line that starts at `start`, read as the parse reads them: a list marker
/// counts only on a list item's first line.
fn marks_at(words: &str, blocks: &Blocks, start: usize) -> Marks {
    let segment = blocks.segment(start);
    let item = segment.kind == BlockKind::Item && segment.text.start == start;
    marks(&words[start..line_end(words, start)], item)
}

/// The marks Enter reads on the line that starts at `start`: as the parse reads them, and a
/// list marker on a line with no words after its marks too (an empty item right under words is
/// a heading's underline or words to the parse, yet it is the item the DM is making, as when
/// Tab has just indented it).
fn enter_marks_at(words: &str, blocks: &Blocks, start: usize) -> Marks {
    let line = &words[start..line_end(words, start)];
    let empty = marks(line, true);
    if empty.list.is_some() && line[empty.end..].trim().is_empty() {
        empty
    } else {
        marks_at(words, blocks, start)
    }
}

/// Enter. With the caret after a line's marks (a selection on that line is replaced first): on
/// a line with words after the marks, the line splits at the caret and the new line starts with
/// the same marks (the next number, an empty task box); on a line with no words after them, the
/// marks are taken away, or a nested item moves out one level. Elsewhere `None`.
fn enter(words: &str, blocks: &Blocks, selection: Range<usize>) -> Option<Rewrite> {
    let start = line_start(words, selection.start);
    let end = line_end(words, selection.start);
    if selection.end > end
        || matches!(
            blocks.segment(selection.start).kind,
            BlockKind::Code | BlockKind::Table | BlockKind::Html
        )
        || blocks.verbatim(&selection)
    {
        return None;
    }
    let line = &words[start..end];
    let marks = enter_marks_at(words, blocks, start);
    let (from, to) = (selection.start - start, selection.end - start);
    if marks.end == 0 || from < marks.end {
        return None;
    }
    let rest = format!("{}{}", &line[marks.end..from], &line[to..]);
    if rest.trim().is_empty() {
        let marks = out_one_level(words, blocks, start, line, &marks);
        let caret = start + marks.len();
        return Some((start..end, marks, caret..caret));
    }
    let text = format!("\n{}", continued(line, &marks));
    let caret = selection.start + text.len();
    Some((selection, text, caret..caret))
}

/// The marks of the line after `line`: the same blanks and quote marks, the same bullet or the
/// next number, and an empty task box where the line has a task box.
fn continued(line: &str, marks: &Marks) -> String {
    let mut next = line[..marks.quote].to_owned();
    if let Some(list) = &marks.list {
        next.push_str(&line[list.indent.clone()]);
        next.push_str(&list.marker.next());
        next.push_str(or_space(&line[list.gap.clone()]));
        if let Some(task) = &list.task {
            next.push_str("[ ]");
            next.push_str(or_space(&line[task.start + 3..task.end]));
        }
    }
    next
}

fn or_space(blanks: &str) -> &str {
    if blanks.is_empty() { " " } else { blanks }
}

/// The marks an empty line keeps after Enter: a nested list item takes the blanks and the
/// marker of the nearest less indented item above it (its task box stays); else none.
fn out_one_level(words: &str, blocks: &Blocks, start: usize, line: &str, marks: &Marks) -> String {
    let Some(list) = &marks.list else {
        return String::new();
    };
    let indent = width(&line[list.indent.clone()]);
    if indent == 0 {
        return String::new();
    }
    let depth = line[..marks.quote].matches('>').count();
    // The lines above, nearest first.
    let mut above_end = start;
    while above_end > 0 {
        let above_start = line_start(words, above_end - 1);
        let above = &words[above_start..above_end - 1];
        above_end = above_start;
        let above_marks = enter_marks_at(words, blocks, above_start);
        let above_depth = above[..above_marks.quote].matches('>').count();
        if above_depth < depth {
            break;
        }
        if above_depth > depth || above[above_marks.quote..].trim().is_empty() {
            continue;
        }
        let blanks = above[above_marks.quote..]
            .bytes()
            .take_while(|b| blank(*b))
            .count();
        let above_indent = width(&above[above_marks.quote..above_marks.quote + blanks]);
        match &above_marks.list {
            Some(parent) if above_indent < indent => {
                let mut out = line[..marks.quote].to_owned();
                out.push_str(&above[parent.indent.clone()]);
                out.push_str(&parent.marker.next());
                out.push_str(or_space(&above[parent.gap.clone()]));
                if let Some(task) = &list.task {
                    out.push_str(&line[task.clone()]);
                }
                return out;
            }
            // Lines less indented than the item that are no item end its list.
            None if above_indent < indent => break,
            _ => {}
        }
    }
    String::new()
}

/// Where a line's marks end for Ctrl+B and Ctrl+I: after its block marks and a heading's `#`
/// marks; no mark goes before them.
fn words_start(words: &str, blocks: &Blocks, start: usize) -> usize {
    let end = line_end(words, start);
    let at = start + marks_at(words, blocks, start).end;
    let segment = blocks.segment(start);
    let first = segment.text.start == start
        && matches!(segment.kind, BlockKind::Heading(_) | BlockKind::Item);
    let line = &words.as_bytes()[at..end];
    let hashes = line.iter().take_while(|b| **b == b'#').count();
    if first && (1..=6).contains(&hashes) && (hashes == line.len() || blank(line[hashes])) {
        let blanks = line[hashes..].iter().take_while(|b| blank(**b)).count();
        at + hashes + blanks
    } else {
        at
    }
}

/// Ctrl+B (`mark` 2) or Ctrl+I (1) on the selection in one block (`toggle_marks`). The key acts
/// only where pressing it again gives back the words (`toggle_marks` on its result), so twice is
/// always the words before. It is refused, too, when its edit would change what a line it
/// touches is: the marks that start the line, or the kind of block that holds it (a `*` taken
/// from a line's start can leave a list marker there); with the caret on a line of stars and
/// blanks alone, before or after, there are no words to keep, and that test is skipped.
fn toggle(words: &str, blocks: &Blocks, selection: Range<usize>, mark: usize) -> Option<Rewrite> {
    let (range, text, after) = toggle_marks(words, blocks, selection.clone(), mark)?;
    let mut new = words.to_owned();
    new.replace_range(range.clone(), &text);
    let new_blocks = Blocks::of(&new);
    let (back_range, back_text, _) = toggle_marks(&new, &new_blocks, after.clone(), mark)?;
    let mut back = new.clone();
    back.replace_range(back_range, &back_text);
    if back != words {
        return None;
    }
    if selection.is_empty() && (on_stars(words, selection.start) || on_stars(&new, after.start)) {
        return Some((range, text, after));
    }
    let lines = |words: &str, blocks: &Blocks, end: usize| {
        let first = line_start(words, range.start);
        let mut starts = vec![first];
        starts.extend(
            words[first..end]
                .match_indices('\n')
                .map(|(at, _)| first + at + 1),
        );
        starts
            .into_iter()
            .map(|start| {
                let marks = &words[start..words_start(words, blocks, start)];
                (marks.to_owned(), blocks.segment(start).kind)
            })
            .collect::<Vec<_>>()
    };
    let before = lines(words, blocks, range.end);
    let now = lines(&new, &new_blocks, range.start + text.len());
    (before == now).then_some((range, text, after))
}

/// Whether the caret at `at` is on a line of stars alone (after its quote marks), touching them.
fn on_stars(words: &str, at: usize) -> bool {
    star_line(words, at) && (words[..at].ends_with('*') || words[at..].starts_with('*'))
}

/// The marks' edit for `toggle` (`*` runs, see `wrapped`).
fn toggle_marks(
    words: &str,
    blocks: &Blocks,
    selection: Range<usize>,
    mark: usize,
) -> Option<Rewrite> {
    let segment = blocks.segment(selection.start);
    // A line of stars alone is a rule or an empty item to the parse, and the keys' own pairs
    // make such lines (`****` on an empty line): with the caret on those stars, the key acts on
    // them as anywhere.
    let stars = selection.is_empty() && on_stars(words, selection.start);
    let allowed = match segment.kind {
        BlockKind::Paragraph | BlockKind::Heading(_) | BlockKind::Item => true,
        BlockKind::Blank => selection.is_empty(),
        BlockKind::Rule => stars,
        BlockKind::Table | BlockKind::Code | BlockKind::Html => false,
    };
    if !allowed || selection.end > segment.text.end || blocks.verbatim(&selection) {
        return None;
    }
    if selection.is_empty() {
        return pair(words, blocks, selection.start, mark, stars);
    }
    // The words the marks go around: no blanks at their ends, and no line's marks.
    let (mut from, mut to) = (selection.start, selection.end);
    while from < to {
        let marks = words_start(words, blocks, line_start(words, from));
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
        } else if to <= words_start(words, blocks, start) && start < to {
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

/// Whether the line that holds byte `at` is stars and blanks alone (after its quote marks).
fn star_line(words: &str, at: usize) -> bool {
    let line = &words[line_start(words, at)..line_end(words, at)];
    let rest = &line[marks(line, false).quote..];
    rest.contains('*') && rest.bytes().all(|b| b == b'*' || blank(b))
}

/// Ctrl+B or Ctrl+I with no selection: a pair of marks with the caret between them; with the
/// caret between an empty pair, the pair goes. Not inside a line's marks, except with the caret
/// on a line of stars alone (`stars`, see `toggle`).
fn pair(words: &str, blocks: &Blocks, at: usize, mark: usize, stars: bool) -> Option<Rewrite> {
    if !stars && at < words_start(words, blocks, line_start(words, at)) {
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
