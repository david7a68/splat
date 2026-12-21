//! The parse of a note as the Reader draws it: `[[links]]` resolved and comments left out.
use super::{FoldMark, FoldOf, Inputs, Source};
use crate::lookup::{ContentIndex, MISSING_LINK, NoteFile, WikiLink};
use crate::markdown_view::NOTE_LINK;
use pulldown_cmark::{CowStr, Event, HeadingLevel, LinkType, Tag, TagEnd};
use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;

type Read<'a> = (Event<'a>, Range<usize>);

/// How the `[[link]]` being read is drawn.
enum Wiki {
    /// As written.
    Plain,
    /// Its label, without a link.
    Label,
    Link,
    /// The index gave its words: its own events draw nothing.
    Named,
    Words,
}

struct Events<'a, 'i> {
    note: &'a str,
    inputs: &'i Inputs<'i>,
    comments: &'i [Range<usize>],
    out: Vec<Read<'a>>,
}

/// The events to draw, and the source of the words that are link destinations.
pub(super) fn events<'a>(
    note: &'a str,
    inputs: &Inputs<'_>,
    comments: &[Range<usize>],
) -> (Vec<Read<'a>>, Vec<Range<usize>>) {
    let mut read = Events {
        note,
        inputs,
        comments,
        out: Vec::new(),
    };
    let mut destinations = Vec::new();
    let mut wiki: Option<(Range<usize>, Wiki)> = None;
    // Where the closing bracket of a captioned figure is.
    let mut bracket = None;
    for (event, range) in splat_content_ui::note_editor::parse(note) {
        if splat_content_ui::spelling::destination(&event) {
            destinations.push(range.clone());
        }
        if let Some((link, how)) = &wiki {
            if matches!(event, Event::End(TagEnd::Link | TagEnd::Image)) && range == *link {
                match how {
                    Wiki::Plain => read.text(link.end - 2..link.end),
                    Wiki::Link | Wiki::Named => read.push(Event::End(TagEnd::Link), range),
                    Wiki::Label | Wiki::Words => {}
                }
                wiki = None;
                continue;
            }
            if matches!(how, Wiki::Named | Wiki::Words) {
                continue;
            }
        }
        match event {
            Event::Start(Tag::Link {
                link_type: LinkType::WikiLink { has_pothole },
                dest_url,
                ..
            }) => {
                wiki = Some((
                    range.clone(),
                    read.wiki(range, &dest_url, false, has_pothole),
                ))
            }
            Event::Start(Tag::Image {
                link_type: LinkType::WikiLink { has_pothole },
                dest_url,
                ..
            }) => {
                wiki = Some((
                    range.clone(),
                    read.wiki(range, &dest_url, true, has_pothole),
                ))
            }
            Event::Start(Tag::Link { dest_url, .. }) => {
                let url = read.destination(dest_url);
                if read.figure(&range, &url) {
                    bracket = Some(range.end);
                }
                read.link(&range, url);
            }
            Event::Text(text) if bracket == Some(range.start) && text.starts_with(')') => {
                bracket = None;
                read.push(
                    Event::Text(text[1..].to_owned().into()),
                    range.start + 1..range.end,
                );
            }
            event => read.push(event, range),
        }
    }
    (read.out, destinations)
}

impl<'a> Events<'a, '_> {
    fn text(&mut self, range: Range<usize>) {
        self.push(
            Event::Text(CowStr::Borrowed(&self.note[range.clone()])),
            range,
        );
    }

    /// Add an event without the parts of it in a comment. A line that keeps its place shows a
    /// mark where the comment starts.
    fn push(&mut self, event: Event<'a>, range: Range<usize>) {
        let first = self
            .comments
            .partition_point(|comment| comment.end <= range.start);
        let touching = |comment: &&Range<usize>| {
            comment.start < range.end || (range.is_empty() && comment.start <= range.start)
        };
        let touching: Vec<_> = self.comments[first..].iter().take_while(touching).collect();
        if touching.is_empty() {
            return self.out.push((event, range));
        }
        let holds =
            |comment: &&Range<usize>| comment.start <= range.start && range.end <= comment.end;
        let (whole, written) = (touching.iter().any(holds), self.inputs.source.written());
        match event {
            Event::Text(_) => {
                let mut at = range.start;
                for comment in touching {
                    if comment.start > at {
                        self.out.push(self.piece(at..comment.start));
                    }
                    if written && comment.start >= range.start {
                        let mark = Event::InlineHtml(CowStr::Borrowed("<!--"));
                        self.out.push((mark, comment.start..comment.start));
                    }
                    at = at.max(comment.end);
                }
                if at < range.end {
                    self.out.push(self.piece(at..range.end));
                }
            }
            Event::Code(_) | Event::InlineHtml(_) if whole => {}
            _ if whole && !written => {}
            event => self.out.push((event, range)),
        }
    }

    fn piece(&self, range: Range<usize>) -> Read<'a> {
        (
            Event::Text(CowStr::Borrowed(&self.note[range.clone()])),
            range,
        )
    }

    fn link(&mut self, range: &Range<usize>, url: CowStr<'a>) {
        let link = Tag::Link {
            link_type: LinkType::Inline,
            dest_url: url,
            title: CowStr::Borrowed(""),
            id: CowStr::Borrowed(""),
        };
        self.push(Event::Start(link), range.clone());
    }

    fn destination(&self, url: CowStr<'a>) -> CowStr<'a> {
        let Some(index) = self.inputs.index else {
            return url;
        };
        let note = relative_note(&url, index, self.inputs.from).map(CowStr::from);
        let url = note.unwrap_or(url);
        let missing = match index.reader_destination(&url, self.inputs.from) {
            Cow::Owned(missing) => Some(missing),
            Cow::Borrowed(_) => None,
        };
        missing.map_or(url, CowStr::from)
    }

    /// Whether a link is a captioned figure's, `([image](url))`. Its brackets are not drawn.
    fn figure(&mut self, range: &Range<usize>, url: &str) -> bool {
        let figure = self.note[..range.start].ends_with('(')
            && self.note[range.end..].starts_with(')')
            && self.note[range.clone()].starts_with("[image](")
            && (self.inputs.art)(url).is_some();
        if figure
            && let Some((Event::Text(text), before)) = self.out.last_mut()
            && before.end == range.start
        {
            before.end -= 1;
            *text = text[..text.len() - 1].to_owned().into();
        }
        figure
    }

    fn wiki(&mut self, range: Range<usize>, target: &str, embed: bool, pothole: bool) -> Wiki {
        let one_line = !self.note[range.clone()].contains('\n');
        let index = self.inputs.index.filter(|_| one_line);
        match index.map(|index| index.wiki_link(target, embed, self.inputs.from)) {
            None if one_line && self.inputs.source != Source::Tracked => {
                // The links work while Lookup reads the campaign.
                if embed {
                    return Wiki::Label;
                }
                self.link(
                    &range,
                    format!("{NOTE_LINK}{}", WikiLink::target(target)).into(),
                );
                Wiki::Link
            }
            None => {
                let label = self.note[range.clone()].find('|').filter(|_| pothole);
                self.text(range.start..range.start + label.map_or(2, |at| at + 1));
                Wiki::Plain
            }
            Some(WikiLink::Words(words)) => {
                self.push(Event::Text(words.into()), range);
                Wiki::Words
            }
            Some(WikiLink::Link { destination, words }) => {
                self.link(&range, destination.into());
                if pothole {
                    return Wiki::Link;
                }
                let at = self.note[range.clone()]
                    .rfind(&words)
                    .filter(|_| !words.is_empty());
                let own = at.map(|at| range.start + at..range.start + at + words.len());
                self.push(Event::Text(words.into()), own.unwrap_or(range));
                Wiki::Named
            }
        }
    }
}

/// The note link a relative Markdown link (`Places/Gate%20House.md#Door`) stands for.
pub(crate) fn relative_note(
    url: &str,
    index: &ContentIndex,
    from: Option<&NoteFile>,
) -> Option<String> {
    Some(match index.relative_link(url, from)?.target(index) {
        Ok(note) => format!("{NOTE_LINK}{note}"),
        Err(missing) => format!("{MISSING_LINK}{missing}"),
    })
}

pub(super) fn commented(comments: &[Range<usize>], at: usize) -> bool {
    let next = comments.partition_point(|comment| comment.end <= at);
    comments
        .get(next)
        .is_some_and(|comment| comment.contains(&at))
}

/// The parts of `range` outside the comments.
pub(super) fn outside(range: &Range<usize>, comments: &[Range<usize>]) -> Vec<Range<usize>> {
    let first = comments.partition_point(|comment| comment.end <= range.start);
    let touching = comments[first..]
        .iter()
        .take_while(|comment| comment.start < range.end);
    let mut at = range.start;
    let mut parts = Vec::new();
    for comment in touching {
        parts.push(at..comment.start.max(at));
        at = comment.end;
    }
    parts.push(at..range.end.max(at));
    parts.retain(|part| !part.is_empty());
    parts
}

/// The headings of the note's own words that have words under them, by their first byte.
pub(super) fn heading_folds(
    events: &[Read<'_>],
    note: &str,
    comments: &[Range<usize>],
) -> HashMap<usize, FoldMark> {
    struct Open {
        level: HeadingLevel,
        range: Range<usize>,
        /// The event after the heading.
        body: usize,
    }
    let mut folds = HashMap::new();
    let mut close = |open: Open, at: usize, end: usize| {
        if at > open.body {
            let heading = note[open.range.clone()].trim_end_matches(['\n', '\r']);
            let underline = heading.rfind('\n').filter(|_| !heading.starts_with('#'));
            let line = note[..open.range.start].rfind('\n').map_or(0, |at| at + 1);
            let mark = FoldMark {
                control: open.range.start + underline.map_or(0, |at| at + 1),
                key: FoldOf::Heading(line),
                open: true,
                end,
            };
            folds.insert(open.range.start, mark);
        }
    };
    let mut open: Vec<Open> = Vec::new();
    let mut nest = 0_usize;
    for (at, (event, range)) in events.iter().enumerate() {
        match event {
            Event::Start(Tag::BlockQuote(_) | Tag::List(_) | Tag::FootnoteDefinition(_)) => {
                nest += 1;
            }
            Event::End(TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::FootnoteDefinition) => {
                nest = nest.saturating_sub(1);
            }
            Event::Start(Tag::Heading { level, .. })
                if nest == 0 && !commented(comments, range.start) =>
            {
                while let Some(above) = open.pop_if(|above| above.level >= *level) {
                    close(above, at, range.start);
                }
                let level = *level;
                open.push(Open {
                    level,
                    range: range.clone(),
                    body: usize::MAX,
                });
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some(heading) = open.last_mut().filter(|heading| heading.body == usize::MAX)
                {
                    heading.body = at + 1;
                }
            }
            _ => {}
        }
    }
    while let Some(above) = open.pop() {
        close(above, events.len(), note.len());
    }
    folds
}
