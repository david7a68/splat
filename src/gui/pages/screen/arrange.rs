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
//! - The grid: a faint dot at each free cell's corners, painted only for the rows in view, and
//!   while a drag goes on an outline at whole cells: the accent where the tile can go, the
//!   warning colour and `Taken` where another tile is. The mode holds the drag (`screen::Dragging`);
//!   a release commits the act it gives.
//! - The keys: with a tile holding the keyboard, the arrows move it a cell, Shift with an arrow
//!   changes its span, Delete removes it; Enter is `Done`; Escape drops a drag, else is `Done`.
use super::settings;
use crate::design::memo::Revision;
use crate::gui::theme::{self, Density, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{
    self, Cell, Committed, GridId, GridKey, GridRename, Kind, Move, Occupied, OnGrid, OnScreen,
    OnTile, Place, Reason, Rect, ShownGrid, Span, Tile, TileId, TileKey,
};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Pixels, Point, Styled, Window, canvas, div, prelude::*, px,
};
use std::cell::Cell as Shared;
use std::rc::Rc;

/// `Arrange` cannot start in a stacked grid.
pub(super) const STACKED: &str = "Make the window wider to arrange tiles.";

/// The kinds `Add tile` offers: only the kinds this Splat has built.
const ADDABLE: &[fn() -> Kind] = &[
    || Kind::Party,
    || Kind::Run,
    // On this session's `What happened`, until its settings (which open at once) say otherwise.
    || {
        Kind::Section(screen::Section::this_session(
            crate::sessions::WHAT_HAPPENED,
        ))
    },
];

/// Where the grid lies in the window in the last frame, and its measures: a pointer's cell is
/// worked out from it.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Geometry {
    origin: Point<Pixels>,
    column: f32,
    row_height: f32,
    gap: f32,
}

impl Geometry {
    pub(super) fn new(column: f32, row_height: f32, gap: f32) -> Self {
        Self {
            origin: Point::default(),
            column,
            row_height,
            gap,
        }
    }

    /// The cell under a window point.
    fn cell(&self, at: Point<Pixels>) -> Cell {
        screen::cell_at(
            f32::from(at.x - self.origin.x),
            f32::from(at.y - self.origin.y),
            self.column,
            self.row_height,
            self.gap,
        )
    }

    fn rect(&self, place: Place) -> Rect {
        screen::place_rect(place, self.column, self.row_height, self.gap)
    }
}

/// The rename dialog while it is open: the grid's hold with the DM's words, and why its last
/// `Rename` was refused, while that is said.
pub(crate) struct RenameOpen {
    pub(crate) pending: GridRename,
    refused: Option<Reason>,
}

/// The page's Arrange state that is GPUI's: the grid's geometry as last laid out, the cells its
/// tiles take (made once for each read and grid), the rename dialog, and a tile to bring into
/// view.
#[derive(Default)]
pub(crate) struct State {
    pub(crate) geometry: Rc<Shared<Geometry>>,
    occupied: Option<(Revision, GridId, Rc<Occupied>)>,
    pub(crate) rename: Option<RenameOpen>,
    /// The rename field takes the keyboard with its words selected, in the frame it opens.
    pub(crate) rename_focus: bool,
    pub(crate) reveal: Option<TileId>,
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

/// An act on one tile, held and committed in this one event.
fn on_tile(root: &mut SplatRoot, key: &TileKey, act: OnTile, cx: &mut Context<SplatRoot>) {
    if let Some(held) = root.app.screen.hold(key.clone()) {
        let _ = root.app.screen.commit(held, act);
    }
    cx.notify();
}

/// A move of the mode; the act a release gives goes to the one commit.
pub(super) fn go(root: &mut SplatRoot, to: Move, cx: &mut Context<SplatRoot>) {
    let app = &mut root.app;
    if let Some(release) = app.screen_mode.go(to, &app.screen) {
        let _ = app.screen.commit(release.held, release.act);
    }
    cx.notify();
}

/// The band's right end in Play: `Arrange`, blocked while the grid is stacked.
pub(super) fn arrange_button(stacked: bool, cx: &mut Context<SplatRoot>) -> AnyElement {
    kit::Button::quiet("screen-arrange", "Arrange")
        .density(Density::Read)
        .blocked(stacked.then_some(STACKED))
        .on_click(cx.listener(move |root, _, _, cx| go(root, Move::Arrange { stacked }, cx)))
        .into_any_element()
}

/// The band in Arrange: its left end (the grids) and its right end (add, row height, done).
pub(super) fn band(
    root: &mut SplatRoot,
    shown: &ShownGrid,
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
    .on_select(cx.listener(move |root, at: &usize, _, cx| {
        if let Some(id) = ids.get(*at) {
            root.app.screen_kept.show(campaign, id);
        }
        cx.notify();
    }));
    let whole = shown.screen_key();
    let add_grid = kit::Button::quiet("screen-add-grid", "Add grid")
        .icon(icons::ADD)
        .density(Density::Read)
        .on_click(cx.listener(move |root, _, _, cx| {
            let id = GridId(crate::hermetic::new_uuid().to_string());
            if let Some(held) = root.app.screen.hold(whole.clone())
                && root
                    .app
                    .screen
                    .commit(held, OnScreen::AddGrid(id.clone()))
                    .is_ok()
            {
                root.app.screen_kept.show(campaign, &id);
            }
            cx.notify();
        }));
    let grid = shown.grid_key();
    let name = shown.grid.name.clone();
    let last = shown.grids.len() == 1;
    let rename_grid = grid.clone();
    let more = kit::MenuButton::new(
        "screen-grid-more",
        kit::Button::quiet("screen-grid-more-button", icons::EXPAND)
            .plain()
            .name(format!("More for grid “{name}”"))
            .hint(format!("More for grid “{name}”")),
    )
    .item(
        kit::MenuItem::new("Rename").on_click(cx.listener(move |root, _, _, cx| {
            open_rename(root, rename_grid.clone());
            cx.notify();
        })),
    )
    .item({
        let grid = grid.clone();
        kit::MenuItem::new("Remove grid")
            .destructive()
            .blocked(last.then_some("A DM screen has at least one grid."))
            .on_click(cx.listener(move |root, _, _, cx| {
                if let Some(held) = root.app.screen.hold(grid.clone()) {
                    let _ = root.app.screen.commit(held, OnGrid::Remove);
                }
                cx.notify();
            }))
    });
    let left = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(S)
        .min_w_0()
        .child(tabs)
        .child(add_grid)
        .child(more)
        .into_any_element();
    let mut add_tile = kit::MenuButton::new(
        "screen-add-tile",
        kit::Button::secondary("screen-add-tile-button", "Add tile")
            .icon(icons::ADD)
            .density(Density::Read),
    );
    for make in ADDABLE {
        let title = make().spec().title;
        let grid = grid.clone();
        add_tile = add_tile.item(kit::MenuItem::new(title).on_click(cx.listener(
            move |root, _, _, cx| {
                add(root, &grid, make(), cx);
            },
        )));
    }
    let height = screen::settings(&root.app.screen_kept).row_height;
    let row_height = kit::Stepper::new(
        "screen-row-height",
        "Row height",
        i64::from(height.get()),
        i64::from(screen::RowHeight::LEAST)..=i64::from(screen::RowHeight::MOST),
    )
    .well(kit::stepper::well_for(window, 3))
    // − and + move by the row height's step; a typed height is taken whole, fitted to the step.
    .step(i64::from(screen::RowHeight::STEP))
    .on_enter_or_leave()
    .on_change(cx.listener(move |root, value: &i64, _, cx| {
        root.app
            .screen_kept
            .keep_row_height(screen::RowHeight::new(*value));
        cx.notify();
    }));
    let done = kit::Button::primary("screen-arrange-done", "Done")
        .key("Enter")
        .density(Density::Read)
        .on_click(cx.listener(|root, _, _, cx| go(root, Move::Done, cx)));
    let right = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(S)
        .flex_none()
        .child(add_tile)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(XS)
                .child(kit::text(Type::Small, colors().muted, "Row height"))
                .child(row_height),
        )
        .child(done)
        .into_any_element();
    (left, right)
}

/// `Add tile`: a tile of `kind` at the grid's first free place, held and committed at once; it
/// comes into view, and its settings open when its kind has any.
fn add(root: &mut SplatRoot, grid: &GridKey, kind: Kind, cx: &mut Context<SplatRoot>) {
    let Some(held) = root.app.screen.hold(grid.clone()) else {
        return;
    };
    let id = TileId(crate::hermetic::new_uuid().to_string());
    let tile = Tile::new(id.clone(), held.was().first_free(kind.spec().default), kind);
    let title = tile.kind.title();
    let written = root.app.screen.commit(held, OnGrid::AddTile(tile));
    if matches!(written, Ok(Committed::Written)) {
        root.pages.screen.arrange.reveal = Some(id.clone());
        if let Some(crate::screen::View::Grid(shown)) = super::view(root)
            && let Some(key) = shown.tile_key(&id)
        {
            settings::open(root, &key, title);
        }
    }
    cx.notify();
}

/// The grid's layer in Arrange, under the tiles: a dot at each free cell's corners. Only the
/// rows in view are painted, each cell asked of the index made once (`occupied`).
pub(super) fn free_cells(geometry: Geometry, occupied: Rc<Occupied>) -> AnyElement {
    let color = colors().faint;
    let dot = f32::from(theme::HAIRLINE_WIDTH) * 2.0;
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let pitch = geometry.row_height + geometry.gap;
            let clip = window.content_mask().bounds;
            let top = f32::from(clip.origin.y - bounds.origin.y).max(0.0);
            let bottom = f32::from(clip.origin.y + clip.size.height - bounds.origin.y)
                .min(f32::from(bounds.size.height));
            if bottom <= top || pitch <= 0.0 {
                return;
            }
            let first = (top / pitch).floor() as u32;
            let last = (bottom / pitch).ceil() as u32;
            for row in first..last {
                for col in 0..screen::COLUMNS {
                    let cell = Cell { col, row };
                    if !occupied.is_free(cell) {
                        continue;
                    }
                    let rect =
                        screen::cell_rect(cell, geometry.column, geometry.row_height, geometry.gap);
                    for (x, y) in [
                        (rect.x, rect.y),
                        (rect.x + rect.width, rect.y),
                        (rect.x, rect.y + rect.height),
                        (rect.x + rect.width, rect.y + rect.height),
                    ] {
                        window.paint_quad(gpui::fill(
                            gpui::Bounds::new(
                                bounds.origin + gpui::point(px(x - dot / 2.0), px(y - dot / 2.0)),
                                gpui::size(px(dot), px(dot)),
                            ),
                            color,
                        ));
                    }
                }
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}

/// The outline of the drag in progress, at whole cells: the accent where the tile can go, the
/// warning colour and `Taken` where another tile is (a move; a resize stops at a tile).
pub(super) fn outline(
    root: &SplatRoot,
    shown: &ShownGrid,
    geometry: Geometry,
) -> Option<AnyElement> {
    let drag = root.app.screen_mode.drag()?;
    let c = colors();
    let free = shown.grid.is_free(drag.to(), Some(drag.key().tile()));
    let rect = geometry.rect(drag.to());
    let color = if free { c.accent } else { c.result.warning };
    Some(
        kit::target(
            div()
                .absolute()
                .left(px(rect.x))
                .top(px(rect.y))
                .w(px(rect.width))
                .h(px(rect.height))
                .border(theme::FOCUS_WIDTH)
                .border_color(color)
                .rounded(theme::RADIUS_CONTROL)
                .flex()
                .items_center()
                .justify_center()
                // `Taken` on its own ground, so the tile under it does not show through its word.
                .when(!free, |outline| {
                    outline.child(
                        div()
                            .px(S)
                            .py(XS)
                            .rounded(theme::RADIUS_CONTROL)
                            .bg(c.raised)
                            .child(kit::text(Type::Small, c.result.warning, "Taken")),
                    )
                }),
            if free {
                "drag outline"
            } else {
                "drag outline taken"
            },
        )
        .into_any_element(),
    )
}

/// While a drag goes on, the window's pointer: the outline follows it over any tile, and its
/// release ends the drag (the tile goes there, or back when the cells are taken). Nothing listens
/// while no drag is held.
pub(super) fn follow_drag(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    root.app.screen_mode.drag()?;
    let geometry = root.pages.screen.arrange.geometry.clone();
    let entity = cx.entity().downgrade();
    Some(
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let (moved, released) = (entity.clone(), entity.clone());
                let geometry = geometry.clone();
                window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, _, cx| {
                    if phase == gpui::DispatchPhase::Bubble {
                        let cell = geometry.get().cell(event.position);
                        let _ = moved.update(cx, |root, cx| go(root, Move::Over { cell }, cx));
                    }
                });
                window.on_mouse_event(move |event: &gpui::MouseUpEvent, phase, _, cx| {
                    if phase == gpui::DispatchPhase::Bubble && event.button == MouseButton::Left {
                        let _ = released.update(cx, |root, cx| go(root, Move::Release, cx));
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
pub(super) fn measure_grid(geometry: Geometry, root: &SplatRoot) -> AnyElement {
    let kept = root.pages.screen.arrange.geometry.clone();
    canvas(
        move |bounds, _, _| {
            kept.set(Geometry {
                origin: bounds.origin,
                ..geometry
            });
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}

/// A press on tile `key` that starts a drag (`resize`: its corner handle): the tile is held as
/// it is now, and the mode owns the hold until the release.
fn grab(
    key: &TileKey,
    resize: bool,
    root: &SplatRoot,
    cx: &mut Context<SplatRoot>,
) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut gpui::App) + 'static {
    let geometry = root.pages.screen.arrange.geometry.clone();
    let key = key.clone();
    cx.listener(move |root, event: &gpui::MouseDownEvent, _, cx| {
        let cell = geometry.get().cell(event.position);
        if let Some(held) = root.app.screen.hold(key.clone()) {
            go(
                root,
                Move::Grab {
                    held: Box::new(held),
                    resize,
                    cell,
                },
                cx,
            );
        }
        cx.stop_propagation();
    })
}

/// A tile's body in Arrange: its stand-in, one muted `Small` line of its kind and settings,
/// which a press moves.
pub(super) fn stand_in(
    root: &SplatRoot,
    key: &TileKey,
    tile: &Tile,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let name = format!("{}-{}", key.grid().0, key.tile().0);
    let body = div()
        .id(ElementId::Name(format!("screen-move-{name}").into()))
        .size_full()
        .cursor_grab()
        .child(kit::text(Type::Small, colors().muted, tile.kind.summary()))
        .on_mouse_down(MouseButton::Left, grab(key, false, root, cx));
    kit::target(body, format!("move {}", tile.kind.title())).into_any_element()
}

/// A tile's parts in Arrange, over its box: the frame and the corner handle that starts a new
/// span.
pub(super) fn tile_layer(
    root: &SplatRoot,
    key: &TileKey,
    tile: &Tile,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let c = colors();
    let name = format!("{}-{}", key.grid().0, key.tile().0);
    let title = tile.kind.title();
    let frame = div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bottom_0()
        .border(theme::HAIRLINE_WIDTH)
        .border_color(c.rule)
        .rounded(theme::RADIUS_CONTROL);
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
        .child(kit::icon(icons::DRAG, Type::Small, c.muted))
        .on_mouse_down(MouseButton::Left, grab(key, true, root, cx));
    vec![
        frame.into_any_element(),
        kit::target(handle, format!("resize {title}")).into_any_element(),
    ]
}

/// A tile's title line actions in Arrange: `Settings` when its kind has any, and `Remove`.
pub(super) fn tile_actions(
    key: &TileKey,
    tile: &Tile,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let name = format!("{}-{}", key.grid().0, key.tile().0);
    let title = tile.kind.title();
    let mut actions = Vec::new();
    if super::tiles::Draft::of(&tile.kind).is_some() {
        let (key, title) = (key.clone(), title.clone());
        actions.push(
            kit::IconButton::new(
                ElementId::Name(format!("screen-settings-{name}").into()),
                icons::SETTINGS,
                format!("Settings of “{title}”"),
            )
            .on_click(cx.listener(move |root, _, _, cx| {
                settings::open(root, &key, title.clone());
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
            format!("Remove “{title}”"),
        )
        .on_click(cx.listener(move |root, _, _, cx| on_tile(root, &key, OnTile::Remove, cx)))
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
    cx: &mut Context<SplatRoot>,
) -> bool {
    match (key, shift) {
        ("enter", false) => {
            go(root, Move::Done, cx);
            return true;
        }
        ("escape", false) => {
            go(root, Move::Escape, cx);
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
        on_tile(root, tile_key, act, cx);
    }
    true
}

/// Open `Rename` for the grid `grid` names: its hold, with its name as the words.
fn open_rename(root: &mut SplatRoot, grid: GridKey) {
    if let Some(pending) = root
        .app
        .screen
        .pending(grid, |grid| Some(grid.name.clone()))
    {
        root.pages.screen.arrange.rename = Some(RenameOpen {
            pending,
            refused: None,
        });
        root.pages.screen.arrange.rename_focus = true;
    }
}

/// `Rename`: the words go to the one commit; the dialog closes when they were written (or
/// changed nothing), and stays open with why when they were refused (a blank name, a grid that
/// changed or went).
fn save_rename(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) {
    let Some(open) = root.pages.screen.arrange.rename.as_mut() else {
        return;
    };
    let name = open.pending.draft().clone();
    match root
        .app
        .screen
        .commit_pending(&mut open.pending, OnGrid::Rename(name))
    {
        Ok(_) => root.pages.screen.arrange.rename = None,
        Err(reason) => open.refused = Some(reason),
    }
    cx.notify();
}

/// `Rename` of a grid: a small dialog with its name.
pub(super) fn rename_dialog(
    root: &mut SplatRoot,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let open = root.pages.screen.arrange.rename.as_ref()?;
    let words = open.pending.draft().clone();
    let (refused, here) = (open.refused.clone(), open.pending.target_here());
    let focus = std::mem::take(&mut root.pages.screen.arrange.rename_focus);
    let entity = cx.entity().downgrade();
    let on_enter = entity.clone();
    let enter = move |_: &mut Window, cx: &mut gpui::App| {
        let _ = on_enter.update(cx, save_rename);
    };
    let mut dialog = kit::Dialog::new("screen-rename-grid", "Rename grid").child(kit::field(
        "Name",
        None,
        None,
        kit::TextField::new("screen-rename-name", words)
            .name("Name")
            .focus_selected(focus)
            .on_change(cx.listener(|root, words: &str, _, cx| {
                if let Some(open) = &mut root.pages.screen.arrange.rename {
                    *open.pending.draft_mut() = words.to_owned();
                    open.refused = None;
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
                kit::Button::secondary("screen-rename-cancel", "Cancel").on_click(cx.listener(
                    |root, _, _, cx| {
                        root.pages.screen.arrange.rename = None;
                        cx.notify();
                    },
                )),
            )
            .action(
                kit::Button::primary("screen-rename-save", "Rename")
                    .blocked((!here).then_some("This grid is no longer in DM screen.json."))
                    .on_click(cx.listener(|root, _, _, cx| save_rename(root, cx))),
            )
            .on_escape(move |_, cx| {
                let _ = entity.update(cx, |root, cx| {
                    root.pages.screen.arrange.rename = None;
                    cx.notify();
                });
            })
            .into_any_element(),
    )
}
