//! The DM screen's keys, from one table ([`KEYS`]): the page dispatches each key by its row,
//! and the band's `Keys` list ([`list`]) shows the same rows, so a key cannot work unseen or be
//! shown and not work. F6 and Shift+F6 move the keyboard to the next and the previous tile in
//! reading order, and wrap; Alt+1 to Alt+9 go to tile N. Ctrl+PageDown and Ctrl+PageUp show the
//! next and the previous grid and stop at the ends; Ctrl+1 to Ctrl+9 show grid N. Up and Down
//! move between a tile's rows (`tile::step_rows`); any other key goes to the tile that holds the
//! keyboard (`tiles::key`), but a character typed while a field has the keyboard is the field's.
//! A row the tile dispatches ([`Chord::Tile`]) is in the table for the list only.
//!
//! The root's key listener calls [`key_down`] wherever the keyboard is (a rail item just
//! pressed, Lookup beside the page). The keys act only on the grid the page shows: each takes
//! the [`ShownGrid`] of the page's one [`View`], so with the empty state or a fault no key acts.
use super::{tile, tiles};
use crate::gui::theme::{Type, XS, colors};
use crate::gui::{SplatRoot, kit};
use crate::screen::{ShownGrid, TileKey, View};
use gpui::{
    AnyElement, Context, IntoElement, KeyDownEvent, Modifiers, ParentElement, Styled, Window, div,
    px,
};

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

/// When a row of the table acts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum When {
    Always,
    Play,
    Arrange,
}

/// The keystroke a row takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Chord {
    /// One named key with exactly these modifiers (Ctrl, Alt, Shift).
    Key(&'static str, bool, bool, bool),
    /// A digit 1 to 9 with exactly these modifiers (Ctrl, Alt).
    Digit(bool, bool),
    /// One of `keys`, with Shift or without (`shift`).
    Any(&'static [&'static str], bool),
    /// The tile dispatches it: the page passes it on.
    Tile,
}

impl Chord {
    fn takes(self, key: &str, m: Modifiers) -> bool {
        let only = |control: bool, alt: bool, shift: bool| {
            m.control == control && m.alt == alt && m.shift == shift && !m.platform && !m.function
        };
        match self {
            Self::Key(named, control, alt, shift) => key == named && only(control, alt, shift),
            Self::Digit(control, alt) => digit(key).is_some() && only(control, alt, false),
            Self::Any(keys, shift) => keys.contains(&key) && only(false, false, shift),
            Self::Tile => false,
        }
    }
}

/// One key of the DM screen: what it does, when, the keystroke, and its words in the list.
pub(crate) struct Key {
    pub act: Act,
    pub when: When,
    pub chord: Chord,
    pub keys: &'static str,
    pub words: &'static str,
}

const fn key(act: Act, when: When, chord: Chord, keys: &'static str, words: &'static str) -> Key {
    Key {
        act,
        when,
        chord,
        keys,
        words,
    }
}

const ARROWS: &[&str] = &["left", "right", "up", "down"];

/// The DM screen's keys, in the order the page tries them and the list shows them.
pub(crate) const KEYS: &[Key] = &[
    key(
        Act::NextTile,
        When::Always,
        Chord::Key("f6", false, false, false),
        "F6",
        "Next tile",
    ),
    key(
        Act::PreviousTile,
        When::Always,
        Chord::Key("f6", false, false, true),
        "Shift+F6",
        "Previous tile",
    ),
    key(
        Act::Tile,
        When::Always,
        Chord::Digit(false, true),
        "Alt+1 to Alt+9",
        "Go to tile N",
    ),
    key(
        Act::NextGrid,
        When::Always,
        Chord::Key("pagedown", true, false, false),
        "Ctrl+PageDown",
        "Next grid",
    ),
    key(
        Act::PreviousGrid,
        When::Always,
        Chord::Key("pageup", true, false, false),
        "Ctrl+PageUp",
        "Previous grid",
    ),
    key(
        Act::Grid,
        When::Always,
        Chord::Digit(true, false),
        "Ctrl+1 to Ctrl+9",
        "Show grid N",
    ),
    key(
        Act::InTile,
        When::Play,
        Chord::Tile,
        "Up, Down",
        "Move between a tile\u{2019}s rows",
    ),
    key(
        Act::InTile,
        When::Play,
        Chord::Tile,
        "Enter",
        "Do the row\u{2019}s action",
    ),
    key(
        Act::InTile,
        When::Play,
        Chord::Tile,
        "Ctrl+Tab",
        "Next tab; with Shift, the previous tab",
    ),
    key(
        Act::InTile,
        When::Play,
        Chord::Tile,
        "Alt+N",
        "Pin an entry as a tab",
    ),
    key(
        Act::InTile,
        When::Play,
        Chord::Tile,
        "1 to 9",
        "Press quick action N",
    ),
    key(
        Act::InTile,
        When::Play,
        Chord::Tile,
        "Delete",
        "Dismiss a Due notice",
    ),
    key(
        Act::Arrange,
        When::Arrange,
        Chord::Any(ARROWS, false),
        "Arrows",
        "Move the tile",
    ),
    key(
        Act::Arrange,
        When::Arrange,
        Chord::Any(ARROWS, true),
        "Shift+arrows",
        "Change the tile\u{2019}s size",
    ),
    key(
        Act::Arrange,
        When::Arrange,
        Chord::Key("delete", false, false, false),
        "Delete",
        "Remove the tile",
    ),
    key(
        Act::Arrange,
        When::Arrange,
        Chord::Key("enter", false, false, false),
        "Enter",
        "Done",
    ),
    key(
        Act::Arrange,
        When::Arrange,
        Chord::Key("escape", false, false, false),
        "Escape",
        "Drop the drag; with none, Done",
    ),
];

/// The digit 1 to 9 a key names.
fn digit(key: &str) -> Option<usize> {
    key.parse::<usize>().ok().filter(|n| (1..=9).contains(n))
}

/// The row of [`KEYS`] that takes `key` in this mode, if any.
fn row_for(key: &str, m: Modifiers, arranging: bool) -> Option<&'static Key> {
    KEYS.iter().find(|row| {
        let now = match row.when {
            When::Always => true,
            When::Play => !arranging,
            When::Arrange => arranging,
        };
        now && row.chord.takes(key, m)
    })
}

/// The band's `Keys`: a quiet button that opens the list of [`KEYS`] in a raised layer.
pub(super) fn button() -> AnyElement {
    kit::Popover::new(
        "screen-keys",
        kit::Button::quiet("screen-keys-button", "Keys")
            .icon(crate::gui::icons::KEYS)
            .density(crate::gui::theme::Density::Read)
            .name("DM screen keys"),
        list(),
    )
    .into_any_element()
}

/// The `Keys` list: every row of [`KEYS`], by when it acts.
fn list() -> AnyElement {
    let c = colors();
    let group = |when: When, heading: &'static str| {
        div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(kit::text(Type::Small, c.muted, heading))
            .children(KEYS.iter().filter(move |row| row.when == when).map(|row| {
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(XS)
                    .child(div().w(px(144.0)).flex_none().child(kit::text(
                        Type::Strong,
                        c.text,
                        row.keys,
                    )))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(kit::text(Type::Body, c.text, row.words)),
                    )
            }))
    };
    kit::target(
        div()
            .flex()
            .flex_col()
            .gap(XS)
            .p(XS)
            .w(px(400.0))
            .child(group(When::Always, "On the DM screen"))
            .child(group(When::Play, "In a tile"))
            .child(group(When::Arrange, "In Arrange")),
        "Keys of the DM screen",
    )
    .into_any_element()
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
    let took = match row_for(key, m, arranging).map(|row| row.act) {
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
