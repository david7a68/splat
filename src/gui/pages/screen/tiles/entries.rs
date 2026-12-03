//! The entry tile, `Entries`: pins, entries kept as tabs with one shown (`screen::pins`).
//!
//! - **Tabs.** One line of `Small` names under the title line, each as wide as its name up to
//!   160 px, then `…`; the shown tab has the segmented underline and a `×` named `Close <name>`.
//!   Tabs that do not fit scroll sideways in their line, with the wheel and with 24 px `‹` `›`
//!   buttons at its ends that show only while there is more that way. The shown tab is scrolled
//!   whole into view each time it changes.
//! - **The shown tab** is a pin's reference kept in the UI state for the window and campaign
//!   (`screen::Kept::tab`), never an index: [`crate::screen::Pins::shown`] finds it, and a pin
//!   that went shows the first tab.
//! - **The body** is the Reader, read only, with its live parts (dice, roll tables, links). A
//!   plain press on a link opens it in Lookup (the tile on this grid, else the side panel); Ctrl
//!   with the press pins it here. `Edit in Lookup` in the title line opens the shown entry in
//!   Lookup. A pin whose entry no package gives says so by name; the other tabs work.
//! - **`+` (Alt+N)** opens a search field in the tabs' place, with the results under it as a list
//!   over the body. It reads Lookup's index with its own words, worked out once for each change
//!   of the words or the index. Up and Down choose a result, Enter pins it as the last tab and
//!   shows it, Escape closes the field. An entry pinned already is shown, not pinned twice.
//! - **Keys** while the tile has the keyboard: Ctrl+Tab and Ctrl+Shift+Tab show the next and
//!   the previous tab, round; Alt+N opens the search; Ctrl+W closes the shown tab.
use super::super::tile::{self, Body, Room, View};
use crate::design::outcome::Verb;
use crate::gui::pages::reader::entry::{EntryLink, EntryView, Source, index_links};
use crate::gui::pages::settings::act;
use crate::gui::theme::{Density, MIN_TARGET, S, Type, UNDERLINE_WIDTH, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::lookup::ContentIndex;
use crate::screen::{Kind, Pin, PinRef, Pinned, Pins, TileKey, Told};
use gpui::{
    AnyElement, Bounds, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};
use std::rc::Rc;
use std::sync::Arc;

/// A tab's name is as wide as its words, up to this, then `…`.
const TAB_MOST: Pixels = px(160.0);
/// The most results the `+` search lists.
const RESULTS: usize = 8;
/// The search field's hint.
const SEARCH_HINT: &str = "Search entries to pin…";
/// The empty state.
pub(crate) const NO_PINS: &str = "No entries pinned";

/// The tile's own window state, kept in its `TileState` (`tiles::Kept::entries`, by its
/// `TileKey`): the tabs' sideways scroll, the tab that scroll last brought into view, and the `+`
/// search while it is open.
#[derive(Default)]
pub(crate) struct State {
    tabs: ScrollHandle,
    revealed: Option<(PinRef, i32)>,
    search: Option<Search>,
}

/// The `+` search: its own words, the chosen result, and the results for the words.
struct Search {
    words: String,
    chosen: usize,
    found: Option<Found>,
    /// The field takes the keyboard at its next draw.
    focus: bool,
}

/// The results for `words` in the index of `generation`: entries, each once, best first.
struct Found {
    words: String,
    generation: u64,
    rows: Vec<usize>,
}

#[cfg(test)]
thread_local! {
    /// Tests only: how many times the `+` search read the index.
    pub(crate) static SEARCHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Search {
    fn new() -> Self {
        Self {
            words: String::new(),
            chosen: 0,
            found: None,
            focus: true,
        }
    }

    /// The results for the words now, read from the index once for each change of the words or
    /// the index.
    fn rows(&mut self, index: &ContentIndex) -> &[usize] {
        let generation = index.generation();
        let stale = self
            .found
            .as_ref()
            .is_none_or(|found| found.words != self.words || found.generation != generation);
        if stale {
            #[cfg(test)]
            SEARCHES.with(|count| count.set(count.get() + 1));
            let mut rows: Vec<usize> = Vec::new();
            let words = self.words.trim().to_lowercase();
            if !words.is_empty() {
                for at in index.search(&words) {
                    let entry = index.entry_of(at);
                    if !rows.contains(&entry) {
                        rows.push(entry);
                    }
                    if rows.len() == RESULTS {
                        break;
                    }
                }
            }
            self.chosen = self.chosen.min(rows.len().saturating_sub(1));
            self.found = Some(Found {
                words: self.words.clone(),
                generation,
                rows,
            });
        }
        &self.found.as_ref().expect("worked out above").rows
    }
}

/// Where a tile's shown tab is kept: its campaign, and the tile by its key (its grid and id).
#[derive(Clone)]
struct Place {
    campaign: uuid::Uuid,
    key: TileKey,
}

impl Place {
    fn of(root: &SplatRoot, key: &TileKey) -> Option<Self> {
        Some(Self {
            campaign: root.app.campaigns.active_id()?,
            key: key.clone(),
        })
    }

    /// The pin shown, by its reference.
    fn kept(&self, root: &SplatRoot) -> Option<PinRef> {
        root.app
            .screen_kept
            .tab(self.campaign, self.key.grid(), self.key.tile())
            .cloned()
    }

    fn show(&self, root: &mut SplatRoot, pin: PinRef) {
        root.app
            .screen_kept
            .show_tab(self.campaign, self.key.grid(), self.key.tile(), pin);
    }
}

/// The tile's pins now, from the file as Splat read it.
fn pins_of(root: &SplatRoot, key: &TileKey) -> Option<Pins> {
    let screen = root.app.screen.screen().ok()?;
    let grid = screen.grids().iter().find(|grid| grid.id == *key.grid())?;
    match &grid.tile(key.tile())?.kind {
        Kind::Entries(pins) => Some(pins.clone()),
        _ => None,
    }
}

/// An element id of the tile's part `part`: its grid's and its own, as two grids may each have
/// a tile of one id.
fn id(key: &TileKey, part: &str) -> ElementId {
    ElementId::Name(format!("screen-{}-{}-{part}", key.grid().0, key.tile().0).into())
}

/// The tile.
pub(super) fn view(
    root: &mut SplatRoot,
    pins: &Pins,
    room: &Room,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> View {
    let Some(place) = Place::of(root, &room.key) else {
        return View::body(Body::Empty {
            words: NO_PINS.into(),
            action: None,
        });
    };
    let index = root.app.lookup.index();
    let shown = pins.shown(place.kept(root).as_ref());
    let shown_entry = shown
        .and_then(|at| pins.get(at))
        .and_then(|pin| Some((pin, pin.entry.find(index.as_deref()?)?)));
    let mut actions = Vec::new();
    if let Some((_, at)) = shown_entry {
        actions.push(
            kit::IconButton::new(id(&room.key, "edit"), icons::EDIT, "Edit in Lookup")
                .on_click(cx.listener(move |root, _, _, cx| {
                    root.app.lookup.open_position(at);
                    cx.notify();
                }))
                .into_any_element(),
        );
    }
    let tile_id = room.key.clone();
    actions.push(
        kit::IconButton::new(id(&room.key, "pin"), icons::ADD, "Pin an entry")
            .hint("Pin an entry (Alt+N)")
            .on_click(cx.listener(move |root, _, _, cx| {
                open_search(root, &tile_id, cx);
                cx.notify();
            }))
            .into_any_element(),
    );
    let searching = state(root, &room.key, cx).search.is_some();
    if pins.is_empty() && !searching {
        let tile_id = room.key.clone();
        return View {
            actions,
            body: Body::Empty {
                words: NO_PINS.into(),
                action: Some(
                    kit::Button::secondary(id(&room.key, "pin-first"), "Pin an entry")
                        .on_click(cx.listener(move |root, _, _, cx| {
                            open_search(root, &tile_id, cx);
                            cx.notify();
                        }))
                        .into_any_element(),
                ),
            },
            footer: Vec::new(),
        };
    }
    let top = if searching {
        search_line(root, &room.key, cx)
    } else {
        tabs_line(root, pins, shown, &place, room, cx)
    };
    let scroll = root.pages.screen.tile(&room.key, cx).body.clone();
    let reader: AnyElement = match (shown.and_then(|at| pins.get(at)), index.as_ref()) {
        (Some(pin), Some(index)) => match pin.entry.find(index) {
            Some(at) => reader(index, at, &room.key, &scroll, cx),
            None => tile::missing(format!("No package gives “{}”.", pin.name)),
        },
        (Some(_), None) => {
            kit::text(Type::Body, colors().muted, "Reading content…").into_any_element()
        }
        (None, _) => div().into_any_element(),
    };
    let results = (searching && index.is_some())
        .then(|| results(root, index.as_deref().expect("checked"), &room.key, cx));
    let body = div()
        .flex()
        .flex_col()
        .size_full()
        .child(top)
        .child(kit::gap(S))
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(reader)
                .children(results),
        );
    let _ = window;
    View {
        actions,
        body: Body::Fills(body.into_any_element()),
        footer: Vec::new(),
    }
}

/// The tile's one muted line in Arrange mode, where its view is not built: `Entries · 3 pins`.
#[expect(
    dead_code,
    reason = "the Arrange stand-in draws it once the contract has the hook (step 1b structures)"
)]
pub(super) fn summary(pins: &Pins) -> String {
    match pins.len() {
        0 => "Entries · no pins".to_owned(),
        1 => "Entries · 1 pin".to_owned(),
        count => format!("Entries · {count} pins"),
    }
}

/// The tile's own GUI state.
fn state<'a>(root: &'a mut SplatRoot, tile: &TileKey, cx: &mut gpui::App) -> &'a mut State {
    &mut root.pages.screen.tile(tile, cx).kind.entries
}

/// `+` and Alt+N: the search field in the tabs' place, with the keyboard.
fn open_search(root: &mut SplatRoot, tile: &TileKey, cx: &mut gpui::App) {
    let state = state(root, tile, cx);
    match &mut state.search {
        Some(search) => search.focus = true,
        None => state.search = Some(Search::new()),
    }
}

/// The tabs, in their sideways scroll, with `‹` `›` at the ends while there is more that way.
fn tabs_line(
    root: &mut SplatRoot,
    pins: &Pins,
    shown: Option<usize>,
    place: &Place,
    room: &Room,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let handle = state(root, &room.key, cx).tabs.clone();
    // The shown tab comes whole into view each time it changes, and when the strip's width
    // does (an arrow that comes or goes changes it).
    let strip = f32::from(handle.bounds().size.width) as i32;
    if let Some(at) = shown {
        let wanted = (pins.get(at).expect("shown").entry.clone(), strip);
        let state = state(root, &room.key, cx);
        if state.revealed.as_ref() != Some(&wanted) {
            handle.scroll_to_item(at);
            state.revealed = Some(wanted);
        }
    }
    let mut tabs = div()
        .id(id(&room.key, "tabs"))
        .flex()
        .flex_row()
        .items_center()
        .flex_1()
        .min_w_0()
        .overflow_x_scroll()
        .track_scroll(&handle);
    // A tab's name fits the strip between both arrows, with the shown tab's close beside it.
    let control = Density::Read.control();
    let tab_most = (room.width - control * 3.0 - S - XS)
        .min(TAB_MOST)
        .max(MIN_TARGET);
    for (at, pin) in pins.iter().enumerate() {
        let chosen = Some(at) == shown;
        let name = SharedString::from(pin.name.clone());
        let words = div().max_w(tab_most).min_w_0().child(kit::text::one_line(
            Type::Small,
            if chosen { c.text } else { c.muted },
            name.clone(),
        ));
        let mut tab = div()
            .id(ElementId::Name(
                format!(
                    "screen-{}-{}-tab-{at}",
                    room.key.grid().0,
                    room.key.tile().0
                )
                .into(),
            ))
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
            .with_tooltip(name.clone());
        if chosen {
            let entry = pin.entry.clone();
            let tile_id = room.key.clone();
            tab = tab
                .child(
                    kit::IconButton::new(
                        id(&room.key, &format!("close-{at}")),
                        icons::CLOSE,
                        format!("Close {name}"),
                    )
                    .hint(format!("Close {name} (Ctrl+W)"))
                    .on_click(cx.listener(move |root, _, _, cx| {
                        write(root, &tile_id, PinAct::Close(entry.clone()));
                        cx.notify();
                    })),
                )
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
            let place = place.clone();
            let entry = pin.entry.clone();
            tab = tab
                .cursor_pointer()
                .rounded(crate::gui::theme::RADIUS_CONTROL)
                .hover(|s| s.bg(c.hover))
                .focusable()
                .tab_stop(true)
                .on_click(cx.listener(move |root, _, _, cx| {
                    place.show(root, entry.clone());
                    cx.notify();
                }));
        }
        tabs = tabs.child(kit::target(tab, format!("tab {name}")));
    }
    let offset = handle.offset().x;
    let most = handle.max_offset().x;
    let step = |by: f32| {
        let handle = handle.clone();
        move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut gpui::App| {
            let at = handle.offset();
            let most = handle.max_offset().x;
            let x = (at.x + px(by)).clamp(-most, px(0.0));
            handle.set_offset(gpui::point(x, at.y));
            cx.stop_propagation();
            window.refresh();
        }
    };
    let width = f32::from(room.width) / 2.0;
    // The arrows and the reveal above follow the strip's last layout. When this frame's layout
    // changes them, one more frame draws again (a frame where nothing changed asks for none).
    let edges = more_tabs(offset, most);
    let check = {
        let handle = handle.clone();
        move |_: Bounds<Pixels>, (): (), window: &mut Window, _: &mut gpui::App| {
            let (offset, most) = (handle.offset().x, handle.max_offset().x);
            let width = f32::from(handle.bounds().size.width) as i32;
            if more_tabs(offset, most) != edges || width != strip {
                window.request_animation_frame();
            }
        }
    };
    div()
        .relative()
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .h(Density::Read.row())
        .when(edges.0, |line| {
            line.child(
                kit::IconButton::new(
                    id(&room.key, "tabs-left"),
                    icons::PREVIOUS,
                    "More tabs before",
                )
                .on_click(step(width)),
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
                .child(tabs),
            format!("tabs {}", room.key.tile().0),
        ))
        // The right arrow's room is kept while it is hidden, so showing it never makes the tabs
        // fit again (which would hide it, and so on).
        .child(if edges.1 {
            kit::IconButton::new(id(&room.key, "tabs-right"), icons::NEXT, "More tabs after")
                .on_click(step(-width))
                .into_any_element()
        } else {
            div()
                .flex_none()
                .size(Density::Read.control())
                .into_any_element()
        })
        .child(gpui::canvas(|_, _, _| (), check).absolute().size_0())
        .into_any_element()
}

/// Whether the strip at `offset` (0 or less) of `most` has more tabs before and after it. In
/// plain numbers with half a pixel to spare: `Pixels` orders -0 below 0.
fn more_tabs(offset: Pixels, most: Pixels) -> (bool, bool) {
    let (offset, most) = (f32::from(offset), f32::from(most));
    (offset < -0.5, offset + most > 0.5)
}

/// The `+` search's field, in the tabs' place.
fn search_line(root: &mut SplatRoot, tile: &TileKey, cx: &mut Context<SplatRoot>) -> AnyElement {
    let search = state(root, tile, cx).search.as_mut().expect("open");
    let focus = std::mem::take(&mut search.focus);
    let words = search.words.clone();
    let (change, enter, escape, keys) = (tile.clone(), tile.clone(), tile.clone(), tile.clone());
    let field = kit::TextField::new(id(tile, "search"), words)
        .search()
        .placeholder(SEARCH_HINT)
        .name("Search entries to pin")
        .focus_selected(focus)
        .on_change(cx.listener(move |root, words: &str, _, cx| {
            if let Some(search) = &mut state(root, &change, cx).search {
                search.words = words.to_owned();
                search.chosen = 0;
            }
            cx.notify();
        }))
        .on_enter(act(cx, move |root, window, cx| {
            pin_chosen(root, &enter, window, cx);
            cx.notify();
        }))
        .on_escape(act(cx, move |root, window, cx| {
            close_search(root, &escape, window, cx);
            cx.notify();
        }));
    div()
        .capture_key_down(cx.listener(move |root, event: &gpui::KeyDownEvent, _, cx| {
            let key = event.keystroke.key.as_str();
            if event.keystroke.modifiers.modified() || !matches!(key, "up" | "down") {
                return;
            }
            let count = root.app.lookup.index().map_or(0, |index| {
                state(root, &keys, cx)
                    .search
                    .as_mut()
                    .map_or(0, |search| search.rows(&index).len())
            });
            if let Some(search) = &mut state(root, &keys, cx).search
                && count > 0
            {
                search.chosen = if key == "down" {
                    (search.chosen + 1).min(count - 1)
                } else {
                    search.chosen.saturating_sub(1)
                };
                cx.stop_propagation();
                cx.notify();
            }
        }))
        .h(Density::Read.row())
        .flex()
        .items_center()
        .child(div().flex_1().min_w_0().child(field))
        .into_any_element()
}

/// The `+` search's results, as a list over the body.
fn results(
    root: &mut SplatRoot,
    index: &ContentIndex,
    tile: &TileKey,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let search = state(root, tile, cx).search.as_mut().expect("open");
    let chosen = search.chosen;
    let empty = search.words.trim().is_empty();
    let rows = search.rows(index).to_vec();
    let mut list = div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .flex()
        .flex_col()
        .bg(c.page)
        .border_b(crate::gui::theme::HAIRLINE_WIDTH)
        .border_color(c.hairline)
        .pb(XS);
    if rows.is_empty() && !empty {
        list = list.child(kit::text(
            Type::Body,
            c.muted,
            "Nothing found. Check the spelling, or try fewer words.",
        ));
    }
    for (row, at) in rows.into_iter().enumerate() {
        let item = &index.items[at];
        let name = item.entry.name.clone();
        let detail = index.result_detail(at);
        let tile = tile.clone();
        list = list.child(
            kit::list::Row::new(
                ElementId::Name(
                    format!("screen-{}-{}-result-{row}", tile.grid().0, tile.tile().0).into(),
                ),
                format!("{name} · {detail}"),
            )
            .height(Density::Scan.row())
            .selected(row == chosen)
            .on_click(cx.listener(move |root, _, window, cx| {
                if let Some(search) = &mut state(root, &tile, cx).search {
                    search.chosen = row;
                }
                pin_chosen(root, &tile, window, cx);
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_baseline()
                    .gap(S)
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(kit::text(Type::Body, c.text, name).flex_none())
                    .child(kit::text::one_line(Type::Small, c.muted, detail)),
            ),
        );
    }
    list.into_any_element()
}

/// Enter in the search, or a press on a result: pin the chosen result as the last tab and show
/// it, or show it when it is pinned already. The field closes.
fn pin_chosen(root: &mut SplatRoot, tile: &TileKey, window: &mut Window, cx: &mut gpui::App) {
    let Some(index) = root.app.lookup.index() else {
        return;
    };
    let chosen = state(root, tile, cx).search.as_mut().and_then(|search| {
        let chosen = search.chosen;
        search.rows(&index).get(chosen).copied()
    });
    if let Some(at) = chosen {
        close_search(root, tile, window, cx);
        pin(root, tile, &index, at);
    }
}

/// The search closes (Enter, a result, Escape) and the tile takes the keyboard back, so its
/// keys (Alt+N, Ctrl+Tab, Ctrl+W) work on.
fn close_search(root: &mut SplatRoot, tile: &TileKey, window: &mut Window, cx: &mut gpui::App) {
    let state = root.pages.screen.tile(tile, cx);
    state.kind.entries.search = None;
    let focus = state.focus.clone();
    window.focus(&focus, cx);
}

/// A change of a tile's pins. Every write of them goes through [`write`].
enum PinAct {
    /// Pin an entry as the last tab, or show its tab when it is pinned already.
    Pin(Pin),
    /// Close the tab for an entry.
    Close(PinRef),
}

/// Pin the entry at `at` in `index` as the last tab of `tile` and show it; an entry pinned
/// already is shown, not pinned twice.
fn pin(root: &mut SplatRoot, tile: &TileKey, index: &ContentIndex, at: usize) {
    let pin = Pin::of(&index.items[index.entry_of(at)].entry);
    write(root, tile, PinAct::Pin(pin));
}

/// The one write of a tile's pins, at once through `DmScreen::edit_tile`, with its result line
/// (`Pinned “Goblin”.`, `Closed “Goblin”.`) and Undo in the tile's footer. The tab shown after it
/// is the new pin, the one pinned already (nothing is written), or the tab that takes a closed
/// one's place; a write that does not land shows nothing new.
fn write(root: &mut SplatRoot, tile: &TileKey, act: PinAct) {
    let Some(place) = Place::of(root, tile) else {
        return;
    };
    // The tab to show after it, and whether that needs the write to land.
    let mut after: Option<(PinRef, bool)> = None;
    let written = root
        .app
        .screen
        .edit_tile(tile.grid(), tile.tile(), |kind| {
            let Kind::Entries(pins) = kind else {
                return None;
            };
            match act {
                PinAct::Pin(pin) => {
                    let (entry, told) = (pin.entry.clone(), Told::of(Verb::Pin, &pin.name));
                    let added = matches!(pins.pin(pin), Pinned::Added(_));
                    after = Some((entry, added));
                    added.then_some(told)
                }
                PinAct::Close(entry) => {
                    let (at, closed) = pins.close(&entry)?;
                    after = pins.after_close(at).map(|pin| (pin.entry.clone(), true));
                    Some(Told::of(Verb::Close, &closed.name))
                }
            }
        })
        .is_ok();
    if let Some((entry, needs_write)) = after
        && (written || !needs_write)
    {
        place.show(root, entry);
    }
}

/// The shown entry, read only: the Reader with its live parts. A plain press on a link opens it
/// in Lookup; Ctrl with the press pins it here.
fn reader(
    index: &Arc<ContentIndex>,
    at: usize,
    tile: &TileKey,
    scroll: &ScrollHandle,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let item = &index.items[at];
    let id = item.entry.id;
    let (on_open, on_note) = (tile.clone(), tile.clone());
    let open = cx.listener(move |root: &mut SplatRoot, link: &EntryLink, window, cx| {
        let Some(index) = root.app.lookup.index() else {
            return;
        };
        let Some(at) = link.place_in(&index) else {
            return;
        };
        if window.modifiers().control {
            pin(root, &on_open, &index, at);
        } else {
            root.app.lookup.open_position(at);
        }
        cx.notify();
    });
    let follow = cx.listener(move |root: &mut SplatRoot, note: &str, window, cx| {
        if window.modifiers().control {
            if let Some(index) = root.app.lookup.index()
                && let crate::world::Go::Item(at, _) = index.resolve_link(note, Some(id))
            {
                pin(root, &on_note, &index, at);
            }
        } else {
            let SplatRoot { app, ctx, .. } = root;
            app.lookup.open_note_link(note, Some(id), ctx);
        }
        cx.notify();
    });
    let follow: crate::gui::pages::reader::entry::OnNote = Rc::new(follow);
    // A plain note reads as World and Lookup read it: its sections with their roll tables. An
    // entry with a kind reads as the Reader shows every entry.
    let view = if item.is_note() {
        let name = format!("screen-{}-{}-text", tile.grid().0, tile.tile().0);
        div()
            .flex()
            .flex_col()
            .gap(S)
            .pt(S)
            .children(crate::gui::pages::world::reader::note_sections(
                |at| ElementId::NamedInteger(name.clone().into(), at as u64),
                item,
                index,
                scroll,
                follow,
                cx,
            ))
            .into_any_element()
    } else {
        EntryView::new(
            ElementId::Name(
                format!("screen-{}-{}-entry-{}", tile.grid().0, tile.tile().0, id).into(),
            ),
            item.entry.name.clone(),
            Some(&item.entry),
            item.entry.body.clone(),
            Source {
                path: item.entry.path.clone(),
                owner: item.owner.clone(),
                builtin: item.is_builtin(),
            },
            index_links(index.clone()),
        )
        .on_open(move |link, window, cx| open(link, window, cx))
        .on_note(move |note, window, cx| follow(note, window, cx))
        .jump_in(scroll)
        .into_any_element()
    };
    kit::scroll::scroll_column_with(
        ElementId::Name(format!("screen-{}-{}-reader", tile.grid().0, tile.tile().0).into()),
        scroll,
        div().pr(S).child(view),
    )
    .into_any_element()
}

/// Keys while the tile has the keyboard: Ctrl+Tab and Ctrl+Shift+Tab show the next and the
/// previous tab, round; Alt+N opens the search; Ctrl+W closes the shown tab.
pub(super) fn key(
    root: &mut SplatRoot,
    tile: &TileKey,
    key: &str,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let Some(place) = Place::of(root, tile) else {
        return false;
    };
    let Some(pins) = pins_of(root, tile) else {
        return false;
    };
    let shown = pins.shown(place.kept(root).as_ref());
    match key {
        "alt-n" => open_search(root, tile, cx),
        "ctrl-tab" | "ctrl-shift-tab" => {
            let step = if key == "ctrl-tab" { 1 } else { -1 };
            if let Some(next) = shown.and_then(|at| pins.step(at, step)) {
                place.show(root, next.entry.clone());
            }
        }
        "ctrl-w" => {
            if let Some(pin) = shown.and_then(|at| pins.get(at)) {
                write(root, tile, PinAct::Close(pin.entry.clone()));
            }
        }
        _ => return false,
    }
    true
}

use kit::WithTooltip as _;
