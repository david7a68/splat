//! The shared tab strip, selection controls and presentation of a tile's active body.
use super::{tile, tiles::entries};
use crate::design::memo::{Revised, Revision};
use crate::gui::theme::{Density, MIN_TARGET, S, Type, UNDERLINE_WIDTH, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{Kind, OnTab, OnTile, TabId, TabKey, Tabs, Tile, TileKey};
use gpui::{
    AnyElement, Bounds, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};
use kit::WithTooltip as _;
use std::cell::Cell;
use std::rc::Rc;

const TAB_MOST: Pixels = px(160.0);

crate::view_state! {
    /// The tab strip's view state: its scroll and measure, its stamped reveal, and the entry
    /// picker. `pub(crate)` only so it can name the default of `TileState`'s bound field; the
    /// module stays private to the page.
    #[derive(Default)]
    pub(crate) struct State {
        scroll: ScrollHandle,
        width: Rc<Cell<Pixels>>,
        revealed: Option<(Tabs, TabId, i32)>,
        pub(super) search: entries::Picker,
        pub(super) search_rows: gpui::UniformListScrollHandle,
    }
}

impl State {
    pub(super) fn hidden(&mut self) {
        self.search.close();
    }
}

/// Each visible body issues one token. A callback holds the token of the body that drew it.
#[derive(Clone)]
pub(super) struct Presentation {
    key: TabKey,
    revision: Revision,
    token: Revision,
}

impl Presentation {
    pub(super) fn new(key: TabKey, revision: Revision) -> Self {
        Self {
            key,
            revision,
            token: Revised::new(()).revision(),
        }
    }

    pub(super) fn matches(&self, key: &TabKey, revision: Revision) -> bool {
        &self.key == key && self.revision == revision
    }

    pub(super) fn key(&self) -> &TabKey {
        &self.key
    }

    pub(super) fn is_current(&self, root: &SplatRoot) -> bool {
        self.matches(&self.key, root.app.screen.revision())
            && root
                .pages
                .screen
                .tile_if(self.key.tile_key())
                .and_then(|state| state.presented.as_ref())
                .is_some_and(|now| now.token == self.token)
    }
}

pub(super) fn presentation(root: &SplatRoot, key: &TabKey) -> Option<Presentation> {
    root.pages
        .screen
        .tile_if(key.tile_key())?
        .presented
        .as_ref()
        .filter(|now| now.matches(key, root.app.screen.revision()))
        .cloned()
}

fn id(key: &TileKey, suffix: &str) -> ElementId {
    ElementId::Name(format!("screen-{}-{}-tabs-{suffix}", key.grid().0, key.tile().0).into())
}

pub(super) fn choose(
    root: &mut SplatRoot,
    key: &TabKey,
    window: &mut Window,
    cx: &mut gpui::App,
) -> bool {
    if root.app.screen.tab(key).is_none() {
        return false;
    }
    if super::current_tab(root, key.tile_key()).as_ref() != Some(key) {
        if !can_leave(root, key.tile_key(), window, cx) {
            return false;
        }
        super::select_tab(root, key.tile_key(), Some(key.tab().clone()), window, cx);
    }
    let focus = root.pages.screen.tile(key.tile_key(), cx).focus.clone();
    window.focus(&focus, cx);
    true
}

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
    if can_leave(root, key, window, cx)
        && let Some(held) = root.app.screen.hold(key.clone())
    {
        let preferred = super::current_tab(root, key).map(|tab| tab.tab().clone());
        let result = root
            .app
            .screen
            .commit(held, OnTile::add_tab(kind, preferred));
        super::tab_changed(root, result, window, cx);
    }
}

pub(super) fn tab_actions(
    root: &mut SplatRoot,
    key: &TabKey,
    name: &str,
    tabs: &Tabs,
    compact: bool,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, bool) {
    use crate::screen::TabMove;

    let label = format!("Tab actions for {name}");
    let hidden = root.pages.screen.tile_if(key.tile_key()).map_or(0, |tile| {
        seen_tabs(&tile.tabs.scroll, tabs.as_slice().len())
            .iter()
            .filter(|seen| **seen != Seen::Whole)
            .count()
    });
    let menu_id = id(key.tile_key(), "tab-actions");
    let trigger = id(key.tile_key(), "tab-actions-button");
    let mut menu = if hidden > 0 {
        kit::MenuButton::new(
            menu_id,
            kit::Button::quiet(
                trigger,
                if compact {
                    hidden.to_string()
                } else {
                    format!("{hidden} more")
                },
            )
            .compact()
            .density(Density::Read)
            .name(label)
            .hint(format!("{hidden} more tabs and tab actions")),
        )
    } else {
        kit::MenuButton::icon(
            menu_id,
            kit::IconButton::overflow(trigger, label).hint("Tab actions"),
        )
    };
    if hidden > 0 {
        let select = Rc::new(tile::on(
            root,
            key,
            cx,
            |root, target: &TabKey, window, cx| {
                choose(root, target, window, cx);
                cx.notify();
            },
        ));
        let names = super::tab_names(root, tabs);
        let tabs = tabs.clone();
        let active = key.clone();
        menu = menu.items_when_open(move || {
            tabs.as_slice()
                .iter()
                .enumerate()
                .map(|(at, tab)| {
                    let target = active.tile_key().tab_key(tab);
                    let select = select.clone();
                    kit::MenuItem::keyed(format!("show-{}", tab.id().as_str()), names[at].1.clone())
                        .checked(target == active)
                        .on_click(move |_, window, cx| select(&target, window, cx))
                })
                .collect()
        });
    }
    if compact
        && tabs.has_strip()
        && let Some(Kind::Entry(pin)) = root.app.screen.tab(key).map(|tab| tab.kind())
        && let Some(open) = entries::open_in_lookup(root, key, pin, cx)
    {
        menu = menu.item(kit::MenuItem::new("Open in Lookup").on_click(open));
    }
    for (direction, words) in [
        (TabMove::Earlier, "Move left"),
        (TabMove::Later, "Move right"),
    ] {
        if !tabs.has_strip() {
            break;
        }
        let target = key.clone();
        menu = menu.item(
            kit::MenuItem::new(words)
                .blocked(
                    (!tabs.can_move(key.tab(), direction)).then_some("The tab is at this end."),
                )
                .on_click(tile::on(root, key, cx, move |root, _, window, cx| {
                    act(root, &target, OnTab::Move(direction), window, cx);
                })),
        );
    }
    if !super::rehearsing(root)
        && matches!(
            root.app.screen.tab(key).map(|tab| tab.kind()),
            Some(Kind::Party)
        )
    {
        menu = super::tiles::party::rest_menu(menu, root, key, cx);
    }
    use super::settings::{self, SettingsKind};
    if let Some(kind) = root
        .app
        .screen
        .tab(key)
        .and_then(|tab| SettingsKind::of(tab.kind()))
    {
        let item = kit::MenuItem::new(kind.action());
        menu = menu.item(match kind {
            SettingsKind::Section => item.on_click(settings::section_settings(root, key, cx)),
            SettingsKind::QuickActions => item.on_click(settings::quick_settings(root, key, cx)),
        });
    }
    let target = key.clone();
    let mut remove = kit::MenuItem::new("Remove tab").removal();
    if let Some(kind @ Kind::Section(_)) = root.app.screen.tab(key).map(|tab| tab.kind())
        && let Some(source) = super::source_name(root, kind)
    {
        remove = remove.detail(format!("{name} · {source}"));
    }
    let menu = menu
        .item(
            remove.on_click(tile::on(root, key, cx, move |root, _, window, cx| {
                act(root, &target, OnTab::Remove, window, cx);
            })),
        )
        .into_any_element();
    (menu, hidden > 0)
}

pub(super) fn act(
    root: &mut SplatRoot,
    key: &TabKey,
    act: OnTab,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if can_leave(root, key.tile_key(), window, cx)
        && let Some(held) = root.app.screen.hold(key.clone())
    {
        let name = super::live_title(root, held.was().kind());
        let result = root
            .app
            .screen
            .commit_as(held, act, Some(format!("tab “{name}”")));
        super::tab_changed(root, result, window, cx);
        let focus = root.pages.screen.tile(key.tile_key(), cx).focus.clone();
        window.focus(&focus, cx);
        cx.notify();
    }
}

/// The Arrange menu has its own gate. A button left on screen from Play carries
/// its original presentation and cannot edit the new layout.
pub(super) fn arrange_actions(
    mut menu: kit::MenuButton,
    key: &TabKey,
    tabs: &Tabs,
    revision: Revision,
    cx: &mut Context<SplatRoot>,
) -> kit::MenuButton {
    use crate::screen::TabMove;
    let on = |action: OnTab| {
        let key = key.clone();
        cx.listener(move |root, _: &gpui::ClickEvent, window, cx| {
            if super::arrange::acts_on(root, window, cx, key.grid())
                && root.app.screen.revision() == revision
                && super::current_tab(root, key.tile_key()).as_ref() == Some(&key)
            {
                act(root, &key, action.clone(), window, cx);
            }
        })
    };
    if tabs.has_strip() {
        for (direction, label) in [
            (TabMove::Earlier, "Move left"),
            (TabMove::Later, "Move right"),
        ] {
            menu = menu.item(
                kit::MenuItem::new(label)
                    .blocked(
                        (!tabs.can_move(key.tab(), direction)).then_some("The tab is at this end."),
                    )
                    .on_click(on(OnTab::Move(direction))),
            );
        }
    }
    if !tabs.has_strip() {
        return menu;
    }
    menu.item(
        kit::MenuItem::new("Remove tab")
            .removal()
            .on_click(on(OnTab::Remove)),
    )
}

pub(super) fn add_menu(
    key: &TileKey,
    data: &Tile,
    has_lookup: bool,
    arranging: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let menu_id = id(key, "add-menu");
    let menu = if !arranging && data.tabs().as_slice().is_empty() {
        kit::MenuButton::link(menu_id, kit::Link::new(id(key, "add"), "Add tab"))
    } else {
        kit::MenuButton::icon(
            menu_id,
            kit::IconButton::new(id(key, "add"), icons::ADD, "Add tab"),
        )
    };
    let menu = if arranging {
        menu.undo_in(super::page_scope())
    } else {
        menu
    };
    catalog(
        menu,
        Destination::Tile(key.clone(), arranging),
        Some(data),
        has_lookup,
        cx,
    )
    .into_any_element()
}

#[derive(Clone)]
pub(super) enum Destination {
    Tile(TileKey, bool),
    Arrange(crate::screen::GridKey),
}

/// One catalogue for an existing tile and a new tile. Only the destination
/// decides which kinds fit and where to commit the choice.
pub(super) fn catalog(
    mut menu: kit::MenuButton,
    target: Destination,
    data: Option<&Tile>,
    has_lookup: bool,
    cx: &mut Context<SplatRoot>,
) -> kit::MenuButton {
    for make in super::arrange::ADDABLE {
        let kind = make();
        let blocked = if kind.is_lookup() && has_lookup {
            Some(
                match target {
                    Destination::Tile(_, _) => "This grid has the Lookup tab.",
                    Destination::Arrange(_) => super::arrange::ONE_LOOKUP,
                }
                .to_owned(),
            )
        } else {
            data.and_then(|t| too_small(t, kind.spec().least))
        };
        let dest = target.clone();
        menu = menu.item(
            kit::MenuItem::new(kind.spec().title)
                .detail(kind.spec().about)
                .blocked(blocked)
                .on_click(cx.listener(move |root, _, window, cx| {
                    match &dest {
                        Destination::Arrange(grid) => {
                            super::arrange::add(root, grid, Some(make()), window, cx)
                        }
                        Destination::Tile(key, arranging)
                            if if *arranging {
                                super::arrange::acts_on(root, window, cx, key.grid())
                            } else {
                                tile::plays_on(root, window, cx, key.grid())
                            } =>
                        {
                            let kind = make();
                            if matches!(kind, Kind::Section(_)) {
                                super::settings::choose_section(
                                    root,
                                    super::settings::SectionFor::Add(key),
                                    window,
                                    cx,
                                );
                            } else {
                                add(root, key, kind, window, cx);
                            }
                        }
                        _ => {}
                    }
                    cx.notify();
                })),
        );
    }
    menu.item(
        kit::MenuItem::new(crate::screen::ENTRY.title)
            .detail(crate::screen::ENTRY.about)
            .blocked(data.and_then(|t| too_small(t, crate::screen::ENTRY.least)))
            .on_click(cx.listener(move |root, _, window, cx| {
                match &target {
                    Destination::Tile(key, false)
                        if tile::plays_on(root, window, cx, key.grid()) =>
                    {
                        entries::open_search(root, key, cx)
                    }
                    Destination::Tile(key, true) => super::grid_search::find_for_grid(
                        root,
                        super::grid_search::Target::Tab(key.clone()),
                        window,
                        cx,
                    ),
                    Destination::Arrange(grid) => super::grid_search::find_for_grid(
                        root,
                        super::grid_search::Target::NewTile(grid.clone()),
                        window,
                        cx,
                    ),
                    _ => {}
                }
                cx.notify();
            })),
    )
}

pub(super) fn too_small(tile: &Tile, body: crate::screen::Span) -> Option<String> {
    size_block(tile, body).map(|cause| cause.words().as_str().to_owned())
}

pub(super) fn size_block(
    tile: &Tile,
    body: crate::screen::Span,
) -> Option<crate::design::results::Cause> {
    let least = tile.tabs().least_with(body);
    let span = tile.place.span();
    (span.cols < least.cols || span.rows < least.rows).then_some(
        crate::design::results::Cause::TabTooSmall {
            cols: least.cols,
            rows: least.rows,
        },
    )
}

pub(super) fn key(
    root: &mut SplatRoot,
    key: &TileKey,
    data: &Tile,
    words: &str,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let selected = super::selected(root, key, data);
    match words {
        "alt-n" if !root.app.screen.temporary() => entries::open_search(root, key, cx),
        "ctrl-tab" | "ctrl-shift-tab" => {
            if let Some(selected) = selected {
                let next = selected.step(if words == "ctrl-tab" { 1 } else { -1 });
                choose(root, &key.tab_key(next), window, cx);
            }
        }
        _ => return false,
    }
    true
}

pub(super) fn preferred_width(list: &Tabs, window: &mut Window) -> Pixels {
    let control = kit::IconButton::SIZE;
    let labels: Pixels = list
        .as_slice()
        .iter()
        .map(|tab| {
            kit::measure::width(window, Type::Small, tab.kind().title().words()).min(TAB_MOST)
                + S * 2.0
        })
        .fold(px(0.0), |total, next| total + next);
    minimum_width().max(labels + control * 2.0)
}

pub(super) fn minimum_width() -> Pixels {
    kit::IconButton::SIZE * 3.0 + MIN_TARGET + S + XS
}

/// Leave space for the unread count even before the first roll arrives.
pub(super) fn marks_width(list: &Tabs) -> Pixels {
    let marks = list
        .as_slice()
        .iter()
        .filter(|tab| matches!(tab.kind(), Kind::Rolls))
        .count();
    (crate::gui::theme::ICON_SLOT + XS) * marks as f32
}

/// The tabs, in their sideways scroll, with `‹` `›` at the ends while there is more that way.
pub(super) fn strip(
    root: &mut SplatRoot,
    key: &TileKey,
    list: &Tabs,
    selected: Option<&TabId>,
    (width, arrange): (Pixels, bool),
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let names = super::tab_names(root, list);
    let tabs = list.as_slice();
    let shown = tabs.iter().position(|tab| Some(tab.id()) == selected);
    let state = &mut root.pages.screen.tile(key, cx).tabs;
    let handle = state.scroll.clone();
    let outer_width = state.width.clone();
    let measured = outer_width.get();
    let control = kit::IconButton::SIZE;
    let room = if measured > px(0.0) { measured } else { width };
    let count = tabs.len();
    let marks = if arrange { px(0.) } else { marks_width(list) };
    let mark = crate::gui::theme::ICON_SLOT + XS;
    let share = (room - marks) / count.max(1) as f32;
    let fits = count <= 4 && share >= MIN_TARGET + S * 2.;
    // Even the Rolls tab needs room for both its name and its unread count.
    // Where arrows would cut that tab, use the menu or the keyboard.
    let widest_mark = if marks > px(0.) { mark } else { px(0.) };
    let arrows = !fits && room >= control * 2. + MIN_TARGET + S * 2. + XS + widest_mark;
    // The shown tab comes whole into view each time it changes, and when the strip's width
    // does (an arrow that comes or goes changes it).
    let strip = f32::from(handle.bounds().size.width) as i32;
    if fits {
        // A previously scrolled strip can now fit in full. Drop its old offset
        // before measuring the arrows, or the left arrow itself keeps a tab cut.
        handle.set_offset(Default::default());
        state.revealed = None;
    } else if let Some(at) = shown {
        let wanted = (list.clone(), tabs[at].id().clone(), strip);
        if state.revealed.as_ref() != Some(&wanted) {
            handle.scroll_to_item(at);
            state.revealed = Some(wanted);
        }
    }
    // A cut label never draws beside an arrow. Keep every tab's current width in layout:
    // stale placeholders before the viewport would shift the next tab as we reveal it.
    let seen = seen_tabs(&handle, count);
    let mut row = div()
        .id(id(key, "tabs"))
        .flex()
        .flex_row()
        .items_center()
        .flex_1()
        .min_w_0()
        .overflow_x_scroll()
        .track_scroll(&handle);
    // A tab's name fits between both arrows. The selected tab's actions stay beside the strip.
    // Reserve arrow space for longer lists even while at the first tab, so scrolling
    // never changes the width of the names.
    let padding = if fits && share < TAB_MOST { XS } else { S };
    // Let a short label give back unused room before truncating any longer
    // neighbour. Only a strip of four or fewer tabs can take this branch.
    let mut available = if fits {
        share
    } else if arrows {
        room - control * 2.
    } else {
        room
    };
    if fits {
        let mut need: Vec<_> = names
            .iter()
            .map(|(name, _)| {
                (kit::measure::width(window, Type::Small, name) + padding * 2. + XS).max(MIN_TARGET)
            })
            .collect();
        need.sort_by(|a, b| f32::from(*a).total_cmp(&f32::from(*b)));
        let mut remaining = share * count as f32;
        for (at, width) in need.into_iter().enumerate() {
            available = remaining / (count - at) as f32;
            if width >= available {
                break;
            }
            remaining -= width;
        }
    }
    for (at, item) in tabs.iter().enumerate() {
        let chosen = Some(at) == shown;
        let name = SharedString::from(names[at].0.clone());
        let full = SharedString::from(names[at].1.clone());
        let rolls = !arrange && matches!(item.kind(), Kind::Rolls);
        // Shared widths have already set the marks aside. A scrolling tab
        // has to fit its mark inside the same viewport as every other tab.
        let extra = if rolls { mark } else { px(0.) };
        let width = if fits { available + extra } else { available };
        let tab_most = (width - extra - padding * 2. - XS).max(MIN_TARGET);
        let count = if rolls {
            root.app.party.reader.rolls.unread()
        } else {
            0
        };
        let ink = if count > 0 {
            c.accent
        } else if chosen {
            c.text
        } else {
            c.muted
        };
        let words = div().max_w(tab_most).min_w_0().child(kit::text::one_line(
            Type::Small,
            ink,
            name.clone(),
        ));
        let mut tab = div()
            .id(id(key, item.id().as_str()))
            .max_w(width)
            .relative()
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .gap(XS)
            .h(Density::Read.control())
            .pl(if at == 0 { XS } else { padding })
            .pr(padding)
            .role(gpui::Role::Tab)
            .aria_label(full.clone())
            .aria_selected(chosen)
            .child(words)
            .when(rolls, |tab| {
                // The die and the count share one slot. Nothing shifts on arrival or read.
                let mark = if count == 0 {
                    kit::icon(icons::DICE, Type::Small, ink)
                } else {
                    kit::text(Type::Numeral, ink, count.to_string())
                };
                tab.child(
                    kit::h_flex()
                        .w(crate::gui::theme::ICON_SLOT)
                        .justify_center()
                        .child(mark),
                )
            })
            .when(count > 0, |tab| {
                tab.aria_description(format!("{count} new"))
            })
            .with_tooltip(if count > 0 {
                format!("{name} · {count} new").into()
            } else {
                full
            })
            .when(seen[at] != Seen::Whole, |tab| tab.invisible());
        if chosen {
            tab = tab.child(
                div()
                    .absolute()
                    .bottom_0()
                    .left(px(2.0))
                    .right(px(2.0))
                    .h(UNDERLINE_WIDTH)
                    .bg(c.accent),
            );
        } else {
            let item = key.tab_key(item);
            tab = tab
                .cursor_pointer()
                .rounded(crate::gui::theme::RADIUS_CONTROL)
                .hover(|s| s.bg(c.hover))
                .on_click(cx.listener(move |root, _, window, cx| {
                    let allowed = if arrange {
                        super::arrange::acts_on(root, window, cx, item.grid())
                    } else {
                        tile::plays_on(root, window, cx, item.grid())
                    };
                    if allowed {
                        choose(root, &item, window, cx);
                    }
                    cx.notify();
                }));
        }
        // One focus handle follows the selection, even across a scroll.
        let tab = kit::target(tab, format!("tab {name}"));
        row = if chosen {
            let focus = kit::focus::own_stop(&id(key, "selection"), window, cx);
            let next_focus = focus.clone();
            let tile_key = key.clone();
            let tab = tab.on_key_down(cx.listener(
                move |root, event: &gpui::KeyDownEvent, window, cx| {
                    let stroke = &event.keystroke;
                    if stroke.modifiers != gpui::Modifiers::default() {
                        return;
                    }
                    let by = match stroke.key.as_str() {
                        "left" => -1,
                        "right" => 1,
                        _ => return,
                    };
                    cx.stop_propagation();
                    let allowed = if arrange {
                        super::arrange::acts_on(root, window, cx, tile_key.grid())
                    } else {
                        tile::plays_on(root, window, cx, tile_key.grid())
                    };
                    if allowed
                        && let Some(data) = root.app.screen.tile(&tile_key)
                        && let Some(tab) = super::selected(root, &tile_key, data)
                        && choose(root, &tile_key.tab_key(tab.step(by)), window, cx)
                    {
                        window.focus(&next_focus, cx);
                        cx.notify();
                    }
                },
            ));
            row.child(kit::focus::tab_stop(
                tab,
                &focus,
                kit::focus::Ring::Border,
                window,
                cx,
            ))
        } else {
            row.child(tab)
        };
    }
    let offset = handle.offset().x;
    let most = handle.max_offset().x;
    // An arrow brings the next tab cut at its end whole into view.
    let step = |after: bool| {
        let handle = handle.clone();
        move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut gpui::App| {
            if let Some(at) = cut_tab(&handle, count, after)
                && let Some(tab) = handle.bounds_for_item(at)
            {
                // Set the offset before the next draw decides which labels are whole.
                // That draw must not hide the tab we just brought into view.
                let view = handle.bounds();
                let x = if after {
                    view.right() - tab.right()
                } else {
                    view.left() - tab.left()
                };
                handle.set_offset(gpui::point(x.clamp(-handle.max_offset().x, px(0.)), px(0.)));
            }
            cx.stop_propagation();
            window.refresh();
        }
    };
    // The arrows and the reveal above follow the strip's last layout. When this frame's layout
    // changes them, one more frame draws again (a frame where nothing changed asks for none).
    let edges = if !arrows {
        (false, false)
    } else {
        more_tabs(offset, most)
    };
    // A tab that a key gave the keyboard comes into the strip's view.
    let asks = kit::scroll::takes_asks(&handle, gpui::Axis::Horizontal);
    let check = {
        let handle = handle.clone();
        move |bounds: Bounds<Pixels>, (): (), window: &mut Window, _: &mut gpui::App| {
            let (offset, most) = (handle.offset().x, handle.max_offset().x);
            let width = f32::from(handle.bounds().size.width) as i32;
            let resized = outer_width.replace(bounds.size.width) != bounds.size.width;
            if resized
                || (arrows && more_tabs(offset, most) != edges)
                || width != strip
                || seen_tabs(&handle, count) != seen
            {
                window.request_animation_frame();
            }
        }
    };
    // The first tab's words start at the tile's text edge. The grid's scroll
    // plane leaves only XS for its leading padding, including in the first column.
    kit::h_flex()
        .relative()
        .ml(-XS)
        .h(Density::Read.row())
        .when(edges.0, |line| {
            line.child(
                kit::IconButton::new(id(key, "tabs-left"), icons::PREVIOUS, "More tabs before")
                    .on_click(step(false)),
            )
        })
        // The line's own place, which does not scroll (a test reads the tabs against it).
        .child(kit::target(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .items_center()
                .child(asks.0)
                .child(row)
                .child(asks.1),
            format!("tabs {}", key.tile().0),
        ))
        // The right arrow's room is kept while it is hidden, so showing it never makes the tabs
        // fit again (which would hide it, and so on).
        .child(if edges.1 {
            kit::IconButton::new(id(key, "tabs-right"), icons::NEXT, "More tabs after")
                .on_click(step(true))
                .into_any_element()
        } else {
            div()
                .flex_none()
                .size(if arrows { control } else { px(0.) })
                .into_any_element()
        })
        .child(gpui::canvas(|_, _, _| (), check).absolute().size_full())
        .into_any_element()
}

/// Where the strip's last layout left a tab.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Seen {
    /// Whole in view (also every tab before the first layout).
    Whole,
    /// Cut at an end, or out of view near it.
    Cut,
}

/// Where the strip's last layout left each of `count` tabs. With half a pixel to spare.
fn seen_tabs(handle: &ScrollHandle, count: usize) -> Vec<Seen> {
    let (view, offset) = (handle.bounds(), handle.offset().x);
    (0..count)
        .map(|at| match handle.bounds_for_item(at) {
            None => Seen::Whole,
            Some(tab) => {
                let (left, right) = (tab.left() + offset, tab.right() + offset);
                if left >= view.left() - px(0.5) && right <= view.right() + px(0.5) {
                    Seen::Whole
                } else {
                    Seen::Cut
                }
            }
        })
        .collect()
}

/// The tab nearest the strip's end (`after`) or its start that the strip's last layout cuts or
/// hides past that end.
fn cut_tab(handle: &ScrollHandle, count: usize, after: bool) -> Option<usize> {
    let (view, offset) = (handle.bounds(), handle.offset().x);
    let mut tabs = (0..count).filter_map(|at| handle.bounds_for_item(at).map(|tab| (at, tab)));
    let found = if after {
        tabs.find(|(_, tab)| tab.right() + offset > view.right() + px(0.5))
    } else {
        tabs.rfind(|(_, tab)| tab.left() + offset < view.left() - px(0.5))
    };
    found.map(|(at, _)| at)
}

/// Whether the strip at `offset` (0 or less) of `most` has more tabs before and after it. In
/// plain numbers with half a pixel to spare: `Pixels` orders -0 below 0.
fn more_tabs(offset: Pixels, most: Pixels) -> (bool, bool) {
    let (offset, most) = (f32::from(offset), f32::from(most));
    (offset < -0.5, offset + most > 0.5)
}
