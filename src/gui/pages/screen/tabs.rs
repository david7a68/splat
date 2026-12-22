//! The tabs of one tile: the strip, the tab menu and the menu that adds a tab.
use super::settings::{self, Field, SettingsKind};
use super::{acts_on, on_grid, taken, tiles::entries};
use crate::gui::theme::{self, Density, MIN_TARGET, S, Type, UNDERLINE_WIDTH, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{ENTRY, ENTRY_LEAST, Kind, Span, Tab, TabKey, Tile, TileKey};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, ScrollHandle, Window, div,
    prelude::*, px,
};
use kit::WithTooltip as _;
use std::{cell::Cell, rc::Rc};

const TAB_MOST: Pixels = px(160.0);

#[derive(Default)]
pub(crate) struct State {
    scroll: ScrollHandle,
    width: Rc<Cell<Pixels>>,
    /// The shown tab, the count and the width when the strip last scrolled to that tab.
    revealed: Option<(String, usize, Pixels)>,
    pub(crate) search: Option<entries::Search>,
}

fn id(key: &TileKey, suffix: &str) -> ElementId {
    ElementId::Name(format!("screen-{}-{}-tabs-{suffix}", key.grid, key.tile).into())
}

/// Show a tab and give its tile the keyboard.
pub(super) fn choose(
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
        super::select_tab(root, &key.tile, Some(key.tab.clone()), window, cx);
    }
    focus(root, &key.tile, window, cx);
    true
}

fn focus(root: &mut SplatRoot, key: &TileKey, window: &mut Window, cx: &mut gpui::App) {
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

pub(super) fn add(
    root: &mut SplatRoot,
    key: &TileKey,
    kind: Kind,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    if can_leave(root, key, window, cx) {
        let shown = super::current_tab(root, key).map(|tab| tab.tab);
        let added = root.app.screen.add_tab(key, kind, shown);
        if let Some(added) = taken(root, added) {
            super::select_tab(root, key, Some(added.tab), window, cx);
        }
    }
}

pub(super) fn remove(
    root: &mut SplatRoot,
    key: &TabKey,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if can_leave(root, &key.tile, window, cx) {
        let next = root.app.screen.remove_tab(key);
        if let Some(next) = taken(root, next) {
            super::select_tab(root, &key.tile, next, window, cx);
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
        ("Move left", false, at == Some(0)),
        ("Move right", true, at == tile.tabs.len().checked_sub(1)),
    ];
    for (words, later, at_end) in ends {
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

/// The menu of the shown tab in Play, and whether tabs hide behind it.
pub(super) fn tab_actions(
    root: &mut SplatRoot,
    key: &TabKey,
    tile: &Tile,
    compact: bool,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, bool) {
    let kind = tile
        .tab(&key.tab)
        .map_or(Kind::Party, |tab| tab.kind.clone());
    let name = super::live_title(root, &kind).to_string();
    let label = format!("Tab actions for {name}");
    let state = root.pages.screen.tile_if(&key.tile);
    let whole = state.map(|state| whole_tabs(&state.tabs.scroll, tile.tabs.len()));
    let hidden = whole.into_iter().flatten().filter(|whole| !whole).count();
    let (menu_id, trigger) = (
        id(&key.tile, "tab-actions"),
        id(&key.tile, "tab-actions-button"),
    );
    let mut menu = if hidden > 0 {
        let words = match compact {
            true => hidden.to_string(),
            false => format!("{hidden} more"),
        };
        let button = kit::Button::quiet(trigger, words)
            .compact()
            .density(Density::Read)
            .name(label)
            .hint(format!("{hidden} more tabs and tab actions"));
        let mut menu = kit::MenuButton::new(menu_id, button);
        for (tab, (_, full)) in tile.tabs.iter().zip(super::tab_names(root, &tile.tabs)) {
            let target = key.tile.with(&tab.id);
            let show = on_grid(cx, &key.tile.grid, false, move |root, window, cx| {
                choose(root, &target, window, cx);
            });
            let item = kit::MenuItem::keyed(format!("show-{}", tab.id), full);
            menu = menu.item(item.checked(tab.id == key.tab).on_click(show));
        }
        menu
    } else {
        let button = kit::IconButton::overflow(trigger, label).hint("Tab actions");
        kit::MenuButton::icon(menu_id, button)
    };
    if tile.tabs.len() > 1 {
        if compact
            && let Kind::Entry(pin) = &kind
            && let Some(open) = entries::open_in_lookup(root, key, pin, cx)
        {
            menu = menu.item(kit::MenuItem::new("Open in Lookup").on_click(open));
        }
        menu = move_items(menu, key, tile, false, cx);
    }
    if kind == Kind::Party && !super::rehearsing(root) {
        menu = super::tiles::party::rest_menu(menu, root, key, cx);
    }
    if let Some(settings) = SettingsKind::of(&kind) {
        let open = settings::on_settings(key, settings, cx);
        menu = menu.item(kit::MenuItem::new(settings.action()).on_click(open));
    }
    let mut remove = remove_item(key, false, cx);
    if matches!(kind, Kind::Section(_))
        && let Some(source) = super::source_name(root, &kind)
    {
        remove = remove.detail(format!("{name} · {source}"));
    }
    (menu.item(remove).into_any_element(), hidden > 0)
}

pub(super) fn add_menu(
    key: &TileKey,
    tile: &Tile,
    has_lookup: bool,
    arranging: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let (menu_id, add) = (id(key, "add-menu"), id(key, "add"));
    let mut menu = if !arranging && tile.tabs.is_empty() {
        kit::MenuButton::link(menu_id, kit::Link::new(add, "Add tab"))
    } else {
        kit::MenuButton::icon(menu_id, kit::IconButton::new(add, icons::ADD, "Add tab"))
    };
    if arranging {
        menu = menu.undo_in(super::page_scope());
    }
    let dest = Destination::Tile(key.clone(), arranging);
    catalog(menu, dest, Some(tile), has_lookup, cx).into_any_element()
}

/// Where a kind from the catalog goes.
#[derive(Clone)]
pub(super) enum Destination {
    /// A tab in a tile, in Arrange or in Play.
    Tile(TileKey, bool),
    /// A tile in a grid in Arrange.
    NewTile(String),
}

/// Add an item for each kind of tile.
pub(super) fn catalog(
    mut menu: kit::MenuButton,
    dest: Destination,
    tile: Option<&Tile>,
    has_lookup: bool,
    cx: &mut Context<SplatRoot>,
) -> kit::MenuButton {
    let (grid, arranging) = match &dest {
        Destination::Tile(key, arranging) => (key.grid.clone(), *arranging),
        Destination::NewTile(grid) => (grid.clone(), true),
    };
    for kind in super::arrange::addable() {
        let spec = kind.spec();
        let blocked = match &dest {
            _ if kind != Kind::Lookup || !has_lookup => {
                tile.and_then(|tile| too_small(tile, spec.least))
            }
            Destination::Tile(..) => Some("This grid has the Lookup tab.".to_owned()),
            Destination::NewTile(_) => Some("This grid has the Lookup tile.".to_owned()),
        };
        let dest = dest.clone();
        let act = on_grid(cx, &grid, arranging, move |root, window, cx| match &dest {
            Destination::NewTile(grid) => {
                super::arrange::add(root, grid, Some(kind.clone()), window, cx);
            }
            Destination::Tile(key, _) if matches!(kind, Kind::Section(_)) => {
                let field = Field::AddSection(key.grid.clone(), key.tile.clone());
                settings::open(root, field, true, window, cx);
            }
            Destination::Tile(key, _) => add(root, key, kind.clone(), window, cx),
        });
        let item = kit::MenuItem::new(spec.title).detail(spec.about);
        menu = menu.item(item.blocked(blocked).on_click(act));
    }
    let small = tile.and_then(|tile| too_small(tile, ENTRY_LEAST));
    let find = on_grid(cx, &grid, arranging, move |root, window, cx| match &dest {
        Destination::Tile(key, false) => entries::open_search(root, key, cx),
        dest => super::grid_search::open(root, dest.clone(), window, cx),
    });
    let item = kit::MenuItem::new(ENTRY.title).detail(ENTRY.about);
    menu.item(item.blocked(small).on_click(find))
}

/// Why the tile has no room for a tab whose body needs `body`.
pub(super) fn too_small(tile: &Tile, body: Span) -> Option<String> {
    let (least, span) = (tile.least_with(body), tile.place.span);
    (span.cols < least.cols || span.rows < least.rows).then(|| {
        let Span { cols, rows } = least;
        format!("This tab needs at least {cols} columns and {rows} rows.")
    })
}

/// Show the tab `by` places from the shown one, round the ends.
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

/// The width of the unread marks in the strip.
pub(super) fn marks_width(tile: &Tile) -> Pixels {
    let marks = tile.tabs.iter().filter(|tab| tab.kind == Kind::Rolls);
    (theme::ICON_SLOT + XS) * marks.count() as f32
}

/// The tabs on one line. Up to four share the width. More scroll, with an arrow at a cut end.
pub(super) fn strip(
    root: &mut SplatRoot,
    key: &TileKey,
    tile: &Tile,
    (width, arranging): (Pixels, bool),
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let names = super::tab_names(root, &tile.tabs);
    let shown = super::selected(root, key, tile)
        .map(|tab| tab.id.clone())
        .unwrap_or_default();
    let count = tile.tabs.len();
    let state = &mut root.pages.screen.tile(key, cx).tabs;
    let (handle, measured) = (state.scroll.clone(), state.width.clone());
    let width = if measured.get() > px(0.) {
        measured.get()
    } else {
        width
    };
    let control = kit::IconButton::SIZE;
    let share = (width - marks_width(tile)) / count.max(1) as f32;
    let fits = count <= 4 && share >= MIN_TARGET + S * 2.;
    let least = control * 2. + MIN_TARGET + S * 2. + XS + marks_width(tile);
    let arrows = !fits && width >= least;
    if fits {
        handle.set_offset(Default::default());
        state.revealed = None;
    } else {
        let wanted = (shown.clone(), count, handle.bounds().size.width);
        if state.revealed.as_ref() != Some(&wanted) {
            if let Some(at) = tile.tabs.iter().position(|tab| tab.id == shown) {
                handle.scroll_to_item(at);
            }
            state.revealed = Some(wanted);
        }
    }
    let whole = whole_tabs(&handle, count);
    let most = if arrows { width - control * 2. } else { width };
    let mut row = div()
        .id(id(key, "tabs"))
        .flex()
        .flex_row()
        .items_center()
        .flex_1()
        .min_w_0()
        .overflow_x_scroll()
        .track_scroll(&handle);
    for (at, (tab, names)) in tile.tabs.iter().zip(names).enumerate() {
        let chosen = tab.id == shown;
        let padding = if fits && share < TAB_MOST { XS } else { S };
        let drawn = one_tab(root, key, tab, names, chosen, arranging, cx)
            .pl(if at == 0 { XS } else { padding })
            .pr(padding)
            .when(!whole[at], |tab| tab.invisible());
        let drawn = match fits {
            true => drawn.min_w(MIN_TARGET),
            false => drawn.flex_none().max_w(most),
        };
        if !chosen {
            row = row.child(drawn);
            continue;
        }
        let focus = kit::focus::own_stop(&id(key, "selection"), window, cx);
        let (tile_key, next_focus) = (key.clone(), focus.clone());
        let keys = cx.listener(move |root, event: &gpui::KeyDownEvent, window, cx| {
            let by = match event.keystroke.key.as_str() {
                _ if event.keystroke.modifiers.modified() => return,
                "left" => -1,
                "right" => 1,
                _ => return,
            };
            cx.stop_propagation();
            if acts_on(root, &tile_key.grid, arranging) && step(root, &tile_key, by, window, cx) {
                window.focus(&next_focus, cx);
                cx.notify();
            }
        });
        let drawn = drawn.on_key_down(keys);
        row = row.child(kit::focus::tab_stop(
            drawn,
            &focus,
            kit::focus::Ring::Border,
            window,
            cx,
        ));
    }
    let edges = [false, true].map(|after| arrows && cut_tab(&handle, count, after).is_some());
    let arrow = |after: bool| {
        let (part, icon, words) = match after {
            false => ("tabs-left", icons::PREVIOUS, "More tabs before"),
            true => ("tabs-right", icons::NEXT, "More tabs after"),
        };
        let handle = handle.clone();
        kit::IconButton::new(id(key, part), icon, words).on_click(move |_, window, cx| {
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
    let view = div().flex().flex_1().min_w_0().h_full().items_center();
    let view = view.child(asks.0).child(row).child(asks.1);
    let after = match edges[1] {
        true => arrow(true).into_any_element(),
        false => div()
            .flex_none()
            .when(arrows, |gap| gap.size(control))
            .into_any_element(),
    };
    kit::h_flex()
        .relative()
        .ml(-XS)
        .h(Density::Read.row())
        .children(edges[0].then(|| arrow(false)))
        .child(kit::target(view, format!("tabs {}", key.tile)))
        .child(after)
        .child(settle)
        .into_any_element()
}

fn one_tab(
    root: &SplatRoot,
    key: &TileKey,
    tab: &Tab,
    (name, full): (String, String),
    chosen: bool,
    arranging: bool,
    cx: &mut Context<SplatRoot>,
) -> gpui::Stateful<gpui::Div> {
    let c = colors();
    let rolls = !arranging && tab.kind == Kind::Rolls;
    let unread = if rolls {
        root.app.party.reader.rolls.unread()
    } else {
        0
    };
    let ink = match (unread, chosen) {
        (1.., _) => c.accent,
        (_, true) => c.text,
        _ => c.muted,
    };
    let words = kit::text::one_line(Type::Small, ink, name.clone());
    let mark = rolls.then(|| {
        let mark = match unread {
            0 => kit::icon(icons::DICE, Type::Small, ink),
            count => kit::text(Type::Numeral, ink, count.to_string()),
        };
        kit::h_flex()
            .flex_none()
            .w(theme::ICON_SLOT)
            .justify_center()
            .child(mark)
    });
    let drawn = div()
        .id(id(key, &tab.id))
        .relative()
        .flex()
        .flex_row()
        .items_center()
        .gap(XS)
        .h(Density::Read.control())
        .role(gpui::Role::Tab)
        .aria_label(full.clone())
        .aria_selected(chosen)
        .child(div().min_w_0().max_w(TAB_MOST).child(words))
        .children(mark)
        .when(unread > 0, |tab| {
            tab.aria_description(format!("{unread} new"))
        })
        .with_tooltip(match unread {
            0 => full,
            count => format!("{name} · {count} new"),
        });
    let drawn = kit::target(drawn, format!("tab {name}"));
    if chosen {
        let line = div().absolute().bottom_0().left(px(2.0)).right(px(2.0));
        return drawn.child(line.h(UNDERLINE_WIDTH).bg(c.accent));
    }
    let target = key.with(&tab.id);
    drawn
        .cursor_pointer()
        .rounded(theme::RADIUS_CONTROL)
        .hover(|style| style.bg(c.hover))
        .on_click(on_grid(
            cx,
            &key.grid,
            arranging,
            move |root, window, cx| {
                choose(root, &target, window, cx);
            },
        ))
}

fn whole_tabs(handle: &ScrollHandle, count: usize) -> Vec<bool> {
    (0..count)
        .map(|at| !is_cut(handle, at, false) && !is_cut(handle, at, true))
        .collect()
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

/// The nearest tab cut at one end of the strip.
fn cut_tab(handle: &ScrollHandle, count: usize, after: bool) -> Option<usize> {
    match after {
        true => (0..count).find(|at| is_cut(handle, *at, true)),
        false => (0..count).rfind(|at| is_cut(handle, *at, false)),
    }
}
