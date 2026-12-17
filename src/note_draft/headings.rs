//! A note's headings, as the Reader's parse finds them: the one reading every section, plan
//! line, insert and summary of a session note uses. The draft's words keep them for their
//! revision (`NoteBody::headings`).
use std::ops::Range;
use std::sync::Arc;

/// The caret of a final Obsidian block ID. When editing just the words, leave
/// the ID on its block so links to `[[Note#^id]]` still land.
pub fn block_id_start(line: &str) -> Option<usize> {
    let text = line.trim_end();
    let at = text.rfind('^')?;
    let id = &text[at + 1..];
    ((at == 0 || text[..at].ends_with([' ', '\t']))
        && !id.is_empty()
        && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'))
    .then_some(at)
}

/// A heading line's level and its text, with the marks and the blanks around it removed:
/// `## What happened `, `### What happened` and `## What happened ##` give `What happened`.
/// `None` for a line that is not a heading.
pub fn heading_of(line: &str) -> Option<(usize, &str)> {
    let line = line.trim_end_matches(['\n', '\r']);
    let rest = line.trim_start_matches(' ');
    if line.len() - rest.len() > 3 {
        return None;
    }
    let level = rest.len() - rest.trim_start_matches('#').len();
    let rest = &rest[level..];
    if !(1..=6).contains(&level) || !(rest.is_empty() || rest.starts_with([' ', '\t'])) {
        return None;
    }
    let text = rest.trim();
    // A closing run of marks, after a blank, is not part of the text.
    let text = match text.trim_end_matches('#') {
        "" => "",
        before if before.ends_with([' ', '\t']) => before.trim_end(),
        _ => text,
    };
    Some((level, text))
}

/// One heading of a note, as the Reader's parse finds it (`note_editor::parse`): a block of the
/// note itself. A `#` line in a code block, a quote, a list item, an HTML block or a hidden
/// comment (`%%`, which no reader shows) is not one; a setext heading (`What happened` over
/// `---`) is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    /// 1 to 6.
    pub level: u8,
    /// Its lines: from the start of its first line through the line ending of its last.
    pub lines: Range<usize>,
    /// Its text, without the marks and the blanks around it (`heading_of`).
    pub text: Range<usize>,
    /// Its words as the Reader shows them: the text of the parse's own inline events inside it
    /// (inline marks are no words; references and character references are resolved), read
    /// once here and never from its text again.
    pub words: String,
    /// The name a section is found by: its words' key (`HeadingKey`).
    pub key: HeadingKey,
}

/// The name a section is found by: words with each run of blanks (a no-break space too) one
/// space, in lower case. Made only from words that are already words (`HeadingKey::of`): a
/// heading's shown words (`Heading::words`), a fixed section name, or a name the DM typed or
/// chose. Nothing reads a name as Markdown, so `*Traps*` is never `Traps`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HeadingKey(String);

impl HeadingKey {
    /// The key of `words`.
    pub fn of(words: &str) -> Self {
        Self(
            words
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase(),
        )
    }
}

/// Where a LINK's heading part lands (the Reader's jump, `kit::markdown::jump`): a heading, by
/// its words as a link names them (`link_heading_words`), in lower case, as Obsidian resolves a
/// heading link; or a block, by its id (`^id`). The jump keys every heading and block it draws
/// and every link's heading part by it, and the link writer writes `link_heading_words`, so a
/// written link finds the heading it was written for. The heading rule is applied to headings
/// only: `[[Note#^ford]]` never lands on `## Ford`. A section found by its name is a
/// `HeadingKey`: `What happened ##` is not the section `What happened`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LinkHeading {
    Heading(String),
    Block(String),
}

impl LinkHeading {
    /// A drawn heading's key, from its shown words.
    pub fn heading(words: &str) -> Self {
        Self::Heading(link_heading_words(words).to_lowercase())
    }

    /// A drawn block's key, from its id (no `^`).
    pub fn block(id: &str) -> Self {
        Self::Block(id.trim().to_owned())
    }

    /// A link's heading part (after the `#`): `^id` is a block, else a heading.
    pub fn of_link(part: &str) -> Self {
        match part.trim().strip_prefix('^') {
            Some(id) => Self::block(id),
            None => Self::heading(part),
        }
    }
}

/// The characters a wiki link cannot hold in its heading part: `#` starts a deeper heading, `|`
/// starts the shown words, `[` and `]` end the link, `^` starts a block id.
const LINK_BREAKS: [char; 5] = ['#', '|', '[', ']', '^'];

/// A heading's words as a link names them: each character a link cannot hold (`LINK_BREAKS`) is
/// a blank, and each run of blanks (a no-break space too) is one space (`Room #3` is `Room 3`).
/// The one rule for both directions: the link writer writes these words, and `LinkHeading`
/// reads every heading and every link's heading through them, so a written link finds the
/// heading it was written for.
pub fn link_heading_words(words: &str) -> String {
    words
        .split(|c: char| c.is_whitespace() || LINK_BREAKS.contains(&c))
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// One block of a note's words, as the Reader's parse reads them (`Headings::blocks`): the one
/// answer to which lines are words, which are a heading's, and which show as code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block<'a> {
    /// Its whole lines, with the line ending of its last.
    pub lines: Range<usize>,
    /// The number of its first line in the words, from 0.
    pub number: usize,
    pub kind: Kind<'a>,
}

/// What a block is (`Block`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind<'a> {
    /// A line outside every code block and heading: its text, without the line ending.
    Words(&'a str),
    /// A heading's lines.
    Heading,
    /// A code block's lines, its fences and any list or quote mark on its first line too: one
    /// unit, never read line by line. `closed`: an indented block, or a fenced one that ends
    /// with its closing fence; an open fence runs on to the end of what holds it.
    Code { closed: bool },
}

/// A one-off read borrows the note. A cached read shares the snapshot's immutable words.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Source<'a> {
    Borrowed(&'a str),
    Shared(Arc<str>),
}

impl Source<'_> {
    fn words(&self) -> &str {
        match self {
            Self::Borrowed(words) => words,
            Self::Shared(words) => words,
        }
    }
}

/// A draft keeps one parse for each revision, shared by all its views.
pub type SharedHeadings = Arc<Headings<'static>>;

/// A note's headings in order, with the words their byte ranges refer to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Headings<'a> {
    source: Source<'a>,
    list: Vec<Heading>,
    /// For each of `list`, where its section ends: the start of the next heading of its level
    /// or higher, or the words' end (`section_end`).
    ends: Vec<usize>,
    /// Each code block, with its fences, at any depth: words in one show as code.
    code: Vec<Range<usize>>,
    /// For each of `code`, whether it is closed (`Kind::Code`).
    closed: Vec<bool>,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static WALKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many times a note's blocks were walked on this thread (`Headings::blocks`): a test reads
/// it, and a frame where nothing changed walks none.
#[cfg(any(test, feature = "test-support"))]
pub fn blocks_walked() -> usize {
    WALKS.get()
}

/// How many times a note's headings were read on this thread (`headings`): a test reads it,
/// and a frame where nothing changed reads none.
#[cfg(any(test, feature = "test-support"))]
pub fn headings_read() -> usize {
    READS.get()
}

/// The headings of `body` (`Heading`). The one reading of a note's headings: every section,
/// plan line, insert and summary finds its heading here.
pub fn headings(body: &str) -> Headings<'_> {
    read(Source::Borrowed(body))
}

pub(crate) fn shared(body: &Arc<str>) -> SharedHeadings {
    Arc::new(read(Source::Shared(Arc::clone(body))))
}

fn read(source: Source<'_>) -> Headings<'_> {
    let body = source.words();
    #[cfg(any(test, feature = "test-support"))]
    READS.with(|reads| reads.set(reads.get() + 1));
    use pulldown_cmark::{CodeBlockKind, Event, Tag};
    let mut list = Vec::new();
    let mut code = Vec::new();
    let mut closed = Vec::new();
    let mut depth = 0usize;
    // The heading being read at the top level: its level, its range and its words so far.
    let mut open: Option<(u8, Range<usize>, String)> = None;
    // A heading in a hidden comment is no heading: no reader shows it, so no section, jump or
    // outline finds it.
    let hidden = crate::note_editor::comments::Commented::of(body);
    for (event, range) in crate::note_editor::parse(body) {
        match event {
            Event::Start(tag) => {
                if let Tag::CodeBlock(kind) = &tag {
                    closed.push(match kind {
                        CodeBlockKind::Indented => true,
                        CodeBlockKind::Fenced(_) => fence_closed(&body[range.clone()]),
                    });
                    code.push(range.clone());
                }
                if let (0, Tag::Heading { level, .. }) = (depth, &tag)
                    && !hidden.holds(range.start)
                {
                    open = Some((*level as u8, range, String::new()));
                }
                depth += 1;
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                if depth == 0
                    && let Some((level, range, words)) = open.take()
                    && let Some(heading) = heading_at(body, level, range, &words)
                {
                    list.push(heading);
                }
            }
            // The words the Reader shows of a heading: its text and its code spans.
            Event::Text(part) | Event::Code(part) => {
                if let Some((.., words)) = &mut open {
                    words.push_str(&part);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some((.., words)) = &mut open {
                    words.push(' ');
                }
            }
            _ => {}
        }
    }
    let ends = section_ends(&list, body.len());
    Headings {
        list,
        ends,
        code,
        closed,
        source,
    }
}

/// Where each heading's section ends (`Headings::ends`), in one walk from the last heading
/// back: the headings after one that are not of its level or higher are the ones a stack
/// leaves out, so each heading is pushed and taken once.
fn section_ends(list: &[Heading], len: usize) -> Vec<usize> {
    let mut ends = vec![len; list.len()];
    let mut after: Vec<usize> = Vec::new();
    for (at, heading) in list.iter().enumerate().rev() {
        while after
            .last()
            .is_some_and(|next| list[*next].level > heading.level)
        {
            after.pop();
        }
        if let Some(next) = after.last() {
            ends[at] = list[*next].lines.start;
        }
        after.push(at);
    }
    ends
}

/// Whether a fenced code block's words (`range` of the parse: from its opening fence through
/// its end) end with a closing fence: a last line of the fence's mark, at least as long, and
/// nothing else. An open fence runs on to the end of the note or of what holds it.
fn fence_closed(block: &str) -> bool {
    // A list's indent or a quote's marks come before a fence on its line.
    let bare = |line: &str| {
        line.trim_start_matches([' ', '\t', '>'])
            .trim_end()
            .to_owned()
    };
    let mut lines = block.lines();
    let Some(first) = lines.next().map(bare) else {
        return false;
    };
    let Some(mark) = first.chars().next().filter(|c| matches!(c, '`' | '~')) else {
        return false;
    };
    let long = first.chars().take_while(|c| *c == mark).count();
    lines
        .next_back()
        .map(bare)
        .is_some_and(|last| last.chars().count() >= long && last.chars().all(|c| c == mark))
}

/// The heading the parse found at `range` of `body`, by whole lines, with the words the parse
/// read in it. `None` only if the range is not one of `body`'s.
fn heading_at(body: &str, level: u8, range: Range<usize>, words: &str) -> Option<Heading> {
    let found = body.get(range.clone())?;
    let start = body[..range.start].rfind('\n').map_or(0, |at| at + 1);
    let end = if found.ends_with('\n') {
        range.end
    } else {
        body[range.end..]
            .find('\n')
            .map_or(body.len(), |at| range.end + at + 1)
    };
    let lines = &body[start..end];
    let first = lines.split_inclusive('\n').next().unwrap_or("");
    // An ATX heading is one line with its marks; a setext heading's text is over its rule.
    let text = match heading_of(first) {
        Some((_, text)) if first.trim_start().starts_with('#') => text,
        _ => {
            let rule = lines.trim_end_matches(['\n', '\r']);
            let over = rule.rfind('\n').map_or("", |at| &rule[..at]);
            over.trim()
        }
    };
    // A heading with no text (`##`) has its empty text at its line's start.
    let at = if text.is_empty() {
        start
    } else {
        text.as_ptr() as usize - body.as_ptr() as usize
    };
    Some(Heading {
        level,
        lines: start..end,
        text: at..at + text.len(),
        words: words.split_whitespace().collect::<Vec<_>>().join(" "),
        key: HeadingKey::of(words),
    })
}

impl Headings<'_> {
    /// The words these headings and blocks were read from.
    pub fn body(&self) -> &str {
        self.source.words()
    }

    pub fn code(&self) -> &[Range<usize>] {
        &self.code
    }

    /// Each heading, in the note's order.
    pub fn iter(&self) -> std::slice::Iter<'_, Heading> {
        self.list.iter()
    }

    /// The headings, in the note's order.
    pub fn as_slice(&self) -> &[Heading] {
        &self.list
    }

    /// The end of the section of heading `at` (of `as_slice`): the start of the next heading of
    /// its level or higher, or the words' end.
    pub fn section_end(&self, at: usize) -> usize {
        self.ends[at]
    }

    /// The heading whose lines start at byte `start`, by its place in `as_slice`.
    pub fn starting_at(&self, start: usize) -> Option<usize> {
        self.list
            .binary_search_by_key(&start, |heading| heading.lines.start)
            .ok()
    }

    /// Whether byte `at` of the words is in a heading's lines.
    pub fn holds(&self, at: usize) -> bool {
        self.heading_holding(at).is_some()
    }

    /// The heading whose lines hold byte `at`.
    fn heading_holding(&self, at: usize) -> Option<&Heading> {
        let after = self
            .list
            .partition_point(|heading| heading.lines.start <= at);
        (after > 0 && self.list[after - 1].lines.contains(&at)).then(|| &self.list[after - 1])
    }

    /// The words under `name`, line by line and trimmed. Used by a session's recap and embeds.
    pub fn section_text(&self, name: &str) -> Option<String> {
        let words = self.section(name)?.words;
        let words = self.body()[words].lines().collect::<Vec<_>>().join("\n");
        let words = words.trim();
        (!words.is_empty()).then(|| words.to_owned())
    }

    /// The first section under a heading `name`, if any.
    pub fn section(&self, name: &str) -> Option<Section> {
        self.sections(name).next()
    }

    /// Every section under a heading `name`, in the note's order: a heading whose key
    /// (`Heading::key`) is the name's (`HeadingKey::of`).
    pub fn sections(&self, name: &str) -> impl Iterator<Item = Section> + '_ {
        let name = HeadingKey::of(name);
        self.list
            .iter()
            .enumerate()
            .filter(move |(_, heading)| heading.key == name)
            .map(move |(at, heading)| Section {
                heading: heading.lines.clone(),
                words: heading.lines.end..self.ends[at].max(heading.lines.end),
            })
    }

    /// The blocks (`Block`) of the lines of the note
    /// that start in `range`, in order: each line of words, each heading, and each code block
    /// as one unit. Every reader of a session note's lines takes them from here, so that no
    /// reader takes a line in a code block for a heading, a task or a link.
    pub fn blocks(&self, range: Range<usize>) -> impl Iterator<Item = Block<'_>> {
        let body = self.body();
        #[cfg(any(test, feature = "test-support"))]
        WALKS.with(|walks| walks.set(walks.get() + 1));
        let end = range.end.min(body.len());
        let mut at = range.start.min(end);
        let mut number = body[..at].matches('\n').count();
        let line_end = |at: usize| body[at..].find('\n').map_or(body.len(), |to| at + to + 1);
        std::iter::from_fn(move || {
            if at >= end {
                return None;
            }
            let start = at;
            let next = line_end(start);
            let (kind, to) = if let Some(heading) = self.heading_holding(start) {
                (Kind::Heading, heading.lines.end)
            } else if let Some((code, closed)) = self.code_holding(start, next) {
                (Kind::Code { closed }, code)
            } else {
                (
                    Kind::Words(body[start..next].trim_end_matches(['\n', '\r'])),
                    next,
                )
            };
            // A block that starts in `range` is whole, even past its end.
            let to = to.max(next);
            let block = Block {
                lines: start..to,
                number,
                kind,
            };
            number += body[start..to].matches('\n').count();
            at = to;
            Some(block)
        })
    }

    /// The end of the whole lines of the code block that the line `start..next` is in (its
    /// fence, any line of it, or a line whose mark comes before its fence).
    fn code_holding(&self, start: usize, next: usize) -> Option<(usize, bool)> {
        let body = self.body();
        // Code blocks do not overlap, and are listed by their start.
        let after = self.code.partition_point(|code| code.start < next);
        let at = after.checked_sub(1)?;
        let code = self.code.get(at)?;
        if code.end <= start || code.is_empty() {
            return None;
        }
        // Through the line ending of its last line.
        let end = if code.end == body.len() || body[..code.end].ends_with('\n') {
            code.end
        } else {
            body[code.end..]
                .find('\n')
                .map_or(body.len(), |to| code.end + to + 1)
        };
        Some((end, self.closed[at]))
    }
}

/// The section under a note's heading `name`: the first heading (`headings`), of any level,
/// whose text is `name` without regard to case, as Obsidian finds `![[note#name]]`. Every feature that finds a
/// section by its heading takes both ranges from one call: the Notes panel's part, the fresh
/// line, an insert, the plan's lines, the recap, Read's plan summary, the rewards block, an
/// embed's words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    /// The heading's lines, with the line ending of its last.
    pub heading: Range<usize>,
    /// The words under it: from after the heading up to the next heading of its level or
    /// higher, or the end.
    pub words: Range<usize>,
}
