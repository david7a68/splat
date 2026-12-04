//! Small reads of the one parse of a note's words (`note_editor::parse`), with source offsets,
//! for a caller that asks what is at a byte: the block that holds it, and the task item on its
//! line. Each reads the words once (O(the words)); call one on an act of the DM (a press, a
//! key), never on a frame.
use super::parse;
use pulldown_cmark::{Event, Tag, TagEnd};
use std::ops::Range;

/// A block of the parse: its kind (with a heading's level, a list's numbering, a quote's kind)
/// and its bytes in the words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub kind: TagEnd,
    pub range: Range<usize>,
}

/// A task item's box on its line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    /// The line the box is on, without its `\n`.
    pub line: Range<usize>,
    /// The box's bytes (`[ ]` or `[x]`).
    pub marker: Range<usize>,
    pub done: bool,
}

/// The innermost block of `words` that holds byte `at` (a list item in a list, a paragraph in a
/// quote, a cell in a table's row): its bytes start at or before `at` and end after it. `None`
/// outside every block (a blank line between two).
pub fn block_at(words: &str, at: usize) -> Option<Block> {
    let mut found = None;
    for (event, range) in parse(words) {
        if range.start > at {
            break;
        }
        if let Event::Start(tag) = &event
            && block(tag)
            && at < range.end
        {
            found = Some(Block {
                kind: tag.to_end(),
                range,
            });
        }
    }
    found
}

/// The task item whose box is on the line that holds byte `at` of `words`.
pub fn task_at(words: &str, at: usize) -> Option<Task> {
    let start = words[..at.min(words.len())]
        .rfind('\n')
        .map_or(0, |n| n + 1);
    let end = words[start..].find('\n').map_or(words.len(), |n| start + n);
    parse(words).find_map(|(event, range)| match event {
        Event::TaskListMarker(done) if (start..=end).contains(&range.start) => Some(Task {
            line: start..end,
            marker: range,
            done,
        }),
        _ => None,
    })
}

/// Whether `tag` starts a block, not words inside one.
pub(super) const fn block(tag: &Tag) -> bool {
    !matches!(
        tag,
        Tag::Emphasis
            | Tag::Strong
            | Tag::Strikethrough
            | Tag::Superscript
            | Tag::Subscript
            | Tag::Link { .. }
            | Tag::Image { .. }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The block and the task at a byte, as the parse reads them: the innermost block, and a
    /// task box only on its own line.
    #[test]
    fn a_byte_names_its_block_and_its_task() {
        let words = "# Camp\n\n- [x] Fed the horses\n- [ ] Watch\n  more\n\n> Quiet\n";
        let at = |needle: &str| words.find(needle).expect("in the words");
        let kind = |needle: &str| block_at(words, at(needle)).map(|block| block.kind);
        assert_eq!(
            kind("Camp"),
            Some(TagEnd::Heading(pulldown_cmark::HeadingLevel::H1))
        );
        assert_eq!(kind("Fed"), Some(TagEnd::Item));
        assert_eq!(
            kind("Quiet"),
            Some(TagEnd::Paragraph),
            "a paragraph in a quote"
        );
        assert_eq!(block_at(words, at("\n\n- [x]") + 1), None, "a blank line");
        let fed = task_at(words, at("horses")).expect("a task");
        assert_eq!(&words[fed.line.clone()], "- [x] Fed the horses");
        assert_eq!(&words[fed.marker.clone()], "[x]");
        assert!(fed.done);
        let watch = task_at(words, at("Watch")).expect("a task");
        assert!(!watch.done);
        assert_eq!(
            task_at(words, at("more")),
            None,
            "the item's next line has no box"
        );
        assert_eq!(task_at(words, at("Camp")), None);
    }
}
