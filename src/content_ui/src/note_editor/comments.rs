//! Obsidian's comments: `%%` starts one and the next `%%` ends it, over blocks too. In code it is a word.
//! A comment with no end runs to the end of the words.
use super::{excess_cells, parse, projection::copy_except};
use pulldown_cmark::{Event, Tag, TagEnd};
use std::ops::Range;

pub fn comments(words: &str) -> Vec<Range<usize>> {
    let Some(mut marks) = Marks::of(words) else {
        return Vec::new();
    };
    for (event, range) in parse(words) {
        marks.read(&event, &range);
    }
    marks.comments()
}

pub struct Marks<'w> {
    words: &'w str,
    marks: Vec<usize>,
    code: bool,
    head: usize,
}

impl<'w> Marks<'w> {
    pub fn of(words: &'w str) -> Option<Self> {
        words.contains("%%").then_some(Self {
            words,
            marks: Vec::new(),
            code: false,
            head: 0,
        })
    }

    pub fn read(&mut self, event: &Event, range: &Range<usize>) {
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

    pub fn comments(self) -> Vec<Range<usize>> {
        let (pairs, last) = self.marks.as_chunks::<2>();
        pairs
            .iter()
            .map(|&[open, close]| open..close + 2)
            .chain(last.first().map(|&open| open..self.words.len()))
            .collect()
    }
}

pub struct Commented(Vec<Range<usize>>);

impl Commented {
    pub fn of(words: &str) -> Self {
        Self(comments(words))
    }

    pub fn holds(&self, at: usize) -> bool {
        self.0
            .get(self.0.partition_point(|comment| comment.end <= at))
            .is_some_and(|comment| comment.contains(&at))
    }
}

pub fn without_comments(words: &str) -> std::borrow::Cow<'_, str> {
    let found = comments(words);
    if found.is_empty() {
        return std::borrow::Cow::Borrowed(words);
    }
    std::borrow::Cow::Owned(copy_except(words, 0..words.len(), found))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_are_found_outside_code() {
        // A row's cells past its header's are words the Reader draws: their marks count.
        for (words, found) in [
            ("Seen %% hidden %% seen.", &["%% hidden %%"][..]),
            (
                "%%\nA block.\n\nMore.\n%%\n\nSeen.",
                &["%%\nA block.\n\nMore.\n%%"],
            ),
            ("`%% code %%`\n\n```\n%%\n```\n\nTail %% open", &["%% open"]),
            (
                "| A |\n|---|\n| 1 | %% hidden %% | 3 |\n",
                &["%% hidden %%"],
            ),
            ("No marks here.", &[]),
        ] {
            let ranges = comments(words).into_iter();
            assert_eq!(ranges.map(|range| &words[range]).collect::<Vec<_>>(), found);
            let without = found
                .iter()
                .fold(words.to_owned(), |words, c| words.replace(c, ""));
            assert_eq!(without_comments(words), without);
        }
    }
}
