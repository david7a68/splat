//! The DM screen page, one workflow for each feature. This file has their shared helpers.
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
mod arrange;
mod current;
mod drafts;
mod encounters;
mod entries;
mod lookup;
mod placement;
mod play;
pub(crate) mod rests;
pub(super) mod rows;
mod sections;
mod start;
mod tabs;
mod trackers;
mod waits;

use crate::Page;
use crate::fixtures::Seed;
use crate::gui::SplatRoot;
use crate::gui::harness::{Batched, Query, Shell, pointer};
use crate::gui::kit::NoteHandle;
use crate::gui::pages::run::tests_open::{read_fights, resume_saved};
use crate::gui::pages::sessions::tests::{
    change_note_outside, load_note, note_words, session_file,
};
use crate::gui::theme::{MIN_TARGET, Type, TypeFace, XS};
use crate::screen::{Kind, View};
use crate::sessions::page::play::Resume;
use gpui::{Bounds, Modifiers, Pixels, px};
use std::fs;
use std::ops::Range;

/// The actual Resume action, kept as the button was drawn before Undo began.
pub(crate) fn resume_shown(shell: &mut Shell) -> impl FnOnce(&mut Shell) + use<> {
    let press = shell.update(|root, _, cx| {
        let fight = root.app.encounters.paused_run().unwrap().target();
        std::rc::Rc::new(super::resume(fight, cx)) as crate::gui::kit::OnClick
    });
    move |shell| shell.in_window(|window, cx| press(&gpui::ClickEvent::default(), window, cx))
}

/// Half a 1080p screen, where rows wrap, and a whole one. `starter_grid_layout` has all six sizes.
const SIZES: [(f32, f32); 2] = [(960.0, 1080.0), (1920.0, 1080.0)];

/// A file that the parser stops at on line 3.
const BROKEN: &str = "{\n  \"version\": 2,\n  \"grids\": [ { \"id\": 3 ] }\n";

const SCENE: &str = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
  { "id": "book", "col": 0, "row": 0, "cols": 8, "rows": 6, "tabs": [{ "id": "live", "kind": "current-scene" }] } ] } ] }"#;

/// `Table` with the party and the fight, and `Notes` with a kind that this Splat does not know.
const TWO_GRIDS: &str = r#"{ "version": 2, "grids": [
  { "id": "table", "name": "Table", "tiles": [
    { "id": "party", "col": 0, "row": 0, "cols": 5, "rows": 3, "tabs": [{ "id": "view", "kind": "party" }] },
    { "id": "fight", "col": 5, "row": 0, "cols": 3, "rows": 2, "tabs": [{ "id": "view", "kind": "run" }] } ] },
  { "id": "notes", "name": "Notes", "tiles": [
    { "id": "tray", "col": 0, "row": 0, "cols": 4, "rows": 4, "tabs": [{ "id": "view", "kind": "dice_tray", "faces": [6, 20] }] },
    { "id": "party", "col": 4, "row": 0, "cols": 8, "rows": 2, "tabs": [{ "id": "view", "kind": "party" }] } ] } ] }"#;

const NO_LOOKUP: &str = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
  { "id": "party", "col": 0, "row": 0, "cols": 4, "rows": 3, "tabs": [{ "id": "view", "kind": "party" }] },
  { "id": "fight", "col": 4, "row": 0, "cols": 3, "rows": 2, "tabs": [{ "id": "view", "kind": "run" }] } ] } ] }"#;

/// `Table` with the Lookup tile, and `Notes` without it.
const LOOKUP_GRIDS: &str = r#"{ "version": 2, "grids": [
  { "id": "table", "name": "Table", "tiles": [
    { "id": "party", "col": 0, "row": 0, "cols": 4, "rows": 3, "tabs": [{ "id": "view", "kind": "party" }] },
    { "id": "look", "col": 4, "row": 0, "cols": 5, "rows": 8, "tabs": [{ "id": "view", "kind": "lookup" }] } ] },
  { "id": "notes", "name": "Notes", "tiles": [
    { "id": "party", "col": 0, "row": 0, "cols": 6, "rows": 3, "tabs": [{ "id": "view", "kind": "party" }] } ] } ] }"#;

fn at(name: &str, (width, height): (f32, f32)) -> Shell {
    Shell::sized(name, Seed::Campaign, width, height)
}

/// A campaign with plain World notes too.
fn world_at(name: &str, (width, height): (f32, f32)) -> Shell {
    Shell::sized(name, Seed::World, width, height)
}

/// The fixture's saved run open, so a session is in play, then the DM screen.
fn playing(shell: &mut Shell) {
    shell.update_app(|app| resume_saved(app, crate::fixtures::RUN));
    shell.click("DM screen");
}

fn playing_screen(name: &str, window: (f32, f32), file: &str) -> Shell {
    let mut shell = at(name, window);
    playing(&mut shell);
    write_screen(&mut shell, file);
    shell
}

/// The DM screen over a session in play, in a campaign with no fight.
fn plain_session_screen(name: &str, (width, height): (f32, f32)) -> Shell {
    let mut shell = Shell::sized(name, Seed::Plain, width, height);
    shell.click_through(&["Session", "Play session"]);
    shell
}

/// Write `DM screen.json` as a sync or an editor does. The page reads it by its own check.
fn write_screen(shell: &mut Shell, text: &str) {
    shell.outside_change(text.as_bytes());
}

/// A new session in play, then the DM screen.
fn new_session(shell: &mut Shell) {
    shell.update_app(crate::gui::pages::sessions::tests::play_new_session);
    if shell.page() != Page::Screen {
        shell.click("DM screen");
    }
}

/// A later session that a sync brings: tonight's note with another id and number.
fn synced_session(shell: &mut Shell) -> (uuid::Uuid, std::path::PathBuf) {
    let newer = uuid::Uuid::from_u128(0x5e55_0999);
    let line = |line: &str| match line.split(':').next() {
        Some("session_id") => format!("session_id: {newer}\n"),
        Some("session_number") => "session_number: 99\n".to_owned(),
        _ => line.to_owned(),
    };
    let tonight = session_file(shell);
    let words = fs::read_to_string(&tonight).unwrap();
    let words: String = words.split_inclusive('\n').map(line).collect();
    let file = tonight.with_file_name("99 Synced.md");
    fs::write(&file, words).unwrap();
    shell.update_and_notify(|root| root.app.sessions.check_files());
    (newer, file)
}

/// A session in play whose note has a long log.
fn harbour(shell: &mut Shell) {
    planned_harbour(shell, "The harbour", "At the pier");
    shell.click("Play session");
}

fn planned_harbour(shell: &mut Shell, title: &str, scene: &str) {
    crate::gui::pages::sessions::tests::new_session_on_page(shell, title);
    let log = "The ferryman saw the bell tower fall, but the road is clear. ".repeat(20);
    let note = format!("## {scene}\n\nThe tide is turning.\n\n## What happened\n\n{log}\n");
    shell.update_app(|app| app.sessions.gv_note_set(&note));
}

impl Shell {
    fn screen_file(&mut self) -> ScreenFile {
        ScreenFile(self.read_app(|app| app.screen.file().expect("the campaign’s DM screen")))
    }

    #[track_caller]
    fn expect_painted(&mut self, words: &str, why: &str) {
        let shown = painted(self);
        assert!(shown.contains(words), "{why}: missing {words:?} in {shown}");
    }

    #[track_caller]
    fn expect_absent(&mut self, words: &str, why: &str) {
        let shown = painted(self);
        assert!(!shown.contains(words), "{why}: found {words:?} in {shown}");
    }

    #[track_caller]
    fn expect_tile_text(&mut self, id: &str, words: &str, why: &str) {
        let shown = words_in(self, id);
        assert!(
            shown.contains(words),
            "{why}: missing {words:?} in {id}: {shown}"
        );
    }

    #[track_caller]
    fn expect_tile_focus(&mut self, tile: &str, why: &str) {
        assert_eq!(focused_tile(self).as_deref(), Some(tile), "{why}");
    }

    #[track_caller]
    fn expect_row(&mut self, row: usize, why: &str) {
        assert_eq!(row_with_keyboard(self), Some(row), "{why}");
    }

    #[track_caller]
    fn expect_grid(&mut self, name: &str, why: &str) {
        let shown = self.update(|root, _, _| match super::view(root) {
            Some(View::Grid(shown)) => shown.grid.name.clone(),
            _ => panic!("a grid shows"),
        });
        assert_eq!(shown, name, "{why}");
    }

    #[track_caller]
    fn expect_lookup(&mut self, place: crate::lookup::Place, why: &str) {
        assert_eq!(self.read_app(|app| app.lookup.place()), place, "{why}");
    }

    /// The tab in front in tile `tile` of the grid shown.
    #[track_caller]
    fn expect_tab_of(&mut self, tile: &str, name: &str, why: &str) {
        let tile = tile.to_owned();
        let shown = self.update(move |root, _, _| {
            let Some(View::Grid(shown)) = super::view(root) else {
                return None;
            };
            let tab = super::selected(root, &shown.key(&tile), shown.grid.tile(&tile)?)?;
            Some(tab.kind.title().to_string())
        });
        assert_eq!(shown.as_deref(), Some(name), "{why}");
    }

    #[track_caller]
    fn expect_tab(&mut self, name: &str, why: &str) {
        self.expect_tab_of("pins", name, why);
    }
}

/// `DM screen.json`.
struct ScreenFile(std::path::PathBuf);

impl ScreenFile {
    fn read(&self) -> std::io::Result<Vec<u8>> {
        fs::read(&self.0)
    }

    fn read_to_string(&self) -> std::io::Result<String> {
        fs::read_to_string(&self.0)
    }

    #[track_caller]
    fn expect_bytes(&self, expected: &[u8], why: &str) {
        let now = self.read_to_string().unwrap();
        assert_eq!(now, String::from_utf8_lossy(expected), "{why}");
    }

    #[track_caller]
    fn expect_pins(&self, pins: &[&str], why: &str) {
        assert_eq!(pins_in_file(self), pins, "{why}");
    }
}

/// The chosen entry is readable but the layout cannot be replaced.
fn refuse_pin_write(shell: &mut Shell, press: impl FnOnce(&mut Shell)) {
    let file = shell.screen_file();
    let held = file.read().unwrap();
    // Keep the campaign writable when the neighbouring Lookup tile checks its note.
    let kept = fs::metadata(&file.0).unwrap().permissions();
    let mut locked = kept.clone();
    locked.set_readonly(true);
    fs::set_permissions(&file.0, locked).unwrap();
    press(shell);
    fs::set_permissions(&file.0, kept).unwrap();
    file.expect_bytes(&held, "the refused pin changed nothing");
    shell.expect_focus("Search entries to pin");
    shell.expect_contains("Could not save DM screen.json.");
}

/// The pins of the tile `pins`, by name, as the file has them.
fn pins_in_file(file: &ScreenFile) -> Vec<String> {
    let file: serde_json::Value = serde_json::from_slice(&file.read().unwrap()).unwrap();
    let mut tiles = file["grids"][0]["tiles"].as_array().unwrap().iter();
    let tile = tiles
        .find(|tile| tile["id"] == "pins")
        .expect("the entry tile");
    let tabs = tile["tabs"].as_array().unwrap().iter();
    tabs.map(|tab| tab["pin"]["name"].as_str().unwrap().to_owned())
        .collect()
}

/// The words that the page painted.
fn painted(shell: &mut Shell) -> String {
    shell.visible_words().collect::<Vec<_>>().join("\n")
}

fn words_in_box(shell: &mut Shell, tile: Bounds<Pixels>) -> String {
    let texts = shell.texts().into_iter();
    let inside = texts.filter(|(_, at)| tile.contains(&at.center()));
    inside
        .map(|(words, _)| words)
        .collect::<Vec<_>>()
        .join("\n")
}

fn tile(shell: &mut Shell, title: &str) -> Bounds<Pixels> {
    shell.expect_bounds(&format!("tile {title}"), "the tile")
}

/// The box of tile `id` of the grid shown (the fixtures' grids are `table`, `notes`, `t`).
fn tile_box(shell: &mut Shell, id: &str) -> Bounds<Pixels> {
    let grids = ["table", "notes", "t"].into_iter();
    let mut boxes = grids.map(|grid| shell.bounds(&format!("id:screen-tile-{grid}-{id}-box")));
    boxes
        .find_map(|bounds| bounds)
        .unwrap_or_else(|| panic!("the tile {id}"))
}

fn words_in(shell: &mut Shell, id: &str) -> String {
    let tile = tile_box(shell, id);
    words_in_box(shell, tile)
}

/// A whole button can still have a shortened name. Check the ink as well as the targets.
#[track_caller]
fn section_strip(shell: &mut Shell, id: &str, other: &str, state: &str) -> Bounds<Pixels> {
    let drawn = shell.drawn_words();
    let control = |shell: &mut Shell, name: &str| {
        let at = shell.expect_unclipped(in_table(id, name));
        assert!(
            at.size.width >= MIN_TARGET && at.size.height >= MIN_TARGET,
            "{name} {at:?}"
        );
        at
    };
    let [first, next] = ["What happened", other].map(|name| {
        let tab = control(shell, &format!("tab {name}"));
        let words = drawn
            .iter()
            .filter(|(_, at)| tab.contains(&at.center()))
            .collect::<Vec<_>>();
        assert!(
            words.iter().any(|(text, _)| text == name),
            "{name} in {tab:?}: {words:?}"
        );
        tab
    });
    let mark = shell.expect_unclipped(in_table(id, state).role(gpui::Role::Status));
    if shell.size().width == px(960.) {
        assert_eq!(
            mark.size.width,
            crate::gui::kit::status::ICON_WIDTH,
            "{state}"
        );
    } else if shell.size().width >= px(1920.) {
        assert!(
            drawn
                .iter()
                .any(|(word, at)| word == state && mark.contains(&at.center())),
            "{state}"
        );
    }
    let [open, menu, add] =
        ["Open note", "Tab actions for What happened", "Add tab"].map(|name| control(shell, name));
    let line = [first, next, mark, open, menu, add];
    assert!(
        line.windows(2)
            .all(|pair| pair[0].right() <= pair[1].left()),
        "{line:?}"
    );
    mark
}

/// The session in play and the one that waits, also when their files are gone.
fn play_places(shell: &mut Shell) -> [Option<Resume>; 2] {
    shell.read_app(|app| {
        let places = [app.sessions.live_place(), app.sessions.resume_offer()];
        places.map(|place| place.cloned())
    })
}

fn footer_words(shell: &mut Shell) -> String {
    let footer = if shell.has_target("DM screen results") {
        "DM screen results"
    } else {
        "Window results"
    };
    let bounds = shell.expect_bounds(footer, "the page's results");
    words_in_box(shell, bounds)
}

fn in_table<'a>(id: &str, name: &'a str) -> Query<'a> {
    Query::under(format!("screen-tile-table-{id}-box"), name)
}

fn click_in(shell: &mut Shell, id: &str, name: &str) {
    shell.click(in_table(id, name));
}

/// The result with the control `name` stands in the page's one result area.
#[track_caller]
fn result_at_footer(shell: &mut Shell, name: &str) {
    let footer = shell.expect_bounds("Window results", "one place for completed actions");
    let at = shell.expect_bounds(Query::under("window-results", name), "the result");
    assert!(footer.contains(&at.center()));
}

/// The one Undo laid out now whose name starts with `start`.
#[track_caller]
fn undo_named(shell: &mut Shell, start: &str) -> String {
    shell.settle();
    let found = crate::gui::kit::probe::unique_name(|name| name.starts_with(start));
    found.unwrap_or_else(|| panic!("one {start}: {:?}", crate::gui::kit::probe::names()))
}

fn remove_tab(shell: &mut Shell, name: &str) {
    shell.click_through(&[&format!("Tab actions for {name}"), "Remove tab"]);
}

/// The middle of the link of `words` in tile `id`, not of its paragraph.
fn link_named(shell: &mut Shell, id: &str, words: &str) -> gpui::Point<Pixels> {
    shell.settle();
    let link = in_table(id, words).role(gpui::Role::Link);
    shell.expect_bounds(link, "the link in the tile").center()
}

/// The link in the fixture's note `Setting`, to Verori.
fn link_at(shell: &mut Shell) -> gpui::Point<Pixels> {
    link_named(shell, "pins", "The home country")
}

/// The first result of the search in the tile `pins`.
fn first_found(shell: &mut Shell) -> Option<String> {
    shell.settle();
    let mut names = crate::gui::kit::probe::names().into_iter();
    names.find(|name| name.starts_with("id:screen-found-pins-"))
}

fn side_panel(shell: &mut Shell) -> bool {
    shell.read_root_window(|root, window, cx| root.side_width(window, cx).is_some())
}

fn arranging(shell: &mut Shell) -> bool {
    shell.update(|root, _, _| root.pages.screen.arranging && super::shown(root).is_some())
}

fn focused_tile(shell: &mut Shell) -> Option<String> {
    shell.read_root_window(|root, window, cx| {
        let mut tiles = root.pages.screen.loaded.as_ref()?.tiles.iter();
        let tile = tiles.find(|(_, state)| state.focus.contains_focused(window, cx));
        tile.map(|(key, _)| key.tile.clone())
    })
}

/// Tab from the tile of the key `tile` to its control `name`.
fn tab_to(shell: &mut Shell, tile: &str, name: &str) {
    tab_within(shell, 8, tile, name);
}

/// As `tab_to`, for a control that is up to `stops` stops from the tile.
fn tab_within(shell: &mut Shell, stops: usize, tile: &str, name: &str) {
    shell.press(tile);
    for _ in 0..stops {
        shell.press("tab");
        let focused = crate::gui::kit::probe::focused().map(|(at, _)| at);
        if focused.is_some() && focused == shell.bounds(name) {
            return;
        }
    }
    panic!("Tab does not reach {name:?}");
}

/// Whether tile `id` itself has the keyboard, not a row or a control in it.
fn tile_has_keyboard(shell: &mut Shell, id: &str) -> bool {
    shell.read_root_window(|root, window, _| {
        let mut tiles = root.pages.screen.loaded.as_ref().unwrap().tiles.iter();
        tiles.any(|(key, state)| key.tile == id && state.focus.is_focused(window))
    })
}

fn row_with_keyboard(shell: &mut Shell) -> Option<usize> {
    shell.read_root_window(|root, window, cx| {
        let mut tabs = root.pages.screen.loaded.as_ref()?.tabs.values();
        tabs.find_map(|state| state.row_focus.held(window, cx))
    })
}

fn row_ids(shell: &mut Shell, grid: &str, tile: &str) -> Vec<String> {
    shell.read(|root| {
        let mut tabs = root.pages.screen.loaded.as_ref().unwrap().tabs.iter();
        let tab = tabs.find(|(key, _)| key.tile.grid == grid && key.tile.tile == tile);
        let tab = tab.expect("the tile has state").1;
        tab.row_focus.laid.ids.clone()
    })
}

/// The harness name of row `at` of a tile's tab `view`: by its item, not its place.
pub(crate) fn row_press(shell: &mut Shell, grid: &str, tile: &str, at: usize) -> String {
    let id = &row_ids(shell, grid, tile)[at];
    format!("id:screen-row-press-{grid}-{}:{tile}-view-{id}", tile.len())
}

/// The state of the tab in front of tile `id`.
fn tab_state<R>(shell: &mut Shell, id: &str, read: impl FnOnce(&super::TabState) -> R) -> R {
    let id = id.to_owned();
    shell.update(move |root, _, _| {
        let Some(View::Grid(shown)) = super::view(root) else {
            panic!("a grid is shown");
        };
        let tab = super::current_tab(root, &shown.key(&id)).expect("the selected tab");
        read(root.pages.screen.tab_if(&tab).expect("it has shown"))
    })
}

fn place_of(shell: &mut Shell, tile: &str) -> Option<crate::screen::Place> {
    shell.read_app(|app| {
        let mut grids = app.screen.screen().ok()?.grids.iter();
        Some(grids.find_map(|grid| grid.tile(tile))?.place)
    })
}

/// The words in the open rename form.
fn renamed_to(shell: &mut Shell) -> Option<String> {
    shell.read(|root| match &root.pages.screen.form.as_ref()?.draft {
        super::settings::Value::Name(words) => Some(words.clone()),
        _ => None,
    })
}

/// Tile `id`'s editor of its note's one draft, if it has one now.
fn editor(shell: &mut Shell, id: &str) -> Option<NoteHandle> {
    let id = id.to_owned();
    shell.update(move |root, _, _| {
        let Some(View::Grid(shown)) = super::view(root) else {
            panic!("a grid is shown");
        };
        let key = shown.key(&id);
        let tab = super::selected(root, &key, shown.grid.tile(&id)?)?.clone();
        let Kind::Section(section) = &tab.kind else {
            panic!("a section");
        };
        super::tiles::editor_of(root, &key.with(&tab.id), section)
    })
}

/// The keys `keys`, pressed inside a batch, before the next frame.
fn keystroke(keys: &'static str) -> Batched {
    Batched::Then(Box::new(move |window, cx| {
        let os = cx.platform_info().os;
        let keystroke = gpui::Keystroke::parse_with_os(keys, os).expect("a key");
        window.dispatch_keystroke(keystroke, cx);
    }))
}

/// The pointer moved to `at` with the left button held, as one platform event.
fn moved(at: gpui::Point<Pixels>) -> Batched {
    Batched::Input(pointer::moved(
        at,
        Some(gpui::MouseButton::Left),
        Modifiers::default(),
    ))
}

/// The left button down (`down`) or up at `at`, as one platform event.
fn button(down: bool, at: gpui::Point<Pixels>) -> Batched {
    let (button, modifiers) = (gpui::MouseButton::Left, Modifiers::default());
    Batched::Input(if down {
        pointer::down(at, button, modifiers, 1)
    } else {
        pointer::up(at, button, modifiers, 1)
    })
}

fn hold_alt(shell: &mut Shell, alt: bool) {
    shell.pointer_batch(vec![gpui::PlatformInput::ModifiersChanged(
        gpui::ModifiersChangedEvent {
            modifiers: gpui::Modifiers {
                alt,
                ..Default::default()
            },
            ..Default::default()
        },
    )]);
}
