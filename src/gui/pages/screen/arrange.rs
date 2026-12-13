//! Arrange mode (`docs/design-system.md`, Play and Arrange): what the page draws and takes while
//! `screen::Mode` is Arrange. Every act holds its target and commits it (`DmScreen::hold`,
//! `DmScreen::commit`), so each writes only over what it held and leaves its result with `Undo`
//! in the page's footer.
//!
//! - The band: the grids as tabs, `Add grid` and the shown grid's `⋯` (`Rename`, `Remove grid`)
//!   at the left; `Add tile`, `Row height` and `Done` at the right.
//! - Each tile: a stand-in in place of its content (`tile::render`), `Settings` (when its kind
//!   has any) and `Remove` at its title line's end, its body that starts a move, and a 24 px
//!   handle at its bottom right corner that starts a new span.
//! - The grid: a faint dot at each crossing of its gaps beside a free cell, for the rows in use
//!   and two more or the rows that fill the room, painted only for the rows in view; and
//!   while a drag goes on an outline at whole cells with the tile's title: the accent where the
//!   tile can go, the warning colour and `Taken by “Party”` where another tile is. The mode holds
//!   the drag (`screen::Dragging`); a release commits the act it gives.
//! - The keys: with a tile holding the keyboard, the arrows move it a cell, Shift with an arrow
//!   changes its span, Delete removes it; Enter is `Done`; Escape drops a drag, else is `Done`.
use super::{Form, settings};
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
use kit::WithTooltip as _;
use std::cell::Cell as Shared;
use std::rc::Rc;

/// `Arrange` cannot start in a stacked grid.
pub(super) fn stacked_reason(root: &SplatRoot, window: &Window, cx: &gpui::App) -> &'static str {
    let page_without_panel =
        super::room_width(root, window, cx) + root.side_width(window, cx).unwrap_or_default();
    if !super::stacked(page_without_panel) {
        if root.app.lookup.place() == crate::lookup::Place::Panel {
            return if root.app.lookup.on_trackers() {
                "Close Trackers to arrange tiles."
            } else {
                "Close Lookup to arrange tiles."
            };
        }
        if root.app.sessions.notes_open {
            return "Close Notes to arrange tiles.";
        }
    }
    "Make the window wider to arrange tiles."
}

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
    pub(crate) pending: GridRename,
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
    occupied: Option<(Revision, GridId, Rc<Occupied>)>,
    /// The rename field takes the keyboard with its words selected, in the frame it opens.
    pub(crate) rename_focus: bool,
    /// Scroll of the last measured grid, for the pointer between frames.
    scroll: gpui::ScrollHandle,
}

/// The cells the shown grid's tiles take: made again only when the file was read again or
/// another grid shows.
pub(super) fn occupied(root: &mut SplatRoot, shown: &ShownGrid) -> Rc<Occupied> {
    let revision = root.app.screen.revision();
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
    let ground = super::ground(root, window, cx);
    let shown = ground.grid() == Some(grid);
    let mode = root.pages.screen.mode.at(&ground, &root.app.screen);
    shown && mode.arranging()
}

/// An act on one tile, held and committed in this one event, while Arrange mode is on and its
/// grid is the one shown (`acts_on`).
fn on_tile(
    root: &mut SplatRoot,
    key: &TileKey,
    act: OnTile,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) {
    if acts_on(root, window, cx, key.grid())
        && let Some(held) = root.app.screen.hold(key.clone())
        && matches!(root.app.screen.commit(held, act), Ok(Committed::Written))
        && root.app.screen.holds(key)
    {
        root.pages.screen.grid(key.grid()).reveal = Some(key.tile().clone());
    }
    cx.notify();
}

/// A move of the mode at this event (`super::mode`); the act a release gives goes to the one
/// commit.
pub(super) fn go(root: &mut SplatRoot, to: Move, window: &Window, cx: &mut Context<SplatRoot>) {
    // `Arrange` needs no session played: it starts on the grid either way.
    let ground = match to {
        Move::Arrange { .. } => super::ground_to_arrange(root, window, cx),
        _ => super::ground(root, window, cx),
    };
    // `Arrange` starts only on a grid that is not stacked at this event, whatever the control
    // painted.
    let to = match to {
        Move::Arrange { .. } => Move::Arrange {
            stacked: !matches!(ground, screen::Ground::Grid { stacked: false, .. }),
        },
        other => other,
    };
    let app = &root.app;
    let released = root
        .pages
        .screen
        .mode
        .at(&ground, &app.screen)
        .go(to, &app.screen);
    if let Some(release) = released {
        let _ = root.app.screen.commit(release.held, release.act);
    }
    // The move into Arrange ends the Play view: the tiles' states that live only while they
    // show end here (`tiles_hidden`).
    if super::mode(root, window, cx).arranging() {
        super::tiles_hidden(root, &super::Left::All);
    }
    cx.notify();
}

/// The band's right end in Play: `Arrange`, blocked while the grid is stacked.
pub(super) fn arrange_button(
    blocked: Option<&'static str>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    kit::Button::quiet("screen-arrange", "Arrange")
        .density(Density::Read)
        .blocked(blocked)
        .on_click(cx.listener(move |root, _, window, cx| {
            go(root, Move::Arrange { stacked: false }, window, cx);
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
) -> (AnyElement, AnyElement) {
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
            }
            cx.notify();
        }));
    let grid = shown.grid_key();
    let name = shown.label();
    let last = shown.grids.len() == 1;
    let rename_grid = grid.clone();
    let more = kit::MenuButton::icon(
        "screen-grid-more",
        kit::IconButton::new(
            "screen-grid-more-button",
            icons::EXPAND,
            format!("More for grid “{name}”"),
        ),
    )
    .item(
        kit::MenuItem::new("Rename").on_click(cx.listener(move |root, _, window, cx| {
            open_rename(root, rename_grid.clone(), window, cx);
            cx.notify();
        })),
    )
    .item({
        let grid = grid.clone();
        kit::MenuItem::new("Remove grid")
            .destructive()
            .blocked(last.then_some("A DM screen has at least one grid."))
            .on_click(cx.listener(move |root, _, window, cx| {
                if acts_on(root, window, cx, grid.grid())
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
    let mut add_tile = kit::MenuButton::new("screen-add-tile", trigger).match_width();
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
    let height = screen::settings(&root.app.screen_kept).row_height;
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
    .on_enter_or_leave()
    .on_change(kit::on_edit(cx, move |root, value: &i64| {
        root.app
            .screen_kept
            .keep_row_height(screen::RowHeight::new(*value));
    }));
    let done = kit::Button::primary("screen-arrange-done", "Done")
        .key("Enter")
        .density(Density::Read)
        .on_click(cx.listener(|root, _, window, cx| go(root, Move::Done, window, cx)));
    // Reserve the actions, More, the stepper with both labels and the gaps between them.
    // Keep Ctrl+Tab in this scope even when the names move into the grid menu.
    let fixed = add_grid.width(window)
        + add_width
        + done.width(window)
        + Density::Read.control() * 3.0
        + well
        + kit::measure::width(window, Type::Small, "Row height")
        + kit::measure::width(window, Type::Small, "px")
        + S * 5.0
        + XS * 3.0;
    let names = if tabs.width(window) <= grid_width - fixed {
        tabs.into_any_element()
    } else {
        tabs.in_menu(window, cx);
        super::band::grid_name(shown, cx)
    };
    let left = kit::h_flex()
        .gap(S)
        .min_w_0()
        .child(div().min_w_0().child(names))
        .child(add_grid)
        .child(more)
        .into_any_element();
    let right = kit::h_flex()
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
        .child(done)
        .into_any_element();
    (left, right)
}

/// `Add tile`: a tile of `kind` at the grid's first free place, held and committed at once; it
/// comes into view, and its settings open when its kind has any.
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
    let Some(held) = root.app.screen.hold(grid.clone()) else {
        return;
    };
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
    let title = tile.title().to_string();
    let written = root.app.screen.commit(held, OnGrid::AddTile(tile));
    if matches!(written, Ok(Committed::Written)) {
        root.pages.screen.grid(grid.grid()).reveal = Some(id.clone());
        if let Some(crate::screen::View::Grid(shown)) = super::view(root)
            && let Some(key) = shown.tile_key(&id)
            && let Some(tab) = super::current_tab(root, &key)
        {
            settings::open(root, &tab, title, window, cx);
        }
    }
    cx.notify();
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
            // The column gap after column `col`: the 12th column has none.
            for col in 0..screen::COLUMNS - 1 {
                let free = [
                    (col, row),
                    (col + 1, row),
                    (col, row + 1),
                    (col + 1, row + 1),
                ]
                .into_iter()
                .any(|(col, row)| occupied.is_free(Cell { col, row }));
                if !free {
                    continue;
                }
                let x = (col + 1) as f32 * (geometry.gauge.column + geometry.gauge.gap) - half;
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
    let free = in_the_way.is_empty();
    let color = if free { c.accent } else { c.result.warning };
    let title = swaps.titles.get(drag.key().tile());
    let taken = match in_the_way.as_slice() {
        [] => None,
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
                .children(
                    taken.map(|words| kit::text::one_line(Type::Small, c.result.warning, words)),
                ),
            if free {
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
    Some(
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let (moved, released) = (entity.clone(), entity.clone());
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
        if let Some(held) = root.app.screen.hold(key.clone()) {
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

/// A tile's body in Arrange: its stand-in, one muted `Small` line of its settings when they say
/// more than its title (`Kind::summary`), which a press moves.
pub(super) fn stand_in(
    key: &TileKey,
    tile: &Tile,
    title: &screen::Title,
    summary: Option<String>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let name = format!("{}-{}", key.grid().0, key.tile().0);
    let body = div()
        .id(ElementId::Name(format!("screen-move-{name}").into()))
        .size_full()
        .cursor_grab()
        .children(
            summary
                .or_else(|| {
                    let tabs = tile.tabs().as_slice();
                    (!tabs.is_empty()
                        && tabs.iter().all(|tab| matches!(tab.kind(), Kind::Entry(_))))
                    .then(|| crate::design::count(tabs.len(), "entry", "entries"))
                })
                .map(|words| {
                    kit::text::one_line(Type::Small, colors().muted, words.clone())
                        .id("summary")
                        .with_tooltip(words)
                }),
        )
        .on_mouse_down(MouseButton::Left, grab(key, false, cx));
    div()
        .size_full()
        .pr(theme::MIN_TARGET)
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

/// A tile's title line actions in Arrange: `Settings` when its kind has any, and `Remove`.
pub(super) fn tile_actions(
    swaps: &Rc<super::Swaps>,
    revision: crate::design::memo::Revision,
    key: &TileKey,
    active: Option<&(screen::TabKey, &Kind)>,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let name = format!("{}-{}", key.grid().0, key.tile().0);
    let mut actions = Vec::new();
    let title = &swaps.titles[key.tile()];
    if swaps.shown.grid.tiles().len() > 1 {
        let swaps = swaps.clone();
        let source_id = key.tile().clone();
        let entity = cx.entity().downgrade();
        let swap = kit::MenuButton::icon(
            ElementId::Name(format!("swap-{name}").into()),
            kit::IconButton::new(
                ElementId::Name(format!("swap-button-{name}").into()),
                icons::EXPAND,
                format!("Swap “{title}” with another tile"),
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
                    let fits = source.fits(other.place) && other.fits(source.place);
                    kit::MenuItem::keyed(
                        other.id.0.clone(),
                        format!("Swap with {}", swaps.titles[&other.id]),
                    )
                    .blocked((!fits).then_some("One of the tiles needs more room."))
                    .on_click(move |_, window, cx| {
                        let _ = entity.update(cx, |root, cx| {
                            if acts_on(root, window, cx, grid.grid())
                                && root.app.screen.revision() == revision
                                && let Some(held) = root.app.screen.hold(grid.clone())
                            {
                                let _ = root
                                    .app
                                    .screen
                                    .commit(held, OnGrid::Swap(a.clone(), b.clone()));
                                cx.notify();
                            }
                        });
                    })
                })
                .collect()
        });
        actions.push(swap.into_any_element());
    }
    if let Some((key, kind)) = active
        && super::settings::SettingsKind::of(kind).is_some()
    {
        let (key, title) = (key.clone(), kind.title().to_string());
        actions.push(
            kit::IconButton::new(
                ElementId::Name(format!("screen-settings-{name}").into()),
                icons::SETTINGS,
                format!("Settings of “{title}”"),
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
            icons::CLOSE,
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
    window: &Window,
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
    }
    true
}

/// Open `Rename` for the grid `grid` names, in Arrange mode: its hold, with its name as the
/// words.
fn open_rename(root: &mut SplatRoot, grid: GridKey, window: &Window, cx: &gpui::App) {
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
pub(super) fn save_rename(root: &mut SplatRoot, window: &Window, cx: &mut Context<SplatRoot>) {
    let ground = super::ground(root, window, cx);
    let mode = root.pages.screen.mode.at(&ground, &root.app.screen);
    let Some(Form::Rename(open)) = mode.form_mut() else {
        return;
    };
    let name = open.pending.draft().clone();
    match root
        .app
        .screen
        .commit_pending(&mut open.pending, OnGrid::Rename(name))
    {
        Ok(_) => {
            root.pages.screen.finish_edit(&ground, &root.app.screen);
        }
        Err(reason) => open.refused = Some(reason),
    }
    cx.notify();
}

/// Close the form open (`Cancel`, Escape, `Discard`), with no write.
pub(super) fn close(root: &mut SplatRoot, window: &Window, cx: &mut Context<SplatRoot>) {
    let ground = super::ground(root, window, cx);
    root.pages.screen.finish_edit(&ground, &root.app.screen);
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
    let words = open.pending.draft().clone();
    let (refused, here) = (open.refused.clone(), open.pending.target_here());
    let focus = std::mem::take(&mut root.pages.screen.arrange.rename_focus);
    let entity = cx.entity().downgrade();
    let on_enter = entity.clone();
    let enter = move |window: &mut Window, cx: &mut gpui::App| {
        let _ = on_enter.update(cx, |root, cx| save_rename(root, window, cx));
    };
    let mut dialog = kit::Dialog::new("screen-rename-grid", "Rename grid").child(kit::field(
        "Name",
        None,
        None,
        kit::TextField::new("screen-rename-name", words)
            .name("Name")
            .focus_selected(focus)
            .on_change(cx.listener(|root, words: &str, window, cx| {
                if let Some(Form::Rename(open)) = super::mode(root, window, cx).form_mut() {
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
                kit::Button::secondary("screen-rename-cancel", "Cancel")
                    .on_click(cx.listener(|root, _, window, cx| close(root, window, cx))),
            )
            .action(
                kit::Button::primary("screen-rename-save", "Rename")
                    .blocked((!here).then_some("This grid is no longer in DM screen.json."))
                    .on_click(cx.listener(|root, _, window, cx| save_rename(root, window, cx))),
            )
            .on_escape(move |window, cx| {
                let _ = entity.update(cx, |root, cx| close(root, window, cx));
            })
            .present(window, cx),
    )
}
