//! Arrange: the DM moves, resizes, swaps, adds and removes the tiles of a grid.
use super::settings::{self, Field, SettingsKind};
use super::{GAP, Gauge, Titles, acts_on, on_grid, tabs};
use crate::gui::theme::{self, Density, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{self, Grid, Kind, Place, Rect, ShownGrid, Span, TabKey, Tile, TileKey, Title};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels,
    Point, SharedString, Styled, Window, div, px,
};
use std::cell::Cell;
use std::rc::Rc;

/// The kinds that `Add tile` and `Add tab` offer.
pub(super) fn addable() -> [Kind; 9] {
    [
        Kind::Party,
        Kind::Encounters,
        Kind::Run,
        Kind::QuickActions(Vec::new()),
        Kind::Due,
        Kind::CurrentScene,
        Kind::Rolls,
        Kind::Section(screen::Section {
            target: screen::Target::ThisSession,
            heading: crate::sessions::WHAT_HAPPENED.to_owned(),
        }),
        Kind::Lookup,
    ]
}

/// A tile that the pointer moves or resizes: where it was, and where it would go.
pub(super) struct Drag {
    pub(super) key: TileKey,
    from: Place,
    to: Place,
    resize: bool,
    /// The cell of the tile that the pointer took.
    grabbed: (i64, i64),
}

impl Drag {
    /// The one tile that a move would change places with.
    fn swaps<'a>(&self, grid: &'a Grid) -> Option<&'a Tile> {
        let tile = grid.tile(&self.key.tile)?;
        let mut others = in_the_way(grid, &self.key.tile, self.to);
        let other = others
            .next()
            .filter(|_| !self.resize && others.next().is_none())?;
        (tile.fits(other.place) && other.fits(self.from)).then_some(other)
    }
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
    /// Where the last frame drew the grid, and its scroll offset then.
    drawn: Rc<Cell<(Point<Pixels>, Point<Pixels>)>>,
    pub(super) scroll: gpui::ScrollHandle,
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
}

/// Lookup and Trackers wait while the DM arranges: the guidance offers to end Arrange.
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
    let words = kit::text::one_line(Type::Small, colors().muted, words.to_owned());
    let line = kit::h_flex().gap(S).min_h(Density::Read.control());
    let bar = kit::v_flex()
        .flex_none()
        .min_h(root.pages.screen.play_height.get())
        .pb(S)
        .child(line.child(words).children(action))
        .child(kit::rule());
    Some(bar.into_any_element())
}

/// Begin or end Arrange.
pub(super) fn set(root: &mut SplatRoot, on: bool, window: &Window, cx: &mut Context<SplatRoot>) {
    let state = &mut root.pages.screen;
    if state.arranging == on || (on && root.app.screen.screen().is_err()) {
        return;
    }
    state.form = None;
    state.arranging = on;
    super::tiles_hidden(root);
    root.place_lookup(window, cx);
    cx.notify();
}

pub(super) fn arrange_button(temporary: bool, cx: &mut Context<SplatRoot>) -> AnyElement {
    kit::Button::quiet("screen-arrange", "Arrange")
        .blocked(temporary.then_some(super::ARRANGE_WAITS))
        .density(Density::Read)
        .on_click(cx.listener(|root, _, window, cx| set(root, true, window, cx)))
        .into_any_element()
}

/// The band's left and right ends, and whether each needs a row of its own.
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
        .on_select(kit::on_edit(cx, move |root, at: &usize| {
            super::show_grid(root, campaign, &ids[*at]);
        }));
    let add_grid = kit::Button::quiet("screen-add-grid", "Add grid")
        .icon(icons::ADD)
        .density(Density::Read)
        .on_click(on_grid(cx, grid, true, move |root, window, cx| {
            let added = root.app.screen.add_grid();
            if let Some(id) = super::taken(root, added) {
                super::show_grid(root, campaign, &id);
                settings::open(root, Field::Name(id), false, window, cx);
                if let Some(form) = &mut root.pages.screen.form {
                    form.added = true;
                }
            }
        }));
    let (renamed, removed) = (grid.clone(), grid.clone());
    let last = shown.grids.len() == 1;
    let about = format!("grid “{}”", shown.label());
    let more = kit::MenuButton::more("screen-grid-more", "screen-grid-more-button", &about)
        .undo_in(super::page_scope())
        .item(kit::MenuItem::new("Rename…").on_click(on_grid(
            cx,
            grid,
            true,
            move |root, window, cx| {
                settings::open(root, Field::Name(renamed.clone()), false, window, cx);
            },
        )))
        .item(
            kit::MenuItem::new("Remove grid")
                .removal()
                .blocked(last.then_some("A DM screen has at least one grid."))
                .on_click(on_grid(cx, grid, true, move |root, _, _| {
                    let result = root.app.screen.remove_grid(&removed);
                    super::taken(root, result);
                })),
        );
    let trigger = kit::Button::secondary("screen-add-tile-button", "Add tile")
        .icon(icons::ADD)
        .density(Density::Read);
    let add_width = trigger.width(window);
    let add_tile = kit::MenuButton::new("screen-add-tile", trigger)
        .match_width()
        .undo_in(super::page_scope());
    let empty = grid.clone();
    let new_tile = tabs::Destination::NewTile(grid.clone());
    let add_tile = tabs::catalog(add_tile, new_tile, None, shown.grid.has_lookup(), cx).item(
        kit::MenuItem::new(Tile::EMPTY_TITLE)
            .detail(Tile::EMPTY_ABOUT)
            .on_click(on_grid(cx, grid, true, move |root, window, cx| {
                add(root, &empty, None, window, cx);
            })),
    );
    let height = super::fit_rows(root, Some(&shown.grid), window);
    let well = kit::stepper::well_for(window, 3);
    let range = i64::from(screen::RowHeight::LEAST)..=i64::from(screen::RowHeight::MOST);
    let row_height = kit::Stepper::new(
        "screen-row-height",
        "Row height",
        height.get().into(),
        range,
    )
    .well(well)
    .step(i64::from(screen::RowHeight::STEP))
    .on_enter_or_leave(kit::on_edit(cx, |root, value: &i64| {
        root.app.screen_kept.row_height = Some(screen::RowHeight::new(*value).get());
    }));
    let narrow = grid_width < theme::LIST_MEASURE;
    let automatic = if narrow { "Auto" } else { "Automatic" };
    let automatic = kit::Button::quiet("screen-row-auto", automatic)
        .name("Automatic")
        .density(Density::Read)
        .selected(root.app.screen_kept.row_height.is_none())
        .hint("Fit row height to the window for all campaigns on this computer")
        .on_click(kit::clicked(cx, |root| {
            root.app.screen_kept.row_height = None
        }));
    let mut done = kit::Button::primary("screen-arrange-done", "Done").density(Density::Read);
    if grid_width >= px(screen::MIN_GRID_WIDTH) {
        done = done.key("Enter");
    }
    let done = done.on_click(cx.listener(|root, _, window, cx| set(root, false, window, cx)));
    // Everything in the band but the names.
    let fixed = add_grid.width(window)
        + add_width
        + automatic.width(window)
        + done.width(window)
        + kit::IconButton::SIZE * 3.0
        + well
        + kit::measure::width(window, Type::Small, "Row height")
        + kit::measure::width(window, Type::Small, "px")
        + S * 6.0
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
    let row = || kit::h_flex().h(Density::Read.row()).gap(S);
    let left = row()
        .w_full()
        .min_w_0()
        .child(div().min_w_0().child(names))
        .child(add_grid)
        .child(more);
    let row_height = kit::h_flex()
        .gap(XS)
        .child(kit::secondary_text("Row height"))
        .child(row_height)
        .child(kit::secondary_text("px"));
    let right = row()
        .flex_none()
        .child(add_tile)
        .child(row_height)
        .child(automatic)
        .child(done);
    (left.into_any_element(), right.into_any_element(), split)
}

/// Add a tile of this kind, or an empty one. A kind with settings asks for them first.
pub(super) fn add(
    root: &mut SplatRoot,
    grid: &str,
    kind: Option<Kind>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    match kind.as_ref().and_then(SettingsKind::of) {
        Some(SettingsKind::Section) => {
            settings::open(root, Field::NewSection(grid.to_owned()), true, window, cx);
        }
        Some(SettingsKind::QuickActions) => {
            settings::open(root, Field::NewQuick(grid.to_owned()), false, window, cx);
        }
        None => match add_to_free_space(root, grid, kind) {
            Ok(key) => focus(root, &key, window, cx),
            Err(why) => root.app.screen.acts.refuse(why),
        },
    }
    cx.notify();
}

pub(super) fn add_to_free_space(
    root: &mut SplatRoot,
    grid: &str,
    kind: Option<Kind>,
) -> Result<TileKey, String> {
    let span = kind
        .as_ref()
        .map_or(Span { cols: 4, rows: 6 }, |kind| kind.spec().default);
    let screen = root.app.screen.screen().map_err(|why| why.headline())?;
    let held = screen
        .grid(grid)
        .ok_or("This grid is no longer in DM screen.json.")?;
    let tile = Tile::of(held.first_free(span), kind);
    let key = TileKey {
        grid: grid.to_owned(),
        tile: tile.id.clone(),
    };
    root.app.screen.add_tile(grid, tile)?;
    root.pages.screen.grid(grid).reveal = Some(key.tile.clone());
    Ok(key)
}

/// Give a tile the keyboard, and bring it into view.
pub(super) fn focus(root: &mut SplatRoot, key: &TileKey, window: &mut Window, cx: &mut gpui::App) {
    let focus = root.pages.screen.tile(key, cx).focus.clone();
    window.focus(&focus, cx);
    root.pages.screen.arrange.hint = None;
    root.pages.screen.grid(&key.grid).reveal = Some(key.tile.clone());
}

fn minimum_size(subject: &str, least: Span) -> String {
    let columns = crate::design::count(usize::from(least.cols), "column", "columns");
    let rows = crate::design::count(least.rows as usize, "row", "rows");
    format!("{subject} needs at least {columns} and {rows}.")
}

/// Move or resize a tile to `to`, or say why it cannot go there.
fn place(
    root: &mut SplatRoot,
    key: &TileKey,
    to: Option<Place>,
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
        Some(to) => match in_the_way(&shown.grid, &key.tile, to).next() {
            Some(other) => Err(format!("Taken by “{}”.", titles[&other.id])),
            None => Ok(to),
        },
    };
    match to {
        Err(why) => root.pages.screen.arrange.hint = Some(Hint::Layout(why)),
        Ok(to) => {
            let result = root.app.screen.place_tile(key, to);
            if super::taken(root, result).is_some() {
                focus(root, key, window, cx);
            }
        }
    }
    cx.notify();
}

fn swap(root: &mut SplatRoot, shown: &ShownGrid, a: &str, b: &str) {
    let titles = super::destinations(root, &shown.grid);
    let words = format!("“{}” and “{}”", titles[a], titles[b]);
    let result = root
        .app
        .screen
        .swap_tiles(&shown.key(a), &shown.key(b), words);
    if super::taken(root, result).is_some() {
        root.pages.screen.grid(&shown.grid.id).reveal = Some(a.to_owned());
    }
}

fn remove(root: &mut SplatRoot, key: &TileKey, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let Some(shown) = super::shown(root) else {
        return;
    };
    let mut tiles: Vec<_> = shown.tiles().into_iter().map(|(key, _)| key).collect();
    let at = tiles.iter().position(|tile| tile == key).unwrap_or(0);
    let result = root.app.screen.remove_tile(key);
    if super::taken(root, result).is_some() {
        tiles.retain(|tile| tile != key);
        match tiles.get(at).or(tiles.last()) {
            Some(next) => focus(root, next, window, cx),
            None => window.focus(&root.focus, cx),
        }
    }
    cx.notify();
}

/// The cells in Arrange: the tiles, a dot where a free cell meets a gap, and the drag's outline.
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

/// A box `XS` outside `rect`, so that the words inside keep the tile's text edge.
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

/// Where the dragged tile would go, and the tile that is there now.
fn outline(
    root: &SplatRoot,
    shown: &ShownGrid,
    titles: &Titles,
    gauge: Gauge,
) -> Option<AnyElement> {
    let drag = root.pages.screen.arrange.drag.as_ref()?;
    let c = colors();
    let swaps = drag.swaps(&shown.grid);
    let mut others = in_the_way(&shown.grid, &drag.key.tile, drag.to);
    let (words, name) = match (others.next(), others.next()) {
        (Some(one), None) if swaps.is_some() => (
            Some(format!("Swap with “{}”", titles[&one.id])),
            "drag outline swap",
        ),
        (Some(one), None) => (
            Some(format!("Taken by “{}”", titles[&one.id])),
            "drag outline taken",
        ),
        (Some(_), Some(_)) => (Some("Taken".to_owned()), "drag outline taken"),
        (None, _) => (None, "drag outline"),
    };
    let taken = words.is_some() && swaps.is_none();
    let color = if taken { c.result.warning } else { c.accent };
    let mut rect = gauge.rect(drag.to);
    rect.height = super::tile::height(rect.height, true);
    let title = titles.get(&drag.key.tile);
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
        .children(words.map(|words| kit::text::one_line(Type::Small, color, words)));
    Some(kit::target(outline, name).into_any_element())
}

/// A new read can move or remove the dragged tile: then the drag ends.
pub(super) fn drop_stale_drag(root: &mut SplatRoot) {
    let screen = &root.app.screen;
    let drag = &mut root.pages.screen.arrange.drag;
    drag.take_if(|drag| {
        screen
            .tile(&drag.key)
            .is_none_or(|tile| tile.place != drag.from)
    });
}

fn drag_to(root: &mut SplatRoot, at: Point<Pixels>, cx: &mut Context<SplatRoot>) {
    drop_stale_drag(root);
    let state = &mut root.pages.screen.arrange;
    let Some((col, row)) = state.cell(at) else {
        return;
    };
    let Some(drag) = &mut state.drag else { return };
    let screen = root.app.screen.displayed().ok();
    let grid = screen.and_then(|screen| screen.grid(&drag.key.grid));
    let Some((grid, tile)) = grid.and_then(|grid| Some((grid, grid.tile(&drag.key.tile)?))) else {
        return;
    };
    let Place {
        col: left,
        row: top,
        span,
    } = drag.from;
    drag.to = if drag.resize {
        grid.reach(tile, col - i64::from(left) + 1, row - i64::from(top) + 1)
    } else {
        let (col, row) = (col - drag.grabbed.0, row - drag.grabbed.1);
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
    let Some(shown) = super::shown(root).filter(|_| drag.to != drag.from) else {
        return;
    };
    match drag.swaps(&shown.grid) {
        Some(other) => swap(root, &shown, &drag.key.tile, &other.id),
        None => place(root, &drag.key, Some(drag.to), window, cx),
    }
}

/// Follow the pointer wherever it is in the window. A pointer held at an edge pans the grid.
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
        window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, _, cx| {
            if phase == gpui::DispatchPhase::Bubble {
                let _ = moved.update(cx, |root, cx| drag_to(root, event.position, cx));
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
            && let Some(from) = root.app.screen.tile(&key).map(|tile| tile.place)
            && let Some((col, row)) = root.pages.screen.arrange.cell(event.position)
        {
            let focus = root.pages.screen.tile(&key, cx).focus.clone();
            window.focus(&focus, cx);
            root.pages.screen.arrange.hint = None;
            root.pages.screen.arrange.drag = Some(Drag {
                key: key.clone(),
                from,
                to: from,
                resize,
                grabbed: (col - i64::from(from.col), row - i64::from(from.row)),
            });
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

/// The tile's body: the pointer takes the tile there, and nothing in it acts.
pub(super) fn movable(
    key: &TileKey,
    title: &Title,
    content: AnyElement,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let body = div()
        .id(element("move", key))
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

/// The tile's frame, and the handle at its corner that resizes it.
pub(super) fn tile_layer(
    key: &TileKey,
    title: &Title,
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

/// The controls at the end of a tile's title line.
pub(super) fn tile_actions(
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
        actions.push(tabs::add_menu(key, tile, grid.has_lookup(), true, cx));
    }
    let settings =
        active.and_then(|(tab, kind)| Some((tab, SettingsKind::of(kind)?, kind.title())));
    if grid.tiles.len() > 1 || active.is_some() {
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
        if let Some((tab, _)) = active.filter(|_| tile.tabs.len() > 1) {
            menu = tabs::move_items(menu, tab, tile, true, cx);
            menu = menu.item(tabs::remove_item(tab, true, cx));
        }
        if let Some((tab, kind, _)) = settings.as_ref().filter(|_| compact) {
            let item = kit::MenuItem::new(kind.action());
            menu = menu.item(item.on_click(on_settings(tab, *kind, cx)));
        }
        actions.push(menu.undo_in(super::page_scope()).into_any_element());
    }
    if let Some((tab, kind, title)) = settings.filter(|_| !compact) {
        let name = match kind {
            SettingsKind::Section => format!("{} · {title}", kind.action()),
            SettingsKind::QuickActions => kind.action().to_owned(),
        };
        let button = kit::IconButton::new(element("settings", key), icons::SETTINGS, name);
        actions.push(
            button
                .on_click(on_settings(tab, kind, cx))
                .into_any_element(),
        );
    }
    let removed = key.clone();
    let name = format!("Remove tile “{title}”");
    let button = kit::IconButton::new(element("remove", key), icons::REMOVE, name).on_click(
        on_grid(cx, &key.grid, true, move |root, window, cx| {
            remove(root, &removed, window, cx);
        }),
    );
    actions.push(button.into_any_element());
    actions
}

/// The tiles that can change places with `source`.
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
    others
        .filter(|other| other.id != source)
        .map(item)
        .collect()
}

/// A key in Arrange, with the tile that holds the keyboard.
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
            place(root, key_of, to, window, cx);
        }
    }
    true
}
