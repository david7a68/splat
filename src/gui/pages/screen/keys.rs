//! The DM screen's keys. F6 and Shift+F6 move the keyboard to the next and the previous tile in
//! reading order, and wrap; Alt+1 to Alt+9 go to tile N. Ctrl+PageDown and Ctrl+PageUp show the
//! next and the previous grid and stop at the ends; Ctrl+1 to Ctrl+9 show grid N. Any other key
//! goes to the tile that holds the keyboard (`tiles::key`). No key hint is drawn.
//!
//! The root's key listener calls [`key_down`] wherever the keyboard is (a rail item just
//! pressed, Lookup beside the page), so the keys work while the DM screen is shown.
use super::{Shown, tiles};
use crate::gui::SplatRoot;
use crate::screen::TileId;
use gpui::{Context, KeyDownEvent, Window};

/// The page's keys, while it is shown.
pub(crate) fn key_down(
    root: &mut SplatRoot,
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if root.app.page != crate::Page::Screen
        || root.modal_open(cx)
        || !root.app.screen_mode.tiles_act()
    {
        return;
    }
    let Some(shown) = super::shown(root) else {
        return;
    };
    let keystroke = &event.keystroke;
    let m = keystroke.modifiers;
    let key = keystroke.key.as_str();
    let only = |control: bool, alt: bool, shift: bool| {
        m.control == control && m.alt == alt && m.shift == shift && !m.platform && !m.function
    };
    let number = key.parse::<usize>().ok().filter(|n| (1..=9).contains(n));
    let took = match (key, number) {
        ("f6", _) if only(false, false, m.shift) => {
            step_tile(root, &shown, if m.shift { -1 } else { 1 }, window, cx)
        }
        (_, Some(n)) if only(false, true, false) => focus_tile(root, &shown, n - 1, window, cx),
        ("pagedown", _) if only(true, false, false) => show_grid(root, &shown, shown.at + 1),
        ("pageup", _) if only(true, false, false) => match shown.at.checked_sub(1) {
            Some(at) => show_grid(root, &shown, at),
            None => true,
        },
        (_, Some(n)) if only(true, false, false) => show_grid(root, &shown, n - 1),
        _ if only(false, false, false) => tile_key(root, &shown, key, window, cx),
        _ => false,
    };
    if took {
        cx.stop_propagation();
        cx.notify();
    }
}

/// Ctrl+J while the DM screen is shown: the first section tile on this session's note in the
/// grid shown takes the keyboard (`tiles::take_keyboard`), and the Notes panel does not open.
/// False on a grid without one: Notes is the side panel, as on every page.
pub(crate) fn notes_key(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    if root.app.page != crate::Page::Screen || !root.app.screen_mode.tiles_act() {
        return false;
    }
    let Some(shown) = super::shown(root) else {
        return false;
    };
    let order = shown.grid.reading_order();
    tiles::take_keyboard(root, &order, window, cx)
}

/// Ctrl+S while the DM screen is shown and a tile's note has the keyboard: that note saves
/// (`tiles::save_key`). False when no tile's note has it.
pub(crate) fn save_key(root: &mut SplatRoot, window: &Window, cx: &mut Context<SplatRoot>) -> bool {
    if root.app.page != crate::Page::Screen {
        return false;
    }
    let Some(shown) = super::shown(root) else {
        return false;
    };
    let order = shown.grid.reading_order();
    tiles::save_key(root, &order, window, cx)
}

/// The tiles of the grid shown, in reading order.
fn order(shown: &Shown) -> Vec<TileId> {
    shown
        .grid
        .reading_order()
        .into_iter()
        .map(|tile| tile.id.clone())
        .collect()
}

/// The tile that holds the keyboard, by its place in reading order.
fn holding(
    root: &mut SplatRoot,
    order: &[TileId],
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<usize> {
    order.iter().position(|id| {
        root.pages
            .screen
            .tiles
            .get(id)
            .is_some_and(|state| state.focus.contains_focused(window, cx))
    })
}

/// F6 (`step` 1) and Shift+F6 (`step` -1): the next or previous tile, wrapping; from no tile,
/// the first or the last.
fn step_tile(
    root: &mut SplatRoot,
    shown: &Shown,
    step: isize,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let order = order(shown);
    if order.is_empty() {
        return true;
    }
    let count = order.len() as isize;
    let next = match holding(root, &order, window, cx) {
        Some(at) => (at as isize + step).rem_euclid(count),
        None if step > 0 => 0,
        None => count - 1,
    };
    focus_tile(root, shown, next as usize, window, cx)
}

/// Give tile `at` (in reading order) the keyboard; a number past the last tile does nothing.
fn focus_tile(
    root: &mut SplatRoot,
    shown: &Shown,
    at: usize,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    if let Some(id) = order(shown).get(at) {
        let focus = root.pages.screen.tile(id, cx).focus.clone();
        window.focus(&focus, cx);
    }
    true
}

/// Show grid `at`; past the last grid nothing changes (the keys stop at the ends).
fn show_grid(root: &mut SplatRoot, shown: &Shown, at: usize) -> bool {
    if let Some((id, _)) = shown.grids.get(at) {
        root.app.screen_kept.show(shown.campaign, id);
    }
    true
}

/// A plain key for the tile that holds the keyboard.
fn tile_key(
    root: &mut SplatRoot,
    shown: &Shown,
    key: &str,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let order = order(shown);
    let Some(at) = holding(root, &order, window, cx) else {
        return false;
    };
    let Some(tile) = shown.grid.tile(&order[at]) else {
        return false;
    };
    let own = root
        .pages
        .screen
        .tiles
        .get(&tile.id)
        .is_some_and(|state| state.focus.is_focused(window));
    tiles::key(root, tile, key, own, window, cx)
}
