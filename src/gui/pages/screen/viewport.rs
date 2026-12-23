//! The scroll of one grid. A panel that opens can move the grid to keep the active tile in
//! view, and only that move is undone when the panel closes.
use super::GAP;
use crate::gui::{SplatRoot, kit, theme::XS};
use crate::screen::{self, Grid, Place, Rect, RowHeight};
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

/// The whole cells of a grid that the DM sees, or will see when its rows fit the window again.
pub(super) struct Seen {
    cols: Range<u32>,
    pub(super) rows: Range<u32>,
    /// A grid that ends here or above it makes no other tile lower.
    pub(super) calm: u32,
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
        let width = f32::from(super::room_width(root, window, cx));
        let height = super::room_height(root, window, super::result_lines(root));
        let row = super::fit_rows(root, grid, window).px();
        let whole = part(px(0.), height, row).end;
        let most = if root.app.screen_kept.row_height.is_some() {
            whole
        } else {
            // The next act has its result over an older one.
            let height = super::room_height(root, window, 2);
            whole.max(part(px(0.), height, RowHeight::LEAST.into()).end)
        };
        let end = grid.end_row();
        let rows = if end <= most {
            0..most
        } else {
            part(scroll.y, height, row)
        };
        Self {
            cols: part(scroll.x, width, screen::column_width(width, GAP)),
            calm: whole.max(screen::STARTER_ROWS).max(end).min(rows.end),
            rows,
        }
    }

    pub(super) fn holds(&self, place: Place) -> bool {
        self.shows(place)
            && u32::from(place.col + place.span.cols) <= self.cols.end
            && place.end_row() <= self.rows.end
    }

    /// The title is in view.
    pub(super) fn shows(&self, place: Place) -> bool {
        self.cols.contains(&place.col.into()) && self.rows.contains(&place.row)
    }

    pub(super) fn overlaps(&self, place: Place) -> bool {
        let (col, end) = (u32::from(place.col), place.col + place.span.cols);
        col < self.cols.end
            && u32::from(end) > self.cols.start
            && place.row < self.rows.end
            && place.end_row() > self.rows.start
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
