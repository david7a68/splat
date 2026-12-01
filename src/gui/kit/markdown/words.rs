//! A paragraph's words that measure where each link's words are laid out (`LinkBoxes`), so the
//! next frame can put a pressable, focusable target over each link (`Draw::link_target`). The
//! same boxes show a selected range (`source::tint`); Reader words cannot be selected or copied by
//! themselves yet (`docs/design-system.md`, Known gaps).
use super::source::{Map, Recorder, SourceRange};
use gpui::{
    App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId, Pixels, Point,
    SharedString, StyledText, Window, point, px,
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

#[cfg(test)]
thread_local! {
    /// How many times a linked paragraph measured its link boxes (a test reads it: an unchanged
    /// redraw measures none).
    pub(crate) static MEASURES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many times a paragraph's words were laid out on this thread (a test reads it: what a
    /// frame lays out).
    pub(crate) static LAYOUTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A paragraph's words, measuring its links' boxes.
pub(super) struct Words {
    id: ElementId,
    text: SharedString,
    styled: StyledText,
    /// Each link's byte range, and where to leave their boxes.
    links: Option<(Rc<Vec<Range<usize>>>, LinkBoxes)>,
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

    /// Measure the boxes of the links at `ranges` into `boxes`.
    pub fn links(mut self, ranges: Rc<Vec<Range<usize>>>, boxes: LinkBoxes) -> Self {
        self.links = Some((ranges, boxes));
        self
    }
}

impl Element for Words {
    type RequestLayoutState = ();
    type PrepaintState = ();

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
        if let Some((ranges, kept)) = &self.links {
            // Measured again only when the paragraph's size changes: a quiet frame measures
            // nothing.
            if kept.borrow().size != Some(bounds.size) {
                let layout = self.styled.layout();
                let laid = Laid {
                    size: Some(bounds.size),
                    boxes: Rc::new(
                        ranges
                            .iter()
                            .map(|range| {
                                line_boxes(layout, range.clone(), &self.text, bounds.origin)
                            })
                            .collect(),
                    ),
                };
                #[cfg(test)]
                MEASURES.with(|count| count.set(count.get() + 1));
                let changed = *kept.borrow().boxes != *laid.boxes;
                *kept.borrow_mut() = laid;
                if changed {
                    // The link targets are placed from these boxes in the next frame.
                    window.on_next_frame(|window, _| window.refresh());
                }
            }
        }
    }

    fn paint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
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
