use pulldown_cmark::{
    CowStr, DefaultBrokenLinkCallback, Event, OffsetIter, Options, Parser, RefDefs, Tag, TagEnd,
};
use std::ops::Range;

pub fn borrowed_range(text: &CowStr<'_>, parsed: &str) -> Option<Range<usize>> {
    let CowStr::Borrowed(words) = text else {
        return None;
    };
    let start = words.as_ptr().addr().checked_sub(parsed.as_ptr().addr())?;
    let end = start.checked_add(words.len())?;
    (end <= parsed.len()).then_some(start..end)
}

pub fn offset_events(text: &str, options: Options) -> OffsetEvents<'_> {
    #[allow(
        clippy::disallowed_methods,
        reason = "the one offset parse: it moves the start of a list and of an item to the marker"
    )]
    let events = Parser::new_ext(text, options).into_offset_iter();
    OffsetEvents { text, events }
}

pub struct OffsetEvents<'a> {
    text: &'a str,
    events: OffsetIter<'a, DefaultBrokenLinkCallback>,
}

impl<'a> OffsetEvents<'a> {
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

    #[test]
    fn a_link_definition_in_a_list_before_an_indented_blank_line() {
        let text = "- [x]: y\n      ";
        let events = crate::content::note_events(text);
        let link = events.reference_definitions().get("x").unwrap();
        assert_eq!(&text[link.span.clone()], "[x]: y");
        let expected = [
            Event::Start(Tag::List(None)),
            Event::Start(Tag::Item),
            Event::End(TagEnd::Item),
            Event::End(TagEnd::List(false)),
        ];
        assert_eq!(Parser::new(text).collect::<Vec<_>>(), expected);
        assert_eq!(events.map(|(event, _)| event).collect::<Vec<_>>(), expected);
    }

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
