//! A grid keeps its own scroll handle. Opening a panel may move the grid to keep
//! the active tile visible. Only that automatic move is reversed on close.
use crate::gui::kit;
use crate::screen::{Rect, TileId};
use gpui::{AnyElement, IntoElement, Pixels, Point, ScrollHandle, Window, point, px};
use std::cell::Cell;
use std::rc::Rc;

#[derive(Default)]
pub(super) struct GridState {
    pub(super) scroll: ScrollHandle,
    pub(super) gesture: kit::scroll::Gesture,
    pub(super) reveal: Option<TileId>,
    active: Option<TileId>,
    panel: Panel,
}

#[derive(Default)]
enum Panel {
    #[default]
    Closed,
    Open {
        width: Pixels,
        restore: Option<Bookmark>,
    },
}

struct Bookmark {
    before: Point<Pixels>,
    // The offset just after layout has brought the active tile into view.
    placed: Rc<Cell<Point<Pixels>>>,
}

impl GridState {
    /// The Notes panel must not refocus an old tile and pan back to it after a move.
    pub(super) fn left_origin(&self) -> bool {
        matches!(self.panel, Panel::Open { restore: None, .. })
    }

    pub(super) fn navigated(&mut self) {
        if let Panel::Open { restore, .. } = &mut self.panel {
            *restore = None;
        }
    }

    /// Remember the last tile even when a button in the bar takes focus on the
    /// way into Notes. A grid scroll, a new tile or a change of grid cancels the
    /// return. Compare offsets to cover the scrollbars and the wheel as well as keys.
    pub(super) fn follow_panel(
        &mut self,
        panel_open: bool,
        width: Pixels,
        focused: Option<TileId>,
    ) -> Option<AnyElement> {
        if self.reveal.is_some() || focused.is_some() && self.active != focused {
            self.navigated();
        }
        if let Some(tile) = focused {
            self.active = Some(tile);
        }
        let now = self.scroll.offset();
        let restore = match &mut self.panel {
            Panel::Closed if !panel_open => return None,
            Panel::Closed => Bookmark {
                before: now,
                placed: Rc::new(Cell::new(now)),
            },
            Panel::Open {
                width: old,
                restore,
            } => {
                if restore
                    .as_ref()
                    .is_some_and(|saved| saved.placed.get() != now)
                {
                    *restore = None;
                }
                if !panel_open {
                    if let Some(saved) = restore.take() {
                        self.scroll.set_offset(saved.before);
                    }
                    self.panel = Panel::Closed;
                    return None;
                }
                if width == *old {
                    return None;
                }
                restore.take()?
            }
        };
        self.reveal = self.reveal.take().or_else(|| self.active.clone());
        let placed = restore.placed.clone();
        self.panel = Panel::Open {
            width,
            restore: Some(restore),
        };
        let handle = self.scroll.clone();
        Some(kit::on_prepaint(move |_, _, _| placed.set(handle.offset())).into_any_element())
    }

    /// Test the tile itself. A visible tile can have a scroll of its own.
    pub(super) fn outside(&self, rect: Rect) -> bool {
        let offset = self.scroll.offset();
        let size = self.scroll.bounds().size;
        // The plane leaves XS around the grid for Arrange's frames.
        let x = px(rect.x) + crate::gui::theme::XS + offset.x;
        let y = px(rect.y) + crate::gui::theme::XS + offset.y;
        x >= size.width
            || x + px(rect.width) <= px(0.)
            || y >= size.height
            || y + px(rect.height) <= px(0.)
    }

    pub(super) fn pan(&mut self, key: &str, window: &mut Window) {
        let view = self.scroll.bounds().size;
        let step = |size: Pixels| size * 0.75;
        let none = px(0.0);
        let by = match key {
            "up" => point(none, step(view.height)),
            "down" => point(none, -step(view.height)),
            "pageup" => point(step(view.width), none),
            "pagedown" => point(-step(view.width), none),
            _ => return,
        };
        kit::scroll::pan_by(&self.scroll, by, window);
    }
}

/// A wide tile keeps its cells. Its reading area fits the viewport and follows
/// the visible part of the tile, so one line never needs a sideways scroll.
/// Beside a panel, a neighbour can also use the visible part if its controls
/// still fit. Keep the original cells for reveal and the panel’s return offset.
pub(super) fn reading_area(
    mut tile: Rect,
    width: Pixels,
    offset: Pixels,
    least: Option<f32>,
) -> Rect {
    let left = -f32::from(offset);
    let width = f32::from(width);
    if tile.width > width {
        tile.x = left.clamp(tile.x, tile.x + tile.width - width);
        tile.width = width;
    } else if let Some(least) = least {
        // Protect the beginning of an adjacent row. Trimming its other end
        // can give the selected notice a shorter summary.
        let cut = left - tile.x;
        if cut > 0. && tile.width - cut >= least {
            tile.x = left;
            tile.width -= cut;
        }
    }
    tile
}
