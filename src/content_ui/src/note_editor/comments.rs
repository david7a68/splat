//! Obsidian's comments: `%%` starts one and the next `%%` ends it, inside a line or over many
//! lines and blocks. Read hides them; Write keeps them. The one function that finds them
//! (`comments`).
use super::{excess_cells, parse};
use pulldown_cmark::{Event, Tag, TagEnd};
use std::ops::Range;

/// The bytes of each comment in `words`, from its opening `%%` to the end of its closing one, in
/// order. A `%%` in code (a code span or a code block) is a word, not a mark. A table row's
/// cells past its table's columns (`excess_cells`), which the parse drops and the Reader draws,
/// are words too. A comment with no closing `%%` runs to the end of the words, as Obsidian reads
/// one. O(the words), once for each preparation of the words.
pub fn comments(words: &str) -> Vec<Range<usize>> {
    let Some(mut marks) = Marks::of(words) else {
        return Vec::new();
    };
    for (event, range) in parse(words) {
        marks.read(&event, &range);
    }
    marks.comments()
}

/// The `%%` marks of one parse of `words`, read event by event: a reader that already walks the
/// parse (`note_editor::parse`) finds the comments (`comments`) with no second one.
pub struct Marks<'w> {
    words: &'w str,
    marks: Vec<usize>,
    code: bool,
    head: usize,
}

impl<'w> Marks<'w> {
    /// `None` when `words` hold no `%%`: they have no comment.
    pub fn of(words: &'w str) -> Option<Self> {
        words.contains("%%").then_some(Self {
            words,
            marks: Vec::new(),
            code: false,
            head: 0,
        })
    }

    /// The next event of the parse of the words, with its bytes.
    pub fn read(&mut self, event: &Event, range: &Range<usize>) {
        /// Each `%%` in `range` of `words`, onto `marks`.
        fn marks_in(words: &str, range: Range<usize>, marks: &mut Vec<usize>) {
            let mut at = range.start;
            while let Some(found) = words[at..range.end].find("%%") {
                marks.push(at + found);
                at += found + 2;
            }
        }
        match event {
            Event::Start(Tag::CodeBlock(_)) => self.code = true,
            Event::End(TagEnd::CodeBlock) => self.code = false,
            Event::Text(_) if !self.code => marks_in(self.words, range.clone(), &mut self.marks),
            Event::Start(Tag::Table(alignments)) => self.head = alignments.len(),
            Event::End(TagEnd::TableRow) => {
                for cell in excess_cells(&self.words[range.clone()], range.start, self.head) {
                    marks_in(self.words, cell, &mut self.marks);
                }
            }
            _ => {}
        }
    }

    /// The comments, once the parse has been read to its end.
    pub fn comments(self) -> Vec<Range<usize>> {
        let end = self.words.len();
        self.marks
            .chunks(2)
            .map(|pair| match pair {
                [open, close] => *open..close + 2,
                [open] => *open..end,
                _ => unreachable!("chunks of two"),
            })
            .collect()
    }
}

/// The comments of one text (`comments`), to ask whether a place in it is inside one. Every
/// reader that leaves out a commented line (the plan's lines, Carry over) asks here, so they
/// agree about which lines a comment holds.
pub struct Commented(Vec<Range<usize>>);

impl Commented {
    pub fn of(words: &str) -> Self {
        Self(comments(words))
    }

    /// Whether byte `at` is inside a comment. The comments are in order and apart: one search
    /// finds the one that could hold `at`.
    pub fn holds(&self, at: usize) -> bool {
        self.0
            .get(self.0.partition_point(|comment| comment.end <= at))
            .is_some_and(|comment| comment.contains(&at))
    }
}

/// `words` without their comments (`comments`): the words a reader of the note sees. A step
/// that splits, copies or draws a note's words for reading takes them from here, once, before
/// it splits them, so no part of it can cut a comment in two or see a line inside one.
pub fn without_comments(words: &str) -> std::borrow::Cow<'_, str> {
    let found = comments(words);
    if found.is_empty() {
        return std::borrow::Cow::Borrowed(words);
    }
    let mut out = String::with_capacity(words.len());
    let mut at = 0;
    for comment in found {
        out.push_str(&words[at..comment.start]);
        at = comment.end;
    }
    out.push_str(&words[at..]);
    std::borrow::Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_are_found_outside_code() {
        let words = "Seen %% hidden %% seen.\n\n%%\nA block.\n\nStill hidden.\n%%\n\n`%% code %%`\n\n```\n%%\n```\n\nTail %% open";
        let found: Vec<&str> = comments(words)
            .into_iter()
            .map(|range| &words[range])
            .collect();
        assert_eq!(
            found,
            [
                "%% hidden %%",
                "%%\nA block.\n\nStill hidden.\n%%",
                "%% open"
            ]
        );
        assert!(comments("No marks here.").is_empty());
        // A row's cells past its header's are words the Reader draws: their marks count.
        let table = "| A | B |\n|---|---|\n| 1 | 2 | %% hidden %% | 3 |\n";
        let found: Vec<&str> = comments(table)
            .into_iter()
            .map(|range| &table[range])
            .collect();
        assert_eq!(found, ["%% hidden %%"]);
        assert_eq!(
            without_comments(words),
            "Seen  seen.\n\n\n\n`%% code %%`\n\n```\n%%\n```\n\nTail "
        );
    }
}
