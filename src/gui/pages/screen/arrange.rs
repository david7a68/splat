//! Arrange mode (`docs/design-system.md`, Play and Arrange): what the page draws and takes while
//! `screen::Mode` is Arrange. Every act holds its target and commits it (`DmScreen::hold`,
//! `DmScreen::commit`), so each writes only over what it held and leaves its result with `Undo`
//! in the page's footer.
//!
//! - The band: the grids as tabs, `Add grid` and the shown grid's `⋯` (`Rename`, `Remove grid`)
//!   at the left; `Add tile`, `Row height` and `Done` at the right.
//! - Each tile: its contents without actions (`tile::render`), `Settings` (when its kind
//!   has any) and `Remove` at its title line's end, its body that starts a move, and a 24 px
//!   handle at its bottom right corner that starts a new span.
//! - The grid: a faint dot at each crossing of its gaps beside a free cell, for the rows in use
//!   and two more or the rows that fill the room, painted only for the rows in view; and
//!   while a drag goes on an outline at whole cells with the tile's title: the accent where the
//!   tile can go, the warning colour and `Taken by “Party”` where another tile is. The mode holds
//!   the drag (`screen::Dragging`); a release commits the act it gives.
//! - The keys: with a tile holding the keyboard, the arrows move it a cell, Shift with an arrow
//!   changes its span, Delete removes it; Enter is `Done`; Escape drops a drag, else is `Done`.
use super::{Form, FormOwner, settings};
use crate::design::memo::Revision;
use crate::gui::theme::{self, Density, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{
    self, Cell, Committed, GridId, GridKey, GridRename, Kind, Move, Occupied, OnGrid, OnScreen,
    OnTile, Place, Reason, Rect, ShownGrid, Span, Tile, TileId, TileKey,
};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Pixels, Point, SharedString, Styled, Window, canvas, div, px,
};
use std::cell::Cell as Shared;
use std::rc::Rc;

/// The kinds `Add tile` offers: only the kinds this Splat has built.
pub(super) const ADDABLE: &[fn() -> Kind] = &[
    || Kind::Party,
    || Kind::Encounters,
    || Kind::Run,
    || Kind::QuickActions(crate::screen::QuickActions::default()),
    || Kind::Due,
    || Kind::CurrentScene,
    || Kind::Rolls,
    // On this session's `What happened`, until its settings (which open at once) say otherwise.
    || {
        Kind::Section(screen::Section::this_session(
            crate::sessions::WHAT_HAPPENED,
        ))
    },
    || Kind::Lookup,
];

/// Why `Add tile` blocks a Lookup tile: the grid holds at most one.
pub(super) const ONE_LOOKUP: &str = "This grid has the Lookup tile.";

/// Where the grid lies in the window, with the scroll it was laid out at, and its measures: a
/// pointer's cell is worked out from it. The last frame records the place
/// ([`measure_grid`]); an event takes the measures at its own time ([`geometry_at`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Geometry {
    origin: Point<Pixels>,
    scroll: Point<Pixels>,
    gauge: screen::Gauge,
}

impl Default for Geometry {
    fn default() -> Self {
        Self::new(screen::Gauge {
            viewport: 0.0,
            column: 0.0,
            row_height: 0.0,
            gap: 0.0,
        })
    }
}

impl Geometry {
    pub(super) fn new(gauge: screen::Gauge) -> Self {
        Self {
            origin: Point::default(),
            scroll: Point::default(),
            gauge,
        }
    }

    /// The cell under a window point.
    fn cell(&self, at: Point<Pixels>) -> Cell {
        screen::cell_at(
            f32::from(at.x - self.origin.x),
            f32::from(at.y - self.origin.y),
            self.gauge.column,
            self.gauge.row_height,
            self.gauge.gap,
        )
    }

    fn rect(&self, place: Place) -> Rect {
        let gauge = self.gauge;
        let mut rect = screen::place_rect(place, gauge.column, gauge.row_height, gauge.gap);
        rect.height = super::tile::height(rect.height, true);
        rect
    }
}

/// The grid's geometry at this event: the measures from the function that lays the grid out
/// (`super::gauge`, the room's width and the row height as they are now), at the place the last
/// frame laid the grid, moved by a scroll since. A drag's every event takes its cell and its
/// measures from here, so a cell of an older layout never reaches the mode (`Move::Over`).
fn geometry_at(root: &SplatRoot, window: &Window, cx: &gpui::App) -> Geometry {
    let kept = root.pages.screen.arrange.geometry.get();
    let scrolled = root.pages.screen.arrange.scroll.offset() - kept.scroll;
    Geometry {
        origin: kept.origin + scrolled,
        scroll: kept.scroll + scrolled,
        gauge: super::gauge(root, window, cx),
    }
}

/// The rename dialog while it is open: the grid's hold with the DM's words, and why its last
/// `Rename` was refused, while that is said.
pub(crate) struct RenameOpen {
    pub(super) owner: FormOwner,
    pub(crate) pending: GridRename,
    keep: Option<String>,
    pub(super) field: settings::Field,
    pub(super) refused: Option<Reason>,
}

impl RenameOpen {
    /// The file reads again: a refusal for a file that could not be read ends with that fault.
    pub(super) fn read_again(&mut self) {
        if self.refused == Some(Reason::Unreadable) {
            self.refused = None;
        }
    }
}

/// The last grid measurement and the cells in use. The mode owns the rename dialog.
#[derive(Default)]
pub(crate) struct State {
    pub(crate) geometry: Rc<Shared<Geometry>>,
    pub(super) hint: Option<Hint>,
    occupied: Option<(Revision, GridId, Rc<Occupied>)>,
    /// The rename field takes the keyboard with its words selected, in the frame it opens.
    pub(crate) rename_focus: bool,
    /// Scroll of the last measured grid, for the pointer between frames.
    pub(super) scroll: gpui::ScrollHandle,
}

pub(super) enum Hint {
    Layout(String),
    Lookup,
    Trackers(Option<crate::trackers::ledger::NoticeRef>),
}

pub(crate) fn request_trackers(
    root: &mut SplatRoot,
    notice: Option<crate::trackers::ledger::NoticeRef>,
) -> bool {
    if root.app.page != crate::Page::Screen
        || !root.pages.screen.mode.last().arranging()
        || root.app.lookup.place() != crate::lookup::Place::Arranged
    {
        return false;
    }
    root.pages.screen.arrange.hint = Some(Hint::Trackers(notice));
    true
}

/// Only an explicit press of the offered action leaves Arrange.
pub(super) fn guidance(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let (words, action) = match root.pages.screen.arrange.hint.as_ref() {
        Some(Hint::Layout(words)) => (words.as_str(), None),
        Some(Hint::Lookup) => (
            "Finish arranging to open Lookup.",
            Some("Done and open Lookup"),
        ),
        Some(Hint::Trackers(_)) => (
            "Finish arranging to open Trackers.",
            Some("Done and open Trackers"),
        ),
        None => (
            "Drag a tile or use the arrows. Shift+arrows resize it.",
            None,
        ),
    };
    let line = kit::h_flex()
        .gap(S)
        .min_h(Density::Read.control())
        .child(kit::text::one_line(
            Type::Small,
            colors().muted,
            words.to_owned(),
        ))
        .children(action.map(|name| {
            kit::Button::secondary("screen-finish-open", name)
                .density(Density::Read)
                .on_click(cx.listener(move |root, _, window, cx| {
                    if !super::mode(root, window, cx).arranging() {
                        return;
                    }
                    let pending = root.pages.screen.arrange.hint.take();
                    go(root, Move::Done, window, cx);
                    root.place_lookup(window, cx);
                    match pending {
                        Some(Hint::Lookup) => root.lookup_key(window, cx),
                        Some(Hint::Trackers(notice)) => {
                            crate::gui::pages::trackers::show(root, notice)
                        }
                        _ => {}
                    }
                }))
        }));
    Some(
        kit::v_flex()
            .flex_none()
            .min_h(root.pages.screen.play_height.get())
            .pb(S)
            .child(line)
            .child(kit::rule())
            .into_any_element(),
    )
}

/// The cells the shown grid's tiles take: made again only when the file was read again or
/// another grid shows.
pub(super) fn occupied(root: &mut SplatRoot, shown: &ShownGrid) -> Rc<Occupied> {
    let revision = shown.revision();
    let state = &mut root.pages.screen.arrange;
    match &state.occupied {
        Some((seen, grid, occupied)) if *seen == revision && *grid == shown.grid.id => {
            occupied.clone()
        }
        _ => {
            let occupied = Rc::new(Occupied::of(&shown.grid));
            state.occupied = Some((revision, shown.grid.id.clone(), occupied.clone()));
            occupied
        }
    }
}

/// Whether a control painted for grid `grid` may act at this event: Arrange mode is on and
/// `grid` is the grid shown now (`super::ground`, then `PageMode::at`). A control carries its
/// key from the frame that painted it; when a key showed another grid before the next frame,
/// the act is refused and writes nothing.
pub(super) fn acts_on(
    root: &mut SplatRoot,
    window: &Window,
    cx: &gpui::App,
    grid: &GridId,
) -> bool {
    if root.app.page != crate::Page::Screen {
        return false;
    }
    let ground = super::ground(root, window, cx);
    let shown = ground.grid() == Some(grid);
    let mode = root.pages.screen.mode.at(&ground, &root.app.screen);
    shown && mode.arranging()
}

fn minimum_size(subject: &str, least: Span) -> String {
    let columns = crate::design::count(usize::from(least.cols), "column", "columns");
    let rows = crate::design::count(least.rows as usize, "row", "rows");
    format!("{subject} needs at least {columns} and {rows}.")
}

/// An act on one tile, held and committed in this one event, while Arrange mode is on and its
/// grid is the one shown (`acts_on`).
fn on_tile(
    root: &mut SplatRoot,
    key: &TileKey,
    act: OnTile,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if acts_on(root, window, cx, key.grid())
        && let Some(held) = root.app.screen.hold(key.clone())
        && let Some(screen::View::Grid(shown)) = super::view(root)
    {
        root.pages.screen.arrange.hint = None;
        let place = held.was().place;
        let dest = match act {
            OnTile::Move { col, row } => Place::new(col, row, place.span()),
            OnTile::Resize(span) => Place::new(place.col(), place.row(), span),
            _ => Some(place),
        };
        let titles = super::destinations(root, &shown.grid);
        let reason = match dest {
            None => Some("The tile would cross the edge of the grid.".to_owned()),
            Some(to) if !held.was().fits(to) => {
                Some(minimum_size("This tile", held.was().tabs().least()))
            }
            Some(to) => shown
                .grid
                .tiles()
                .iter()
                .find(|tile| tile.id != *key.tile() && tile.place.overlaps(to))
                .map(|tile| format!("Taken by “{}”.", titles[&tile.id])),
        };
        if let Some(reason) = reason {
            root.pages.screen.arrange.hint = Some(Hint::Layout(reason));
        } else {
            let removing = matches!(act, OnTile::Remove);
            let title = &titles[key.tile()];
            let words = if removing {
                format!("tile “{title}”")
            } else {
                format!("“{title}”")
            };
            if matches!(
                root.app.screen.commit_as(held, act, Some(words)),
                Ok(Committed::Written)
            ) {
                let next = if removing {
                    let tiles = shown.tiles();
                    let at = tiles.iter().position(|(k, _)| k == key).unwrap_or(0);
                    tiles
                        .get(at + 1)
                        .or_else(|| tiles.get(at.saturating_sub(1)).filter(|(k, _)| k != key))
                        .map(|(k, _)| k.clone())
                } else {
                    Some(key.clone())
                };
                if let Some(next) = next {
                    focus(root, &next, window, cx);
                    root.pages.screen.grid(next.grid()).reveal = Some(next.tile().clone());
                } else {
                    window.focus(&root.focus, cx);
                }
            }
        }
    }
    cx.notify();
}

fn swap(root: &mut SplatRoot, shown: &ShownGrid, a: &TileId, b: &TileId) {
    if let Some(held) = root.app.screen.hold(shown.grid_key()) {
        let names = super::destinations(root, &shown.grid);
        let words = format!("“{}” and “{}”", names[a], names[b]);
        if root
            .app
            .screen
            .commit_as(held, OnGrid::Swap(a.clone(), b.clone()), Some(words))
            .is_ok()
        {
            root.pages.screen.grid(&shown.grid.id).reveal = Some(a.clone());
        }
    }
}

/// A move of the mode at this event (`super::mode`); the act a release gives goes to the one
/// commit.
pub(super) fn go(root: &mut SplatRoot, to: Move, window: &Window, cx: &mut Context<SplatRoot>) {
    // `Arrange` needs no session played: it starts on the grid either way.
    let ground = match to {
        Move::Arrange => super::ground_to_arrange(root),
        _ => super::ground(root, window, cx),
    };
    let entering = matches!(to, Move::Arrange);
    if entering && (ground.grid().is_none() || root.app.screen.temporary()) {
        return;
    }
    let exchange = if matches!(to, Move::Release { .. })
        && let Some(screen::View::Grid(shown)) = super::view(root)
        && let Some(drag) = root.pages.screen.mode.last().drag()
        && let Some(other) = drag.swap_with(&shown.grid, &root.app.screen)
    {
        Some((shown, other))
    } else {
        None
    };
    let app = &root.app;
    let released = root
        .pages
        .screen
        .mode
        .at(&ground, &app.screen)
        .go(to, &app.screen);
    if let Some(release) = released {
        let source = release.held.target().tile().clone();
        if let Some((shown, other)) = exchange {
            swap(root, &shown, &source, &other);
        } else if let Some(screen::View::Grid(shown)) = super::view(root) {
            let name = super::destinations(root, &shown.grid)
                .get(&source)
                .map(|name| format!("“{name}”"));
            let _ = root.app.screen.commit_as(release.held, release.act, name);
        }
    }
    // The move into Arrange ends the Play view: the tiles' states that live only while they
    // show end here (`tiles_hidden`).
    if entering && super::mode(root, window, cx).arranging() {
        super::tiles_hidden(root, &super::Left::All);
    } else if !super::mode(root, window, cx).arranging() {
        root.pages.screen.arrange.hint = None;
    }
    cx.notify();
}

/// The band's right end in Play.
pub(super) fn arrange_button(temporary: bool, cx: &mut Context<SplatRoot>) -> AnyElement {
    kit::Button::quiet("screen-arrange", "Arrange")
        .blocked(temporary.then_some(super::ARRANGE_WAITS_FOR_FILE))
        .density(Density::Read)
        .on_click(cx.listener(move |root, _, window, cx| {
            go(root, Move::Arrange, window, cx);
        }))
        .into_any_element()
}

/// The band in Arrange: its left end (the grids) and its right end (add, row height, done).
pub(super) fn band(
    root: &mut SplatRoot,
    shown: &ShownGrid,
    grid_width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, AnyElement, bool) {
    let ids: Vec<GridId> = shown.grids.iter().map(|(id, _)| id.clone()).collect();
    let campaign = shown.campaign;
    // Each tab by its grid's id: two grids of one name are two tabs.
    let tabs = kit::Segmented::keyed(
        "screen-grid-tabs",
        shown
            .grids
            .iter()
            .map(|(id, name)| (id.0.clone(), name.clone())),
        shown.at,
    )
    .small()
    .on_select(kit::on_edit(cx, move |root, at: &usize| {
        if let Some(id) = ids.get(*at) {
            super::show_grid(root, campaign, id);
        }
    }));
    let whole = shown.screen_key();
    let add_grid = kit::Button::quiet("screen-add-grid", "Add grid")
        .icon(icons::ADD)
        .density(Density::Read)
        .on_click(cx.listener(move |root, _, window, cx| {
            let id = GridId(crate::hermetic::new_uuid().to_string());
            if super::mode(root, window, cx).arranging()
                && let Some(held) = root.app.screen.hold(whole.clone())
                && root
                    .app
                    .screen
                    .commit(held, OnScreen::AddGrid(id.clone()))
                    .is_ok()
            {
                super::show_grid(root, campaign, &id);
                if let Some(screen::View::Grid(shown)) = super::view(root) {
                    open_rename(root, shown.grid_key(), true, window, cx);
                }
            }
            cx.notify();
        }));
    let grid = shown.grid_key();
    let revision = shown.revision();
    let name = shown.label();
    let last = shown.grids.len() == 1;
    let rename_grid = grid.clone();
    let more = kit::MenuButton::more(
        "screen-grid-more",
        "screen-grid-more-button",
        &format!("grid “{name}”"),
    )
    .undo_in(super::page_scope())
    .item(
        kit::MenuItem::new("Rename…").on_click(cx.listener(move |root, _, window, cx| {
            open_rename(root, rename_grid.clone(), false, window, cx);
            cx.notify();
        })),
    )
    .item({
        let grid = grid.clone();
        kit::MenuItem::new("Remove grid")
            .removal()
            .blocked(last.then_some("A DM screen has at least one grid."))
            .on_click(cx.listener(move |root, _, window, cx| {
                if root.app.screen.revision() == revision
                    && acts_on(root, window, cx, grid.grid())
                    && let Some(held) = root.app.screen.hold(grid.clone())
                {
                    let _ = root.app.screen.commit(held, OnGrid::Remove);
                }
                cx.notify();
            }))
    });
    let trigger = kit::Button::secondary("screen-add-tile-button", "Add tile")
        .icon(icons::ADD)
        .density(Density::Read);
    let add_width = trigger.width(window);
    let mut add_tile = kit::MenuButton::new("screen-add-tile", trigger)
        .match_width()
        .undo_in(super::page_scope());
    add_tile = super::tabs::catalog(
        add_tile,
        super::tabs::Destination::Arrange(grid.clone()),
        None,
        shown.grid.has_lookup(),
        cx,
    );
    let empty_grid = grid.clone();
    add_tile = add_tile.item(
        kit::MenuItem::new(Tile::EMPTY_TITLE)
            .detail(Tile::EMPTY_ABOUT)
            .on_click(
                cx.listener(move |root, _, window, cx| add(root, &empty_grid, None, window, cx)),
            ),
    );
    let height = super::row_height(root, window);
    let well = kit::stepper::well_for(window, 3);
    let row_height = kit::Stepper::new(
        "screen-row-height",
        "Row height",
        i64::from(height.get()),
        i64::from(screen::RowHeight::LEAST)..=i64::from(screen::RowHeight::MOST),
    )
    .well(well)
    // − and + move by the row height's step; a typed height is taken whole, fitted to the step.
    .step(i64::from(screen::RowHeight::STEP))
    .on_enter_or_leave(kit::on_edit(cx, move |root, value: &i64| {
        root.app
            .screen_kept
            .keep_row_height(screen::RowHeight::new(*value));
    }));
    let narrow = grid_width < theme::LIST_MEASURE;
    let automatic =
        kit::Button::quiet("screen-row-auto", if narrow { "Auto" } else { "Automatic" })
            .name("Automatic")
            .density(Density::Read)
            .selected(root.app.screen_kept.row_height.is_none())
            .hint("Fit row height to the window for all campaigns on this computer")
            .on_click(kit::clicked(cx, |root| {
                root.app.screen_kept.row_height = None
            }));
    let done = kit::Button::primary("screen-arrange-done", "Done");
    let done = if grid_width < px(screen::MIN_GRID_WIDTH) {
        done
    } else {
        done.key("Enter")
    };
    let done = done
        .density(Density::Read)
        .on_click(cx.listener(|root, _, window, cx| go(root, Move::Done, window, cx)));
    // Reserve the actions, More, the stepper with both labels and the gaps between them.
    // Keep Ctrl+Tab in this scope even when the names move into the grid menu.
    let fixed = add_grid.width(window)
        + add_width
        + automatic.width(window)
        + S
        + done.width(window)
        + kit::IconButton::SIZE * 3.0
        + well
        + kit::measure::width(window, Type::Small, "Row height")
        + kit::measure::width(window, Type::Small, "px")
        + S * 5.0
        + XS * 3.0;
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
        super::band::grid_name(shown, true, cx)
    };
    let left = kit::h_flex()
        .w_full()
        .h(Density::Read.row())
        .gap(S)
        .min_w_0()
        .child(div().min_w_0().child(names))
        .child(add_grid)
        .child(more)
        .into_any_element();
    let right = kit::h_flex()
        .h(Density::Read.row())
        .gap(S)
        .flex_none()
        .child(add_tile)
        .child(
            kit::h_flex()
                .gap(XS)
                .child(kit::secondary_text("Row height"))
                .child(row_height)
                .child(kit::secondary_text("px")),
        )
        .child(automatic)
        .child(done)
        .into_any_element();
    (left, right, split)
}

/// Settings for a new tile hold the grid until Save. Cancel never writes a placeholder.
pub(super) fn add(
    root: &mut SplatRoot,
    grid: &GridKey,
    kind: Option<Kind>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if !acts_on(root, window, cx, grid.grid()) {
        return;
    }
    if matches!(kind, Some(Kind::Section(_))) {
        settings::choose_section(root, settings::SectionFor::NewTile(grid), window, cx);
        return;
    }
    if matches!(kind, Some(Kind::QuickActions(_))) {
        settings::add_quick(root, grid, window, cx);
        return;
    }
    if let Some(id) = add_to_free_space(root, grid, kind)
        && let Some(crate::screen::View::Grid(shown)) = super::view(root)
        && let Some(key) = shown.tile_key(&id)
    {
        focus(root, &key, window, cx);
    }
    cx.notify();
}

/// Shared by Arrange and Add Current section tile. Neither path can move an existing tile.
pub(super) fn add_to_free_space(
    root: &mut SplatRoot,
    grid: &GridKey,
    kind: Option<Kind>,
) -> Option<TileId> {
    let held = root.app.screen.hold(grid.clone())?;
    let id = TileId(crate::hermetic::new_uuid().to_string());
    let span = kind
        .as_ref()
        .map_or(screen::Span { cols: 4, rows: 6 }, |kind| {
            kind.spec().default
        });
    let place = held.was().first_free(span);
    let tile = kind.map_or_else(
        || Tile::empty(id.clone(), place),
        |kind| Tile::new(id.clone(), place, kind),
    );
    let written = root.app.screen.commit(held, OnGrid::AddTile(tile));
    if matches!(written, Ok(Committed::Written)) {
        root.pages.screen.grid(grid.grid()).reveal = Some(id.clone());
        Some(id)
    } else {
        None
    }
}

/// The grid's layer in Arrange, under the tiles: one dot at each crossing of a column gap and a
/// row gap, at the gap's centre, where a free cell meets it (so none lies under a tile). Only
/// the rows in view are painted, each cell asked of the index made once (`occupied`).
pub(super) fn free_cells(geometry: Geometry, occupied: Rc<Occupied>) -> AnyElement {
    let color = colors().faint;
    let dot = f32::from(theme::HAIRLINE_WIDTH) * 2.0;
    kit::on_paint(move |bounds, window, _| {
        let pitch = geometry.gauge.row_height + geometry.gauge.gap;
        let height = f32::from(bounds.size.height);
        let clip = window.content_mask().bounds;
        let top = f32::from(clip.origin.y - bounds.origin.y).max(0.0);
        let bottom = f32::from(clip.origin.y + clip.size.height - bounds.origin.y).min(height);
        if bottom <= top || pitch <= 0.0 {
            return;
        }
        let half = geometry.gauge.gap / 2.0;
        // The row gap under row `row`, for each row whose gap is in view.
        let first = (top / pitch).floor() as u32;
        let last = (bottom / pitch).ceil() as u32;
        for row in first..last {
            let y = (row + 1) as f32 * pitch - half;
            if y >= height {
                break;
            }
            // Mark the outer edge of the last column too.
            for col in 0..screen::COLUMNS {
                let free = [
                    (col, row),
                    (col + 1, row),
                    (col, row + 1),
                    (col + 1, row + 1),
                ]
                .into_iter()
                .any(|(col, row)| col < screen::COLUMNS && occupied.is_free(Cell { col, row }));
                if !free {
                    continue;
                }
                let x = ((col + 1) as f32 * (geometry.gauge.column + geometry.gauge.gap) - half)
                    .min(f32::from(bounds.size.width) - dot / 2.0);
                window.paint_quad(gpui::fill(
                    gpui::Bounds::new(
                        bounds.origin + gpui::point(px(x - dot / 2.0), px(y - dot / 2.0)),
                        gpui::size(px(dot), px(dot)),
                    ),
                    color,
                ));
            }
        }
    })
    .into_any_element()
}

/// The frame of a box `rect` in Arrange: `XS` outside it, so the text inside keeps the tile's
/// text edge in both modes (a tile's frame, the drag's outline).
fn framed(rect: Rect) -> gpui::Div {
    let out = f32::from(XS);
    div()
        .absolute()
        .left(px(rect.x - out))
        .top(px(rect.y - out))
        .w(px(rect.width + out * 2.0))
        .h(px(rect.height + out * 2.0))
        .rounded(theme::RADIUS_CONTROL)
}

/// The outline of the drag in progress, at whole cells, drawn as a tile's frame is and holding
/// the tile's title in `Label` at its text edge: the accent where the tile can go, the warning
/// colour where another tile is, with `Taken by “Party”` (`Taken` for more than one tile) in
/// plain warning-colour `Small` under the title (a move; a resize stops at a tile).
pub(super) fn outline(
    root: &SplatRoot,
    swaps: &super::Swaps,
    geometry: Geometry,
) -> Option<AnyElement> {
    let drag = root.pages.screen.mode.last().drag()?;
    let shown = &swaps.shown;
    let c = colors();
    let to = drag.to();
    let in_the_way: Vec<&Tile> = shown
        .grid
        .tiles()
        .iter()
        .filter(|tile| tile.id != *drag.key().tile() && tile.place.overlaps(to))
        .collect();
    let exchange = drag.swap_with(&shown.grid, &root.app.screen);
    let free = in_the_way.is_empty() || exchange.is_some();
    let color = if free { c.accent } else { c.result.warning };
    let title = swaps.titles.get(drag.key().tile());
    let taken = match in_the_way.as_slice() {
        [] => None,
        [one] if exchange.is_some() => Some(format!("Swap with “{}”", swaps.titles[&one.id])),
        [one] => Some(format!("Taken by “{}”", swaps.titles[&one.id])),
        _ => Some("Taken".to_owned()),
    };
    // The frame's line lies in its `XS`; the words start at the cells' edge, the tile's text edge.
    let inset = XS - theme::FOCUS_WIDTH;
    Some(
        kit::target(
            framed(geometry.rect(to))
                // On the page's own ground, so the tile under it does not show through its words.
                .bg(c.page)
                .border(theme::FOCUS_WIDTH)
                .border_color(color)
                .p(inset)
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .h(Density::Read.row())
                        .flex_none()
                        .children(title.map(|title| super::tile::title_words(title, c.text))),
                )
                .children(taken.map(|words| kit::text::one_line(Type::Small, color, words))),
            if exchange.is_some() {
                "drag outline swap"
            } else if free {
                "drag outline"
            } else {
                "drag outline taken"
            },
        )
        .into_any_element(),
    )
}

/// While Arrange mode is on, the window's pointer: during a drag the outline follows it over any
/// tile, and a release ends the drag (the tile goes there, or back when the cells are taken). It
/// listens for as long as the Arrange surface shows, not from a drag's first frame, so every
/// press that starts a drag has its release, even one that comes before the next frame (a
/// touchpad tap).
pub(super) fn follow_drag(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    if !root.pages.screen.mode.last().arranging() {
        return None;
    }
    let entity = cx.entity().downgrade();
    let dragging = root.pages.screen.mode.last().drag().is_some();
    Some(
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let (moved, released) = (entity.clone(), entity.clone());
                // A pointer held still at an edge keeps moving through the grid. A new
                // frame follows only a change of offset or an input event.
                if dragging {
                    window.on_next_frame(move |window, cx| {
                        let _ = entity.update(cx, |root, cx| {
                            if super::mode(root, window, cx).drag().is_none() {
                                return;
                            }
                            let scroll = &root.pages.screen.arrange.scroll;
                            let bounds = scroll.bounds();
                            let pointer = window.mouse_position();
                            let delta = |at: Pixels, start: Pixels, end: Pixels| {
                                if at >= start && at < start + theme::MIN_TARGET {
                                    XS
                                } else if at <= end && at > end - theme::MIN_TARGET {
                                    -XS
                                } else {
                                    px(0.)
                                }
                            };
                            let by = gpui::point(
                                delta(pointer.x, bounds.left(), bounds.right()),
                                delta(pointer.y, bounds.top(), bounds.bottom()),
                            );
                            let before = scroll.offset();
                            kit::scroll::pan_by(scroll, by, window);
                            if scroll.offset() != before {
                                let at = geometry_at(root, window, cx);
                                go(
                                    root,
                                    Move::Over {
                                        cell: at.cell(pointer),
                                        gauge: at.gauge,
                                    },
                                    window,
                                    cx,
                                );
                            }
                        });
                    });
                }
                window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, window, cx| {
                    if phase == gpui::DispatchPhase::Bubble {
                        let _ = moved.update(cx, |root, cx| {
                            // The mode at this event (a press before the next frame has its
                            // drag): with no drag the pointer's moves change and draw nothing.
                            if super::mode(root, window, cx).drag().is_some() {
                                let at = geometry_at(root, window, cx);
                                let (cell, gauge) = (at.cell(event.position), at.gauge);
                                go(root, Move::Over { cell, gauge }, window, cx);
                            }
                        });
                    }
                });
                window.on_mouse_event(move |event: &gpui::MouseUpEvent, phase, window, cx| {
                    if phase == gpui::DispatchPhase::Bubble && event.button == MouseButton::Left {
                        let _ = released.update(cx, |root, cx| {
                            let gauge = geometry_at(root, window, cx).gauge;
                            go(root, Move::Release { gauge }, window, cx);
                        });
                    }
                });
            },
        )
        .absolute()
        .size_0()
        .into_any_element(),
    )
}

/// A canvas that records where the grid lies, for the pointer's cells.
pub(super) fn measure_grid(
    geometry: Geometry,
    root: &mut SplatRoot,
    scroll: &gpui::ScrollHandle,
) -> AnyElement {
    let kept = root.pages.screen.arrange.geometry.clone();
    let scroll = scroll.clone();
    root.pages.screen.arrange.scroll = scroll.clone();
    kit::on_prepaint(move |bounds, _, _| {
        kept.set(Geometry {
            origin: bounds.origin,
            scroll: scroll.offset(),
            ..geometry
        });
    })
    .into_any_element()
}

fn focus(root: &mut SplatRoot, key: &TileKey, window: &mut Window, cx: &mut gpui::App) {
    let focus = root.pages.screen.tile(key, cx).focus.clone();
    window.focus(&focus, cx);
    root.pages.screen.arrange.hint = None;
}

/// A press on tile `key` that starts a drag (`resize`: its corner handle): the tile is held as
/// it is now, and the mode owns the hold until the release.
fn grab(
    key: &TileKey,
    resize: bool,
    cx: &mut Context<SplatRoot>,
) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut gpui::App) + 'static {
    let key = key.clone();
    cx.listener(move |root, event: &gpui::MouseDownEvent, window, cx| {
        let at = geometry_at(root, window, cx);
        if acts_on(root, window, cx, key.grid())
            && let Some(held) = root.app.screen.hold(key.clone())
        {
            focus(root, &key, window, cx);
            go(
                root,
                Move::Grab {
                    held: Box::new(held),
                    resize,
                    cell: at.cell(event.position),
                    gauge: at.gauge,
                },
                window,
                cx,
            );
        }
        cx.stop_propagation();
    })
}

/// The read-only body's pointer moves the tile. Leave the corner handle clear.
pub(super) fn movable(
    key: &TileKey,
    title: &screen::Title,
    content: AnyElement,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let name = format!("{}-{}", key.grid().0, key.tile().0);
    let body = div()
        .id(ElementId::Name(format!("screen-move-{name}").into()))
        .absolute()
        .top_0()
        .left_0()
        .bottom_0()
        .right(theme::MIN_TARGET)
        .occlude()
        .cursor_grab()
        .on_mouse_down(MouseButton::Left, grab(key, false, cx));
    div()
        .relative()
        .size_full()
        .overflow_hidden()
        .pr(theme::MIN_TARGET)
        .child(content)
        .child(kit::target(body, format!("move {title}")))
        .into_any_element()
}

/// A tile's parts in Arrange, over its box: the frame and the corner handle that starts a new
/// span.
pub(super) fn tile_layer(
    key: &TileKey,
    title: &screen::Title,
    (width, height): (Pixels, Pixels),
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let c = colors();
    let name = format!("{}-{}", key.grid().0, key.tile().0);
    let frame = framed(Rect {
        x: 0.0,
        y: 0.0,
        width: f32::from(width),
        height: f32::from(height),
    })
    .border(theme::HAIRLINE_WIDTH)
    .border_color(c.rule);
    let grip = SharedString::from(format!("screen-grip-{name}"));
    let handle = div()
        .id(ElementId::Name(format!("screen-resize-{name}").into()))
        .absolute()
        .right_0()
        .bottom_0()
        .size(theme::MIN_TARGET)
        .flex()
        .items_end()
        .justify_end()
        .cursor(gpui::CursorStyle::ResizeUpLeftDownRight)
        .occlude()
        .group(grip.clone())
        // The grip is drawn 12 px (`Small`), muted, brighter on hover; the target stays 24 px.
        .child(
            kit::icon(icons::DRAG, Type::Small, c.muted)
                .group_hover(grip, |grip| grip.text_color(c.text)),
        )
        .on_mouse_down(MouseButton::Left, grab(key, true, cx));
    vec![
        frame.into_any_element(),
        kit::target(handle, format!("resize {title}")).into_any_element(),
    ]
}

/// Arrange keeps Add tab on the title line when a new tab fits. Otherwise
/// Tile actions explains the minimum size without crowding out the title.
pub(super) fn tile_actions(
    swaps: &Rc<super::Swaps>,
    (key, tile): (&TileKey, &Tile),
    active: Option<&(screen::TabKey, &Kind)>,
    has_lookup: bool,
    compact: bool,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let revision = swaps.shown.revision();
    let name = format!("{}-{}", key.grid().0, key.tile().0);
    let mut actions = Vec::new();
    let title = &swaps.titles[key.tile()];
    let add_blocked = super::tabs::too_small(tile, tile.tabs().least());
    if add_blocked.is_none() {
        actions.push(super::tabs::add_menu(key, tile, has_lookup, true, cx));
    }
    if swaps.shown.grid.tiles().len() > 1 || active.is_some() {
        let swaps = swaps.clone();
        let source_id = key.tile().clone();
        let entity = cx.entity().downgrade();
        let swap = kit::MenuButton::icon(
            ElementId::Name(format!("swap-{name}").into()),
            kit::IconButton::overflow(
                ElementId::Name(format!("swap-button-{name}").into()),
                format!("Tile actions for “{title}”"),
            ),
        )
        .items_when_open(move || {
            let shown = &swaps.shown;
            let Some(source) = shown.grid.tile(&source_id) else {
                return Vec::new();
            };
            shown
                .grid
                .reading_order()
                .into_iter()
                .filter(|t| t.id != source_id)
                .map(|other| {
                    let entity = entity.clone();
                    let (a, b, grid) = (source.id.clone(), other.id.clone(), shown.grid_key());
                    let shown = shown.clone();
                    let too_small = if !source.fits(other.place) {
                        Some(source)
                    } else if !other.fits(source.place) {
                        Some(other)
                    } else {
                        None
                    };
                    kit::MenuItem::keyed(
                        other.id.0.clone(),
                        format!("Swap with “{}”", swaps.titles[&other.id]),
                    )
                    .blocked(too_small.map(|tile| {
                        minimum_size(
                            &format!("“{}”", swaps.titles[&tile.id]),
                            tile.tabs().least(),
                        )
                    }))
                    .on_click(move |_, window, cx| {
                        let _ = entity.update(cx, |root, cx| {
                            if acts_on(root, window, cx, grid.grid())
                                && root.app.screen.revision() == revision
                            {
                                swap(root, &shown, &a, &b);
                                cx.notify();
                            }
                        });
                    })
                })
                .collect()
        });
        let swap = if let Some(reason) = add_blocked {
            swap.item(kit::MenuItem::new("Add tab").blocked(Some(reason)))
        } else {
            swap
        };
        let swap = if let Some((tab, _)) = active {
            super::tabs::arrange_actions(swap, tab, tile.tabs(), revision, cx)
        } else {
            swap
        };
        let swap = if compact
            && let Some((key, kind)) = active
            && let Some(settings) = super::settings::SettingsKind::of(kind)
        {
            let (key, title) = (key.clone(), kind.title().to_string());
            let name = settings.action();
            swap.item(
                kit::MenuItem::new(name).on_click(cx.listener(move |root, _, window, cx| {
                    settings::open(root, &key, title.clone(), window, cx);
                    cx.notify();
                })),
            )
        } else {
            swap
        };
        actions.push(swap.undo_in(super::page_scope()).into_any_element());
    }
    if !compact
        && let Some((key, kind)) = active
        && let Some(settings) = super::settings::SettingsKind::of(kind)
    {
        let (key, title) = (key.clone(), kind.title().to_string());
        actions.push(
            kit::IconButton::new(
                ElementId::Name(format!("screen-settings-{name}").into()),
                icons::SETTINGS,
                match settings {
                    settings::SettingsKind::Section => format!("{} · {title}", settings.action()),
                    settings::SettingsKind::QuickActions => settings.action().to_owned(),
                },
            )
            .on_click(cx.listener(move |root, _, window, cx| {
                settings::open(root, &key, title.clone(), window, cx);
                cx.notify();
            }))
            .into_any_element(),
        );
    }
    let key = key.clone();
    actions.push(
        kit::IconButton::new(
            ElementId::Name(format!("screen-remove-{name}").into()),
            icons::REMOVE,
            format!("Remove tile “{title}”"),
        )
        .on_click(cx.listener(move |root, _, window, cx| {
            on_tile(root, &key, OnTile::Remove, window, cx);
        }))
        .into_any_element(),
    );
    actions
}

/// A key in Arrange. Enter is `Done`; Escape drops a drag, else is `Done`. With a tile holding
/// the keyboard the arrows move it a cell, Shift with an arrow changes its span, and Delete
/// removes it: each held and committed at once. A move or a span that is not free does nothing.
pub(super) fn key(
    root: &mut SplatRoot,
    held: Option<(&TileKey, &Tile)>,
    key: &str,
    shift: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    match (key, shift) {
        ("enter", false) => {
            go(root, Move::Done, window, cx);
            return true;
        }
        ("escape", false) => {
            go(root, Move::Escape, window, cx);
            return true;
        }
        _ => {}
    }
    let Some((tile_key, tile)) = held else {
        return false;
    };
    let place = tile.place;
    let span = place.span();
    let (col, row) = (place.col(), place.row());
    let act = match (key, shift) {
        ("delete", false) => Some(OnTile::Remove),
        ("left", false) => col.checked_sub(1).map(|col| OnTile::Move { col, row }),
        ("right", false) => Some(OnTile::Move { col: col + 1, row }),
        ("up", false) => row.checked_sub(1).map(|row| OnTile::Move { col, row }),
        ("down", false) => Some(OnTile::Move { col, row: row + 1 }),
        ("left", true) => span
            .cols
            .checked_sub(1)
            .map(|cols| OnTile::Resize(Span { cols, ..span })),
        ("right", true) => Some(OnTile::Resize(Span {
            cols: span.cols + 1,
            ..span
        })),
        ("up", true) => span
            .rows
            .checked_sub(1)
            .map(|rows| OnTile::Resize(Span { rows, ..span })),
        ("down", true) => Some(OnTile::Resize(Span {
            rows: span.rows + 1,
            ..span
        })),
        _ => return false,
    };
    // A place that is not free, past the edge or under the least span is refused and changes
    // nothing.
    if let Some(act) = act {
        on_tile(root, tile_key, act, window, cx);
    } else {
        root.pages.screen.arrange.hint = Some(Hint::Layout(
            "The tile would cross the edge of the grid.".to_owned(),
        ));
    }
    true
}

/// Open `Rename` for the grid `grid` names, in Arrange mode: its hold, with its name as the
/// words.
pub(super) fn open_rename(
    root: &mut SplatRoot,
    grid: GridKey,
    added: bool,
    window: &Window,
    cx: &gpui::App,
) {
    if !acts_on(root, window, cx, grid.grid()) {
        return;
    }
    let field = settings::Field::Name(grid.grid().clone());
    let Some(pending) = root
        .app
        .screen
        .pending(grid, |grid| Some(grid.name.clone()))
    else {
        return;
    };
    let mut form = Form::Rename(RenameOpen {
        owner: FormOwner::new(),
        keep: added.then(|| format!("Keep {}", pending.draft())),
        pending,
        field,
        refused: None,
    });
    root.pages.screen.resume(&mut form);
    if super::mode(root, window, cx).open(form) {
        root.pages.screen.arrange.rename_focus = true;
    }
}

/// `Rename`: the words go to the one commit; the dialog closes when they were written (or
/// changed nothing), and stays open with why when they were refused (a blank name, a grid that
/// changed or went). With Arrange ended there is no dialog and nothing to write.
pub(super) fn save_rename(
    root: &mut SplatRoot,
    owner: FormOwner,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) {
    if root.app.page != crate::Page::Screen {
        return;
    }
    let ground = super::ground(root, window, cx);
    let mode = root.pages.screen.mode.at(&ground, &root.app.screen);
    let Some(Form::Rename(open)) = owner.current(mode) else {
        return;
    };
    let name = open.pending.draft().clone();
    match root
        .app
        .screen
        .commit_pending(&mut open.pending, OnGrid::Rename(name))
    {
        Ok(_) => {
            root.pages
                .screen
                .finish_edit(owner, &ground, &root.app.screen);
        }
        Err(reason) => open.refused = Some(reason),
    }
    cx.notify();
}

/// `Rename` of a grid: a small dialog with its name, while the mode holds it.
pub(super) fn rename_dialog(
    root: &mut SplatRoot,
    window: &gpui::Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let Some(Form::Rename(open)) = root.pages.screen.mode.last().form() else {
        return None;
    };
    let owner = open.owner;
    let words = open.pending.draft().clone();
    let close_label = open.keep.as_deref().unwrap_or("Cancel").to_owned();
    let (refused, here) = (open.refused.clone(), open.pending.target_here());
    let focus = std::mem::take(&mut root.pages.screen.arrange.rename_focus);
    let entity = cx.entity().downgrade();
    let on_enter = entity.clone();
    let enter = move |window: &mut Window, cx: &mut gpui::App| {
        let _ = on_enter.update(cx, |root, cx| save_rename(root, owner, window, cx));
    };
    let mut dialog = kit::Dialog::new("screen-rename-grid", "Rename grid").child(kit::field(
        "Name",
        None,
        None,
        kit::TextField::new("screen-rename-name", words)
            .name("Name")
            .focus_selected(focus)
            .on_change(cx.listener(move |root, words: &str, window, cx| {
                if root.app.page == crate::Page::Screen
                    && let Some(Form::Rename(open)) = owner.current(super::mode(root, window, cx))
                {
                    *open.pending.draft_mut() = words.to_owned();
                    open.refused = None;
                    root.pages.screen.edited();
                }
                cx.notify();
            }))
            .on_enter(enter),
    ));
    if let Some(reason) = &refused {
        dialog = dialog.child(settings::refusal(reason, "grid"));
    }
    Some(
        dialog
            .action(
                kit::Button::secondary("screen-rename-cancel", close_label).on_click(
                    cx.listener(move |root, _, window, cx| owner.close(root, window, cx)),
                ),
            )
            .action(
                kit::Button::primary("screen-rename-save", "Rename")
                    .blocked((!here).then_some("This grid is no longer in DM screen.json."))
                    .on_click(
                        cx.listener(move |root, _, window, cx| {
                            save_rename(root, owner, window, cx)
                        }),
                    ),
            )
            .on_escape(move |window, cx| {
                let _ = entity.update(cx, |root, cx| owner.escape(root, window, cx));
            })
            .present(window, cx),
    )
}
