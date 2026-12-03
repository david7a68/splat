//! A paragraph's words and the press areas of its links: one element owns both. It measures where
//! each link's words are laid out (`LinkBoxes`) and places a pressable, focusable target over each
//! link (`Draw::link_target`) from that layout, in the same frame: no frame draws a link without
//! its target. The same measure shows a selected range (`source::tint`); Reader words cannot be
//! selected or copied by themselves yet (`docs/design-system.md`, Known gaps).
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
/// relative to the paragraph's top left), in the frame the words were laid out in.
pub(super) type PlaceLinks = Box<dyn FnOnce(&[Vec<Bounds<Pixels>>]) -> Vec<AnyElement>>;

/// Builds one link's targets from its boxes (`PlaceLinks`).
pub(super) type PlaceLink = Box<dyn FnOnce(&[Bounds<Pixels>]) -> Vec<AnyElement>>;

/// A paragraph's links: their byte ranges, where to keep their boxes, and how to build their
/// targets.
struct Links {
    ranges: Rc<Vec<Range<usize>>>,
    boxes: LinkBoxes,
    place: Option<PlaceLinks>,
}

#[cfg(test)]
thread_local! {
    /// How many times a linked paragraph measured its link boxes (a test reads it: an unchanged
    /// redraw measures none).
    pub(crate) static MEASURES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many times a paragraph's words were laid out on this thread (a test reads it: what a
    /// frame lays out).
    pub(crate) static LAYOUTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A paragraph's words and its links' targets.
pub(super) struct Words {
    id: ElementId,
    text: SharedString,
    styled: StyledText,
    links: Option<Links>,
    source: Option<(Recorder, SourceRange, Option<Rc<Map>>)>,
}

impl Words {
    pub fn new(id: ElementId, text: SharedString, styled: StyledText) -> Self {
        Self {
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
        self.links = Some(Links {
            ranges,
            boxes,
            place,
        });
        self
    }
}

impl Element for Words {
    type RequestLayoutState = ();
    /// The links' targets, laid out over the words.
    type PrepaintState = Option<AnyElement>;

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
        self.styled
            .request_layout(global_id, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.styled
            .prepaint(global_id, inspector_id, bounds, &mut (), window, cx);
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
            boxes: kept,
            place,
        } = self.links.as_mut()?;
        // Measured again only when the paragraph's size changes: a quiet frame measures nothing.
        if kept.borrow().size != Some(bounds.size) {
            let layout = self.styled.layout();
            let laid = Laid {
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
            *kept.borrow_mut() = laid;
        }
        // The targets come from this frame's layout of the words, so they are where the words
        // are drawn in this frame.
        let boxes = kept.borrow().boxes.clone();
        let targets = place.take()?(&boxes);
        let mut targets = div()
            .w(bounds.size.width)
            .h(bounds.size.height)
            .children(targets)
            .into_any_element();
        targets.prepaint_as_root(
            bounds.origin,
            bounds.size.map(AvailableSpace::Definite),
            window,
            cx,
        );
        Some(targets)
    }

    fn paint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        targets: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.styled.paint(
            global_id,
            inspector_id,
            bounds,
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
