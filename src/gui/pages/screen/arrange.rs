//! Arrange: the DM moves, resizes, swaps, adds and removes the tiles of a grid.
use super::settings::{self, Field, SettingsKind};
use super::{GAP, Gauge, Titles, acts_on, grids, on_grid, placement, tabs, viewport};
use crate::gui::theme::{self, Density, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{
    self, By, Grid, Kind, Place, Rect, Seam, ShownGrid, Span, TabKey, Tile, TileKey,
};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels,
    Point, SharedString, Styled, Window, div, px,
};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

pub(super) fn addable() -> [Kind; 10] {
    [
        Kind::Section(screen::Section::log()),
        Kind::Party,
        Kind::Encounters,
        Kind::Run,
        Kind::QuickActions(Vec::new()),
        Kind::Due,
        Kind::Trackers,
        Kind::CurrentScene,
        Kind::Rolls,
        Kind::Lookup,
    ]
}

/// A free cell that the DM pressed: the next new tile goes there.
pub(super) type FreeCell = (u16, u32);

pub(super) enum Drag {
    Tile(TileDrag),
    Edge(EdgeDrag),
}

/// The line between tiles, with the places that they have when the DM lets go.
pub(super) struct EdgeDrag {
    grid: Arc<Grid>,
    seam: Seam,
    to: Vec<(String, Place)>,
}

pub(super) struct TileDrag {
    grid: Arc<Grid>,
    key: TileKey,
    from: Place,
    to: Place,
    resize: bool,
    grabbed: (i64, i64),
    /// The tiles that stop a resize.
    stops: Vec<String>,
}

impl Drag {
    /// The grid as the press found it. The places and the names of a drag are of this grid only.
    fn grid(&self) -> &Arc<Grid> {
        match self {
            Self::Tile(drag) => &drag.grid,
            Self::Edge(drag) => &drag.grid,
        }
    }

    pub(super) fn moves(&self, key: &TileKey) -> bool {
        match self {
            Self::Tile(drag) => drag.key == *key,
            Self::Edge(drag) => {
                key.grid == drag.grid.id && drag.to.iter().any(|(id, _)| *id == key.tile)
            }
        }
    }
}

impl TileDrag {
    fn swaps<'a>(&self, grid: &'a Grid) -> Option<&'a Tile> {
        let tile = grid.tile(&self.key.tile)?;
        let others: Vec<_> = in_the_way(grid, &self.key.tile, self.to).collect();
        let [other] = others[..] else { return None };
        (!self.resize && tile.fits(other.place) && other.fits(self.from)).then_some(other)
    }
}

/// `“Party”`, or `“Party” and “Lookup”`.
fn named<'a>(titles: &Titles, tiles: impl IntoIterator<Item = &'a String>) -> String {
    let names = tiles.into_iter().map(|id| format!("“{}”", titles[id]));
    splat_campaign::and_list(&names.collect::<Vec<_>>())
}

fn in_the_way<'a>(grid: &'a Grid, tile: &str, to: Place) -> impl Iterator<Item = &'a Tile> {
    let others = grid.tiles.iter().filter(move |other| other.id != tile);
    others.filter(move |other| other.place.overlaps(to))
}

pub(super) enum Hint {
    Layout(String),
    Lookup,
    Trackers(Option<crate::trackers::ledger::NoticeRef>),
}

#[derive(Default)]
pub(crate) struct State {
    pub(super) drag: Option<Drag>,
    pub(super) hint: Option<Hint>,
    pub(super) gauge: Option<Gauge>,
    drawn: Rc<Cell<(Point<Pixels>, Point<Pixels>)>>,
    pub(super) scroll: gpui::ScrollHandle,
    /// The free cell under the pointer, where `Add tile` stands.
    over: Option<FreeCell>,
    /// The `Arrange` button, which has the keyboard again when the page shows no tile.
    button: Option<gpui::FocusHandle>,
}

impl State {
    fn cell(&self, at: Point<Pixels>) -> Option<(i64, i64)> {
        let gauge = self.gauge?;
        let (origin, offset) = self.drawn.get();
        let at = at - origin - (self.scroll.offset() - offset);
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        let (col, row) = screen::cell_at(x, y, gauge.column, gauge.row, GAP);
        Some((col.into(), row.into()))
    }

    /// The nearest line down and the nearest line across.
    fn line(&self, at: Point<Pixels>) -> Option<(u32, u32)> {
        let gauge = self.gauge?;
        let half = gpui::point(px(gauge.column + GAP), px(gauge.row + GAP)) / 2.;
        let (col, row) = self.cell(at + half)?;
        Some((col.try_into().ok()?, row.try_into().ok()?))
    }
}

pub(crate) fn request_trackers(
    root: &mut SplatRoot,
    notice: Option<crate::trackers::ledger::NoticeRef>,
) -> bool {
    let waits = root.app.page == crate::Page::Screen
        && root.pages.screen.arranging
        && root.app.lookup.place() == crate::lookup::Place::Arranged;
    if waits {
        root.pages.screen.arrange.hint = Some(Hint::Trackers(notice));
    }
    waits
}

pub(super) fn guidance(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let opens = |page| {
        let words = format!("Finish arranging to open {page}.");
        (words, Some(format!("Done and open {page}")))
    };
    let (words, action) = match &root.pages.screen.arrange.hint {
        Some(Hint::Layout(words)) => (words.clone(), None),
        Some(Hint::Lookup) => opens("Lookup"),
        Some(Hint::Trackers(_)) => opens("Trackers"),
        None => (
            "Drag a tile, or the edge between two. The arrows move the tile, and Shift+arrows resize it."
                .into(),
            None,
        ),
    };
    let action = action.map(|name| {
        kit::Button::secondary("screen-finish-open", name)
            .density(Density::Read)
            .on_click(cx.listener(|root, _, window, cx| {
                let hint = root.pages.screen.arrange.hint.take();
                set(root, false, window, cx);
                match hint {
                    Some(Hint::Lookup) => root.lookup_key(window, cx),
                    Some(Hint::Trackers(notice)) => super::super::trackers::show(root, notice),
                    _ => {}
                }
            }))
    });
    let words = kit::text::one_line(Type::Small, colors().muted, words);
    let line = kit::h_flex().gap(S).min_h(Density::Read.control());
    let bar = kit::v_flex()
        .flex_none()
        .min_h(root.pages.screen.play_height.get())
        .pb(S)
        .child(line.child(words).children(action))
        .child(kit::rule());
    Some(bar.into_any_element())
}

pub(super) fn set(
    root: &mut SplatRoot,
    on: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let state = &mut root.pages.screen;
    if state.arranging == on || (on && root.app.screen.screen().is_err()) {
        return;
    }
    state.form = None;
    state.arranging = on;
    root.app.screen.arrange(on);
    super::tiles_hidden(root);
    root.place_lookup(window, cx);
    match on {
        true => begin(root, window, cx),
        false => done(root, window, cx),
    }
    cx.notify();
}

fn begin(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    root.pages.screen.arrange.over = None;
    hold(root, window, cx);
}

/// The arrows move the tile with the keyboard, so one always has it: the tile that had it before,
/// or the first one in view. A grid with no tile gives it to `Done`.
fn hold(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let Some(shown) = super::shown(root) else {
        return;
    };
    let active = root.pages.screen.grid(&shown.grid.id).active.clone();
    let now = viewport::Scene::of(root, &shown.grid, window, cx).now;
    let tiles = shown.grid.reading_order();
    let mut titled = tiles.iter().filter(|tile| now.titled(&tile.id));
    let had = titled
        .clone()
        .find(|tile| Some(&tile.id) == active.as_ref());
    let tile = had
        .or_else(|| titled.next())
        .or_else(|| tiles.iter().find(|tile| now.stays_for(&tile.id, false)))
        .or(tiles.first());
    match tile {
        Some(tile) => tabs::focus(root, &shown.key(&tile.id), window, cx),
        None => window.focus(&button_focus(root, cx), cx),
    }
}

/// Undo and Redo go to the grid and the tile that they changed. The keyboard stays on a tile.
pub(super) fn turned(
    root: &mut SplatRoot,
    turned: &screen::Turned,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    root.pages.screen.arrange.hint = None;
    let there = root.app.screen.displayed().ok();
    let there = there.is_some_and(|screen| screen.grid(&turned.grid).is_some());
    if let Some(campaign) = root.app.campaigns.active_id().filter(|_| there) {
        super::show_grid(root, campaign, &turned.grid);
    }
    let Some(shown) = super::shown(root).filter(|shown| shown.grid.id == turned.grid) else {
        return hold(root, window, cx);
    };
    let active = root.pages.screen.grid(&turned.grid).active.clone();
    let tiles = turned.tiles.iter();
    let mut tiles = tiles.filter(|tile| shown.grid.tile(tile).is_some());
    let had = tiles.clone().find(|tile| Some(*tile) == active.as_ref());
    match had.or_else(|| tiles.next()) {
        Some(tile) => focus(root, &shown.key(tile), window, cx),
        None => hold(root, window, cx),
    }
}

/// `Put the layout back`: every grid is as it was when Arrange began.
fn put_back(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    root.pages.screen.arrange.hint = None;
    let done = root.app.screen.put_layout_back();
    if super::taken(root, done).is_some() {
        hold(root, window, cx);
    }
    cx.notify();
}

/// Give back the view from before Arrange, and the keyboard to the tile that had it last.
fn done(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    if let Some(act) = root.app.screen.acts.newest_first().next() {
        kit::results::end(act.id, window, cx);
    }
    let shown = super::shown(root);
    let mut worked = None;
    for (id, grid) in &mut root.pages.screen.loaded().grids {
        let last = grid.end_arrange();
        if shown.as_ref().is_some_and(|shown| shown.grid.id == *id) {
            worked = last;
        }
    }
    let tile = shown.and_then(|shown| {
        let grid = &shown.grid;
        let before = root.pages.screen.grid(&grid.id).active.take();
        let now = viewport::Scene::of(root, grid, window, cx).now;
        let (worked, added) = worked.unzip();
        let shows = |tile: &&&Tile| {
            let added = added == Some(true) && Some(&tile.id) == worked.as_ref();
            now.stays_for(&tile.id, added)
        };
        let tiles = grid.reading_order();
        let of = |id: Option<&String>| tiles.iter().find(|tile| Some(&tile.id) == id);
        let titled = |tile: &&&Tile| now.titled(&tile.id);
        let tile = of(worked.as_ref())
            .or_else(|| of(before.as_ref()).filter(titled))
            .or_else(|| tiles.iter().find(titled))
            .or_else(|| of(before.as_ref()).filter(shows))
            .or_else(|| tiles.iter().find(shows))
            .or(tiles.first())?;
        Some((shown.key(&tile.id), shows(&tile)))
    });
    match tile {
        Some((key, true)) => {
            tabs::focus(root, &key, window, cx);
            kit::focus::restored(&root.pages.screen.tile(&key, cx).focus, window, cx);
        }
        Some((key, false)) => focus(root, &key, window, cx),
        None => window.focus(&button_focus(root, cx), cx),
    }
}

pub(super) fn button_focus(root: &mut SplatRoot, cx: &gpui::App) -> gpui::FocusHandle {
    let button = &mut root.pages.screen.arrange.button;
    button.get_or_insert_with(|| cx.focus_handle()).clone()
}

pub(super) fn arrange_button(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let temporary = root.app.screen.temporary();
    kit::Button::quiet("screen-arrange", "Arrange")
        .track(&button_focus(root, cx))
        .blocked(temporary.then_some(super::ARRANGE_WAITS))
        .density(Density::Read)
        .on_click(cx.listener(|root, _, window, cx| set(root, true, window, cx)))
        .into_any_element()
}

pub(super) fn band(
    root: &mut SplatRoot,
    shown: &ShownGrid,
    grid_width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, AnyElement, bool) {
    let ids: Vec<_> = shown.grids.iter().map(|(id, _)| id.clone()).collect();
    let campaign = shown.campaign;
    let grid = &shown.grid.id;
    let tabs = kit::Segmented::keyed("screen-grid-tabs", shown.grids.iter().cloned(), shown.at)
        .small()
        .menus(grids::when_opened(shown, cx))
        .on_rename(cx.listener({
            let ids = ids.clone();
            move |root, at: &usize, window, cx| {
                grids::rename(root, &ids[*at], window, cx);
                cx.notify();
            }
        }))
        .on_select(kit::on_edit(cx, move |root, at: &usize| {
            super::show_grid(root, campaign, &ids[*at]);
        }));
    let beside = grid.clone();
    let add_grid = kit::Button::quiet("screen-add-grid", "Add grid")
        .icon(icons::ADD)
        .density(Density::Read)
        .on_click(on_grid(cx, grid, true, move |root, window, cx| {
            settings::open(root, Field::NewGrid(beside.clone()), false, window, cx);
        }));
    let about = format!("grid “{}”", shown.label());
    let more = kit::MenuButton::more("screen-grid-more", "screen-grid-more-button", &about);
    let commands = grids::commands(root, shown, shown.at, cx).into_iter();
    let more = commands.fold(more, kit::MenuButton::item);
    let trigger = kit::Button::secondary("screen-add-tile-button", "Add tile")
        .icon(icons::ADD)
        .density(Density::Read);
    let add_width = trigger.width(window);
    let add_tile = kit::MenuButton::new("screen-add-tile", trigger).match_width();
    let add_tile = new_tile_menu(add_tile, None, &shown.grid, cx);
    let heights = kit::Button::quiet("screen-row-height-button", "Row height")
        .icon_after(icons::DOWN)
        .hint("Row height for all campaigns on this computer")
        .density(Density::Read);
    let heights_width = heights.width(window);
    let chosen = root.app.screen_kept.row_height;
    let mut row_height = kit::MenuButton::new("screen-row-height", heights);
    for (words, about, height) in ROW_HEIGHTS {
        let set = kit::clicked(cx, move |root| root.app.screen_kept.row_height = height);
        let item = kit::MenuItem::new(words).detail(about);
        row_height = row_height.item(item.checked(chosen == height).on_click(set));
    }
    let mut done = kit::Button::primary("screen-arrange-done", "Done")
        .track(&button_focus(root, cx))
        .density(Density::Read);
    if grid_width >= px(screen::MIN_GRID_WIDTH) {
        done = done.key("Enter");
    }
    let done = done.on_click(cx.listener(|root, _, window, cx| set(root, false, window, cx)));
    let back = kit::Button::quiet("screen-arrange-back", "Put the layout back")
        .hint("Every grid as it was when you chose Arrange")
        .density(Density::Read)
        .blocked(root.app.screen.layout_waits())
        .on_click(cx.listener(|root, _, window, cx| put_back(root, window, cx)));
    let fixed = add_grid.width(window)
        + add_width
        + heights_width
        + back.width(window)
        + done.width(window)
        + kit::IconButton::SIZE
        + S * 6.0;
    let split = grid_width < fixed + theme::MIN_TARGET * 4.0;
    let name_room = if split {
        grid_width - add_grid.width(window) - kit::IconButton::SIZE - S * 2.0
    } else {
        grid_width - fixed
    };
    let names = if tabs.width(window) <= name_room {
        tabs.into_any_element()
    } else {
        tabs.in_menu(window, cx);
        super::band::grid_name(shown, window, cx)
    };
    let row = || kit::h_flex().h(Density::Read.row()).gap(S);
    let names = div().min_w_0().child(names);
    let left = row()
        .w_full()
        .min_w_0()
        .child(names)
        .child(add_grid)
        .child(more);
    let right = row().flex_none().child(add_tile).child(row_height);
    let right = right.child(back).child(done);
    (left.into_any_element(), right.into_any_element(), split)
}

/// Each with what it does and its height. Without a height the rows fit the window.
const ROW_HEIGHTS: [(&str, &str, Option<u16>); 3] = [
    ("Automatic", "The tiles fit the window.", None),
    ("Compact", "More tiles. The grid can scroll.", Some(60)),
    (
        "Large",
        "More words in each tile. The grid can scroll.",
        Some(112),
    ),
];

/// The kinds of tile. `at` is the free cell that the DM pressed.
fn new_tile_menu(
    menu: kit::MenuButton,
    at: Option<FreeCell>,
    grid: &Grid,
    cx: &mut Context<SplatRoot>,
) -> kit::MenuButton {
    let on = grid.id.clone();
    let empty = on_grid(cx, &grid.id, true, move |root, window, cx| {
        add(root, &on, None, at, window, cx);
    });
    let room = at.map(|at| placement::place_here(grid, at, None));
    let empty = kit::MenuItem::new(Tile::EMPTY_TITLE)
        .detail(Tile::EMPTY_ABOUT)
        .blocked(room.and_then(Result::err))
        .on_click(empty);
    let new = tabs::Destination::NewTile(grid.id.clone(), at);
    tabs::catalog(menu, new, None, grid, cx).item(empty)
}

pub(super) fn add(
    root: &mut SplatRoot,
    grid: &str,
    kind: Option<Kind>,
    at: Option<FreeCell>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let asks = match kind.as_ref().and_then(SettingsKind::of) {
        Some(SettingsKind::Section) => Some((Field::NewSection(grid.to_owned()), true)),
        Some(SettingsKind::QuickActions) => Some((Field::NewQuick(grid.to_owned()), false)),
        None => None,
    };
    match asks {
        Some((field, pick)) => {
            settings::open(root, field, pick, window, cx);
            if let Some(form) = &mut root.pages.screen.form {
                form.at = at;
            }
        }
        None => match placement::add(root, grid, kind, at, window, cx) {
            Ok(key) => focus(root, &key, window, cx),
            Err(why) => root.app.screen.acts.refuse(why),
        },
    }
    cx.notify();
}

pub(super) fn focus(root: &mut SplatRoot, key: &TileKey, window: &mut Window, cx: &mut gpui::App) {
    tabs::focus(root, key, window, cx);
    root.pages.screen.arrange.hint = None;
    root.pages.screen.grid(&key.grid).reveal = Some(key.tile.clone());
}

pub(super) fn minimum_size(subject: &str, least: Span) -> String {
    let columns = crate::design::count(usize::from(least.cols), "column", "columns");
    let rows = crate::design::count(least.rows as usize, "row", "rows");
    format!("{subject} needs at least {columns} and {rows}.")
}

fn place(
    root: &mut SplatRoot,
    key: &TileKey,
    to: Option<Place>,
    by: By,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let Some(shown) = super::shown(root) else {
        return;
    };
    let Some(tile) = shown.grid.tile(&key.tile) else {
        return;
    };
    let titles = super::destinations(root, &shown.grid);
    let to = match to {
        None => Err("The tile would cross the edge of the grid.".to_owned()),
        Some(to) if !tile.fits(to) => Err(minimum_size("This tile", tile.least())),
        Some(to) => match in_the_way(&shown.grid, &key.tile, to).collect::<Vec<_>>() {
            others if others.is_empty() => Ok(to),
            others => {
                let others = others.into_iter().map(|other| &other.id);
                Err(format!("Taken by {}.", named(&titles, others)))
            }
        },
    };
    match to {
        Err(why) => root.pages.screen.arrange.hint = Some(Hint::Layout(why)),
        Ok(to) => {
            let result = root.app.screen.place_tile(key, to, by);
            if super::taken(root, result).is_some() {
                focus(root, key, window, cx);
            }
        }
    }
    cx.notify();
}

/// Move the line between tiles, and with it the size of each.
fn slide(root: &mut SplatRoot, shown: &ShownGrid, places: Vec<(String, Place)>, by: By) {
    let titles = super::destinations(root, &shown.grid);
    let words = named(&titles, places.iter().map(|(id, _)| id));
    let screen = &mut root.app.screen;
    let done = screen.resize_tiles(&shown.grid.id, places, words, by);
    super::taken(root, done);
}

fn swap(root: &mut SplatRoot, shown: &ShownGrid, a: &str, b: &str) {
    let titles = super::destinations(root, &shown.grid);
    let words = format!("“{}” and “{}”", titles[a], titles[b]);
    let screen = &mut root.app.screen;
    let result = screen.swap_tiles(&shown.key(a), &shown.key(b), words);
    if super::taken(root, result).is_some() {
        root.pages.screen.grid(&shown.grid.id).reveal = Some(a.to_owned());
    }
}

pub(super) fn remove(
    root: &mut SplatRoot,
    key: &TileKey,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    take_off(root, key, |screen| screen.remove_tile(key), window, cx);
}

/// `Move to grid`. The page stays, and `Show` in the result goes to the tile.
fn send(
    root: &mut SplatRoot,
    key: &TileKey,
    to: &str,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let tab = super::current_tab(root, key).map(|tab| tab.tab);
    let sent = take_off(root, key, |screen| screen.send_tile(key, to), window, cx);
    let Some((sent, campaign)) = sent.zip(root.app.campaigns.active_id()) else {
        return;
    };
    root.app.screen_kept.select_tab(campaign, &sent, tab);
    // No tab has an empty name, so `Show` of an empty tile brings the tile alone.
    let to = super::current_tab(root, &sent).unwrap_or_else(|| sent.with(""));
    let acts = &mut root.app.screen.acts;
    acts.offer(super::SHOW, move |screen| screen.show = Some(to.clone()));
}

/// `act` takes the tile off its grid. The keyboard goes to the tile that has its place in the order.
fn take_off<T>(
    root: &mut SplatRoot,
    key: &TileKey,
    act: impl FnOnce(&mut screen::DmScreen) -> Result<T, String>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<T> {
    let shown = super::shown(root)?;
    let mut tiles: Vec<_> = shown.tiles().into_iter().map(|(key, _)| key).collect();
    let at = tiles.iter().position(|tile| tile == key).unwrap_or(0);
    let result = act(&mut root.app.screen);
    let done = super::taken(root, result);
    if done.is_some() {
        tiles.retain(|tile| tile != key);
        match tiles.get(at).or(tiles.last()) {
            Some(next) => focus(root, next, window, cx),
            None => window.focus(&button_focus(root, cx), cx),
        }
    }
    cx.notify();
    done
}

pub(super) fn board(
    root: &mut SplatRoot,
    shown: &ShownGrid,
    titles: &Titles,
    gauge: Gauge,
    scroll: &gpui::ScrollHandle,
    tiles: Vec<AnyElement>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let room = f32::from(scroll.bounds().size.height);
    let pitch = gauge.row + GAP;
    let rows = ((room + GAP) / pitch).floor().max(0.0) as u32;
    let rows = rows.max(shown.grid.end_row() + 2);
    let height = (rows as f32 * pitch - GAP).max(room - f32::from(XS * 2.0));
    let state = &mut root.pages.screen.arrange;
    state.scroll = scroll.clone();
    let (drawn, handle) = (state.drawn.clone(), scroll.clone());
    let measure = kit::on_prepaint(move |bounds, _, _| drawn.set((bounds.origin, handle.offset())));
    div()
        .relative()
        .w_full()
        .h(px(height.max(gauge.row)))
        .child(measure)
        .child(free_cells(
            gauge,
            shown.grid.tiles.iter().map(|tile| tile.place).collect(),
        ))
        .children(add_here(root, shown, gauge, cx))
        .children(edges(root, shown, titles, gauge, cx))
        .children(tiles)
        .children(outline(root, shown, titles, gauge))
        .child(follow_pointer(root, cx))
        .into_any_element()
}

fn free_cells(gauge: Gauge, places: Vec<Place>) -> impl IntoElement {
    let color = colors().faint;
    let dot = f32::from(theme::HAIRLINE_WIDTH) * 2.0;
    kit::on_paint(move |bounds, window, _| {
        let (across, down) = (gauge.column + GAP, gauge.row + GAP);
        let clip = window.content_mask().bounds;
        let height = f32::from(bounds.size.height);
        let top = f32::from(clip.top() - bounds.top()).max(0.0);
        let bottom = f32::from(clip.bottom() - bounds.top()).min(height);
        let taken = |col: u16, row: u32| {
            let cell = Place {
                col,
                row,
                span: Span { cols: 1, rows: 1 },
            };
            col >= screen::COLUMNS || places.iter().any(|place| place.overlaps(cell))
        };
        for row in (top / down) as u32..(bottom / down).ceil() as u32 {
            let y = (row + 1) as f32 * down - GAP / 2.0;
            for col in 0..screen::COLUMNS {
                let around = [
                    (col, row),
                    (col + 1, row),
                    (col, row + 1),
                    (col + 1, row + 1),
                ];
                if y >= height || around.into_iter().all(|(col, row)| taken(col, row)) {
                    continue;
                }
                let x = (f32::from(col + 1) * across - GAP / 2.0)
                    .min(f32::from(bounds.size.width) - dot / 2.0);
                let at = gpui::point(px(x - dot / 2.0), px(y - dot / 2.0));
                let square = gpui::Bounds::new(bounds.origin + at, gpui::size(px(dot), px(dot)));
                window.paint_quad(gpui::fill(square, color));
            }
        }
    })
}

fn framed(rect: Rect) -> gpui::Div {
    let out = f32::from(XS);
    let rect = Rect {
        x: rect.x - out,
        y: rect.y - out,
        width: rect.width + out * 2.0,
        height: rect.height + out * 2.0,
    };
    super::boxed(rect).rounded(theme::RADIUS_CONTROL)
}

/// `Add tile` under the pointer in free room, and at the top of an empty grid.
fn add_here(
    root: &mut SplatRoot,
    shown: &ShownGrid,
    gauge: Gauge,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let state = &root.pages.screen.arrange;
    let free = |cell: &FreeCell| {
        let (col, row) = *cell;
        let place = Place::new(col, row, Span { cols: 1, rows: 1 });
        place.is_some_and(|place| shown.grid.is_free(place, None))
    };
    let first = shown.grid.tiles.is_empty().then_some((0, 0));
    let cell = state.over.filter(free).or(first);
    let cell = cell.filter(|_| state.drag.is_none())?;
    let least = Span { cols: 2, rows: 1 };
    let spec = screen::Spec {
        least,
        ..screen::ENTRY
    };
    let place = shown.grid.place_at(cell, spec)?;
    let trigger = kit::Button::quiet("screen-add-here-button", "Add tile here")
        .icon(icons::ADD)
        .density(Density::Read);
    let menu = kit::MenuButton::new("screen-add-here", trigger);
    let menu = new_tile_menu(menu, Some(cell), &shown.grid, cx);
    let here = framed(gauge.rect(place))
        .border(theme::HAIRLINE_WIDTH)
        .border_color(colors().rule);
    // The button is in the cell under the pointer, so it does not go away from it.
    let col = cell.0.min(place.col + place.span.cols - least.cols);
    let under = Place::new(col, cell.1, least)?;
    let button = super::boxed(gauge.rect(under)).flex().items_center();
    let button = button.child(menu);
    Some(div().child(here).child(button).into_any_element())
}

/// The lines between tiles. Each is under the tiles, so their own controls come first.
fn edges(
    root: &SplatRoot,
    shown: &ShownGrid,
    titles: &Titles,
    gauge: Gauge,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let seams = shown.grid.seams().into_iter().enumerate();
    let edge = |(at, seam): (usize, Seam)| {
        let along = |cells: f32| cells * (if seam.across { gauge.column } else { gauge.row } + GAP);
        let line = |cells: f32| cells * (if seam.across { gauge.row } else { gauge.column } + GAP);
        let thick = f32::from(theme::MIN_TARGET);
        let start = line(seam.at as f32) - GAP / 2. - thick / 2.;
        let from = along(seam.along.start as f32);
        let length = along(seam.along.end as f32) - GAP - from;
        let (x, y, width, height) = match seam.across {
            true => (from, start, length, thick),
            false => (start, from, thick, length),
        };
        let cursor = match seam.across {
            true => gpui::CursorStyle::ResizeUpDown,
            false => gpui::CursorStyle::ResizeLeftRight,
        };
        let name = format!("edge of {}", named(titles, seam.tiles()));
        let id = format!("screen-edge-{at}");
        let mark = div().rounded(theme::RADIUS_CONTROL);
        let mark = match seam.across {
            true => mark.w_full().h(theme::FOCUS_WIDTH),
            false => mark.h_full().w(theme::FOCUS_WIDTH),
        };
        let accent = colors().accent;
        let mark = mark.group_hover(id.clone(), |mark| mark.bg(accent));
        let grid = shown.grid.clone();
        let press = cx.listener(move |root, _: &gpui::MouseDownEvent, _, cx| {
            if acts_on(root, &grid.id, true) {
                let state = &mut root.pages.screen.arrange;
                state.hint = None;
                state.drag = Some(Drag::Edge(EdgeDrag {
                    grid: grid.clone(),
                    seam: seam.clone(),
                    to: Vec::new(),
                }));
                cx.notify();
            }
            cx.stop_propagation();
        });
        let edge = super::boxed(Rect {
            x,
            y,
            width,
            height,
        })
        .id(SharedString::from(id.clone()))
        .group(id)
        .flex()
        .items_center()
        .justify_center()
        .cursor(cursor)
        .child(mark)
        .on_mouse_down(MouseButton::Left, press);
        kit::target(edge, name).into_any_element()
    };
    match root.pages.screen.arrange.drag {
        None => seams.map(edge).collect(),
        Some(_) => Vec::new(),
    }
}

fn outline(root: &SplatRoot, shown: &ShownGrid, titles: &Titles, gauge: Gauge) -> Vec<AnyElement> {
    let c = colors();
    let drag = match &root.pages.screen.arrange.drag {
        None => return Vec::new(),
        Some(Drag::Edge(drag)) => {
            let tiles = drag.to.iter();
            let tiles = tiles.map(|(id, place)| (titles.get(id), gauge.rect(*place)));
            let outlines =
                tiles.map(|(title, rect)| outlined(rect, title, None, c.accent, "drag outline"));
            return outlines.collect();
        }
        Some(Drag::Tile(drag)) => drag,
    };
    let others: Vec<_> = in_the_way(&shown.grid, &drag.key.tile, drag.to).collect();
    let (words, name, color) = match (&others[..], drag.swaps(&shown.grid)) {
        ([], _) if !drag.stops.is_empty() => {
            let words = format!("Stops at {}", named(titles, &drag.stops));
            (Some(words), "drag outline stopped", c.accent)
        }
        ([], _) => (None, "drag outline", c.accent),
        (_, Some(one)) => {
            let words = format!("Swap with “{}”", titles[&one.id]);
            (Some(words), "drag outline swap", c.accent)
        }
        (others, None) => {
            let others = named(titles, others.iter().map(|other| &other.id));
            let words = format!("Taken by {others}");
            (Some(words), "drag outline taken", c.result.warning)
        }
    };
    let title = titles.get(&drag.key.tile);
    vec![outlined(gauge.rect(drag.to), title, words, color, name)]
}

fn outlined(
    mut rect: Rect,
    title: Option<&String>,
    words: Option<String>,
    color: gpui::Hsla,
    name: &'static str,
) -> AnyElement {
    let c = colors();
    rect.height = super::tile::height(rect.height, true);
    let title = title.map(|title| super::tile::title_words(title, c.text));
    let title = kit::h_flex()
        .h(Density::Read.row())
        .flex_none()
        .children(title);
    let outline = framed(rect)
        .bg(c.page)
        .border(theme::FOCUS_WIDTH)
        .border_color(color)
        .p(XS - theme::FOCUS_WIDTH)
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(title)
        .children(words.map(|words| kit::text(Type::Small, color, words)));
    kit::target(outline, name).into_any_element()
}

pub(super) fn drop_stale_drag(root: &mut SplatRoot) {
    let screen = &root.app.screen;
    let drag = &mut root.pages.screen.arrange.drag;
    drag.take_if(|drag| {
        let was = drag.grid();
        let now = screen.displayed().ok();
        now.and_then(|screen| screen.grid(&was.id)) != Some(was)
    });
}

fn drag_to(root: &mut SplatRoot, at: Point<Pixels>, cx: &mut Context<SplatRoot>) {
    drop_stale_drag(root);
    let state = &mut root.pages.screen.arrange;
    let line = state.line(at);
    let Some((col, row)) = state.cell(at) else {
        return;
    };
    let drag = match &mut state.drag {
        None => return,
        Some(Drag::Edge(drag)) => {
            if let Some((down, across)) = line {
                let to = if drag.seam.across { across } else { down };
                drag.to = drag.grid.slide(&drag.seam, to);
                cx.notify();
            }
            return;
        }
        Some(Drag::Tile(drag)) => drag,
    };
    let screen = root.app.screen.displayed().ok();
    let grid = screen.and_then(|screen| screen.grid(&drag.key.grid));
    let Some((grid, tile)) = grid.and_then(|grid| Some((grid, grid.tile(&drag.key.tile)?))) else {
        return;
    };
    let from = drag.from;
    drag.to = if drag.resize {
        let (left, top) = (i64::from(from.col), i64::from(from.row));
        let (cols, rows) = (col - left + 1, row - top + 1);
        let to = grid.reach(tile, cols, rows);
        let cols = cols.min(i64::from(screen::COLUMNS) - left);
        let asked = Place::inside(left, top, cols, rows, tile.least());
        let stops = in_the_way(grid, &tile.id, asked).map(|other| other.id.clone());
        drag.stops = stops.collect();
        to
    } else {
        let (span, col, row) = (from.span, col - drag.grabbed.0, row - drag.grabbed.1);
        Place::inside(col, row, span.cols.into(), span.rows.into(), tile.least())
    };
    cx.notify();
}

fn release(
    root: &mut SplatRoot,
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    // A panel can open after the last frame: its cells are not where the pointer is.
    let column = screen::column_width(super::room_width(root, window, cx).into(), GAP);
    let gauge = root.pages.screen.arrange.gauge;
    if gauge.is_some_and(|gauge| gauge.column == column) {
        drag_to(root, at, cx);
    } else {
        root.pages.screen.arrange.drag = None;
    }
    let Some(drag) = root.pages.screen.arrange.drag.take() else {
        return;
    };
    let Some(shown) = super::shown(root) else {
        return;
    };
    let drag = match drag {
        Drag::Edge(drag) if drag.to.is_empty() => return,
        Drag::Edge(drag) => return slide(root, &shown, drag.to, By::Pointer),
        Drag::Tile(drag) => drag,
    };
    if drag.to == drag.from {
        if !drag.stops.is_empty() {
            let titles = super::destinations(root, &shown.grid);
            let stops = named(&titles, &drag.stops);
            let words = format!("The tile stops at {stops}. Drag the edge between them.");
            root.pages.screen.arrange.hint = Some(Hint::Layout(words));
        }
        return;
    }
    match drag.swaps(&shown.grid) {
        Some(other) => swap(root, &shown, &drag.key.tile, &other.id),
        None => place(root, &drag.key, Some(drag.to), By::Pointer, window, cx),
    }
}

fn follow_pointer(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    let entity = cx.entity().downgrade();
    let dragging = root.pages.screen.arrange.drag.is_some();
    let paint = move |_, (), window: &mut Window, _: &mut gpui::App| {
        let (moved, released) = (entity.clone(), entity.clone());
        if dragging {
            window.on_next_frame(move |window, cx| {
                let _ = entity.update(cx, |root, cx| pan_at_edge(root, window, cx));
            });
        }
        window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, window, cx| {
            if phase == gpui::DispatchPhase::Bubble {
                let _ = moved.update(cx, |root, cx| match dragging {
                    true => drag_to(root, event.position, cx),
                    false => hover(root, event.position, window, cx),
                });
            }
        });
        window.on_mouse_event(move |event: &gpui::MouseUpEvent, phase, window, cx| {
            if phase == gpui::DispatchPhase::Bubble && event.button == MouseButton::Left {
                let _ = released.update(cx, |root, cx| {
                    release(root, event.position, window, cx);
                    cx.notify();
                });
            }
        });
    };
    gpui::canvas(|_, _, _| (), paint).absolute().size_0()
}

/// Follow the free cell under the pointer. An open menu keeps the cell that it is for.
fn hover(root: &mut SplatRoot, at: Point<Pixels>, window: &Window, cx: &mut Context<SplatRoot>) {
    if kit::menu::any_open(window, cx) {
        return;
    }
    let state = &mut root.pages.screen.arrange;
    let inside = state.scroll.bounds().contains(&at);
    let cell = state.cell(at).filter(|_| inside);
    let cell = cell.and_then(|(col, row)| Some((col.try_into().ok()?, row.try_into().ok()?)));
    let cell = cell.filter(|(col, row)| {
        let shown = root.app.screen.displayed().ok();
        let place = Place::new(*col, *row, Span { cols: 1, rows: 1 });
        shown.is_some() && place.is_some()
    });
    if state.over != cell {
        state.over = cell;
        cx.notify();
    }
}

fn pan_at_edge(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let state = &root.pages.screen.arrange;
    if state.drag.is_none() {
        return;
    }
    let scroll = state.scroll.clone();
    let (bounds, pointer) = (scroll.bounds(), window.mouse_position());
    let by = |at: Pixels, start: Pixels, end: Pixels| {
        if at >= start && at < start + theme::MIN_TARGET {
            XS
        } else if at <= end && at > end - theme::MIN_TARGET {
            -XS
        } else {
            px(0.)
        }
    };
    let by = gpui::point(
        by(pointer.x, bounds.left(), bounds.right()),
        by(pointer.y, bounds.top(), bounds.bottom()),
    );
    let before = scroll.offset();
    kit::scroll::pan_by(&scroll, by, window);
    if scroll.offset() != before {
        drag_to(root, pointer, cx);
    }
}

fn grab(
    key: &TileKey,
    resize: bool,
    cx: &mut Context<SplatRoot>,
) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut gpui::App) + 'static {
    let key = key.clone();
    cx.listener(move |root, event: &gpui::MouseDownEvent, window, cx| {
        if acts_on(root, &key.grid, true)
            && let Ok(screen) = root.app.screen.displayed()
            && let Some(grid) = screen.grid(&key.grid).cloned()
            && let Some(from) = grid.tile(&key.tile).map(|tile| tile.place)
            && let Some((col, row)) = root.pages.screen.arrange.cell(event.position)
        {
            tabs::focus(root, &key, window, cx);
            root.pages.screen.arrange.hint = None;
            root.pages.screen.arrange.drag = Some(Drag::Tile(TileDrag {
                grid,
                key: key.clone(),
                from,
                to: from,
                resize,
                grabbed: (col - i64::from(from.col), row - i64::from(from.row)),
                stops: Vec::new(),
            }));
            cx.notify();
        }
        cx.stop_propagation();
    })
}

fn on_settings(
    tab: &TabKey,
    kind: SettingsKind,
    cx: &Context<SplatRoot>,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    let field = Field::tab(tab, kind);
    on_grid(cx, &tab.tile.grid, true, move |root, window, cx| {
        settings::open(root, field.clone(), false, window, cx);
    })
}

fn element(what: &str, key: &TileKey) -> SharedString {
    format!("screen-{what}-{}-{}", key.grid, key.tile).into()
}

pub(super) fn movable(
    key: &TileKey,
    title: &str,
    content: AnyElement,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let body = div()
        .id(element("move", key))
        .absolute()
        .inset_0()
        .occlude()
        .cursor_grab()
        .on_mouse_down(MouseButton::Left, grab(key, false, cx));
    let tile = div().relative().size_full().overflow_hidden();
    let body = kit::target(body, format!("move {title}"));
    tile.child(content).child(body).into_any_element()
}

pub(super) fn tile_layer(
    key: &TileKey,
    title: &str,
    (width, height): (Pixels, Pixels),
    cx: &mut Context<SplatRoot>,
) -> [AnyElement; 2] {
    let c = colors();
    let frame = framed(Rect {
        x: 0.0,
        y: 0.0,
        width: f32::from(width),
        height: f32::from(height),
    });
    let frame = frame.border(theme::HAIRLINE_WIDTH).border_color(c.rule);
    let grip = element("grip", key);
    let mark = kit::icon(icons::DRAG, Type::Small, c.muted);
    let handle = div()
        .id(element("resize", key))
        .absolute()
        .right_0()
        .bottom_0()
        .size(theme::MIN_TARGET)
        // The words of the tile go under it.
        .bg(c.page)
        .flex()
        .items_end()
        .justify_end()
        .cursor(gpui::CursorStyle::ResizeUpLeftDownRight)
        .occlude()
        .group(grip.clone())
        .child(mark.group_hover(grip, |grip| grip.text_color(c.text)))
        .on_mouse_down(MouseButton::Left, grab(key, true, cx));
    let handle = kit::target(handle, format!("resize {title}"));
    [frame.into_any_element(), handle.into_any_element()]
}

pub(super) fn tile_actions(
    root: &SplatRoot,
    shown: &Rc<ShownGrid>,
    titles: &Rc<Titles>,
    (key, tile): (&TileKey, &Tile),
    active: Option<&(TabKey, Kind)>,
    compact: bool,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let grid = &shown.grid;
    let title = &titles[&key.tile];
    let mut actions = Vec::new();
    let small = tabs::too_small(tile, tile.least());
    if small.is_none() {
        actions.push(tabs::add_menu(key, tile, grid, true, cx));
    }
    let settings =
        active.and_then(|(tab, kind)| Some((tab, SettingsKind::of(kind)?, kind.title())));
    {
        let id = element("swap", key);
        let button = format!("Tile actions for “{title}”");
        let button = kit::IconButton::overflow(element("swap-button", key), button);
        let mut menu = kit::MenuButton::icon(id, button).items_when_open({
            let (shown, titles) = (shown.clone(), titles.clone());
            let (source, entity) = (key.tile.clone(), cx.entity().downgrade());
            move || swaps(&shown, &titles, &source, &entity)
        });
        if let Some(reason) = small {
            menu = menu.item(kit::MenuItem::new("Add tab").blocked(Some(reason)));
        }
        for (words, side) in placement::SPLITS {
            let (source, split) = (key.clone(), placement::split(tile, side));
            let why = split.is_none().then_some("The tile is too small for two.");
            let act = on_grid(cx, &key.grid, true, move |root, window, cx| {
                let split = root.app.screen.tile(&source);
                if let Some(new) = split.and_then(|tile| placement::split(tile, side)) {
                    let done = tabs::put(root, &source.grid, new, window, cx);
                    if let Some(new) = super::taken(root, done) {
                        focus(root, &new, window, cx);
                    }
                }
            });
            menu = menu.item(kit::MenuItem::new(words).blocked(why).on_click(act));
        }
        if let Some((tab, _)) = active.filter(|_| tile.tabs.len() > 1) {
            menu = tabs::move_items(menu, tab, tile, true, cx);
            menu = menu.item(tabs::remove_item(tab, true, cx));
        }
        if let Some((tab, kind, _)) = settings.as_ref().filter(|_| compact) {
            let item = kit::MenuItem::new(kind.action());
            menu = menu.item(item.on_click(on_settings(tab, *kind, cx)));
        }
        for (to, name) in shown.grids.iter().filter(|(to, _)| *to != key.grid) {
            let there = tile.has_lookup().then(|| root.app.screen.screen().ok());
            let there = there.flatten().and_then(|screen| screen.grid(to));
            let why = there.is_some_and(|grid| grid.has_lookup());
            let (sent, to) = (key.clone(), to.clone());
            let item = kit::MenuItem::keyed(format!("grid {to}"), format!("Move to grid “{name}”"))
                .blocked(why.then_some("That grid already has Lookup."));
            let act = on_grid(cx, &key.grid, true, move |root, window, cx| {
                send(root, &sent, &to, window, cx);
            });
            menu = menu.item(item.on_click(act));
        }
        actions.push(menu.into_any_element());
    }
    if let Some((tab, kind, title)) = settings.filter(|_| !compact) {
        let name = match kind {
            SettingsKind::Section => format!("{} · {title}", kind.action()),
            SettingsKind::QuickActions => kind.action().to_owned(),
        };
        let button = kit::IconButton::new(element("settings", key), icons::SETTINGS, name);
        let button = button.on_click(on_settings(tab, kind, cx));
        actions.push(button.into_any_element());
    }
    let removed = key.clone();
    let name = format!("Remove tile “{title}”");
    let remove = on_grid(cx, &key.grid, true, move |root, window, cx| {
        remove(root, &removed, window, cx);
    });
    let button = kit::IconButton::new(element("remove", key), icons::REMOVE, name);
    actions.push(button.on_click(remove).into_any_element());
    actions
}

fn swaps(
    shown: &Rc<ShownGrid>,
    titles: &Titles,
    source: &str,
    entity: &gpui::WeakEntity<SplatRoot>,
) -> Vec<kit::MenuItem> {
    let Some(tile) = shown.grid.tile(source) else {
        return Vec::new();
    };
    let others = shown.grid.reading_order().into_iter();
    let item = |other: &Tile| {
        let small = [(tile, other.place), (other, tile.place)];
        let small = small.into_iter().find(|(tile, place)| !tile.fits(*place));
        let why =
            small.map(|(tile, _)| minimum_size(&format!("“{}”", titles[&tile.id]), tile.least()));
        let (entity, shown) = (entity.clone(), shown.clone());
        let (a, b) = (tile.id.clone(), other.id.clone());
        let words = format!("Swap with “{}”", titles[&other.id]);
        kit::MenuItem::keyed(b.clone(), words)
            .blocked(why)
            .on_click(move |_, _, cx| {
                let _ = entity.update(cx, |root, cx| {
                    if acts_on(root, &shown.grid.id, true) {
                        swap(root, &shown, &a, &b);
                        cx.notify();
                    }
                });
            })
    };
    let others = others.filter(|other| other.id != source);
    others.map(item).collect()
}

pub(super) fn key(
    root: &mut SplatRoot,
    held: Option<(&TileKey, &Tile)>,
    key: &str,
    shift: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    match key {
        "enter" if !shift => set(root, false, window, cx),
        "escape" if !shift => {
            if root.pages.screen.arrange.drag.take().is_none() {
                set(root, false, window, cx);
            }
        }
        _ => {
            let Some((key_of, tile)) = held else {
                return false;
            };
            let (across, down) = match key {
                "delete" if !shift => {
                    remove(root, key_of, window, cx);
                    return true;
                }
                "left" => (-1, 0),
                "right" => (1, 0),
                "up" => (0, -1),
                "down" => (0, 1),
                _ => return false,
            };
            let Place { col, row, span } = tile.place;
            let (x, y) = if shift {
                (span.cols, span.rows)
            } else {
                (col, row)
            };
            let to = x.checked_add_signed(across).zip(y.checked_add_signed(down));
            let to = to.and_then(|(x, y)| match shift {
                true => Place::new(col, row, Span { cols: x, rows: y }),
                false => Place::new(x, y, span),
            });
            let grows = shift && (across > 0 || down > 0);
            if let Some(shown) = super::shown(root).filter(|_| grows)
                && to.is_some_and(|to| !shown.grid.is_free(to, Some(&tile.id)))
            {
                // The tile in the way gives the room, when it can.
                let mut seams = shown.grid.seams().into_iter();
                let seam = seams.find(|seam| seam.ends(&tile.id, down > 0));
                let places = seam.map(|seam| shown.grid.slide(&seam, seam.at + 1));
                if let Some(places) = places.filter(|places| !places.is_empty()) {
                    root.pages.screen.arrange.hint = None;
                    slide(root, &shown, places, By::Arrow);
                    cx.notify();
                    return true;
                }
            }
            place(root, key_of, to, By::Arrow, window, cx);
        }
    }
    true
}
