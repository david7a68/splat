//! The words that the open text area shows are the Markdown without its marks. A gap collapses marks
//! to one caret stop, and a pair keeps two marks together when an edit crosses one of them.
use super::{comments, floor_boundary, parse, replaced_text};
use pulldown_cmark::{Event, LinkType, Tag, TagEnd};
use std::ops::Range;

pub(super) fn copy_except(
    source: &str,
    range: Range<usize>,
    omit: impl IntoIterator<Item = Range<usize>>,
) -> String {
    let mut copied = String::with_capacity(range.len());
    let mut at = range.start;
    for piece in omit {
        if piece.start < range.end && piece.end > at {
            copied.push_str(&source[at..piece.start.max(at)]);
            at = piece.end.min(range.end);
        }
    }
    copied.push_str(&source[at..range.end]);
    copied
}

fn implicit_target(link: LinkType) -> bool {
    matches!(
        link,
        LinkType::WikiLink { has_pothole: false } | LinkType::Collapsed | LinkType::Shortcut
    )
}

impl super::NoteModel {
    pub(super) fn paste_copied_link(&mut self, markdown: &str) -> Option<super::history::Edit> {
        let selected = self.view()?.selection.range();
        if selected.is_empty() || markdown.contains(['\n', '\r']) {
            return None;
        }
        let map = self.projection()?;
        let link = map.pairs.iter().find(|pair| {
            pair.link.is_some()
                && map.shown(pair.inner.start) == map.shown(selected.start)
                && map.shown(pair.inner.end) == map.shown(selected.end)
        })?;
        let start = self.seat()?.start().get();
        let range = start + link.outer.start..start + link.outer.end;
        let old = &self.source()[range.clone()];
        if old.starts_with('!') || old == markdown {
            return None;
        }
        let markdown = if self.active_cell().is_some() {
            super::table::escape_pipes("", markdown, |_| {})
        } else {
            markdown.into()
        };
        let mut candidate = self.source().to_owned();
        candidate.replace_range(range.clone(), &markdown);
        let inserted = range.start..range.start + markdown.len();
        if !Projection::in_note(&candidate, inserted)
            .pairs
            .iter()
            .any(|pair| pair.link.is_some() && pair.outer == (0..markdown.len()))
        {
            return None;
        }
        self.pick(range, &markdown, super::history::LinkEdit::Insert)
    }

    pub fn link_around(&self, range: Range<usize>) -> Option<(Range<usize>, Range<usize>)> {
        let at = range.start;
        let seat = match self.link_context(at)? {
            super::LinkContext::Prose => self.press_text(self.byte(at)),
            super::LinkContext::Table => {
                let table = self.table_at(at)?;
                table.words(table.at(at)?)?
            }
        };
        let start = seat.start;
        let at = at.checked_sub(start)?;
        let end = range.end.saturating_sub(start).max(at.saturating_add(1));
        Projection::in_note(self.source(), seat)
            .pairs
            .into_iter()
            .find(|pair| {
                pair.outer.start < end
                    && at < pair.outer.end
                    && !matches!(pair.link, None | Some(LinkType::Autolink | LinkType::Email))
            })
            .map(|pair| {
                (
                    start + pair.outer.start..start + pair.outer.end,
                    start + pair.inner.start..start + pair.inner.end,
                )
            })
    }
}

#[derive(Clone, Debug)]
pub(super) struct Gap {
    bytes: Range<usize>,
    shown: usize,
    caret: usize,
}

#[derive(Clone, Debug)]
pub(super) struct Pair {
    pub outer: Range<usize>,
    pub inner: Range<usize>,
    pub link: Option<LinkType>,
}

impl Pair {
    /// Children close before their parents, so the next pair sees the range that this one grew.
    fn include_marks(&self, range: &mut Range<usize>) -> bool {
        if range.start <= self.inner.start && self.inner.end <= range.end {
            range.start = range.start.min(self.outer.start);
            range.end = range.end.max(self.outer.end);
            true
        } else {
            false
        }
    }

    fn emphasis(&self, source: &str) -> bool {
        source[self.outer.start..].starts_with(['*', '_', '~'])
    }

    fn bare_wiki(&self) -> bool {
        matches!(self.link, Some(LinkType::WikiLink { has_pothole: false }))
    }

    fn implicit_reference(&self) -> bool {
        self.link.is_some_and(implicit_target) && !self.bare_wiki()
    }

    fn closing(&self, source: &str) -> String {
        if self.implicit_reference() {
            format!("][{}]", &source[self.inner.clone()])
        } else {
            source[self.inner.end..self.outer.end].to_owned()
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Projection {
    text: String,
    pub(super) gaps: Vec<Gap>,
    pairs: Vec<Pair>,
    prefixes: Vec<Range<usize>>,
    pub(super) comments: Vec<Range<usize>>,
    escapes: Vec<usize>,
}

impl Projection {
    #[cfg(test)]
    pub fn new(context: &str, start: usize) -> Self {
        Self::in_note(context, start..context.len())
    }

    pub fn in_note(context: &str, seat: Range<usize>) -> Self {
        let end = floor_boundary(context, seat.end);
        let start = floor_boundary(context, seat.start).min(end);
        let source = &context[start..end];
        let inside = |r: &Range<usize>| r.start >= start && r.end <= end;
        let parsed = Marks::read(context, Some(&seat));
        let local = |range: Range<usize>| {
            range.start.saturating_sub(start)..range.end.saturating_sub(start)
        };
        let mut comments: Vec<_> = parsed
            .comments
            .into_iter()
            .filter(inside)
            .map(local)
            .collect();
        comments.sort_unstable_by_key(|range| range.start);
        comments.dedup_by(|next, last| {
            if next.start >= last.end {
                return false;
            }
            last.end = last.end.max(next.end);
            true
        });
        // Nothing parsed inside a comment can own a second, independent mark.
        let overlaps = |r: &Range<usize>| {
            comments
                .get(comments.partition_point(|c| c.end <= r.start))
                .is_some_and(|c| c.start < r.end)
        };
        let pairs: Vec<_> = parsed
            .pairs
            .into_iter()
            .filter(|p| inside(&p.outer))
            .map(|p| Pair {
                outer: local(p.outer),
                inner: local(p.inner),
                ..p
            })
            .filter(|p| {
                !overlaps(&(p.outer.start..p.inner.start)) && !overlaps(&(p.inner.end..p.outer.end))
            })
            .collect();
        let mut prefixes: Vec<_> = parsed
            .prefixes
            .into_iter()
            .filter(inside)
            .map(local)
            .filter(|r| !overlaps(r))
            .collect();
        prefixes.sort_unstable_by_key(|r| r.start);
        let mut marks: Vec<_> = prefixes
            .iter()
            .chain(&comments)
            .map(|r| (r.clone(), r.end))
            .collect();
        let escapes: Vec<_> = parsed
            .escapes
            .into_iter()
            .filter(|&pos| pos >= start && pos + 1 < end)
            .map(|pos| pos - start)
            .filter(|&pos| !overlaps(&(pos..pos + 1)))
            .collect();
        marks.extend(escapes.iter().map(|&pos| (pos..pos + 1, pos)));
        for pair in &pairs {
            marks.push((pair.outer.start..pair.inner.start, pair.outer.start));
            marks.push((pair.inner.end..pair.outer.end, pair.outer.end));
        }
        marks.sort_unstable_by_key(|(r, _)| r.start);
        let mut text = String::with_capacity(source.len());
        let mut gaps: Vec<Gap> = Vec::with_capacity(marks.len());
        let mut from = 0;
        for (bytes, caret) in marks {
            if bytes.end <= from || bytes.is_empty() {
                continue;
            }
            if let Some(last) = gaps.last_mut()
                && bytes.start <= from
            {
                last.bytes.end = bytes.end;
                // Nested opening marks have one outside edge, before the first.
                if caret != bytes.start {
                    last.caret = caret;
                }
            } else {
                text.push_str(&source[from..bytes.start]);
                gaps.push(Gap {
                    bytes: bytes.clone(),
                    shown: text.len(),
                    caret,
                });
            }
            from = bytes.end;
        }
        text.push_str(&source[from..]);
        Self {
            text,
            gaps,
            pairs,
            prefixes,
            comments,
            escapes,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub(super) fn touches_comment(&self, range: Range<usize>) -> bool {
        !range.is_empty()
            && self
                .comments
                .iter()
                .any(|c| c.start < range.end && range.start < c.end)
    }

    pub fn shown(&self, source: usize) -> usize {
        let i = self.gaps.partition_point(|g| g.bytes.start <= source);
        let at = self.gaps[..i].last().map_or(source, |gap| {
            gap.shown + source.saturating_sub(gap.bytes.end)
        });
        floor_boundary(&self.text, at)
    }

    pub fn source(&self, shown: usize, left: bool) -> usize {
        let shown = floor_boundary(&self.text, shown);
        let after = self.gaps.partition_point(|g| g.shown <= shown);
        match self.gaps[..after].last() {
            Some(gap) if left && gap.shown == shown => gap.bytes.start,
            Some(gap) => gap.bytes.end + (shown - gap.shown),
            None => shown,
        }
    }

    pub fn caret(&self, shown: usize) -> usize {
        match self.gaps.binary_search_by_key(&shown, |g| g.shown) {
            Ok(i) => self.gaps[i].caret,
            Err(_) => self.source(shown, false),
        }
    }

    pub(super) fn copied(
        &self,
        source: &str,
        mut range: Range<usize>,
        mut omit: Vec<Range<usize>>,
    ) -> String {
        omit.extend_from_slice(&self.comments);
        for pair in &self.pairs {
            if !pair.include_marks(&mut range)
                && pair.outer.start < range.end
                && range.start < pair.outer.end
            {
                omit.push(pair.outer.start..pair.inner.start);
                omit.push(pair.inner.end..pair.outer.end);
            }
        }
        omit.sort_unstable_by_key(|piece| piece.start);
        copy_except(source, range, omit)
    }

    pub fn edit(
        &self,
        source: &str,
        replaced: Range<usize>,
        added: &str,
        selected: Range<usize>,
    ) -> (Range<usize>, String, usize) {
        let mut range = if replaced.is_empty() {
            let mut at = self.caret(replaced.start);
            if selected.is_empty()
                && selected.start <= source.len()
                && self.shown(selected.start) == replaced.start
                // At a line's first byte, typing belongs after its heading or quote mark.
                && !(selected.start < at
                    && (selected.start == 0 || source.as_bytes()[selected.start - 1] == b'\n'))
                && (selected.start == self.source(replaced.start, false)
                    || selected.start == self.source(replaced.start, true))
            {
                at = selected.start;
                // Whitespace against an emphasis mark makes it literal.
                for pair in &self.pairs {
                    if pair.emphasis(source) {
                        if at == pair.inner.end && added.ends_with(char::is_whitespace) {
                            at = pair.outer.end;
                        } else if at == pair.inner.start && added.starts_with(char::is_whitespace) {
                            at = pair.outer.start;
                        }
                    }
                }
            }
            at..at
        } else {
            self.source(replaced.start, false)..self.source(replaced.end, true)
        };
        // A backslash belongs to the bracket it quotes.
        if range.start > 0 && self.escapes.binary_search(&(range.start - 1)).is_ok() {
            range.start -= 1;
            if replaced.is_empty() {
                range.end = range.start;
            }
        }
        // The same words again keep the marks inside them.
        if self.text.get(replaced.clone()) == Some(added) {
            return (range.clone(), source[range.clone()].to_owned(), range.end);
        }
        // A joined line loses its quote and heading marks.
        let left = if added.is_empty() {
            &source[..range.start]
        } else {
            added
        };
        if source[range.clone()].ends_with('\n') && !left.is_empty() && !left.ends_with('\n') {
            let first = self.prefixes.partition_point(|p| p.start < range.end);
            for prefix in &self.prefixes[first..] {
                if prefix.start != range.end {
                    break;
                }
                range.end = prefix.end;
            }
        }
        let mut before = Vec::new();
        let mut after = Vec::new();
        let mut alias = None;
        let mut reference = None;
        let mut in_label = false;
        for pair in &self.pairs {
            let inner = &pair.inner;
            if range.end < inner.start || range.start > inner.end {
                continue;
            }
            if !range.is_empty()
                && (added.is_empty() || range != *inner)
                && pair.include_marks(&mut range)
            {
                // A whole span goes with its marks. New words for its label keep them.
                continue;
            }
            let emphasis = pair.emphasis(source);
            if inner.start < range.end
                && range.end < inner.end
                && (range.start < inner.start
                    || (emphasis && range.start == inner.start && added.is_empty()))
            {
                let mut open = source[pair.outer.start..inner.start].to_owned();
                if emphasis {
                    // A space must stay outside the stars.
                    let rest = &source[range.end..inner.end];
                    let blanks = rest.len() - rest.trim_start().len();
                    if blanks == 0 && range.start == inner.start {
                        continue;
                    }
                    open.insert_str(0, &rest[..blanks]);
                    range.end += blanks;
                    range.start = range.start.min(pair.outer.start);
                }
                if pair.bare_wiki() {
                    open.push_str(&source[inner.clone()]);
                    open.push('|');
                }
                after.push((pair.outer.start, open));
            }
            if inner.start < range.start
                && range.start < inner.end
                && (inner.end < range.end
                    || (emphasis && inner.end == range.end && added.is_empty()))
            {
                let mut close = pair.closing(source);
                if emphasis {
                    let rest = &source[inner.start..range.start];
                    let blanks = &rest[rest.trim_end().len()..];
                    if blanks.is_empty() && range.end == inner.end {
                        continue;
                    }
                    close.push_str(blanks);
                    range.start -= blanks.len();
                    range.end = range.end.max(pair.outer.end);
                }
                before.push((inner.end, close));
            }
            if pair.bare_wiki() && range.start >= inner.start {
                alias = Some(inner.clone());
            }
            if pair.implicit_reference() && range.end <= inner.end {
                reference = Some(pair);
            }
            if pair.link.is_some() && range.start >= inner.start && range.end <= inner.end {
                in_label = true;
            }
        }
        before.extend(
            self.comments
                .iter()
                .filter(|c| range.start <= c.start && c.end <= range.end)
                .map(|c| (c.start, source[c.clone()].to_owned())),
        );
        before.sort_unstable_by_key(|(start, _)| *start);
        after.sort_unstable_by_key(|(start, _)| *start);
        let mut put = String::new();
        if let Some(inner) = alias {
            put.push_str(&source[inner.clone()]);
            put.push('|');
            put.push_str(&source[inner.start..range.start]);
            range.start = inner.start;
        }
        for (_, mark) in before {
            put.push_str(&mark);
        }
        for ch in added.chars() {
            if in_label && matches!(ch, '[' | ']' | '\\') {
                put.push('\\');
            }
            put.push(ch);
        }
        let caret = range.start + put.len();
        for (_, mark) in after {
            put.push_str(&mark);
        }
        if let Some(pair) = reference {
            put.push_str(&source[range.end..pair.inner.end]);
            put.push_str(&pair.closing(source));
            range.end = pair.outer.end;
        }
        (range, put, caret)
    }
}

/// `literal` words show their syntax: only a link that has its name as its target is protected.
pub(super) fn adjust_matches(
    source: &str,
    ranges: &mut Vec<Range<usize>>,
    with: &str,
    literal: bool,
) -> usize {
    let marks = Marks::read(source, None);
    let mut protected = marks.unlabelled;
    protected.retain(|_| !literal);
    for pair in &marks.pairs {
        let Some(kind) = pair.link else { continue };
        if implicit_target(kind)
            || !literal && matches!(kind, LinkType::Autolink | LinkType::Email)
        {
            protected.push(pair.outer.clone());
        } else if !literal {
            protected.push(pair.outer.start..pair.inner.start);
            protected.push(pair.inner.end..pair.outer.end);
        }
    }
    let before = ranges.len();
    keep_outside(ranges, protected);
    let kept_links = before - ranges.len();
    if literal {
        return kept_links;
    }
    let mut protected = Vec::new();
    for pair in marks.pairs {
        let style = pair.emphasis(source);
        let marks: &[char] = match pair.link {
            Some(_) => &['[', ']', '\\', '\n'],
            None if style => &['*', '_', '~', '\\', '\n'],
            None => &['`', '\n'],
        };
        if with.contains(marks) {
            protected.push(pair.outer);
            continue;
        }
        let first = ranges.partition_point(|range| range.start < pair.inner.start);
        let last = ranges.partition_point(|range| range.end <= pair.inner.end);
        let Some(held @ [_, ..]) = ranges.get_mut(first..last) else {
            continue;
        };
        let words = replaced_text(source, pair.inner.clone(), held, with);
        let embed = pair.link.is_some() && source[pair.outer.start..].starts_with('!');
        if words.is_empty() && !embed {
            held[0].start = pair.outer.start;
            held[last - first - 1].end = pair.outer.end;
        } else if style && words.trim() != words {
            protected.push(pair.outer);
        }
    }
    keep_outside(ranges, protected);
    kept_links
}

fn keep_outside(ranges: &mut Vec<Range<usize>>, mut protected: Vec<Range<usize>>) {
    protected.sort_unstable_by_key(|span| span.start);
    let mut blocked = protected.into_iter().peekable();
    ranges.retain(|range| {
        while blocked.next_if(|span| span.end <= range.start).is_some() {}
        blocked.peek().is_none_or(|span| span.start >= range.end)
    });
}

#[derive(Default)]
pub(super) struct Marks {
    pub pairs: Vec<Pair>,
    pub unlabelled: Vec<Range<usize>>,
    prefixes: Vec<Range<usize>>,
    comments: Vec<Range<usize>>,
    escapes: Vec<usize>,
}

impl Marks {
    pub fn read(words: &str, seat: Option<&Range<usize>>) -> Self {
        let mut marks = Self::default();
        let mut comments = comments::Marks::of(words);
        let mut inlines: Vec<Pair> = Vec::new();
        let mut quoted_to = 0;
        let mut table = false;
        let events = parse(words);
        if seat.is_none() {
            marks.unlabelled.extend(
                events
                    .reference_definitions()
                    .iter()
                    .map(|(_, def)| def.span.clone()),
            );
        }
        for (event, mut range) in events {
            if let Some(c) = &mut comments {
                c.read(&event, &range);
            }
            match event {
                // A table's seat is literal, a cell's is not. Replace (no seat) reads every cell.
                Event::Start(Tag::Table(_)) => {
                    table = seat
                        .is_some_and(|s| *s == range || s.start < range.start || s.end > range.end)
                }
                Event::End(TagEnd::Table) => table = false,
                _ => {}
            }
            if table {
                continue;
            }
            // pulldown-cmark leaves the `[]` of a collapsed reference out of its range.
            if matches!(
                event,
                Event::Start(Tag::Link {
                    link_type: LinkType::Collapsed,
                    ..
                })
            ) && words[range.end..].starts_with("[]")
                && !words[range.clone()].ends_with("[]")
            {
                range.end += 2;
            }
            // The parser starts a quoted bracket's text after its escape.
            let label = inlines.iter().any(|pair| pair.link.is_some());
            if label && matches!(event, Event::Text(_)) {
                let text = &words[range.clone()];
                if text.starts_with(['[', ']', '\\']) && words[..range.start].ends_with('\\') {
                    range.start -= 1;
                    marks.escapes.push(range.start);
                } else if words[..range.start].ends_with('|')
                    && text
                        .strip_prefix('\\')
                        .is_some_and(|s| s.starts_with(['[', ']', '\\']))
                {
                    // At a wiki alias's start the parser keeps the escape in the text.
                    marks.escapes.push(range.start);
                }
            }
            if let Some(Pair { inner, .. }) = inlines.last_mut()
                && !matches!(event, Event::End(_))
            {
                *inner = inner.start.min(range.start)..range.end;
            }
            let raw = &words[range.clone()];
            match event {
                Event::Start(Tag::Heading { .. }) => {
                    let lead = raw.len() - raw.trim_start_matches('#').len();
                    let rest = raw[lead..].trim_start_matches([' ', '\t']);
                    if lead > 0 {
                        marks.prefixes.push(range.start..range.end - rest.len());
                    }
                }
                Event::Start(Tag::BlockQuote(_)) if range.start >= quoted_to => {
                    quoted_to = range.end;
                    let mut at = range.start;
                    for line in raw.split_inclusive('\n') {
                        let mut tail = line;
                        while let Some(more) =
                            tail.trim_start_matches([' ', '\t']).strip_prefix('>')
                        {
                            tail = more.strip_prefix([' ', '\t']).unwrap_or(more);
                        }
                        if line.len() != tail.len() {
                            marks.prefixes.push(at..at + line.len() - tail.len());
                        }
                        at += line.len();
                    }
                }
                Event::Start(
                    Tag::Emphasis
                    | Tag::Strong
                    | Tag::Strikethrough
                    | Tag::Link { .. }
                    | Tag::Image { .. },
                ) => {
                    let link = match event {
                        Event::Start(Tag::Link { link_type, .. }) => Some(link_type),
                        Event::Start(Tag::Image { link_type, .. }) if seat.is_none() => {
                            Some(link_type)
                        }
                        _ => None,
                    };
                    inlines.push(Pair {
                        inner: range.end..range.start,
                        outer: range,
                        link,
                    });
                }
                Event::End(
                    TagEnd::Emphasis
                    | TagEnd::Strong
                    | TagEnd::Strikethrough
                    | TagEnd::Link
                    | TagEnd::Image,
                ) => {
                    let Some(pair) = inlines.pop() else {
                        continue;
                    };
                    let Pair { outer, inner, link } = &pair;
                    if outer.start < inner.start
                        && inner.start < inner.end
                        && inner.end < outer.end
                        && (link.is_some() || !matches!(event, Event::End(TagEnd::Image)))
                    {
                        marks.pairs.push(pair);
                    } else if seat.is_none() && link.is_some() {
                        marks.unlabelled.push(pair.outer);
                    }
                }
                Event::Code(code) => {
                    let ticks = raw.len() - raw.trim_start_matches('`').len();
                    if ticks > 0
                        && let Some(body) = raw.get(ticks..raw.len() - ticks)
                        && let Some(pad) = body.find(code.as_ref())
                        && !code.is_empty()
                    {
                        let from = range.start + ticks + pad;
                        marks.pairs.push(Pair {
                            outer: range,
                            inner: from..from + code.len(),
                            link: None,
                        });
                    }
                }
                Event::InlineHtml(_) | Event::Html(_) | Event::Start(Tag::HtmlBlock)
                    if raw.starts_with("<!--") && raw.trim_end().ends_with("-->") =>
                {
                    marks
                        .comments
                        .push(range.start..range.start + raw.trim_end().len());
                }
                _ => {}
            }
        }
        if let Some(c) = comments {
            marks.comments.extend(
                c.comments()
                    .into_iter()
                    .filter(|r| r.len() >= 4 && words[r.clone()].ends_with("%%")),
            );
        }
        marks
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::note_editor::markdown_keys::tests::samples;
    use proptest::prelude::*;

    #[test]
    fn editing_keeps_the_markdown_around_the_words() {
        let source = "## **Mara** at [ford](gate.md) and [[Gate|渡]]";
        let view = Projection::new(source, 0);
        assert_eq!(view.text(), "Mara at ford and 渡");
        assert_eq!(view.caret(0), 3);
        assert_eq!(view.caret(4), source.find(" at").unwrap());
        assert_eq!(view.source(4, true), source.find("** at").unwrap());
        assert_eq!(view.source(4, false), source.find(" at").unwrap());
        for (offset, _) in view.text().char_indices() {
            for left in [true, false] {
                assert_eq!(view.shown(view.source(offset, left)), offset);
            }
        }
        let change = |source: &str, words: &str, replace: &str| {
            let view = Projection::new(source, 0);
            let at = view.text().find(words).unwrap();
            let seen = at..at + words.len();
            let selected = view.source(seen.start, false)..view.source(seen.end, true);
            let (range, text, caret) = view.edit(source, seen, replace, selected);
            let mut edited = source.to_owned();
            edited.replace_range(range, &text);
            let display = Projection::new(&edited, 0);
            assert!(
                display.text()[..display.shown(caret)].ends_with(replace),
                "{edited:?} at {caret}"
            );
            edited
        };
        assert_eq!(change(source, "ford", "渡"), source.replace("ford", "渡"));
        assert_eq!(change(source, "Mara", "Ash"), source.replace("Mara", "Ash"));
        assert_eq!(
            change(source, "渡", "Bridge"),
            source.replace("渡", "Bridge")
        );
        assert_eq!(change("**Mara** left", "Mara", ""), " left");
        assert_eq!(change("> one\n> two", "\n", ""), "> onetwo");
        assert_eq!(change("one\n## **two**", "\n", " "), "one **two**");
        assert_eq!(
            change("> one\n> ## %%secret%%[two](door)", "\n", " "),
            "> one %%secret%%[two](door)"
        );
        assert_eq!(change("> one\n> two", "one\n", "start\n"), "> start\n> two");
        assert_eq!(change("one\n## two", "one\n", ""), "## two");
        assert_eq!(
            change("```\none\n> two\n```", "one\n", "first"),
            "```\nfirst> two\n```"
        );
        assert_eq!(change("**Mara Ash**", "Mara", ""), " **Ash**");
        assert_eq!(change("**Mara Ash**", "Ash", ""), "**Mara** ");
        assert_eq!(change("[**Mara**](door)", "Mara", "渡"), "[**渡**](door)");
        assert_eq!(change("[**Mara**](door)", "Mara", ""), "");
        assert_eq!(
            change("**Mara** and [Ash](door)", "ra and A", "y"),
            "**Ma**y[sh](door)"
        );
        assert_eq!(change("**Mara** and [Ash](door)", "Mara and Ash", "K"), "K");
        assert_eq!(
            change("M%%secret%%a<!-- next -->ra", "Mara", "X"),
            "%%secret%%<!-- next -->X"
        );
        assert_eq!(change("[[Gate]]", "ate", "low"), "[[Gate|Glow]]");
        assert_eq!(change("[Old](door)", "Old", "[A]"), r"[\[A\]](door)");
        assert_eq!(change(r"[A\]B](door)", "]", ""), "[AB](door)");
        assert_eq!(change("[[Gate|Old]]", "Old", "[A]"), r"[[Gate|\[A\]]]");
        assert_eq!(change("a [[Gate]]", "a G", "the g"), "the g[[Gate|ate]]");
        assert_eq!(change("[[Gate]] open", "te o", "y"), "[[Gate|Ga]]ypen");
        assert_eq!(
            change("**Mara** and [Ash](door)", "ra and A", "ra and A"),
            "**Mara** and [Ash](door)"
        );
        for link in ["[Old][door]", "[Old][]", "[Old]"] {
            let note = format!("[door]: Gate.md\n\n{link}\n\n[Old]: Keep.md");
            let start = note.find(link).unwrap();
            let map = Projection::in_note(&note, start..start + link.len());
            assert_eq!(map.text(), "Old");
            let (range, text, _) = map.edit(link, 0..3, "New", 1..4);
            let mut result = link.to_owned();
            result.replace_range(range, &text);
            let target = if link.ends_with("[door]") {
                "door"
            } else {
                "Old"
            };
            assert_eq!(result, format!("[New][{target}]"));
        }
    }

    #[test]
    fn caret_positions_distinguish_inside_and_outside_formatting() {
        let source = "A **B** C";
        let view = Projection::new(source, 0);
        assert_eq!(view.edit(source, 3..3, "X", 5..5), (5..5, "X".into(), 6));
        assert_eq!(view.edit(source, 3..3, "X", 7..7), (7..7, "X".into(), 8));
        assert_eq!(view.edit(source, 3..3, " ", 5..5), (7..7, " ".into(), 8));
        let words = "[Gate](door)";
        let link = Projection::new(words, 0);
        assert_eq!(link.caret(0), 0);
        assert_eq!(link.caret(4), words.len());
        assert_eq!(link.edit(words, 0..0, "X", 1..1), (1..1, "X".into(), 2));
        assert_eq!(link.edit(words, 4..4, "X", 5..5), (5..5, "X".into(), 6));
        for words in [
            "[East](gate.md)",
            "[[Gate|East]]",
            "`East`",
            "[**East**](gate.md)",
        ] {
            let map = Projection::new(words, 0);
            let end = words.find("East").unwrap() + 4;
            let inside = end + if words.contains("**") { 2 } else { 0 };
            let (range, added, caret) = map.edit(words, 4..4, " ", end..end);
            let mut changed = words.to_owned();
            changed.replace_range(range, &added);
            let mut expected = words.to_owned();
            expected.insert(inside, ' ');
            assert_eq!(changed, expected, "a space stays in its link or code span");
            assert_eq!(caret, inside + 1);
        }
        let title = Projection::new("## Title", 0);
        assert_eq!(
            title.edit("## Title", 0..0, "X", 0..0),
            (3..3, "X".into(), 4)
        );
        assert!(Projection::new("****", 0).gaps.is_empty());
        assert_eq!(
            Projection::new("> *one*\n> ~~two~~ and `three`", 0).text(),
            "one\ntwo and three"
        );
        assert_eq!(Projection::new("- one\n    - *two*", 12).text(), "two");
        assert!(Projection::new("```\n**literal**\n```", 0).gaps.is_empty());
        assert!(
            Projection::new("| A |\n|---|\n| **raw** |", 0)
                .gaps
                .is_empty()
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(samples::cases()))]

        #[test]
        fn every_displayed_stop_maps_back_to_the_same_place(
            words in prop_oneof![samples::note(), samples::starry(), samples::listy(), samples::layouts()],
            picks in any::<[usize; 3]>(),
        ) {
            let from = samples::boundary(&words, picks[0]);
            let source = &words[from..];
            let map = Projection::new(&words, from);
            for at in (0..=map.text().len()).filter(|&at| map.text().is_char_boundary(at)) {
                for pos in [map.source(at, true), map.source(at, false), map.caret(at)] {
                    prop_assert!(source.is_char_boundary(pos));
                    prop_assert_eq!(map.shown(pos), at);
                }
            }
            let a = samples::boundary(map.text(), picks[1]);
            let b = samples::boundary(map.text(), picks[2]);
            let replaced = a.min(b)..a.max(b);
            let mut edited = source.to_owned();
            let selected = map.caret(replaced.start)..map.caret(replaced.end);
            let (range, text, caret) = map.edit(source, replaced, "渡", selected);
            edited.replace_range(range, &text);
            prop_assert!(edited[..caret].ends_with('渡'));
        }
    }
}
