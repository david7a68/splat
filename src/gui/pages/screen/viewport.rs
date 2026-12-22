//! The scroll of one grid. A panel that opens can move the grid to keep the active tile in
//! view, and only that move is undone when the panel closes.
use crate::gui::{kit, theme::XS};
use crate::screen::Rect;
use gpui::{AnyElement, IntoElement, Pixels, Point, ScrollHandle, Window, point, px};
use std::{cell::Cell, rc::Rc};

#[derive(Default)]
pub(super) struct GridState {
    pub(super) scroll: ScrollHandle,
    pub(super) gesture: kit::scroll::Gesture,
    /// The tile to bring into view at the next draw.
    pub(super) reveal: Option<String>,
    active: Option<String>,
    /// The open panel's width for the grid, and the offsets before it opened and just after.
    panel: Option<(Pixels, Option<Bookmark>)>,
}

type Bookmark = (Point<Pixels>, Rc<Cell<Point<Pixels>>>);

impl GridState {
    /// The DM moved on while the panel was open.
    pub(super) fn left_origin(&self) -> bool {
        matches!(self.panel, Some((_, None)))
    }

    pub(super) fn navigated(&mut self) {
        if let Some((_, back)) = &mut self.panel {
            *back = None;
        }
    }

    /// Keep the last used tile in view while a panel takes a part of the width.
    pub(super) fn follow_panel(
        &mut self,
        open: bool,
        width: Pixels,
        focused: Option<String>,
    ) -> Option<AnyElement> {
        let now = self.scroll.offset();
        let moved = matches!(&self.panel, Some((_, Some((_, placed)))) if placed.get() != now);
        if moved || self.reveal.is_some() || focused.is_some() && self.active != focused {
            self.navigated();
        }
        self.active = focused.or(self.active.take());
        let back = match self.panel.take() {
            None if !open => return None,
            None => (now, Rc::new(Cell::new(now))),
            Some((_, back)) if !open => {
                if let Some((before, _)) = back {
                    self.scroll.set_offset(before);
                }
                return None;
            }
            Some((old, Some(back))) if old != width => back,
            Some((_, back)) => {
                self.panel = Some((width, back));
                return None;
            }
        };
        self.reveal = self.reveal.take().or_else(|| self.active.clone());
        let (handle, placed) = (self.scroll.clone(), back.1.clone());
        self.panel = Some((width, Some(back)));
        Some(kit::on_prepaint(move |_, _, _| placed.set(handle.offset())).into_any_element())
    }

    pub(super) fn outside(&self, rect: Rect) -> bool {
        let (offset, view) = (self.scroll.offset(), self.scroll.bounds().size);
        let (x, y) = (px(rect.x) + XS + offset.x, px(rect.y) + XS + offset.y);
        x >= view.width
            || x + px(rect.width) <= px(0.)
            || y >= view.height
            || y + px(rect.height) <= px(0.)
    }

    pub(super) fn pan(&mut self, key: &str, window: &mut Window) {
        let step = self.scroll.bounds().size.map(|size| size * 0.75);
        let none = px(0.0);
        let by = match key {
            "up" => point(none, step.height),
            "down" => point(none, -step.height),
            "pageup" => point(step.width, none),
            "pagedown" => point(-step.width, none),
            _ => return,
        };
        kit::scroll::pan_by(&self.scroll, by, window);
    }
}

/// The part of a tile where its lines fit the view. A tile that a panel cuts at its left side
/// keeps its controls in view while `least` of its width stays.
pub(super) fn reading_area(
    mut tile: Rect,
    width: Pixels,
    offset: Pixels,
    least: Option<f32>,
) -> Rect {
    let (left, width) = (-f32::from(offset), f32::from(width));
    let cut = left - tile.x;
    if tile.width > width {
        tile.x = left.clamp(tile.x, tile.x + tile.width - width);
        tile.width = width;
    } else if least.is_some_and(|least| cut > 0. && tile.width - cut >= least) {
        tile.x = left;
        tile.width -= cut;
    }
    tile
}
