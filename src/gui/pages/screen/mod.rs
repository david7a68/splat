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
use crate::screen::{self, Grid, GridId, TileId};
use gpui::{
    AnyElement, Context, FocusHandle, InteractiveElement, IntoElement, ParentElement, Pixels,
    ScrollHandle, Styled, Window, div, px,
};
use std::collections::HashMap;

mod band;
mod keys;
pub(crate) use keys::key_down;
mod tile;
mod tiles;

#[cfg(test)]
mod tests;

/// A tile's own GPUI state, kept by its id while the page lives: its keyboard focus, its body's
/// scroll place and the row it has chosen. A change of grid keeps them.
pub(crate) struct TileState {
    pub(crate) focus: FocusHandle,
    pub(crate) scroll: ScrollHandle,
    /// The row the arrows chose (the party tile's player).
    pub(crate) selected: usize,
}

/// This area's GPUI-only state, kept in `root.pages.screen`.
#[derive(Default)]
pub struct State {
    /// The page's keyboard focus: its keys reach it while no tile has the keyboard.
    pub(crate) focus: Option<FocusHandle>,
    /// Each tile's state, by its id.
    pub(crate) tiles: HashMap<TileId, TileState>,
    /// The grid's scroll.
    pub(crate) grid_scroll: ScrollHandle,
    /// Each grid dot's keyboard focus, in the grids' order.
    pub(crate) dots: Vec<FocusHandle>,
    /// The dot under the pointer: its grid's preview shows.
    pub(crate) hovered_dot: Option<usize>,
}

impl State {
    /// The state of tile `id`, made the first time the tile shows.
    pub(crate) fn tile(&mut self, id: &TileId, cx: &mut gpui::App) -> &mut TileState {
        self.tiles.entry(id.clone()).or_insert_with(|| TileState {
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            selected: 0,
        })
    }
}

/// Once, when the root is built.
pub(crate) fn init(root: &mut SplatRoot, _window: &mut Window, cx: &mut Context<SplatRoot>) {
    root.pages.screen.focus = Some(cx.focus_handle());
}

/// Once per frame, before anything draws: the page takes the keyboard when nothing else has it,
/// so its keys work from the start.
pub(crate) fn poll(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    if root.app.page != crate::Page::Screen {
        return;
    }
    if let Some(focus) = &root.pages.screen.focus
        && window
            .focused(cx)
            .is_none_or(|focused| focused == root.focus)
    {
        window.focus(focus, cx);
    }
}

/// What the page shows of the active campaign's DM screen: the grid shown, and every grid's id
/// and name (the band, the keys).
pub(crate) struct Shown {
    pub(crate) campaign: uuid::Uuid,
    pub(crate) at: usize,
    pub(crate) grid: Grid,
    pub(crate) grids: Vec<(GridId, String)>,
}

/// The grid shown now, or `None` while no campaign is open or its file cannot be read.
pub(crate) fn shown(root: &SplatRoot) -> Option<Shown> {
    let campaign = root.app.campaigns.active_id()?;
    let screen = root.app.screen.screen().ok()?;
    let at = root.app.screen_kept.shown(campaign, screen);
    Some(Shown {
        campaign,
        at,
        grid: screen.grids()[at].clone(),
        grids: screen
            .grids()
            .iter()
            .map(|grid| (grid.id.clone(), grid.name.clone()))
            .collect(),
    })
}

/// Whether the grid shows as one column in a room `width` wide.
pub(crate) fn stacked(width: Pixels) -> bool {
    f32::from(width) < screen::STACK_BELOW
}

/// The page.
pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let body = if root.app.sessions.played_session() == crate::sessions::page::Played::No {
        not_played(cx)
    } else if let Err(unreadable) = root.app.screen.screen() {
        let unreadable = unreadable.clone();
        self::unreadable(root, &unreadable)
    } else if let Some(shown) = shown(root) {
        grid(root, shown, window, cx)
    } else {
        div().into_any_element()
    };
    let mut page = div()
        .id("screen-page")
        .key_context("DmScreen")
        .flex()
        .flex_col()
        .size_full()
        .child(body);
    if let Some(focus) = &root.pages.screen.focus {
        page = page.track_focus(focus);
    }
    page.into_any_element()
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

/// The grid shown and the band under it.
fn grid(
    root: &mut SplatRoot,
    shown: Shown,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let width = root.page_width(window) - theme::SCROLL_BAR_WIDTH;
    let stacked = stacked(width);
    let row_height = screen::settings(&root.app.screen_kept).row_height.px();
    let (laid, height) = screen::lay(
        &shown.grid,
        f32::from(width),
        row_height,
        f32::from(L),
        stacked,
    );
    let order: Vec<TileId> = shown
        .grid
        .reading_order()
        .into_iter()
        .map(|tile| tile.id.clone())
        .collect();
    let mut tiles = Vec::with_capacity(laid.len());
    for (id, rect) in &laid {
        let Some(tile) = shown.grid.tile(id) else {
            continue;
        };
        let number = order.iter().position(|other| other == id).unwrap_or(0) + 1;
        tiles.push(
            div()
                .absolute()
                .left(px(rect.x))
                .top(px(rect.y))
                .w(px(rect.width))
                .h(px(rect.height))
                .child(tile::render(
                    root,
                    &shown.grid.id,
                    tile,
                    *rect,
                    number,
                    window,
                    cx,
                ))
                .into_any_element(),
        );
    }
    let content: AnyElement = if tiles.is_empty() {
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
    div()
        .flex()
        .flex_col()
        .size_full()
        .child(kit::target(
            div()
                .flex_1()
                .min_h_0()
                .pb(S)
                .child(kit::scroll::scroll_column_with(
                    "screen-grid",
                    &handle,
                    content,
                )),
            "screen-grid",
        ))
        .children(footer(root, screen::Footer::Page, "screen-footer", cx))
        .child(band::render(root, &shown, width, window, cx))
        .into_any_element()
}
