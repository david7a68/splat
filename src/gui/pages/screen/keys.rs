//! The DM screen's keys, from its tables ([`KEYS`], [`TILE_KEYS`], [`ARRANGE_KEYS`]): the page
//! dispatches each key by its row, and the app's Keys panel (`gui::keys`) shows the same rows
//! ([`sections`]), so a key cannot work unseen or be shown and not work. F6 and Shift+F6
//! are the app's (`kit::pane_step`): each tile is a pane, in reading order, and the page's band
//! after them. Alt+1 to Alt+9 go to tile N. Ctrl+PageDown and Ctrl+PageUp show the
//! next and the previous grid and stop at the ends; Ctrl+1 to Ctrl+9 show grid N. Up and Down
//! move between a tile's rows (`tile::step_rows`); any other key goes to the tile that holds the
//! keyboard (`tiles::key`), but a character typed while a field has the keyboard is the field's.
//! The tile dispatches [`TILE_KEYS`] itself; the table names their real chords, so the clash
//! check sees them.
//!
//! The root's key listener calls [`key_down`] wherever the keyboard is (a rail item just
//! pressed, Lookup beside the page). The keys act only on the grid the page shows: each takes
//! the [`ShownGrid`] of the page's one [`View`], so with the empty state or a fault no key acts.
use super::{tile, tiles};
use crate::gui::kit::{Chord, KeyRow, key_table::Section};
use crate::gui::{SplatRoot, kit};
use crate::screen::{ShownGrid, Tile, TileKey, View};
use gpui::{Context, KeyDownEvent, Window};

/// What a key of the DM screen does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    /// Tile N, by the key's digit.
    Tile,
    WriteNotes,
    NextGrid,
    PreviousGrid,
    Pan,
    /// Grid N, by the key's digit.
    Grid,
    /// An Arrange key: `arrange::key` moves, resizes or removes the tile, or ends Arrange.
    Arrange,
    Rename,
    /// A key the tile that holds the keyboard dispatches (`tiles::key`, `tile::step_rows`).
    InTile,
}

/// The DM screen's keys in Play and in Arrange, in the order the page tries them.
pub(crate) const KEYS: &[KeyRow<Act>] = &[
    KeyRow::new(
        Act::WriteNotes,
        &[Chord::CtrlShift("j")],
        "Write at the end of What happened",
    ),
    KeyRow::new(Act::Tile, &[Chord::AltDigit], "Go to tile N"),
    KeyRow::new(Act::NextGrid, &[Chord::Ctrl("pagedown")], "Next grid"),
    KeyRow::new(Act::PreviousGrid, &[Chord::Ctrl("pageup")], "Previous grid"),
    KeyRow::new(Act::Grid, &[Chord::CtrlDigit], "Show grid N"),
    KeyRow::new(
        Act::Pan,
        &[Chord::Alt("up"), Chord::Alt("down")],
        "Pan the grid up or down, also with Alt+wheel",
    ),
    KeyRow::new(
        Act::Pan,
        &[Chord::Alt("pageup"), Chord::Alt("pagedown")],
        "Pan the grid left or right, also with Alt+Shift+wheel",
    ),
    KeyRow::new(
        Act::Pan,
        &[Chord::Shift("pageup"), Chord::Shift("pagedown")],
        "Pan left or right outside text fields",
    ),
];

/// The keys of the tile that holds the keyboard, in Play: the tile takes them itself, and the
/// page passes on every key that no row of [`KEYS`] took.
pub(crate) const TILE_KEYS: &[KeyRow<Act>] = &[
    KeyRow::new(
        Act::InTile,
        &[Chord::Plain("up"), Chord::Plain("down")],
        "Move between rows or scroll the tile",
    ),
    KeyRow::new(
        Act::InTile,
        &[Chord::Plain("pageup"), Chord::Plain("pagedown")],
        "Scroll the tile by a page",
    ),
    KeyRow::new(
        Act::InTile,
        &[Chord::Plain("home"), Chord::Plain("end")],
        "Start or end of the tile",
    ),
    KeyRow::new(
        Act::InTile,
        &[Chord::Plain("enter")],
        "Use a row, edit a section or open the fight",
    ),
    KeyRow::new(Act::InTile, &[Chord::Shift("f10")], "Open the row menu"),
    KeyRow::new(
        Act::InTile,
        &[Chord::Ctrl("tab"), Chord::CtrlShift("tab")],
        "Next tab; with Shift, the previous tab",
    ),
    KeyRow::new(
        Act::InTile,
        &[Chord::Alt("n")],
        "Pin an entry as a tab, also with Ctrl+click on a pinned link",
    ),
    KeyRow::new(Act::InTile, &[Chord::OneToNine], "Press quick action N"),
    KeyRow::new(
        Act::InTile,
        &[Chord::Plain("delete")],
        "Dismiss a Due notice",
    ),
];

/// The keys of Arrange, for the tile that holds the keyboard (`arrange::key`).
pub(crate) const ARRANGE_KEYS: &[KeyRow<Act>] = &[
    KeyRow::new(Act::Rename, &[Chord::Plain("f2")], "Rename the grid"),
    KeyRow::new(Act::Arrange, &[Chord::Arrows], "Move the tile"),
    KeyRow::new(
        Act::Arrange,
        &[Chord::ShiftArrows],
        "Change the tile\u{2019}s size",
    ),
    KeyRow::new(Act::Arrange, &[Chord::Plain("delete")], "Remove the tile"),
    KeyRow::new(Act::Arrange, &[Chord::Plain("enter")], "Done"),
    KeyRow::new(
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
    if root.app.page != crate::Page::Screen || root.modal_open(window, cx) {
        return;
    }
    // The mode as the page is at this key (`PageMode::at`), not as the last frame left it.
    let view = super::view(root);
    let ground = super::ground_of(view.as_ref());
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
        Some(Act::WriteNotes) => {
            !arranging && tiles::section::write_notes(root, &shown, window, cx)
        }
        Some(Act::Tile) => focus_tile(root, &shown.tiles(), number.unwrap_or(1) - 1, window, cx),
        Some(Act::NextGrid) => show_grid(root, &shown, shown.at + 1),
        Some(Act::PreviousGrid) => match shown.at.checked_sub(1) {
            Some(at) => show_grid(root, &shown, at),
            None => true,
        },
        Some(Act::Grid) => show_grid(root, &shown, number.unwrap_or(1) - 1),
        Some(Act::Pan) => {
            if m.shift && kit::field::typing(window) {
                return;
            }
            root.pages.screen.grid(&shown.grid.id).pan(key, window);
            true
        }
        Some(Act::Rename) => {
            if kit::field::typing(window) {
                return;
            }
            super::arrange::open_rename(root, shown.grid_key(), false, window, cx);
            true
        }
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
    tiles: &[(TileKey, &Tile)],
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<usize> {
    tiles.iter().position(|(key, _)| {
        root.pages
            .screen
            .tile_if(key)
            .is_some_and(|state| state.focus.contains_focused(window, cx))
    })
}

/// Give tile `at` (in reading order) the keyboard; a number past the last tile does nothing.
fn focus_tile(
    root: &mut SplatRoot,
    tiles: &[(TileKey, &Tile)],
    at: usize,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    if let Some((key, _)) = tiles.get(at) {
        let focus = root.pages.screen.tile(key, cx).focus.clone();
        if focus.is_focused(window) {
            // Alt+number can bring the same tile back after a manual scroll.
            root.pages.screen.grid(key.grid()).reveal = Some(key.tile().clone());
        } else {
            window.focus(&focus, cx);
        }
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

/// A key in Arrange mode, with the tile that holds the keyboard (`arrange::key`). Only
/// the layout controls take focus. Enter is `Done` only while the keyboard is on a tile itself or on no control: a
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
    let held = holding(root, &tiles, window, cx).map(|at| (&tiles[at].0, tiles[at].1));
    let own = held.is_some_and(|(key, _)| {
        root.pages
            .screen
            .tile_if(key)
            .is_some_and(|state| state.focus.is_focused(window))
    });
    let on_no_control = window
        .focused(cx)
        .is_none_or(|focused| focused == root.focus);
    // Let the Stepper discard its unfinished value before Escape can end Arrange.
    if (key == "enter" && !own && !on_no_control) || (key == "escape" && kit::field::typing(window))
    {
        return false;
    }
    super::arrange::key(root, held, key, shift, window, cx)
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
    let Some(at) = holding(root, &tiles, window, cx) else {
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
        "up" if tile::step_rows(root, &tab_key, kit::ListCommand::Up, window, cx) => return true,
        "down" if tile::step_rows(root, &tab_key, kit::ListCommand::Down, window, cx) => {
            return true;
        }
        _ => {}
    }
    let own = root
        .pages
        .screen
        .tile_if(held)
        .is_some_and(|state| state.focus.is_focused(window));
    tiles::key(root, &tab_key, tab.kind(), key, own, window, cx)
}
