//! The tabs of one tile: the strip, the tab menu and the menu that adds a tab.
use super::settings::{self, Field, SettingsKind};
use super::{acts_on, on_grid, taken, tiles::entries};
use crate::gui::theme::{self, Density, MIN_TARGET, S, Type, UNDERLINE_WIDTH, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{ENTRY, Grid, Kind, New, Selection, Span, Tab, TabKey, Tile, TileKey};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, ScrollHandle, Window, div,
    prelude::*, px,
};
use kit::WithTooltip as _;
use std::{cell::Cell, rc::Rc};

/// The most that a name takes in a line that scrolls, and the room that it has beside the
/// buttons of a tile.
pub(super) const NAME_MOST: Pixels = px(160.0);
/// The place of the count of new rolls.
const MARK: Pixels = px(crate::design::ICON_SLOT + crate::design::XS);

#[derive(Default)]
pub(crate) struct State {
    scroll: ScrollHandle,
    width: Rc<Cell<Pixels>>,
    /// What `N more` takes from the line beyond the menu button of a line with room for all tabs.
    more: Pixels,
    /// The tab that the line showed last, where it ended and the width of the line.
    revealed: Option<(String, Pixels, Pixels)>,
    pub(crate) search: Option<entries::Search>,
}

pub(super) fn actions_id(key: &TileKey) -> ElementId {
    id(key, "tab-actions")
}

fn id(key: &TileKey, suffix: &str) -> ElementId {
    ElementId::Name(format!("screen-{}-{}-tabs-{suffix}", key.grid, key.tile).into())
}

pub(super) fn choose(
    root: &mut SplatRoot,
    key: &TabKey,
    window: &mut Window,
    cx: &mut gpui::App,
) -> bool {
    let shown = show(root, key, window, cx);
    if shown {
        let lookup = root
            .app
            .screen
            .tab(key)
            .is_some_and(|tab| tab.kind == Kind::Lookup);
        if !lookup {
            root.pages.screen.lookup_trip = super::LookupTrip::Idle;
        }
        focus(root, &key.tile, window, cx);
    }
    shown
}

/// Put the tab in front. The keyboard stays where it is, and goes to the tile when its
/// control goes.
pub(super) fn show(
    root: &mut SplatRoot,
    key: &TabKey,
    window: &mut Window,
    cx: &mut gpui::App,
) -> bool {
    if root.app.screen.tab(key).is_none() {
        return false;
    }
    if super::current_tab(root, &key.tile).as_ref() != Some(key) {
        if !can_leave(root, &key.tile, window, cx) {
            return false;
        }
        super::select_tab(root, &key.tile, Some(key.tab.clone()));
    }
    true
}

pub(super) fn focus(root: &mut SplatRoot, key: &TileKey, window: &mut Window, cx: &mut gpui::App) {
    let focus = root.pages.screen.tile(key, cx).focus.clone();
    window.focus(&focus, cx);
}

/// An input method that still composes a word holds its tab.
pub(super) fn can_leave(
    root: &SplatRoot,
    tile: &TileKey,
    window: &mut Window,
    cx: &mut gpui::App,
) -> bool {
    super::current_tab(root, tile)
        .is_none_or(|key| !super::tiles::composing_in(root, &key, window, cx))
}

/// A composition can keep the current tab. A search stays open until the add succeeds.
pub(super) fn add(
    root: &mut SplatRoot,
    key: &TileKey,
    kind: Kind,
    window: &mut Window,
    cx: &mut gpui::App,
) -> Result<Option<TileKey>, String> {
    if !can_leave(root, key, window, cx) {
        return Ok(None);
    }
    put(root, &key.grid, New::tab(&key.tile, kind)).map(Some)
}

/// Add a tile, or a tab in front of the others, and answer the tile that shows it.
pub(super) fn put(root: &mut SplatRoot, grid: &str, new: New) -> Result<TileKey, String> {
    let key = TileKey {
        grid: grid.to_owned(),
        tile: new.tile().to_owned(),
    };
    if let New::Tab { tab, .. } = &new {
        let tab = tab.id.clone();
        let before = super::current_tab(root, &key).map(|tab| tab.tab);
        let title = before.as_ref().and_then(|_| {
            let grid = root.app.screen.screen().ok()?.grid(grid)?;
            super::destinations(root, grid).remove(&key.tile)
        });
        let shows = Selection {
            tile: key.clone(),
            tab: before,
            title,
        };
        root.app.screen.add(grid, new, Some(shows))?;
        super::select_tab(root, &key, Some(tab));
    } else {
        root.app.screen.add(grid, new, None)?;
    }
    if let Some(visit) = &mut root.pages.screen.grid(grid).visit {
        visit.added.push(key.tile.clone());
    }
    Ok(key)
}

pub(super) fn remove(
    root: &mut SplatRoot,
    key: &TabKey,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if can_leave(root, &key.tile, window, cx) {
        if root
            .app
            .screen
            .tile(&key.tile)
            .is_some_and(|tile| tile.tabs.len() == 1 && tile.tab(&key.tab).is_some())
        {
            return super::arrange::remove(root, &key.tile, window, cx);
        }
        let next = root.app.screen.remove_tab(key);
        if let Some(next) = taken(root, next) {
            super::select_tab(root, &key.tile, next);
        }
        focus(root, &key.tile, window, cx);
    }
}

pub(super) fn move_items(
    mut menu: kit::MenuButton,
    key: &TabKey,
    tile: &Tile,
    arranging: bool,
    cx: &mut Context<SplatRoot>,
) -> kit::MenuButton {
    let at = tile.tabs.iter().position(|tab| tab.id == key.tab);
    let ends = [
        ("left", false, at == Some(0)),
        ("right", true, at == tile.tabs.len().checked_sub(1)),
    ];
    for (side, later, at_end) in ends {
        let verb = if arranging { "Move tab" } else { "Move" };
        let words = format!("{verb} {side}");
        let target = key.clone();
        let act = on_grid(cx, &key.tile.grid, arranging, move |root, window, cx| {
            let moved = root.app.screen.move_tab(&target, later);
            taken(root, moved);
            focus(root, &target.tile, window, cx);
        });
        let why = at_end.then_some("The tab is at this end.");
        menu = menu.item(kit::MenuItem::new(words).blocked(why).on_click(act));
    }
    menu
}

pub(super) fn remove_item(
    key: &TabKey,
    arranging: bool,
    cx: &mut Context<SplatRoot>,
) -> kit::MenuItem {
    let target = key.clone();
    let act = on_grid(cx, &key.tile.grid, arranging, move |root, window, cx| {
        remove(root, &target, window, cx);
    });
    kit::MenuItem::new("Remove tab").removal().on_click(act)
}

pub(super) fn tab_actions(
    root: &mut SplatRoot,
    (key, kind): &(TabKey, Kind),
    (tile, line): (&Tile, Option<&Line>),
    compact: bool,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, bool) {
    let name = super::shown_name(root, kind);
    let label = format!("Tab actions for {name}");
    let line = line.filter(|line| !line.fits);
    let state = root
        .pages
        .screen
        .tile_if(&key.tile)
        .filter(|_| line.is_some());
    let whole = state.map(|state| whole_tabs(&state.tabs.scroll, tile.tabs.len()));
    let hidden = whole.into_iter().flatten().filter(|whole| !whole).count();
    let menu_id = actions_id(&key.tile);
    let trigger = id(&key.tile, "tab-actions-button");
    let mut menu = if hidden > 0 {
        let words = match compact {
            true => hidden.to_string(),
            false => format!("{hidden} more"),
        };
        let button = kit::Button::quiet(trigger, words)
            .compact()
            .density(Density::Read)
            .name(label)
            .hint(format!("{hidden} more tabs and tab actions"))
            .hint_above();
        // The widths are rounded: one pixel less, so that the line does not go to and fro.
        let more = button.width(window) - kit::IconButton::SIZE - px(1.);
        root.pages.screen.tile(&key.tile, cx).tabs.more = more.max(px(0.));
        let mut menu = kit::MenuButton::new(menu_id, button);
        let names = line.into_iter().flat_map(|line| &line.names.words);
        for (tab, (_, full)) in tile.tabs.iter().zip(names) {
            let target = key.tile.with(&tab.id);
            let show = on_grid(cx, &key.tile.grid, false, move |root, window, cx| {
                choose(root, &target, window, cx);
            });
            let item = kit::MenuItem::keyed(format!("show-{}", tab.id), full.clone());
            menu = menu.item(item.checked(tab.id == key.tab).on_click(show));
        }
        menu
    } else {
        let button = kit::IconButton::overflow(trigger, label)
            .hint("Tab actions")
            .hint_above();
        kit::MenuButton::new(menu_id, button)
    };
    if tile.tabs.len() > 1 {
        if compact
            && let Kind::Entry(pin) = kind
            && let Some((words, open)) = entries::open_out(root, key, pin, cx)
        {
            menu = menu.item(kit::MenuItem::new(words).on_click(open));
        }
        menu = move_items(menu, key, tile, false, cx);
    }
    if *kind == Kind::Party {
        menu = super::tiles::party::rest_menu(menu, root, key, window, cx);
    }
    if let Some(settings) = SettingsKind::of(kind) {
        let open = settings::on_settings(key, settings, cx);
        menu = menu.item(kit::MenuItem::new(settings.action()).on_click(open));
    }
    let mut remove = remove_item(key, false, cx);
    if matches!(kind, Kind::Section(_))
        && let Some(source) = super::source_name(root, kind)
    {
        remove = remove.detail(format!("{name} · {source}"));
    }
    (menu.item(remove).into_any_element(), hidden > 0)
}

pub(super) fn add_menu(
    key: &TileKey,
    tile: &Tile,
    grid: &Grid,
    arranging: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let (menu_id, add) = (id(key, "add-menu"), id(key, "add"));
    let menu = if !arranging && tile.tabs.is_empty() {
        kit::MenuButton::link(menu_id, kit::Link::new(add, "Add tab"))
    } else {
        let button = kit::IconButton::new(add, icons::ADD, "Add tab").hint_above();
        kit::MenuButton::new(menu_id, button)
    };
    let dest = Destination::Tile(key.clone(), arranging);
    catalog(menu, dest, Some(tile), grid, cx).into_any_element()
}

#[derive(Clone)]
pub(super) enum Destination {
    Tile(TileKey, bool),
    /// A tile, at the free cell that the DM pressed.
    NewTile(String, Option<super::arrange::FreeCell>),
}

pub(super) fn catalog(
    mut menu: kit::MenuButton,
    dest: Destination,
    tile: Option<&Tile>,
    grid: &Grid,
    cx: &mut Context<SplatRoot>,
) -> kit::MenuButton {
    let arranging = !matches!(dest, Destination::Tile(_, false));
    let cell = match &dest {
        Destination::NewTile(_, at) => *at,
        Destination::Tile(..) => None,
    };
    let small = |kind: Option<&Kind>, least: Span| match (cell, tile) {
        (Some(at), _) => super::placement::place_here(grid, at, kind).err(),
        (None, tile) => tile.and_then(|tile| too_small(tile, least)),
    };
    let to = dest.clone();
    let find = on_grid(cx, &grid.id, arranging, move |root, window, cx| match &to {
        Destination::Tile(key, false) => entries::open_search(root, key, cx),
        dest => super::grid_search::open(root, dest.clone(), window, cx),
    });
    let item = kit::MenuItem::new(ENTRY.title).detail(ENTRY.about);
    menu = menu.item(item.blocked(small(None, ENTRY.least)).on_click(find));
    let mut kinds = super::arrange::addable();
    // A second Party shows the same numbers. A second Section shows other words.
    kinds.sort_by_key(|kind| !matches!(kind, Kind::Section(_)) && grid.has(kind));
    for kind in kinds {
        let spec = kind.spec();
        let blocked = match &dest {
            _ if kind != Kind::Lookup || !grid.has(&Kind::Lookup) => small(Some(&kind), spec.least),
            Destination::Tile(..) => Some("This grid has the Lookup tab.".to_owned()),
            Destination::NewTile(..) => Some("This grid has the Lookup tile.".to_owned()),
        };
        let dest = dest.clone();
        let act = on_grid(
            cx,
            &grid.id,
            arranging,
            move |root, window, cx| match &dest {
                Destination::NewTile(grid, at) => {
                    super::arrange::add(root, grid, Some(kind.clone()), *at, window, cx);
                }
                Destination::Tile(key, _) if matches!(kind, Kind::Section(_)) => {
                    let field = Field::AddSection(key.grid.clone(), key.tile.clone());
                    settings::open(root, field, true, window, cx);
                }
                Destination::Tile(key, _) => {
                    let added = add(root, key, kind.clone(), window, cx);
                    taken(root, added);
                }
            },
        );
        let item = kit::MenuItem::new(spec.title).detail(spec.about);
        menu = menu.item(item.blocked(blocked).on_click(act));
    }
    menu
}

pub(super) fn too_small(tile: &Tile, body: Span) -> Option<String> {
    let (least, span) = (tile.least_with(body), tile.place.span);
    (span.cols < least.cols || span.rows < least.rows).then(|| {
        let Span { cols, rows } = least;
        format!("This tab needs at least {cols} columns and {rows} rows.")
    })
}

fn step(
    root: &mut SplatRoot,
    key: &TileKey,
    by: isize,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let next = root.app.screen.tile(key).and_then(|tile| {
        let shown = &super::selected(root, key, tile)?.id;
        let at = tile.tabs.iter().position(|tab| tab.id == *shown)?;
        let next = (at as isize + by).rem_euclid(tile.tabs.len() as isize);
        Some(key.with(&tile.tabs[next as usize].id))
    });
    next.is_some_and(|next| choose(root, &next, window, cx))
}

pub(super) fn key(
    root: &mut SplatRoot,
    key: &TileKey,
    words: &str,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    match words {
        "alt-n" if !root.app.screen.temporary() => entries::open_search(root, key, cx),
        "ctrl-tab" => drop(step(root, key, 1, window, cx)),
        "ctrl-shift-tab" => drop(step(root, key, -1, window, cx)),
        _ => return false,
    }
    true
}

pub(super) fn minimum_width() -> Pixels {
    kit::IconButton::SIZE * 3.0 + MIN_TARGET + S + XS
}

/// The names of a tile's tabs in this frame, and the width of each whole name.
pub(super) struct Names {
    words: Vec<(String, String)>,
    widths: Vec<Pixels>,
    marks: Pixels,
}

impl Names {
    pub fn of(
        root: &SplatRoot,
        tile: &Tile,
        section: Option<(&str, &str)>,
        window: &Window,
    ) -> Self {
        let words = super::tab_names(root, &tile.tabs, section);
        let names = words.iter();
        let widths = names.map(|(name, _)| super::tile::title_width(window, name));
        Self {
            widths: widths.collect(),
            marks: tile.tabs.iter().map(mark).sum(),
            words,
        }
    }

    fn padded(&self, padding: Pixels) -> impl Iterator<Item = Pixels> {
        self.widths
            .iter()
            .map(move |width| (*width + padding).max(MIN_TARGET))
    }

    /// The line that shows each name whole.
    fn whole(&self, padding: Pixels) -> Pixels {
        self.padded(padding).sum::<Pixels>() + self.marks
    }

    pub fn width(&self) -> Pixels {
        self.whole(XS * 2.)
    }

    pub fn title(&self, tile: &Tile, shown: &str) -> Option<String> {
        let at = tile.tabs.iter().position(|tab| tab.id == shown)?;
        Some(self.words[at].0.clone())
    }
}

/// The line of the tabs in this frame.
pub(super) struct Line {
    names: Names,
    width: Pixels,
    /// Each tab has its place, although a long name can be cut.
    fits: bool,
}

impl Line {
    /// `room` is the width before the first layout tells it.
    pub fn of(
        root: &mut SplatRoot,
        key: &TileKey,
        names: Names,
        room: Pixels,
        cx: &mut Context<SplatRoot>,
    ) -> Self {
        let state = &mut root.pages.screen.tile(key, cx).tabs;
        let (now, more) = (state.width.get(), std::mem::take(&mut state.more));
        let width = if now > px(0.) { now } else { room };
        let count = names.widths.len();
        let fits = |width: Pixels| {
            let share = (width - names.marks) / count.max(1) as f32;
            names.width() <= width || count <= 4 && share >= MIN_TARGET + S * 2.
        };
        let fits = fits(width + more);
        Self {
            names,
            width: if fits { width + more } else { width },
            fits,
        }
    }
}

/// The count of new rolls has its place at all times, so a roll moves no tab.
fn mark(tab: &Tab) -> Pixels {
    match tab.kind {
        Kind::Rolls => MARK,
        _ => px(0.),
    }
}

/// The most that one tab takes, so that all tabs fit. A long name gives way before a short one.
fn most_width(mut widths: Vec<Pixels>, mut room: Pixels) -> Pixels {
    widths.sort();
    let count = widths.len();
    for (at, width) in widths.into_iter().enumerate() {
        let share = room / (count - at) as f32;
        if width > share {
            return share;
        }
        room -= width;
    }
    Pixels::MAX
}

pub(super) fn strip(
    root: &mut SplatRoot,
    key: &TileKey,
    (tile, line): (&Tile, &Line),
    arranging: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let selected = super::selected(root, key, tile);
    let section = !arranging && selected.is_some_and(|tab| matches!(tab.kind, Kind::Section(_)));
    let shown = selected.map(|tab| tab.id.clone());
    let shown = shown.unwrap_or_default();
    let count = tile.tabs.len();
    let state = &root.pages.screen.tile(key, cx).tabs;
    let (handle, measured) = (state.scroll.clone(), state.width.clone());
    let Line { names, width, fits } = line;
    let (width, fits) = (*width, *fits);
    let control = kit::IconButton::SIZE;
    let share = (width - names.marks) / count.max(1) as f32;
    let least = control * 2. + MIN_TARGET + S * 2. + XS + names.marks;
    let arrows = !fits && width >= least;
    let close = fits && (share < NAME_MOST || names.whole(S * 2.) > width);
    let padding = if close { XS } else { S };
    // Keep one gap between names when that is enough to show every name in full.
    let right = if section && close && names.width() > width && names.whole(XS) <= width {
        px(0.)
    } else {
        padding
    };
    let widths: Vec<_> = names.padded(padding + right).collect();
    let state = &mut root.pages.screen.tile(key, cx).tabs;
    let most = match fits {
        true => most_width(widths.clone(), width - names.marks),
        false => NAME_MOST + padding * 2.,
    };
    if fits {
        handle.set_offset(Default::default());
        state.revealed = None;
    } else if let Some(at) = tile.tabs.iter().position(|tab| tab.id == shown) {
        // The name of a section can change in its tab, and move the tabs after it.
        let end = widths[..=at].iter().map(|width| (*width).min(most)).sum();
        let wanted = (shown.clone(), end, handle.bounds().size.width);
        if state.revealed.as_ref() != Some(&wanted) {
            handle.scroll_to_item(at);
            state.revealed = Some(wanted);
        }
    }
    let whole = whole_tabs(&handle, count);
    // The strip shows a tab only when it is whole, with its count.
    let view = if arrows { width - control * 2. } else { width };
    let row = kit::h_flex().id(id(key, "tabs")).flex_1().min_w_0();
    let mut row = row.overflow_x_scroll().track_scroll(&handle);
    for (at, (tab, names)) in tile.tabs.iter().zip(&names.words).enumerate() {
        let chosen = tab.id == shown;
        let drawn = one_tab(root, key, tab, names, chosen, arranging, cx)
            .pl(if at == 0 { XS } else { padding })
            .pr(right)
            .min_w(MIN_TARGET)
            .max_w((most + mark(tab)).min(view))
            .when(!fits || widths[at] <= most, |tab| tab.flex_none())
            .when(!whole[at], |tab| tab.invisible());
        if !chosen {
            row = row.child(drawn);
            continue;
        }
        let focus = kit::focus::own_stop(&id(key, "selection"), window, cx);
        let (tile_key, next_focus) = (key.clone(), focus.clone());
        // Delete on the only tab goes on to the tile.
        let removes = (arranging && tile.tabs.len() > 1).then(|| key.with(&tab.id));
        let keys = cx.listener(move |root, event: &gpui::KeyDownEvent, window, cx| {
            let by = match event.keystroke.key.as_str() {
                _ if event.keystroke.modifiers.modified() => return,
                "left" => -1,
                "right" => 1,
                "delete" => {
                    if let Some(tab) = &removes {
                        cx.stop_propagation();
                        remove(root, tab, window, cx);
                    }
                    return;
                }
                _ => return,
            };
            cx.stop_propagation();
            if acts_on(root, &tile_key.grid, arranging) && step(root, &tile_key, by, window, cx) {
                window.focus(&next_focus, cx);
                cx.notify();
            }
        });
        let drawn = drawn.on_key_down(keys);
        let ring = kit::focus::Ring::Border;
        row = row.child(kit::focus::tab_stop(drawn, &focus, ring, window, cx));
    }
    let edges = [false, true].map(|after| arrows && cut_tab(&handle, count, after).is_some());
    let arrow = |after: bool| {
        let (part, icon, words) = match after {
            false => ("tabs-left", icons::PREVIOUS, "More tabs before"),
            true => ("tabs-right", icons::NEXT, "More tabs after"),
        };
        let handle = handle.clone();
        let button = kit::IconButton::new(id(key, part), icon, words).hint_above();
        button.on_click(move |_, window, cx| {
            if let Some(at) = cut_tab(&handle, count, after)
                && let Some(tab) = handle.bounds_for_item(at)
            {
                let view = handle.bounds();
                let x = match after {
                    true => view.right() - tab.right(),
                    false => view.left() - tab.left(),
                };
                let x = x.clamp(-handle.max_offset().x, px(0.));
                handle.set_offset(gpui::point(x, px(0.)));
            }
            cx.stop_propagation();
            window.refresh();
        })
    };
    // Only a layout tells the width and the cut tabs. The next frame uses them.
    let settle = {
        let (handle, strip) = (handle.clone(), handle.bounds().size.width);
        kit::on_prepaint(move |bounds, window, _| {
            let resized = measured.replace(bounds.size.width) != bounds.size.width;
            if resized || handle.bounds().size.width != strip || whole_tabs(&handle, count) != whole
            {
                window.request_animation_frame();
            }
        })
    };
    let asks = kit::scroll::takes_asks(&handle, gpui::Axis::Horizontal);
    let view = kit::h_flex().flex_1().min_w_0().h_full();
    let view = view.child(asks.0).child(row).child(asks.1);
    let room = (arrows && !edges[1]).then(|| div().flex_none().size(control));
    kit::h_flex()
        .relative()
        .ml(-XS)
        .h(Density::Read.row())
        .children(edges[0].then(|| arrow(false)))
        .child(kit::target(view, format!("tabs {}", key.tile)))
        .children(edges[1].then(|| arrow(true)))
        .children(room)
        .child(settle)
        .into_any_element()
}

fn one_tab(
    root: &SplatRoot,
    key: &TileKey,
    tab: &Tab,
    (name, full): &(String, String),
    chosen: bool,
    arranging: bool,
    cx: &mut Context<SplatRoot>,
) -> gpui::Stateful<gpui::Div> {
    let c = colors();
    let rolls = tab.kind == Kind::Rolls;
    let unread = (rolls && !arranging).then(|| root.app.party.reader.rolls.unread());
    let unread = unread.unwrap_or(0);
    let ink = match (unread, chosen) {
        (1.., _) => c.accent,
        (_, true) => c.text,
        _ => c.muted,
    };
    let words = super::tile::tab_words(root, Some(&tab.kind), name, ink);
    let mark = rolls.then(|| {
        let count = (unread > 0).then(|| kit::text(Type::Numeral, ink, unread.to_string()));
        let slot = kit::h_flex().flex_none().w(theme::ICON_SLOT);
        slot.justify_center().children(count)
    });
    let drawn = kit::h_flex()
        .id(id(key, &tab.id))
        .relative()
        .gap(XS)
        .h(Density::Read.control())
        .role(gpui::Role::Tab)
        .aria_label(full.clone())
        .aria_selected(chosen)
        .child(div().min_w_0().child(words))
        .children(mark)
        .when(unread > 0, |tab| {
            tab.aria_description(format!("{unread} new"))
        })
        .with_tooltip(match unread {
            0 => full.clone(),
            count => format!("{name} · {count} new"),
        });
    let of = if tab.kind == Kind::CurrentScene {
        &tab.kind.title()
    } else {
        name
    };
    let drawn = kit::target_as(drawn, format!("tab {of}"), Some(gpui::Role::Tab));
    if chosen {
        let line = div().absolute().bottom_0().left(px(2.0)).right(px(2.0));
        return drawn.child(line.h(UNDERLINE_WIDTH).bg(c.accent));
    }
    let target = key.with(&tab.id);
    let show = on_grid(cx, &key.grid, arranging, move |root, window, cx| {
        choose(root, &target, window, cx);
    });
    let drawn = drawn.cursor_pointer().rounded(theme::RADIUS_CONTROL);
    drawn.hover(|style| style.bg(c.hover)).on_click(show)
}

fn whole_tabs(handle: &ScrollHandle, count: usize) -> Vec<bool> {
    let whole = |at| !is_cut(handle, at, false) && !is_cut(handle, at, true);
    (0..count).map(whole).collect()
}

fn is_cut(handle: &ScrollHandle, at: usize, after: bool) -> bool {
    let (view, offset) = (handle.bounds(), handle.offset().x);
    handle.bounds_for_item(at).is_some_and(|tab| {
        let over = match after {
            true => tab.right() + offset - view.right(),
            false => view.left() - tab.left() - offset,
        };
        over > px(0.5)
    })
}

fn cut_tab(handle: &ScrollHandle, count: usize, after: bool) -> Option<usize> {
    match after {
        true => (0..count).find(|at| is_cut(handle, *at, true)),
        false => (0..count).rfind(|at| is_cut(handle, *at, false)),
    }
}
