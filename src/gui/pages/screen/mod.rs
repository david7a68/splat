//! The DM screen (`docs/design-system.md`, The DM screen): tiles on a grid of 12 columns, the
//! band at the page's bottom edge, and the keys that move between tiles and grids. The data is
//! `crate::screen`; this area draws it and keeps the window's own state (focus, scroll places,
//! the dot under the pointer).
//!
//! - `tile`: the one tile contract every kind plugs into (title line, focus look, a `Pane` body
//!   with its own footer, the wrong-reference state).
//! - `tiles`: one module for each kind.
//! - `band`: the grid's name, its dots and their preview.
//! - `keys`: F6, Shift+F6, Alt+1 to Alt+9, Ctrl+PageUp and Ctrl+PageDown, Ctrl+1 to Ctrl+9.
use crate::gui::theme::{self, L, S, Type, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{self, ShownGrid, TileKey, View};
use gpui::{
    AnyElement, Context, FocusHandle, InteractiveElement, IntoElement, ParentElement, Pixels,
    ScrollHandle, Styled, UniformListScrollHandle, Window, div, px,
};
use std::collections::HashMap;
use std::path::PathBuf;

mod arrange;
mod band;
mod keys;
pub(crate) use keys::key_down;
mod settings;
mod tile;
mod tiles;
pub(crate) use tiles::lookup::take_keyboard as lookup_take_keyboard;

#[cfg(test)]
mod tests;

/// A tile's own window state: its keyboard focus, its body's scroll place, its rows' scroll and
/// their keyboard focus (the chosen row is the row with the keyboard; `tile::rows`), and what its
/// kind keeps from frame to frame. A change of grid keeps it.
pub(crate) struct TileState {
    pub(crate) focus: FocusHandle,
    pub(crate) body: ScrollHandle,
    pub(crate) rows: UniformListScrollHandle,
    pub(crate) row_focus: Vec<FocusHandle>,
    pub(crate) kind: tiles::Kept,
}

/// The window's state of one campaign's DM screen as it was read: each tile's state, by its
/// key. A campaign switch makes another (the old one is dropped with its tiles), and a new read
/// retires the state of each tile it no longer holds.
pub(crate) struct Loaded {
    file: PathBuf,
    /// The revision of the read it was matched to.
    seen: Option<crate::design::memo::Revision>,
    tiles: HashMap<TileKey, TileState>,
}

/// This area's GPUI-only state, kept in `root.pages.screen`. The page has no keyboard of its
/// own: the root takes its keys wherever the keyboard is (`keys::key_down`).
#[derive(Default)]
pub struct State {
    pub(crate) loaded: Option<Loaded>,
    /// The grid's scroll.
    pub(crate) grid_scroll: ScrollHandle,
    /// Each grid dot's keyboard focus, in the grids' order.
    pub(crate) dots: Vec<FocusHandle>,
    /// The dot under the pointer: its grid's preview shows.
    pub(crate) hovered_dot: Option<usize>,
    /// A tile's settings dialog, while it is open.
    pub(crate) settings: Option<settings::Open>,
    /// Arrange mode's own GPUI state (the grid's geometry, the rename dialog).
    pub(crate) arrange: arrange::State,
}

impl State {
    /// Match the window's state to the DM screen as read: another campaign starts afresh; a new
    /// read retires each tile it no longer holds, and the others keep theirs. Constant time
    /// while nothing was read again.
    pub(crate) fn follow(&mut self, screen: &screen::DmScreen) {
        let Some(file) = screen.path() else {
            self.loaded = None;
            return;
        };
        let revision = screen.revision();
        match &mut self.loaded {
            Some(loaded) if loaded.file == file => {
                if loaded.seen != Some(revision) {
                    loaded.seen = Some(revision);
                    loaded.tiles.retain(|key, _| screen.holds(key));
                }
            }
            _ => {
                self.loaded = Some(Loaded {
                    file,
                    seen: Some(revision),
                    tiles: HashMap::new(),
                });
            }
        }
    }

    /// The state of the tile `key` names, made the first time it shows.
    pub(crate) fn tile(&mut self, key: &TileKey, cx: &mut gpui::App) -> &mut TileState {
        if self
            .loaded
            .as_ref()
            .is_none_or(|loaded| loaded.file != key.file())
        {
            self.loaded = Some(Loaded {
                file: key.file().to_path_buf(),
                seen: None,
                tiles: HashMap::new(),
            });
        }
        let loaded = self.loaded.as_mut().expect("made above");
        loaded
            .tiles
            .entry(key.clone())
            .or_insert_with(|| TileState {
                focus: cx.focus_handle(),
                body: ScrollHandle::new(),
                rows: UniformListScrollHandle::new(),
                row_focus: Vec::new(),
                kind: tiles::Kept::default(),
            })
    }

    /// The state of the tile `key` names, when it has shown.
    pub(crate) fn tile_if(&self, key: &TileKey) -> Option<&TileState> {
        self.loaded.as_ref()?.tiles.get(key)
    }
}

/// Once, when the root is built.
pub(crate) fn init(_root: &mut SplatRoot, _window: &mut Window, _cx: &mut Context<SplatRoot>) {}

/// Once per frame, before anything draws: the window's state follows what was read.
pub(crate) fn poll(root: &mut SplatRoot, _window: &mut Window, _cx: &mut Context<SplatRoot>) {
    root.pages.screen.follow(&root.app.screen);
}

/// What the page shows now: the one decision that drawing and the keys both take.
pub(crate) fn view(root: &mut SplatRoot) -> Option<View> {
    let played = root.app.sessions.played_session() != crate::sessions::page::Played::No;
    root.app.screen.view(
        root.app.campaigns.active_id(),
        played,
        &root.app.screen_kept,
    )
}

/// The height of `rows` grid rows.
fn height_of_rows(rows: u32, row_height: f32, gap: f32) -> Pixels {
    px(rows as f32 * (row_height + gap) - gap)
}

/// Whether the grid shows as one column in a room `width` wide.
pub(crate) fn stacked(width: Pixels) -> bool {
    f32::from(width) < screen::STACK_BELOW
}

/// Whether the grid the page draws now has the Lookup tile: Lookup is drawn there and the side
/// panel does not open (`SplatRoot::place_lookup`). It reads the page's one [`View`], so the
/// draw, the side panel and the keys that open Lookup take one decision.
pub(crate) fn lookup_tile(root: &mut SplatRoot) -> bool {
    root.app.page == crate::Page::Screen
        && matches!(view(root), Some(View::Grid(shown)) if shown.grid.has_lookup())
}

/// The page.
pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let (body, band) = match view(root) {
        None => (div().into_any_element(), None),
        Some(View::NotPlayed) => (not_played(cx), None),
        Some(View::Fault(unreadable)) => (self::unreadable(root, &unreadable), None),
        Some(View::Grid(shown)) => {
            let (area, band) = grid(root, shown, window, cx);
            (area, Some(band))
        }
    };
    // The page's result area is the shell's, drawn in every view: the answer to an act never
    // goes unseen because the view changed under it (a file that became unreadable).
    let results = footer(root, screen::Footer::Page, "screen-footer", cx);
    let dialog = settings::dialog(root, window, cx).or_else(|| arrange::rename_dialog(root, cx));
    div()
        .id("screen-page")
        .key_context("DmScreen")
        .flex()
        .flex_col()
        .size_full()
        .child(div().flex_1().min_h_0().child(body))
        .children(results)
        .children(band)
        .children(dialog)
        .into_any_element()
}

/// No session is being played: the page's empty state, with `Go to Sessions`.
fn not_played(cx: &mut Context<SplatRoot>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .size_full()
        .child(kit::page_header(
            crate::Page::Screen.name(),
            None,
            Vec::new(),
        ))
        .child(kit::empty_state(
            icons::SCREEN,
            "No session is being played",
            "The DM screen holds the party, the fight and your notes while you play a session.",
            Some(
                kit::Button::primary("screen-go-sessions", "Go to Sessions").on_click(
                    cx.listener(|root, _, _, cx| root.show_page(crate::Page::Sessions, cx)),
                ),
            ),
        ))
        .into_any_element()
}

/// `DM screen.json` cannot be read: the fault in the empty state's place, with its reason and
/// line, and `Open the folder`. The rest of the campaign works.
fn unreadable(root: &SplatRoot, unreadable: &screen::Unreadable) -> AnyElement {
    let c = colors();
    let mut message = kit::Message::new(kit::Tone::Error, "Splat cannot read DM screen.json.")
        .detail(kit::text(Type::Body, c.text, unreadable.words()));
    if let Some(root_folder) = root.app.screen.root()
        && let Some(url) = crate::design::outcome::file_url(root_folder)
    {
        let hint = root_folder.display().to_string();
        message = message.action(
            kit::Link::new("screen-open-folder", "Open the folder")
                .hint(hint)
                .on_click(move |_, _, cx| cx.open_url(&url)),
        );
    }
    div()
        .flex()
        .flex_col()
        .size_full()
        .child(kit::page_header(
            crate::Page::Screen.name(),
            None,
            Vec::new(),
        ))
        .child(div().max_w(theme::READER_MEASURE).child(message))
        .into_any_element()
}

/// A footer of the DM screen (`DmScreen::footer`): the last write's result with its Undo where
/// it shows, and on the page a write that did not land. `None` while it holds nothing.
pub(crate) fn footer(
    root: &SplatRoot,
    footer: screen::Footer,
    id: &str,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    use crate::design::outcome::{Messages, PaneFrame};
    let frame = PaneFrame::new();
    let mut messages = Messages::new();
    root.app.screen.footer(&frame, &mut messages, &footer);
    let lines = messages.into_plain();
    if lines.is_empty() {
        return None;
    }
    let lines = kit::messages::lines(
        id.to_owned(),
        lines,
        cx.listener(
            |root, pressed: &kit::messages::Pressed<screen::FooterAct>, _, cx| {
                if let Some(press) = pressed.take()
                    && let Some(ticket) = press.ticket
                {
                    match press.id {
                        screen::FooterAct::Undo => {
                            let _ = root.app.screen.undo(ticket);
                        }
                    }
                    cx.notify();
                }
            },
        ),
    );
    Some(
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(S)
            .py(S)
            .border_t(theme::HAIRLINE_WIDTH)
            .border_color(colors().hairline)
            .children(lines)
            .into_any_element(),
    )
}

/// The grid shown (its scrolling area) and the band under it, apart: the page's result area
/// goes between them (`render`).
fn grid(
    root: &mut SplatRoot,
    shown: ShownGrid,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, AnyElement) {
    let width = root.page_width(window) - theme::SCROLL_BAR_WIDTH;
    let stacked = stacked(width);
    // A grid that became stacked ends Arrange mode (`Move::Stacked`).
    if stacked && root.app.screen_mode.arranging() {
        root.app
            .screen_mode
            .go(screen::Move::Stacked, true, &shown.grid);
    }
    let arranging = root.app.screen_mode.arranging();
    let row_height = screen::settings(&root.app.screen_kept).row_height.px();
    let gap = f32::from(L);
    let (laid, height) = screen::lay(&shown.grid, f32::from(width), row_height, gap, stacked);
    let geometry =
        arrange::Geometry::new(screen::column_width(f32::from(width), gap), row_height, gap);
    let order = shown.tiles();
    let mut tiles = Vec::with_capacity(laid.len());
    for (number, (key, tile)) in order.iter().enumerate() {
        let Some((_, rect)) = laid.iter().find(|(id, _)| *id == tile.id) else {
            continue;
        };
        tiles.push(
            div()
                .absolute()
                .left(px(rect.x))
                .top(px(rect.y))
                .w(px(rect.width))
                .h(px(rect.height))
                .child(tile::render(root, key, tile, *rect, number + 1, window, cx))
                .into_any_element(),
        );
    }
    // A tile just added comes whole into view.
    if let Some(added) = root.pages.screen.arrange.reveal.take()
        && let Some((_, rect)) = laid.iter().find(|(id, _)| *id == added)
    {
        let handle = &root.pages.screen.grid_scroll;
        let view = f32::from(handle.bounds().size.height);
        let top = -f32::from(handle.offset().y);
        if rect.y < top || rect.y + rect.height > top + view {
            handle.set_offset(gpui::point(px(0.0), px(-rect.y)));
        }
    }
    let content: AnyElement = if arranging {
        // The rows a tile can go to: those in use and two more.
        let rows = shown
            .grid
            .tiles()
            .iter()
            .map(|tile| tile.place.end_row())
            .max()
            .unwrap_or(0)
            + 2;
        let height = rows as f32 * (row_height + gap) - gap;
        let outline = arrange::outline(root, &shown, geometry);
        let follow = arrange::follow_drag(root, cx);
        div()
            .relative()
            .w_full()
            .h(px(height.max(f32::from(height_of_rows(1, row_height, gap)))))
            .child(arrange::measure_grid(geometry, root))
            .child(arrange::free_cells(&shown, geometry, rows))
            .children(tiles)
            .children(outline)
            .children(follow)
            .into_any_element()
    } else if tiles.is_empty() {
        div()
            .pt(S)
            .child(kit::text(
                Type::Body,
                colors().muted,
                "This grid has no tiles.",
            ))
            .into_any_element()
    } else {
        div()
            .relative()
            .w_full()
            .h(px(height))
            .children(tiles)
            .into_any_element()
    };
    let handle = root.pages.screen.grid_scroll.clone();
    let area = kit::target(
        div()
            .size_full()
            .pb(S)
            .child(kit::scroll::scroll_column_with(
                "screen-grid",
                &handle,
                content,
            )),
        "screen-grid",
    )
    .into_any_element();
    (area, band::render(root, &shown, width, stacked, window, cx))
}
