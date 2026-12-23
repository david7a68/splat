//! Pin an entry or a section: a map of the places in a grid, and the drop of a note on it.
use super::{Pinned, tabs, viewport::Seen};
use crate::design::memo::Revision;
use crate::gui::theme::{self, Density, MIN_TARGET, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{self, Grid, Kind, Pin, Place, ShownGrid, Span, Tile, TileKey};
use crate::screen::{Section, Spec, resolved::Resolved};
use gpui::{
    AnyElement, Context, ElementId, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    Styled, Window, div, prelude::*, px, relative,
};

const SELECT_EXISTING: &str = "Select existing tab";
const CHANGED: &str = "The grid changed. Refresh the map and choose again.";
const UNREADABLE: &str = "Fix DM screen.json before pinning.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Tab,
    Left,
    Right,
    Top,
    Bottom,
    Free,
}

impl Side {
    fn words(self) -> (&'static str, &'static str) {
        match self {
            Self::Tab => ("Add tab", "New tab in"),
            Self::Left => ("Split left", "Left of"),
            Self::Right => ("Split right", "Right of"),
            Self::Top => ("Split above", "Above"),
            Self::Bottom => ("Split below", "Below"),
            Self::Free => ("New tile", ""),
        }
    }
}

#[derive(Clone)]
struct Zone {
    tile: Option<String>,
    side: Side,
    place: Place,
    keep: Option<Place>,
}

impl Zone {
    fn tile<'a>(&self, grid: &'a Grid) -> Option<&'a Tile> {
        grid.tile(self.tile.as_ref()?)
    }

    fn existing(&self, root: &SplatRoot, grid: &Grid, kind: &Kind) -> Option<String> {
        use crate::sessions::HeadingKey;
        let tile = self.tile(grid).filter(|_| self.side == Side::Tab)?;
        let tab = match kind {
            Kind::Entry(pin) => {
                let index = root.app.lookup.index()?;
                let Resolved::One(one) = pin.entry.resolve(&index) else {
                    return None;
                };
                tile.entry(&index, one)?
            }
            Kind::Section(section) => {
                let heading = HeadingKey::of(&section.heading);
                tile.tabs.iter().find(|tab| match &tab.kind {
                    Kind::Section(other) => {
                        other.target == section.target && HeadingKey::of(&other.heading) == heading
                    }
                    _ => false,
                })?
            }
            _ => return None,
        };
        Some(tab.id.clone())
    }
}

/// `None` is a tile with no tabs. It has the size of an entry, and is no tab of another tile.
fn spec(kind: Option<&Kind>) -> Spec {
    kind.map_or(screen::ENTRY, Kind::spec)
}

fn zones(grid: &Grid, kind: Option<&Kind>, seen: &Seen) -> Vec<Zone> {
    let mut out = Vec::new();
    let Spec { least, default, .. } = spec(kind);
    for tile in grid.reading_order() {
        let Place { col, row, span } = tile.place;
        let Span { cols, rows } = span;
        let mut add = |side, place, keep| {
            let tile = Some(tile.id.clone());
            out.push(Zone {
                tile,
                side,
                place,
                keep,
            });
        };
        if kind.is_some() && tabs::too_small(tile, least).is_none() {
            add(Side::Tab, tile.place, None);
        }
        let kept = tile.least();
        let part = |x, y, cols, rows| Place {
            col: col + x,
            row: row + y,
            span: Span { cols, rows },
        };
        if rows >= least.rows && cols >= least.cols + kept.cols {
            let new = (cols / 2).clamp(least.cols, cols - kept.cols);
            let old = cols - new;
            for (side, at, rest) in [(Side::Left, 0, new), (Side::Right, old, 0)] {
                let keep = part(rest, 0, old, rows);
                add(side, part(at, 0, new, rows), Some(keep));
            }
        }
        if cols >= least.cols && rows >= least.rows + kept.rows {
            let new = (rows / 2).clamp(least.rows, rows - kept.rows);
            let old = rows - new;
            for (side, at, rest) in [(Side::Top, 0, new), (Side::Bottom, old, 0)] {
                let keep = part(0, rest, cols, old);
                add(side, part(0, at, cols, new), Some(keep));
            }
        }
    }
    let bottom = grid.end_row();
    let mut starts: Vec<_> = grid.tiles.iter().map(|tile| tile.place.end_row()).collect();
    starts.push(0);
    starts.sort_unstable();
    starts.dedup();
    let mut free: Vec<Place> = Vec::new();
    for row in starts {
        let first = row + least.rows;
        let end = if seen.rows.contains(&row) && first <= seen.rows.end {
            // Rows under the calm ones take height from every tile.
            seen.calm.max(first)
        } else if row < bottom {
            bottom
        } else {
            u32::MAX
        };
        for col in 0..=screen::COLUMNS - least.cols {
            let fits = |cols, rows| {
                let place = Place::new(col, row, Span { cols, rows })?;
                let clear = free.iter().all(|other| !other.overlaps(place));
                let inside = place.end_row() <= end;
                (inside && clear && grid.is_free(place, None)).then_some(place)
            };
            // Grow from the least size to the usual one while the cells are free.
            let Some(mut place) = fits(least.cols, least.rows) else {
                continue;
            };
            while place.span.cols < default.cols
                && let Some(wider) = fits(place.span.cols + 1, place.span.rows)
            {
                place = wider;
            }
            while place.span.rows < default.rows
                && let Some(taller) = fits(place.span.cols, place.span.rows + 1)
            {
                place = taller;
            }
            free.push(place);
        }
    }
    let free = free.into_iter().map(|place| Zone {
        tile: None,
        side: Side::Free,
        place,
        keep: None,
    });
    out.extend(free);
    out
}

/// What a new tab takes from the tiles that show, from the least to the most.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Takes {
    Nothing,
    /// A part of a tile. One that the DM watches keeps its usual size.
    Part,
    /// The front of a tile with pins, for a pin.
    Pin,
    /// Some height of every tile.
    Height,
    WatchedPart,
    /// The front of another tile, when no more rows fit the window.
    Front,
}

/// The zone that a new tab takes unless the DM chooses another: one where they see it, that puts no
/// tile out of view and does not cover the party, the live section, the fight, Lookup or the log.
/// There is always a zone: a new row at the foot of the grid.
fn best(grid: &Grid, zones: &[Zone], kind: Option<&Kind>, seen: &Seen) -> usize {
    let cells = |span: Span| i64::from(span.cols) * i64::from(span.rows);
    let Spec { least, default, .. } = spec(kind);
    let log = Kind::Section(Section::this_session(crate::sessions::WHAT_HAPPENED));
    let is_pin = |kind: &Kind| matches!(kind, Kind::Entry(_) | Kind::Section(_)) && *kind != log;
    let is_watched = |kind: &Kind| {
        use Kind::{CurrentScene, Lookup, Party, Run};
        matches!(kind, Party | CurrentScene | Run | Lookup)
    };
    let cost = |zone: &Zone| {
        let tile = zone.tile(grid);
        let kinds = tile.map_or(&[][..], |tile| &tile.tabs);
        let kinds = || kinds.iter().map(|tab| &tab.kind);
        let watched = kinds().any(is_watched);
        let usual = kinds().map(|kind| kind.spec().default);
        let usual = usual.fold(Span { cols: 0, rows: 0 }, Span::max);
        let covers = zone.side == Side::Tab && (watched || kinds().any(|kind| *kind == log));
        // The tile that gives a part keeps its title in view.
        let hides = |(tile, keep): (&Tile, Place)| seen.shows(tile.place) && !seen.shows(keep);
        let mut head = zone.place;
        head.span.rows = least.rows;
        let lost = covers || !seen.holds(head) || tile.zip(zone.keep).is_some_and(hides);
        let takes = match (zone.side, zone.keep) {
            (Side::Tab, _) if kinds().next().is_none() => Takes::Nothing,
            (Side::Tab, _) if kind.is_some_and(is_pin) && kinds().any(is_pin) => Takes::Pin,
            (Side::Tab, _) => Takes::Front,
            (_, Some(keep)) if watched && !keep.holds(usual) => Takes::WatchedPart,
            (_, Some(_)) => Takes::Part,
            _ if zone.place.end_row() > seen.calm && !lost => Takes::Height,
            _ => Takes::Nothing,
        };
        let spare = tile.map_or(0, |tile| cells(tile.place.span) - cells(usual));
        let Span { cols, rows } = zone.place.span;
        let useful = Span {
            cols: cols.min(default.cols),
            rows: rows.min(default.rows),
        };
        let first_half = matches!(zone.side, Side::Left | Side::Top);
        let whole = seen.holds(zone.place);
        (lost, takes, !whole, -spare, -cells(useful), first_half)
    };
    let zones = zones.iter().enumerate();
    zones
        .min_by_key(|(_, zone)| cost(zone))
        .map_or(0, |(at, _)| at)
}

/// Put a new tab in its zone, and answer the tile that shows it.
fn put(
    root: &mut SplatRoot,
    grid: &str,
    zone: Zone,
    kind: Option<Kind>,
    window: &Window,
    cx: &gpui::App,
) -> Result<TileKey, String> {
    let key = |tile: &str| TileKey {
        grid: grid.to_owned(),
        tile: tile.to_owned(),
    };
    let on = zone.tile.as_deref().map(key);
    if let (Side::Tab, Some(key), Some(kind)) = (zone.side, &on, &kind) {
        tabs::put(root, key, kind.clone(), window, cx)?;
        return Ok(key.clone());
    }
    let new = Tile::of(zone.place, kind);
    let key = key(&new.id);
    root.app.screen.add_tile(grid, new, on.zip(zone.keep))?;
    Ok(key)
}

/// Add a tab or an empty tile in the best zone of a grid.
pub(super) fn add(
    root: &mut SplatRoot,
    grid: &str,
    kind: Option<Kind>,
    window: &Window,
    cx: &gpui::App,
) -> Result<TileKey, String> {
    let screen = root.app.screen.screen().map_err(|why| why.headline())?;
    let held = screen.grid(grid);
    let held = held.ok_or("This grid is no longer in DM screen.json.")?;
    let seen = Seen::of(root, held, window, cx);
    let mut zones = zones(held, kind.as_ref(), &seen);
    let at = best(held, &zones, kind.as_ref(), &seen);
    put(root, grid, zones.swap_remove(at), kind, window, cx)
}

#[derive(Default)]
struct Rows {
    gaps: Vec<(u32, u32)>,
    height: u32,
}

impl Rows {
    fn new(grid: &Grid, zones: &[Zone]) -> Self {
        let tiles = grid.tiles.iter().map(|tile| tile.place);
        let mut places: Vec<_> = zones.iter().map(|zone| zone.place).chain(tiles).collect();
        places.sort_unstable_by_key(|place| place.row);
        let (mut end, mut omitted, mut gaps) = (0, 0, Vec::new());
        for place in places {
            let gap = place.row.saturating_sub(end);
            if gap > 1 {
                omitted += gap - 1;
                gaps.push((place.row, omitted));
            }
            end = end.max(place.end_row());
        }
        Self {
            gaps,
            height: (end - omitted).max(1),
        }
    }

    fn of(&self, row: u32) -> u32 {
        let gap = self.gaps.iter().rfind(|(start, _)| *start <= row);
        row - gap.map_or(0, |(_, omitted)| *omitted)
    }
}

pub(super) struct Picker {
    shown: ShownGrid,
    kind: Kind,
    zones: Vec<Zone>,
    rows: Rows,
    at: usize,
    origin: Option<FocusHandle>,
    focus: FocusHandle,
    error: Option<String>,
    pub(super) scroll: gpui::ScrollHandle,
    reveal: std::cell::Cell<bool>,
}

impl Picker {
    fn show(&mut self, root: &SplatRoot, shown: ShownGrid, window: &Window, cx: &gpui::App) {
        let (grid, kind) = (&shown.grid, Some(&self.kind));
        let seen = Seen::of(root, grid, window, cx);
        self.zones = zones(grid, kind, &seen);
        self.rows = Rows::new(grid, &self.zones);
        let existing = |zone: &Zone| zone.existing(root, grid, &self.kind).is_some();
        let at = self.zones.iter().position(existing);
        let at = at.unwrap_or_else(|| best(grid, &self.zones, kind, &seen));
        self.shown = shown;
        self.scroll = Default::default();
        self.select(at);
    }

    fn select(&mut self, at: usize) {
        self.at = at;
        self.error = None;
        self.reveal.set(true);
    }

    fn selection(&self, root: &SplatRoot) -> Result<&Zone, &'static str> {
        if self.shown.revision != root.app.screen.revision() {
            return Err(CHANGED);
        }
        self.zones
            .get(self.at)
            .ok_or("Choose a grid with room for this tab.")
    }

    fn step(&mut self, dx: i64, dy: i64) {
        let centre = |zone: &Zone| {
            let Place { col, row, span } = zone.place;
            let x = i64::from(col) * 2 + i64::from(span.cols);
            (x, i64::from(self.rows.of(row)) * 2 + i64::from(span.rows))
        };
        let Some((x, y)) = self.zones.get(self.at).map(centre) else {
            return;
        };
        let nearest = self.zones.iter().enumerate().filter_map(|(at, zone)| {
            let (u, v) = centre(zone);
            let forward = (u - x) * dx + (v - y) * dy;
            let across = ((u - x) * dy - (v - y) * dx).abs();
            (forward > 0).then_some((forward + across * 3, across, at))
        });
        if let Some((_, _, at)) = nearest.min() {
            self.select(at);
        }
    }

    fn free_place(&self, place: Place) -> String {
        let across = match (place.col * 2 + place.span.cols) * 3 {
            twice if twice < screen::COLUMNS * 2 => "left",
            twice if twice > screen::COLUMNS * 4 => "right",
            _ => "centre",
        };
        let down = match place.row {
            0 => "top",
            row if row >= self.shown.grid.end_row() => "bottom",
            _ => "middle",
        };
        format!("{down} {across}")
    }
}

fn on_screen(root: &SplatRoot) -> bool {
    root.app.page == crate::Page::Screen
}

pub(crate) fn open(
    root: &mut SplatRoot,
    kind: Kind,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let campaign = root.app.campaigns.active_id();
    let view = root.app.screen.view(campaign, true, &root.app.screen_kept);
    let Some(screen::View::Grid(shown)) = view else {
        return;
    };
    let mut picker = Picker {
        shown: shown.clone(),
        kind,
        zones: Vec::new(),
        rows: Rows::default(),
        at: 0,
        origin: window.focused(cx),
        focus: kit::KeyList::default().focus_handle(cx),
        error: None,
        scroll: Default::default(),
        reveal: Default::default(),
    };
    picker.show(root, shown, window, cx);
    root.pages.screen.pinned = None;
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

pub(crate) fn section_pins(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Option<gpui::Div> {
    let file = root.app.lookup.reading_section()?;
    let Kind::Section(section) = dragged(root, &file)? else {
        return None;
    };
    let issue = super::tiles::section::pin_issue(root, &section);
    let unreadable = root.app.screen.screen().is_err().then_some(UNREADABLE);
    let whole = pin_button(root, root.app.lookup.current_id()?, "lookup-world-pin", cx)?;
    let hint = format!("Pin “{}” to the DM screen", section.heading);
    let button = kit::Button::quiet("lookup-pin-section", "Pin section…")
        .density(Density::Read)
        .hint(hint)
        .blocked(unreadable.or(issue))
        .on_click(cx.listener(move |root, _, window, cx| {
            open(root, Kind::Section(section.clone()), window, cx);
        }));
    let section = kit::button::flush_line([button]);
    Some(kit::wrapping_row().gap(XS).child(section).child(whole))
}

pub(crate) fn pin_controls(
    root: &SplatRoot,
    id: uuid::Uuid,
    element: impl Into<ElementId>,
    cx: &mut Context<SplatRoot>,
) -> Option<(AnyElement, kit::MenuItem)> {
    root.app.campaigns.active_id()?;
    let index = root.app.lookup.index()?;
    let at = index.position(id)?;
    let file = index.entry_file(at)?;
    let single = matches!(screen::resolve_at(&index, at), Resolved::One(_));
    let blocked = match root.app.screen.screen() {
        Err(_) => Some(UNREADABLE),
        Ok(_) => (!single).then_some("More than one file has this entry."),
    };
    let target = file.clone();
    let press = move |root: &mut SplatRoot,
                      _: &gpui::ClickEvent,
                      window: &mut Window,
                      cx: &mut Context<SplatRoot>| {
        if let Some(kind) = dragged(root, &target) {
            open(root, kind, window, cx);
        }
    };
    let button = pin_control(element)
        .blocked(blocked)
        .on_click(cx.listener(press.clone()));
    let button = div().id(("drag-pin", id.as_u128() as u64)).child(button);
    let ghost = kit::drag::Ghost::new(icons::PIN, index.items[at].entry.name.clone());
    let source = kit::drag::source(button, blocked.is_none().then_some((file, ghost)));
    let item = kit::MenuItem::new("Pin…")
        .icon(icons::PIN)
        .accessible_name("Pin to DM screen")
        .blocked(blocked)
        .on_click(cx.listener(press));
    Some((source.into_any_element(), item))
}

fn close(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let picker = root.pages.screen.placement.take();
    if let Some(origin) = picker.and_then(|picker| picker.origin) {
        window.focus(&origin, cx);
    }
    cx.notify();
}

fn confirm(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    if let Err(why) = pin(root, window, cx)
        && let Some(picker) = &mut root.pages.screen.placement
    {
        picker.error = Some(why);
    }
    cx.notify();
}

fn pin(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Result<(), String> {
    let Some(picker) = &root.pages.screen.placement else {
        return Ok(());
    };
    let (kind, shown) = (picker.kind.clone(), picker.shown.clone());
    let zone = picker.selection(root)?.clone();
    if let Kind::Section(section) = &kind {
        super::tiles::section::check_pin(root, section)?;
    }
    let side = zone.side;
    let on = zone.tile.as_deref().map(|id| shown.key(id));
    if let Some(key) = &on
        && !tabs::can_leave(root, key, window, cx)
    {
        return Ok(());
    }
    let mut chose = None;
    let reveal = match (on, zone.existing(root, &shown.grid, &kind)) {
        (Some(key), Some(tab)) => {
            chose = Some(chosen_words(root, &shown, &key.tile, &tab, &kind));
            super::select_tab(root, &key, Some(tab), window, cx);
            key
        }
        _ => put(root, &shown.grid.id, zone, Some(kind), window, cx)?,
    };
    close(root, window, cx);
    if on_screen(root) {
        super::show_grid(root, shown.campaign, &shown.grid.id);
        // A pointer press on a tab keeps the keyboard where it was.
        if side != Side::Tab || window.last_input_was_keyboard() {
            super::arrange::focus(root, &reveal, window, cx);
        }
        root.pages.screen.grid(&reveal.grid).reveal = Some(reveal.tile);
    } else {
        let from = (root.app.page, root.app.screen.revision());
        root.pages.screen.pinned = Some(Pinned { from, chose });
    }
    Ok(())
}

fn chosen_words(root: &SplatRoot, shown: &ShownGrid, tile: &str, tab: &str, kind: &Kind) -> String {
    let tabs = shown.grid.tile(tile).map_or(&[][..], |tile| &tile.tabs);
    let other = tabs.iter().find(|other| other.id != tab);
    let with = other.map(|other| format!(", with “{}”", super::live_title(root, &other.kind)));
    let (title, with) = (super::live_title(root, kind), with.unwrap_or_default());
    format!("Selected “{title}” in {}{with}.", shown.label())
}

fn map(
    root: &SplatRoot,
    picker: &Picker,
    titles: &super::Titles,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let grid = &picker.shown.grid;
    let splits = |tile: &str, side: Side| {
        let mut zones = picker.zones.iter();
        zones.any(|zone| zone.side == side && zone.tile.as_deref() == Some(tile))
    };
    // Each target keeps its least size, also in the shortest tile.
    let least = |rows: u32, targets: f32| (MIN_TARGET * targets + XS) / rows as f32;
    let tiles = grid.tiles.iter().map(|tile| {
        let targets = if splits(&tile.id, Side::Top) { 3. } else { 1. };
        least(tile.place.span.rows, targets)
    });
    let free = picker.zones.iter().filter(|zone| zone.side == Side::Free);
    let free = free.map(|zone| least(zone.place.span.rows, 1.));
    let pitch = tiles.chain(free).fold(px(0.), gpui::Pixels::max);
    let count = picker.rows.height as f32;
    let room = window.viewport_size().height - theme::DIALOG_INSET * 2.0 - theme::XXL * 7.0;
    let room = room.max(MIN_TARGET);
    let row = (room / count).floor().min(MIN_TARGET + XS).max(pitch);
    let part = |cols: u16| relative(f32::from(cols) / f32::from(screen::COLUMNS));
    let rect = |place: Place| {
        div()
            .absolute()
            .left(part(place.col))
            .top(row * picker.rows.of(place.row) as f32)
            .w(part(place.span.cols))
            .h(row * place.span.rows as f32)
            .p(XS * 0.5)
    };
    let mut map = div().relative().w_full().h(row * count);
    for tile in &grid.tiles {
        let title = kit::text::one_line(Type::Small, c.muted, titles[&tile.id].to_string());
        let frame = kit::h_flex().size_full().justify_center();
        let frame = frame.border(theme::HAIRLINE_WIDTH).border_color(c.rule);
        map = map.child(rect(tile.place).child(frame.child(title)));
    }
    let reveal = picker.reveal.take();
    for (at, zone) in picker.zones.iter().enumerate() {
        let tile = zone.tile(grid);
        let chosen = at == picker.at;
        let edge = MIN_TARGET;
        let inset = |side| match tile {
            Some(tile) if splits(&tile.id, side) => edge,
            _ => px(0.),
        };
        let target = kit::h_flex().id(("pin-zone", at)).absolute();
        let (target, icon) = match zone.side {
            Side::Left => (target.left_0().top_0().bottom_0().w(edge), icons::PREVIOUS),
            Side::Right => (target.right_0().top_0().bottom_0().w(edge), icons::NEXT),
            Side::Top => (target.top_0().left(edge).right(edge).h(edge), icons::UP),
            Side::Bottom => (
                target.bottom_0().left(edge).right(edge).h(edge),
                icons::DOWN,
            ),
            Side::Tab | Side::Free => {
                let target = target.left(inset(Side::Left)).right(inset(Side::Right));
                (target.top(inset(Side::Top)).bottom(inset(Side::Bottom)), "")
            }
        };
        let mark = if icon.is_empty() {
            let label = tile.map(|tile| titles[&tile.id].to_string());
            let label = label.unwrap_or_else(|| picker.free_place(zone.place));
            kit::text::one_line(Type::Small, c.text, label).into_any_element()
        } else {
            kit::icon(icon, Type::Body, c.text).into_any_element()
        };
        let target = target
            .justify_center()
            .overflow_hidden()
            .cursor_pointer()
            .border(theme::HAIRLINE_WIDTH)
            .border_color(if chosen { c.accent } else { c.rule })
            .bg(if chosen { c.hover } else { c.raised })
            .child(mark);
        let press = cx.listener(move |root, event: &gpui::ClickEvent, window, cx| {
            if let Some(picker) = &mut root.pages.screen.placement {
                let twice = event.click_count() == 2 && picker.at == at;
                picker.select(at);
                window.focus(&picker.focus, cx);
                if twice {
                    confirm(root, window, cx);
                }
                cx.notify();
            }
        });
        let words = zone.side.words().0;
        let label = match tile.map(|tile| &titles[&tile.id]) {
            Some(title) if zone.existing(root, grid, &picker.kind).is_some() => {
                format!("{SELECT_EXISTING} in {title}")
            }
            Some(title) => match zone.side {
                Side::Tab => format!("{words} to {title}"),
                Side::Top | Side::Bottom => format!("{words} {title}"),
                _ => format!("{words} of {title}"),
            },
            None => {
                let Place { col, row, .. } = zone.place;
                format!("New tile at column {}, row {}", col + 1, row + 1)
            }
        };
        let target = target
            .when(reveal && chosen, |target| {
                target.child(kit::reveal::reveal(kit::reveal::Align::Least))
            })
            .hover(move |style| style.border_color(c.accent))
            .on_click(press)
            .role(gpui::Role::Button)
            .aria_label(label.clone());
        let place = rect(tile.map_or(zone.place, |tile| tile.place));
        let target = div()
            .relative()
            .size_full()
            .child(kit::target(target, label));
        map = map.child(place.child(target));
    }
    if let Some(zone) = picker.zones.get(picker.at) {
        map = map.child(rect(zone.place).child(div().size_full().bg(c.accent).opacity(0.12)));
    }
    let keys = cx.listener(|root, event: &gpui::KeyDownEvent, window, cx| {
        let Some(picker) = root.pages.screen.placement.as_mut() else {
            return;
        };
        let last = picker.zones.len().saturating_sub(1);
        match event.keystroke.key.as_str() {
            "up" => picker.step(0, -1),
            "down" => picker.step(0, 1),
            "left" => picker.step(-1, 0),
            "right" => picker.step(1, 0),
            "pageup" => picker.select(picker.at.saturating_sub(1)),
            "pagedown" => picker.select((picker.at + 1).min(last)),
            "home" => picker.select(0),
            "end" => picker.select(last),
            "enter" => confirm(root, window, cx),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    });
    let area = div()
        .id("pin-map-keys")
        .h((row * count).min(room) + theme::FOCUS_WIDTH * 2.)
        .child(kit::scroll_column("placement-map", map).tracked(&picker.scroll))
        .on_key_down(keys);
    let focus = Some(picker.focus.clone());
    kit::focus::stop(area, "pin-map-keys".into(), focus, kit::focus::Ring::Border)
        .into_any_element()
}

pub(crate) fn dialog(
    root: &mut SplatRoot,
    window: &gpui::Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let Some(picker) = &root.pages.screen.placement else {
        return super::grid_search::dialog(root, window, cx);
    };
    let shown = &picker.shown;
    let button = kit::Button::quiet("pin-grid", shown.label().to_owned());
    let mut grids = kit::MenuButton::new("pin-grids", button.icon_after(icons::DOWN).fit());
    for (at, (id, name)) in shown.grids.iter().enumerate() {
        let show = cx.listener(move |root, _, window, cx| {
            if let Some(mut picker) = root.pages.screen.placement.take() {
                if let Some(shown) = root.app.screen.preview(picker.shown.campaign, at) {
                    picker.show(root, shown, window, cx);
                    window.focus(&picker.focus, cx);
                }
                root.pages.screen.placement = Some(picker);
                cx.notify();
            }
        });
        let item = kit::MenuItem::keyed(id.clone(), name.clone()).checked(at == shown.at);
        grids = grids.item(item.on_click(show));
    }
    let titles = super::destinations(root, &shown.grid);
    let selection = picker.selection(root);
    let existing =
        selection.is_ok_and(|zone| zone.existing(root, &shown.grid, &picker.kind).is_some());
    let description = match (selection, &picker.error) {
        (Err(why), _) => why.to_owned(),
        (_, Some(why)) => why.clone(),
        (Ok(zone), None) => match zone.tile.as_ref().map(|id| &titles[id]) {
            None => format!("New tile, {}", picker.free_place(zone.place)),
            Some(name) if existing => format!("Already pinned · {} · {name}", shown.label()),
            Some(name) => format!("{} {name}", zone.side.words().1),
        },
    };
    let confirm_words = match (&picker.error, existing) {
        (Some(_), _) if selection.is_ok() => "Try again",
        (_, true) => SELECT_EXISTING,
        _ => "Pin here",
    };
    let words = format!("Pin “{}” to", picker.kind.title());
    let words = kit::text::one_line(Type::Strong, colors().text, words);
    let help = "Arrows move. Page Up and Page Down step through places.";
    let refresh = (selection.err() == Some(CHANGED)).then(|| {
        let kind = picker.kind.clone();
        let refresh = kit::Button::secondary("pin-refresh", "Refresh map");
        refresh.on_click(cx.listener(move |root, _, window, cx| {
            close(root, window, cx);
            open(root, kind.clone(), window, cx);
        }))
    });
    let cancel = kit::Button::secondary("pin-cancel", "Cancel")
        .on_click(cx.listener(|root, _, window, cx| close(root, window, cx)));
    let confirm = kit::Button::primary("pin-confirm", confirm_words)
        .blocked(selection.err())
        .on_click(cx.listener(|root, _, window, cx| confirm(root, window, cx)));
    let dialog = kit::Dialog::new("pin-map", "Pin to DM screen")
        .wide(theme::LIST_MEASURE)
        .initial_focus(picker.focus.clone())
        .child(kit::h_flex().gap(S).child(words).child(grids))
        .child(kit::secondary_text(help))
        .child(map(root, picker, &titles, window, cx))
        .child(kit::secondary_text(description))
        .action(cancel);
    let dialog = refresh.into_iter().fold(dialog, kit::Dialog::action);
    let dialog = dialog
        .action(confirm)
        .on_escape(kit::on_window_act(cx, close));
    Some(dialog.present(window, cx))
}

pub(super) struct Drag {
    file: kit::drag::Entry,
    grid: String,
    revision: Revision,
    zone: Option<Zone>,
}

fn dragged(root: &SplatRoot, file: &kit::drag::Entry) -> Option<Kind> {
    let index = root.app.lookup.index()?;
    let at = index.at_entry_file(file).ok()?;
    let Resolved::One(found) = screen::resolve_at(&index, at) else {
        return None;
    };
    Some(match &file.heading {
        Some(heading) if file.folder == crate::lookup::Folder::Campaign => {
            let (target, heading) = (screen::Target::Note(file.path.clone()), heading.clone());
            Kind::Section(Section { target, heading })
        }
        _ => Kind::Entry(Pin::of(&index, found)),
    })
}

pub(super) fn drop_area(
    root: &mut SplatRoot,
    shown: &ShownGrid,
    content: AnyElement,
    height: f32,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let Some(gauge) = root.pages.screen.arrange.gauge else {
        return content;
    };
    let (grid, revision) = (shown.grid.id.clone(), shown.revision);
    let dragging = cx.has_active_drag();
    let drag = &mut root.pages.screen.drag;
    drag.take_if(|drag| !dragging || drag.grid != grid || drag.revision != revision);
    let moved = cx.listener(
        move |root, event: &gpui::DragMoveEvent<kit::drag::Entry>, window, cx| {
            let file = event.drag(cx).clone();
            let (Some(kind), Some(shown)) = (dragged(root, &file), super::shown(root)) else {
                return;
            };
            let mouse = event.event.position - event.bounds.origin;
            let (x, y) = (f32::from(mouse.x), f32::from(mouse.y));
            let seen = Seen::of(root, &shown.grid, window, cx);
            let zones = zones(&shown.grid, Some(&kind), &seen).into_iter();
            let zone = zones.filter(|zone| zone.keep.is_none()).find(|zone| {
                let rect = gauge.rect(zone.place);
                (rect.x..=rect.x + rect.width).contains(&x)
                    && (rect.y..=rect.y + rect.height).contains(&y)
            });
            let (grid, revision) = (shown.grid.id.clone(), shown.revision);
            root.pages.screen.drag = Some(Drag {
                file,
                grid,
                revision,
                zone,
            });
            cx.notify();
        },
    );
    let drag = root.pages.screen.drag.as_ref();
    let extra = drag.map_or(0., |_| gauge.row + super::GAP);
    let body = div()
        .id("pin-drop-area")
        .relative()
        .w_full()
        .h(px(height + extra))
        .child(content)
        .on_drag_move(moved);
    let Some((drag, zone)) = drag.and_then(|drag| Some((drag, drag.zone.as_ref()?))) else {
        return body.into_any_element();
    };
    let kind = dragged(root, &drag.file);
    let existing = kind.and_then(|kind| zone.existing(root, &shown.grid, &kind));
    let words = existing.map_or(zone.side.words().0, |_| SELECT_EXISTING);
    let words = kit::text(Type::Strong, colors().accent, words);
    let preview = super::boxed(gauge.rect(zone.place))
        .id("pin-drop-preview")
        .flex()
        .items_center()
        .justify_center()
        .border(theme::FOCUS_WIDTH)
        .border_color(colors().accent)
        .child(div().bg(colors().raised).p(S).child(words));
    let layer = div().id("pin-drop").absolute().inset_0().occlude();
    let dropped = cx.listener(|root, file: &kit::drag::Entry, window, cx| {
        if let Some(drag) = root.pages.screen.drag.take()
            && drag.file == *file
            && let Some(zone) = drag.zone
            && let Some(kind) = dragged(root, file)
            && super::acts_on(root, &drag.grid, false)
        {
            open(root, kind, window, cx);
            // The dialog stays only to say why the pin did not work.
            if let Some(picker) = &mut root.pages.screen.placement {
                picker.rows = Rows::new(&picker.shown.grid, std::slice::from_ref(&zone));
                (picker.zones, picker.at) = (vec![zone], 0);
                confirm(root, window, cx);
            }
        }
    });
    let mark = |_: &kit::drag::Entry| kit::drag::Mark::Into;
    let target = kit::drag::target(layer.child(preview), |_, _| true, mark, dropped);
    body.child(target).into_any_element()
}
