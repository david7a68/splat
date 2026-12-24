//! One text in two columns. Its pieces fill the first column when the second one is longer than the
//! pane.
use super::refresh_next_frame;
use crate::gui::theme::L;
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, Pixels, Point, ScrollHandle, Window, point,
    prelude::*, px, relative, size,
};
use std::{cell::Cell, panic::Location, rc::Rc};

/// How far the columns stand under the top of the window. The page keeps it, so the first frame of
/// the next text knows its room.
#[derive(Clone)]
pub struct ColumnsTop(Rc<Cell<Pixels>>);

impl Default for ColumnsTop {
    fn default() -> Self {
        Self(Rc::new(Cell::new(px(260.0))))
    }
}

/// A part of the text that stays in one column.
pub struct Piece {
    /// It starts with a heading.
    pub section: bool,
    pub element: AnyElement,
}

/// How many pieces the first column has. That is the first piece alone while the rest fits beside it.
/// Else the later pieces follow it: whole sections when both columns fit then, else the pieces that
/// fit, and with a text that is too long for both, as many as the first column has room for.
fn first_column(pieces: &[(bool, Pixels)], room: Pixels) -> usize {
    let height =
        |pieces: &[(bool, Pixels)]| pieces.iter().map(|(_, height)| *height).sum::<Pixels>();
    let fits = |at: &usize| *at == 1 || height(&pieces[..*at]) <= room;
    let whole = |at: &usize| fits(at) && height(&pieces[*at..]) <= room;
    let splits = 1..pieces.len();
    let section = |at: &usize| *at == 1 || pieces[*at].0;
    let at = splits.clone().filter(section).find(whole);
    let at = at.or_else(|| splits.clone().find(whole));
    at.or_else(|| splits.rev().find(fits)).unwrap_or(1)
}

/// `pieces` in columns of one `width`. A page draws it only where two of them fit.
pub fn columns(
    pieces: Vec<Piece>,
    (width, gap): (Pixels, Pixels),
    top: &ColumnsTop,
    scroll: &ScrollHandle,
) -> AnyElement {
    Columns {
        pieces,
        width,
        gap,
        top: top.clone(),
        scroll: scroll.clone(),
    }
    .into_any_element()
}

struct Columns {
    pieces: Vec<Piece>,
    width: Pixels,
    gap: Pixels,
    top: ColumnsTop,
    scroll: ScrollHandle,
}

impl Columns {
    fn split(&self, heights: &[(bool, Pixels)], window: &Window) -> usize {
        let room = window.viewport_size().height - self.top.0.get() - L;
        first_column(heights, room)
    }
}

impl Element for Columns {
    /// The heights, and how many pieces the first column has.
    type RequestLayoutState = (Vec<(bool, Pixels)>, usize);
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let room = size(
            AvailableSpace::Definite(self.width),
            AvailableSpace::MinContent,
        );
        let mut heights = Vec::new();
        for piece in &mut self.pieces {
            let height = piece.element.layout_as_root(room, window, cx).height;
            heights.push((piece.section, height));
        }
        let first = self.split(&heights, window);
        let height =
            |heights: &[(bool, Pixels)]| heights.iter().map(|(_, height)| *height).sum::<Pixels>();
        let (left, right) = heights.split_at(first.min(heights.len()));
        let mut style = gpui::Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = height(left).max(height(right)).into();
        style.flex_shrink = 0.0;
        (window.request_layout(style, [], cx), (heights, first))
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (heights, first): &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.top.0.set(bounds.top() - self.scroll.offset().y);
        if self.split(heights, window) != *first {
            refresh_next_frame(window);
        }
        let mut at: Point<Pixels> = bounds.origin;
        for (row, (piece, (_, height))) in self.pieces.iter_mut().zip(heights).enumerate() {
            if row == *first {
                at = bounds.origin + point(self.width + self.gap, px(0.0));
            }
            piece.element.prepaint_at(at, window, cx);
            at.y += *height;
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        for piece in &mut self.pieces {
            piece.element.paint(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_column_takes_what_the_second_has_no_room_for() {
        let first = |pieces: &[(bool, f32)], room: f32| {
            let pieces: Vec<_> = pieces
                .iter()
                .map(|(section, height)| (*section, px(*height)))
                .collect();
            first_column(&pieces, px(room))
        };
        let aboleth = [
            (false, 360.0),
            (true, 80.0),
            (false, 380.0),
            (true, 90.0),
            (false, 500.0),
            (true, 200.0),
        ];
        assert_eq!(
            first(&aboleth, 1400.0),
            1,
            "the words fit beside the numbers"
        );
        assert_eq!(
            first(&aboleth, 830.0),
            3,
            "a whole section goes to the left"
        );
        let long = [
            (false, 360.0),
            (true, 700.0),
            (false, 100.0),
            (false, 100.0),
        ];
        assert_eq!(first(&long, 800.0), 1);
        assert_eq!(
            first(&[(false, 360.0), (true, 300.0), (false, 700.0)], 800.0),
            2
        );
        assert_eq!(first(&[(false, 900.0), (true, 900.0)], 800.0), 1);
        let endless = [
            (false, 300.0),
            (true, 200.0),
            (false, 200.0),
            (false, 900.0),
        ];
        assert_eq!(
            first(&endless, 800.0),
            3,
            "as much as the column has room for"
        );
        assert_eq!(first(&[(false, 100.0)], 800.0), 1);
    }
}
