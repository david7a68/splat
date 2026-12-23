//! The DM screen's keys, in Play and in Arrange.
use super::{TabKey, tile, tiles};
use crate::gui::kit::{Chord, KeyRow, key_table::Section};
use crate::gui::pages::sessions::planner::Step;
use crate::gui::{SplatRoot, kit};
use crate::screen::{ShownGrid, Tile, TileKey};
use gpui::{Context, KeyDownEvent, Window};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    Tile,
    WriteNotes,
    Section(Step),
    NextGrid,
    PreviousGrid,
    Pan,
    Grid,
    Arrange,
    Rename,
    InTile,
}

pub(crate) const KEYS: &[KeyRow<Act>] = &[
    KeyRow::new(
        Act::WriteNotes,
        &[Chord::CtrlShift("j")],
        "Write at the end of What happened",
    ),
    KeyRow::new(
        Act::Section(Step::Previous),
        &[Chord::CtrlShift("pageup")],
        "Previous section of play",
    ),
    KeyRow::new(
        Act::Section(Step::Next),
        &[Chord::CtrlShift("pagedown")],
        "Next section of play",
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
];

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
        "Use a row, edit a section, or open the fight or the note in play",
    ),
    KeyRow::new(
        Act::InTile,
        &[Chord::Shift("f10"), Chord::Plain("menu")],
        "Open the tile or row menu",
    ),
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

pub(crate) const ARRANGE_KEYS: &[KeyRow<Act>] = &[
    KeyRow::new(
        Act::Pan,
        &[Chord::Alt("pageup"), Chord::Alt("pagedown")],
        "Pan a narrow grid left or right, also with Alt+Shift+wheel",
    ),
    KeyRow::new(
        Act::Pan,
        &[Chord::Shift("pageup"), Chord::Shift("pagedown")],
        "Pan left or right outside text fields",
    ),
    KeyRow::new(Act::Rename, &[Chord::Plain("f2")], "Rename the grid"),
    KeyRow::new(Act::Arrange, &[Chord::Arrows], "Move the tile"),
    KeyRow::new(
        Act::Arrange,
        &[Chord::ShiftArrows],
        "Change the tile\u{2019}s size, or move its edge",
    ),
    KeyRow::new(
        Act::Arrange,
        &[Chord::Plain("delete")],
        "Remove the tile, or the tab with the keyboard",
    ),
    KeyRow::new(Act::Arrange, &[Chord::Plain("enter")], "Done"),
    KeyRow::new(
        Act::Arrange,
        &[Chord::Plain("escape")],
        "Drop the drag; with none, Done",
    ),
];

pub(crate) fn sections() -> Vec<Section> {
    vec![
        Section::new("On the DM screen", KEYS),
        Section::in_mode("In a tile", "play", TILE_KEYS),
        Section::in_mode("In Arrange", "arrange", ARRANGE_KEYS),
    ]
}

pub(crate) fn key_down(
    root: &mut SplatRoot,
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let busy = root.pages.screen.form.is_some() || root.modal_open(window, cx);
    if root.app.page != crate::Page::Screen || busy {
        return;
    }
    let arranging = root.pages.screen.arranging;
    let Some(shown) = super::shown(root) else {
        return;
    };
    let (key, m) = (event.keystroke.key.as_str(), event.keystroke.modifiers);
    let typing = kit::field::typing(window);
    let find = |table| kit::key_table::find(table, key, m, m.control && !m.platform);
    let act = find(KEYS).or_else(|| find(ARRANGE_KEYS).filter(|_| arranging));
    let number = key.parse::<usize>().map_or(0, |n| n.saturating_sub(1));
    let took = match act.filter(|_| !m.function) {
        Some(Act::WriteNotes) => {
            !arranging && tiles::section::write_notes(root, &shown, window, cx)
        }
        Some(Act::Section(step)) => {
            if !arranging {
                tiles::current::step(root, &shown, step, window, cx);
            }
            !arranging
        }
        Some(Act::Tile) => {
            if let Some((key, _)) = shown.tiles().get(number) {
                let focus = root.pages.screen.tile(key, cx).focus.clone();
                if focus.is_focused(window) {
                    root.pages.screen.grid(&key.grid).reveal = Some(key.tile.clone());
                }
                window.focus(&focus, cx);
            }
            true
        }
        Some(Act::NextGrid) => show_grid(root, &shown, Some(shown.at + 1)),
        Some(Act::PreviousGrid) => show_grid(root, &shown, shown.at.checked_sub(1)),
        Some(Act::Grid) => show_grid(root, &shown, Some(number)),
        Some(Act::Pan) if m.shift && typing => false,
        Some(Act::Pan) => {
            root.pages.screen.grid(&shown.grid.id).pan(key, window);
            true
        }
        Some(Act::Rename) if typing => false,
        Some(Act::Rename) => {
            let name = super::settings::Field::Name(shown.grid.id.clone());
            super::settings::open(root, name, false, window, cx);
            true
        }
        Some(Act::Arrange) => arrange_key(root, &shown, key, m.shift, window, cx),
        Some(Act::InTile) | None => {
            let types = key.chars().count() == 1 && !m.control && !m.alt && typing;
            let words = event.keystroke.unparse(gpui::OperatingSystem::Linux);
            !(arranging || m.platform || m.function || types)
                && tile_key(root, &shown, &words, window, cx)
        }
    };
    if took {
        cx.stop_propagation();
        cx.notify();
    }
}

pub(crate) fn save_key(root: &mut SplatRoot, window: &Window, cx: &mut Context<SplatRoot>) -> bool {
    root.app.page == crate::Page::Screen
        && super::shown(root).is_some_and(|shown| tiles::save_key(root, &shown.tiles(), window, cx))
}

fn holding<'a>(
    root: &SplatRoot,
    shown: &'a ShownGrid,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<(TileKey, &'a Tile, bool)> {
    shown.tiles().into_iter().find_map(|(key, tile)| {
        let focus = &root.pages.screen.tile_if(&key)?.focus;
        let own = focus.is_focused(window);
        let within = focus.contains_focused(window, cx);
        within.then_some((key, tile, own))
    })
}

fn show_grid(root: &mut SplatRoot, shown: &ShownGrid, at: Option<usize>) -> bool {
    if let Some((id, _)) = at.and_then(|at| shown.grids.get(at)) {
        super::show_grid(root, shown.campaign, id);
    }
    true
}

fn arrange_key(
    root: &mut SplatRoot,
    shown: &ShownGrid,
    key: &str,
    shift: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let held = holding(root, shown, window, cx);
    let own = matches!(held, Some((_, _, true)));
    let focused = window.focused(cx);
    let on_page = focused.is_none_or(|focused| focused == root.focus);
    if (key == "enter" && !own && !on_page) || (key == "escape" && kit::field::typing(window)) {
        return false;
    }
    let held = held.as_ref().map(|(key, tile, _)| (key, *tile));
    super::arrange::key(root, held, key, shift, window, cx)
}

fn tile_key(
    root: &mut SplatRoot,
    shown: &ShownGrid,
    key: &str,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let Some((held, tile, own)) = holding(root, shown, window, cx) else {
        return false;
    };
    if super::tabs::key(root, &held, key, window, cx) {
        return true;
    }
    let Some(tab) = super::selected(root, &held, tile) else {
        return false;
    };
    if own && matches!(key, "shift-f10" | "menu") {
        kit::menu::open_popup(super::tabs::actions_id(&held), window, cx);
        return true;
    }
    let tab_key: TabKey = held.with(&tab.id);
    let row = match key {
        "up" => Some(kit::ListCommand::Up),
        "down" => Some(kit::ListCommand::Down),
        _ => None,
    };
    row.is_some_and(|row| tile::step_rows(root, &tab_key, row, window, cx))
        || tiles::key(root, &tab_key, &tab.kind, key, own, window, cx)
}
