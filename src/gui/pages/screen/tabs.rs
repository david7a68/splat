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
    root: &SplatRoot,
    key: &TabKey,
    name: &str,
    tabs: &Tabs,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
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
            kit::Button::quiet(trigger, format!("+{hidden}"))
                .density(Density::Read)
                .name(label)
                .hint("All tabs and tab actions"),
        )
    } else {
        kit::MenuButton::icon(menu_id, kit::IconButton::new(trigger, icons::EXPAND, label))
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
        let tabs = tabs.clone();
        let active = key.clone();
        menu = menu.items_when_open(move || {
            tabs.as_slice()
                .iter()
                .map(|tab| {
                    let target = active.tile_key().tab_key(tab);
                    let select = select.clone();
                    kit::MenuItem::keyed(
                        format!("show-{}", tab.id().as_str()),
                        tab.kind().title().to_string(),
                    )
                    .checked(target == active)
                    .on_click(move |_, window, cx| select(&target, window, cx))
                })
                .collect()
        });
    }
    for (direction, words) in [
        (TabMove::Earlier, "Move left"),
        (TabMove::Later, "Move right"),
    ] {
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
    if root
        .app
        .screen
        .tab(key)
        .is_some_and(|tab| matches!(tab.kind(), Kind::QuickActions(_)))
    {
        menu = menu.item(
            kit::MenuItem::new("Change actions")
                .on_click(super::settings::quick_settings(root, key, cx)),
        );
    }
    let target = key.clone();
    menu.item(
        kit::MenuItem::new("Remove tab")
            .destructive()
            .on_click(tile::on(root, key, cx, move |root, _, window, cx| {
                act(root, &target, OnTab::Remove, window, cx);
            })),
    )
    .into_any_element()
}

fn act(
    root: &mut SplatRoot,
    key: &TabKey,
    act: OnTab,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if can_leave(root, key.tile_key(), window, cx)
        && let Some(held) = root.app.screen.hold(key.clone())
    {
        let result = root.app.screen.commit(held, act);
        super::tab_changed(root, result, window, cx);
        let focus = root.pages.screen.tile(key.tile_key(), cx).focus.clone();
        window.focus(&focus, cx);
        cx.notify();
    }
}

pub(super) fn add_menu(
    key: &TileKey,
    data: &Tile,
    has_lookup: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let menu_id = id(key, "add-menu");
    let menu = if data.tabs().as_slice().is_empty() {
        kit::MenuButton::new(
            menu_id,
            kit::Button::secondary(id(key, "add"), "Add tab")
                .icon(icons::ADD)
                .density(Density::Read),
        )
    } else {
        kit::MenuButton::icon(
            menu_id,
            kit::IconButton::new(id(key, "add"), icons::ADD, "Add tab"),
        )
    };
    catalog(
        menu,
        Destination::Tile(key.clone()),
        Some(data),
        has_lookup,
        cx,
    )
    .into_any_element()
}

#[derive(Clone)]
pub(super) enum Destination {
    Tile(TileKey),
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
            Some(match target {
                Destination::Tile(_) => "This grid has the Lookup tab.",
                Destination::Arrange(_) => super::arrange::ONE_LOOKUP,
            })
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
                        Destination::Tile(key) if tile::plays_on(root, window, cx, key.grid()) => {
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
                    Destination::Tile(key) if tile::plays_on(root, window, cx, key.grid()) => {
                        entries::open_search(root, key, cx)
                    }
                    Destination::Arrange(grid)
                        if super::arrange::acts_on(root, window, cx, grid.grid()) =>
                    {
                        super::grid_search::find_for_grid(root, window, cx)
                    }
                    _ => {}
                }
                cx.notify();
            })),
    )
}

pub(super) fn too_small(tile: &Tile, body: crate::screen::Span) -> Option<&'static str> {
    let least = tile.tabs().least_with(body);
    let span = tile.place.span();
    (span.cols < least.cols || span.rows < least.rows)
        .then_some("Make the tile larger to add this tab.")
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
        "alt-n" => entries::open_search(root, key, cx),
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
    let control = Density::Read.control();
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
    Density::Read.control() * 3.0 + MIN_TARGET + S + XS
}

/// The tabs, in their sideways scroll, with `‹` `›` at the ends while there is more that way.
pub(super) fn strip(
    root: &mut SplatRoot,
    key: &TileKey,
    list: &Tabs,
    selected: Option<&TabId>,
    width: Pixels,
    arrange: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let tabs = list.as_slice();
    let shown = tabs.iter().position(|tab| Some(tab.id()) == selected);
    let state = &mut root.pages.screen.tile(key, cx).tabs;
    let handle = state.scroll.clone();
    let outer_width = state.width.clone();
    let measured = outer_width.get();
    // The shown tab comes whole into view each time it changes, and when the strip's width
    // does (an arrow that comes or goes changes it).
    let strip = f32::from(handle.bounds().size.width) as i32;
    if let Some(at) = shown {
        let wanted = (list.clone(), tabs[at].id().clone(), strip);
        if state.revealed.as_ref() != Some(&wanted) {
            handle.scroll_to_item(at);
            state.revealed = Some(wanted);
        }
    }
    // As the strip's last layout left them: a tab cut at an end is not drawn, so no part of a
    // name shows beside an arrow; a tab far out of view is only its room, so a frame lays out
    // the words of the tabs near the view, however many there are.
    let count = tabs.len();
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
    // A tab's name fits the strip between both arrows, with the shown tab's close beside it.
    let control = Density::Read.control();
    let room = if measured > px(0.0) { measured } else { width };
    let overflow_room =
        if seen.contains(&Seen::Cut) || seen.iter().any(|v| matches!(v, Seen::Far(_))) {
            S * 2.0
        } else {
            px(0.)
        };
    let tab_most = (room - control * 3.0 - S - XS - overflow_room)
        .min(TAB_MOST)
        .max(MIN_TARGET);
    for (at, item) in tabs.iter().enumerate() {
        let chosen = Some(at) == shown;
        if let (Seen::Far(width), false) = (seen[at], chosen) {
            row = row.child(div().flex_none().w(width).h(control));
            continue;
        }
        let name = SharedString::from(item.kind().title().to_string());
        let rolls = !arrange && matches!(item.kind(), Kind::Rolls);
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
            .relative()
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .gap(XS)
            .h(Density::Read.control())
            .pl(S)
            .pr(if chosen { px(0.0) } else { S })
            .role(gpui::Role::Tab)
            .aria_label(name.clone())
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
                name.clone()
            })
            .when(seen[at] != Seen::Whole, |tab| tab.invisible());
        if chosen {
            tab = tab
                .when(!arrange, |tab| {
                    tab.child(tab_actions(root, &key.tab_key(item), &name, list, cx))
                })
                .child(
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
        // An unchosen tab is a Tab stop; the chosen one's actions are its own.
        let tab = kit::target(tab, format!("tab {name}"));
        row = if chosen {
            row.child(tab)
        } else {
            let tab_id = id(key, item.id().as_str());
            row.child(kit::focus::stop(
                tab,
                tab_id,
                None,
                kit::focus::Ring::Border,
            ))
        };
    }
    let offset = handle.offset().x;
    let most = handle.max_offset().x;
    // An arrow brings the next tab cut at its end whole into view.
    let step = |after: bool| {
        let handle = handle.clone();
        move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut gpui::App| {
            if let Some(at) = cut_tab(&handle, count, after) {
                handle.scroll_to_item(at);
            }
            cx.stop_propagation();
            window.refresh();
        }
    };
    // The arrows and the reveal above follow the strip's last layout. When this frame's layout
    // changes them, one more frame draws again (a frame where nothing changed asks for none).
    let edges = more_tabs(offset, most);
    // A tab that a key gave the keyboard comes into the strip's view.
    let asks = kit::scroll::takes_asks(&handle, gpui::Axis::Horizontal);
    let check = {
        let handle = handle.clone();
        move |bounds: Bounds<Pixels>, (): (), window: &mut Window, _: &mut gpui::App| {
            let (offset, most) = (handle.offset().x, handle.max_offset().x);
            let width = f32::from(handle.bounds().size.width) as i32;
            let resized = outer_width.replace(bounds.size.width) != bounds.size.width;
            if resized
                || more_tabs(offset, most) != edges
                || width != strip
                || seen_tabs(&handle, count) != seen
            {
                window.request_animation_frame();
            }
        }
    };
    // The line starts `S` left, in the gutter, so the first tab's words stand at the tile's text
    // edge and its padding hangs outside it (as a quiet action that starts a line).
    kit::h_flex()
        .relative()
        .ml(-S)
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
                .size(Density::Read.control())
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
    /// More than the strip's width out of view: its room, of this width.
    Far(Pixels),
}

/// Where the strip's last layout left each of `count` tabs. With half a pixel to spare.
fn seen_tabs(handle: &ScrollHandle, count: usize) -> Vec<Seen> {
    let (view, offset) = (handle.bounds(), handle.offset().x);
    let near = view.size.width;
    (0..count)
        .map(|at| match handle.bounds_for_item(at) {
            None => Seen::Whole,
            Some(tab) => {
                let (left, right) = (tab.left() + offset, tab.right() + offset);
                if left >= view.left() - px(0.5) && right <= view.right() + px(0.5) {
                    Seen::Whole
                } else if right < view.left() - near || left > view.right() + near {
                    Seen::Far(tab.size.width)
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
