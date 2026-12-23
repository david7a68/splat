//! The scroll of one grid, and where the page draws its tiles. A panel that opens can move the
//! grid to keep the active tile in view, and only that move is undone when the panel closes.
use super::GAP;
use crate::gui::theme::{self, Density, L, S, XS};
use crate::gui::{SplatRoot, kit, kit::reveal::Align};
use crate::screen::{self, DmScreen, Grid, Kind, Place, Rect, RowHeight, Tab, Tile, TileKey};
use gpui::{AnyElement, Axis, Bounds, IntoElement, Pixels, Point, ScrollHandle, Window};
use gpui::{point, px, size};
use std::{cell::Cell, collections::HashMap, rc::Rc};

#[derive(Default)]
pub(super) struct GridState {
    pub(super) scroll: ScrollHandle,
    pub(super) gesture: kit::scroll::Gesture,
    pub(super) reveal: Option<String>,
    pub(super) active: Option<String>,
    panel: Option<(Pixels, Option<Bookmark>)>,
    pub(super) visit: Option<Visit>,
}

/// The rows that Arrange holds still, and what `Done` gives back.
pub(super) struct Visit {
    pub(super) rows: u32,
    pub(super) results: f32,
    /// The tiles that Arrange added, or added a tab to.
    pub(super) added: Vec<String>,
    scroll: Point<Pixels>,
    active: Option<String>,
}

type Bookmark = (Point<Pixels>, Rc<Cell<Point<Pixels>>>);

impl GridState {
    pub(super) fn arrange(&mut self, rows: u32, results: f32) {
        self.visit.get_or_insert_with(|| Visit {
            rows,
            results,
            added: Vec::new(),
            scroll: self.scroll.offset(),
            active: self.active.take(),
        });
    }

    /// Answers the tile that had the keyboard last in Arrange, and if this visit added it.
    pub(super) fn end_arrange(&mut self) -> Option<(String, bool)> {
        let visit = self.visit.take()?;
        self.scroll.set_offset(visit.scroll);
        let last = self.active.take();
        self.active = last.clone().or(visit.active);
        last.map(|last| (last.clone(), visit.added.contains(&last)))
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

/// What the page takes from the height of the tiles, as it was drawn last in play.
#[derive(Default)]
pub(super) struct Measured {
    /// All but the tiles, the results and the strip of a fight.
    pub(super) page: Cell<Option<Pixels>>,
    /// The results of other parts: a tracker, a rest, a group in the fight.
    pub(super) results: Cell<Pixels>,
}

/// Draw again with a new measure.
pub(super) fn note<T: PartialEq + Copy>(measure: &Cell<T>, now: T, window: &Window) {
    if measure.replace(now) != now {
        kit::refresh_next_frame(window);
    }
}

const LINE: Pixels = Density::Read.control();

/// The room that the page has for the tiles of a grid.
pub(super) struct Room {
    /// Of the columns.
    width: f32,
    /// Of the view, with no result under it.
    height: f32,
    others: f32,
    chosen: Option<RowHeight>,
}

impl Room {
    pub(super) fn of(root: &SplatRoot, window: &Window, cx: &gpui::App) -> Self {
        let measured = &root.pages.screen.measured;
        let page = measured.page.get().unwrap_or_else(|| {
            let play_bar = LINE + S + theme::HAIRLINE_WIDTH;
            play_bar + Density::Read.row() + S * 3. - XS
        });
        let strip = super::super::run::strip_height(root).unwrap_or_default();
        let width = super::room_width(root, window, cx);
        let mut height = window.viewport_size().height - strip - page;
        if width < px(screen::MIN_GRID_WIDTH) {
            height -= theme::SCROLL_BAR_WIDTH;
        }
        Self {
            width: width.into(),
            height: height.into(),
            others: measured.results.get().into(),
            chosen: root
                .app
                .screen_kept
                .row_height
                .map(i64::from)
                .map(RowHeight::new),
        }
    }

    /// The height of the results with `lines` of the DM screen's own. The older ones take a second
    /// line.
    pub(super) fn results(&self, lines: usize) -> f32 {
        match own_results(lines) + px(self.others) {
            none if none <= px(0.) => 0.,
            lines => (lines + S + theme::HAIRLINE_WIDTH)
                .min(most_results())
                .into(),
        }
    }

    /// The rows of every layout fit the window, down to the least height. One line of results has
    /// its room at all times: its coming and going moves no tile.
    pub(super) fn row(&self, rows: u32, results: f32) -> RowHeight {
        let one = f32::from(own_results(1) + S + theme::HAIRLINE_WIDTH);
        let rows = if rows == 0 {
            screen::STARTER_ROWS
        } else {
            rows
        };
        let room = self.height - results.max(one) - f32::from(XS * 2.);
        self.chosen
            .unwrap_or_else(|| RowHeight::fit(room, rows, GAP))
    }

    /// Draw tiles from the scroll `from`, which moves as far as the tile `reveal` needs.
    fn draw(
        &self,
        tiles: &[(&str, Place, Option<&Kind>)],
        lines: usize,
        from: Point<Pixels>,
        reveal: Option<&str>,
    ) -> Drawn {
        let (results, column) = (self.results(lines), screen::column_width(self.width, GAP));
        let rows = tiles.iter().map(|(_, place, _)| place.end_row());
        let row = self.row(rows.max().unwrap_or(0), results).px();
        let places = tiles.iter().map(|(id, place, kind)| ((*id, *kind), *place));
        let (laid, height) = super::tile_layout(places.collect(), px(self.width), row, false);
        let view = size(px(self.width) + L + XS, px(self.height - results));
        let wide = px(self.width.max(screen::MIN_GRID_WIDTH)) + L + XS;
        let most = point(
            wide - view.width,
            px(height.max(row)) + XS * 2. - view.height,
        );
        let most = most.max(&Point::default());
        let corner = point(XS, XS);
        let mut offset = point(from.x.max(-most.x), from.y.max(-most.y));
        if let Some((_, rect)) = laid.iter().find(|((id, _), _)| Some(*id) == reveal) {
            let rect = reading_area(*rect, px(self.width), offset.x, None);
            let tile = size(px(rect.width), px(rect.height));
            let tile = Bounds::new(corner + offset + point(px(rect.x), px(rect.y)), tile);
            let (tile, view) = (tile.dilate(XS), Bounds::new(Point::default(), view));
            let to =
                |old, most, axis| kit::reveal::along(tile, view, old, most, Align::Least, axis);
            offset = point(
                to(offset.x, most.x, Axis::Horizontal),
                to(offset.y, most.y, Axis::Vertical),
            );
        }
        let at = corner + offset;
        let tiles = laid.into_iter().map(|((id, kind), rect)| {
            let least = least_part(kind, column);
            let mut rect = reading_area(rect, px(self.width), offset.x, least);
            rect.x += f32::from(at.x);
            rect.y += f32::from(at.y);
            (id.to_owned(), rect)
        });
        Drawn {
            tiles: tiles.collect(),
            view: (view.width.into(), view.height.into()),
            column,
            scroll: offset,
        }
    }
}

/// The results scroll in this height.
pub(super) fn most_results() -> Pixels {
    (LINE + S) * 4. + S * 2.
}

/// The DM screen's own results, each line with its gap.
pub(super) fn own_results(lines: usize) -> Pixels {
    match lines {
        0 => px(0.),
        1 => theme::MIN_TARGET + S,
        _ => theme::MIN_TARGET + S + LINE + S,
    }
}

/// Where the page draws each tile of a grid, from the corner of the view.
#[derive(Default)]
pub(super) struct Drawn {
    pub(super) tiles: Vec<(String, Rect)>,
    pub(super) view: (f32, f32),
    column: f32,
    pub(super) scroll: Point<Pixels>,
}

impl Drawn {
    fn rect(&self, tile: &str) -> Option<Rect> {
        let mut tiles = self.tiles.iter();
        tiles.find(|(id, _)| id == tile).map(|(_, rect)| *rect)
    }

    fn holds(&self, rect: Rect) -> bool {
        // An edge that rounds to a pixel outside is in the view.
        let within = |start: f32, length: f32, room: f32| start > -1. && start + length < room + 1.;
        within(rect.x, rect.width, self.view.0) && within(rect.y, rect.height, self.view.1)
    }

    pub(super) fn whole(&self, tile: &str) -> bool {
        self.rect(tile).is_some_and(|rect| self.holds(rect))
    }

    /// The title line is in the view, across its first column.
    pub(super) fn titled(&self, tile: &str) -> bool {
        let title = |rect| Rect {
            width: self.column,
            height: super::tile::TITLE_LINE.into(),
            ..rect
        };
        self.rect(tile).is_some_and(|rect| self.holds(title(rect)))
    }

    /// The view from before Arrange stays while it shows a part of the tile. A tile that Arrange
    /// added shows its title too.
    pub(super) fn stays_for(&self, tile: &str, added: bool) -> bool {
        match added {
            true => self.titled(tile),
            false => self.part(tile) > 0,
        }
    }

    /// The whole pixels of the tile that are in the view.
    pub(super) fn part(&self, tile: &str) -> i64 {
        let along = |start: f32, length: f32, room: f32| {
            ((start + length).min(room) - start.max(0.)).max(0.).round() as i64
        };
        self.rect(tile).map_or(0, |rect| {
            along(rect.x, rect.width, self.view.0) * along(rect.y, rect.height, self.view.1)
        })
    }
}

/// A grid as the DM sees it, or sees it again after Arrange.
pub(super) struct Scene<'a> {
    pub(super) screen: &'a DmScreen,
    pub(super) grid: &'a Grid,
    pub(super) now: Drawn,
    fronts: HashMap<&'a str, &'a Tab>,
    room: Room,
    lines: usize,
    from: Point<Pixels>,
    arranging: bool,
}

impl<'a> Scene<'a> {
    pub(super) fn of(root: &'a SplatRoot, grid: &'a Grid, window: &Window, cx: &gpui::App) -> Self {
        let front = |tile: &'a Tile| {
            let key = TileKey {
                grid: grid.id.clone(),
                tile: tile.id.clone(),
            };
            Some((&*tile.id, super::selected(root, &key, tile)?))
        };
        let state = root.pages.screen.grid_if(&grid.id);
        let mut scene = Self {
            screen: &root.app.screen,
            grid,
            now: Drawn::default(),
            fronts: grid.tiles.iter().filter_map(front).collect(),
            room: Room::of(root, window, cx),
            lines: root.app.screen.acts.newest_first().count(),
            from: state.map_or_else(Default::default, |state| match &state.visit {
                Some(visit) => visit.scroll,
                None => state.scroll.offset(),
            }),
            arranging: root.pages.screen.arranging,
        };
        scene.now = scene.draw(grid, scene.lines, None);
        scene
    }

    pub(super) fn front(&self, tile: &Tile) -> Option<&'a Kind> {
        self.fronts.get(&*tile.id).map(|tab| &tab.kind)
    }

    /// The height of a row of `grid` that lasts. The act can add or end a line of results, but that
    /// line stays for some seconds or until the next act: `Cost` does not count it.
    pub(super) fn row(&self, grid: &Grid) -> f32 {
        let results = self.room.results(self.lines);
        self.room.row(grid.end_row(), results).px()
    }

    /// The first row that starts in the view.
    pub(super) fn first_row(&self) -> u32 {
        let above = -f32::from(self.now.scroll.y + XS);
        (above / (self.row(self.grid) + GAP)).ceil() as u32
    }

    /// The page with `grid` on it, moved to show the tile `new` with its last tab in front. After
    /// Arrange, the view from before it can stay.
    pub(super) fn draw(&self, grid: &Grid, lines: usize, new: Option<&str>) -> Drawn {
        let tiles = grid.tiles.iter().map(|tile| {
            let front = match new {
                Some(id) if tile.id == id => tile.tabs.last().map(|tab| &tab.kind),
                _ => self.front(tile),
            };
            (&*tile.id, tile.place, front)
        });
        let tiles: Vec<_> = tiles.collect();
        let draw = |reveal| self.room.draw(&tiles, lines, self.from, reveal);
        if self.arranging {
            let still = draw(None);
            if new.is_none_or(|new| still.stays_for(new, true)) {
                return still;
            }
        }
        draw(new)
    }
}

/// Buttons and notices stay in view while a part of their tile does.
pub(super) fn least_part(kind: Option<&Kind>, column: f32) -> Option<f32> {
    let acts = |kind: &&Kind| matches!(kind, Kind::QuickActions(_) | Kind::Due | Kind::Trackers);
    let kind = kind.filter(acts)?;
    Some(f32::from(kind.spec().least.cols) * (column + GAP) - GAP)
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
