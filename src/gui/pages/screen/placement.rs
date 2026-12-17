//! Choose a place on a snapshot of the grid. No selection or file changes before confirmation.
use super::{tabs, view_with};
use crate::design::memo::Revision;
use crate::gui::{
    SplatRoot, icons, kit,
    theme::{self, Density, MIN_TARGET, S, Type, XS, colors},
};
use crate::screen::{
    self, Kind, OnGrid, OnTile, Pin, Place, ShownGrid, Span, Tile, TileId, View, resolved::Resolved,
};
use gpui::{
    AnyElement, Context, ElementId, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    Styled, Window, div, prelude::*, relative,
};
use std::cell::Cell;

const SELECT_EXISTING: &str = "Select existing tab";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Side {
    Tab,
    Left,
    Right,
    Top,
    Bottom,
    Free,
}
impl Side {
    fn label(self) -> &'static str {
        match self {
            Self::Tab => "Add tab",
            Self::Left => "Split left",
            Self::Right => "Split right",
            Self::Top => "Split above",
            Self::Bottom => "Split below",
            Self::Free => "New tile",
        }
    }
}
#[derive(Clone)]
struct Zone {
    tile: Option<TileId>,
    side: Side,
    place: Place,
    keep: Option<Place>,
}
impl Zone {
    fn tile<'a>(&self, grid: &'a screen::Grid) -> Option<&'a Tile> {
        grid.tile(self.tile.as_ref()?)
    }

    /// The map, drag and confirmation agree on when a centre selects an existing tab.
    fn existing(
        &self,
        root: &SplatRoot,
        grid: &screen::Grid,
        kind: &Kind,
    ) -> Option<screen::TabId> {
        if self.side != Side::Tab {
            return None;
        }
        let tabs = self.tile(grid)?.tabs();
        let tab = match kind {
            Kind::Entry(pin) => {
                let index = root.app.lookup.index()?;
                let Resolved::One(one) = pin.entry.resolve(&index) else {
                    return None;
                };
                tabs.entry(&index, one)?
            }
            Kind::Section(section) => {
                use crate::sessions::HeadingKey;
                let heading = HeadingKey::of(&section.heading);
                tabs.as_slice().iter().find(|tab| matches!(tab.kind(),
                    Kind::Section(other) if other.target == section.target && HeadingKey::of(&other.heading) == heading
                ))?
            }
            _ => return None,
        };
        Some(tab.id().clone())
    }

    fn centre(&self, map: &Map) -> (i64, i64) {
        let p = self.place;
        (
            i64::from(p.col()) * 2 + i64::from(p.span().cols),
            i64::from(map.row(p.row())) * 2 + i64::from(p.span().rows),
        )
    }
}

/// A split fits the minimum of every existing tab and the incoming body.
fn zones(grid: &screen::Grid, kind: &Kind, arranging: bool) -> Vec<Zone> {
    let mut out = Vec::new();
    if kind.is_lookup() && grid.has_lookup() {
        return out;
    }
    let min = kind.spec().least;
    for t in grid.reading_order() {
        let p = t.place;
        let Span { cols, rows } = p.span();
        if cols < min.cols || rows < min.rows {
            continue;
        }
        let mut add = |side, place, keep| {
            out.push(Zone {
                tile: Some(t.id.clone()),
                side,
                place,
                keep,
            })
        };
        if tabs::too_small(t, min).is_none() {
            add(Side::Tab, p, None);
        }
        if !arranging {
            continue;
        }
        // On load, an overlap can push a tile below the last legal starting row.
        // Offer a split only when both new places can be saved.
        let mut split = |side, new, old| {
            if let (Some(new), Some(old)) = (new, old) {
                add(side, new, Some(old));
            }
        };
        let least = t.tabs().least();
        if cols >= min.cols + least.cols {
            let take = (cols / 2).clamp(min.cols, cols - least.cols);
            let part = |offset, cols| Place::new(p.col() + offset, p.row(), Span { cols, rows });
            split(Side::Left, part(0, take), part(take, cols - take));
            split(Side::Right, part(cols - take, take), part(0, cols - take));
        }
        if rows >= min.rows + least.rows {
            let take = (rows / 2).clamp(min.rows, rows - least.rows);
            let part = |offset, rows| Place::new(p.col(), p.row() + offset, Span { cols, rows });
            split(Side::Top, part(0, take), part(take, rows - take));
            split(Side::Bottom, part(rows - take, take), part(0, rows - take));
        }
    }
    // Only tile bottoms can start a new gap. Never walk thousands of empty rows.
    let mut starts: Vec<_> = grid.tiles().iter().map(|t| t.place.end_row()).collect();
    starts.sort_unstable();
    starts.dedup();
    let bottom = starts.last().copied().unwrap_or(0);
    for row in std::iter::once(0).chain(starts) {
        for col in 0..=screen::COLUMNS - min.cols {
            let fits = |p: &Place| {
                grid.is_free(*p, None)
                    && (row == bottom || p.end_row() <= bottom)
                    && out
                        .iter()
                        .all(|z| z.side != Side::Free || !z.place.overlaps(*p))
            };
            let Some(mut place) = Place::new(col, row, min).filter(fits) else {
                continue;
            };
            let default = kind.spec().default;
            while place.span().cols < default.cols {
                let Some(next) = Place::new(
                    col,
                    row,
                    Span {
                        cols: place.span().cols + 1,
                        ..place.span()
                    },
                )
                .filter(fits) else {
                    break;
                };
                place = next;
            }
            while place.span().rows < default.rows {
                let Some(next) = Place::new(
                    col,
                    row,
                    Span {
                        rows: place.span().rows + 1,
                        ..place.span()
                    },
                )
                .filter(fits) else {
                    break;
                };
                place = next;
            }
            out.push(Zone {
                tile: None,
                side: Side::Free,
                place,
                keep: None,
            });
        }
    }
    out
}

/// Calculated once for each destination grid. Compress gaps without walking
/// the empty rows, even if the last tile is thousands of rows away.
struct Map {
    zones: Vec<Zone>,
    gaps: Vec<(u32, u32)>,
    edges: std::collections::HashSet<(TileId, Side)>,
    last_tile: u32,
    height: u32,
    min_pitch: gpui::Pixels,
}

impl Map {
    fn new(grid: &screen::Grid, zones: Vec<Zone>) -> Self {
        let last_tile = grid
            .tiles()
            .iter()
            .map(|tile| tile.place.end_row())
            .max()
            .unwrap_or(0);
        let mut spans: Vec<_> = zones
            .iter()
            .map(|z| z.place)
            .chain(grid.tiles().iter().map(|t| t.place))
            .collect();
        spans.sort_unstable_by_key(|place| place.row());
        let (mut end, mut omitted) = (0, 0);
        let mut gaps = Vec::new();
        for place in spans {
            let gap = place.row().saturating_sub(end);
            if gap > 1 {
                omitted += gap - 1;
                gaps.push((place.row(), omitted));
            }
            end = end.max(place.end_row());
        }
        let edges: std::collections::HashSet<_> = zones
            .iter()
            .filter_map(|z| Some((z.tile.clone()?, z.side)))
            .collect();
        // Fit short windows without shrinking a button below one target.
        // A tile that splits vertically needs room for both edges and the centre.
        let min_pitch = grid
            .tiles()
            .iter()
            .map(|tile| {
                let targets = if edges.contains(&(tile.id.clone(), Side::Top)) {
                    3.
                } else {
                    1.
                };
                (MIN_TARGET * targets + XS) / tile.place.span().rows as f32
            })
            .chain(
                zones
                    .iter()
                    .filter(|z| z.side == Side::Free)
                    .map(|z| (MIN_TARGET + XS) / z.place.span().rows as f32),
            )
            .fold(gpui::px(0.), |a, b| a.max(b));
        Self {
            zones,
            gaps,
            edges,
            last_tile,
            height: (end - omitted).max(1),
            min_pitch,
        }
    }

    fn row(&self, at: u32) -> u32 {
        let before = self.gaps.partition_point(|(start, _)| *start <= at);
        at - before.checked_sub(1).map_or(0, |i| self.gaps[i].1)
    }
}

pub(super) struct Picker {
    arranging: bool,
    grid: ShownGrid,
    kind: Kind,
    map: Map,
    at: usize,
    origin: Option<FocusHandle>,
    focus: FocusHandle,
    error: Option<String>,
    pub(super) scroll: gpui::ScrollHandle,
    reveal: Cell<bool>,
}

impl Picker {
    /// Enter never covers an unrelated tile by default.
    fn preferred(&self, root: &SplatRoot) -> usize {
        if let Some(at) = self
            .map
            .zones
            .iter()
            .position(|zone| zone.existing(root, &self.grid.grid, &self.kind).is_some())
        {
            return at;
        }
        self.map
            .zones
            .iter()
            .position(|z| z.side == Side::Free)
            .unwrap_or(0)
    }

    fn select(&mut self, at: usize) {
        self.at = at;
        self.error = None;
    }

    fn current(&self, screen: &screen::DmScreen) -> bool {
        self.grid.revision() == screen.revision()
    }

    fn selection(&self, screen: &screen::DmScreen) -> Result<&Zone, &str> {
        if !self.current(screen) {
            return Err("The grid changed. Refresh the map and choose again.");
        }
        self.map
            .zones
            .get(self.at)
            .ok_or("Choose a grid with room for this tab.")
    }

    fn step(&mut self, dx: i64, dy: i64) {
        let Some(zone) = self.map.zones.get(self.at) else {
            return;
        };
        let (x, y) = zone.centre(&self.map);
        let next = self
            .map
            .zones
            .iter()
            .enumerate()
            .filter_map(|(at, z)| {
                let (u, v) = z.centre(&self.map);
                let forward = (u - x) * dx + (v - y) * dy;
                let across = ((u - x) * dy - (v - y) * dx).abs();
                (forward > 0).then_some((forward + across * 3, across, at))
            })
            .min();
        if let Some((_, _, at)) = next {
            self.select(at);
        }
    }
}

pub(crate) fn open(
    root: &mut SplatRoot,
    kind: Kind,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let Some(View::Grid(grid)) = view_with(root, true) else {
        return;
    };
    let arranging =
        root.app.page == crate::Page::Screen && super::mode(root, window, cx).arranging();
    root.pages.screen.pin_selection = None;
    let mut picker = Picker {
        arranging,
        map: Map::new(&grid.grid, zones(&grid.grid, &kind, arranging)),
        grid,
        kind,
        at: 0,
        origin: window.focused(cx),
        focus: kit::KeyList::default().focus_handle(cx, true),
        error: None,
        scroll: Default::default(),
        reveal: Cell::new(true),
    };
    picker.at = picker.preferred(root);
    root.pages.screen.placement = Some(picker);
    cx.notify();
}

fn pin_control(element: impl Into<ElementId>) -> kit::Button {
    kit::Button::quiet(element, "Pin…")
        .icon(icons::PIN)
        .density(Density::Read)
        .name("Pin to DM screen")
        .hint("Pin to DM screen")
}

pub(crate) fn pin_width(window: &Window) -> gpui::Pixels {
    pin_control("pin").width(window)
}

pub(crate) fn pin_button(
    root: &SplatRoot,
    id: uuid::Uuid,
    element: impl Into<ElementId>,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    Some(pin_controls(root, id, element, cx)?.0)
}

/// Keep both choices reachable when Lookup jumps past the note's title.
/// A section uses the same target as dragging that result.
pub(crate) fn section_pins(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Option<gpui::Div> {
    let file = root.app.lookup.reading_section()?;
    let Kind::Section(target) = dragged(root, &file)? else {
        return None;
    };
    let issue = super::tiles::section::pin_issue(root, &target);
    let heading = file.heading.as_ref()?;
    let whole = pin_button(root, root.app.lookup.current_id()?, "lookup-world-pin", cx)?;
    let section = kit::Button::quiet("lookup-pin-section", "Pin section…")
        .density(Density::Read)
        .hint(format!("Pin “{heading}” to the DM screen"))
        .blocked(
            root.app
                .screen
                .screen()
                .is_err()
                .then_some("Fix DM screen.json before pinning.")
                .or(issue),
        )
        .on_click(cx.listener(move |root, _, window, cx| {
            if root.app.lookup.reading_section().as_ref() == Some(&file)
                && let Some(kind) = dragged(root, &file)
            {
                open(root, kind, window, cx);
            }
        }));
    Some(
        kit::wrapping_row()
            .gap(XS)
            .child(kit::button::flush_line([section]))
            .child(whole),
    )
}

/// The compact menu and the drag source apply the same checks to the same file.
pub(crate) fn pin_controls(
    root: &SplatRoot,
    id: uuid::Uuid,
    element: impl Into<ElementId>,
    cx: &mut Context<SplatRoot>,
) -> Option<(AnyElement, kit::MenuItem)> {
    let index = root.app.lookup.index()?;
    root.app.campaigns.active_id()?;
    let pos = index.position(id)?;
    let file = index.entry_file(pos)?;
    let blocked = if root.app.screen.screen().is_err() {
        Some("Fix DM screen.json before pinning.")
    } else if !matches!(screen::resolve_at(&index, pos), Resolved::One(_)) {
        Some("More than one file has this entry.")
    } else {
        None
    };
    let target = file.clone();
    let press = move |root: &mut SplatRoot,
                      _: &gpui::ClickEvent,
                      window: &mut Window,
                      cx: &mut Context<SplatRoot>| {
        if let Some(index) = root.app.lookup.index()
            && let Ok(at) = index.at_entry_file(&target)
            && let Resolved::One(found) = screen::resolve_at(&index, at)
        {
            open(root, Kind::Entry(Pin::of(&index, found)), window, cx);
        }
    };
    let button = pin_control(element)
        .blocked(blocked)
        .on_click(cx.listener(press.clone()));
    let item = kit::MenuItem::new("Pin…")
        .icon(icons::PIN)
        .accessible_name("Pin to DM screen")
        .blocked(blocked)
        .on_click(cx.listener(press));
    Some((
        kit::drag::source(
            div().id(("drag-pin", id.as_u128() as u64)).child(button),
            blocked.is_none().then(|| {
                (
                    file,
                    kit::drag::Ghost::new(icons::PIN, index.items[pos].entry.name.clone()),
                )
            }),
        )
        .into_any_element(),
        item,
    ))
}

fn close(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    if let Some(origin) = root.pages.screen.placement.take().and_then(|p| p.origin) {
        window.focus(&origin, cx);
    }
    cx.notify();
}

fn refuse(root: &mut SplatRoot, reason: String, cx: &mut Context<SplatRoot>) {
    if let Some(picker) = &mut root.pages.screen.placement {
        picker.error = Some(reason);
        cx.notify();
    }
}

fn confirm(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let arranging =
        root.app.page == crate::Page::Screen && super::mode(root, window, cx).arranging();
    if let Some(Kind::Section(section)) = root.pages.screen.placement.as_ref().map(|p| &p.kind) {
        let section = section.clone();
        if let Err(reason) = super::tiles::section::check_pin(root, &section) {
            return refuse(root, reason, cx);
        }
    }
    let Some(p) = root.pages.screen.placement.as_ref() else {
        return;
    };
    let Ok(z) = p.selection(&root.app.screen) else {
        return;
    };
    // A map can outlive the frame that opened it. A split always needs Arrange at the press.
    if z.keep.is_some() && !arranging {
        return refuse(root, "Open Arrange to split a tile.".into(), cx);
    }
    let kind = &p.kind;
    let (picker_campaign, picker_grid) = (p.grid.campaign, p.grid.at);
    let grid = p.grid.grid_key();
    let tile = z.tile.as_ref().and_then(|id| p.grid.tile_key(id));
    let centre = tile.clone().filter(|_| z.side == Side::Tab);
    let new_id = TileId(crate::hermetic::new_uuid().to_string());
    let new = || Tile::new(new_id.clone(), z.place, kind.clone());
    let result = if let Some(key) = tile {
        if !tabs::can_leave(root, &key, window, cx) {
            return;
        }
        let Some(held) = root.app.screen.hold(key.clone()) else {
            return;
        };
        if let Some(keep) = z.keep {
            root.app
                .screen
                .commit(held, OnTile::Split { keep, new: new() })
                .map_err(|refused| refused.reason)
        } else if let Some(tab) = z.existing(root, &p.grid.grid, kind) {
            if root.app.page != crate::Page::Screen {
                let neighbour = p.grid.grid.tile(key.tile()).and_then(|tile| {
                    tile.tabs()
                        .as_slice()
                        .iter()
                        .find(|other| *other.id() != tab)
                });
                let with = neighbour.map_or_else(String::new, |other| {
                    format!(", with “{}”", super::live_title(root, other.kind()))
                });
                let answer = format!(
                    "Selected “{}” in {}{with}.",
                    super::live_title(root, kind),
                    p.grid.label(),
                );
                root.pages.screen.pin_selection =
                    Some(((root.app.page, p.grid.revision()), answer));
            }
            super::select_tab(root, &key, Some(tab), window, cx);
            Ok(screen::Committed::Unchanged)
        } else {
            let previous = super::current_tab(root, &key).map(|t| t.tab().clone());
            root.app
                .screen
                .commit(held, OnTile::add_tab(kind.clone(), previous))
                .map_err(|refused| refused.reason)
        }
    } else {
        let Some(held) = root.app.screen.hold(grid.clone()) else {
            return;
        };
        root.app
            .screen
            .commit(held, OnGrid::AddTile(new()))
            .map_err(|refused| refused.reason)
    };
    match result {
        Err(why) => {
            let reason = match why {
                screen::Reason::NotSaved(error) => {
                    format!("Could not save DM screen.json. {error}")
                }
                screen::Reason::Unreadable => {
                    "Splat cannot read DM screen.json. Fix the file and try again.".to_owned()
                }
                screen::Reason::Rule(_) => {
                    "This pin does not fit here. Choose another place.".to_owned()
                }
                _ => "The grid changed. Refresh the map and choose again.".to_owned(),
            };
            refuse(root, reason, cx);
        }
        Ok(result) => {
            if root.app.page != crate::Page::Screen
                && !matches!(result, screen::Committed::Unchanged)
            {
                root.pages.screen.pin_origin = Some((root.app.page, root.app.screen.revision()));
            }
            super::tab_changed::<()>(root, Ok(result), window, cx);
            close(root, window, cx);
            if root.app.page == crate::Page::Screen
                && let Some(id) = root.app.campaigns.active_id()
            {
                super::show_grid(root, id, grid.grid());
                // A centre selects a tab in an existing tile, even when no write was needed.
                let destination = if let Some(key) = centre {
                    if window.last_input_was_keyboard() {
                        let focus = root.pages.screen.tile(&key, cx).focus.clone();
                        window.focus(&focus, cx);
                    }
                    key.tile().clone()
                } else {
                    if let Some(shown) = root.app.screen.preview(picker_campaign, picker_grid)
                        && let Some(key) = shown.tile_key(&new_id)
                    {
                        window.focus(&root.pages.screen.tile(&key, cx).focus, cx);
                    }
                    new_id
                };
                root.pages.screen.grid(grid.grid()).reveal = Some(destination);
            }
        }
    }
}

/// Describe the selected part of the grid without asking the DM to count cells.
fn free_location(place: Place, picker: &Picker) -> String {
    let centre = place.col() * 2 + place.span().cols;
    let across = if centre < screen::COLUMNS * 2 / 3 {
        "left"
    } else if centre > screen::COLUMNS * 4 / 3 {
        "right"
    } else {
        "centre"
    };
    let down = if place.row() == 0 {
        "top"
    } else if place.row() >= picker.map.last_tile {
        "bottom"
    } else {
        "middle"
    };
    format!("{down} {across}")
}

/// Tile edges are separate targets. The label below the map always gives the full destination.
fn map(
    root: &SplatRoot,
    p: &Picker,
    titles: &super::Titles,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let bottom = p.map.height;
    // Leave room for the title, grid, hint, selection, buttons and dialog insets.
    let room = (window.viewport_size().height - theme::DIALOG_INSET * 2.0 - theme::XXL * 7.0)
        .max(MIN_TARGET);
    let row = gpui::px((f32::from(room) / bottom as f32).floor())
        .min(MIN_TARGET + XS)
        .max(p.map.min_pitch);
    let mut map = div().relative().w_full().h(row * bottom as f32);
    let rect = |place: Place| {
        div()
            .absolute()
            .left(relative(
                f32::from(place.col()) / f32::from(screen::COLUMNS),
            ))
            .top(row * p.map.row(place.row()) as f32)
            .w(relative(
                f32::from(place.span().cols) / f32::from(screen::COLUMNS),
            ))
            .h(row * place.span().rows as f32)
            .p(XS * 0.5)
    };
    for t in p.grid.grid.tiles() {
        map = map.child(
            rect(t.place).child(
                kit::h_flex()
                    .size_full()
                    .justify_center()
                    .border(theme::HAIRLINE_WIDTH)
                    .border_color(c.rule)
                    .child(kit::text::one_line(
                        Type::Small,
                        c.muted,
                        titles[&t.id].to_string(),
                    )),
            ),
        );
    }
    // A split button can be several rows below the start of the proposed tile.
    let reveal = p.reveal.take();
    for (at, z) in p.map.zones.iter().enumerate() {
        let tile = z.tile(&p.grid.grid);
        let place = tile.map_or(z.place, |t| t.place);
        let mut target = kit::h_flex()
            .id(("pin-zone", at))
            .absolute()
            .justify_center()
            .overflow_hidden()
            .cursor_pointer()
            .border(theme::HAIRLINE_WIDTH)
            .border_color(if at == p.at { c.accent } else { c.rule })
            .bg(if at == p.at { c.hover } else { c.raised });
        let edge = MIN_TARGET;
        let mark = match z.side {
            Side::Left => Some(icons::PREVIOUS),
            Side::Right => Some(icons::NEXT),
            Side::Top => Some(icons::UP),
            Side::Bottom => Some(icons::DOWN),
            _ => None,
        };
        target = match z.side {
            Side::Left => target.left_0().top_0().bottom_0().w(edge),
            Side::Right => target.right_0().top_0().bottom_0().w(edge),
            Side::Top => target.top_0().left(edge).right(edge).h(edge),
            Side::Bottom => target.bottom_0().left(edge).right(edge).h(edge),
            Side::Tab | Side::Free => {
                let label =
                    tile.map_or_else(|| free_location(z.place, p), |t| titles[&t.id].to_string());
                let inset = |side| {
                    if tile.is_some()
                        && z.tile
                            .as_ref()
                            .is_some_and(|id| p.map.edges.contains(&(id.clone(), side)))
                    {
                        edge
                    } else {
                        gpui::px(0.)
                    }
                };
                let horizontal = inset(Side::Left);
                let vertical = inset(Side::Top);
                target
                    .left(horizontal)
                    .right(horizontal)
                    .top(vertical)
                    .bottom(vertical)
                    .child(kit::text::one_line(Type::Small, c.text, label))
            }
        };
        let target = target
            .children(mark.map(|icon| kit::icon(icon, Type::Body, c.text)))
            .when(reveal && at == p.at, |target| {
                target.child(kit::reveal::reveal(kit::reveal::Align::Least))
            })
            .hover(move |style| style.border_color(c.accent))
            .on_click(
                cx.listener(move |root, event: &gpui::ClickEvent, window, cx| {
                    if let Some(p) = &mut root.pages.screen.placement {
                        let twice = event.click_count() == 2 && p.at == at;
                        p.select(at);
                        window.focus(&p.focus, cx);
                        if twice {
                            confirm(root, window, cx);
                        }
                        cx.notify();
                    }
                }),
            );
        let label = match tile {
            Some(tile) if z.existing(root, &p.grid.grid, &p.kind).is_some() => {
                format!("{SELECT_EXISTING} in {}", titles[&tile.id])
            }
            Some(tile) if z.side == Side::Tab => format!("Add tab to {}", titles[&tile.id]),
            Some(tile) if matches!(z.side, Side::Bottom | Side::Top) => {
                format!("{} {}", z.side.label(), titles[&tile.id])
            }
            Some(tile) => format!("{} of {}", z.side.label(), titles[&tile.id]),
            None => format!(
                "New tile at column {}, row {}",
                z.place.col() + 1,
                z.place.row() + 1
            ),
        };
        map = map.child(
            rect(place).child(div().relative().size_full().child(kit::target(
                target.role(gpui::Role::Button).aria_label(label.clone()),
                label,
            ))),
        );
    }
    if let Some(z) = p.map.zones.get(p.at) {
        map = map.child(rect(z.place).child(div().size_full().bg(c.accent).opacity(0.12)));
    }
    let focus = p.focus.clone();
    let area = div()
        .id("pin-map-keys")
        .h((row * bottom as f32).min(room) + theme::FOCUS_WIDTH * 2.)
        .child(kit::scroll::scroll_column_with(
            "placement-map",
            &p.scroll,
            map,
        ))
        .on_key_down(
            cx.listener(move |root, e: &gpui::KeyDownEvent, window, cx| {
                let Some(p) = root.pages.screen.placement.as_mut() else {
                    return;
                };
                match e.keystroke.key.as_str() {
                    "up" => p.step(0, -1),
                    "down" => p.step(0, 1),
                    "left" => p.step(-1, 0),
                    "right" => p.step(1, 0),
                    // A staggered grid can have destinations off every arrow's path.
                    "pageup" => p.select(p.at.saturating_sub(1)),
                    "pagedown" => p.select((p.at + 1).min(p.map.zones.len().saturating_sub(1))),
                    "home" => p.select(0),
                    "end" => p.select(p.map.zones.len().saturating_sub(1)),
                    "enter" => {
                        confirm(root, window, cx);
                        cx.stop_propagation();
                        return;
                    }
                    _ => return,
                }
                p.reveal.set(true);
                cx.stop_propagation();
                cx.notify();
            }),
        );
    kit::focus::stop(
        area,
        "pin-map-keys".into(),
        Some(focus),
        kit::focus::Ring::Border,
    )
    .into_any_element()
}

pub(crate) fn dialog(
    root: &mut SplatRoot,
    window: &gpui::Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    if root.pages.screen.placement.is_none() {
        return super::grid_search::grid_dialog(root, window, cx);
    }
    let p = root.pages.screen.placement.as_ref()?;
    if Some(p.grid.campaign) != root.app.campaigns.active_id() {
        root.pages.screen.placement = None;
        return None;
    }
    let entity = cx.entity().downgrade();
    let mut grids = kit::MenuButton::new(
        "pin-grids",
        kit::Button::quiet("pin-grid", p.grid.label().to_owned())
            .icon_after(icons::DOWN)
            .fit(),
    );
    for (i, (id, name)) in p.grid.grids.iter().enumerate() {
        grids = grids.item(
            kit::MenuItem::keyed(id.0.clone(), name.clone())
                .checked(i == p.grid.at)
                .on_click(cx.listener(move |root, _, window, cx| {
                    let Some(mut p) = root.pages.screen.placement.take() else {
                        return;
                    };
                    if p.current(&root.app.screen)
                        && let Some(grid) = root.app.screen.preview(p.grid.campaign, i)
                    {
                        p.map = Map::new(&grid.grid, zones(&grid.grid, &p.kind, p.arranging));
                        p.grid = grid;
                        p.select(p.preferred(root));
                        p.scroll = Default::default();
                        p.reveal.set(true);
                        window.focus(&p.focus, cx);
                        cx.notify();
                    }
                    root.pages.screen.placement = Some(p);
                })),
        );
    }
    let titles = super::destinations(root, &p.grid.grid);
    let selection = p.selection(&root.app.screen);
    let existing = selection.is_ok_and(|z| z.existing(root, &p.grid.grid, &p.kind).is_some());
    let description = selection.map_or_else(str::to_string, |z| {
        if let Some(why) = &p.error {
            return why.clone();
        }
        let Some(tile) = z.tile(&p.grid.grid) else {
            return format!("New tile, {}", free_location(z.place, p));
        };
        let name = &titles[&tile.id];
        if existing {
            return format!("Already pinned · {} · {name}", p.grid.label());
        }
        match z.side {
            Side::Tab => format!("New tab in {name}"),
            Side::Left => format!("Left of {name}"),
            Side::Right => format!("Right of {name}"),
            Side::Top => format!("Above {name}"),
            Side::Bottom => format!("Below {name}"),
            Side::Free => unreachable!("a free zone has no tile"),
        }
    });
    let mut frame = kit::Dialog::new("pin-map", "Pin to DM screen")
        .wide(theme::LIST_MEASURE)
        .initial_focus(p.focus.clone())
        .child(
            kit::h_flex()
                .gap(S)
                .child(kit::text::one_line(
                    Type::Strong,
                    colors().text,
                    format!("Pin “{}” to", p.kind.title()),
                ))
                .child(grids),
        )
        .child(kit::secondary_text(
            "Arrows move. Page Up and Page Down step through places.",
        ))
        .child(map(root, p, &titles, window, cx))
        .child(kit::secondary_text(description))
        .action(
            kit::Button::secondary("pin-cancel", "Cancel")
                .on_click(cx.listener(|root, _, window, cx| close(root, window, cx))),
        );
    if !p.current(&root.app.screen) {
        let kind = p.kind.clone();
        frame = frame.action(
            kit::Button::secondary("pin-refresh", "Refresh map").on_click(cx.listener(
                move |root, _, window, cx| {
                    close(root, window, cx);
                    open(root, kind.clone(), window, cx);
                },
            )),
        );
    }
    Some(
        frame
            .action(
                kit::Button::primary(
                    "pin-confirm",
                    if p.error.is_some() && selection.is_ok() {
                        "Try again"
                    } else if existing {
                        SELECT_EXISTING
                    } else {
                        "Pin here"
                    },
                )
                .blocked(selection.err().map(str::to_string))
                .on_click(cx.listener(|root, _, window, cx| confirm(root, window, cx))),
            )
            .on_escape(move |window, cx| {
                let _ = entity.update(cx, |root, cx| close(root, window, cx));
            })
            .present(window, cx),
    )
}

pub(super) struct Drag {
    file: kit::drag::Entry,
    revision: Revision,
    grid: screen::GridKey,
    gauge: screen::Gauge,
    zone: Option<Zone>,
}

impl Drag {
    /// Only the layout that produced the highlight may show it or accept a drop.
    fn matches(&self, grid: &screen::GridKey, revision: Revision, gauge: screen::Gauge) -> bool {
        self.grid == *grid && self.revision == revision && self.gauge == gauge
    }
}

fn dragged(root: &SplatRoot, file: &kit::drag::Entry) -> Option<Kind> {
    let index = root.app.lookup.index()?;
    let at = index.at_entry_file(file).ok()?;
    let Resolved::One(found) = screen::resolve_at(&index, at) else {
        return None;
    };
    if let Some(heading) = &file.heading
        && file.folder == crate::lookup::Folder::Campaign
    {
        return Some(Kind::Section(screen::Section {
            target: screen::Target::Note(file.path.clone()),
            heading: heading.clone(),
        }));
    }
    Some(Kind::Entry(Pin::of(&index, found)))
}

fn rect(place: Place, g: screen::Gauge) -> screen::Rect {
    screen::place_rect(place, g.column, g.row_height, g.gap)
}

/// A drag in Play uses the same destinations as the map. Even an edge adds a tab.
fn hit(grid: &screen::Grid, kind: &Kind, g: screen::Gauge, x: f32, y: f32) -> Option<Zone> {
    zones(grid, kind, false).into_iter().find(|z| {
        let r = rect(z.place, g);
        (r.x..=r.x + r.width).contains(&x) && (r.y..=r.y + r.height).contains(&y)
    })
}

pub(super) fn drop_area(
    root: &mut SplatRoot,
    shown: &ShownGrid,
    content: AnyElement,
    height: f32,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    if !cx.has_active_drag() {
        root.pages.screen.drag = None;
    }
    let g = super::gauge(root, window, cx);
    let grid = shown.grid_key();
    let revision = shown.revision();
    let holding = root
        .pages
        .screen
        .drag
        .as_ref()
        .filter(|drag| drag.matches(&grid, revision, g));
    let extra = if holding.is_some() {
        g.row_height + g.gap
    } else {
        0.
    };
    let body = div()
        .id("pin-drop-area")
        .relative()
        .w_full()
        .h(gpui::px(height + extra))
        .child(content)
        .on_drag_move(cx.listener(
            move |root, event: &gpui::DragMoveEvent<kit::drag::Entry>, _, cx| {
                let file = event.drag(cx);
                let Some(kind) = dragged(root, file) else {
                    return;
                };
                let Some(View::Grid(shown)) = super::view(root) else {
                    return;
                };
                let mouse = event.event.position - event.bounds.origin;
                let state = root.pages.screen.drag.get_or_insert_with(|| Drag {
                    file: file.clone(),
                    revision,
                    grid: grid.clone(),
                    gauge: g,
                    zone: None,
                });
                state.zone = if state.matches(&shown.grid_key(), shown.revision(), g)
                    && state.file == *file
                {
                    hit(&shown.grid, &kind, g, mouse.x.into(), mouse.y.into())
                } else {
                    None
                };
                cx.notify();
            },
        ));
    let Some(drag) = holding else {
        return body.into_any_element();
    };
    let Some(zone) = &drag.zone else {
        return body.into_any_element();
    };
    let r = rect(zone.place, g);
    let action = if dragged(root, &drag.file)
        .and_then(|kind| zone.existing(root, &shown.grid, &kind))
        .is_some()
    {
        SELECT_EXISTING
    } else {
        zone.side.label()
    };
    let preview = kit::h_flex()
        .id("pin-drop-preview")
        .absolute()
        .left(gpui::px(r.x))
        .top(gpui::px(r.y))
        .w(gpui::px(r.width))
        .h(gpui::px(r.height))
        .border(theme::FOCUS_WIDTH)
        .border_color(colors().accent)
        .justify_center()
        .child(div().bg(colors().raised).p(S).child(kit::text(
            Type::Strong,
            colors().accent,
            action,
        )));
    let key = shown.grid_key();
    let layer = div()
        .id("pin-drop")
        .absolute()
        .size_full()
        .top_0()
        .left_0()
        .occlude()
        .child(preview);
    body.child(kit::drag::target(
        layer,
        |_: &kit::drag::Entry, _| true,
        |_| kit::drag::Mark::Into,
        cx.listener(move |root, file: &kit::drag::Entry, window, cx| {
            let Some(d) = root.pages.screen.drag.take() else {
                return;
            };
            if d.file != *file
                || !d.matches(
                    &key,
                    root.app.screen.revision(),
                    super::gauge(root, window, cx),
                )
                || !super::tile::plays_on(root, window, cx, key.grid())
            {
                return;
            }
            if let Some(zone) = d.zone
                && let Some(kind) = dragged(root, file)
            {
                open(root, kind, window, cx);
                if let Some(p) = root.pages.screen.placement.as_mut()
                    && p.grid.grid_key() == key
                {
                    p.map = Map::new(&p.grid.grid, vec![zone]);
                    p.at = 0;
                    confirm(root, window, cx);
                }
            }
        }),
    ))
    .into_any_element()
}

#[test]
fn a_tile_moved_below_the_last_starting_row_can_take_a_tab_but_no_split() {
    let mut grid = screen::Grid::new(screen::GridId("table".into()), "Table");
    let place = Place::inside(0, 9999, 12, 3, Kind::Party.spec().least);
    for id in ["first", "second"] {
        let tile = Tile::new(TileId(id.into()), grid.free_below(place), Kind::Party);
        grid.apply(screen::Change::Add(tile)).unwrap();
    }
    let map = zones(
        &grid,
        &Kind::Section(screen::Section::this_session("Market")),
        true,
    );
    let choices: Vec<_> = map
        .iter()
        .filter_map(|zone| Some((zone.tile.as_ref()?.0.as_str(), zone.side)))
        .collect();
    assert_eq!(
        choices,
        [
            ("first", Side::Tab),
            ("first", Side::Left),
            ("first", Side::Right),
            ("second", Side::Tab),
        ]
    );
}
