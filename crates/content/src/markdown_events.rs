use crate::content::links::percent_decoded;
use pulldown_cmark::{
    CowStr, DefaultBrokenLinkCallback, Event, LinkType, OffsetIter, Options, Parser, RefDefs, Tag,
    TagEnd,
};
use std::{
    collections::{HashSet, VecDeque},
    ops::Range,
};

pub fn borrowed_range(text: &CowStr<'_>, parsed: &str) -> Option<Range<usize>> {
    let CowStr::Borrowed(words) = text else {
        return None;
    };
    let start = words.as_ptr().addr().checked_sub(parsed.as_ptr().addr())?;
    let end = start.checked_add(words.len())?;
    (end <= parsed.len()).then_some(start..end)
}

type Read<'a> = (Event<'a>, Range<usize>);

pub fn offset_events(text: &str, options: Options) -> OffsetEvents<'_> {
    let events = parsed(text, options);
    let texts = text_definitions(text, options, events.reference_definitions());
    OffsetEvents {
        text,
        options,
        events,
        texts,
        given: 0,
        waiting: VecDeque::new(),
        open: Vec::new(),
    }
}

#[allow(
    clippy::disallowed_methods,
    reason = "the one offset parse: it moves the start of a list and of an item to the marker, and \
              gives a definition whose words are text as a paragraph"
)]
fn parsed(text: &str, options: Options) -> OffsetIter<'_, DefaultBrokenLinkCallback> {
    Parser::new_ext(text, options).into_offset_iter()
}

/// What the words after `[key]:` are. To the parser each such line is the definition of a link. The
/// DM also writes a footnote (`[^1]: Hob`) and `[Owner]: Hob` that way.
#[derive(PartialEq)]
enum Defines {
    Destination,
    /// A destination only when a link with its own words uses it, as `[him][h]` does. With `[Owner]`
    /// alone, Splat cannot tell the name of a note from an ordinary word.
    Name,
    Text,
}

impl Defines {
    /// `angled`: the words stand in `<>`.
    fn of(key: &str, words: &str, angled: bool) -> Self {
        if names_file(words) {
            Self::Destination
        } else if key.starts_with('^') || holds_link(words) {
            Self::Text
        } else if angled || !only_a_name(words) {
            Self::Destination
        } else {
            Self::Name
        }
    }
}

/// Whether these words of a definition can be ordinary words: no sign of a path, of an address or of
/// a coding is in them. A full stop at the end is the end of a sentence. Nobody writes `<Hob>` as
/// text, so the signs `<>` make a name a destination.
pub fn only_a_name(words: &str) -> bool {
    !words
        .trim_end_matches('.')
        .contains(['/', '%', '#', '.', ':'])
}

/// Whether these words of a definition are the path of a note, also when no link uses it.
pub(crate) fn names_file(words: &str) -> bool {
    let path = percent_decoded(words).unwrap_or_default();
    let file = path.split('#').next().unwrap_or_default();
    file.to_ascii_lowercase().ends_with(".md") && !holds_link(file)
}

fn holds_link(words: &str) -> bool {
    words.contains("[[") || words.contains("](")
}

/// The definitions whose words are text, in order. A note can have thousands of them, so each step
/// finds its definitions by their place.
fn text_definitions(text: &str, options: Options, all: &RefDefs<'_>) -> Vec<Range<usize>> {
    let (mut texts, mut names) = (Vec::new(), Vec::new());
    let mut spans = Vec::new();
    for (key, definition) in all.iter() {
        let at = definition.span.clone();
        let (_, after) = text[at.clone()].split_once("]:").unwrap_or_default();
        let angled = after
            .trim_start_matches([' ', '\t', '\n', '>'])
            .starts_with('<');
        spans.push(at.clone());
        match Defines::of(key, &definition.dest, angled) {
            Defines::Destination => {}
            Defines::Name => names.push(at),
            Defines::Text => texts.push(at),
        }
    }
    if spans.is_empty() {
        return texts;
    }
    spans.sort_unstable_by_key(|at| at.start);
    let again = defined_again(text, all, &spans);
    if !names.is_empty() || !again.is_empty() {
        // The definitions that a link uses, and the lines that a block has as its words.
        let (mut used, mut taken) = (HashSet::new(), HashSet::new());
        for (event, at) in parsed(text, options) {
            let link = match &event {
                Event::Start(
                    Tag::Link { link_type, id, .. } | Tag::Image { link_type, id, .. },
                ) => Some((link_type, id)),
                _ => None,
            };
            if let Some((LinkType::Reference | LinkType::Collapsed, id)) = link
                && let Some(definition) = all.get(id)
            {
                used.insert(definition.span.start);
            }
            let words = matches!(
                event,
                Event::Text(_) | Event::Code(_) | Event::Html(_) | Event::InlineHtml(_)
            );
            if words || link.is_some() {
                let first = again.partition_point(|line| line.start < at.start);
                let own = again[first..].iter().map(|line| line.start);
                taken.extend(own.take_while(|start| *start < at.end));
            }
        }
        names.retain(|name| !used.contains(&name.start));
        texts.extend(again.into_iter().filter(|at| !taken.contains(&at.start)));
    }
    texts.extend(names);
    texts.sort_unstable_by_key(|at| at.start);
    texts
}

/// The lines that can define a key a second time, in order. The parser gives nothing of such a
/// definition, and no link uses it. A line in a paragraph or in code is no definition: the caller
/// takes it out. `spans`: the definitions that the parser has, in order.
fn defined_again(text: &str, all: &RefDefs<'_>, spans: &[Range<usize>]) -> Vec<Range<usize>> {
    let marks = |c: char| " \t>-*+.)".contains(c) || c.is_ascii_digit();
    let mut end = 0;
    let lines = text.split_inclusive('\n').filter_map(|line| {
        end += line.len();
        let words = line.trim_start_matches(marks);
        let at = end - words.len();
        let (key, after) = words.strip_prefix('[')?.split_once("]:")?;
        let after = after.trim_start();
        let own = after.strip_prefix('<');
        let ends: &[char] = if own.is_some() { &['>'] } else { &[' ', '\t'] };
        let dest = own.unwrap_or(after).trim_end().split(ends).next()?;
        let text =
            all.get(key).is_some() && Defines::of(key, dest, own.is_some()) != Defines::Destination;
        let before = spans.partition_point(|span| span.start <= at);
        let read = before > 0 && spans[before - 1].contains(&at);
        (text && !read).then(|| at..at + words.trim_end().len())
    });
    lines.collect()
}

pub struct OffsetEvents<'a> {
    text: &'a str,
    options: Options,
    events: OffsetIter<'a, DefaultBrokenLinkCallback>,
    /// The definitions whose words are text, in order, and how many of them were given.
    texts: Vec<Range<usize>>,
    given: usize,
    waiting: VecDeque<Read<'a>>,
    /// Where the words of each open link end, when the link is text.
    open: Vec<Option<usize>>,
}

impl<'a> OffsetEvents<'a> {
    /// Each definition of a destination, also when no link uses it: the destination, and where the
    /// definition stands.
    pub fn definitions(&self) -> impl Iterator<Item = (&CowStr<'_>, Range<usize>)> {
        let all = self.events.reference_definitions().iter();
        all.filter(|(_, definition)| !self.is_text(&definition.span))
            .map(|(_, definition)| (&definition.dest, definition.span.clone()))
    }

    /// The same for the key of one link.
    pub fn definition<'s>(&'s self, key: &'s str) -> Option<(&'s CowStr<'s>, Range<usize>)> {
        let definition = self.events.reference_definitions().get(key)?;
        (!self.is_text(&definition.span)).then(|| (&definition.dest, definition.span.clone()))
    }

    /// Whether a line defines the key of a link: a change of it can change words in other blocks.
    pub fn defines(&self) -> bool {
        self.events.reference_definitions().iter().next().is_some()
    }

    fn is_text(&self, definition: &Range<usize>) -> bool {
        let start = definition.start;
        self.texts
            .binary_search_by_key(&start, |at| at.start)
            .is_ok()
    }

    /// A definition as the paragraph that the DM wrote. The parser reads its words without the first
    /// bracket, so it finds no definition there.
    fn paragraph(&mut self, at: Range<usize>) {
        let own = at.start + 1;
        let bracket = self.text[at.start..own].into();
        let words = self.one_paragraph(own..at.end);
        let words = words.unwrap_or_else(|| self.lines(own..at.end));
        self.waiting.extend([
            (Event::Start(Tag::Paragraph), at.clone()),
            (Event::Text(bracket), at.start..own),
        ]);
        self.waiting.extend(words);
        self.waiting.push_back((Event::End(TagEnd::Paragraph), at));
    }

    /// What is in the paragraph that these words are, when they are one paragraph.
    fn one_paragraph(&self, at: Range<usize>) -> Option<Vec<Read<'a>>> {
        let moved = |(event, part): Read<'a>| (event, at.start + part.start..at.start + part.end);
        let words: &'a str = &self.text[at.clone()];
        let mut read: Vec<_> = parsed(words, self.options).map(moved).collect();
        let starts = |(event, _): &&Read| matches!(event, Event::Start(Tag::Paragraph));
        let one =
            read.first().as_ref().is_some_and(starts) && read.iter().filter(starts).count() == 1;
        let end = matches!(read.last(), Some((Event::End(TagEnd::Paragraph), _)));
        (one && end).then(|| {
            read.pop();
            read.split_off(1)
        })
    }

    /// The words of a definition that go on in a quotation, or that look like the start of a list or
    /// of a heading: each line without its quote marks.
    fn lines(&self, at: Range<usize>) -> Vec<Read<'a>> {
        let text: &'a str = self.text;
        let mut read = Vec::new();
        let (mut next, mut before) = (at.start, None);
        for line in text[at].split_inclusive('\n') {
            let from = next;
            next += line.len();
            let end = from + line.trim_end_matches(['\r', '\n']).len();
            let mut start = from;
            if let Some(before) = before {
                read.push((Event::SoftBreak, before..from));
                let words = text[from..end].trim_start_matches([' ', '\t', '>']);
                start = end - words.len();
            }
            before = Some(end);
            let words = self.one_paragraph(start..end);
            let text = || vec![(Event::Text(text[start..end].into()), start..end)];
            read.extend(words.unwrap_or_else(text));
        }
        read
    }

    /// The brackets of a link whose definition is text are words.
    fn without_text_links(&mut self, event: Event<'a>, at: Range<usize>) -> Read<'a> {
        let words = |at: Range<usize>| (Event::Text(self.text[at.clone()].into()), at);
        match &event {
            Event::Start(
                tag @ (Tag::Link { link_type, id, .. } | Tag::Image { link_type, id, .. }),
            ) => {
                // A link with its destination in it has no key.
                let definition = self.events.reference_definitions().get(id);
                let text = definition.is_some_and(|definition| self.is_text(&definition.span));
                let link = &self.text[at.clone()];
                let end = match link_type {
                    LinkType::Reference => link.rfind("]["),
                    _ => link.trim_end_matches("[]").len().checked_sub(1),
                };
                let end = end.filter(|_| text).map(|end| at.start + end);
                self.open.push(end);
                if end.is_some() {
                    let mark = 1 + usize::from(matches!(tag, Tag::Image { .. }));
                    return words(at.start..at.start + mark);
                }
            }
            Event::End(TagEnd::Link | TagEnd::Image) => {
                if let Some(end) = self.open.pop().flatten() {
                    return words(end..at.end);
                }
            }
            _ => {}
        }
        (event, at)
    }
}

impl<'a> Iterator for OffsetEvents<'a> {
    type Item = Read<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(read) = self.waiting.pop_front() {
            return Some(read);
        }
        let next = self.events.next().map(|(event, mut range)| {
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
            (event, range)
        });
        while let Some(text) = self.texts.get(self.given).cloned() {
            let before = match &next {
                None => true,
                Some((Event::End(_), at)) => at.contains(&text.start),
                Some((_, at)) => text.start < at.start,
            };
            if !before {
                break;
            }
            self.given += 1;
            self.paragraph(text);
        }
        let next = next.map(|(event, at)| self.without_text_links(event, at));
        self.waiting.extend(next);
        self.waiting.pop_front()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_definition_in_a_list_before_an_indented_blank_line() {
        let text = "- [x]: y/z\n      ";
        let events = crate::content::note_events(text);
        let (_, link) = events.definition("x").unwrap();
        assert_eq!(&text[link], "[x]: y/z");
        let expected = [
            Event::Start(Tag::List(None)),
            Event::Start(Tag::Item),
            Event::End(TagEnd::Item),
            Event::End(TagEnd::List(false)),
        ];
        assert_eq!(Parser::new(text).collect::<Vec<_>>(), expected);
        assert_eq!(events.map(|(event, _)| event).collect::<Vec<_>>(), expected);
    }

    /// The words that a reader gets for each line, with `<…>` around a link. A definition whose words
    /// are text is a paragraph, and its key is no link.
    #[test]
    fn a_definition_is_a_destination_or_words() {
        for (text, wanted) in [
            // A footnote is text, also one that looks like a list or that stands two times.
            ("Met.[^1]\n\n[^1]: Hob", "Met.[^1]|[^1]: Hob|"),
            ("Met.[^1]\n\n[^1]: 1.", "Met.[^1]|[^1]: 1.|"),
            (
                "[^1]: Hob \"by [Mara](Mara.md)\"",
                "[^1]: Hob \"by <Mara>\"|",
            ),
            ("[a][^1]\n\n[^1]: Hob", "[a][^1]|[^1]: Hob|"),
            (
                "> [^1]: [x](X.md)\n> [^1]: [y](Y.md)",
                "[^1]: <x>|[^1]: <y>|",
            ),
            ("- [^1]:\n  Hob\n- b", "[^1]: Hob|b"),
            (
                "> [^1]: Hob\n> \"by [Mara](Mara.md)\"\n\nb",
                "[^1]: Hob \"by <Mara>\"|b|",
            ),
            // A full stop ends a sentence, and makes no path.
            ("[Owner]\n\n[Owner]: Hob.", "[Owner]|[Owner]: Hob.|"),
            // The name alone is a destination when a link with its own words uses it.
            (
                "[Owner] is out.\n\n[Owner]: Hob\nMore.",
                "[Owner] is out.|[Owner]: Hob|More.|",
            ),
            (
                "[him][Owner] or [Owner].\n\n[Owner]: Hob",
                "<him> or <Owner>.|",
            ),
            (
                "[Owner]\n\n[owner]: Hob\n[OWNER]: [x](X.md)",
                "[Owner]|[owner]: Hob|[OWNER]: <x>|",
            ),
            // Paths and signs.
            ("[him]\n\n[him]: <Hob>", "<him>|"),
            ("[^1]\n\n[^1]: Hob.md\n[^1]: Hob.md", "<^1>|"),
            (
                "[a]\n\n[a]: b/c\n\n```\n[a]: Hob\n```\nd\n[a]: Hob",
                "<a>|[a]: Hob\nd <a>: Hob|",
            ),
        ] {
            let mut read = String::new();
            for (event, at) in offset_events(text, Options::empty()) {
                match event {
                    Event::Start(Tag::Link { .. }) => read.push('<'),
                    Event::End(TagEnd::Link) => read.push('>'),
                    Event::End(TagEnd::Paragraph) => read.push('|'),
                    Event::SoftBreak => read.push(' '),
                    Event::Text(words) => {
                        assert_eq!(text[at], *words);
                        read.push_str(&words);
                    }
                    _ => {}
                }
            }
            assert_eq!(read, wanted, "{text:?}");
        }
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
