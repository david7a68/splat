//! A paragraph's words that the DM can select with the mouse and copy with Ctrl+C, as egui's
//! Reader let them. The words join the window's text selection (gpui-base's `TextSelection`,
//! whose layer and Ctrl+C the window root draws and binds), so one drag selects across the
//! paragraphs, list items and quotes of a note. It is gpui-base's `SelectableText` with the
//! Reader's own text runs.
//!
//! The words also measure where each link's words are laid out (`LinkBoxes`), so the next frame
//! can put a pressable, focusable target over each link (`Draw::link_targets`).
use crate::gui::theme::colors;
use gpui::{
    App, BorderStyle, Bounds, Corners, Edges, Element, ElementId, GlobalElementId, Hitbox,
    HitboxBehavior, InspectorElementId, LayoutId, PaintQuad, Pixels, Point, SharedString,
    StyledText, Subscription, Window, point, px, transparent_black,
};
use gpui_base::{
    TextSelectionHandle, TextSelectionProjection, TextSelectionRegistration, TextSelectionRun,
    TextSelectionScopeId,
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

/// A paragraph's selectable words.
pub(super) struct Selectable {
    id: ElementId,
    text: SharedString,
    styled: StyledText,
    /// Each link's byte range, and where to leave their boxes.
    links: Option<(Rc<Vec<Range<usize>>>, LinkBoxes)>,
    /// Its place in this frame's reading order (`next_order`).
    order: u64,
    /// Its reader's key (`kit::Markdown::reader`).
    reader: SharedString,
}

/// The reader a selection gesture began in, while its press is held. gpui-component's window
/// root makes the default selection scope the active one on every frame, so a reader cannot have
/// a scope of its own. Instead, while a press that began on one reader's words is held, every
/// other reader's paragraphs register in a scope that is never active (`parked`): the drag's end,
/// also a release in a gap or outside the reader, lands only on the first reader's paragraphs,
/// and the copy takes that reader's block of reading order only.
#[derive(Default)]
struct Selecting(Option<SharedString>);

impl gpui::Global for Selecting {}

/// The scope no selection is made in.
fn parked() -> TextSelectionScopeId {
    thread_local! {
        static PARKED: TextSelectionScopeId = TextSelectionScopeId::new();
    }
    PARKED.with(|parked| *parked)
}

/// The paragraphs' reading order in this frame: each takes the next number as it is placed.
/// A reader is laid out in one run, top to bottom, so its paragraphs hold one unbroken block of
/// numbers in reading order. The window's selection copies its pieces sorted by that number and
/// takes every paragraph whose number lies between the selection's two ends: so a copy keeps the
/// reader's order, and with `Selecting` its two ends stay in the reader the drag began in.
#[derive(Default)]
struct Order(u64);

impl gpui::Global for Order {}

fn next_order(cx: &mut App) -> u64 {
    let order = cx.default_global::<Order>();
    order.0 += 1;
    order.0
}

/// As each frame starts (`pages::reader::poll`): the reading order counts from the start.
pub(crate) fn begin_frame(cx: &mut App) {
    cx.set_global(Order(0));
}

impl Selectable {
    pub fn new(id: ElementId, text: SharedString, styled: StyledText) -> Self {
        Self {
            id,
            text,
            styled,
            links: None,
            order: 0,
            reader: SharedString::default(),
        }
    }

    /// The words belong to the reader `key` (`kit::Markdown::reader`).
    pub fn reader(mut self, key: SharedString) -> Self {
        self.reader = key;
        self
    }

    /// Measure the boxes of the links at `ranges` into `boxes`.
    pub fn links(mut self, ranges: Rc<Vec<Range<usize>>>, boxes: LinkBoxes) -> Self {
        self.links = Some((ranges, boxes));
        self
    }
}

/// What a paragraph keeps between frames: its own selection, and the subscription that draws
/// again when a drag changes it.
struct Owned {
    handle: TextSelectionHandle,
    _refresh: Subscription,
    projected: Projected,
}

/// The selection's last projection on a paragraph, with what it was made for: its words, its
/// place, the order and the selection. A paint with all four the same reuses it, so a kept
/// selection does not walk the words again on each frame.
type Projected = Rc<RefCell<Option<(Key, TextSelectionProjection)>>>;

type Key = (
    SharedString,
    Bounds<Pixels>,
    u64,
    Option<gpui_base::TextSelectionSnapshot>,
);

#[cfg(test)]
thread_local! {
    /// How many times a linked paragraph measured its link boxes (a test reads it: an unchanged
    /// redraw measures none).
    pub(crate) static MEASURES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
thread_local! {
    /// How many times a paragraph projected the selection (a test reads it: an unchanged frame
    /// projects none).
    pub(crate) static PROJECTIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Element for Selectable {
    type RequestLayoutState = (TextSelectionHandle, Projected);
    type PrepaintState = Hitbox;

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
        let handle = window.with_element_state(
            global_id.expect("a paragraph’s words have an element id"),
            |kept: Option<Owned>, window| {
                let kept = kept.unwrap_or_else(|| {
                    let handle = TextSelectionHandle::new(self.text.clone(), cx);
                    let refresh = handle.refresh_window_on_change(window, cx);
                    Owned {
                        projected: Rc::default(),
                        handle,
                        _refresh: refresh,
                    }
                });
                ((kept.handle.clone(), kept.projected.clone()), kept)
            },
        );
        let (layout, ()) = self
            .styled
            .request_layout(global_id, inspector_id, window, cx);
        (layout, handle)
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        handle: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.styled
            .prepaint(global_id, inspector_id, bounds, &mut (), window, cx);
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        self.order = next_order(cx);
        let registration = TextSelectionRegistration::new(hitbox.clone(), bounds)
            .with_document_order(self.order)
            .with_scope(
                match cx
                    .try_global::<Selecting>()
                    .and_then(|selecting| selecting.0.as_ref())
                {
                    Some(reader) if *reader != self.reader => parked(),
                    _ => TextSelectionScopeId::default(),
                },
            )
            .with_text_bounds(vec![bounds])
            .with_rendered_element(&handle.0, window, cx);
        handle.0.register(registration, window, cx);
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
        hitbox
    }

    fn paint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        handle: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (handle, projected) = handle;
        // A press on these words starts a gesture in their reader; its release ends it.
        let reader = self.reader.clone();
        let over = bounds;
        window.on_mouse_event(move |event: &gpui::MouseDownEvent, phase, _, cx| {
            if phase.bubble()
                && event.button == gpui::MouseButton::Left
                && over.contains(&event.position)
            {
                cx.set_global(Selecting(Some(reader.clone())));
            }
        });
        window.on_mouse_event(|event: &gpui::MouseUpEvent, phase, _, cx| {
            if phase.capture()
                && event.button == gpui::MouseButton::Left
                && cx
                    .try_global::<Selecting>()
                    .is_some_and(|selecting| selecting.0.is_some())
            {
                cx.set_global(Selecting(None));
            }
        });
        let layout = self.styled.layout().clone();
        let key = (self.text.clone(), bounds, self.order, handle.snapshot(cx));
        let kept = projected
            .borrow()
            .as_ref()
            .filter(|(kept, _)| *kept == key)
            .map(|(_, projection)| projection.clone());
        let projection = match kept {
            Some(projection) => projection,
            None => {
                #[cfg(test)]
                PROJECTIONS.with(|count| count.set(count.get() + 1));
                let projection = handle.update_runs(
                    &[
                        TextSelectionRun::new(self.text.clone(), layout.clone(), bounds)
                            .with_document_order(self.order),
                    ],
                    cx,
                );
                *projected.borrow_mut() = Some((key, projection.clone()));
                projection
            }
        };
        let color = colors().selection;
        for range in projection.ranges().iter().flatten().cloned() {
            paint_selection(&layout, range, color, window);
        }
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
fn line_boxes(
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

/// The selection's highlight behind the words at `range`.
fn paint_selection(
    layout: &gpui::TextLayout,
    range: Range<usize>,
    color: gpui::Hsla,
    window: &mut Window,
) {
    let (Some(start), Some(end)) = (
        layout.position_for_index(range.start),
        layout.position_for_index(range.end),
    ) else {
        return;
    };
    let bounds = layout.bounds();
    let line = layout.line_height();
    let mut quads = Vec::new();
    if start.y == end.y {
        quads.push(Bounds::from_corners(start, point(end.x, end.y + line)));
    } else {
        quads.push(Bounds::from_corners(
            start,
            point(bounds.right(), start.y + line),
        ));
        if end.y > start.y + line {
            quads.push(Bounds::from_corners(
                point(bounds.left(), start.y + line),
                point(bounds.right(), end.y),
            ));
        }
        quads.push(Bounds::from_corners(
            point(bounds.left(), end.y),
            point(end.x, end.y + line),
        ));
    }
    for bounds in quads {
        window.paint_quad(PaintQuad {
            bounds,
            background: color.into(),
            corner_radii: Corners::default(),
            border_widths: Edges::default(),
            border_color: transparent_black(),
            border_style: BorderStyle::default(),
        });
    }
}
