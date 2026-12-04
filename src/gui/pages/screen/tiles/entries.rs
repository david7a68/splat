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
//!   of the words or the index. Up and Down choose a result (by its entry), Enter pins it as the
//!   last tab and shows it, Escape closes the field. An entry pinned already is shown, not pinned
//!   twice. The search is stamped with the pins it was opened on: a change of them closes it.
//! - **Pin and close** are the one write [`write`]: a hold of the tile and one commit
//!   (`OnTile::Pin`, `OnTile::Unpin`), with the result and its Undo in the tile's footer.
//! - **Keys** while the tile has the keyboard: Ctrl+Tab and Ctrl+Shift+Tab show the next and
//!   the previous tab, round; Alt+N opens the search; Ctrl+W closes the shown tab.
use super::super::tile::{self, Body, Room, Stamped, View};
use crate::gui::pages::reader::entry::{EntryLink, EntryView, Source, index_links};
use crate::gui::theme::{Density, MIN_TARGET, S, Type, UNDERLINE_WIDTH, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::lookup::ContentIndex;
use crate::screen::resolved::Resolved;
use crate::screen::{Committed, Found, Kind, OnTile, Pin, PinRef, Pins, Reason, TileKey};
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

/// The tile's view state, kept in its `TileState` (`tiles::Kept::entries`, by its `TileKey`):
/// the tabs' sideways scroll, the tab that scroll last brought into view, the Reader's scroll
/// place, and the `+` search while it is open. What names the tile's pins is stamped with the pins it was made from, so it
/// reads as empty once they changed (`tile::Stamped`): a search open over other pins is closed.
pub(crate) struct Kept {
    tabs: ScrollHandle,
    /// The tab the strip last brought into view, at the strip's width then.
    revealed: Stamped<Pins, Option<(PinRef, i32)>>,
    /// The Reader's scroll place, stamped with the pin it scrolls: another tab starts at the
    /// top, and a tab keeps its place only while it stays the one shown.
    reader: Stamped<Option<PinRef>, ScrollHandle>,
    /// The `+` search while it is open.
    search: Stamped<Pins, Option<Search>>,
}

impl Default for Kept {
    fn default() -> Self {
        Self {
            tabs: ScrollHandle::default(),
            revealed: Stamped::new(Pins::default(), None),
            reader: Stamped::new(None, ScrollHandle::new()),
            search: Stamped::new(Pins::default(), None),
        }
    }
}

impl Kept {
    /// The tile left the screen (another grid, Arrange, another page): the `+` search, part of
    /// its view, closes with it.
    pub(super) fn hidden(&mut self) {
        self.search = Stamped::new(Pins::default(), None);
    }
}

/// The `+` search: its own words, the chosen result by its entry, and the results for the words.
struct Search {
    words: String,
    /// The chosen result's entry: the first result while it is none or not among them.
    chosen: Option<uuid::Uuid>,
    found: Option<Results>,
    /// The field takes the keyboard at its next draw.
    focus: bool,
}

/// The results for `words` in the index of `generation`: entries, each once, best first.
struct Results {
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
            chosen: None,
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
            let mut seen = std::collections::HashSet::new();
            let words = self.words.trim().to_lowercase();
            if !words.is_empty() {
                for at in index.search(&words) {
                    let entry = index.entry_of(at);
                    if seen.insert(index.items[entry].entry.id) {
                        rows.push(entry);
                    }
                    if rows.len() == RESULTS {
                        break;
                    }
                }
            }
            self.found = Some(Results {
                words: self.words.clone(),
                generation,
                rows,
            });
        }
        &self.found.as_ref().expect("worked out above").rows
    }

    /// The chosen result's row among the results for the words now: the row of its entry, else
    /// the first.
    fn chosen_row(&mut self, index: &ContentIndex) -> Option<usize> {
        let chosen = self.chosen;
        let rows = self.rows(index);
        let row = chosen.and_then(|id| rows.iter().position(|at| index.items[*at].entry.id == id));
        row.or((!rows.is_empty()).then_some(0))
    }

    /// Choose the result at `row` of the results now, by its entry.
    fn choose(&mut self, index: &ContentIndex, row: usize) {
        self.chosen = self
            .rows(index)
            .get(row)
            .map(|at| index.items[*at].entry.id);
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
    // `Edit in Lookup` names the entry by its id: the index can change before the press. It
    // opens the entry elsewhere (the tile is read only), so it has the icon of Lookup's own
    // title action that opens elsewhere, not a pencil.
    let shown_entry = shown.and_then(|at| pins.get(at)).and_then(|pin| {
        pin.entry
            .resolve(index.as_deref()?)
            .one()
            .map(|one| one.id())
    });
    let mut actions = Vec::new();
    if let Some(entry) = shown_entry {
        actions.push(
            kit::IconButton::new(id(&room.key, "edit"), icons::OPEN_OUT, "Edit in Lookup")
                .on_click(super::super::tile::on(
                    &room.key,
                    cx,
                    move |root, _, _, cx| {
                        root.app.lookup.open_id(entry);
                        cx.notify();
                    },
                ))
                .into_any_element(),
        );
    }
    let tile_id = room.key.clone();
    actions.push(
        kit::IconButton::new(id(&room.key, "pin"), icons::ADD, "Pin an entry")
            .hint("Pin an entry (Alt+N)")
            .on_click(super::super::tile::on(
                &room.key,
                cx,
                move |root, _, _, cx| {
                    open_search(root, &tile_id, cx);
                    cx.notify();
                },
            ))
            .into_any_element(),
    );
    let searching = search_of(root, &room.key, cx).is_some();
    if pins.is_empty() && !searching {
        let tile_id = room.key.clone();
        return View {
            actions,
            body: Body::Empty {
                words: NO_PINS.into(),
                action: Some(
                    kit::Button::secondary(id(&room.key, "pin-first"), "Pin an entry")
                        .on_click(super::super::tile::on(
                            &room.key,
                            cx,
                            move |root, _, _, cx| {
                                open_search(root, &tile_id, cx);
                                cx.notify();
                            },
                        ))
                        .into_any_element(),
                ),
            },
        };
    }
    let top = if searching {
        search_line(root, &room.key, cx)
    } else {
        tabs_line(root, pins, shown, &place, room, cx)
    };
    let shown_pin = shown
        .and_then(|at| pins.get(at))
        .map(|pin| pin.entry.clone());
    let scroll = reader_scroll(root, &room.key, shown_pin, cx);
    // A tab that shows nothing says why, with `Close tab` at the line start under it; its
    // warning mark is the title line's first status.
    let mut status = None;
    let mut missing = |words: String, pin: &Pin, cx: &mut Context<SplatRoot>| {
        let (tile_id, entry) = (room.key.clone(), pin.entry.clone());
        let (mark, words) = tile::missing(words).parts(id(&room.key, "missing"));
        status = Some(mark);
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(S)
            .child(words)
            .child(
                kit::Button::quiet(id(&room.key, "close-missing"), "Close tab")
                    .line_start()
                    .on_click(super::super::tile::on(
                        &room.key,
                        cx,
                        move |root, _, _, cx| {
                            write(root, &tile_id, OnTile::Unpin(entry.clone()));
                            cx.notify();
                        },
                    )),
            )
            .into_any_element()
    };
    let reader: AnyElement = match (shown.and_then(|at| pins.get(at)), index.as_ref()) {
        (Some(pin), Some(index)) => match pin.entry.resolve(index) {
            Resolved::One(one) => reader(index, one.at(), &room.key, &scroll, cx),
            Resolved::Many(files) => missing(
                format!(
                    "More than one file has “{}”: {}. Splat shows none of them. Keep one in \
                     Library.",
                    pin.name,
                    files_named(index, &files)
                ),
                pin,
                cx,
            ),
            Resolved::None => missing(format!("No package gives “{}”.", pin.name), pin, cx),
        },
        (Some(_), None) => {
            kit::text(Type::Body, colors().muted, "Reading content…").into_any_element()
        }
        (None, _) => div().into_any_element(),
    };
    let results = (searching && index.is_some())
        .then(|| results(root, index.as_ref().expect("checked"), pins, &room.key, cx));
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
    if let Some(mark) = status {
        actions.insert(0, mark);
    }
    View {
        actions,
        body: Body::Fills(body.into_any_element()),
    }
}

/// The tile's view state.
fn state<'a>(root: &'a mut SplatRoot, tile: &TileKey, cx: &mut gpui::App) -> &'a mut Kept {
    &mut root.pages.screen.tile(tile, cx).kind.entries
}

/// The Reader's scroll place for the pin `shown`: the one kept while it scrolls that pin, else a
/// new one at the top.
fn reader_scroll(
    root: &mut SplatRoot,
    tile: &TileKey,
    shown: Option<PinRef>,
    cx: &mut gpui::App,
) -> ScrollHandle {
    let kept = &mut state(root, tile, cx).reader;
    if let Some(handle) = kept.get(&shown) {
        return handle.clone();
    }
    let handle = ScrollHandle::new();
    *kept = Stamped::new(shown, handle.clone());
    handle
}

/// The `+` search, while it is open over the tile's pins as they are now.
fn search_of<'a>(
    root: &'a mut SplatRoot,
    tile: &TileKey,
    cx: &mut gpui::App,
) -> Option<&'a mut Search> {
    let pins = pins_of(root, tile)?;
    state(root, tile, cx).search.get_mut(&pins)?.as_mut()
}

/// `+` and Alt+N: the search field in the tabs' place, with the keyboard.
fn open_search(root: &mut SplatRoot, tile: &TileKey, cx: &mut gpui::App) {
    let Some(pins) = pins_of(root, tile) else {
        return;
    };
    let kept = &mut state(root, tile, cx).search;
    match kept.get_mut(&pins) {
        Some(Some(search)) => search.focus = true,
        _ => *kept = Stamped::new(pins, Some(Search::new())),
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
        let revealed = &mut state(root, &room.key, cx).revealed;
        if revealed.get(pins).and_then(Option::as_ref) != Some(&wanted) {
            handle.scroll_to_item(at);
            *revealed = Stamped::new(pins.clone(), Some(wanted));
        }
    }
    // As the strip's last layout left them: a tab cut at an end is not drawn, so no part of a
    // name shows beside an arrow; a tab far out of view is only its room, so a frame lays out
    // the words of the tabs near the view, however many there are.
    let count = pins.len();
    let seen = seen_tabs(&handle, count);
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
        if let (Seen::Far(width), false) = (seen[at], chosen) {
            tabs = tabs.child(div().flex_none().w(width).h(control));
            continue;
        }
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
            .with_tooltip(name.clone())
            .when(seen[at] != Seen::Whole, |tab| tab.invisible());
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
                    .on_click(super::super::tile::on(
                        &room.key,
                        cx,
                        move |root, _, _, cx| {
                            write(root, &tile_id, OnTile::Unpin(entry.clone()));
                            cx.notify();
                        },
                    )),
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
                .on_click(super::super::tile::on(
                    &room.key,
                    cx,
                    move |root, _, _, cx| {
                        place.show(root, entry.clone());
                        cx.notify();
                    },
                ));
        }
        tabs = tabs.child(kit::target(tab, format!("tab {name}")));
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
    let check = {
        let handle = handle.clone();
        move |_: Bounds<Pixels>, (): (), window: &mut Window, _: &mut gpui::App| {
            let (offset, most) = (handle.offset().x, handle.max_offset().x);
            let width = f32::from(handle.bounds().size.width) as i32;
            if more_tabs(offset, most) != edges
                || width != strip
                || seen_tabs(&handle, count) != seen
            {
                window.request_animation_frame();
            }
        }
    };
    // The line starts `S` left, in the gutter, so the first tab's words stand at the tile's text
    // edge and its padding hangs outside it (as a quiet action that starts a line).
    div()
        .relative()
        .flex()
        .flex_row()
        .items_center()
        .ml(-S)
        .h(Density::Read.row())
        .when(edges.0, |line| {
            line.child(
                kit::IconButton::new(
                    id(&room.key, "tabs-left"),
                    icons::PREVIOUS,
                    "More tabs before",
                )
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
                .child(tabs),
            format!("tabs {}", room.key.tile().0),
        ))
        // The right arrow's room is kept while it is hidden, so showing it never makes the tabs
        // fit again (which would hide it, and so on).
        .child(if edges.1 {
            kit::IconButton::new(id(&room.key, "tabs-right"), icons::NEXT, "More tabs after")
                .on_click(step(true))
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

/// The `+` search's field, in the tabs' place.
fn search_line(root: &mut SplatRoot, tile: &TileKey, cx: &mut Context<SplatRoot>) -> AnyElement {
    let search = search_of(root, tile, cx).expect("open");
    let focus = std::mem::take(&mut search.focus);
    let words = search.words.clone();
    let (change, enter, escape, keys) = (tile.clone(), tile.clone(), tile.clone(), tile.clone());
    let field = kit::TextField::new(id(tile, "search"), words)
        .search()
        .placeholder(SEARCH_HINT)
        .name("Search entries to pin")
        .focus_selected(focus)
        .on_change(super::super::tile::on(
            tile,
            cx,
            move |root, words: &str, _, cx| {
                if let Some(search) = search_of(root, &change, cx) {
                    search.words = words.to_owned();
                    search.chosen = None;
                }
                cx.notify();
            },
        ))
        .on_enter(super::super::tile::on_act(
            tile,
            cx,
            move |root, window, cx| {
                pin_chosen(root, &enter, window, cx);
                cx.notify();
            },
        ))
        .on_escape(super::super::tile::on_act(
            tile,
            cx,
            move |root, window, cx| {
                close_search(root, &escape, window, cx);
                cx.notify();
            },
        ));
    div()
        .capture_key_down(super::super::tile::on(
            tile,
            cx,
            move |root, event: &gpui::KeyDownEvent, _, cx| {
                let key = event.keystroke.key.as_str();
                if event.keystroke.modifiers.modified() || !matches!(key, "up" | "down") {
                    return;
                }
                let Some(index) = root.app.lookup.index() else {
                    return;
                };
                if let Some(search) = search_of(root, &keys, cx)
                    && let Some(row) = search.chosen_row(&index)
                {
                    let count = search.rows(&index).len();
                    let next = if key == "down" {
                        (row + 1).min(count - 1)
                    } else {
                        row.saturating_sub(1)
                    };
                    search.choose(&index, next);
                    tile::reveal_row(root, &keys, next, cx);
                    cx.stop_propagation();
                    cx.notify();
                }
            },
        ))
        .h(Density::Read.row())
        .flex()
        .items_center()
        .child(div().flex_1().min_w_0().child(field))
        .into_any_element()
}

/// The `+` search's results, as a list on a raised layer over the body (`tile::picker`): a
/// press on one pins it; a result pinned already says so at its row's end.
fn results(
    root: &mut SplatRoot,
    index: &Arc<ContentIndex>,
    pins: &Pins,
    tile: &TileKey,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let search = search_of(root, tile, cx).expect("open");
    let chosen = search.chosen_row(index);
    let empty = search.words.trim().is_empty();
    let rows = search.rows(index).to_vec();
    if empty {
        return div().into_any_element();
    }
    let layer = div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .p(XS)
        .bg(c.raised)
        .border(crate::gui::theme::HAIRLINE_WIDTH)
        .border_color(c.rule)
        .rounded(crate::gui::theme::RADIUS_LAYER)
        .shadow_lg()
        .occlude();
    if rows.is_empty() {
        return layer
            .child(kit::text(
                Type::Body,
                c.muted,
                "Nothing found. Check the spelling, or try fewer words.",
            ))
            .into_any_element();
    }
    // What a press on each row does: pin it, show its tab, or nothing (the reason at its end).
    let states: Vec<Row> = rows
        .iter()
        .map(|at| match crate::screen::resolve_at(index, *at) {
            Resolved::One(one) if pins.tab_of(index, one).is_some() => Row::Pinned,
            Resolved::One(_) => Row::Free,
            Resolved::Many(_) | Resolved::None => Row::NotOne,
        })
        .collect();
    let height = Density::Scan.row();
    let count = rows.len();
    let (index, key) = (index.clone(), tile.clone());
    let list = tile::picker(
        root,
        tile,
        count,
        height,
        chosen,
        move |_, row, _, _| {
            let item = &index.items[rows[row]];
            let (name, entry) = (item.entry.name.clone(), item.entry.id);
            let detail = index.result_detail(rows[row]);
            let key = key.clone();
            tile::RowContent {
                name: format!("{name} · {detail}"),
                hover: None,
                content: div()
                    .flex()
                    .flex_row()
                    .items_baseline()
                    .gap(S)
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(kit::text(Type::Body, c.text, name).flex_none())
                    .child(div().flex_1().min_w_0().child(kit::text::one_line(
                        Type::Small,
                        c.muted,
                        detail,
                    )))
                    .children(match states[row] {
                        Row::Free => None,
                        Row::Pinned => Some(kit::text(Type::Small, c.muted, "Pinned").flex_none()),
                        Row::NotOne => {
                            Some(kit::text(Type::Small, c.muted, MORE_THAN_ONE).flex_none())
                        }
                    })
                    .into_any_element(),
                act: Rc::new(move |root, window, cx| {
                    pin_entry(root, &key, entry, window, cx);
                    cx.notify();
                }),
                act_words: None,
                aside: None,
            }
        },
        cx,
    );
    layer
        .child(div().h(height * count as f32).child(list))
        .into_any_element()
}

/// A result row's state: what a press on it does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    /// It pins the entry.
    Free,
    /// It shows the entry's tab.
    Pinned,
    /// It pins nothing: more than one file has the entry (or none now). The row says so.
    NotOne,
}

/// The reason at the end of a result that more than one file has.
const MORE_THAN_ONE: &str = "In more than one file";

/// The files' names, for a message: `A.md and B.md`, `A.md, B.md and C.md`.
fn files_named(index: &ContentIndex, files: &[Found]) -> String {
    let names: Vec<&str> = files
        .iter()
        .map(|file| {
            let path = file.path(index);
            path.rsplit('/').next().unwrap_or(path)
        })
        .collect();
    match names.split_last() {
        Some((last, [])) => (*last).to_owned(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    }
}

/// Enter in the search: pin the chosen result (by its entry), as a press on it does.
fn pin_chosen(root: &mut SplatRoot, tile: &TileKey, window: &mut Window, cx: &mut gpui::App) {
    let Some(index) = root.app.lookup.index() else {
        return;
    };
    let chosen = search_of(root, tile, cx).and_then(|search| {
        let row = search.chosen_row(&index)?;
        search
            .rows(&index)
            .get(row)
            .map(|at| index.items[*at].entry.id)
    });
    if let Some(entry) = chosen {
        pin_entry(root, tile, entry, window, cx);
    }
}

/// Pin the entry `entry` (by its id, as the index may change before the press lands) as the last
/// tab and show it, or show it when it is pinned already. The field closes.
fn pin_entry(
    root: &mut SplatRoot,
    tile: &TileKey,
    entry: uuid::Uuid,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let Some(index) = root.app.lookup.index() else {
        return;
    };
    close_search(root, tile, window, cx);
    let resolved = crate::screen::resolve(&index, &splat_content::content::Reference::Id(entry));
    pin(root, tile, &index, resolved);
}

/// Escape while `tile` holds the keyboard with its `+` search open: the search closes, before
/// the shell's Escape closes another panel. True when it took the key.
pub(super) fn take_escape(
    root: &mut SplatRoot,
    tile: &TileKey,
    window: &mut Window,
    cx: &mut gpui::App,
) -> bool {
    let held = root
        .pages
        .screen
        .tile(tile, cx)
        .focus
        .contains_focused(window, cx);
    if !held || search_of(root, tile, cx).is_none() {
        return false;
    }
    close_search(root, tile, window, cx);
    true
}

/// The search closes (Enter, a result, Escape) and the tile takes the keyboard back, so its
/// keys (Alt+N, Ctrl+Tab, Ctrl+W) work on.
fn close_search(root: &mut SplatRoot, tile: &TileKey, window: &mut Window, cx: &mut gpui::App) {
    let state = root.pages.screen.tile(tile, cx);
    state.kind.entries.search = Stamped::new(Pins::default(), None);
    let focus = state.focus.clone();
    window.focus(&focus, cx);
}

/// Show the tab of `pin` in `tile`, as kept for the next draw.
pub(super) fn show_tab(root: &mut SplatRoot, tile: &TileKey, pin: PinRef) {
    if let Some(place) = Place::of(root, tile) {
        place.show(root, pin);
    }
}

/// Pin the entry `resolved` names as the last tab of `tile` and show it. An entry that has a
/// tab already (by whatever spelling its pin was saved) shows that tab; an entry that no single
/// file gives is not pinned.
fn pin(root: &mut SplatRoot, tile: &TileKey, index: &ContentIndex, resolved: Resolved<Found>) {
    let (Resolved::One(one), Some(pins)) = (resolved, pins_of(root, tile)) else {
        return;
    };
    match pins.fresh(index, one) {
        Ok(fresh) => write(root, tile, OnTile::Pin(fresh)),
        Err(at) => {
            if let Some(pin) = pins.get(at) {
                show_tab(root, tile, pin.entry.clone());
            }
        }
    }
}

/// The one write of a tile's pins (`OnTile::Pin`, `OnTile::Unpin`): it holds the tile as it is
/// and commits in this one event (`DmScreen::hold`, `DmScreen::commit`), with its result line
/// (`Pinned “Goblin”.`, `Closed “Goblin”.`) and Undo in the tile's footer. The tab shown after
/// it is the new pin, the one pinned already (nothing is written), or the tab that takes a closed
/// one's place; an act that does not land shows nothing new.
fn write(root: &mut SplatRoot, tile: &TileKey, act: OnTile) {
    let Some(place) = Place::of(root, tile) else {
        return;
    };
    let Some(held) = root.app.screen.hold(tile.clone()) else {
        return;
    };
    // The tab to show after it, and whether that needs the write to land.
    let after = match (&act, &held.was().kind) {
        (OnTile::Pin(fresh), _) => Some((fresh.entry().clone(), true)),
        (OnTile::Unpin(entry), Kind::Entries(pins)) => {
            let mut pins = pins.clone();
            pins.close(entry)
                .and_then(|(at, _)| pins.after_close(at).map(|pin| (pin.entry.clone(), true)))
        }
        _ => None,
    };
    let landed = match root.app.screen.commit(held, act) {
        Ok(Committed::Written) => true,
        Ok(Committed::Unchanged) => false,
        // A refusal shows nothing new. Its answer is the DM screen's, in this tile's footer
        // (`Target::footer`): the file changed outside and was kept, it could not be read
        // (the hold is kept), or the system refused the write. The others cannot follow a hold
        // of this event, or have nothing to say (the tile is gone).
        Err(refused) => match refused.reason {
            Reason::Gone
            | Reason::Changed
            | Reason::Unreadable
            | Reason::Rule(_)
            | Reason::ChangedOutside
            | Reason::NotSaved(_) => return,
        },
    };
    if let Some((entry, needs_write)) = after
        && (landed || !needs_write)
    {
        place.show(root, entry);
    }
}

/// A link in the shown entry that names an entry: each kind the Reader gives. Web links and
/// dice keep the Reader's own acts.
enum Named {
    /// A related, feature or spell link: its entry by id.
    Entry(EntryLink),
    /// A note link's words (`[[…]]`).
    Note(String),
    /// A bold name's words.
    Bold(String),
}

/// A press on a link that names an entry, in the entry `from` of `tile`: with Ctrl (`pin_it`) it
/// pins that entry here (one named by no single entry opens Lookup on it); else it opens in
/// Lookup, as a press in any reader does.
fn follow_named(
    root: &mut SplatRoot,
    tile: &TileKey,
    from: uuid::Uuid,
    named: Named,
    pin_it: bool,
) {
    let Some(index) = root.app.lookup.index() else {
        return;
    };
    // With Ctrl: the entry the link names, the one way the reader made it a link, resolved; a
    // pin only of an entry that one file gives.
    if pin_it {
        let found = match &named {
            Named::Entry(link) => link.place_in(&index),
            Named::Note(words) | Named::Bold(words) => {
                match index.resolve_link(words, Some(from)) {
                    crate::world::Go::Item(at, _) => Some(at),
                    crate::world::Go::Many(_)
                    | crate::world::Go::Missing(_)
                    | crate::world::Go::Timeline(_)
                    | crate::world::Go::Reload(_)
                    | crate::world::Go::Join(_) => None,
                }
            }
        };
        if let Some(at) = found
            && let resolved @ Resolved::One(_) = crate::screen::resolve_at(&index, at)
        {
            pin(root, tile, &index, resolved);
            return;
        }
    }
    // Else Lookup's own route for each kind, as a press in any reader: a note link with its
    // heading, a bold name by its words.
    match named {
        Named::Entry(link) => {
            if let Some(at) = link.place_in(&index) {
                root.app
                    .lookup
                    .open_id(index.items[index.entry_of(at)].entry.id);
            }
        }
        Named::Note(note) => {
            let SplatRoot { app, ctx, .. } = root;
            app.lookup.open_note_link(&note, Some(from), ctx);
        }
        Named::Bold(words) => root.app.lookup.open_words(&words),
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
    let named = |make: fn(&str) -> Named| {
        let followed = tile.clone();
        let take = super::super::tile::on(
            tile,
            cx,
            move |root: &mut SplatRoot, words: &str, window, cx| {
                follow_named(root, &followed, id, make(words), window.modifiers().control);
                cx.notify();
            },
        );
        let take: crate::gui::pages::reader::entry::OnNote = Rc::new(take);
        take
    };
    let (follow, bold) = (
        named(|words| Named::Note(words.to_owned())),
        named(|words| Named::Bold(words.to_owned())),
    );
    let on_open = tile.clone();
    let open = super::super::tile::on(
        tile,
        cx,
        move |root: &mut SplatRoot, link: &EntryLink, window, cx| {
            let pin_it = window.modifiers().control;
            follow_named(root, &on_open, id, Named::Entry(link.clone()), pin_it);
            cx.notify();
        },
    );
    // A plain note reads as World and Lookup read it: its sections with their roll tables. An
    // entry with a kind reads as the Reader shows every entry.
    let view = if item.is_note() {
        let name = format!("screen-{}-{}-text", tile.grid().0, tile.tile().0);
        div()
            .flex()
            .flex_col()
            .gap(S)
            .children(crate::gui::pages::world::reader::note_sections(
                |at| ElementId::NamedInteger(name.clone().into(), at as u64),
                item,
                index,
                scroll,
                crate::gui::pages::world::reader::Links {
                    on_note: follow,
                    on_named: Some(bold),
                    at_top: true,
                },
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
        .on_named(move |words, window, cx| bold(words, window, cx))
        .jump_in(scroll)
        .into_any_element()
    };
    div()
        .relative()
        .size_full()
        .min_h_0()
        .child(kit::scroll::scroll_column_with(
            ElementId::Name(format!("screen-{}-{}-reader", tile.grid().0, tile.tile().0).into()),
            scroll,
            div().pr(S).child(view),
        ))
        .child(kit::scroll::foot_rule(scroll))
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
                write(root, tile, OnTile::Unpin(pin.entry.clone()));
            }
        }
        _ => return false,
    }
    true
}

use kit::WithTooltip as _;
