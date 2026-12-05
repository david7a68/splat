//! The DM screen's keys, from its tables ([`KEYS`], [`TILE_KEYS`], [`ARRANGE_KEYS`]): the page
//! dispatches each key by its row, and the app's Keys panel (`gui::keys`) shows the same rows
//! ([`sections`]), so a key cannot work unseen or be shown and not work. F6 and Shift+F6 move the keyboard to the next and the previous tile in
//! reading order, and wrap; Alt+1 to Alt+9 go to tile N. Ctrl+PageDown and Ctrl+PageUp show the
//! next and the previous grid and stop at the ends; Ctrl+1 to Ctrl+9 show grid N. Up and Down
//! move between a tile's rows (`tile::step_rows`); any other key goes to the tile that holds the
//! keyboard (`tiles::key`), but a character typed while a field has the keyboard is the field's.
//! A row the tile dispatches ([`Chord::Part`]) is in the table for the list only.
//!
//! The root's key listener calls [`key_down`] wherever the keyboard is (a rail item just
//! pressed, Lookup beside the page). The keys act only on the grid the page shows: each takes
//! the [`ShownGrid`] of the page's one [`View`], so with the empty state or a fault no key acts.
use super::{tile, tiles};
use crate::gui::kit::{Chord, KeyRow, key_table::Section};
use crate::gui::{SplatRoot, kit};
use crate::screen::{ShownGrid, TileKey, View};
use gpui::{Context, KeyDownEvent, Window};

/// What a key of the DM screen does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    NextTile,
    PreviousTile,
    /// Tile N, by the key's digit.
    Tile,
    NextGrid,
    PreviousGrid,
    /// Grid N, by the key's digit.
    Grid,
    /// An Arrange key: `arrange::key` moves, resizes or removes the tile, or ends Arrange.
    Arrange,
    /// A key the tile that holds the keyboard dispatches (`tiles::key`, `tile::step_rows`).
    InTile,
}

const fn row(action: Act, chords: &'static [Chord], words: &'static str) -> KeyRow<Act> {
    KeyRow {
        action,
        chords,
        words,
    }
}

/// The DM screen's keys in Play and in Arrange, in the order the page tries them.
pub(crate) const KEYS: &[KeyRow<Act>] = &[
    row(Act::NextTile, &[Chord::Plain("f6")], "Next tile"),
    row(Act::PreviousTile, &[Chord::Shift("f6")], "Previous tile"),
    row(Act::Tile, &[Chord::AltDigit], "Go to tile N"),
    row(Act::NextGrid, &[Chord::Ctrl("pagedown")], "Next grid"),
    row(Act::PreviousGrid, &[Chord::Ctrl("pageup")], "Previous grid"),
    row(Act::Grid, &[Chord::CtrlDigit], "Show grid N"),
];

/// The keys of the tile that holds the keyboard, in Play: the tile takes them itself, and the
/// page passes on every key that no row of [`KEYS`] took.
pub(crate) const TILE_KEYS: &[KeyRow<Act>] = &[
    row(
        Act::InTile,
        &[Chord::Part("Up, Down")],
        "Move between a tile\u{2019}s rows",
    ),
    row(
        Act::InTile,
        &[Chord::Part("Enter")],
        "Do the row\u{2019}s action",
    ),
    row(
        Act::InTile,
        &[Chord::Part("Ctrl+Tab")],
        "Next tab; with Shift, the previous tab",
    ),
    row(
        Act::InTile,
        &[Chord::Part("Alt+N")],
        "Pin an entry as a tab",
    ),
    row(
        Act::InTile,
        &[Chord::Part("1 to 9")],
        "Press quick action N",
    ),
    row(
        Act::InTile,
        &[Chord::Part("Delete")],
        "Dismiss a Due notice",
    ),
];

/// The keys of Arrange, for the tile that holds the keyboard (`arrange::key`).
pub(crate) const ARRANGE_KEYS: &[KeyRow<Act>] = &[
    row(Act::Arrange, &[Chord::Arrows], "Move the tile"),
    row(
        Act::Arrange,
        &[Chord::ShiftArrows],
        "Change the tile\u{2019}s size",
    ),
    row(Act::Arrange, &[Chord::Plain("delete")], "Remove the tile"),
    row(Act::Arrange, &[Chord::Plain("enter")], "Done"),
    row(
        Act::Arrange,
        &[Chord::Plain("escape")],
        "Drop the drag; with none, Done",
    ),
];

/// The DM screen's keys as the Keys panel shows them: the page's, a tile's in Play, Arrange's.
pub(crate) fn sections() -> Vec<Section> {
    vec![
        Section::new("On the DM screen", KEYS),
        Section::in_mode("In a tile", "play", TILE_KEYS),
        Section::in_mode("In Arrange", "arrange", ARRANGE_KEYS),
    ]
}

/// The digit 1 to 9 a key names.
fn digit(key: &str) -> Option<usize> {
    key.parse::<usize>().ok().filter(|n| (1..=9).contains(n))
}

/// The action of the row of the DM screen's tables that takes this key in this mode, if any.
fn act_for(key: &str, m: gpui::Modifiers, arranging: bool) -> Option<Act> {
    let ctrl = m.control && !m.platform && !m.function;
    if m.function {
        return None;
    }
    kit::key_table::find(KEYS, key, m, ctrl).or_else(|| {
        arranging
            .then(|| kit::key_table::find(ARRANGE_KEYS, key, m, ctrl))
            .flatten()
    })
}

/// The page's keys, while it is shown.
pub(crate) fn key_down(
    root: &mut SplatRoot,
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if root.app.page != crate::Page::Screen || root.modal_open(cx) {
        return;
    }
    // The mode as the page is at this key (`PageMode::at`), not as the last frame left it.
    let view = super::view(root);
    let ground = super::ground_of(root, view.as_ref(), window, cx);
    let mode = root.pages.screen.mode.at(&ground, &root.app.screen);
    if mode.form().is_some() {
        return;
    }
    let arranging = mode.arranging();
    let Some(View::Grid(shown)) = view else {
        return;
    };
    let keystroke = &event.keystroke;
    let m = keystroke.modifiers;
    let key = keystroke.key.as_str();
    let number = digit(key);
    // A character typed in a field is the field's (`kit::field::typing`), wherever it is.
    let field_types = || typed(key) && !m.control && !m.alt && kit::field::typing(window);
    let took = match act_for(key, m, arranging) {
        Some(Act::NextTile) => step_tile(root, &shown, 1, window, cx),
        Some(Act::PreviousTile) => step_tile(root, &shown, -1, window, cx),
        Some(Act::Tile) => focus_tile(root, &shown, number.unwrap_or(1) - 1, window, cx),
        Some(Act::NextGrid) => show_grid(root, &shown, shown.at + 1),
        Some(Act::PreviousGrid) => match shown.at.checked_sub(1) {
            Some(at) => show_grid(root, &shown, at),
            None => true,
        },
        Some(Act::Grid) => show_grid(root, &shown, number.unwrap_or(1) - 1),
        Some(Act::Arrange) => arrange_key(root, &shown, key, m.shift, window, cx),
        // In Play, any other key goes to the tile, as GPUI writes it: a plain `down`, or the
        // entry tile's `ctrl-tab` and `alt-n`. In Arrange a tile's content takes no key.
        Some(Act::InTile) | None if !arranging && !m.platform && !m.function && !field_types() => {
            let words = keystroke.unparse(gpui::OperatingSystem::Linux);
            tile_key(root, &shown, &words, window, cx)
        }
        Some(Act::InTile) | None => false,
    };
    if took {
        cx.stop_propagation();
        cx.notify();
    }
}

/// Whether `key` types a character (`1`, `a`), not a named key (`up`, `enter`, `delete`).
fn typed(key: &str) -> bool {
    key.chars().count() == 1
}

/// Ctrl+S while the DM screen is shown and a tile's note has the keyboard: that note saves
/// (`tiles::save_key`). False when no tile's note has it.
pub(crate) fn save_key(root: &mut SplatRoot, window: &Window, cx: &mut Context<SplatRoot>) -> bool {
    if root.app.page != crate::Page::Screen {
        return false;
    }
    let Some(View::Grid(shown)) = super::view(root) else {
        return false;
    };
    tiles::save_key(root, &shown.tiles(), window, cx)
}

/// The tile of the shown grid that holds the keyboard, by its place in reading order.
fn holding(
    root: &SplatRoot,
    order: &[TileKey],
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<usize> {
    order.iter().position(|key| {
        root.pages
            .screen
            .tile_if(key)
            .is_some_and(|state| state.focus.contains_focused(window, cx))
    })
}

fn order(shown: &ShownGrid) -> Vec<TileKey> {
    shown.tiles().into_iter().map(|(key, _)| key).collect()
}

/// F6 (`step` 1) and Shift+F6 (`step` -1): the next or previous tile, wrapping; from no tile,
/// the first or the last.
fn step_tile(
    root: &mut SplatRoot,
    shown: &ShownGrid,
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
    shown: &ShownGrid,
    at: usize,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    if let Some(key) = order(shown).get(at) {
        let focus = root.pages.screen.tile(key, cx).focus.clone();
        window.focus(&focus, cx);
    }
    true
}

/// Show grid `at`; past the last grid nothing changes (the keys stop at the ends). A drag on
/// the grid shown before drops at once (`super::show_grid`).
fn show_grid(root: &mut SplatRoot, shown: &ShownGrid, at: usize) -> bool {
    if let Some((id, _)) = shown.grids.get(at) {
        super::show_grid(root, shown.campaign, id);
    }
    true
}

/// A key in Arrange mode, with the tile that holds the keyboard (`arrange::key`). A tile's
/// content is not built in Arrange, so the only controls in a tile are its `Settings` and
/// `Remove`. Enter is `Done` only while the keyboard is on a tile itself or on no control: a
/// control's Enter is its own (a tile's `Remove`, the band's row height).
fn arrange_key(
    root: &mut SplatRoot,
    shown: &ShownGrid,
    key: &str,
    shift: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let tiles = shown.tiles();
    let order: Vec<TileKey> = tiles.iter().map(|(key, _)| key.clone()).collect();
    let held = holding(root, &order, window, cx);
    let own = held.is_some_and(|at| {
        root.pages
            .screen
            .tile_if(&order[at])
            .is_some_and(|state| state.focus.is_focused(window))
    });
    let on_no_control = window
        .focused(cx)
        .is_none_or(|focused| focused == root.focus);
    if key == "enter" && !own && !on_no_control {
        return false;
    }
    let tile = held.map(|at| (&tiles[at].0, tiles[at].1));
    super::arrange::key(root, tile, key, shift, window, cx)
}

/// A plain key for the tile that holds the keyboard: Up and Down in its rows, else its kind's.
fn tile_key(
    root: &mut SplatRoot,
    shown: &ShownGrid,
    key: &str,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let tiles = shown.tiles();
    let order: Vec<TileKey> = tiles.iter().map(|(key, _)| key.clone()).collect();
    let Some(at) = holding(root, &order, window, cx) else {
        return false;
    };
    let (held, tile) = &tiles[at];
    if super::tabs::key(root, held, tile, key, window, cx) {
        return true;
    }
    let Some(selected) = super::selected(root, held, tile) else {
        return false;
    };
    let tab = selected.tab();
    let tab_key = held.tab_key(tab);
    match key {
        "up" => return tile::step_rows(root, &tab_key, -1, window, cx),
        "down" => return tile::step_rows(root, &tab_key, 1, window, cx),
        _ => {}
    }
    let own = root
        .pages
        .screen
        .tile_if(held)
        .is_some_and(|state| state.focus.is_focused(window));
    tiles::key(root, &tab_key, tab.kind(), key, own, window, cx)
}
