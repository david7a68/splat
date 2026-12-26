//! The parse of a note as the Reader draws it: `[[links]]` resolved and comments left out.
use super::{FoldMark, FoldOf, Inputs, Source};
use crate::lookup::{ContentIndex, MISSING_LINK, NoteFile, WikiLink};
use crate::markdown_view::NOTE_LINK;
use pulldown_cmark::{CowStr, Event, HeadingLevel, LinkType, Tag, TagEnd};
pub(super) use splat_content::content::written::holds as commented;
use splat_content_ui::note_editor::addresses::with_addresses;
use splat_content_ui::note_editor::line_start;
use std::collections::HashMap;
use std::ops::Range;

type Read<'a> = (Event<'a>, Range<usize>);

enum Wiki {
    Plain,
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
    /// The row of the table that is read now.
    row: Range<usize>,
}

#[derive(Default)]
pub(super) struct WrittenLinks {
    /// Words that spell the destination itself.
    pub(super) destinations: Vec<Range<usize>>,
    /// Do not infer another target or a roll from these words.
    pub(super) labels: Vec<Range<usize>>,
}

pub(super) fn events<'a>(
    note: &'a str,
    inputs: &Inputs<'_>,
    comments: &[Range<usize>],
) -> (Vec<Read<'a>>, WrittenLinks) {
    let mut read = Events {
        note,
        inputs,
        comments,
        out: Vec::new(),
        row: 0..0,
    };
    let mut links = WrittenLinks::default();
    let mut wiki: Option<(Range<usize>, Wiki)> = None;
    // Where the closing bracket of a captioned figure is.
    let mut bracket = None;
    let parsed = splat_content_ui::note_editor::parse(note);
    for (event, range) in with_addresses(note, parsed) {
        // A written link owns its whole label, including any image inside it.
        if matches!(event, Event::Start(Tag::Link { .. } | Tag::Image { .. }))
            && links
                .labels
                .last()
                .is_none_or(|last| last.end <= range.start)
        {
            links.labels.push(range.clone());
        }
        if splat_content_ui::spelling::destination(&event) {
            links.destinations.push(range.clone());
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
            Event::Start(
                ref tag @ (Tag::Link {
                    link_type: LinkType::WikiLink { has_pothole },
                    ref dest_url,
                    ..
                }
                | Tag::Image {
                    link_type: LinkType::WikiLink { has_pothole },
                    ref dest_url,
                    ..
                }),
            ) => {
                let embed = matches!(tag, Tag::Image { .. });
                let how = read.wiki(range.clone(), dest_url, embed, has_pothole);
                wiki = Some((range, how));
            }
            Event::Start(Tag::Link { dest_url, .. }) => {
                // Indexed notes carry the original wiki target in a Markdown link.
                if let Some(target) = dest_url.strip_prefix(NOTE_LINK)
                    && WikiLink::attachment(target, inputs.index, inputs.from)
                {
                    wiki = Some((range, Wiki::Label));
                    continue;
                }
                let url = read.destination(dest_url);
                if read.figure(&range, &url) {
                    bracket = Some(range.end);
                }
                read.link(&range, url);
            }
            Event::Text(text) if bracket == Some(range.start) && text.starts_with(')') => {
                bracket = None;
                let rest = Event::Text(text[1..].to_owned().into());
                read.push(rest, range.start + 1..range.end);
            }
            event => read.push(event, range),
        }
    }
    (read.out, links)
}

impl<'a> Events<'a, '_> {
    fn text(&mut self, range: Range<usize>) {
        let (event, range) = self.piece(range);
        self.push(event, range);
    }

    fn push(&mut self, event: Event<'a>, range: Range<usize>) {
        if let Event::Start(Tag::TableHead | Tag::TableRow) = event {
            let words = self.note[range.clone()].trim_end().len();
            self.row = range.start..range.start + words;
        }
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
        // A hidden cell keeps its column. It goes only with its whole row.
        let part = match event {
            Event::Start(Tag::TableRow | Tag::TableCell)
            | Event::End(TagEnd::TableRow | TagEnd::TableCell) => &self.row,
            _ => &range,
        };
        let holds =
            |comment: &&Range<usize>| comment.start <= part.start && part.end <= comment.end;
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
            Event::Code(_) | Event::InlineHtml(_) | Event::Start(Tag::Link { .. }) if whole => {}
            _ if whole && !written => {}
            event => self.out.push((event, range)),
        }
    }

    fn piece(&self, range: Range<usize>) -> Read<'a> {
        let words = CowStr::Borrowed(&self.note[range.clone()]);
        (Event::Text(words), range)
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
        match url.strip_prefix(NOTE_LINK) {
            Some(note) => index.link_url(note, self.inputs.from).into(),
            None => url,
        }
    }

    fn figure(&mut self, range: &Range<usize>, url: &str) -> bool {
        let figure = self.note[..range.start].ends_with('(')
            && self.note[range.end..].starts_with(')')
            && self.note[range.clone()].starts_with("[image](")
            && self.inputs.art.is_some_and(|art| art(url).is_some());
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
        // The table parser leaves the escape before a label's separator on the target.
        let target = target.trim_end_matches('\\').trim();
        let one_line = !self.note[range.clone()].contains('\n');
        // The notes of an event hold no heading, and no page shows the Timeline as one note.
        let event = |from: &NoteFile| {
            std::path::Path::new(from.path()).ends_with(splat_campaign::timeline::FILE)
        };
        let nowhere = target.starts_with('#') && self.inputs.from.is_none_or(event);
        let index = self.inputs.index.filter(|_| one_line && !nowhere);
        if one_line
            && !(embed && crate::world::is_image(target))
            && WikiLink::attachment(target, index, self.inputs.from)
        {
            return Wiki::Label;
        }
        match index.map(|index| index.wiki_link(target, embed, self.inputs.from)) {
            None if one_line && !nowhere && self.inputs.source != Source::Tracked => {
                // The links work while Lookup reads the campaign.
                if embed {
                    return Wiki::Label;
                }
                let url = format!("{NOTE_LINK}{}", WikiLink::target(target));
                self.link(&range, url.into());
                Wiki::Link
            }
            None => {
                let label = self.note[range.clone()].find('|').filter(|_| pothole);
                self.text(range.start..range.start + label.map_or(2, |at| at + 1));
                Wiki::Plain
            }
            Some(WikiLink::Words(words)) => {
                self.push(Event::InlineHtml(words.into()), range);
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

/// The headings that can fold: something stands below them before the next heading of their level.
pub(super) fn heading_folds(
    events: &[Read<'_>],
    note: &str,
    comments: &[Range<usize>],
) -> HashMap<usize, FoldMark> {
    let mut folds = HashMap::new();
    // The heading right before this event.
    let mut above: Option<(HeadingLevel, Range<usize>)> = None;
    let mut nest = 0_usize;
    for (event, range) in events {
        let own = nest == 0 && !commented(comments, range.start);
        let next = match event {
            Event::Start(Tag::Heading { level, .. }) if own => Some(*level),
            _ => None,
        };
        if let Some((level, heading)) = above.take()
            && next.is_none_or(|next| next > level)
        {
            let words = note[heading.clone()].trim_end_matches(['\n', '\r']);
            let underline = words.rfind('\n').filter(|_| !words.starts_with('#'));
            let mark = FoldMark {
                control: heading.start + underline.map_or(0, |at| at + 1),
                key: FoldOf::Heading(line_start(note, heading.start)),
                open: true,
                end: heading.end,
            };
            folds.insert(heading.start, mark);
        }
        match event {
            Event::Start(Tag::BlockQuote(_) | Tag::List(_) | Tag::FootnoteDefinition(_)) => {
                nest += 1;
            }
            Event::End(TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::FootnoteDefinition) => {
                nest = nest.saturating_sub(1);
            }
            Event::End(TagEnd::Heading(level)) if own => above = Some((*level, range.clone())),
            _ => {}
        }
    }
    folds
}
