//! A note's headings, as the Reader's parse finds them: the one reading every section, plan
//! line, insert and summary of a session note uses. The draft's words keep them for their
//! revision (`NoteBody::headings`).
use std::ops::Range;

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

/// One heading of a note, as the Reader's parse finds it (`READER_OPTIONS`): a block of the
/// note itself. A `#` line in a code block, a quote, a list item or an HTML block is not one; a
/// setext heading (`What happened` over `---`) is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    /// 1 to 6.
    pub level: u8,
    /// Its lines: from the start of its first line through the line ending of its last.
    pub lines: Range<usize>,
    /// Its text, without the marks and the blanks around it (`heading_of`).
    pub text: Range<usize>,
}

/// A note's headings, in order: read once from the words they were made from (`headings`), and
/// asked only with those words. A draft keeps them for its words' revision
/// (`note_body::NoteBody::headings`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Headings {
    list: Vec<Heading>,
    /// Each code block, with its fences, at any depth: words in one show as code.
    pub code: Vec<Range<usize>>,
    /// The length of the words they were read from: a check that they are asked with them.
    len: usize,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many times a note's headings were read on this thread (`headings`): a test reads it,
/// and a frame where nothing changed reads none.
#[cfg(any(test, feature = "test-support"))]
pub fn headings_read() -> usize {
    READS.with(std::cell::Cell::get)
}

/// The headings of `body` (`Heading`). The one reading of a note's headings: every section,
/// plan line, insert and summary finds its heading here.
pub fn headings(body: &str) -> Headings {
    #[cfg(any(test, feature = "test-support"))]
    READS.with(|reads| reads.set(reads.get() + 1));
    use pulldown_cmark::{Event, Parser, Tag};
    let mut list = Vec::new();
    let mut code = Vec::new();
    let mut depth = 0usize;
    for (event, range) in
        Parser::new_ext(body, crate::note_editor::READER_OPTIONS).into_offset_iter()
    {
        match event {
            Event::Start(tag) => {
                if let Tag::CodeBlock(_) = tag {
                    code.push(range.clone());
                }
                if let (0, Tag::Heading { level, .. }) = (depth, &tag)
                    && let Some(heading) = heading_at(body, *level as u8, range)
                {
                    list.push(heading);
                }
                depth += 1;
            }
            Event::End(_) => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    Headings {
        list,
        code,
        len: body.len(),
    }
}

/// The heading the parse found at `range` of `body`, by whole lines. `None` only if the range
/// is not one of `body`'s.
pub fn heading_at(body: &str, level: u8, range: Range<usize>) -> Option<Heading> {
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
    })
}

impl Headings {
    /// Each heading, in the note's order.
    pub fn iter(&self) -> std::slice::Iter<'_, Heading> {
        self.list.iter()
    }

    /// Whether byte `at` of the words is in a heading's lines.
    pub fn holds(&self, at: usize) -> bool {
        let after = self
            .list
            .partition_point(|heading| heading.lines.start <= at);
        after > 0 && self.list[after - 1].lines.contains(&at)
    }

    /// The section under the heading `name` (`Section`), if `body` (the words these headings
    /// were read from) has one.
    pub fn section(&self, body: &str, name: &str) -> Option<Section> {
        debug_assert_eq!(body.len(), self.len, "headings asked with other words");
        // Without regard to case, as Obsidian resolves a heading link.
        let name = name.to_lowercase();
        let at = self.list.iter().position(|heading| {
            body.get(heading.text.clone())
                .is_some_and(|text| text.to_lowercase() == name)
        })?;
        let heading = &self.list[at];
        let end = self.list[at + 1..]
            .iter()
            .find(|next| next.level <= heading.level)
            .map_or(body.len(), |next| next.lines.start);
        Some(Section {
            heading: heading.lines.clone(),
            words: heading.lines.end..end.max(heading.lines.end),
        })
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
