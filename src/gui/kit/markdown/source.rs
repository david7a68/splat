//! Source positions for a Reader that reports presses.
use gpui::{
    Bounds, IntoElement, MouseDownEvent, Pixels, Point, SharedString, Styled, TextLayout, canvas,
    point, px,
};
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct SourceByte(pub usize);

#[derive(Clone, Copy)]
pub(super) struct ShownByte(pub usize);

pub(super) type SourceRange = Range<SourceByte>;

#[derive(Clone, Debug)]
pub(super) struct Stretch {
    pub shown: Range<usize>,
    pub source: SourceRange,
    pub exact: bool,
}

/// Stretches in drawing order. Where syntax is hidden, the two sides of a caret can have
/// different source positions.
#[derive(Clone, Debug, Default)]
pub(super) struct Map {
    pub stretches: Vec<Stretch>,
    len: usize,
}

impl Map {
    pub fn push(&mut self, len: usize, source: SourceRange, exact: bool) {
        if len == 0 {
            return;
        }
        let start = self.len;
        self.len += len;
        if let Some(last) = self.stretches.last_mut()
            && exact
            && last.exact
            && last.source.end == source.start
        {
            last.shown.end = self.len;
            last.source.end = source.end;
        } else {
            self.stretches.push(Stretch {
                shown: start..self.len,
                source,
                exact,
            });
        }
    }

    pub fn at(&self, ShownByte(at): ShownByte, left: bool) -> Option<SourceByte> {
        let next = self.stretches.partition_point(|stretch| {
            stretch.shown.end < at || (!left && stretch.shown.end == at)
        });
        let stretch = self.stretches.get(next).or_else(|| self.stretches.last())?;
        let offset = at.clamp(stretch.shown.start, stretch.shown.end) - stretch.shown.start;
        Some(if stretch.exact {
            SourceByte(stretch.source.start.0 + offset)
        } else if offset * 2 < stretch.shown.len() {
            stretch.source.start
        } else {
            stretch.source.end
        })
    }

    pub fn range(&self, range: Range<usize>) -> SourceRange {
        let start = self
            .at(ShownByte(range.start), false)
            .unwrap_or(SourceByte(0));
        let end = self.at(ShownByte(range.end), true).unwrap_or(start);
        start..end.max(start)
    }

    pub fn copy(&mut self, from: &Self, range: Range<usize>) {
        let first = from
            .stretches
            .partition_point(|stretch| stretch.shown.end <= range.start);
        for stretch in &from.stretches[first..] {
            if stretch.shown.start >= range.end {
                break;
            }
            let start = stretch.shown.start.max(range.start);
            let end = stretch.shown.end.min(range.end);
            let source = if stretch.exact {
                SourceByte(stretch.source.start.0 + start - stretch.shown.start)
                    ..SourceByte(stretch.source.start.0 + end - stretch.shown.start)
            } else {
                stretch.source.clone()
            };
            self.push(end - start, source, stretch.exact);
        }
    }

    pub fn slice(&self, range: Range<usize>) -> Self {
        let mut part = Self::default();
        part.copy(self, range);
        part
    }

    pub fn insert(&mut self, at: usize, len: usize) {
        let mut mapped = self.slice(0..at);
        if let Some(anchor) = self.at(ShownByte(at), true) {
            mapped.push(len, anchor..anchor, false);
        }
        mapped.copy(self, at..self.len);
        *self = mapped;
    }
}

/// A map being copied with edits, in order. All ranges passed to it are in its input.
struct Edit<'a> {
    from: &'a Map,
    to: Map,
    copied: usize,
}

impl<'a> Edit<'a> {
    fn new(from: &'a Map) -> Self {
        Self {
            from,
            to: Map::default(),
            copied: 0,
        }
    }

    fn copy_to(&mut self, end: usize) {
        self.to.copy(self.from, self.copied..end);
        self.copied = end;
    }

    fn replace(&mut self, range: Range<usize>, bytes: usize) {
        self.copy_to(range.start);
        self.to.push(bytes, self.from.range(range.clone()), false);
        self.copied = range.end;
    }

    fn finish(mut self) -> Map {
        self.copy_to(self.from.len);
        self.to
    }
}

const NOTE: &str = crate::markdown_view::NOTE_LINK;
const MISSING: &str = "splat-missing:";

/// Copy an untouched span of the Reader's rewrite, including any destination prefix
/// the index changed to mark a missing note.
fn copy_plain(edit: &mut Edit<'_>, markdown: &str, linked: &str, end: usize) {
    let rest = edit.copied;
    for (at, _) in markdown[rest..end].match_indices(NOTE) {
        let start = rest + at;
        let out = edit.to.len + start - edit.copied;
        if linked
            .get(out..)
            .is_some_and(|after| after.starts_with(MISSING))
        {
            edit.replace(start..start + NOTE.len(), MISSING.len());
        }
    }
    edit.copy_to(end);
}

/// A wiki link becomes a Markdown link. Read the label from the output, since the
/// index can supply a session title for a link that has no alias.
fn wiki_label<'a>(after: &'a str, target: &str) -> Option<(&'a str, usize)> {
    let after = after.strip_prefix('[')?;
    if after.starts_with('[') {
        return None; // A literal link, for example inside code.
    }
    let destination = target.replace(['<', '>'], "");
    let target = format!("{destination}>)");
    after.match_indices("](<").find_map(|(end, _)| {
        let url = &after[end + 3..];
        let prefix = if url.starts_with(NOTE) { NOTE } else { MISSING };
        url.strip_prefix(prefix)?
            .starts_with(&target)
            .then_some((&after[..end], 1 + end + 3 + prefix.len() + target.len()))
    })
}

fn copy_wiki_label(
    edit: &mut Edit<'_>,
    raw: &str,
    label: &str,
    start: usize,
    end: usize,
    output: usize,
) {
    let written = raw.split_once('|').map_or_else(
        || {
            raw.trim_end_matches('\\')
                .trim()
                .rsplit('#')
                .next()
                .unwrap_or("")
                .trim_start_matches('^')
        },
        |(_, alias)| alias.trim(),
    );
    let escaped = written.replace('[', "\\[").replace(']', "\\]");
    let missing = escaped.replacen(NOTE, MISSING, 1);
    if label != escaped && label != missing {
        edit.replace(start..end, output);
        return;
    }
    let label_start = end - 2 - raw.len() + written.as_ptr().addr() - raw.as_ptr().addr();
    edit.replace(start..label_start, 1);
    let changed_prefix = (label != escaped).then(|| written.find(NOTE)).flatten();
    for (at, glyph) in written.char_indices() {
        let position = label_start + at;
        if Some(at) == changed_prefix {
            edit.replace(position..position + NOTE.len(), MISSING.len());
        } else if matches!(glyph, '[' | ']') {
            edit.replace(position..position, 1);
        }
    }
    edit.replace(label_start + written.len()..end, output - label.len() - 1);
}

pub(super) fn linked_map(markdown: &str, linked: &str) -> Map {
    let mut identity = Map::default();
    identity.push(
        markdown.len(),
        SourceByte(0)..SourceByte(markdown.len()),
        true,
    );
    if markdown == linked {
        return identity;
    }
    let mut edit = Edit::new(&identity);
    let mut part_start = 0;
    // The link scanner works on one line and one span between backticks at a time.
    // Whether it actually made the link is apparent in the Reader's output.
    for part in markdown.split_inclusive(['\n', '`']) {
        let plain = part.trim_end_matches(['\n', '`']);
        for (range, embed, target, _) in crate::world::each_link(plain) {
            let start = part_start + range.start;
            let end = part_start + range.end;
            copy_plain(&mut edit, markdown, linked, start);
            let after = linked.get(edit.to.len..).unwrap_or_default();
            if let Some((label, len)) = wiki_label(after, &target) {
                let raw = &markdown[start + if embed { 3 } else { 2 }..end - 2];
                copy_wiki_label(&mut edit, raw, label, start, end, len);
            } else if embed
                && let message = format!("(Image not found: {target})")
                && (after.starts_with(&message)
                    || after.starts_with(&message.replacen(NOTE, MISSING, 1)))
            {
                let len = if after.starts_with(&message) {
                    message.len()
                } else {
                    message.len() + MISSING.len() - NOTE.len()
                };
                edit.replace(start..end, len);
            } else {
                copy_plain(&mut edit, markdown, linked, end);
            }
        }
        part_start += part.len();
    }
    copy_plain(&mut edit, markdown, linked, markdown.len());
    edit.finish()
}

pub(super) fn without_delimiters(map: &Map, deleted: Vec<usize>) -> Map {
    let mut edit = Edit::new(map);
    for at in deleted {
        edit.replace(at..at + 1, 0);
    }
    edit.finish()
}

/// Pulldown gives an owned code span when it replaces line breaks with spaces and
/// removes the next line's container prefixes. Match the copied parts of each line.
pub(super) fn code_span(
    map: &mut Map,
    shown: &str,
    parsed: &str,
    range: Range<usize>,
    source: &Map,
) {
    let raw = &parsed[range.clone()];
    let open = raw.len() - raw.trim_start_matches('`').len();
    let close = raw.len() - raw.trim_end_matches('`').len();
    let Some(body) = raw.get(open..raw.len() - close) else {
        map.push(shown.len(), source.range(range), false);
        return;
    };
    let trims = body.starts_with(' ') && body.ends_with(' ') && !shown.bytes().all(|c| c == b' ');
    let trim = usize::from(trims);
    let body = &body[trim..body.len() - trim];
    let mut at = range.start + open + trim;
    let mut rest = shown;
    let mut mapped = Map::default();
    for (line, part) in body.split_inclusive(['\r', '\n']).enumerate() {
        let words = part.trim_end_matches(['\r', '\n']);
        // Only a continuation can lose a list indent or a quote mark. Keep the longest
        // suffix that fits before the space which replaces its newline.
        let matched = (0..=words.len())
            .take_while(|&skip| {
                skip == 0 || matches!(words.as_bytes()[skip - 1], b' ' | b'\t' | b'>')
            })
            .find_map(|skip| {
                let copied = &words[skip..];
                let after = rest.strip_prefix(copied)?;
                if words.len() != part.len() {
                    after.strip_prefix(' ').map(|after| (skip, after))
                } else {
                    after.is_empty().then_some((skip, after))
                }
            })
            .filter(|(skip, _)| line > 0 || *skip == 0);
        let Some((skip, after)) = matched else {
            map.push(shown.len(), source.range(range), false);
            return;
        };
        mapped.copy(source, at + skip..at + words.len());
        if words.len() != part.len() {
            mapped.push(1, source.range(at + words.len()..at + part.len()), false);
        }
        rest = after;
        at += part.len();
    }
    if rest.is_empty() {
        map.copy(&mapped, 0..mapped.len);
    } else {
        map.push(shown.len(), source.range(range), false);
    }
}

/// Boundaries of the original source lines. Keep the last empty line after a newline.
pub(super) struct Lines {
    starts: Vec<usize>,
    end: usize,
}

impl Lines {
    pub fn new(source: &str) -> Self {
        let starts = std::iter::once(0)
            .chain(source.match_indices('\n').map(|(at, _)| at + 1))
            .collect();
        Self {
            starts,
            end: source.len(),
        }
    }

    pub fn line(&self, at: SourceByte) -> usize {
        self.starts.partition_point(|&start| start <= at.0) - 1
    }

    pub fn start_at(&self, at: SourceByte) -> SourceByte {
        SourceByte(self.starts[self.line(at)])
    }

    pub fn len(&self) -> usize {
        self.starts.len()
    }

    pub fn bytes(&self, lines: Range<usize>) -> SourceRange {
        let at = |line| SourceByte(self.starts.get(line).copied().unwrap_or(self.end));
        at(lines.start)..at(lines.end)
    }

    pub fn whole(&self, range: SourceRange) -> (SourceRange, usize) {
        let first = self.line(range.start);
        let last = self.line(range.start.max(SourceByte(range.end.0.saturating_sub(1))));
        let end = self.starts.get(last + 1).copied().unwrap_or(self.end);
        (
            SourceByte(self.starts[first])..SourceByte(end),
            last + 1 - first,
        )
    }
}

/// A block's source, in whole lines, with the starts of its rows if it is a table.
#[derive(Clone, Debug)]
pub(super) struct BlockSource {
    pub range: SourceRange,
    pub line_count: usize,
    pub rows: Vec<SourceByte>,
}

/// The geometry from the drawn frame, used only by an opt-in reader.
#[derive(Default)]
pub(super) struct Presses {
    hits: RefCell<Vec<Hit>>,
    control: Cell<bool>,
    ignored: RefCell<Vec<Bounds<Pixels>>>,
}

struct Hit {
    bounds: Bounds<Pixels>,
    range: SourceRange,
    kind: HitKind,
}

enum HitKind {
    Block,
    Row(SourceByte),
    Words(TextLayout, SharedString, Rc<Map>),
}

impl Presses {
    pub fn reset_control(&self) {
        self.control.set(false);
    }

    pub fn control(&self, event: &MouseDownEvent) {
        if event.button == gpui::MouseButton::Left {
            self.control.set(true);
        }
    }

    pub fn ignore(&self, bounds: Bounds<Pixels>) {
        self.ignored.borrow_mut().push(bounds);
    }

    pub fn block(&self, bounds: Bounds<Pixels>, range: SourceRange) {
        self.hits.borrow_mut().push(Hit {
            bounds,
            range,
            kind: HitKind::Block,
        });
    }

    pub fn row(&self, bounds: Bounds<Pixels>, range: SourceRange, start: SourceByte) {
        self.hits.borrow_mut().push(Hit {
            bounds,
            range,
            kind: HitKind::Row(start),
        });
    }

    pub fn words(&self, layout: TextLayout, text: SharedString, map: Rc<Map>, range: SourceRange) {
        self.hits.borrow_mut().push(Hit {
            bounds: layout.bounds(),
            range,
            kind: HitKind::Words(layout, text, map),
        });
    }

    pub fn source_at(&self, position: Point<Pixels>) -> Option<SourceByte> {
        if self.control.replace(false)
            || self
                .ignored
                .borrow()
                .iter()
                .any(|bounds| bounds.contains(&position))
        {
            return None;
        }
        let hits = self.hits.borrow();
        let mut above = None;
        let mut first = None;
        for hit in hits.iter() {
            first = Some(first.map_or(hit.range.start, |at: SourceByte| at.min(hit.range.start)));
            if position.y < hit.bounds.top() {
                continue;
            }
            if position.y < hit.bounds.bottom() {
                match &hit.kind {
                    HitKind::Words(layout, text, map) => {
                        let (shown, left) = closest(layout, text, position);
                        return Some(
                            map.at(shown, left)
                                .unwrap_or(hit.range.start)
                                .clamp(hit.range.start, hit.range.end),
                        );
                    }
                    HitKind::Row(start) => return Some(*start),
                    HitKind::Block => above = Some((hit.bounds.bottom(), hit.range.start)),
                }
            } else if above.is_none_or(|(bottom, _)| bottom <= hit.bounds.bottom()) {
                above = Some((hit.bounds.bottom(), hit.range.end));
            }
        }
        above.map(|(_, at)| at).or(first).or(Some(SourceByte(0)))
    }
}

fn closest(layout: &TextLayout, text: &str, position: Point<Pixels>) -> (ShownByte, bool) {
    let mut relative = position - layout.bounds().origin;
    let height = layout.line_height();
    let lines = layout.line_layouts();
    let mut start = 0;
    for (at, line) in lines.iter().enumerate() {
        let line_height = line.size(height).height;
        if relative.y < line_height || at + 1 == lines.len() {
            relative.y = relative
                .y
                .clamp(px(0.0), (line_height - px(0.5)).max(px(0.0)));
            let (index, left) =
                closest_on_line(line, &text[start..start + line.len()], relative, height);
            return (ShownByte(start + index), left);
        }
        relative -= point(px(0.0), line_height);
        start += line.len() + 1;
    }
    (ShownByte(0), false)
}

/// GPUI's closest-index query gives the end for most hits on the last glyph. Use its
/// hit index and the drawn glyph edges to choose the nearer side, including at a wrap.
fn closest_on_line(
    line: &gpui::WrappedLineLayout,
    text: &str,
    position: Point<Pixels>,
    height: Pixels,
) -> (usize, bool) {
    let Ok(raw) = line.index_for_position(position, height) else {
        let edge = line.index_for_position(position, height).unwrap_err();
        return (text.floor_char_boundary(edge), position.x >= px(0.0));
    };
    let raw = text.floor_char_boundary(raw);
    let row = (position.y / height) as usize;
    let boundaries = line.wrap_boundaries();
    let boundary = |row: usize| {
        boundaries
            .get(row)
            .map(|wrap| line.runs()[wrap.run_ix].glyphs[wrap.glyph_ix].index)
    };
    let row_start = row.checked_sub(1).and_then(boundary).unwrap_or(0);
    let row_end = boundary(row).unwrap_or(text.len());
    let left = if raw == row_start {
        px(0.0)
    } else {
        line.position_for_index(raw, height)
            .map_or(position.x, |at| at.x)
    };
    let end = line
        .runs()
        .iter()
        .flat_map(|run| &run.glyphs)
        .filter(|glyph| glyph.index > raw)
        .map(|glyph| glyph.index)
        .min()
        .unwrap_or(row_end)
        .min(row_end);
    let end = text.floor_char_boundary(end);
    let right = line.position_for_index(end, height).map_or(left, |at| at.x);
    if raw >= end || right <= left {
        let index = line
            .closest_index_for_position(position, height)
            .unwrap_or_else(|edge| edge);
        return (text.floor_char_boundary(index), raw != index);
    }
    let glyph = &text[raw..end];
    let step =
        ((position.x - left) / (right - left) * glyph.chars().count() as f32).round() as usize;
    let nearest = glyph
        .char_indices()
        .nth(step)
        .map_or(end, |(at, _)| raw + at);
    (nearest, nearest == end)
}

/// Record an existing box without taking space or mouse input.
pub(super) fn position(record: impl Fn(Bounds<Pixels>) + 'static) -> impl IntoElement {
    canvas(move |bounds, _, _| record(bounds), |_, _, _, _| {})
        .absolute()
        .top_0()
        .left_0()
        .size_full()
}
