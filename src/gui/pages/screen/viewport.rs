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
    width: Option<Pixels>,
    /// Where the page drew the active tile last, inside the grid.
    pub(super) drawn: Option<Rect>,
    /// The tile that the DM pressed in last, and the place of the grid then.
    pressed: Option<(String, Point<Pixels>)>,
    panel: Option<(Pixels, Option<Bookmark>)>,
    pub(super) visit: Option<Visit>,
}

/// The rows that Arrange holds still, and what `Done` gives back.
pub(super) struct Visit {
    pub(super) rows: u32,
    /// The tiles that Arrange added, or added a tab to.
    pub(super) added: Vec<String>,
    scroll: Point<Pixels>,
    active: Option<String>,
}

/// The place of the grid before a panel opened, and where the panel moved it.
struct Bookmark {
    width: Option<Pixels>,
    before: Point<Pixels>,
    placed: Rc<Cell<Point<Pixels>>>,
}

impl GridState {
    pub(super) fn arrange(&mut self, rows: u32) {
        self.visit.get_or_insert_with(|| Visit {
            rows,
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

    pub(super) fn navigated(&mut self) {
        if let Some((_, back)) = &mut self.panel {
            *back = None;
        }
    }

    pub(super) fn press(&mut self, tile: String) {
        self.pressed = Some((tile, self.scroll.offset()));
    }

    /// The DM can see half of the active tile, or half a view of it. After a press in the tile, any
    /// part of it is enough until the grid moves.
    fn shows_active(&self) -> bool {
        let pressed = self.pressed.as_ref().is_some_and(|(tile, at)| {
            Some(tile) == self.active.as_ref() && *at == self.scroll.offset()
        });
        self.drawn.is_some_and(|rect| {
            let at = point(px(rect.x) + XS, px(rect.y) + XS) + self.scroll.offset();
            let tile = Bounds::new(at, size(px(rect.width), px(rect.height)));
            let view = Bounds::new(Point::default(), self.scroll.bounds().size);
            let (shown, most) = (tile.intersect(&view).size, tile.size.min(&view.size));
            let least = if pressed { 0. } else { 0.5 };
            tile.intersects(&view)
                && shown.width >= most.width * least
                && shown.height >= most.height * least
        })
    }

    /// A new width gives the tiles new places, which `place` answers. The active tile stays in view
    /// when it was in view: the DM can have moved the grid to read another one.
    pub(super) fn follow_panel(
        &mut self,
        open: bool,
        width: Pixels,
        focused: Option<String>,
        place: impl Fn(&str) -> Option<Rect>,
    ) -> Option<AnyElement> {
        let now = self.scroll.offset();
        let moved = matches!(&self.panel, Some((_, Some(back))) if back.placed.get() != now);
        let another = focused.is_some() && self.active != focused;
        if moved || self.reveal.is_some() || another {
            self.navigated();
        }
        let shown = another || self.shows_active();
        self.active = focused.or(self.active.take());
        let was = self.drawn.filter(|_| !another);
        self.drawn = self.active.as_deref().and_then(place);
        let last = self.width.replace(width);
        let panel = self.panel.take();
        let mut keeps = None;
        // At the width from before the panel, the place from before the panel is right.
        let returns = !open && matches!(&panel, Some((_, Some(back))) if back.width == Some(width));
        if shown && !returns && last.is_some_and(|old| old != width) && self.reveal.is_none() {
            // A tile that is taller than the view keeps the lines that the DM reads.
            let tall = |tile: &Rect| px(tile.height) + XS * 2. > self.scroll.bounds().size.height;
            match was.zip(self.drawn.filter(tall)) {
                Some((was, tile)) => keeps = Some(now.y + px(was.y - tile.y)),
                None => self.reveal.clone_from(&self.active),
            }
        }
        let remember = self.follow_bookmark(open, width, last, now, panel);
        if let Some(y) = keeps {
            self.scroll.set_offset(point(self.scroll.offset().x, y));
        }
        remember
    }

    fn follow_bookmark(
        &mut self,
        open: bool,
        width: Pixels,
        last: Option<Pixels>,
        now: Point<Pixels>,
        panel: Option<(Pixels, Option<Bookmark>)>,
    ) -> Option<AnyElement> {
        let back = match panel {
            None if !open => return None,
            None => Bookmark {
                width: last,
                before: now,
                placed: Rc::new(Cell::new(now)),
            },
            Some((_, back)) if !open => {
                if let Some(back) = back {
                    self.scroll.set_offset(back.before);
                }
                return None;
            }
            Some((old, Some(back))) if old != width => back,
            Some((_, back)) => {
                self.panel = Some((width, back));
                return None;
            }
        };
        let (handle, placed) = (self.scroll.clone(), back.placed.clone());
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
        let height = window.viewport_size().height - strip - page;
        Self {
            width: width.into(),
            height: (height - measured.results.get()).into(),
            chosen: root
                .app
                .screen_kept
                .row_height
                .map(i64::from)
                .map(RowHeight::new),
        }
    }

    /// A completed act floats above the page. Only a question or a fault takes room.
    pub(super) fn row(&self, rows: u32) -> RowHeight {
        let rows = if rows == 0 {
            screen::STARTER_ROWS
        } else {
            rows
        };
        let room = self.height - f32::from(XS * 2.);
        self.chosen
            .unwrap_or_else(|| RowHeight::fit(room, rows, GAP))
    }

    /// Draw tiles in reading order from the scroll `from`, which moves as far as the tile `reveal`
    /// needs.
    fn draw(&self, tiles: &[(&str, Place)], from: Point<Pixels>, reveal: Option<&str>) -> Drawn {
        let column = screen::column_width(self.width, GAP);
        let rows = tiles.iter().map(|(_, place)| place.end_row());
        let row = self.row(rows.max().unwrap_or(0)).px();
        let (laid, height) = super::tile_layout(tiles.to_vec(), px(self.width), row, false);
        let view = size(px(self.width) + L + XS, px(self.height));
        let most = (px(height.max(row)) + XS * 2. - view.height).max(px(0.));
        let corner = point(XS, XS);
        let mut offset = point(px(0.), from.y.max(-most));
        if let Some((_, rect)) = laid.iter().find(|(id, _)| Some(*id) == reveal) {
            let tile = size(px(rect.width), px(rect.height));
            let tile = Bounds::new(corner + offset + point(px(rect.x), px(rect.y)), tile);
            let (tile, view) = (tile.dilate(XS), Bounds::new(Point::default(), view));
            let (align, axis) = (Align::Least, Axis::Vertical);
            offset.y = kit::reveal::along(tile, view, offset.y, most, align, axis);
        }
        let at = corner + offset;
        let tiles = laid.into_iter().map(|(id, mut rect)| {
            rect.x += f32::from(at.x);
            rect.y += f32::from(at.y);
            (id.to_owned(), rect)
        });
        Drawn {
            tiles: tiles.collect(),
            view: (view.width.into(), view.height.into()),
            column,
            scroll: offset,
            scrolls: most > px(0.),
        }
    }
}

/// The results scroll in this height.
pub(super) fn most_results() -> Pixels {
    (LINE + S) * 4. + S * 2.
}

/// Where the page draws each tile of a grid, from the corner of the view.
#[derive(Default)]
pub(super) struct Drawn {
    pub(super) tiles: Vec<(String, Rect)>,
    pub(super) view: (f32, f32),
    column: f32,
    pub(super) scroll: Point<Pixels>,
    pub(super) scrolls: bool,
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
            from: state.map_or_else(Default::default, |state| match &state.visit {
                Some(visit) => visit.scroll,
                None => state.scroll.offset(),
            }),
            arranging: root.pages.screen.arranging,
        };
        scene.now = scene.draw(grid, None);
        scene
    }

    pub(super) fn front(&self, tile: &Tile) -> Option<&'a Kind> {
        self.fronts.get(&*tile.id).map(|tab| &tab.kind)
    }

    pub(super) fn row(&self, grid: &Grid) -> f32 {
        self.room.row(grid.end_row()).px()
    }

    /// The first row that starts in the view.
    pub(super) fn first_row(&self) -> u32 {
        let above = -f32::from(self.now.scroll.y + XS);
        (above / (self.row(self.grid) + GAP)).ceil() as u32
    }

    /// The page with `grid` on it, moved to show the tile `new`. After Arrange, the view from before
    /// it can stay.
    pub(super) fn draw(&self, grid: &Grid, new: Option<&str>) -> Drawn {
        let tiles = grid.reading_order().into_iter();
        let tiles: Vec<_> = tiles.map(|tile| (&*tile.id, tile.place)).collect();
        let draw = |reveal| self.room.draw(&tiles, self.from, reveal);
        if self.arranging {
            let still = draw(None);
            if new.is_none_or(|new| still.stays_for(new, true)) {
                return still;
            }
        }
        draw(new)
    }
}
