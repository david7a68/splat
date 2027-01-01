//! Pin an entry or a section: a map of the places in a grid, and the drop of a note on it.
use super::Pinned;
use super::{tabs, viewport::Drawn, viewport::Scene};
use crate::design::memo::Revision;
use crate::gui::theme::{self, Density, MIN_TARGET, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{self, Grid, Kind, New, Pin, Place, ShownGrid, Span, Tab, Tile, TileKey};
use crate::screen::{Section, Spec, new_id, resolved::Resolved};
use gpui::{
    AnyElement, Context, ElementId, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    Styled, Window, div, prelude::*, px, relative,
};
use std::cmp::Reverse;

/// The most that an edge takes of a tile, for a drop that splits it.
const EDGE: f32 = 48.;
const SELECT_EXISTING: &str = "Select existing tab";
const CHANGED: &str = "The grid changed. Refresh the map and choose again.";
const UNREADABLE: &str = "Fix DM screen.json before pinning.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    Tab,
    Left,
    Right,
    Top,
    Bottom,
    Free,
}

impl Side {
    const fn words(self) -> &'static str {
        match self {
            Self::Tab => "Add tab",
            Self::Left => "Split left",
            Self::Right => "Split right",
            Self::Top => "Split above",
            Self::Bottom => "Split below",
            Self::Free => "New tile",
        }
    }

    fn destination(self, title: &str) -> String {
        let words = self.words();
        match self {
            Self::Tab => format!("{words} to {title}"),
            Self::Left | Self::Right => format!("{words} of {title}"),
            Self::Top | Self::Bottom => format!("{words} {title}"),
            Self::Free => format!("{words}, {title}"),
        }
    }
}

#[derive(Clone)]
pub(super) struct Zone {
    tile: Option<String>,
    pub(super) side: Side,
    pub(super) place: Place,
    keep: Option<Place>,
}

impl Zone {
    fn tile<'a>(&self, grid: &'a Grid) -> Option<&'a Tile> {
        grid.tile(self.tile.as_ref()?)
    }

    fn existing(&self, root: &SplatRoot, grid: &Grid, kind: &Kind) -> Option<String> {
        let tile = self.tile(grid).filter(|_| self.side == Side::Tab)?;
        let tab = match kind {
            Kind::Entry(pin) => {
                let index = root.app.lookup.index()?;
                let Resolved::One(one) = pin.entry.resolve(&index) else {
                    return None;
                };
                tile.entry(&index, one)?
            }
            Kind::Section(section) => (tile.tabs.iter())
                .find(|tab| matches!(&tab.kind, Kind::Section(other) if other.same(section)))?,
            _ => return None,
        };
        Some(tab.id.clone())
    }

    pub(super) fn free(place: Place) -> Self {
        Self {
            tile: None,
            side: Side::Free,
            place,
            keep: None,
        }
    }

    fn new_tab(&self, kind: Option<Kind>) -> New {
        match (self.side, &self.tile, kind) {
            (Side::Tab, Some(tile), Some(kind)) => New::tab(tile, kind),
            (_, tile, kind) => {
                let tabs = kind.map(|kind| Tab::new("view", kind));
                New::Tile {
                    tile: Tile::new(new_id(), self.place, tabs.into_iter().collect()),
                    beside: tile.clone().zip(self.keep),
                }
            }
        }
    }
}

/// The splits in the menu of a tile.
pub(super) const SPLITS: [(&str, Side); 2] = [
    (Side::Right.words(), Side::Right),
    (Side::Bottom.words(), Side::Bottom),
];

/// The parts that a tile can give to a new one: the side, the part, and what the tile keeps.
fn parts(tile: &Tile, least: Span) -> Vec<(Side, Place, Place)> {
    let Place { col, row, span } = tile.place;
    let Span { cols, rows } = span;
    let mut out = Vec::new();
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
            out.push((side, part(at, 0, new, rows), part(rest, 0, old, rows)));
        }
    }
    if cols >= least.cols && rows >= least.rows + kept.rows {
        let new = (rows / 2).clamp(least.rows, rows - kept.rows);
        let old = rows - new;
        for (side, at, rest) in [(Side::Top, 0, new), (Side::Bottom, old, 0)] {
            out.push((side, part(0, at, cols, new), part(0, rest, cols, old)));
        }
    }
    out
}

/// An empty tile in a part of `tile`.
pub(super) fn split(tile: &Tile, side: Side) -> Option<New> {
    let parts = parts(tile, spec(None).least).into_iter();
    let (_, place, keep) = parts.into_iter().find(|(at, ..)| *at == side)?;
    let zone = Zone {
        tile: Some(tile.id.clone()),
        side,
        place,
        keep: Some(keep),
    };
    Some(zone.new_tab(None))
}

/// `None` is a tile with no tabs. It has the size of an entry, and is no tab of another tile.
fn spec(kind: Option<&Kind>) -> Spec {
    kind.map_or(screen::ENTRY, Kind::spec)
}

pub(super) fn zones(scene: &Scene, kind: Option<&Kind>) -> Vec<Zone> {
    let grid = scene.grid;
    let mut out = Vec::new();
    let Spec { least, default, .. } = spec(kind);
    for tile in grid.reading_order() {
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
        for (side, place, keep) in parts(tile, least) {
            add(side, place, Some(keep));
        }
    }
    // A free place goes up until it is at the top of the view, the end of a tile or the top of the
    // grid. The view is first, then the places across its top edge, the lowest first: a place hides
    // the later ones that it overlaps.
    let view = (0..least.rows).filter_map(|up| scene.first_row().checked_sub(up));
    let mut starts: Vec<_> = grid.tiles.iter().map(|tile| tile.place.end_row()).collect();
    starts.push(0);
    starts.sort_unstable();
    starts.dedup();
    let spans = (least.cols..=default.cols)
        .flat_map(|cols| (least.rows..=default.rows).map(move |rows| Span { cols, rows }));
    let mut free: Vec<Zone> = Vec::new();
    for row in view.chain(starts) {
        for col in 0..=screen::COLUMNS - least.cols {
            let places = spans.clone().filter_map(|span| Place::new(col, row, span));
            let places = places.filter(|place| {
                let clear = free.iter().all(|other| !other.place.overlaps(*place));
                clear && grid.is_free(*place, None)
            });
            let mut places: Vec<_> = places.map(Zone::free).collect();
            if !places.is_empty() {
                let at = best(scene, &places, kind);
                free.push(places.swap_remove(at));
            }
        }
    }
    out.extend(free);
    out
}

/// What the DM sees after an act that adds a tab.
pub(super) struct Outcome {
    pub(super) after: Drawn,
    grid: std::sync::Arc<Grid>,
    /// The tile that shows the new tab.
    pub(super) tile: String,
}

/// Make the act on a copy of the grid. A place that the write would refuse has no outcome. A tab in
/// front of Lookup opens it beside the page, which is not in the result: `Cost` has that place last.
/// A tile for the Lookup beside the page closes it there, which is not in the result either.
pub(super) fn outcome(scene: &Scene, zone: &Zone, kind: Option<&Kind>) -> Option<Outcome> {
    let new = zone.new_tab(kind.cloned());
    let tile = new.tile().to_owned();
    let grid = scene.screen.try_add(&scene.grid.id, new)?;
    let after = scene.draw(&grid, Some(&tile));
    Some(Outcome { after, grid, tile })
}

/// How much an act costs the DM. The first difference decides, and less is better.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Cost {
    /// The new tab is in front of the party, the live section, the fight, Lookup or the log.
    covers_watched: bool,
    /// Titles that were in view and are not, the new one when it is not, and a covered tab. A pin
    /// may cover a pin.
    lost: usize,
    /// The view moves to show the new tile.
    scrolls: bool,
    /// One of the tiles that the DM watches gets smaller than its usual size.
    cramped: bool,
    /// The height that each row loses.
    height: i64,
    covers_pin: bool,
    /// A tile gives a part.
    part: bool,
    /// The new tile is not whole in the view.
    cut: bool,
    /// The pixels of the new tile in view: more is better.
    seen: Reverse<i64>,
    /// The tile that gives a part moves too.
    moves: bool,
}

impl Cost {
    fn of(scene: &Scene, zone: &Zone, kind: Option<&Kind>) -> Option<Self> {
        let Outcome {
            after,
            grid,
            tile: new,
        } = outcome(scene, zone, kind)?;
        let now = &scene.now;
        let is_pin =
            |kind: &Kind| matches!(kind, Kind::Entry(_) | Kind::Section(_)) && !kind.is_log();
        let is_watched = |kind: &Kind| {
            use Kind::{CurrentScene, Lookup, Party, Run};
            matches!(kind, Party | CurrentScene | Run | Lookup)
        };
        let tile = zone.tile(scene.grid);
        let kinds = || tile.iter().flat_map(|tile| &tile.tabs).map(|tab| &tab.kind);
        let watched = kinds().any(is_watched);
        let covered = tile.filter(|_| zone.side == Side::Tab);
        let covered = covered.and_then(|tile| scene.front(tile));
        let covers_pin = covered.is_some_and(is_pin) && kind.is_some_and(is_pin);
        let others = scene.grid.tiles.iter().map(|tile| &tile.id);
        let others = others.filter(|id| now.titled(id) && **id != new);
        let titles = others.chain([&new]).filter(|id| !after.titled(id)).count();
        let lost = titles + usize::from(covered.is_some() && !covers_pin);
        let usual = kinds().map(|kind| kind.spec().default);
        let usual = usual.fold(Span { cols: 0, rows: 0 }, Span::max);
        Some(Self {
            covers_watched: covered.is_some() && (watched || kinds().any(Kind::is_log)),
            lost,
            scrolls: after.scroll != now.scroll || (after.scrolls && !now.scrolls),
            cramped: watched && zone.keep.is_some_and(|keep| !keep.holds(usual)),
            height: (scene.row(scene.grid) - scene.row(&grid)) as i64,
            covers_pin,
            part: zone.keep.is_some(),
            cut: !after.whole(&new),
            seen: Reverse(after.part(&new)),
            moves: matches!(zone.side, Side::Left | Side::Top),
        })
    }
}

/// The zone that a new tab takes unless the DM chooses another: the one with the least cost. There
/// is always a zone: a new row at the foot of the grid.
pub(super) fn best(scene: &Scene, zones: &[Zone], kind: Option<&Kind>) -> usize {
    let costs = zones.iter().enumerate();
    let costs = costs.filter_map(|(at, zone)| Some((Cost::of(scene, zone, kind)?, at)));
    costs.min().map_or(0, |(_, at)| at)
}

/// The place of a new tile at the free cell that the DM pressed, or why it has no room there.
pub(super) fn place_here(
    grid: &Grid,
    at: super::arrange::FreeCell,
    kind: Option<&Kind>,
) -> Result<Place, String> {
    let spec = spec(kind);
    let place = grid.place_at(at, spec);
    place.ok_or_else(|| super::arrange::minimum_size("This tile", spec.least))
}

/// Add a tab or an empty tile at the free cell that the DM pressed, else in the best zone of a grid.
pub(super) fn add(
    root: &mut SplatRoot,
    grid: &str,
    kind: Option<Kind>,
    at: Option<super::arrange::FreeCell>,
    window: &Window,
    cx: &gpui::App,
) -> Result<TileKey, String> {
    let screen = root.app.screen.screen().map_err(|why| why.headline())?;
    let held = screen.grid(grid);
    let held = held.ok_or("This grid is no longer in DM screen.json.")?;
    let here = at.map(|at| place_here(held, at, kind.as_ref()));
    let zone = here.transpose()?.map(Zone::free).unwrap_or_else(|| {
        let scene = Scene::of(root, held, window, cx);
        let mut zones = zones(&scene, kind.as_ref());
        zones.swap_remove(best(&scene, &zones, kind.as_ref()))
    });
    tabs::put(root, grid, zone.new_tab(kind))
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

/// The play grid is only a preview when the chosen grid disappeared during a refresh.
enum Destination {
    Chosen,
    Missing,
}

pub(super) struct Picker {
    destination: Destination,
    shown: ShownGrid,
    kind: Kind,
    /// The original entry, even after a new index or a refresh of the grid.
    file: Option<crate::lookup::EntryFile>,
    zones: Vec<Zone>,
    rows: Rows,
    pub(super) at: usize,
    origin: Option<FocusHandle>,
    focus: FocusHandle,
    error: Option<String>,
    pub(super) scroll: gpui::ScrollHandle,
    reveal: std::cell::Cell<bool>,
}

impl Picker {
    fn show(&mut self, root: &SplatRoot, shown: ShownGrid, window: &Window, cx: &gpui::App) {
        let (grid, kind) = (&shown.grid, Some(&self.kind));
        let scene = Scene::of(root, grid, window, cx);
        self.zones = zones(&scene, kind);
        self.rows = Rows::new(grid, &self.zones);
        let existing = |zone: &Zone| zone.existing(root, grid, &self.kind).is_some();
        let at = self.zones.iter().position(existing);
        let at = at.unwrap_or_else(|| best(&scene, &self.zones, kind));
        self.shown = shown;
        self.scroll = Default::default();
        self.select(at);
    }

    fn select(&mut self, at: usize) {
        self.at = at;
        self.error = None;
        self.reveal.set(true);
    }

    fn grid_id(&self) -> Option<&str> {
        match self.destination {
            Destination::Chosen => Some(&self.shown.grid.id),
            Destination::Missing => None,
        }
    }

    fn stale(&self, root: &SplatRoot) -> Option<&'static str> {
        (self.shown.revision != root.app.screen.revision()).then_some(CHANGED)
    }

    fn selection(&self, root: &SplatRoot) -> Result<&Zone, &'static str> {
        if let Some(why) = self.stale(root) {
            return Err(why);
        }
        self.grid_id()
            .ok_or("That grid is gone. Choose another grid.")?;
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
        // Each edge has only one place per row. Between the edges,
        // use the same column and row numbers as the spoken destination.
        let across = match place.col {
            0 => "left".to_owned(),
            col if col + place.span.cols == screen::COLUMNS => "right".to_owned(),
            col => format!("column {}", col + 1),
        };
        match place.row {
            0 => format!("top {across}"),
            row if row == self.shown.grid.end_row() => format!("bottom {across}"),
            row => format!("row {}, {across}", row + 1),
        }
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
    let Some(shown) = super::grid_to_pin(root) else {
        return;
    };
    let mut picker = Picker {
        destination: Destination::Chosen,
        shown: shown.clone(),
        file: super::pinned_entry(root, &kind).and_then(|(index, at)| index.entry_file(at)),
        kind,
        zones: Vec::new(),
        rows: Rows::default(),
        at: 0,
        origin: kit::pane_step::holder(window, cx),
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

pub(crate) const PIN: &str = "Pin…";
pub(crate) const PIN_MENU: &str = "Pin to DM screen…";
pub(crate) const PIN_NAME: &str = "Pin to DM screen";
const PIN_SECTION: &str = "Pin section…";

pub(crate) fn pin_control(element: impl Into<ElementId>) -> kit::Button {
    kit::Button::quiet(element, PIN)
        .icon(icons::PIN)
        .density(Density::Read)
        .name(PIN_NAME)
        .hint(PIN_NAME)
}

pub(crate) fn section_pins(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Option<gpui::Div> {
    let file = root.app.lookup.reading_section()?;
    let Kind::Section(section) = dragged(root, &file)? else {
        return None;
    };
    let issue = super::tiles::section::pin_issue(root, &section);
    let unreadable = root.app.screen.screen().is_err().then_some(UNREADABLE);
    let whole = pin_button(
        root,
        root.app.lookup.current_id()?,
        None,
        pin_control("lookup-world-pin").flush(),
        cx,
    )?;
    let hint = format!("Pin “{}” to the DM screen", section.heading);
    let button = kit::Button::quiet("lookup-pin-section", PIN_SECTION)
        .density(Density::Read)
        .hint(hint)
        .blocked(unreadable.or(issue))
        .on_click(cx.listener(move |root, _, window, cx| {
            open(root, Kind::Section(section.clone()), window, cx);
        }));
    let section = kit::button::flush_line([button]);
    Some(kit::wrapping_row().gap(XS).child(section).child(whole))
}

/// The file of an entry that the DM screen can have, and why its pin waits.
pub(crate) fn pins(
    root: &SplatRoot,
    id: uuid::Uuid,
) -> Option<(crate::lookup::EntryFile, Option<&'static str>)> {
    root.app.campaigns.active_id()?;
    let index = root.app.lookup.index()?;
    let at = index.position(id)?;
    let single = matches!(screen::resolve_at(&index, at), Resolved::One(_));
    let blocked = match root.app.screen.screen() {
        Err(_) => Some(UNREADABLE),
        Ok(_) => (!single).then_some("More than one file has this entry."),
    };
    Some((index.entry_file(at)?, blocked))
}

pub(crate) fn pin_file(
    root: &mut SplatRoot,
    file: &crate::lookup::EntryFile,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if let Some(kind) = dragged(root, file) {
        open(root, kind, window, cx);
    }
}

/// Pin the entry of a row, from its menu.
pub(crate) fn pin_command(root: &SplatRoot, id: uuid::Uuid) -> Option<kit::RowCommand<SplatRoot>> {
    let (file, _) = pins(root, id)?;
    command(root, &file, None)
}

/// Pin what a row names, from its menu: the entry, or the one section that the row shows.
pub(crate) fn file_command(
    root: &mut SplatRoot,
    file: &crate::lookup::EntryFile,
) -> Option<kit::RowCommand<SplatRoot>> {
    let issue = match dragged(root, file) {
        Some(Kind::Section(section)) => super::tiles::section::pin_issue(root, &section),
        _ => None,
    };
    command(root, file, issue)
}

fn command(
    root: &SplatRoot,
    file: &crate::lookup::EntryFile,
    issue: Option<&'static str>,
) -> Option<kit::RowCommand<SplatRoot>> {
    let (_, blocked) = pins(root, file.id)?;
    let label = match file.heading {
        Some(_) => PIN_SECTION,
        None => PIN_MENU,
    };
    let clue = file_clue(root, file.id);
    let file = file.clone();
    let press = move |root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>| {
        pin_file(root, &file, window, cx);
    };
    Some(pin_item(label, clue, press).blocked(blocked.or(issue)))
}

pub(crate) fn file_clue(root: &SplatRoot, id: uuid::Uuid) -> Option<String> {
    let index = root.app.lookup.index()?;
    index.items[index.position(id)?]
        .file_clue
        .as_deref()
        .map(str::to_owned)
}

/// The command to pin a row, in its place in the menu.
pub(crate) fn pin_item(
    label: &'static str,
    clue: Option<String>,
    press: impl Fn(&mut SplatRoot, &mut Window, &mut Context<SplatRoot>) + 'static,
) -> kit::RowCommand<SplatRoot> {
    let command = kit::RowCommand::menu(label, press).at(kit::key_list::Place::Pin);
    match clue {
        Some(file) => command.detail(file),
        None => command,
    }
}

/// Pin a section of a note, from the menu of its heading.
pub(crate) fn section_command(
    section: Section,
    blocked: Option<&'static str>,
) -> kit::RowCommand<SplatRoot> {
    let press = move |root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>| {
        open(root, Kind::Section(section.clone()), window, cx);
    };
    pin_item(PIN_MENU, None, press).blocked(blocked)
}

/// The button and its source to drag. `waits` is the reason of the page.
pub(crate) fn pin_button(
    root: &SplatRoot,
    id: uuid::Uuid,
    waits: Option<gpui::SharedString>,
    button: kit::Button,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let (file, blocked) = pins(root, id)?;
    let blocked = waits.or(blocked.map(Into::into));
    let index = root.app.lookup.index()?;
    let item = &index.items[index.position(id)?];
    let name = item.name_with_file();
    let button = if item.file_clue.is_some() {
        button.name(format!("{PIN_NAME} · {name}"))
    } else {
        button
    };
    let target = file.clone();
    let free = blocked.is_none();
    // Only the screen has tiles to drop it on.
    let button = match free && on_screen(root) {
        true => button.hint(format!("{PIN_NAME}. Drag it onto a tile.")),
        false => button,
    };
    let button = button
        .blocked(blocked)
        .on_click(cx.listener(move |root, _, window, cx| pin_file(root, &target, window, cx)));
    let button = div().id(("drag-pin", id.as_u128() as u64)).child(button);
    let ghost = kit::drag::Ghost::new(icons::PIN, name);
    let source = kit::drag::source(button, free.then_some((file, ghost)));
    Some(source.into_any_element())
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
    match &kind {
        Kind::Section(section) => super::tiles::section::check_pin(root, section)?,
        Kind::Entry(pin) => {
            let file = picker
                .file
                .as_ref()
                .ok_or("Choose the entry again in Lookup.")?;
            let index = root
                .app
                .lookup
                .index()
                .ok_or_else(|| format!("Wait for Lookup to read {}.", file.path))?;
            pin.check(&index, file)?;
        }
        _ => {}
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
            let words = chosen_words(root, &shown, &key.tile, &kind);
            chose = Some((words, super::Leads::Tab(key.with(&tab))));
            super::select_tab(root, &key, Some(tab));
            key
        }
        _ => {
            let key = tabs::put(root, &shown.grid.id, zone.new_tab(Some(kind)))?;
            if !on_screen(root)
                && let Some(to) = super::current_tab(root, &key)
            {
                let acts = &mut root.app.screen.acts;
                acts.offer(super::SHOW, move |screen| screen.show = Some(to.clone()));
            }
            key
        }
    };
    close(root, window, cx);
    root.pages.screen.grid(&reveal.grid).reveal = Some(reveal.tile.clone());
    if on_screen(root) {
        root.pages.screen.fresh = Some((reveal.clone(), root.app.screen.revision()));
        super::show_grid(root, shown.campaign, &shown.grid.id);
        // A pointer press on a tab keeps the keyboard where it was.
        if side != Side::Tab || window.last_input_was_keyboard() {
            super::arrange::focus(root, &reveal, window, cx);
        }
    } else {
        let from = (root.app.page, root.app.screen.revision());
        let chose = chose.map(|(words, leads)| (crate::design::ResultOrder::issue(), words, leads));
        root.pages.screen.pinned = Some(Pinned { from, chose });
    }
    Ok(())
}

fn chosen_words(root: &SplatRoot, shown: &ShownGrid, tile: &str, kind: &Kind) -> String {
    let title = super::live_title(root, kind);
    let with = super::destinations(root, &shown.grid)
        .remove(tile)
        .filter(|destination| *destination != title)
        .map(|destination| format!(", with “{destination}”"))
        .unwrap_or_default();
    format!("“{title}” is on the DM screen{with} in {}.", shown.label())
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
    // Leave room for the refusal as well as the destination and retry.
    let feedback = if picker.error.is_some() {
        theme::XXL * 2.0
    } else {
        px(0.)
    };
    let room = (room - feedback).max(MIN_TARGET);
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
    let issue = picker.selection(root).err();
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
        let label = match tile.map(|tile| &titles[&tile.id]) {
            Some(title) if zone.existing(root, grid, &picker.kind).is_some() => {
                format!("{SELECT_EXISTING} in {title}")
            }
            Some(title) => zone.side.destination(title),
            None => {
                let Place { col, row, .. } = zone.place;
                format!("New tile at column {}, row {}", col + 1, row + 1)
            }
        };
        let selected = chosen && issue.is_none();
        let target = target
            .aria_selected(selected)
            .when(selected, |target| {
                target.aria_active_descendant().when_some(
                    picker.error.clone().or_else(|| match &picker.kind {
                        Kind::Entry(pin) => Some(pin.name.clone()),
                        _ => None,
                    }),
                    |target, why| target.aria_description(why),
                )
            })
            .when(reveal && chosen, |target| {
                target.child(kit::reveal::reveal(kit::reveal::Align::Least))
            })
            .hover(move |style| style.border_color(c.accent))
            .on_click(press);
        let place = rect(tile.map_or(zone.place, |tile| tile.place));
        let target = div().relative().size_full().child(kit::named_target(
            target,
            gpui::Role::Button,
            label,
        ));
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
        .role(gpui::Role::Group)
        .aria_label(issue.unwrap_or("Pin destination"))
        .h((row * count).min(room) + theme::FOCUS_WIDTH * 2.)
        .child(kit::scroll_column("placement-map", map).tracked(&picker.scroll))
        .on_key_down(keys);
    let focus = Some(picker.focus.clone());
    kit::focus::stop(area, "pin-map-keys".into(), focus, kit::focus::Ring::Border)
        .into_any_element()
}

/// A menu item names a grid in this revision. Only Refresh can cross revisions.
fn select_grid(
    root: &mut SplatRoot,
    choice: Option<(&str, Revision)>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let Some(current) = super::grid_to_pin(root) else {
        return;
    };
    let Some(picker) = root.pages.screen.placement.as_ref() else {
        return;
    };
    if current.campaign != picker.shown.campaign {
        return;
    }
    let id = match choice {
        Some((_, seen)) if seen != current.revision => return,
        Some((id, _)) => Some(id),
        None => picker.grid_id(),
    };
    let at = current
        .grids
        .iter()
        .position(|(grid, _)| Some(grid.as_str()) == id);
    let chosen = at.and_then(|at| root.app.screen.preview(current.campaign, at));
    if let Some(mut picker) = root.pages.screen.placement.take() {
        picker.destination = match chosen {
            Some(_) => Destination::Chosen,
            None => Destination::Missing,
        };
        picker.show(root, chosen.unwrap_or(current), window, cx);
        window.focus(&picker.focus, cx);
        root.pages.screen.placement = Some(picker);
        cx.notify();
    }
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
    let selection = picker.selection(root);
    let stale = picker.stale(root);
    let label = picker.grid_id().map_or("Choose a grid", |_| shown.label());
    let button = kit::Button::quiet("pin-grid", label.to_owned()).blocked(stale);
    let mut grids = kit::MenuButton::new("pin-grids", button.icon_after(icons::DOWN).fit());
    for (id, name) in &shown.grids {
        let item = kit::MenuItem::keyed(id.clone(), name.clone())
            .checked(picker.grid_id() == Some(id.as_str()))
            .blocked(stale);
        let (id, revision) = (id.clone(), shown.revision);
        let show = cx.listener(move |root, _, window, cx| {
            select_grid(root, Some((&id, revision)), window, cx);
        });
        grids = grids.item(item.on_click(show));
    }
    let titles = super::destinations(root, &shown.grid);
    let existing =
        selection.is_ok_and(|zone| zone.existing(root, &shown.grid, &picker.kind).is_some());
    let description = selection
        .ok()
        .map(|zone| match zone.tile.as_ref().map(|id| &titles[id]) {
            None => zone.side.destination(&picker.free_place(zone.place)),
            Some(name) if existing => format!("Already pinned · {} · {name}", shown.label()),
            Some(name) => zone.side.destination(name),
        });
    let error = selection.err().or(picker.error.as_deref());
    let refusal = error.map(|why| kit::Message::new(kit::Tone::Error, why.to_owned()));
    let confirm_words = match (&picker.error, existing) {
        (Some(_), _) if selection.is_ok() => "Try again",
        (_, true) => SELECT_EXISTING,
        _ => "Pin here",
    };
    let words = format!("Pin “{}” to", picker.kind.title());
    let words = kit::text::one_line(Type::Strong, colors().text, words);
    let help = "Arrows move. Page Up and Page Down step through places.";
    let refresh = stale.map(|_| {
        let refresh = kit::Button::secondary("pin-refresh", "Refresh map");
        refresh.on_click(cx.listener(|root, _, window, cx| select_grid(root, None, window, cx)))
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
        .children(description.map(kit::secondary_text))
        .children(refusal)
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
    stack: Option<Vec<(String, screen::Rect)>>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let Some(gauge) = root.pages.screen.arrange.gauge else {
        return content;
    };
    let (grid, revision) = (shown.grid.id.clone(), shown.revision);
    let dragging = cx.has_active_drag();
    let drag = &mut root.pages.screen.drag;
    drag.take_if(|drag| !dragging || drag.grid != grid || drag.revision != revision);
    let split = stack.is_none();
    let edge = move |side: Side, place: Place| {
        let mut rect = gauge.rect(place);
        let across = matches!(side, Side::Left | Side::Right);
        let length = if across {
            &mut rect.width
        } else {
            &mut rect.height
        };
        let (whole, part) = (*length, (*length / 4.).min(EDGE));
        *length = part;
        match side {
            Side::Right => rect.x += whole - part,
            Side::Bottom => rect.y += whole - part,
            _ => {}
        }
        split.then_some(rect)
    };
    // In one column a drag has only the tiles: the map shows the free places of the grid.
    let place = std::rc::Rc::new(move |zone: &Zone| match &stack {
        None => Some(gauge.rect(zone.place)),
        Some(stack) => {
            let tile = zone.tile.as_ref()?;
            Some(stack.iter().find(|(id, _)| id == tile)?.1)
        }
    });
    let place_of = place.clone();
    let moved = cx.listener(
        move |root, event: &gpui::DragMoveEvent<kit::drag::Entry>, window, cx| {
            let file = event.drag(cx).clone();
            let (Some(kind), Some(shown)) = (dragged(root, &file), super::shown(root)) else {
                return;
            };
            let mouse = event.event.position - event.bounds.origin;
            let (x, y) = (f32::from(mouse.x), f32::from(mouse.y));
            let mut zones = zones(&Scene::of(root, &shown.grid, window, cx), Some(&kind));
            // The edge of a tile gives a part of it, and comes before the tile.
            zones.sort_by_key(|zone| zone.keep.is_none());
            let zone = zones.into_iter().find(|zone| {
                let rect = match zone.keep {
                    None => place_of(zone),
                    Some(_) => zone
                        .tile(&shown.grid)
                        .and_then(|tile| edge(zone.side, tile.place)),
                };
                rect.is_some_and(|rect| {
                    (rect.x..=rect.x + rect.width).contains(&x)
                        && (rect.y..=rect.y + rect.height).contains(&y)
                })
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
    let over = drag.and_then(|drag| {
        let zone = drag.zone.as_ref()?;
        Some((drag, zone, place(zone)?))
    });
    let Some((drag, zone, rect)) = over else {
        return body.into_any_element();
    };
    let kind = dragged(root, &drag.file);
    let existing = kind.and_then(|kind| zone.existing(root, &shown.grid, &kind));
    let words = existing.map_or(zone.side.words(), |_| SELECT_EXISTING);
    let words = kit::text(Type::Strong, colors().accent, words);
    let preview = super::boxed(rect)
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
    let target = kit::drag::target(
        layer.child(preview),
        |_: &kit::drag::Entry, _| true,
        dropped,
    );
    body.child(target).into_any_element()
}
