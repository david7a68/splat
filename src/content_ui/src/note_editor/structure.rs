//! What is at a byte of a note. Each reads the whole note: call one on a press or a key.
use super::parse;
use pulldown_cmark::{Event, Tag, TagEnd};
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub kind: Kind,
    pub range: Range<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Tag(TagEnd),
    Rule,
}

pub fn block_at(words: &str, at: usize) -> Option<Block> {
    let mut found = None;
    for (event, range) in parse(words) {
        if range.start > at {
            break;
        }
        let kind = match &event {
            Event::Start(tag) if block(tag) => Kind::Tag(tag.to_end()),
            Event::Rule => Kind::Rule,
            _ => continue,
        };
        if at < range.end {
            found = Some(Block { kind, range });
        }
    }
    found
}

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

    #[test]
    fn a_byte_names_its_block() {
        let words = "# Camp\n\n- [x] Fed the horses\n- [ ] Watch\n  more\n\n> Quiet\n";
        let at = |needle: &str| words.find(needle).expect("in the words");
        let kind = |needle: &str| block_at(words, at(needle)).map(|block| block.kind);
        assert_eq!(
            kind("Camp"),
            Some(Kind::Tag(TagEnd::Heading(pulldown_cmark::HeadingLevel::H1)))
        );
        assert_eq!(kind("Fed"), Some(Kind::Tag(TagEnd::Item)));
        assert_eq!(
            kind("Quiet"),
            Some(Kind::Tag(TagEnd::Paragraph)),
            "a paragraph in a quote"
        );
        // A rule holds no words, and is a block all the same.
        assert_eq!(
            block_at("---", 1).map(|block| block.kind),
            Some(Kind::Rule),
            "a rule is a block"
        );
        assert_eq!(block_at(words, at("\n\n- [x]") + 1), None, "a blank line");
    }
}
