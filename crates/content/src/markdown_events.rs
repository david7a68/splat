//! The one parse of Markdown with source offsets. Every reader that needs an event's bytes goes
//! through [`offset_events`]; Clippy bans `Parser::into_offset_iter` elsewhere (`clippy.toml`).
use pulldown_cmark::{
    CowStr, DefaultBrokenLinkCallback, Event, OffsetIter, Options, Parser, RefDefs, Tag, TagEnd,
};
use std::ops::Range;

/// Where the parser borrowed the words from. A value it made (for example by
/// unescaping an HTML entity) has no matching slice.
pub fn borrowed_range(text: &CowStr<'_>, parsed: &str) -> Option<Range<usize>> {
    let CowStr::Borrowed(words) = text else {
        return None;
    };
    let start = words.as_ptr().addr().checked_sub(parsed.as_ptr().addr())?;
    let end = start.checked_add(words.len())?;
    (end <= parsed.len()).then_some(start..end)
}

/// The events of `text` with their source bytes, as pulldown-cmark gives them, except that a
/// list or a list item starts at its first marker (`-`, `*`, `+`, `1.`).
///
/// pulldown-cmark 0.13 starts an item indented by a tab before its marker: at the tab, or one
/// byte before it, which is the line break of the line before. Read as given, such an item
/// takes that line as its own too. An item indented by spaces starts at its marker.
pub fn offset_events(text: &str, options: Options) -> OffsetEvents<'_> {
    #[allow(
        clippy::disallowed_methods,
        reason = "the one offset parse: it moves the start of a list and of an item to the marker"
    )]
    let events = Parser::new_ext(text, options).into_offset_iter();
    OffsetEvents { text, events }
}

/// The events of [`offset_events`].
pub struct OffsetEvents<'a> {
    text: &'a str,
    events: OffsetIter<'a, DefaultBrokenLinkCallback>,
}

impl<'a> OffsetEvents<'a> {
    /// The link reference definitions (`[label]: url`) read so far.
    pub fn reference_definitions(&self) -> &RefDefs<'_> {
        self.events.reference_definitions()
    }
}

impl<'a> Iterator for OffsetEvents<'a> {
    type Item = (Event<'a>, Range<usize>);

    fn next(&mut self) -> Option<Self::Item> {
        let (event, mut range) = self.events.next()?;
        if matches!(
            event,
            Event::Start(Tag::List(_) | Tag::Item) | Event::End(TagEnd::List(_) | TagEnd::Item)
        ) {
            // Only a line break and the indentation lie between the given start and the
            // marker; a quote mark (`>`) on the marker's line stays before it, as given.
            range.start += self.text[range.clone()]
                .bytes()
                .take_while(|byte| matches!(byte, b'\n' | b'\r' | b' ' | b'\t'))
                .count();
        }
        Some((event, range))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The line from each list's and each item's start, for every way to indent an item.
    #[test]
    fn a_list_and_an_item_start_at_the_marker() {
        for (text, starts) in [
            ("- a\n  - b\n", ["- a", "- b"]),
            ("- a\n\t- b\n", ["- a", "- b"]),
            ("- a\n\n\t- b\n", ["- a", "- b"]),
            ("1. a\n\t1. b\n", ["1. a", "1. b"]),
            ("- a\r\n\t- b\r\n", ["- a", "- b"]),
            ("> - a\n>\t- b\n", ["- a", "- b"]),
        ] {
            let items: Vec<_> = offset_events(text, Options::empty())
                .filter(|(event, _)| {
                    matches!(
                        event,
                        Event::Start(Tag::List(_) | Tag::Item)
                            | Event::End(TagEnd::List(_) | TagEnd::Item)
                    )
                })
                .map(|(event, range)| {
                    let line = text[range.start..].lines().next().unwrap_or_default();
                    (event, line.trim_end())
                })
                .collect();
            let firsts: Vec<_> = items.iter().map(|(_, first)| *first).collect();
            // Each list and its first item start together; the outer item ends last.
            assert_eq!(
                firsts,
                [
                    starts[0], starts[0], starts[1], starts[1], starts[1], starts[1], starts[0],
                    starts[0]
                ],
                "{text:?}: {items:?}"
            );
        }
    }
}
