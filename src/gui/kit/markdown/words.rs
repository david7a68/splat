//! A paragraph's words and the press areas of its links: one element owns both. It measures where
//! each link's words are laid out (`LinkBoxes`) and places a pressable, focusable target over each
//! link (`Draw::link_target`) from that layout: no frame draws a link without its target. While
//! the paragraph keeps the size its boxes were measured at, the targets are built in render from
//! the kept boxes and laid out with the words, in the window's one layout pass. Only in a frame
//! that measures the boxes (the first after a preparation or a resize) are they built from this
//! frame's measure and laid out as a root of their own. The same measure shows a selected range
//! (`source::tint` and `select`).
use super::source::{Map, Recorder, SourceRange};
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, ParentElement, Pixels, Point, SharedString, Styled,
    StyledText, Window, div, point, px,
};
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

/// Where each link's words were laid out, one box per line it takes, relative to the
/// paragraph's top left; and the paragraph size they were measured at.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Laid {
    pub size: Option<gpui::Size<Pixels>>,
    pub boxes: Rc<Vec<Vec<Bounds<Pixels>>>>,
}

/// A paragraph's link boxes, kept between frames by its document.
pub(super) type LinkBoxes = Rc<RefCell<Laid>>;

/// Builds the targets of a paragraph's links from their boxes (one list of boxes for each link,
/// relative to the paragraph's top left): in render from the kept boxes, or in the frame that
/// measured them.
pub(super) type PlaceLinks = Rc<dyn Fn(&[Vec<Bounds<Pixels>>]) -> Vec<AnyElement>>;

/// Builds one link's targets from its boxes (`PlaceLinks`).
pub(super) type PlaceLink = Rc<dyn Fn(&[Bounds<Pixels>]) -> Vec<AnyElement>>;

/// A paragraph's links: their byte ranges, where to keep their boxes, and how to build their
/// targets.
struct Links {
    ranges: Rc<Vec<Range<usize>>>,
    boxes: LinkBoxes,
    place: Option<PlaceLinks>,
    /// The targets built in render from the kept boxes, and the paragraph size those boxes were
    /// measured at: laid out with the words, and drawn while the paragraph keeps that size.
    kept: Option<(gpui::Size<Pixels>, AnyElement)>,
}

#[cfg(test)]
thread_local! {
    /// A test can request the glyph positions of one exact paragraph.
    pub(crate) static GLYPHS: RefCell<Option<(String, Option<gpui::TextLayout>)>> = const { RefCell::new(None) };
    /// How many times a linked paragraph measured its link boxes (a test reads it: an unchanged
    /// redraw measures none).
    pub(crate) static MEASURES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many times a paragraph's words were laid out on this thread (a test reads it: what a
    /// frame lays out).
    pub(crate) static LAYOUTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many layout roots the paragraphs laid out of their own on this thread (a test reads
    /// it: an unchanged redraw lays out none).
    pub(crate) static ROOTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A paragraph's words and its links' targets.
pub(super) struct Words {
    block: usize,
    id: ElementId,
    text: SharedString,
    styled: StyledText,
    links: Option<Links>,
    source: Option<(Recorder, SourceRange, Option<Rc<Map>>)>,
}

impl Words {
    pub fn new(id: ElementId, text: SharedString, styled: StyledText, block: usize) -> Self {
        Self {
            block,
            id,
            text,
            styled,
            links: None,
            source: None,
        }
    }

    pub fn source(mut self, presses: Recorder, range: SourceRange, map: Option<Rc<Map>>) -> Self {
        self.source = Some((presses, range, map));
        self
    }

    /// Measure the boxes of the links at `ranges` into `boxes` (kept while the paragraph's size
    /// stays), and put the targets that `place` builds from them over the words.
    pub fn links(
        mut self,
        ranges: Rc<Vec<Range<usize>>>,
        boxes: LinkBoxes,
        place: Option<PlaceLinks>,
    ) -> Self {
        let kept = place.as_ref().and_then(|place| {
            let laid = boxes.borrow();
            let size = laid.size?;
            Some((
                size,
                targets(size, place(&laid.boxes))
                    .absolute()
                    .top_0()
                    .left_0()
                    .into_any_element(),
            ))
        });
        self.links = Some(Links {
            ranges,
            boxes,
            place,
            kept,
        });
        self
    }
}

/// A paragraph's link targets over its words, `size` large.
fn targets(size: gpui::Size<Pixels>, targets: Vec<AnyElement>) -> gpui::Div {
    div().w(size.width).h(size.height).children(targets)
}

impl Element for Words {
    /// The words' own layout, when the kept targets are laid out beside them.
    type RequestLayoutState = Option<LayoutId>;
    /// The words' bounds, and the links' targets laid out over them.
    type PrepaintState = (Bounds<Pixels>, Option<AnyElement>);

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        #[cfg(test)]
        LAYOUTS.with(|count| count.set(count.get() + 1));
        let (words, ()) = self
            .styled
            .request_layout(global_id, inspector_id, window, cx);
        match self.links.as_mut().and_then(|links| links.kept.as_mut()) {
            // The kept targets are children of the paragraph in the window's layout pass.
            Some((_, kept)) => {
                let targets = kept.request_layout(window, cx);
                let paragraph = window.request_layout(gpui::Style::default(), [words, targets], cx);
                (paragraph, Some(words))
            }
            None => (words, None),
        }
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        words: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let bounds = words.map_or(bounds, |words| window.layout_bounds(words));
        self.styled
            .prepaint(global_id, inspector_id, bounds, &mut (), window, cx);
        let targets = self.prepaint_links(bounds, window, cx);
        (bounds, targets)
    }

    fn paint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        (bounds, targets): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        super::select::record(
            &self.text,
            self.styled.layout(),
            Some((self.block, 0)),
            window,
            cx,
        );
        self.styled.paint(
            global_id,
            inspector_id,
            *bounds,
            &mut (),
            &mut (),
            window,
            cx,
        );
        if let Some(targets) = targets {
            targets.paint(window, cx);
        }
    }
}

impl Words {
    /// Record the words' presses, and lay out the links' targets over the words at `bounds`.
    fn prepaint_links(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        #[cfg(test)]
        GLYPHS.with_borrow_mut(|request| {
            if let Some((words, layout)) = request
                && words.as_str() == self.text.as_ref()
            {
                *layout = Some(self.styled.layout().clone());
            }
        });
        if let Some((presses, range, map)) = &self.source {
            let layout = self.styled.layout();
            if let Some(map) = map {
                presses.words(
                    layout.clone(),
                    self.text.clone(),
                    map.clone(),
                    range.clone(),
                );
            } else {
                presses.block(bounds, range.clone());
            }
        }
        let Links {
            ranges,
            boxes: laid,
            place,
            kept,
        } = self.links.as_mut()?;
        // The kept targets are right while the paragraph keeps the size their boxes were
        // measured at: the same words at the same size are laid out the same way.
        if let Some((size, mut kept)) = kept.take()
            && size == bounds.size
        {
            kept.prepaint(window, cx);
            return Some(kept);
        }
        // Measured again only when the paragraph's size changes: a quiet frame measures nothing.
        if laid.borrow().size != Some(bounds.size) {
            let layout = self.styled.layout();
            let measured = Laid {
                size: Some(bounds.size),
                boxes: Rc::new(
                    ranges
                        .iter()
                        .map(|range| line_boxes(layout, range.clone(), &self.text, bounds.origin))
                        .collect(),
                ),
            };
            #[cfg(test)]
            MEASURES.with(|count| count.set(count.get() + 1));
            *laid.borrow_mut() = measured;
        }
        // The boxes were measured in this frame: the targets come from this frame's layout of
        // the words, so they are where the words are drawn, and they are laid out as a root of
        // their own.
        let boxes = laid.borrow().boxes.clone();
        let mut targets = targets(bounds.size, place.as_ref()?(&boxes)).into_any_element();
        #[cfg(test)]
        ROOTS.with(|count| count.set(count.get() + 1));
        targets.prepaint_as_root(
            bounds.origin,
            bounds.size.map(AvailableSpace::Definite),
            window,
            cx,
        );
        Some(targets)
    }
}

/// The boxes, one per line, that the words at `range` take, relative to `origin`.
pub(super) fn line_boxes(
    layout: &gpui::TextLayout,
    range: Range<usize>,
    text: &str,
    origin: Point<Pixels>,
) -> Vec<Bounds<Pixels>> {
    let line = layout.line_height();
    let mut boxes: Vec<Bounds<Pixels>> = Vec::new();
    // Each character's own extent, from its start to its end. GPUI gives a wrap boundary the
    // end of the line before it, so a character whose end lies on a later line than its start
    // starts that later line: its box begins at the line's left edge, and the first glyph of a
    // wrapped link's next line keeps its target.
    let place = |at: usize| {
        layout
            .position_for_index(at)
            .map(|place| point(place.x - origin.x, place.y - origin.y))
    };
    for (at, character) in text[range.clone()].char_indices() {
        let start = range.start + at;
        let (Some(from), Some(to)) = (place(start), place(start + character.len_utf8())) else {
            continue;
        };
        let (left, right, top) = if to.y > from.y + px(0.5) {
            (px(0.0), to.x, to.y)
        } else {
            (from.x, to.x, from.y)
        };
        match boxes.last_mut() {
            Some(last) if (last.origin.y - top).abs() < px(0.5) => {
                let (left, right) = (last.left().min(left), last.right().max(right));
                last.origin.x = left;
                last.size.width = right - left;
            }
            _ => boxes.push(Bounds::new(
                point(left, top),
                gpui::size((right - left).max(px(0.0)), line),
            )),
        }
    }
    boxes.retain(|bounds| bounds.size.width > px(0.0));
    boxes
}
