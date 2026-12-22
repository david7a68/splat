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
        let words = "# Camp\n\n- [ ] Watch\n  more\n\n> Quiet\n\n---\n";
        for (at, tag) in [
            ("Camp", TagEnd::Heading(pulldown_cmark::HeadingLevel::H1)),
            ("more", TagEnd::Item),
            ("Quiet", TagEnd::Paragraph),
        ] {
            let block = block_at(words, words.find(at).unwrap()).unwrap();
            assert_eq!(block.kind, Kind::Tag(tag));
        }
        let rule = block_at(words, words.len() - 3).unwrap();
        assert_eq!(rule.kind, Kind::Rule);
        assert_eq!(block_at(words, 7), None, "a blank line");
    }
}
