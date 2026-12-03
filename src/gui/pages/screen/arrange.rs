//! Arrange mode (`docs/design-system.md`, Play and Arrange): what the page draws and takes while
//! `screen::Mode` is Arrange. Every act goes through the one write (`DmScreen::arrange`), so
//! each leaves its result with `Undo` in the page's footer.
//!
//! - The band: the grids as tabs, `Add grid` and the shown grid's `⋯` (`Rename`, `Remove grid`)
//!   at the left; `Add tile`, `Row height` and `Done` at the right.
//! - Each tile: a hairline frame, its content inert at the disabled opacity, `Settings` (when its
//!   kind has any) and `Remove` at its title line's end, a cover over its body that starts a move,
//!   and a 24 px handle at its bottom right corner that starts a new span.
//! - The grid: a faint dot at each free cell's corners, and while a drag goes on, an outline at
//!   whole cells: the accent where the tile can go, the warning colour and `Taken` where another
//!   tile is. The mode holds the drag (`screen::Drag`); a release makes the one change it gives.
//! - The keys: with a tile holding the keyboard, the arrows move it a cell, Shift with an arrow
//!   changes its span, Delete removes it; Enter and Escape are `Done`.
use super::{settings, tile};
use crate::gui::theme::{self, Density, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{
    self, Arrange, Change, GridId, Kind, Move, Place, Rect, ShownGrid, Span, Tile, TileId, TileKey,
};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Pixels, Point, Styled, Window, canvas, div, prelude::*, px,
};
use std::cell::Cell;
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
    fn cell(&self, at: Point<Pixels>) -> (u16, u32) {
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

/// The page's Arrange state that is GPUI's: the grid's geometry as last laid out, the rename
/// dialog's words, and a tile to bring into view.
#[derive(Default)]
pub(crate) struct State {
    pub(crate) geometry: Rc<Cell<Geometry>>,
    pub(crate) rename: Option<(GridId, String)>,
    /// The rename field takes the keyboard with its words selected, in the frame it opens.
    pub(crate) rename_focus: bool,
    pub(crate) reveal: Option<TileId>,
}

/// Make an arrange act on the grid shown; a new tile comes into view.
fn act(root: &mut SplatRoot, act: Arrange, cx: &mut Context<SplatRoot>) {
    let added = match &act {
        Arrange::Tiles {
            change: Change::Add(tile),
            ..
        } => Some(tile.id.clone()),
        _ => None,
    };
    if root.app.screen.arrange(act).is_ok() {
        root.pages.screen.arrange.reveal = added;
    }
    cx.notify();
}

/// A move of the mode over the grid shown, and the change a release gives.
fn go(root: &mut SplatRoot, to: Move, cx: &mut Context<SplatRoot>) {
    let Some(crate::screen::View::Grid(shown)) = super::view(root) else {
        return;
    };
    if let Some(change) = root.app.screen_mode.go(to, false, &shown.grid) {
        act(
            root,
            Arrange::Tiles {
                grid: shown.grid.id.clone(),
                change,
            },
            cx,
        );
    }
    cx.notify();
}

/// The band's right end in Play: `Arrange`, blocked while the grid is stacked.
pub(super) fn arrange_button(stacked: bool, cx: &mut Context<SplatRoot>) -> AnyElement {
    kit::Button::quiet("screen-arrange", "Arrange")
        .density(Density::Read)
        .blocked(stacked.then_some(STACKED))
        .on_click(cx.listener(|root, _, _, cx| {
            if let Some(crate::screen::View::Grid(shown)) = super::view(root) {
                root.app.screen_mode.go(Move::Arrange, false, &shown.grid);
            }
            cx.notify();
        }))
        .into_any_element()
}

/// The band in Arrange: its left end (the grids) and its right end (add, row height, done).
pub(super) fn band(
    root: &mut SplatRoot,
    shown: &ShownGrid,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, AnyElement) {
    let names: Vec<String> = shown.grids.iter().map(|(_, name)| name.clone()).collect();
    let ids: Vec<GridId> = shown.grids.iter().map(|(id, _)| id.clone()).collect();
    let campaign = shown.campaign;
    let tabs = kit::Segmented::new("screen-grid-tabs", names, shown.at)
        .small()
        .on_select(cx.listener(move |root, at: &usize, _, cx| {
            if let Some(id) = ids.get(*at) {
                root.app.screen_kept.show(campaign, id);
            }
            cx.notify();
        }));
    let add_grid = kit::Button::quiet("screen-add-grid", "Add grid")
        .icon(icons::ADD)
        .density(Density::Read)
        .on_click(cx.listener(move |root, _, _, cx| {
            let id = GridId(crate::hermetic::new_uuid().to_string());
            act(root, Arrange::AddGrid { id: id.clone() }, cx);
            root.app.screen_kept.show(campaign, &id);
        }));
    let grid = shown.grid.id.clone();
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
            root.pages.screen.arrange.rename = Some((rename_grid.clone(), name.clone()));
            root.pages.screen.arrange.rename_focus = true;
            cx.notify();
        })),
    )
    .item(
        kit::MenuItem::new("Remove grid")
            .destructive()
            .blocked(last.then_some("A DM screen has at least one grid."))
            .on_click(cx.listener(move |root, _, _, cx| {
                act(root, Arrange::RemoveGrid { grid: grid.clone() }, cx);
            })),
    );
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
    let grid = shown.grid.id.clone();
    let mut add_tile = kit::MenuButton::new(
        "screen-add-tile",
        kit::Button::secondary("screen-add-tile-button", "Add tile")
            .icon(icons::ADD)
            .density(Density::Read),
    );
    for make in ADDABLE {
        let kind = make();
        let title = kind.spec().title;
        let grid = grid.clone();
        add_tile = add_tile.item(kit::MenuItem::new(title).on_click(cx.listener(
            move |root, _, _, cx| {
                let kind = make();
                let Some(crate::screen::View::Grid(shown)) = super::view(root) else {
                    return;
                };
                let tile = Tile::new(
                    TileId(crate::hermetic::new_uuid().to_string()),
                    shown.grid.first_free(kind.spec().default),
                    kind,
                );
                act(
                    root,
                    Arrange::Tiles {
                        grid: grid.clone(),
                        change: Change::Add(tile.clone()),
                    },
                    cx,
                );
                // Its settings open when its kind has any.
                if let Some(crate::screen::View::Grid(shown)) = super::view(root)
                    && let Some((key, _)) = shown
                        .tiles()
                        .into_iter()
                        .find(|(_, shown)| shown.id == tile.id)
                {
                    settings::open(root, &key, tile.kind.title());
                }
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
    .on_change(cx.listener(move |root, value: &i64, _, cx| {
        // The stepper moves by one; the row height moves by its step of 4.
        let now = screen::settings(&root.app.screen_kept).row_height;
        let next = now.stepped(*value > i64::from(now.get()));
        root.app.screen_kept.keep_row_height(next);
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

/// The grid's layer in Arrange, under the tiles: a dot at each free cell's corners, over
/// `rows` rows. Painted at once, with no element for each dot.
pub(super) fn free_cells(shown: &ShownGrid, geometry: Geometry, rows: u32) -> AnyElement {
    let mut corners = Vec::new();
    for row in 0..rows {
        for col in 0..screen::COLUMNS {
            let cell = Place::new(col, row, Span { cols: 1, rows: 1 }).expect("a cell");
            if !shown.grid.is_free(cell, None) {
                continue;
            }
            let rect = geometry.rect(cell);
            for (x, y) in [
                (rect.x, rect.y),
                (rect.x + rect.width, rect.y),
                (rect.x, rect.y + rect.height),
                (rect.x + rect.width, rect.y + rect.height),
            ] {
                corners.push((x, y));
            }
        }
    }
    let color = colors().faint;
    let dot = f32::from(theme::HAIRLINE_WIDTH) * 2.0;
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            for (x, y) in &corners {
                window.paint_quad(gpui::fill(
                    gpui::Bounds::new(
                        bounds.origin + gpui::point(px(*x - dot / 2.0), px(*y - dot / 2.0)),
                        gpui::size(px(dot), px(dot)),
                    ),
                    color,
                ));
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
/// warning colour and `Taken` where another tile is.
pub(super) fn outline(
    root: &SplatRoot,
    shown: &ShownGrid,
    geometry: Geometry,
) -> Option<AnyElement> {
    let drag = root.app.screen_mode.drag()?;
    let c = colors();
    let free = shown.grid.is_free(drag.to, Some(&drag.tile));
    let rect = geometry.rect(drag.to);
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

/// While a drag goes on, the window's pointer: the outline follows it over any tile (the tiles'
/// covers take the pointer from the grid), and its release ends the drag (the tile goes there,
/// or back when the cells are taken). Nothing listens while no drag is held.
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

/// A tile's parts in Arrange, over its box: the frame, the cover over its body that starts a
/// move, and the corner handle that starts a new span.
pub(super) fn tile_layer(
    root: &SplatRoot,
    key: &TileKey,
    tile: &Tile,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let c = colors();
    let geometry = root.pages.screen.arrange.geometry.clone();
    let name = format!("{}-{}", key.grid().0, key.tile().0);
    let title = tile.kind.title();
    let grab = |resize: bool| {
        let (geometry, id, from) = (geometry.clone(), tile.id.clone(), tile.place);
        cx.listener(move |root, event: &gpui::MouseDownEvent, _, cx| {
            let cell = geometry.get().cell(event.position);
            go(
                root,
                Move::Grab {
                    tile: id.clone(),
                    from,
                    resize,
                    cell,
                },
                cx,
            );
            cx.stop_propagation();
        })
    };
    let frame = div()
        .absolute()
        .top(-XS)
        .left(-XS)
        .right(-XS)
        .bottom(-XS)
        .border(theme::HAIRLINE_WIDTH)
        .border_color(c.rule)
        .rounded(theme::RADIUS_CONTROL);
    // The body under the title line: a press there starts a move, and no press reaches the
    // content.
    let cover = div()
        .id(ElementId::Name(format!("screen-move-{name}").into()))
        .absolute()
        .top(tile::header_height())
        .left_0()
        .right_0()
        .bottom_0()
        .cursor_grab()
        .occlude()
        .on_mouse_down(MouseButton::Left, grab(false));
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
        .on_mouse_down(MouseButton::Left, grab(true));
    vec![
        frame.into_any_element(),
        kit::target(cover, format!("move {title}")).into_any_element(),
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
    let (grid, id) = (key.grid().clone(), tile.id.clone());
    actions.push(
        kit::IconButton::new(
            ElementId::Name(format!("screen-remove-{name}").into()),
            icons::CLOSE,
            format!("Remove “{title}”"),
        )
        .on_click(cx.listener(move |root, _, _, cx| {
            act(
                root,
                Arrange::Tiles {
                    grid: grid.clone(),
                    change: Change::Remove(id.clone()),
                },
                cx,
            );
        }))
        .into_any_element(),
    );
    actions
}

/// A key in Arrange. Enter and Escape end it; with a tile holding the keyboard the arrows move
/// it a cell, Shift with an arrow changes its span, and Delete removes it. A move or a span that
/// is not free does nothing.
pub(super) fn key(
    root: &mut SplatRoot,
    shown: &ShownGrid,
    held: Option<&Tile>,
    key: &str,
    shift: bool,
    cx: &mut Context<SplatRoot>,
) -> bool {
    if !shift && matches!(key, "enter" | "escape") {
        go(root, Move::Done, cx);
        return true;
    }
    let Some(tile) = held else {
        return false;
    };
    let grid = shown.grid.id.clone();
    let place = tile.place;
    let span = place.span();
    let change = |to: Option<Place>| {
        to.map(|to| Change::Place {
            tile: tile.id.clone(),
            to,
        })
    };
    let (col, row) = (place.col(), place.row());
    let change = match (key, shift) {
        ("delete", false) => Some(Change::Remove(tile.id.clone())),
        ("left", false) => change(
            col.checked_sub(1)
                .and_then(|col| Place::new(col, row, span)),
        ),
        ("right", false) => change(Place::new(col + 1, row, span)),
        ("up", false) => change(
            row.checked_sub(1)
                .and_then(|row| Place::new(col, row, span)),
        ),
        ("down", false) => change(Place::new(col, row + 1, span)),
        ("left", true) => change(
            span.cols
                .checked_sub(1)
                .and_then(|cols| Place::new(col, row, Span { cols, ..span })),
        ),
        ("right", true) => change(Place::new(
            col,
            row,
            Span {
                cols: span.cols + 1,
                ..span
            },
        )),
        ("up", true) => change(
            span.rows
                .checked_sub(1)
                .and_then(|rows| Place::new(col, row, Span { rows, ..span })),
        ),
        ("down", true) => change(Place::new(
            col,
            row,
            Span {
                rows: span.rows + 1,
                ..span
            },
        )),
        _ => return false,
    };
    if let Some(change) = change {
        // A place that is not free, or under the least span, is refused and changes nothing.
        let _ = root.app.screen.arrange(Arrange::Tiles { grid, change });
        cx.notify();
    }
    true
}

/// `Rename` of a grid: a small dialog with its name.
pub(super) fn rename_dialog(
    root: &mut SplatRoot,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let (grid, words) = root.pages.screen.arrange.rename.clone()?;
    let focus = std::mem::take(&mut root.pages.screen.arrange.rename_focus);
    let entity = cx.entity().downgrade();
    let on_enter = entity.clone();
    let save = {
        let grid = grid.clone();
        move |root: &mut SplatRoot, cx: &mut Context<SplatRoot>| {
            if let Some((_, name)) = root.pages.screen.arrange.rename.take() {
                act(
                    root,
                    Arrange::RenameGrid {
                        grid: grid.clone(),
                        name,
                    },
                    cx,
                );
            }
            cx.notify();
        }
    };
    let enter = save.clone();
    let enter = move |_: &mut Window, cx: &mut gpui::App| {
        let _ = on_enter.update(cx, |root, cx| enter(root, cx));
    };
    Some(
        kit::Dialog::new("screen-rename-grid", "Rename grid")
            .child(kit::field(
                "Name",
                None,
                None,
                kit::TextField::new("screen-rename-name", words)
                    .name("Name")
                    .focus_selected(focus)
                    .on_change(cx.listener(|root, words: &str, _, cx| {
                        if let Some((_, name)) = &mut root.pages.screen.arrange.rename {
                            *name = words.to_owned();
                        }
                        cx.notify();
                    }))
                    .on_enter(enter),
            ))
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
                    .on_click(cx.listener(move |root, _, _, cx| save(root, cx))),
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
