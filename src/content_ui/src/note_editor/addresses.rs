//! A web address in plain words is a link, as in Obsidian.
use super::web_link;
use pulldown_cmark::{Event, LinkType, Tag, TagEnd};
use std::ops::Range;

type Read<'a> = (Event<'a>, Range<usize>);

/// The events of `text`, with a link around each web address in its plain words.
pub fn with_addresses<'a>(text: &'a str, events: impl Iterator<Item = Read<'a>>) -> Vec<Read<'a>> {
    if !text.contains("://") {
        return events.collect();
    }
    let piece = |range: Range<usize>| (Event::Text(text[range.clone()].into()), range);
    let mut events = events.peekable();
    let (mut out, mut closed) = (Vec::new(), 0_usize);
    while let Some((event, range)) = events.next() {
        match &event {
            Event::Start(Tag::Link { .. } | Tag::Image { .. } | Tag::CodeBlock(_)) => closed += 1,
            Event::End(TagEnd::Link | TagEnd::Image | TagEnd::CodeBlock) => closed -= 1,
            Event::Text(_) if closed == 0 => {
                let (mut at, mut end) = (range.start, range.end);
                while let Some(address) = address(text, at..end) {
                    // The parser cuts plain words at a sign such as `_`, and takes a `\` before it.
                    let goes_on = |(event, next): &Read, end| {
                        let between = text.get(end..next.start);
                        matches!(event, Event::Text(_)) && matches!(between, Some("" | "\\"))
                    };
                    while end < address.end
                        && let Some((_, more)) = events.next_if(|read| goes_on(read, end))
                    {
                        end = more.end;
                    }
                    if at < address.start {
                        out.push(piece(at..address.start));
                    }
                    at = address.end.min(end);
                    let url = unescaped(text, address.clone()).into_iter();
                    let url: String = url.map(|part| &text[part]).collect();
                    let link = Tag::Link {
                        link_type: LinkType::Autolink,
                        dest_url: url.into(),
                        title: "".into(),
                        id: "".into(),
                    };
                    let shown = address.start..at;
                    out.push((Event::Start(link), shown.clone()));
                    out.extend(unescaped(text, shown.clone()).into_iter().map(piece));
                    out.push((Event::End(TagEnd::Link), shown));
                }
                if at == range.start {
                    out.push((event, range));
                } else if at < end {
                    out.push(piece(at..end));
                }
                continue;
            }
            _ => {}
        }
        out.push((event, range));
    }
    out
}

/// `part` without each `\` that stands before a sign, as the parser reads plain words.
fn unescaped(text: &str, part: Range<usize>) -> Vec<Range<usize>> {
    let (mut kept, mut from, mut at) = (Vec::new(), part.start, part.start);
    while let Some(found) = text[at..part.end].find('\\') {
        let slash = at + found;
        at = slash + 1;
        if text[at..part.end].starts_with(|c: char| c.is_ascii_punctuation()) {
            kept.push(from..slash);
            from = at;
            at += 1;
        }
    }
    kept.push(from..part.end);
    kept
}

/// The first web address that starts in `part`. It can end after `part`.
fn address(text: &str, part: Range<usize>) -> Option<Range<usize>> {
    let starts = text[part.clone()].match_indices("http");
    starts.map(|(at, _)| part.start + at).find_map(|start| {
        let words = &text[start..];
        if !web_link(words) || text[..start].ends_with(char::is_alphanumeric) {
            return None;
        }
        let stop = |c: char| c.is_whitespace() || "<>[]|\"`“”".contains(c);
        let mut url = &words[..words.find(stop).unwrap_or(words.len())];
        // The signs after an address belong to its sentence.
        while let Some(last) = url.chars().next_back() {
            let open = || url.matches('(').count() >= url.matches(')').count();
            if last.is_alphanumeric() || "/#=&%+-$@".contains(last) || last == ')' && open() {
                break;
            }
            url = &url[..url.len() - last.len_utf8()];
        }
        let (_, host) = url.split_once("://")?;
        host.starts_with(char::is_alphanumeric)
            .then(|| start..start + url.len())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use splat_content::content::note_events;

    #[test]
    fn a_web_address_in_plain_words_is_a_link() {
        for (text, addresses) in [
            (
                "See https://a.example/x_y_z?a=1&b=2#top for more.",
                &["https://a.example/x_y_z?a=1&b=2#top"][..],
            ),
            ("Read http://a.example.", &["http://a.example"]),
            (
                "(https://a.example/keep_(ruin)), https://b.example!",
                &["https://a.example/keep_(ruin)", "https://b.example"],
            ),
            // A paste with a format puts a `\` before a sign.
            (
                r"Go to https://a.example/x\_y\_z?a=1\&b=2, or not\.",
                &["https://a.example/x_y_z?a=1&b=2"],
            ),
            ("**https://a.example**", &["https://a.example"]),
            (
                "| Map |\n|---|\n|https://a.example|\n",
                &["https://a.example"],
            ),
            ("`https://a.example` xhttps://a.example https:// http", &[]),
            ("```\nhttps://a.example\n```\n", &[]),
            (
                "[the map](https://a.example) <https://b.example>",
                &["https://a.example", "https://b.example"],
            ),
        ] {
            let read = with_addresses(text, note_events(text));
            let found: Vec<_> = read
                .iter()
                .filter_map(|(event, _)| match event {
                    Event::Start(Tag::Link { dest_url, .. }) => Some(dest_url.as_ref()),
                    _ => None,
                })
                .collect();
            assert_eq!(found, addresses, "{text:?}");
            let words = |read: &[Read]| -> String {
                let words = read.iter().filter_map(|(event, _)| match event {
                    Event::Text(words) => Some(words.to_string()),
                    _ => None,
                });
                words.collect()
            };
            let plain: Vec<_> = note_events(text).collect();
            assert_eq!(words(&read), words(&plain), "{text:?} keeps its words");
        }
    }
}
