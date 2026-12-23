//! The scroll of one grid. A panel that opens can move the grid to keep the active tile in
//! view, and only that move is undone when the panel closes.
use super::GAP;
use crate::gui::{SplatRoot, kit, theme::XS};
use crate::screen::{self, Grid, Place, Rect};
use gpui::{AnyElement, IntoElement, Pixels, Point, ScrollHandle, Window, point, px};
use std::{cell::Cell, ops::Range, rc::Rc};

#[derive(Default)]
pub(super) struct GridState {
    pub(super) scroll: ScrollHandle,
    pub(super) gesture: kit::scroll::Gesture,
    pub(super) reveal: Option<String>,
    pub(super) active: Option<String>,
    panel: Option<(Pixels, Option<Bookmark>)>,
    /// The rows that Arrange holds still, and the scroll that `Done` gives back.
    pub(super) visit: Option<(u32, Point<Pixels>)>,
}

type Bookmark = (Point<Pixels>, Rc<Cell<Point<Pixels>>>);

impl GridState {
    pub(super) fn arrange(&mut self, rows: u32) {
        if self.visit.is_none() {
            self.visit = Some((rows, self.scroll.offset()));
            self.active = None;
        }
    }

    pub(super) fn end_arrange(&mut self) {
        if let Some((_, scroll)) = self.visit.take() {
            self.scroll.set_offset(scroll);
        }
    }

    pub(super) fn left_origin(&self) -> bool {
        matches!(self.panel, Some((_, None)))
    }

    pub(super) fn navigated(&mut self) {
        if let Some((_, back)) = &mut self.panel {
            *back = None;
        }
    }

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

/// The whole cells of a grid that the DM sees.
pub(super) struct Seen {
    cols: Range<u32>,
    pub(super) rows: Range<u32>,
}

impl Seen {
    pub(super) fn of(root: &SplatRoot, grid: &Grid, window: &Window, cx: &gpui::App) -> Self {
        let state = root.pages.screen.grid_if(&grid.id);
        let scroll = state.map_or_else(Default::default, |state| state.scroll.offset());
        let part = |offset: Pixels, room: f32, cell: f32| {
            // A cell that ends at the edge is whole, also after rounding.
            let (start, slack) = (-f32::from(offset), 0.5);
            let first = ((start - slack) / (cell + GAP)).ceil().max(0.) as u32;
            first..((start + room + GAP + slack) / (cell + GAP)) as u32
        };
        let (width, height) = (
            f32::from(super::room_width(root, window, cx)),
            super::room_height(root, window),
        );
        let row = super::fit_rows(root, grid, window).px();
        // Automatic rows fit the window again after a change, so a new one can take room below.
        let fits = match root.app.screen_kept.row_height {
            Some(_) => 0,
            None => screen::STARTER_ROWS,
        };
        let whole = part(px(0.), height, row).end.max(fits);
        Self {
            cols: part(scroll.x, width, screen::column_width(width, GAP)),
            rows: if grid.end_row() <= whole {
                0..whole
            } else {
                part(scroll.y, height, row)
            },
        }
    }

    pub(super) fn holds(&self, place: Place) -> bool {
        let (col, end) = (place.col.into(), place.col + place.span.cols);
        self.cols.start <= col
            && u32::from(end) <= self.cols.end
            && self.rows.start <= place.row
            && place.end_row() <= self.rows.end
    }
}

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
