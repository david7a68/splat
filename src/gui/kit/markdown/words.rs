//! Drawn words with a target over each line of their links.
use super::select::Label;
use super::source::{Map, Recorder};
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, ParentElement, Pixels, Point, Styled, TextLayout,
    Window, WrappedLineLayout, div, point, size,
};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

/// Builds a link's targets from the box of each line it takes, inside the words' own box.
pub(super) type PlaceLink = Box<dyn Fn(Vec<Bounds<Pixels>>) -> Vec<AnyElement>>;

/// One visual line of a text layout, in window coordinates.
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

/// The x of byte `at`, in O(log glyphs).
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

    /// The box of the bytes of `range` on this line, if it has any.
    pub fn part(&self, range: &Range<usize>) -> Option<Bounds<Pixels>> {
        let (start, end) = (
            range.start.max(self.bytes.start),
            range.end.min(self.bytes.end),
        );
        let (left, right) = (start < end).then(|| (self.x(start), self.x(end)))?;
        let bounds = Bounds::new(point(left, self.top), size(right - left, self.height));
        (right > left).then_some(bounds)
    }

    /// The bytes where the caret can stand. The byte of a soft wrap is on the next line.
    pub fn carets(&self, text: &str) -> impl Iterator<Item = usize> {
        let end = self.bytes.end + usize::from(!self.wraps);
        (self.bytes.start..end).filter(|at| text.is_char_boundary(*at))
    }

    /// The byte nearest `position`, and whether the pointer is on the words to its left.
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

pub(super) struct Words {
    id: ElementId,
    label: Label,
    links: Vec<(Range<usize>, PlaceLink)>,
    source: Option<(Recorder, Range<usize>, Rc<Map>)>,
}

impl Words {
    pub fn new(id: ElementId, label: Label) -> Self {
        Self {
            id,
            label,
            links: Vec::new(),
            source: None,
        }
    }

    pub fn source(mut self, recorder: Recorder, range: Range<usize>, map: Rc<Map>) -> Self {
        self.source = Some((recorder, range, map));
        self
    }

    pub fn link(mut self, range: Range<usize>, place: PlaceLink) -> Self {
        self.links.push((range, place));
        self
    }
}

impl Element for Words {
    type RequestLayoutState = ();
    type PrepaintState = Option<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        self.label.request_layout(id, inspector, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        self.label
            .prepaint(id, inspector, bounds, layout, window, cx);
        let layout = self.label.text.layout();
        if let Some((recorder, range, map)) = self.source.take() {
            recorder.words(layout.clone(), self.label.words.clone(), map, range);
        }
        if self.links.is_empty() {
            return None;
        }
        let lines = Line::of(layout);
        let targets = self.links.iter().flat_map(|(range, place)| {
            let boxes = lines.iter().filter_map(|line| line.part(range));
            place(boxes.map(|part| part - bounds.origin).collect())
        });
        let targets = div().size_full().children(targets.collect::<Vec<_>>());
        let mut targets = targets.into_any_element();
        let room = bounds.size.map(AvailableSpace::Definite);
        targets.prepaint_as_root(bounds.origin, room, window, cx);
        Some(targets)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        targets: &mut Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.label
            .paint(id, inspector, bounds, &mut (), &mut (), window, cx);
        if let Some(targets) = targets {
            targets.paint(window, cx);
        }
    }
}
