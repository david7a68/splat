//! The visual lines of drawn words.
use gpui::{Bounds, Pixels, Point, TextLayout, WrappedLineLayout, point, size};
use std::ops::Range;
use std::sync::Arc;

pub(super) struct Line {
    pub bytes: Range<usize>,
    pub top: Pixels,
    pub height: Pixels,
    /// The next line goes on after a soft wrap.
    pub wraps: bool,
    left: Pixels,
    base: usize,
    layout: Arc<WrappedLineLayout>,
}

fn unwrapped_x(layout: &WrappedLineLayout, at: usize) -> Pixels {
    let runs = layout.runs();
    let run = runs.partition_point(|run| run.glyphs.last().is_none_or(|glyph| glyph.index < at));
    let glyphs = runs.get(run).map(|run| &run.glyphs);
    let glyph = glyphs.and_then(|all| all.get(all.partition_point(|glyph| glyph.index < at)));
    glyph.map_or(layout.unwrapped_layout.width, |glyph| glyph.position.x)
}

impl Line {
    pub fn of(text: &TextLayout) -> Vec<Self> {
        let (origin, height) = (text.bounds().origin, text.line_height());
        let mut lines: Vec<Self> = Vec::new();
        let mut base = 0;
        for layout in text.line_layouts() {
            let wraps = layout.wrap_boundaries().iter();
            let wraps = wraps.map(|wrap| layout.runs()[wrap.run_ix].glyphs[wrap.glyph_ix].index);
            let mut start = 0;
            for end in wraps.chain([layout.len()]) {
                lines.push(Self {
                    bytes: base + start..base + end,
                    top: origin.y + height * lines.len() as f32,
                    height,
                    wraps: end < layout.len(),
                    left: origin.x - unwrapped_x(&layout, start),
                    base,
                    layout: layout.clone(),
                });
                start = end;
            }
            base += layout.len() + 1;
        }
        lines
    }

    pub fn bottom(&self) -> Pixels {
        self.top + self.height
    }

    pub fn x(&self, at: usize) -> Pixels {
        self.left + unwrapped_x(&self.layout, at - self.base)
    }

    pub fn part(&self, range: &Range<usize>) -> Option<Bounds<Pixels>> {
        let start = range.start.max(self.bytes.start);
        let end = range.end.min(self.bytes.end);
        let (left, right) = (start < end).then(|| (self.x(start), self.x(end)))?;
        let bounds = Bounds::new(point(left, self.top), size(right - left, self.height));
        (right > left).then_some(bounds)
    }

    /// The part of each line that has bytes of `range`. A long paragraph has many ranges, so it
    /// does not look at each line for each of them.
    pub fn parts(lines: &[Self], range: &Range<usize>) -> impl Iterator<Item = Bounds<Pixels>> {
        let first = lines.partition_point(|line| line.bytes.end <= range.start);
        let own = lines[first..].iter();
        own.take_while(|line| line.bytes.start < range.end)
            .filter_map(|line| line.part(range))
    }

    /// The bytes where the caret can stand. The byte of a soft wrap is on the next line.
    pub fn carets(&self, text: &str) -> impl Iterator<Item = usize> {
        let end = self.bytes.end + usize::from(!self.wraps);
        (self.bytes.start..end).filter(|at| text.is_char_boundary(*at))
    }

    pub fn closest(layout: &TextLayout, text: &str, position: Point<Pixels>) -> (usize, bool) {
        let lines = Self::of(layout);
        let below = lines.iter().position(|line| position.y < line.bottom());
        let Some(line) = lines.get(below.unwrap_or(lines.len().saturating_sub(1))) else {
            return (0, false);
        };
        let far = |at: &usize| f32::from((line.x(*at) - position.x).abs());
        let bytes = line.bytes.start..line.bytes.end + 1;
        let nearest = bytes
            .filter(|at| text.is_char_boundary(*at))
            .min_by(|a, b| far(a).total_cmp(&far(b)))
            .unwrap_or(line.bytes.start);
        let left = position.x < line.x(nearest) || nearest == line.bytes.end;
        (nearest, left && nearest > line.bytes.start)
    }
}
