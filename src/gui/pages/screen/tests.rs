//! The DM screen in Play: both tiles while a fight is open, the empty state, two grids with the
//! band's dots and preview, the keys of the tile contract, a narrow grid, an unreadable file,
//! a change from outside, a kind that needs a newer Splat and the lenient load; the Lookup tile
//! as the window's one Lookup (`screen__*` captures at 960×1080 and 1920×1080).
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use crate::Page;
use crate::fixtures::Seed;
use crate::gui::harness::pointer;
use crate::gui::harness::{Batched, Query, Shell};
use crate::gui::pages::sessions::tests::{change_note_outside, load_note_from_disk, session_file};
use crate::gui::theme::TypeFace;
use crate::gui::theme::{MIN_TARGET, Type, XS};
use gpui::{Bounds, Modifiers, Pixels, px, size};
use std::fs;

/// The sizes for a workflow: half a 1080p screen, where rows wrap and controls fold, and a whole
/// one. The `*_layout` tests compare the look at all six sizes.
const SIZES: [(f32, f32); 2] = [(960.0, 1080.0), (1920.0, 1080.0)];
/// A workflow adds this size when one of its steps acts differently in a tall window.
const TALL_WINDOW: (f32, f32) = (1920.0, 2160.0);

fn at(name: &str, (width, height): (f32, f32)) -> Shell {
    Shell::sized(name, Seed::Campaign, width, height)
}

/// A shell whose campaign also has plain world notes (`Seed::World`), for the entry tile.
fn world_at(name: &str, (width, height): (f32, f32)) -> Shell {
    Shell::sized(name, Seed::World, width, height)
}

fn sized(name: &str, window: (f32, f32)) -> String {
    format!("{name}__{}", dims(window))
}

/// A capture's size words: `960x1080`.
fn dims((width, height): (f32, f32)) -> String {
    format!("{}x{}", width as u32, height as u32)
}

/// The fixture's saved run open, so a session is being played, then the DM screen.
fn playing(shell: &mut Shell) {
    shell.update_app(|app| {
        let campaign = app.campaigns.active_campaign().expect("a campaign");
        let modules = app.campaigns.modules().to_vec();
        app.encounters.refresh_now(&campaign, &modules);
        let path = app
            .encounters
            .saved_runs()
            .iter()
            .find(|run| run.encounter == crate::fixtures::RUN)
            .expect("the fixture's saved run")
            .path
            .clone();
        app.encounters.open_saved_run(&path, &campaign);
    });
    shell.click("DM screen");
    assert_eq!(shell.page(), Page::Screen);
}

/// Open the campaign's saved run and load the given DM screen file.
fn playing_screen(name: &str, window: (f32, f32), file: &str) -> Shell {
    let mut shell = at(name, window);
    playing(&mut shell);
    write_screen(&mut shell, file);
    shell
}

/// Open the DM screen over the fixture's session in play.
fn plain_session_screen(name: &str, (width, height): (f32, f32)) -> Shell {
    let mut shell = Shell::sized(name, Seed::Plain, width, height);
    shell.click_through(&["Session", "Play session"]);
    shell
}

/// Write `DM screen.json` in the campaign's root, as a sync or an editor would: the page takes
/// it through its follower (`Shell::outside_change`).
fn write_screen(shell: &mut Shell, text: &str) {
    shell.outside_change(text.as_bytes());
}

/// The words the page painted, joined.
fn painted(shell: &mut Shell) -> String {
    shell.visible_words().collect::<Vec<_>>().join("\n")
}

/// The tile that holds the keyboard, by its id.
fn focused_tile(shell: &mut Shell) -> Option<String> {
    shell.read_root_window(|root, window, cx| {
        root.pages
            .screen
            .loaded
            .as_ref()?
            .tiles
            .iter()
            .find(|(_, state)| state.focus.contains_focused(window, cx))
            .map(|(key, _)| key.tile().0.clone())
    })
}

/// The identities of tile `tile`'s rows on grid `grid`, in their order.
fn row_ids(shell: &mut Shell, grid: &str, tile: &str) -> Vec<String> {
    shell.read(|root| {
        root.pages
            .screen
            .loaded
            .as_ref()
            .and_then(|loaded| {
                loaded
                    .tabs
                    .iter()
                    .find(|(key, _)| key.grid().0 == grid && key.tile().0 == tile)
            })
            .map(|(_, state)| state.row_focus.words())
            .unwrap_or_else(|| panic!("the tile {tile} has state"))
    })
}

/// The harness name of row `at` of tile `tile` on grid `grid`: named by its item, not its place.
fn row_press(shell: &mut Shell, grid: &str, tile: &str, at: usize) -> String {
    let ids = row_ids(shell, grid, tile);
    let id = ids.get(at).unwrap_or_else(|| panic!("row {at} of {tile}"));
    format!("id:screen-row-press-{grid}-{}:{tile}-view-{id}", tile.len())
}

/// The party tile's row that has the keyboard, in the grid shown.
fn row_with_keyboard(shell: &mut Shell) -> Option<usize> {
    shell.read_root_window(|root, window, cx| {
        root.pages
            .screen
            .loaded
            .as_ref()?
            .tabs
            .values()
            .find_map(|state| state.row_focus.held(window, cx))
    })
}

/// The name of the grid shown.
fn grid_shown(shell: &mut Shell) -> String {
    shell.update(|root, _, _| match super::view(root) {
        Some(crate::screen::View::Grid(shown)) => shown.grid.name,
        _ => panic!("a grid shows"),
    })
}

fn tile(shell: &mut Shell, title: &str) -> Bounds<Pixels> {
    shell
        .bounds(&format!("tile {title}"))
        .unwrap_or_else(|| panic!("the tile {title}"))
}

fn apart(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
    a.right() <= b.left() || b.right() <= a.left() || a.bottom() <= b.top() || b.bottom() <= a.top()
}

/// Two grids: `Table` with the party and the fight, and `Notes` with an entry tile this Splat
/// has not built, beside the party.
const TWO_GRIDS: &str = r#"{
  "version": 1,
  "grids": [
    { "id": "table", "name": "Table", "tiles": [
      { "id": "party", "col": 0, "row": 0, "cols": 5, "rows": 3, "kind": "party" },
      { "id": "fight", "col": 5, "row": 0, "cols": 3, "rows": 2, "kind": "run" }
    ] },
    { "id": "notes", "name": "Notes", "tiles": [
      { "id": "tray", "col": 0, "row": 0, "cols": 4, "rows": 4, "kind": "dice_tray",
        "faces": [6, 20] },
      { "id": "party", "col": 4, "row": 0, "cols": 8, "rows": 1, "kind": "party" }
    ] }
  ]
}"#;

/// Party and fight, with no Lookup tile: Lookup is the side panel beside this grid.
const NO_LOOKUP: &str = r#"{ "version": 1, "grids": [ { "id": "table", "name": "Table", "tiles": [
  { "id": "party", "col": 0, "row": 0, "cols": 4, "rows": 3, "kind": "party" },
  { "id": "fight", "col": 4, "row": 0, "cols": 3, "rows": 2, "kind": "run" } ] } ] }"#;

/// Two grids: `Table` with the party and the Lookup tile, and `Notes` with the party only.
const LOOKUP_GRIDS: &str = r#"{ "version": 1, "grids": [
  { "id": "table", "name": "Table", "tiles": [
    { "id": "party", "col": 0, "row": 0, "cols": 4, "rows": 3, "kind": "party" },
    { "id": "look", "col": 4, "row": 0, "cols": 5, "rows": 8, "kind": "lookup" } ] },
  { "id": "notes", "name": "Notes", "tiles": [
    { "id": "party", "col": 0, "row": 0, "cols": 6, "rows": 3, "kind": "party" } ] } ] }"#;

/// Where Lookup is drawn.
fn lookup_place(shell: &mut Shell) -> crate::lookup::Place {
    shell.read_app(|app| app.lookup.place())
}

/// Whether the side panel is beside the page.
fn side_panel(shell: &mut Shell) -> bool {
    shell.read_root_window(|root, window, cx| root.side_width(window, cx).is_some())
}

/// While a fight is open a DM screen with the party and the Fight tile (the built-in one has no
/// Fight tile) shows them side by side and whole, at each size; `Back to fight` shows the Run
/// page and a player opens the sheet.
#[test]
fn play_shows_the_party_and_the_fight() {
    for window in SIZES {
        let name = sized("screen-play", window);
        let mut shell = playing_screen(&name, window, NO_LOOKUP);
        let (party, fight) = (tile(&mut shell, "Party"), tile(&mut shell, "Fight"));
        assert!(apart(party, fight), "{party:?} {fight:?}");
        assert!(
            party.left() < fight.left(),
            "the party first in reading order"
        );
        let words = painted(&mut shell);
        assert!(words.contains("Round "), "the fight's round: {words}");
        assert!(words.contains("Next: "), "who is next: {words}");
        assert!(
            words.contains("Party ") && !words.contains(crate::NO_FIGHT_OPEN),
            "the sides' lines: {words}"
        );
        // The rows are a table: a stat starts at one x in every row.
        let ac = |shell: &mut Shell, row: usize| {
            shell
                .bounds(&format!("party row {row} stat 0"))
                .unwrap_or_else(|| panic!("row {row}'s AC"))
                .left()
        };
        let first = ac(&mut shell, 0);
        for row in 1..4 {
            assert_eq!(
                ac(&mut shell, row),
                first,
                "AC starts at one x in row {row}"
            );
        }
        shell.capture(&format!("screen-play__01-tiles__{}", dims(window)));
        let condition = shell.target_starting("conditions ");
        let marker = shell.expect_unclipped(&condition);
        assert!(party.contains(&marker.center()));
        if window == SIZES[0] {
            let at = shell.read_app(|app| {
                let run = app.encounters.run().unwrap().party_now();
                app.party
                    .glances(&run)
                    .iter()
                    .position(|g| !g.conditions.is_empty())
                    .unwrap()
            });
            shell.press("alt-1");
            for _ in 0..=at {
                shell.press("down");
            }
            shell.expect_unclipped("Party conditions");
            assert!(painted(&mut shell).contains(condition.trim_start_matches("conditions ")));
            shell.capture(&format!("screen-play__01a-conditions__{}", dims(window)));
            shell.update_and_notify(|root| {
                let reader = &mut root.app.party.reader;
                for row in [0, at] {
                    reader
                        .errors
                        .insert(reader.members[row].id.clone(), "No reply.".into());
                }
            });
            assert!(
                painted(&mut shell).contains("Read failed · Sheet last read 3 h ago"),
                "the focused player shows the failed read with a condition"
            );
            shell.press("alt-1 down");
            assert!(
                painted(&mut shell).contains("Read failed · Sheet last read 3 h ago"),
                "the focused player shows the failed read without a condition"
            );
            shell.press("shift-f10");
            shell.expect_no_target(
                "Party conditions",
                "the row menu replaces the keyboard preview",
            );
            shell.press("escape alt-2");
        }
        shell.update_app(|app| {
            let run = app.encounters.run_mut().unwrap();
            run.run_command(crate::encounter_run::Command::Condition(
                run.current().unwrap(),
                "Bless 10 rounds".into(),
            ));
        });
        let reminders = shell.read_run(|run| run.turn_reminders().expect("a timed effect").2);
        let labels = crate::gui::kit::probe::find_all(&reminders);
        assert_eq!(
            labels.len(),
            2,
            "one reminder each on the strip and Fight tile"
        );
        assert!(labels.iter().any(|bounds| fight.contains(&bounds.center())));
        shell.expect_unclipped("id:run-strip-next-turn");
        shell.capture(&format!(
            "screen-play__01b-turn-reminders__{}",
            dims(window)
        ));
        shell.update_app(|app| app.encounters.run_mut().unwrap().undo());
        if window == SIZES[1] {
            // A player's conditions show on the row, in the run's words, where the row has room.
            let conditions = shell.read_app(|app| {
                let run = app.encounters.run().unwrap().party_now();
                app.party
                    .glances(&run)
                    .iter()
                    .filter(|glance| !glance.conditions.is_empty())
                    .map(|glance| {
                        glance
                            .conditions
                            .iter()
                            .map(|c| c.words())
                            .collect::<Vec<_>>()
                            .join(" · ")
                    })
                    .collect::<Vec<_>>()
            });
            assert!(
                !conditions.is_empty(),
                "a player in the fight has a condition"
            );
            let painted_now = painted(&mut shell);
            for words in conditions {
                assert!(
                    painted_now.contains(&words),
                    "the party tile paints {words}: {painted_now}"
                );
            }
            // A frame with no change works out neither the session being played nor the party
            // tile's items (each is kept for its inputs).
            shell.display_frame(std::time::Duration::from_millis(16));
            crate::sessions::page::PLAYED_WORK.set(0);
            super::tiles::PARTY_WORK.set(0);
            shell.display_frame(std::time::Duration::from_millis(16));
            shell.display_frame(std::time::Duration::from_millis(16));
            assert_eq!(
                crate::sessions::page::PLAYED_WORK.get(),
                0,
                "an unchanged frame does not work out the session being played"
            );
            assert_eq!(
                super::tiles::PARTY_WORK.get(),
                0,
                "an unchanged frame does not work out the party tile's items"
            );
            let side = shell
                .unique_text(|words, at| {
                    words.starts_with("Party ") && fight.contains(&at.center())
                })
                .expect("the side count in the Fight tile")
                .1;
            shell.click_at(side.center());
            assert_eq!(shell.page(), Page::Run, "the summary opens the fight");
            shell.click("DM screen");
            let open_fight = "id:screen-table-fight-open-fight";
            let open = shell.expect_unclipped(open_fight);
            assert!(fight.contains(&open.center()));
            shell.click(open_fight);
            assert_eq!(shell.page(), Page::Run, "Back to fight shows the Run page");
            shell.click("DM screen");
            // `Arrange`, then a press on `Back to fight` as the last frame painted it, before
            // the next frame: a tile's control acts only while the page plays at the event
            // (`tile::on`), so the page stays.
            let arrange = shell.expect_bounds("Arrange", "the band's Arrange");
            let open = shell.expect_bounds(open_fight, "the fight's Open");
            shell.pointer_batch(vec![
                button(true, arrange.center()),
                button(false, arrange.center()),
                button(true, open.center()),
                button(false, open.center()),
            ]);
            assert!(arranging(&mut shell), "Arrange began at the first press");
            assert_eq!(
                shell.page(),
                Page::Screen,
                "a tile's control painted in Play does nothing once Arrange began"
            );
            shell.click("Done");
            let first = shell.read_app(|app| app.party.reader.members[0].name.clone());
            let row = shell
                .text_bounds(|words| first.starts_with(words) && !words.is_empty())
                .map(|bounds| bounds.center())
                .expect("the first player's name");
            shell.click_at(row);
            assert_eq!(
                shell.page(),
                Page::Party,
                "a press on a player opens the sheet"
            );
        }
    }
}

/// Both reminder buttons open the same list without leaving the table.
#[test]
fn fight_reminders_layout() {
    let views = crate::gui::harness::layout(
        "fight-reminders",
        Seed::Campaign,
        |shell| {
            playing(shell);
            write_screen(shell, NO_LOOKUP);
            shell.update_app(|app| {
                use crate::encounter_run::Command;
                let run = app.encounters.run_mut().unwrap();
                let turn = run.current().unwrap();
                for words in [
                    "Bless 10 rounds",
                    "Wis save DC 15 (Hold Person) on its turn",
                ] {
                    run.run_command(Command::Condition(turn, words.into()));
                }
                let other = run.next_up().unwrap();
                run.run_command(Command::Condition(
                    other,
                    "Frightened 10 rounds, end of Cinder Wolf 2’s turn".into(),
                ));
            });
        },
        |shell| {
            let next = shell.has_text(|s| s == "Next: Iselle Marrowind");
            if shell.size().height == px(640.) {
                for id in ["id:run-strip-reminders", "id:screen-table-fight-reminders"] {
                    let target = shell.expect_unclipped(id);
                    for _ in 0..60 {
                        shell.press("tab");
                        if crate::gui::kit::probe::focused()
                            .is_some_and(|(bounds, _)| bounds == target)
                        {
                            break;
                        }
                    }
                    shell.press("enter");
                    assert!(
                        shell.read_window(crate::gui::kit::menu::any_open)
                            && shell.has_text(|s| s.contains("Iselle Marrowind: Frightened")),
                        "Enter on {id} shows the other owner"
                    );
                    assert!(
                        crate::gui::kit::probe::layout::menu_bounds()
                            .is_some_and(
                                |bounds| bounds.size.width >= crate::gui::theme::PANEL_MIN_WIDTH
                            ),
                        "the reminder list has room for both owners at {id}"
                    );
                    shell.capture(&format!("fight-reminders__{}__960x640", &id[3..]));
                    shell.press("escape");
                    assert!(
                        !shell.read_window(crate::gui::kit::menu::any_open),
                        "Escape closes {id}"
                    );
                }
                shell.click("id:screen-table-fight-reminders");
                assert_eq!(
                    shell.page(),
                    Page::Screen,
                    "a reminder click stays on the grid"
                );
            }
            next
        },
    );
    assert!(
        views.desktop,
        "the strip keeps the next participant beside reminders"
    );
}

/// With no session being played the page is its empty state: it says when a session plays, and
/// offers `Arrange` (which needs no session) and `New session`, which goes to Sessions.
#[test]
fn no_session_played_is_the_empty_state() {
    use crate::gui::theme::{HAIRLINE_WIDTH, L};
    for window in
        SIZES
            .into_iter()
            .chain([TALL_WINDOW, (960., 640.), (1200., 800.), (3840., 2160.)])
    {
        let name = sized("screen-empty", window);
        let mut shell = at(&name, window);
        shell.click("DM screen");
        let words = painted(&mut shell);
        assert!(
            words.contains("No session is being played"),
            "the empty state: {words}"
        );
        shell.expect_no_target("tile Party", "no tile shows");
        shell.expect_unclipped("View grid");
        assert!(words.contains("no session for its events"), "{words}");
        shell.capture(&format!("screen-empty__01-not-played__{}", dims(window)));
        // Even the minimum page fits Resume and New session together. The
        // second probe starts one hairline inside the secondary button.
        let resume = shell.expect_unclipped("id:screen-resume");
        let new = shell.expect_unclipped("id:screen-new-session");
        shell.expect_unclipped("Arrange the DM screen");
        assert_eq!(
            new.left() - resume.right(),
            L + HAIRLINE_WIDTH,
            "first steps keep their gap inside the empty pane"
        );
        if window != TALL_WINDOW && !SIZES.contains(&window) {
            continue;
        }
        if window == SIZES[0] {
            // With no grid drawn, the grid's keys do nothing: no grid is kept as shown, and no
            // tile takes the keyboard.
            write_screen(&mut shell, TWO_GRIDS);
            shell.press("ctrl-2 ctrl-pagedown");
            assert!(
                shell.read_app(|app| app.screen_kept == crate::screen::Kept::default()),
                "Ctrl+2 keeps no grid while the empty state shows"
            );
            shell.press("f6");
            assert_eq!(
                focused_tile(&mut shell),
                None,
                "F6 gives no tile the keyboard while the empty state shows"
            );
            assert!(
                painted(&mut shell).contains("start round 1"),
                "the empty state says when a session plays"
            );
            // A narrow room can still arrange the grid while Lookup is open.
            shell.update_app(|app| app.toggle_lookup());
            shell.capture(&format!("screen-empty__04-compact__{}", dims(window)));
            shell.click("Arrange the DM screen");
            assert!(shell.read(|root| root.pages.screen.mode.last().arranging()));
            shell.click("Done");
            if shell.lookup_open() {
                shell.update_app(|app| app.toggle_lookup());
            }
            // A file that does not parse is said here too, by file and line, and Arrange waits
            // for it with its reason in words.
            write_screen(
                &mut shell,
                "{\n  \"version\": 1,\n  \"grids\": [ { \"id\": 3 ] }\n",
            );
            let words = painted(&mut shell);
            assert!(
                words.contains("Splat cannot read line 3 of DM screen.json.")
                    && words.contains("Fix DM screen.json to arrange tiles."),
                "the empty state names the file's fault: {words}"
            );
            assert!(shell.has_target("Open the folder"));
            shell.capture(&format!("screen-empty__03-unreadable__{}", dims(window)));
            shell.click("Arrange the DM screen");
            assert!(
                !shell.read(|root| root.pages.screen.mode.last().holds_grid()),
                "Arrange waits for the file"
            );
            write_screen(&mut shell, TWO_GRIDS);
            // Arrange needs no session. Done goes back.
            shell.click("Arrange the DM screen");
            assert!(
                shell.read(|root| root.pages.screen.mode.last().arranging()),
                "Arrange starts with no session played"
            );
            let party = shell.expect_bounds("tile Party", "the grid shows");
            assert!(painted(&mut shell).contains("Drag a tile or use the arrows."));
            shell.press("alt-1 up");
            assert_eq!(
                tile(&mut shell, "Party"),
                party,
                "a refusal keeps the grid still"
            );
            shell.capture(&format!(
                "screen-empty__02-arrange-not-played__{}",
                dims(window)
            ));
            shell.click("Done");
            assert!(
                painted(&mut shell).contains("No session is being played"),
                "Done shows the empty state again"
            );
            shell.click("New session");
            assert_eq!(shell.page(), Page::Sessions);
            // The form the DM began is theirs: `New session` again, after a page change,
            // goes to it as it is.
            shell.type_in("Session title", "Harbor raid");
            shell.replace_in("Date", "2099-12-24");
            shell.click_through(&["DM screen", "New session"]);
            assert_eq!(shell.page(), Page::Sessions);
            let form = shell
                .update_app(|app| app.sessions.gv_form())
                .expect("the form stays open");
            assert_eq!(
                (form.title.as_str(), form.date.as_str()),
                ("Harbor raid", "2099-12-24"),
                "New session keeps the form's words"
            );
        } else {
            shell.click("New session");
            shell.type_in("Session title", "Harbor raid");
        }
        shell.replace_in("Date", "2025-12-24");
        shell.click("Create session");
        shell.update_app(|app| app.sessions.flush());
        let path = session_file(&mut shell);
        let before = fs::read(&path).unwrap();
        let id = shell.selected_session().unwrap();
        shell.click("DM screen");
        shell.capture(&format!("screen-empty__05-prepared__{}", dims(window)));
        shell.click("Play Session 1: Harbor raid");
        shell.settle();
        assert_eq!(shell.page(), Page::Screen);
        assert_eq!(
            shell.update_app(|app| app.sessions.gv_explicit_play()),
            Some(id)
        );
        shell.click("End play");
        assert_eq!(shell.page(), Page::Sessions);
        // Open the note without asking Write to add a line under What happened.
        shell.update_app(|app| app.sessions.gv_hide_panel());
        shell.settle();
        if window.0 == 1920. {
            shell.press("ctrl-\\");
            shell.expect_bounds(
                "Session 1: Harbor raid · 2025-12-24 · Takes new events",
                "no longer in play",
            );
        }
        if window == TALL_WINDOW {
            // The DM plays the session from a recording.
            shell.update_and_notify(|root| {
                root.app.processing.simulate_keys();
                root.app.processing.simulate_input("table.mic");
            });
            shell.click_through(&["Record", "id:record-play-this-one"]);
            shell.expect_bounds("Start recording", "play preserves recording consent");
            assert!(!shell.read_app(|app| app.sessions.recording()));
            shell.click("Not now");
        } else {
            shell.click("Play this one");
        }
        shell.settle();
        shell.expect_no_target("Play this one", "deliberate play clears the warning");
        if window.0 == 1920. {
            shell.expect_bounds(
                "Session 1: Harbor raid · 2025-12-24 · Playing",
                "now playing",
            );
        }
        assert_eq!(
            shell.update_app(|app| app.sessions.gv_explicit_play()),
            Some(id)
        );
        shell.update_app(|app| app.sessions.flush());
        assert_eq!(
            fs::read(&path).unwrap(),
            before,
            "neither play command edits the file"
        );
    }
}

/// A sync tool can move a saved fight after either Resume button was drawn.
#[test]
fn resume_from_the_screen_reports_a_missing_file_and_can_retry() {
    for live in [false, true] {
        let mut shell = at(if live { "resume-bar" } else { "resume-empty" }, SIZES[0]);
        if live {
            crate::gui::pages::sessions::tests::new_session_on_page(&mut shell, "The ferry");
            shell.update_app(|app| app.sessions.gv_note_set("## Watch\n\nKeep the lantern.\n"));
            shell.click("Play session");
            shell.expect_bounds(
                "tile Current section",
                "the starter grid includes the reader",
            );
        } else {
            shell.click("DM screen");
        }
        let path = shell.read_app(|app| app.encounters.paused_run().unwrap().path.clone());
        let bytes = fs::read(&path).unwrap();
        shell.expect_unclipped("Resume fight");
        shell.expect_unclipped(&format!("Resume fight · {}", crate::fixtures::RUN));
        fs::remove_file(&path).unwrap();
        shell.click("Resume fight");
        shell.settle();
        assert_eq!(shell.page(), Page::Encounters, "the refusal is visible");
        assert!(
            painted(&mut shell).contains("Splat cannot find"),
            "the missing file is explained"
        );
        assert!(!shell.read_app(|app| app.encounters.has_run()));
        fs::write(&path, bytes).unwrap();
        shell.update_app(|app| {
            let active = app.campaigns.active_campaign().unwrap();
            app.encounters.refresh_now(&active, app.campaigns.modules());
        });
        shell.click("DM screen");
        if live {
            assert!(
                painted(&mut shell).contains("Keep the lantern."),
                "the draft survives"
            );
        }
        shell.click("Resume fight");
        shell.settle();
        assert_eq!(shell.page(), Page::Run);
        assert_eq!(
            shell.read_run(|run| run.path().map(ToOwned::to_owned)),
            Some(path)
        );
    }
    let mut shell = Shell::sized("resume-pick", Seed::LargeRosters, 960., 1080.);
    crate::gui::pages::sessions::tests::new_session_on_page(&mut shell, "The ferry");
    shell.click("Play session");
    shell.press("ctrl-j");
    shell.expect_unclipped("Paused fights (3)");
    shell.click("Paused fights (3)");
    assert_eq!(shell.page(), Page::Encounters);
    assert!(!shell.read_app(|app| app.encounters.has_run()));
}

#[test]
fn current_scene_tab_keeps_its_scroll_and_leaves_a_pin_alone() {
    use crate::lookup::Place;
    const LAYOUT: &str = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
        { "id": "book", "col": 0, "row": 0, "cols": 7, "rows": 7, "tabs": [
            { "id": "search", "kind": "lookup" }] },
        { "id": "pin", "col": 7, "row": 0, "cols": 5, "rows": 4, "tabs": [
            { "id": "fixed", "kind": "section", "heading": "Clues" }] }
    ] } ] }"#;
    for window in SIZES {
        let mut shell = world_at(&sized("screen-scene", window), window);
        crate::gui::pages::sessions::tests::new_session_on_page(&mut shell, "The voyage");
        shell.update_app(|app| app.sessions.gv_note_set("Wait for the tide."));
        shell.click("DM screen");
        write_screen(&mut shell, LAYOUT);
        shell.click_through(&["Session", "Play session"]);
        let file = shell.read_app(|app| app.screen.file().unwrap());
        assert_eq!(
            file.read().unwrap(),
            LAYOUT.as_bytes(),
            "Play preserves a saved grid"
        );
        shell.expect_no_target("id:play-current", "the draft has no headings");
        click_in(&mut shell, "book", "Add tab");
        shell.expect_unclipped("Current section");
        shell.click("Current section");
        assert!(words_in(&mut shell, "book").contains("Add a section to the session note"));
        let saved = file.read().unwrap();
        shell.click("Prep");
        let lines = "The river winds past the town.\n\n".repeat(48);
        let note = format!(
            "## Pier\n\nVisit [[Verori]].\n\n{lines}## Bridge\n\nCross at dusk.\n\n{lines}## Clues\n\nA brass key.\n"
        );
        shell.update_and_notify(|root| root.app.sessions.gv_note_set(&note));
        shell.click("Return to play");
        shell.expect_index();
        shell.expect_unclipped("Pier");
        assert!(words_in(&mut shell, "pin").contains("A brass key."));
        assert_eq!(lookup_place(&mut shell), Place::Closed);
        let link = link_named(&mut shell, "book", "Verori");
        shell.click_at(link);
        assert_eq!(shell.lookup_entry_name().as_deref(), Some("Verori"));
        shell.expect_bounds("Tab actions for Lookup", "a link opens the sibling tab");
        shell.click("id:lookup-tile-back");
        shell.expect_bounds(
            "Tab actions for Current section",
            "Back returns to the reader",
        );
        assert_eq!(
            lookup_place(&mut shell),
            Place::Closed,
            "Back leaves the reader at full width"
        );
        if window.0 > 960. {
            shell.press("ctrl-j");
            assert!(shell.notes_open());
            let link = link_named(&mut shell, "book", "Verori");
            shell.click_at(link);
            assert!(shell.notes_open(), "a link to a sibling leaves Notes open");
            shell.click("id:lookup-tile-back");
            shell.press("ctrl-j");
        }
        shell.press("alt-1 pagedown");
        let reader = tab_state(&mut shell, "book", |tab| tab.body.clone());
        let page = reader.offset().y;
        let end = -reader.max_offset().y;
        assert!(page < px(0.), "PageDown scrolls the focused reader");
        assert_eq!(
            page,
            Type::Body.line_px() - reader.bounds().size.height,
            "PageDown keeps one line of context"
        );
        // The last page down is a part of a page.
        for keys in ["end", "pagedown", "up pagedown"] {
            shell.press(keys);
            assert_eq!(
                reader.offset().y,
                end,
                "{keys} stops at the last line of the current section"
            );
        }
        shell.press("home down");
        let line = tab_state(&mut shell, "book", |tab| tab.body.offset().y);
        assert!(page < line && line < px(0.), "Down scrolls one line");
        shell.press("up");
        assert_eq!(
            tab_state(&mut shell, "book", |tab| tab.body.offset().y),
            px(0.)
        );
        let book = tile_box(&mut shell, "book");
        shell.scroll(
            book.center(),
            gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-300.))),
            Modifiers::default(),
        );
        let offset = tab_state(&mut shell, "book", |tab| tab.body.offset().y);
        assert!(offset < px(0.), "the reader scrolls inside the tile");
        shell.click_through(&["Prep", "Return to play"]);
        assert_eq!(
            tab_state(&mut shell, "book", |tab| tab.body.offset().y),
            offset
        );
        shell.press("alt-1 ctrl-tab");
        shell.expect_bounds("Tab actions for Lookup", "Ctrl+Tab leaves the reader");
        shell.click("id:play-current");
        shell.press("down enter");
        shell.expect_unclipped("Bridge");
        shell.press("alt-1 ctrl-tab");
        assert_eq!(
            tab_state(&mut shell, "book", |tab| tab.body.offset().y),
            px(0.)
        );
        assert!(words_in(&mut shell, "book").contains("Cross at dusk."));
        assert!(words_in(&mut shell, "pin").contains("A brass key."));
        assert_eq!(file.read().unwrap(), saved, "the live choice is not a pin");
        shell.capture(&format!("screen-scene__01-tab__{}", dims(window)));
        remove_tab(&mut shell, "Current section");
        shell.expect_no_target("tab Current section", "the reader was removed");
        shell.expect_unclipped("Bridge");
        assert!(!painted(&mut shell).contains("Cross at dusk."));
        shell.click("Undo remove tab “Current section”");
        assert!(words_in(&mut shell, "book").contains("Cross at dusk."));
        shell.click_through(&["End play", "DM screen"]);
        assert!(painted(&mut shell).contains("No session is being played"));
        shell.expect_no_target("tile Current section", "End play hides the grid");
        assert!(!painted(&mut shell).contains("Cross at dusk."));
    }
}

#[test]
fn current_scene_keeps_rolls_with_their_session() {
    use crate::gui::kit::{markdown, probe};
    use crate::gui::pages::sessions::tests::{new_session, new_session_on_page};
    const NOTE: &str = "## Travel\n\n<!-- splat:rolls key=trip dice=1d20 -->\n\n\
        | d20 | Trip |\n|---|---|\n| 1-10 | Rough. |\n| 11-20 | Clean. |\n\n[[#What happened|Log]]\n\n## What happened\n\nWe sailed.\n";
    const LAYOUT: &str = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
        { "id": "book", "col": 0, "row": 0, "cols": 8, "rows": 6, "tabs": [
            { "id": "live", "kind": "current-scene" }] }
    ] } ] }"#;
    for window in SIZES {
        let mut shell = at(&sized("scene-rolls", window), window);
        new_session_on_page(&mut shell, "Upstream");
        let first = shell.selected_session().unwrap();
        shell.update_app(|app| app.sessions.gv_note_set(NOTE));
        shell.click("Play session");
        write_screen(&mut shell, LAYOUT);
        shell.click("Your roll for Trip");
        shell.type_text("17");
        shell.press("enter");
        let result =
            || probe::unique_name(|name| name.starts_with(&format!("{}: ", markdown::ROLL_RESULT)));
        let rolled = result().expect("the first session shows its roll");
        assert!(rolled.contains("17"), "{rolled}");
        shell.capture(&format!("scene-rolls__01-rolled__{}", dims(window)));
        let path = crate::world::indexed_path(&shell.campaign().path, &session_file(&mut shell));
        let note_id = crate::world::note_id(&path);
        shell.click("Prep");
        new_session(&mut shell, "Tomorrow");
        shell.click("Return to play");
        shell.reload_index(Some(note_id));
        let log = link_named(&mut shell, "book", "Log");
        shell.click_at(log);
        assert_eq!(
            shell.read_app(|app| app.lookup.current_id()),
            Some(note_id),
            "a local link belongs to the played note"
        );
        shell.click("Close Lookup");
        shell.update_and_notify(|root| root.app.sessions.select(Some(first)));
        // Enter cleared the field. Leave a different roll unfinished for the next visit.
        shell.click("Your roll for Trip");
        shell.type_text("12");
        shell.click("End play");
        new_session(&mut shell, "Downstream");
        shell.update_app(|app| app.sessions.gv_note_set(NOTE));
        shell.click("Play session");
        shell.expect_unclipped("Your roll for Trip");
        assert_eq!(result(), None, "the next session starts without a result");
        shell.click("Your roll for Trip");
        shell.press("enter");
        assert_eq!(
            result(),
            None,
            "the next session starts without a typed roll"
        );
        shell.click("End play");
        shell.update_and_notify(|root| root.app.sessions.select(Some(first)));
        shell.click("Play session");
        assert_eq!(result(), Some(rolled), "the first session keeps its result");
        shell.click("Your roll for Trip");
        shell.press("enter");
        let submitted = result().expect("the first session keeps its typed roll");
        assert!(submitted.contains("12"), "{submitted}");
        let bounds = tile_box(&mut shell, "book");
        let table = shell.expect_bounds(markdown::TABLE, "the scene table");
        assert!(
            (table.right() - (bounds.right() - crate::gui::theme::SCROLL_BAR_WIDTH)).abs() < px(1.),
            "the table {table:?} ends at the scroll lane of {bounds:?}"
        );
    }
}

/// Two grids: one dot for each in the band, the preview on hover and on keyboard focus, and a
/// tile of a kind this Splat has not built says so in its place while the others work.
#[test]
fn two_grids_show_dots_and_a_preview() {
    for window in SIZES {
        let name = sized("screen-grids", window);
        let mut shell = playing_screen(&name, window, TWO_GRIDS);
        assert_eq!(
            grid_shown(&mut shell),
            "Table",
            "the first grid shows first"
        );
        let suffix = dims(window);
        shell.capture(&format!("screen-grids__01-table__{suffix}"));
        let dot = shell.expect_bounds("Show grid “Notes”", "a dot for each grid");
        assert!(dot.size.width >= px(24.0) && dot.size.height >= px(24.0));
        shell.expect_no_target("preview Notes", "no preview yet");
        shell.pointer_batch(vec![pointer::hover(dot.center())]);
        let preview = shell.expect_bounds("preview Notes", "hover shows the grid's preview");
        assert!(
            preview.bottom() <= dot.top(),
            "above the dot: {preview:?} {dot:?}"
        );
        shell.capture(&format!("screen-grids__02-preview-hover__{suffix}"));
        shell.pointer_batch(vec![pointer::hover(gpui::point(
            dot.center().x,
            dot.top() - px(400.0),
        ))]);
        shell.expect_no_target("preview Notes", "the preview goes");
        // The keyboard reaches the dot by Tab, so it draws the focus ring.
        shell.update(|root, window, cx| {
            let focus = root.pages.screen.dots[0].clone();
            window.focus(&focus, cx);
        });
        shell.press("tab");
        assert!(
            shell.read_root_window(|root, window, _| root.pages.screen.dots[1].is_focused(window)),
            "Tab reaches the next dot"
        );
        shell.expect_bounds("preview Notes", "keyboard focus shows the preview");
        shell.capture(&format!("screen-grids__03-preview-focus__{suffix}"));
        // The keyboard stays on Notes while the pointer moves to Table.
        let table = shell.expect_unclipped("Show grid “Table”");
        shell.pointer_batch(vec![pointer::hover(table.center())]);
        shell.expect_unclipped("preview Table");
        shell.expect_no_target("preview Notes", "only the hovered grid has a preview");
        shell.capture(&format!("screen-grids__06-hover-after-focus__{suffix}"));
        shell.pointer_batch(vec![pointer::hover(dot.center())]);
        let small = shell.expect_unclipped("preview tile tray").size;
        shell.click("Show grid “Notes”");
        assert_eq!(grid_shown(&mut shell), "Notes", "the dot switches grids");
        let actual = shell.expect_unclipped("id:screen-tile-notes-tray-box").size;
        let scale = small.width / actual.width;
        assert!(
            (small.height - actual.height * scale).abs() <= px(2.0),
            "the preview preserves tile proportions: {small:?} from {actual:?}"
        );
        shell.expect_no_target(
            "Switch grid",
            "the named buttons fit without a second chooser",
        );
        shell.click("Show grid “Table”");
        assert_eq!(
            grid_shown(&mut shell),
            "Table",
            "the named choice switches grids"
        );
        shell.click("Show grid “Notes”");
        assert!(
            painted(&mut shell).contains("This tile needs a newer Splat."),
            "a kind this Splat has not built says so"
        );
        shell.expect_bounds("tile Party", "the other tile works");
        shell.capture(&format!("screen-grids__04-notes__{suffix}"));
        // The outer grid scroll belongs to the grid. A short grid must not clamp the
        // reading position of a longer one, whether a key or a dot changes grids.
        if window == SIZES[0] {
            let deep = TWO_GRIDS.replace(r#""col": 5, "row": 0"#, r#""col": 5, "row": 30"#);
            write_screen(&mut shell, &deep);
            shell.press("ctrl-1");
            let grid = shell.expect_bounds("screen-grid", "the page scroll");
            shell.scroll(
                grid.center(),
                gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-4000.0))),
                Modifiers::default(),
            );
            let fight = shell.expect_unclipped("tile Fight");
            for visit in 0..20 {
                if visit % 2 == 0 {
                    shell.press("ctrl-2");
                } else {
                    shell.click("Show grid “Notes”");
                }
                shell.expect_unclipped("id:screen-tile-notes-tray-box");
                if visit % 2 == 0 {
                    shell.click("Show grid “Table”");
                } else {
                    shell.press("ctrl-1");
                }
                assert_eq!(shell.expect_unclipped("tile Fight"), fight, "visit {visit}");
            }
            // A removed grid loses its position even if the id is later reused.
            write_screen(
                &mut shell,
                &deep.replace(r#""id": "table""#, r#""id": "replacement""#),
            );
            write_screen(&mut shell, &deep);
            shell.press("ctrl-1");
            shell.expect_unclipped("id:screen-tile-table-party-box");
        }
        if window == SIZES[1] {
            // Up and Down bring the player whose row has the keyboard into view: the Notes
            // grid's party tile has room for one row.
            shell.press("alt-2");
            for _ in 0..3 {
                shell.press("down");
            }
            assert_eq!(
                row_with_keyboard(&mut shell),
                Some(2),
                "the third player's row has the keyboard"
            );
            let party = tile(&mut shell, "Party");
            let third = row_press(&mut shell, "notes", "party", 2);
            let row = shell
                .bounds(&third)
                .expect("the third player's row is drawn");
            assert!(
                row.top() >= party.top() && row.bottom() <= party.bottom(),
                "the row with the keyboard is in view: {row:?} in {party:?}"
            );
            // One tile id on both grids: each grid's tile has its own state.
            shell.press("ctrl-1");
            assert_eq!(
                party_states(&mut shell),
                ["notes", "table"],
                "the two party tiles keep two states"
            );
            // An outside edit removes the Table's party: its state is retired, the other stays.
            write_screen(
                &mut shell,
                &TWO_GRIDS.replace(
                    r#"{ "id": "party", "col": 0, "row": 0, "cols": 5, "rows": 3, "kind": "party" },"#,
                    "",
                ),
            );
            assert_eq!(
                party_states(&mut shell),
                ["notes"],
                "a tile the file no longer holds keeps no state"
            );
            write_screen(&mut shell, TWO_GRIDS);
            assert_eq!(party_states(&mut shell), ["notes", "table"]);
            let repeated = TWO_GRIDS.replace(r#""Notes""#, r#""Table""#);
            write_screen(&mut shell, &repeated);
            shell.expect_unclipped("Show grid “2 · Table”");
            write_screen(
                &mut shell,
                &repeated.replace("Table", "Table and the crossing of the long northern river"),
            );
            shell.click("Switch grid");
            let notes = shell.expect_bounds(
                "id:screen-grid-picker-notes",
                "the second Table has its own menu item",
            );
            shell.click_at(notes.center());
            shell.expect_bounds(
                "id:screen-tile-notes-tray-box",
                "the menu opens the second Table",
            );
        }
    }
}

/// The grids of the party tiles that have window state, in order.
fn party_states(shell: &mut Shell) -> Vec<String> {
    shell.read(|root| {
        let mut grids: Vec<String> = root
            .pages
            .screen
            .loaded
            .as_ref()
            .map(|loaded| {
                loaded
                    .tiles
                    .keys()
                    .filter(|key| key.tile().0 == "party")
                    .map(|key| key.grid().0.clone())
                    .collect()
            })
            .unwrap_or_default();
        grids.sort();
        grids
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

/// The contract's keys: F6 and Shift+F6 go round the panes (the run strip, the tiles in reading
/// order, the page's band), Alt+N goes to tile N, Ctrl+PageDown and Ctrl+PageUp show the next and previous grid and stop at the ends, Ctrl+N
/// shows grid N; in the party tile Up, Down and Enter choose a player and open the sheet; in the
/// fight's tile Enter shows the Run page. The grid shown is kept for the campaign.
#[test]
fn keys_move_between_tiles_and_grids() {
    let mut shell = playing_screen("screen-keys", SIZES[1], TWO_GRIDS);
    assert_eq!(focused_tile(&mut shell), None);
    let pane = |shell: &mut Shell| {
        shell.read_window(|window, _| crate::gui::kit::pane_step::keyboard_pane(window))
    };
    // F6 is the app's pane step: the run strip above the grid, each tile in reading order, the
    // page's band, the rail, and round again. Shift+F6 goes back.
    // Begin on the rail, independent of which control opened the DM screen.
    shell.press("alt-1 shift-f6 shift-f6");
    assert_eq!(pane(&mut shell).as_deref(), Some("column-navigation"));
    for alt in [true, false] {
        hold_alt(&mut shell, alt);
        assert_eq!(
            shell.has_target("Tile number 1"),
            alt,
            "Alt reveals tile numbers only while held"
        );
    }
    let tile = |name: &str| Some(format!("screen-tile-table-{name}-pane"));
    for (step, (key, want)) in [
        ("f6", Some("run-strip".to_owned())),
        ("f6", tile("party")),
        ("f6", tile("fight")),
        ("f6", Some("screen-page".to_owned())),
        ("f6", Some("column-navigation".to_owned())),
        ("f6", Some("run-strip".to_owned())),
        ("shift-f6", Some("column-navigation".to_owned())),
        ("shift-f6", Some("screen-page".to_owned())),
        ("shift-f6", tile("fight")),
    ]
    .into_iter()
    .enumerate()
    {
        shell.press(key);
        assert_eq!(pane(&mut shell), want, "step {step}: {key}");
    }
    assert!(
        shell.read_root_window(|root, window, _| {
            root.pages.screen.loaded.as_ref().is_some_and(|loaded| {
                loaded
                    .tiles
                    .iter()
                    .any(|(key, state)| key.tile().0 == "fight" && state.focus.is_focused(window))
            })
        }),
        "F6 gives the tile's box itself the keyboard"
    );
    shell.press("alt-1");
    assert_eq!(
        focused_tile(&mut shell).as_deref(),
        Some("party"),
        "Alt+1 goes to tile 1"
    );
    shell.capture("screen-keys__01-party-focused__1920x1080");
    shell.press("alt-2");
    assert_eq!(
        focused_tile(&mut shell).as_deref(),
        Some("fight"),
        "Alt+2 goes to tile 2"
    );
    shell.press("alt-9");
    assert_eq!(
        focused_tile(&mut shell).as_deref(),
        Some("fight"),
        "no tile 9: nothing moves"
    );
    shell.press("ctrl-pagedown");
    assert_eq!(
        grid_shown(&mut shell),
        "Notes",
        "Ctrl+PageDown shows the next grid"
    );
    shell.press("ctrl-pagedown");
    assert_eq!(grid_shown(&mut shell), "Notes", "it stops at the last grid");
    shell.press("ctrl-pageup");
    assert_eq!(
        grid_shown(&mut shell),
        "Table",
        "Ctrl+PageUp shows the previous grid"
    );
    shell.press("ctrl-pageup");
    assert_eq!(
        grid_shown(&mut shell),
        "Table",
        "it stops at the first grid"
    );
    shell.press("ctrl-2");
    assert_eq!(grid_shown(&mut shell), "Notes", "Ctrl+2 shows grid 2");
    shell.press("ctrl-1");
    assert_eq!(grid_shown(&mut shell), "Table", "Ctrl+1 shows grid 1");
    shell.press("ctrl-2");
    assert_eq!(
        shell.read_app(|app| {
            let campaign = app.campaigns.active_id().unwrap();
            app.screen_kept.shown_id(campaign).map(str::to_owned)
        }),
        Some("notes".to_owned()),
        "the grid shown is kept for the campaign"
    );
    shell.press("ctrl-1");
    // Tab walks the two title controls, then reaches the first player's row. Down reaches
    // another player, and Enter opens that player's sheet.
    shell.press("alt-1 tab tab tab");
    assert_eq!(
        row_with_keyboard(&mut shell),
        Some(0),
        "Tab reaches the first player's row after the title controls"
    );
    shell.press("down down up");
    assert_eq!(
        row_with_keyboard(&mut shell),
        Some(1),
        "Down and Up move the keyboard"
    );
    let chosen = shell.read_app(|app| app.party.reader.members[1].id.clone());
    shell.press("enter");
    assert_eq!(
        shell.page(),
        Page::Party,
        "Enter on the party tile opens the sheet on Party"
    );
    assert_eq!(
        shell.read_app(|app| app.party.reader.selected.clone()),
        Some(chosen),
        "Enter opens the chosen player's sheet"
    );
    shell.click("DM screen");
    shell.press("alt-2 enter");
    assert_eq!(
        shell.page(),
        Page::Run,
        "Enter on the fight's tile shows the Run page"
    );

    // With Lookup docked the first tile is taller than the viewport. F6 and Alt+number
    // must show the newly focused title and rule, including on a return to the top.
    let mut small = playing_screen(
        "screen-stacked-keys",
        SIZES[0],
        &NO_LOOKUP
            .replace(r#""rows": 3"#, r#""rows": 16"#)
            .replace(r#""col": 4"#, r#""col": 9"#),
    );
    small.press("ctrl-k");
    assert!(side_panel(&mut small));
    for (key, id, title) in [
        ("alt-1", "party", "Party"),
        ("f6", "fight", "Fight"),
        ("shift-f6", "party", "Party"),
        ("alt-2", "fight", "Fight"),
    ] {
        small.press(key);
        assert!(tile_has_keyboard(&mut small, id), "{key} reaches {id}");
        small.expect_unclipped(&format!("tab {title}"));
    }
    small.capture("screen-stacked-keys__01-fight__960x1080");
}

/// Each grid keeps both offsets. A panel can reveal a tile temporarily, while a
/// manual pan, a tile switch or a grid switch leaves the DM at the new place.
#[test]
fn a_narrow_room_keeps_the_grid_and_reveals_focus() {
    let deep = TWO_GRIDS
        .replace(r#""col": 5, "row": 0"#, r#""col": 9, "row": 30"#)
        .replace(r#""cols": 5, "rows": 3"#, r#""cols": 5, "rows": 2"#);
    let mut shell = playing_screen("screen-stacked", SIZES[0], &deep);
    let handle = shell.update(|root, _, _| {
        root.pages
            .screen
            .grid(&crate::screen::GridId("table".into()))
            .scroll
            .clone()
    });
    shell.press("alt-2 alt-up");
    let before = handle.offset();
    assert!(before.y < px(0.0) && before.x == px(0.0));
    shell.press("ctrl-k");
    assert!(side_panel(&mut shell));
    shell.expect_unclipped("tile Fight");
    let revealed = handle.offset();
    assert!(revealed.x < px(0.0) && revealed.y < before.y);
    shell.press("escape");
    assert!(!side_panel(&mut shell));
    assert!(tile_has_keyboard(&mut shell, "fight"));
    assert_eq!(
        handle.offset(),
        before,
        "closing the panel reverses its reveal"
    );
    shell.press("ctrl-k");
    assert_eq!(handle.offset(), revealed);
    shell.press("ctrl-2");
    shell.expect_unclipped("id:screen-tile-notes-tray-box");
    shell.press("ctrl-1");
    assert_eq!(
        handle.offset(),
        revealed,
        "the other grid keeps its own offset"
    );
    let band = shell.expect_unclipped("Arrange");
    shell.press("alt-1");
    assert_eq!(handle.offset(), gpui::Point::default());
    shell.expect_unclipped("tile Party");
    let rows = tab_state(&mut shell, "party", |tab| {
        tab.rows.0.borrow().base_handle.clone()
    });
    let over = rows.bounds().center();
    let delta = gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-120.0)));
    shell.scroll(over, delta, Modifiers::default());
    assert!(rows.offset().y < px(0.0), "the players scroll first");
    assert_eq!(
        handle.offset(),
        gpui::Point::default(),
        "a plain wheel stays in the tile"
    );
    shell.scroll(
        over,
        delta,
        Modifiers {
            alt: true,
            shift: true,
            ..Default::default()
        },
    );
    assert!(
        handle.offset().x < px(0.0),
        "Alt+Shift+wheel pans over a tile"
    );
    shell.press("alt-pageup");
    assert_eq!(handle.offset().x, px(0.0));
    let header = shell.expect_unclipped("tab Party").center();
    shell.scroll(header, delta, Modifiers::default());
    assert!(
        handle.offset().y < px(0.0),
        "scrolling over a title moves the grid"
    );
    shell.press("alt-1");
    assert_eq!(handle.offset().y, px(0.0));
    shell.scroll(
        over,
        delta,
        Modifiers {
            alt: true,
            ..Default::default()
        },
    );
    assert!(
        handle.offset().y < px(0.0),
        "Alt+wheel moves the grid over a tile"
    );
    shell.press("alt-pagedown alt-down");
    assert_eq!(
        handle.offset().x,
        -handle.max_offset().x,
        "stop at the far edge"
    );
    assert_eq!(
        shell.expect_unclipped("Arrange"),
        band,
        "the band stays fixed"
    );
    shell.press("alt-1");
    assert_eq!(
        handle.offset(),
        gpui::Point::default(),
        "focus can reveal the same tile again"
    );
    shell.press("escape");
    assert_eq!(
        handle.offset().y,
        px(0.0),
        "closing Lookup keeps the new place"
    );
    // Ordinary neighbours stay on their row, even in a very narrow room.
    write_screen(&mut shell, NO_LOOKUP);
    shell.update_app(|app| app.toggle_lookup());
    assert!(shell.lookup_open());
    let (party, fight) = (tile(&mut shell, "Party"), tile(&mut shell, "Fight"));
    assert_eq!(party.top(), fight.top());
    assert!(party.right() < fight.left() && party.size.width > fight.size.width);
    let caption = shell.expect_unclipped("tab Party");
    let party_word = shell
        .read_window(|window, _| crate::gui::kit::measure::width(window, Type::Label, "PARTY"));
    assert!(
        caption.size.width >= party_word,
        "the title fits before the source"
    );
    let source = shell.expect_unclipped("This fight");
    assert!(
        caption.right() < source.left()
            && source.right() <= party.right() - crate::gui::theme::SCROLL_BAR_WIDTH,
        "the short HP source fits after the title and before the scroll lane"
    );
    shell.capture("screen-compact__01-lookup-open__960x1080");
    let player = row_press(&mut shell, "table", "party", 1);
    shell.click(&player);
    assert_eq!(shell.page(), Page::Party);
    assert!(shell.lookup_open());
    shell.expect_bounds("Back to the party", "a tile opens the sheet beside Lookup");
    assert!(shell.shows_text("Iselle Marrowind"));
    shell.capture("screen-compact__02-party-sheet__960x1080");
}

#[test]
fn a_live_task_and_the_notes_shortcut_use_the_played_draft() {
    let mut shell = at("screen-live-task", (960., 640.));
    harbour(&mut shell);
    let note = "## At the pier\n\n- [ ] Warn the clerk.\n\n## What happened\n\nThe ferry left.";
    shell.update_and_notify(|root| root.app.sessions.gv_note_set(note));
    shell.click("Open task: Warn the clerk.");
    shell.settle();
    assert_eq!(
        session_words(&mut shell),
        note.replace("[ ]", "[x]"),
        "the task updates the session draft"
    );
    shell.click("Undo task");
    assert_eq!(
        session_words(&mut shell),
        note,
        "Undo restores the open task"
    );
    shell.click("tab Rolls");
    shell.press("ctrl-shift-j");
    shell.type_text(" Late.");
    assert_eq!(
        (shell.notes_open(), session_words(&mut shell)),
        (false, format!("{note} Late.")),
        "write at the end without docking a pane"
    );
}

/// The starter layout is implicit. The saved screen changes only when the DM asks.
#[test]
fn show_scene_adds_only_a_missing_reader_and_reuses_a_hidden_tab() {
    let mut shell = at("screen-show-scene", SIZES[0]);
    harbour(&mut shell);
    write_screen(&mut shell, NO_LOOKUP);
    let file = shell.read_app(|app| app.screen.file().unwrap());
    let before = file.read().unwrap();
    let party = place_of(&mut shell, "party");
    let fight = place_of(&mut shell, "fight");
    shell.press("ctrl-k");
    shell.expect_unclipped("Add Current section tile");
    shell.click("Add Current section tile");
    shell.expect_no_target("Add Current section tile", "the reader is selected");
    shell.expect_unclipped("tile Current section");
    assert_eq!(place_of(&mut shell, "party"), party);
    assert_eq!(place_of(&mut shell, "fight"), fight);
    assert_ne!(file.read().unwrap(), before);
    let undo = undo_named(&mut shell, "Undo add");
    shell.click(&undo);
    assert_eq!(file.read().unwrap(), before);
    let hidden = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
      { "id": "behind", "col": 8, "row": 0, "cols": 4, "rows": 5, "tabs": [
        { "id": "first", "kind": "party" }, { "id": "reader", "kind": "current-scene" }
      ] }
    ] } ] }"#;
    write_screen(&mut shell, hidden);
    shell.click("Show current section");
    shell.expect_unclipped("tab Current section");
    shell.expect_no_target("Show current section", "the hidden tab was selected");
    assert!(tile_has_keyboard(&mut shell, "behind"));
    assert_eq!(
        file.read().unwrap(),
        hidden.as_bytes(),
        "selecting a tab writes nothing"
    );
}

fn harbour_log() -> String {
    "The ferryman saw the bell tower fall, but the road past the mill is clear. ".repeat(16)
}

fn harbour(shell: &mut Shell) {
    crate::gui::pages::sessions::tests::new_session_on_page(shell, "The harbour");
    let log = harbour_log();
    shell.update_app(|app| {
        app.sessions.gv_note_set(&format!(
            "## At the pier\n\nThe tide is turning.\n\n## What happened\n\n{log}\n"
        ))
    });
    shell.click("Play session");
}

/// A taller table keeps its row height. More width gives conditions their full words.
/// The sides' HP stays ahead of the round in a short Fight tile.
#[test]
fn combat_tiles_layout() {
    let views = crate::gui::harness::layout(
        "screen-combat-tiles",
        Seed::Campaign,
        |shell| {
            playing(shell);
            write_screen(
                shell,
                r#"{ "version": 1, "grids": [ { "id": "table", "name": "Table", "tiles": [
              { "id": "party", "col": 0, "row": 0, "cols": 4, "rows": 7, "kind": "party" },
              { "id": "fight", "col": 4, "row": 0, "cols": 4, "rows": 3, "kind": "run" }
            ] } ] }"#,
            );
        },
        |shell| {
            let rows = row_ids(shell, "table", "party");
            assert!(rows.len() >= 5);
            let row = row_press(shell, "table", "party", 0);
            let next = row_press(shell, "table", "party", 1);
            assert_eq!(
                shell.expect_unclipped(&next).top() - shell.expect_unclipped(&row).top(),
                crate::gui::theme::Density::Scan.row(),
                "adding height keeps the table"
            );
            let last = row_press(shell, "table", "party", rows.len() - 1);
            shell.expect_unclipped(&last);
            let marker = shell.target_starting("conditions ");
            shell.expect_unclipped(&marker);
            let words = painted_in(shell, "Fight");
            assert!(
                words.contains("Party ") && words.contains("Bloodied: Kestrel"),
                "the tile names the injured participant: {words}"
            );
            assert!(
                !words.contains("Round ") && !words.contains("Next: "),
                "the strip already shows initiative: {words}"
            );
            let stats = (0..4)
                .filter(|i| shell.has_target(&format!("party row 0 stat {i}")))
                .count();
            let grid = shell.expect_unclipped("screen-grid");
            (
                stats,
                grid.size.height,
                painted_in(shell, "Party").contains(marker.trim_start_matches("conditions ")),
            )
        },
    );
    assert!(views.minimum.0 < views.desktop.0 && views.minimum.1 < views.narrow.1);
    assert!(views.compact.1 < views.desktop.1 && views.desktop.1 < views.tall.1);
    assert!(views.desktop.2 && views.full_4k.2);
    assert_eq!(views.desktop.0, views.full_4k.0, "all columns already fit");
}

/// A new campaign shows the DM the party, the scene and the writable log together.
#[test]
fn starter_grid_layout() {
    let views = crate::gui::harness::layout("screen-starter", Seed::Campaign, harbour, |shell| {
        let party = tile(shell, "Party");
        let scene = tile(shell, "Current section");
        let log = tile(shell, "What happened");
        let lookup = tile(shell, "Lookup");
        let fights = tile(shell, "Fights and groups");
        assert!(party.right() < scene.left() && scene.right() < lookup.left());
        assert_eq!(party.top(), scene.top());
        assert_eq!(scene.top(), lookup.top());
        assert!(fights.top() > party.bottom() && log.top() > scene.bottom());
        assert_eq!(fights.top(), log.top(), "both lower tiles share the row");
        assert_eq!(fights.bottom(), lookup.bottom());
        assert_eq!(log.bottom(), lookup.bottom());
        shell.expect_unclipped("tile Lookup");
        shell.expect_unclipped("tab Current section");
        let log_tab = shell.expect_unclipped("tab What happened");
        if shell.size() == size(px(960.), px(640.)) {
            let label = shell.expect_text(in_table("what-happened", "What happened"));
            let needed = shell.read_window(|window, _| {
                crate::gui::kit::measure::width(window, Type::Small, "What happened")
            });
            assert!(
                label.size.width + px(1.) >= needed,
                "the log name fits in full: {label:?}"
            );
            shell.pointer_batch(vec![pointer::hover(log_tab.center())]);
            assert_eq!(
                shell.expect_unclipped("tab What happened"),
                log_tab,
                "hover keeps the full label still"
            );
        }
        shell.expect_unclipped("Arrange");
        shell.expect_no_target("Show current section", "the starter grid already has one");
        let last = row_press(shell, "table", "party", 4);
        shell.expect_unclipped(&last);
        if shell.size() == size(px(960.), px(640.)) {
            shell.click("Tab actions for Party");
            shell.expect_unclipped("Rest party (short, no Hit Dice)");
            shell.capture("screen-starter__rest-menu__960x640");
            shell.press("home enter");
            shell.expect_unclipped("Undo add Short rest");
            shell.click("Undo add Short rest");
        }
        assert!(shell.read_app(|app| app.screen.file().unwrap().read().is_err()));
        (
            scene.size.width,
            shell
                .expect_bounds("screen-grid", "room for tiles")
                .size
                .height,
        )
    });
    assert!(views.minimum.1 < views.narrow.1);
    assert!(views.compact.0 < views.desktop.0 && views.compact.1 < views.desktop.1);
    assert!(views.desktop.1 < views.tall.1 && views.tall.0 < views.full_4k.0);
}

#[test]
fn automatic_rows_survive_the_first_saved_tab() {
    for window in [(960., 640.), (1920., 1080.)] {
        let name = sized("screen-auto", window);
        let mut shell = at(&name, window);
        harbour(&mut shell);
        let before = tile(&mut shell, "Party").size.height;
        if window.0 == 960. {
            assert!(
                painted_in(&mut shell, "Party").contains("Sheets · 3h"),
                "keep the sheet age beside the title"
            );
        }
        click_in(&mut shell, "current-scene", "Add tab");
        shell.click(Query::menu("Party"));
        shell = shell.reopen(&name);
        shell.expect_index();
        shell.click("Resume session");
        assert_eq!(
            tile_box(&mut shell, "party").size.height,
            before,
            "saving a tab must not resize the grid at {window:?}"
        );
    }
}

/// Keep Notes docked beside small custom tiles. The log spans all twelve
/// columns. Its words should fit the viewport even at the far edge of a pan.
#[test]
fn compact_grid_layout() {
    const SCREEN: &str = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
      { "id": "party", "col": 0, "row": 0, "cols": 2, "rows": 3, "tabs": [{ "id": "players", "kind": "party" }] },
      { "id": "scene", "col": 2, "row": 0, "cols": 6, "rows": 3, "tabs": [{ "id": "live", "kind": "current-scene" }] },
      { "id": "fight", "col": 10, "row": 0, "cols": 2, "rows": 2, "tabs": [{ "id": "fight", "kind": "run" }] },
      { "id": "log", "col": 0, "row": 3, "cols": 12, "rows": 12, "tabs": [{ "id": "log", "kind": "section", "heading": "What happened" }] }
    ] } ] }"#;
    let measure = |shell: &mut Shell| {
        let handle = shell.update(|root, _, _| {
            root.pages
                .screen
                .grid(&crate::screen::GridId("table".into()))
                .scroll
                .clone()
        });
        let party = shell.expect_unclipped("tile Party");
        let fight = tile(shell, "Fight");
        let log = tile(shell, "What happened");
        let grid = shell.expect_unclipped("screen-grid");
        let viewport = handle.bounds();
        let measured = (
            viewport.size,
            handle.max_offset().x,
            party.size.width,
            party.size.height,
        );
        // The docked Notes panel shows the same paragraph beside the tile.
        let prose = shell.expect_text(in_table("log", harbour_log().trim_end()));
        assert!(
            (log.left()..log.right()).contains(&prose.left())
                && prose.size.width <= crate::gui::theme::LIST_MEASURE + px(1.),
            "the wide log keeps readable prose in Play and Arrange: {prose:?}"
        );
        let lane = crate::gui::theme::SCROLL_BAR_WIDTH;
        assert!(viewport.right() <= grid.right() - lane + px(0.5));
        assert!(party.right() < fight.left() && party.top() == fight.top());
        assert!(
            party.size.width >= px(106.0),
            "two columns at minimum width"
        );
        if arranging(shell) {
            let caption = shell.expect_unclipped("tab Party");
            let (label, _) = shell
                .unique_text(|words, bounds| {
                    caption.contains(&bounds.center()) && words.replace('\u{200a}', "") == "PARTY"
                })
                .expect("the Party title is visible");
            let needed = shell.read_window(|window, _| {
                crate::gui::kit::measure::width(window, Type::Label, &label)
            });
            assert!(
                caption.size.width >= needed,
                "the Party title needs {needed:?} in {caption:?}"
            );
            let menu = shell.expect_unclipped("Tile actions for “Party”");
            let remove = shell.expect_unclipped("Remove tile “Party”");
            assert!(caption.right() <= menu.left() && menu.right() <= remove.left());
            for target in [menu, remove] {
                assert!(target.size.width >= MIN_TARGET && target.size.height >= MIN_TARGET);
                assert!(target.right() <= party.right() - lane);
            }
            if shell.size() == size(px(960.), px(640.)) {
                hold_alt(shell, true);
                shell.expect_unclipped("Tile number 1");
                shell.expect_unclipped("Remove tile “Party”");
                hold_alt(shell, false);
                shell.screen_reader();
                shell.click("Tile actions for “Party”");
                let reason = "This tab needs at least 3 columns and 2 rows.";
                assert!(shell.shows_text(reason));
                shell.accessible("MenuItem", &format!("Add tab. {reason}"));
                shell.capture("screen-compact-arrange__tile-menu__960x640");
                shell.press("escape");
            }
            for name in [
                "Add grid",
                "Add tile",
                "Decrease Row height",
                "Increase Row height",
                "Done",
            ] {
                shell.expect_unclipped(name);
            }
            let preview = shell.expect_bounds("preview What happened", "the Arrange preview");
            assert!(preview.left() >= viewport.left() && preview.right() <= viewport.right());
            if handle.max_offset().x > px(0.0) {
                assert!(
                    log.size.width > preview.size.width,
                    "the frame keeps its cells"
                );
                shell.press("alt-pagedown");
                let moved = shell.expect_bounds("preview What happened", "the panned preview");
                assert_eq!(moved, preview, "the text stays in the reading area");
                assert!(
                    tile(shell, "What happened").left() < log.left(),
                    "the frame moves"
                );
            }
        } else {
            if handle.max_offset().x > px(0.0) {
                let member = shell.target_starting(in_table("party", "Brannoch Vale · HP "));
                let row = shell.expect_unclipped(&member);
                assert!(
                    row.size.height <= crate::gui::theme::Density::Scan.row() * 2.0,
                    "omit the empty stats line: {row:?}"
                );
                assert!(painted_in(shell, "Party").contains("Brannoch"));
                if shell.size() == size(px(960.), px(640.)) {
                    // The third member has a condition. Its count must not
                    // take the space that distinguishes the three names.
                    shell.update_app(|app| {
                        let reader = &mut app.party.reader;
                        reader.members[1].name = "Brannoch Cairn".into();
                        reader.members[2].name = "Brannoch Reed".into();
                        reader.glances_changed();
                    });
                    for (at, name) in ["Brannoch V.", "Brannoch C.", "Brannoch R."]
                        .into_iter()
                        .enumerate()
                    {
                        let label = shell.expect_text(in_table("party", name));
                        let hp = shell.expect_unclipped(&format!("party row {at} HP"));
                        let width = shell.read_window(|window, _| {
                            crate::gui::kit::measure::width(window, Type::Small, name)
                        });
                        assert!(
                            label.size.width + px(1.) >= width && label.bottom() <= hp.top(),
                            "{name} stays whole above its HP: {label:?}, {hp:?}"
                        );
                    }
                    let marker = shell.target_starting(in_table("party", "conditions "));
                    let count = shell.expect_unclipped(&marker);
                    let name = shell.expect_text(in_table("party", "Brannoch R."));
                    let hp = shell.expect_unclipped("party row 2 HP");
                    assert!(
                        name.bottom() <= count.top() && count.bottom() <= hp.top(),
                        "the condition count fits between its name and HP"
                    );
                    shell.capture("screen-compact-play__namesakes__960x640");
                }
            }
            for name in [
                "id:screen-table-party-party-short",
                "id:screen-table-party-party-long",
            ] {
                if handle.max_offset().x > px(0.0) {
                    shell.expect_no_target(
                        name,
                        "the row menu keeps both rests on a two-column tile",
                    );
                } else {
                    let action = shell.expect_unclipped(name);
                    assert!(
                        action.left() >= party.left() && action.right() <= party.right(),
                        "a rest button must stay inside Party: {party:?}, {action:?}"
                    );
                }
            }
            assert!(
                log.size.width <= viewport.size.width,
                "the log reflows beside Notes"
            );
            shell.expect_unclipped("Arrange");
            shell.expect_unclipped("id:play-current");
            shell.expect_unclipped("id:play-notes");
            if handle.max_offset().x > px(0.0) {
                assert!(viewport.bottom() <= grid.bottom() - lane);
                // Keep Shift+Page Down for selecting text while Notes owns the keyboard.
                let origin = handle.offset().x;
                shell.press("shift-pagedown");
                assert_eq!(handle.offset().x, origin, "Shift stays in Notes");
                shell.press("alt-pagedown");
                assert!(
                    handle.offset().x < origin,
                    "Alt pans with the caret in Notes"
                );
                shell.press("alt-pageup alt-1 shift-pagedown");
                shell.expect_unclipped("tile Fight");
                let shifted = tile(shell, "What happened");
                assert_eq!(shifted.size.width, log.size.width);
                assert!(
                    shifted.left() >= viewport.left() && shifted.right() <= viewport.right(),
                    "each line of the wide log stays in view: {shifted:?} {viewport:?}"
                );
                shell.press("alt-3 ctrl-j");
                assert!(!shell.notes_open());
                assert!(
                    tile_has_keyboard(shell, "fight"),
                    "closing Notes keeps the new tile"
                );
                shell.press("alt-n");
                assert!(
                    painted(shell).contains("This tab needs at least 3 columns and 2 rows."),
                    "the same reason as the disabled Add tab menu choice"
                );
            }
        }
        measured
    };
    for arrange in [false, true] {
        let name = if arrange {
            "screen-compact-arrange"
        } else {
            "screen-compact-play"
        };
        let views = crate::gui::harness::layout(
            name,
            Seed::Campaign,
            |shell| {
                harbour(shell);
                write_screen(shell, SCREEN);
                shell.press("alt-1 ctrl-j");
                assert!(shell.notes_open());
                if arrange {
                    shell.click("Arrange");
                } else if shell.size().width == px(960.) {
                    assert!(
                        painted(shell).contains("Alt+Shift+wheel"),
                        "Notes keeps the horizontal pan cue"
                    );
                }
            },
            measure,
        );
        assert!(views.minimum.0.height < views.narrow.0.height);
        assert!(views.narrow.1 > views.compact.1 && views.compact.1 > px(0.0));
        assert_eq!(views.desktop.1, px(0.0));
        assert!(views.compact.2 < views.desktop.2);
        assert!(views.desktop.0.height < views.tall.0.height);
        assert!(
            views.desktop.3 < views.tall.3,
            "custom grids use spare height for taller rows"
        );
        assert!(views.tall.2 < views.full_4k.2);
    }
}

/// The dots of two grids, the preview of the one with the keyboard, and a tile with three tabs.
/// A larger window gives the tile more room. The preview keeps its width and the grid's shape.
#[test]
fn grid_choice_layout() {
    const SCREEN: &str = r#"{ "version": 2, "grids": [
      { "id": "table", "name": "Table", "tiles": [
        { "id": "book", "col": 0, "row": 0, "cols": 6, "rows": 4, "tabs": [
          { "id": "party", "kind": "party" }, { "id": "fight", "kind": "run" },
          { "id": "due", "kind": "due" }] }] },
      { "id": "notes", "name": "Notes", "tiles": [
        { "id": "log", "col": 0, "row": 0, "cols": 12, "rows": 4, "tabs": [
          { "id": "log", "kind": "section", "heading": "What happened" }] }] } ] }"#;
    let views = crate::gui::harness::layout(
        "screen-grid-choice",
        Seed::Campaign,
        |shell| {
            playing(shell);
            write_screen(shell, SCREEN);
            shell.update(|root, window, cx| {
                let first = root.pages.screen.dots[0].clone();
                window.focus(&first, cx);
            });
            shell.press("tab");
        },
        |shell| {
            for tab in ["tab Party", "tab Fight", "tab Due"] {
                shell.expect_unclipped(tab);
            }
            shell.expect_unclipped("Show grid “Table”");
            let dot = shell.expect_unclipped("Show grid “Notes”");
            let preview = shell.expect_unclipped("preview Notes");
            assert!(
                preview.bottom() <= dot.top(),
                "above the dot: {preview:?} {dot:?}"
            );
            (tile_box(shell, "book").size, preview.size)
        },
    );
    assert!(views.compact.0.width < views.desktop.0.width);
    assert!(views.desktop.0.height < views.tall.0.height);
    let preview = views.map(|(_, preview)| *preview);
    assert_eq!(preview.minimum.width, preview.full_4k.width);
    assert!(
        preview.desktop.height < preview.tall.height
            && preview.full_4k.height < preview.tall.height,
        "a taller grid has a taller preview, a wider one a flatter: {preview:?}"
    );
}

/// A file that does not parse stops only the DM screen: the page says so with the reason, its
/// line and `Open the folder`; the rest of the campaign works; a repaired file is read when it
/// lands.
#[test]
fn an_unreadable_file_stops_only_the_page() {
    for window in SIZES {
        let name = sized("screen-unreadable", window);
        let mut shell = playing_screen(
            &name,
            window,
            "{\n  \"version\": 1,\n  \"grids\": [ { \"id\": 3 ] }\n",
        );
        let words = painted(&mut shell);
        assert!(
            words.contains("Splat cannot read line 3 of DM screen.json."),
            "the page says what it cannot read, by file and line: {words}"
        );
        assert!(
            words.contains("DM screen.json · line 3: ")
                && words.contains(
                    "Fix the line in an editor. Splat reads the file again when it changes."
                ),
            "then the parser's words and the next step: {words}"
        );
        shell.expect_unclipped("Open the folder");
        shell.expect_unclipped("Use the built-in screen for now");
        assert!(!shell.has_target("tile Party"));
        shell.capture(&format!("screen-unreadable__01-fault__{}", dims(window)));
        let path = shell.read_app(|app| app.screen.file().unwrap());
        let unreadable = path.read().unwrap();
        shell.click("Use the built-in screen for now");
        shell.expect_unclipped("tab Party");
        shell.expect_unclipped("Arrange");
        shell.expect_unclipped("Open the folder");
        assert!(painted(&mut shell).contains("DM screen.json · line 3"));
        shell.click("Arrange");
        assert!(
            !arranging(&mut shell),
            "temporary tiles cannot change the file"
        );
        assert_eq!(path.read().unwrap(), unreadable);
        shell.capture(&format!(
            "screen-unreadable__02-temporary__{}",
            dims(window)
        ));
        if window == SIZES[1] {
            shell.click("Session");
            assert_eq!(shell.page(), Page::Sessions);
            shell.click("DM screen");
            write_screen(&mut shell, TWO_GRIDS);
            shell.expect_bounds("tile Party", "the repaired file shows");
            shell.expect_unclipped("Arrange");
            assert!(!shell.read_app(|app| app.screen.temporary()));
        }
    }
}

/// A change of the file from outside is read when it lands: at the page's own wake while it is
/// shown, with no frame drawn first, and at once when the window comes back from another
/// program.
#[test]
fn an_outside_change_is_read_when_it_lands() {
    let mut shell = at("screen-outside", SIZES[1]);
    playing(&mut shell);
    assert_eq!(grid_shown(&mut shell), "Table", "the built-in DM screen");
    shell.outside_change(TWO_GRIDS.replace("\"Table\"", "\"Night\"").as_bytes());
    assert_eq!(
        grid_shown(&mut shell),
        "Night",
        "read at the page's own wake"
    );
    shell.read(|root| {
        Shell::unread_screen_change(root, TWO_GRIDS.replace("\"Table\"", "\"Dawn\"").as_bytes());
    });
    shell.focus_window_again();
    assert_eq!(
        grid_shown(&mut shell),
        "Dawn",
        "read as the window comes back"
    );
}

/// The lenient load on the page: a place outside the 12 columns is brought inside them, and a
/// tile on another's cell moves down; no tile covers another or leaves the grid.
#[test]
fn a_lenient_load_keeps_tiles_apart_and_inside() {
    let mut shell = playing_screen(
        "screen-lenient",
        SIZES[1],
        r#"{ "version": 1, "grids": [ { "id": "t", "name": "Table", "tiles": [
          { "id": "party", "col": 10, "row": 0, "cols": 4, "rows": 3, "kind": "party" },
          { "id": "fight", "col": 9, "row": 1, "cols": 3, "rows": 2, "kind": "run" }
        ] } ] }"#,
    );
    let (party, fight) = (tile(&mut shell, "Party"), tile(&mut shell, "Fight"));
    let grid = shell.expect_bounds("screen-grid", "the grid");
    assert!(apart(party, fight), "{party:?} {fight:?}");
    assert!(
        party.right()
            <= grid.right() - crate::gui::theme::SCROLL_BAR_WIDTH - crate::gui::theme::L + px(0.5),
        "inside the columns, the grid's gap clear of the scroll lane: {party:?} {grid:?}"
    );
    assert!(fight.top() >= party.bottom(), "the fight moved down");
    shell.capture("screen-lenient__01-inside__1920x1080");
    // A tile on the last row a place may start on: Arrange draws the cells under it too.
    write_screen(
        &mut shell,
        r#"{ "version": 1, "grids": [ { "id": "t", "name": "Table", "tiles": [
          { "id": "party", "col": 0, "row": 0, "cols": 4, "rows": 3, "kind": "party" },
          { "id": "deep", "col": 0, "row": 9999, "cols": 2, "rows": 2, "kind": "run" }
        ] } ] }"#,
    );
    shell.click("Arrange");
    assert!(arranging(&mut shell), "Arrange opens on a tile at row 9999");
    shell.capture("screen-lenient__02-arrange-deep__1920x1080");
}

/// The second fight of tonight's plan (the first is the fixture's `Bridge Ambush`).
const SHRINE: &str = "Shrine of Cinders";

/// Tonight's session, made through the form, with a plan of two fights (each planned twice) and
/// two groups; then each fight played once to its end and closed, `Bridge Ambush` first, by the
/// app's own acts. So the plan has the fight played last (which may continue), a fight played
/// before it (which may not), one of each still to come, and the groups.
fn tonight(shell: &mut Shell) {
    use crate::fixtures::{GROUP_GOBLINS, GROUP_RIVALS, RUN};
    shell.click("Session");
    crate::gui::pages::sessions::tests::new_session(shell, "Ash on the Road");
    add_to_plan(
        shell,
        &[RUN, RUN, SHRINE, SHRINE, GROUP_GOBLINS, GROUP_RIVALS],
    );
    for name in [RUN, SHRINE] {
        play_to_the_end(shell, name);
    }
}

/// Add fights or groups through the plan's own model action.
fn add_to_plan(shell: &mut Shell, names: &[&str]) {
    shell.update_and_notify(|root| {
        for &name in names {
            root.app.sessions.add_to_plan(name);
        }
    });
}

/// Fight `name` of the plan started, every row given an initiative, begun (the Timeline takes it
/// in tonight's session), ended and closed.
fn play_to_the_end(shell: &mut Shell, name: &str) {
    use crate::encounter_run::Command;
    shell.update_and_notify(|root| {
        let campaign = root.app.campaigns.active_campaign().expect("a campaign");
        let modules = root.app.campaigns.modules().to_vec();
        let path = crate::gui::pages::sessions::with_plan(root, |_, _, _, plan| {
            plan.fights
                .iter()
                .find(|fight| fight.name == name)
                .map(|fight| fight.path.clone())
        })
        .flatten()
        .expect("the planned fight");
        root.app.encounters.run_path(&path, &campaign, &modules);
        let run = root.app.encounters.run_mut().expect("the fight started");
        for index in 0..run.state().participants.len() {
            run.apply(Command::Initiative(index, Some(20 - index as i64)))
                .expect("an initiative");
        }
        run.apply(Command::Begin).expect("the fight begins");
    });
    // The Timeline takes the fight as it begins, then its end.
    shell.settle();
    shell.update_and_notify(|root| {
        let run = root.app.encounters.run_mut().expect("the fight");
        run.apply(Command::End("Party won".into()))
            .expect("the fight ends");
    });
    shell.update_and_notify(|root| {
        let campaign = root.app.campaigns.active_campaign().expect("a campaign");
        root.app.close_shown_run(&campaign);
    });
}

/// The encounter tile's rows as drawn: each row control's accessible name (`Read encounter:
/// Shrine of Cinders`), top to bottom, in the first encounter tile on screen.
fn encounter_rows(shell: &mut Shell, id: &str) -> Vec<String> {
    let tile = shell.expect_bounds(in_table(id, "tile Fights and groups"), "an encounter tile");
    let height = MIN_TARGET + Type::Small.line_px() + XS * 2.0;
    let mut rows: Vec<(Pixels, String)> = Vec::new();
    crate::gui::kit::probe::for_each_target(|name, bounds| {
        // A row control by its accessible name. Keep each occurrence in this tile.
        if name.starts_with("id:") || name.starts_with("tile ") {
            return;
        }
        // A row, not a link in it: the chosen row's ring takes a little of its height.
        let inside = tile.contains(&bounds.center()) && bounds.size.height < tile.size.height;
        if inside && bounds.size.height >= height * 0.75 {
            rows.push((bounds.origin.y, name.to_owned()));
        }
    });
    rows.sort_by(|a, b| a.0.partial_cmp(&b.0).expect("a place"));
    rows.into_iter().map(|(_, name)| name).collect()
}

/// The plan's own fights and groups still to come, by name, as the Sessions plan draws them.
fn plan_rows(shell: &mut Shell) -> Vec<String> {
    use crate::sessions::page::gpui_facade::PlanRow;
    shell.update(|root, _, _| {
        let index = root.app.lookup.index();
        crate::gui::pages::sessions::with_plan(root, |sessions, _, book, plan| {
            sessions
                .gv_plan(book, plan, index.as_deref())
                .rows
                .into_iter()
                .filter_map(|(row, _)| match row {
                    PlanRow::Fight(row) => Some(row.name),
                    PlanRow::Group(row) => Some(row.name),
                    PlanRow::Many(row) => Some(row.name),
                    _ => None,
                })
                .collect()
        })
        .expect("a plan")
    })
}

/// The Sessions plan's row for a line that names several files. `None`
/// when the plan draws that name as any other row.
fn plan_many(shell: &mut Shell, name: &str) -> Option<crate::sessions::page::gpui_facade::ManyRow> {
    use crate::sessions::page::gpui_facade::PlanRow;
    shell.update(|root, _, _| {
        let index = root.app.lookup.index();
        crate::gui::pages::sessions::with_plan(root, |sessions, _, book, plan| {
            sessions
                .gv_plan(book, plan, index.as_deref())
                .rows
                .into_iter()
                .find_map(|(row, _)| match row {
                    PlanRow::Many(row) if row.name == name => Some(Some(row)),
                    PlanRow::Fight(row) if row.name == name => Some(None),
                    PlanRow::Group(row) if row.name == name => Some(None),
                    _ => None,
                })
                .flatten()
        })
        .flatten()
    })
}

/// The name link of the encounter tile's row whose line's key starts with `key`
/// (`fight-<name>-`, `group-<name>-`), by its harness name.
fn link_of(key: &str) -> String {
    let start = "id:screen-row-link-";
    crate::gui::kit::probe::unique_name(|name| name.starts_with(start) && name.contains(key))
        .unwrap_or_else(|| panic!("the link {start}: {:?}", crate::gui::kit::probe::names()))
}

/// The rows' names without their act's word.
fn bare(rows: &[String]) -> Vec<String> {
    rows.iter()
        .filter(|row| !row.starts_with("Read last fight: "))
        .map(|row| match row.split_once(": ") {
            Some((name, many)) if many.ends_with("files match:") => name.to_owned(),
            Some((_, name)) => name.to_owned(),
            None => row.clone(),
        })
        .collect()
}

/// The planned fight `RUN`'s file (not a copy under `Old`), from the campaign's folder, and its
/// words.
fn planned_file(shell: &mut Shell) -> (String, String) {
    use crate::fixtures::RUN;
    let path = shell
        .update(|root, _, _| {
            crate::gui::pages::sessions::with_plan(root, |_, _, _, plan| {
                plan.fights
                    .iter()
                    .find(|fight| fight.name == RUN && !fight.path.contains("Old"))
                    .map(|fight| fight.path.clone())
            })
            .flatten()
        })
        .expect("the planned fight");
    let text = fs::read_to_string(shell.campaign().path.join(&path)).expect("the encounter");
    (path, text)
}

/// Whether the plan lists an encounter of the file `path` (from the campaign's folder).
fn plans_file(root: &crate::gui::SplatRoot, path: &str) -> bool {
    root.app
        .encounters
        .plan_fights()
        .iter()
        .any(|fight| fight.path == path)
}

/// The quick actions keep their words under the planned names at minimum width.
#[test]
fn encounter_actions_layout() {
    let views = crate::gui::harness::layout(
        "screen-fight-actions",
        Seed::Groups,
        |shell| {
            tonight(shell);
            add_to_plan(shell, &[crate::fixtures::RUN]);
            shell.click("DM screen");
            write_screen(
                shell,
                r#"{ "version": 1, "grids": [ { "id": "table", "name": "Table", "tiles": [
              { "id": "plan", "col": 0, "row": 0, "cols": 3, "rows": 5, "kind": "encounters" }
            ] } ] }"#,
            );
        },
        |shell| {
            let keys = row_ids(shell, "table", "plan");
            let kinds = keys
                .iter()
                .map(|key| key.split('-').next().unwrap())
                .collect::<Vec<_>>();
            assert_eq!(
                kinds,
                ["continue", "fight", "fight", "group", "group", "fight"],
                "the new fight stays after the two groups, and Continue stays first"
            );
            let tile = tile(shell, "Fights and groups");
            // The second copy of the same encounter can be below the fold.
            let resume_id = row_press(shell, "table", "plan", 1)
                .replace("screen-row-press-", "screen-row-act-");
            let resume = shell.expect_unclipped(&resume_id);
            assert!(
                crate::gui::kit::probe::find_all(&format!(
                    "Resume fight for {}",
                    crate::fixtures::RUN
                ))
                .contains(&resume)
            );
            let continue_fight = shell.expect_unclipped(&format!("Continue fight for {SHRINE}"));
            for (action, word) in [(resume, "Resume fight"), (continue_fight, "Continue fight")] {
                assert!(action.right() <= tile.right() - crate::gui::theme::SCROLL_BAR_WIDTH);
                assert!(crate::gui::kit::probe::find_all(word).contains(&action));
            }
            let link = link_of("continue-");
            let name = shell.expect_unclipped(&link);
            if continue_fight.left() < tile.left() + px(super::tiles::NAME_LEAST) {
                assert!(
                    continue_fight.top() >= name.bottom(),
                    "the action gets its own line"
                );
            } else {
                assert!(name.right() <= continue_fight.left());
            }
            (
                continue_fight.size.width,
                shell.expect_unclipped("screen-grid").size.height,
                continue_fight.left() - tile.left(),
            )
        },
    );
    assert!(views.minimum.1 < views.narrow.1);
    assert_eq!(
        views.minimum.0, views.desktop.0,
        "the label stays whole: {views:?}"
    );
    assert!(views.minimum.2 < px(super::tiles::NAME_LEAST));
    assert!(
        views.compact.2 < px(super::tiles::NAME_LEAST),
        "a compact fight row keeps the action below the name"
    );
    assert!(
        views.compact.2 < views.desktop.2 && views.compact.1 < views.desktop.1,
        "more room for names: {views:?}"
    );
    assert!(views.desktop.1 < views.tall.1);
    assert_eq!(views.desktop.0, views.full_4k.0, "the whole action fits");
}

/// The encounter tile (`Fights and groups`): the plan's fights and groups still to come, in the
/// plan's order, by the plan's own rules; `Continue fight` only on the fight played last; a
/// fight's button opens the Run page by the plan's act; a group joins the open run and stays here,
/// with the run's result and Undo in the shared footer; the empty state; the least and a tall
/// span (`screen-encounters__*` captures at each size).
#[test]
fn the_encounter_tile_lists_what_the_plan_has_left() {
    use crate::fixtures::{GROUP_GOBLINS, GROUP_LOST, GROUP_RIVALS, RUN};
    for window in SIZES {
        let suffix = dims(window);
        let mut shell = Shell::with_size(
            &sized("screen-encounters", window),
            Seed::Groups,
            size(px(window.0), px(window.1)),
        );
        tonight(&mut shell);
        shell.click("DM screen");
        // The fight played last may continue; the one before it may not; one of each fight is
        // still to come (the fixture's paused run of the first resumes, as in the plan), then
        // the groups, in the plan's order. A group's row opens Lookup.
        let rows = encounter_rows(&mut shell, "fights-and-groups");
        assert_eq!(
            rows,
            [
                format!("Read last fight: {SHRINE}"),
                format!("Read encounter: {RUN}"),
                format!("Read encounter: {SHRINE}"),
                format!("Read group: {GROUP_GOBLINS}"),
                format!("Read group: {GROUP_RIVALS}"),
            ],
            "the rows still to come"
        );
        assert_eq!(bare(&rows), plan_rows(&mut shell), "the plan's own rows");
        let words = painted(&mut shell);
        for name in [SHRINE, RUN, GROUP_GOBLINS, GROUP_RIVALS] {
            assert!(words.contains(name), "{name} shows in the tile: {words}");
        }
        // The result and the action are separate, including for the fight played last.
        assert!(
            words.contains("Party won · Round 1"),
            "the finished fight's row paints its result: {words}"
        );
        for action in [
            format!("Continue fight for {SHRINE}"),
            format!("Resume fight for {RUN}"),
            format!("Start fight for {SHRINE}"),
        ] {
            shell.expect_unclipped(&action);
        }
        if window != SIZES[0] {
            // A button exposes its printed label and its full accessible name separately.
            for word in ["Continue fight", "Start fight"] {
                assert_eq!(
                    shell.expect_unclipped(word),
                    shell.expect_unclipped(&format!("{word} for {SHRINE}")),
                    "{word} fits beside the name"
                );
            }
        }
        shell.capture(&format!("screen-encounters__01-rows__{suffix}"));
        if window == SIZES[1] {
            // A frame with no change works the rows out none.
            shell.display_frame(std::time::Duration::from_millis(16));
            crate::sessions::page::gpui_facade::COMING_WORK.set(0);
            shell.display_frame(std::time::Duration::from_millis(16));
            shell.display_frame(std::time::Duration::from_millis(16));
            assert_eq!(
                crate::sessions::page::gpui_facade::COMING_WORK.get(),
                0,
                "an unchanged frame does not work out the encounter tile's rows"
            );
        }
        // The keyboard: Alt+4 is the tile, Down its rows; the chosen row is the row with it.
        shell.press("alt-4");
        assert_eq!(
            focused_tile(&mut shell).as_deref(),
            Some("fights-and-groups")
        );
        shell.press("down down down down");
        assert_eq!(row_with_keyboard(&mut shell), Some(3), "Down moves by rows");
        // Read a group here. Only the explicit edit button opens the editor.
        shell.capture(&format!("screen-encounters__02-chosen-group__{suffix}"));
        shell.press("enter");
        assert_eq!(shell.page(), Page::Screen);
        assert_eq!(shell.lookup_entry_name().as_deref(), Some(GROUP_GOBLINS));
        shell.click(&format!("Edit group for {GROUP_GOBLINS}"));
        assert_eq!(shell.page(), Page::Sessions);
        assert!(shell.read_app(|app| app.encounters.group_open_in_plan()));
        shell.click_through(&["Back to the plan", "DM screen"]);
        shell.press("alt-4 down down down down");
        shell.press("up");
        assert_eq!(row_with_keyboard(&mut shell), Some(2), "Up moves back");
        shell.capture(&format!("screen-encounters__02-chosen-row__{suffix}"));
        shell.press("up up");
        assert_eq!(row_with_keyboard(&mut shell), Some(0));
        if window != SIZES[0] {
            assert_eq!(
                shell.expect_unclipped("Continue fight"),
                shell.expect_unclipped(&format!("Continue fight for {SHRINE}")),
                "the finished fight's row with the keyboard says its act"
            );
        }
        shell.press("down down");
        // The fight that may continue has its encounter's name as a link too: one click reads
        // the encounter in Lookup, here, and continues nothing.
        assert_eq!(shell.lookup_entry_name().as_deref(), Some(GROUP_GOBLINS));
        let link = link_of("continue-");
        shell.click(&link);
        assert_eq!(
            (
                shell.page(),
                shell.read_app(|app| app.encounters.run().is_none()),
                shell.lookup_entry_name().as_deref(),
            ),
            (Page::Screen, true, Some(SHRINE)),
            "the continue row's name reads its encounter in Lookup"
        );
        // Lookup reads another fight, so the next link's read is its own.
        shell.update_app(|app| {
            let id = app
                .encounters
                .plan_fights()
                .into_iter()
                .find(|fight| fight.name == RUN)
                .expect("the other fight")
                .id;
            app.lookup.open_id(id);
        });
        assert_eq!(shell.lookup_entry_name().as_deref(), Some(RUN));
        // A click on the second line of a fight reads it here and starts nothing.
        let row = shell.expect_unclipped(&format!("Read encounter: {SHRINE}"));
        // A narrow row puts the button below the detail. Aim just below
        // the name in both layouts, clear of the separate action.
        let name = link_of(&format!("fight-{}", SHRINE.to_lowercase()));
        let title = shell.expect_unclipped(&name);
        let detail = gpui::point(
            row.left() + crate::gui::theme::L,
            title.bottom() + Type::Small.line_px() / 2.,
        );
        let start = shell.expect_unclipped(&format!("Start fight for {SHRINE}"));
        assert!(
            row.contains(&detail) && !start.contains(&detail),
            "the encounter detail stays clear of Start fight"
        );
        shell.click_at(detail);
        assert_eq!(
            shell.page(),
            Page::Screen,
            "reading the fight detail stays on the DM screen"
        );
        assert!(shell.read_app(|app| app.encounters.run().is_none()));
        assert_eq!(shell.lookup_entry_name().as_deref(), Some(SHRINE));
        // One click on a fight's name reads it in Lookup, here: it starts nothing.
        let other = link_of(&format!("fight-{}", RUN.to_lowercase()));
        shell.click(&other);
        assert_eq!(shell.lookup_entry_name().as_deref(), Some(RUN));
        let link = link_of(&format!("fight-{}", SHRINE.to_lowercase()));
        shell.click(&link);
        assert_eq!(shell.page(), Page::Screen, "the page stays");
        assert!(
            shell.read_app(|app| app.encounters.run().is_none()),
            "a click on the name starts no fight"
        );
        assert_eq!(
            shell.lookup_entry_name().as_deref(),
            Some(SHRINE),
            "the Lookup tile reads it"
        );
        shell.press("alt-4 down down down");
        assert_eq!(
            row_with_keyboard(&mut shell),
            Some(2),
            "back on the fight's row"
        );
        // Tab past the link to the distinct Start fight button.
        shell.press("tab tab enter");
        assert_eq!(shell.page(), Page::Run, "Start fight opens the Run page");
        assert_eq!(
            shell.read_app(|app| app.encounters.run().map(|run| run.strip().name)),
            Some(SHRINE.to_owned()),
            "with that fight"
        );
        shell.click("DM screen");
        // While the run is open (in its setup, so not yet played): the fight played last and
        // the paused one are the plan's blocked acts, with the plan's words in hover, and do
        // nothing; the open fight's row opens it; a group's row adds it to the fight.
        let rows = encounter_rows(&mut shell, "fights-and-groups");
        assert_eq!(
            rows,
            [
                format!("Read last fight: {SHRINE}"),
                format!("Read encounter: {RUN}"),
                format!("Read encounter: {SHRINE}"),
                format!("Read group: {GROUP_GOBLINS}"),
                format!("Read group: {GROUP_RIVALS}"),
            ],
            "with a run open"
        );
        assert_eq!(bare(&rows), plan_rows(&mut shell), "the plan's own rows");
        shell.expect_unclipped(&format!("Back to setup for {SHRINE}"));
        shell.expect_unclipped(&format!("Add to fight now for {GROUP_GOBLINS}"));
        shell.expect_unclipped(&format!("Add to fight now for {GROUP_RIVALS}"));
        let blocked = shell
            .update(|root, _, _| {
                crate::gui::pages::sessions::with_plan(root, |_, _, _, plan| {
                    plan.blocked.map(str::to_owned)
                })
            })
            .flatten()
            .expect("the plan says why no fight can start");
        assert!(
            !painted(&mut shell).contains(&blocked),
            "no reason before Enter"
        );
        shell.press("alt-4 down tab tab enter");
        assert_eq!(
            shell.page(),
            Page::Screen,
            "a blocked Continue fight starts nothing"
        );
        assert!(
            painted(&mut shell).contains(&blocked),
            "Enter on the locked action says why, in the shared footer"
        );
        shell.capture(&format!("screen-encounters__03-blocked__{suffix}"));
        shell.press("alt-4 down down down down");
        assert_eq!(row_with_keyboard(&mut shell), Some(3));
        let before = shell.read_app(|app| {
            app.encounters
                .run()
                .map_or(0, |run| run.state().participants.len())
        });
        shell.press("tab tab enter");
        let after = shell.read_app(|app| {
            app.encounters
                .run()
                .map_or(0, |run| run.state().participants.len())
        });
        assert!(after > before, "the group joined the fight");
        assert!(
            !painted(&mut shell).contains(&blocked),
            "the next act ends the refusal"
        );
        assert_eq!(shell.page(), Page::Screen, "and the page stays");
        let added = format!("Added “{GROUP_GOBLINS}” to the fight.");
        assert!(
            painted(&mut shell).contains(&added),
            "the run's result in the shared footer"
        );
        let undo = crate::gui::kit::probe::unique_name(|name| {
            name.starts_with("Undo") && name.contains(GROUP_GOBLINS)
        })
        .unwrap_or_else(|| panic!("the add's Undo: {:?}", crate::gui::kit::probe::names()));
        result_at_footer(&mut shell, &undo);
        shell.capture(&format!("screen-encounters__04-added__{suffix}"));
        let in_fight = |shell: &mut Shell| {
            shell.read_app(|app| {
                app.encounters
                    .run()
                    .map_or(0, |run| run.state().participants.len())
            })
        };
        // A sync changes the run's file before Undo. The group stays in the fight and the
        // run's typed refusal appears in the shared footer.
        let run_file = shell
            .read_app(|app| {
                app.encounters
                    .run()
                    .and_then(|run| run.path().map(std::path::Path::to_path_buf))
            })
            .expect("the run's file");
        let saved = fs::read(&run_file).expect("the run's file reads");
        fs::write(&run_file, b"{\"changed\": \"by a sync tool\"}").expect("a sync writes");
        let with_group = in_fight(&mut shell);
        shell.click(&undo);
        assert_eq!(
            in_fight(&mut shell),
            with_group,
            "the refused Undo keeps the group"
        );
        assert!(
            painted(&mut shell)
                .contains("The run file changed on disk. Choose how to keep this run first."),
            "the shared footer says why the Undo did not happen"
        );
        assert_eq!(
            fs::read(&run_file).expect("the run's file reads"),
            b"{\"changed\": \"by a sync tool\"}",
            "the file keeps the sync's bytes"
        );
        fs::write(&run_file, &saved).expect("the sync is undone outside");
        shell.click(&undo);
        assert_eq!(
            in_fight(&mut shell),
            before,
            "the tile's Undo takes the group out of the fight"
        );
        assert!(!painted(&mut shell).contains(&added), "and its line goes");
        assert!(
            !painted(&mut shell).contains("Nothing was undone"),
            "the Undo, once the file is back, ends the refusal"
        );
        // An unrelated act in the run is its newest step, and its save is a later write of the
        // run's file: the add's line ends, and the run's own Undo of the later step does not
        // bring it back (its file changed since the add).
        shell.click(&format!("Add to fight now for {GROUP_GOBLINS}"));
        assert!(painted(&mut shell).contains(&added), "added again");
        let saved = fs::read(&run_file).unwrap();
        fs::write(&run_file, b"{\"changed\": \"again\"}").unwrap();
        shell.click(&undo);
        let refusal = "The run file changed on disk. Choose how to keep this run first.";
        assert!(
            painted(&mut shell).contains(refusal),
            "Undo was refused again"
        );
        fs::write(&run_file, saved).unwrap();
        shell.update_and_notify(|root| {
            let run = root.app.encounters.run_mut().expect("the run");
            run.apply(crate::encounter_run::Command::Initiative(0, Some(3)))
                .expect("an initiative");
        });
        assert!(
            !painted(&mut shell).contains(&added),
            "a later step in the run ends the add's line"
        );
        assert!(
            !painted(&mut shell).contains(refusal)
                && shell.read_app(|app| app.encounters.run().unwrap().undo_refused().is_none()),
            "a later step in the run ends the Undo refusal"
        );
        shell.update_and_notify(|root| {
            let run = root.app.encounters.run_mut().expect("the run");
            run.save().expect("the sync was undone");
            run.undo();
        });
        assert!(
            !painted(&mut shell).contains(&added),
            "the later step's save ended the add's line for good"
        );
        shell.update_and_notify(|root| root.app.encounters.run_mut().expect("the run").undo());
        assert_eq!(in_fight(&mut shell), before, "the run's Undo takes it out");
        // The keyboard is on a row by its plan line, not by its place: a change from outside
        // takes a line before it away, and Enter still acts on its own line.
        shell.press("alt-4 down down down down down");
        assert_eq!(
            row_with_keyboard(&mut shell),
            Some(4),
            "on the last group's row"
        );
        change_note_outside(&mut shell, |_, file| {
            file.replacen(&format!("[[{GROUP_GOBLINS}]]"), GROUP_GOBLINS, 1)
        });
        let rows = encounter_rows(&mut shell, "fights-and-groups");
        assert_eq!(
            bare(&rows),
            plan_rows(&mut shell),
            "the plan's own rows: {rows:?}"
        );
        assert_eq!(
            rows.last(),
            Some(&format!("Read group: {GROUP_RIVALS}")),
            "the line before it left: {rows:?}"
        );
        assert_eq!(
            row_with_keyboard(&mut shell),
            Some(3),
            "the keyboard follows its line"
        );
        shell.press("tab tab enter");
        let joined = format!("Added “{GROUP_RIVALS}” to the fight.");
        assert!(
            painted(&mut shell).contains(&joined),
            "Enter acts on the row's own line"
        );
        shell.update_and_notify(|root| root.app.encounters.run_mut().expect("the run").undo());
        assert_eq!(in_fight(&mut shell), before, "the run's Undo takes it out");
        // Its own line goes: the keyboard goes back to the tile, and Enter acts on nothing.
        change_note_outside(&mut shell, |_, file| {
            file.replacen(&format!("[[{GROUP_RIVALS}]]"), GROUP_RIVALS, 1)
        });
        let rows = encounter_rows(&mut shell, "fights-and-groups");
        assert_eq!(bare(&rows), plan_rows(&mut shell), "the plan's own rows");
        assert!(
            !rows.iter().any(|row| row.contains(GROUP_RIVALS)),
            "the unlinked group left: {rows:?}"
        );
        assert_eq!(
            row_with_keyboard(&mut shell),
            None,
            "no row has the keyboard"
        );
        assert_eq!(
            focused_tile(&mut shell).as_deref(),
            Some("fights-and-groups"),
            "the keyboard is back on the tile"
        );
        shell.press("enter");
        assert_eq!(in_fight(&mut shell), before, "Enter acts on nothing");
        assert_eq!(shell.page(), Page::Screen);
        // The least span and a tall one, side by side; a group planned again, by the plan's
        // own act.
        add_to_plan(&mut shell, &[GROUP_GOBLINS]);
        write_screen(
            &mut shell,
            r#"{ "version": 1, "grids": [ { "id": "table", "name": "Table", "tiles": [
  { "id": "least", "col": 0, "row": 0, "cols": 3, "rows": 2, "kind": "encounters" },
  { "id": "tall", "col": 4, "row": 0, "cols": 4, "rows": 10, "kind": "encounters" }
] } ] }"#,
        );
        for id in ["least", "tall"] {
            shell.expect_bounds(
                in_table(id, "tile Fights and groups"),
                "the tiles at their spans",
            );
        }
        shell.capture(&format!("screen-encounters__05-spans__{suffix}"));
        if window == SIZES[0] {
            let id = row_press(&mut shell, "table", "least", 0);
            let row = shell.expect_bounds(&id, "the finished fight in the smallest tile");
            let texts = shell.texts();
            assert!(
                texts
                    .iter()
                    .any(|(text, bounds)| text.contains("Party won")
                        && row.contains(&bounds.center()))
            );
            let action = id.replace("screen-row-press-", "screen-row-act-");
            let button = shell.expect_unclipped(&action);
            assert!(row.contains(&button.center()));
            assert!(
                crate::gui::kit::probe::find_all("Continue fight").contains(&button),
                "the blocked action still says what it does"
            );
            assert!(button.right() <= row.right());
        }
        shell.press("alt-1");
        assert_eq!(focused_tile(&mut shell).as_deref(), Some("least"));
        shell.press("down down down down");
        assert_eq!(row_with_keyboard(&mut shell), Some(3), "on the group's row");
        shell.capture(&format!("screen-encounters__05-least-chosen__{suffix}"));
        shell.press("tab tab enter");
        assert!(
            painted(&mut shell).contains(&added),
            "the add's line, in the least span"
        );
        // The footer's line took room from the rows: the row with the keyboard comes back whole
        // into the rows' view, above the footer.
        let pressed = crate::gui::kit::probe::unique_name(|name| {
            name.starts_with("id:screen-row-press-table-5:least-view-group-")
        })
        .expect("the group's row in the least span");
        let (row, view) = crate::gui::kit::probe::find_in_view(&pressed).expect("its bounds");
        assert!(
            row.top() >= view.top() && row.bottom() <= view.bottom(),
            "the row with the keyboard is whole in the rows' view after the footer came: \
             {row:?} {view:?}"
        );
        shell.capture(&format!("screen-encounters__05-least-added__{suffix}"));
        shell.update_and_notify(|root| root.app.encounters.run_mut().expect("the run").undo());
        assert_eq!(in_fight(&mut shell), before, "the run's Undo takes it out");
        // A second encounter of the same name, in another folder: its plan line names two
        // files, which its row names, and it acts on neither.
        let (path, text) = planned_file(&mut shell);
        let old = std::path::Path::new(&path)
            .parent()
            .expect("its folder")
            .join("Old");
        fs::create_dir_all(shell.campaign().path.join(&old)).expect("another folder");
        let id = text
            .lines()
            .find_map(|line| line.strip_prefix("splat_id: "))
            .expect("its id")
            .to_owned();
        let other = uuid::Uuid::from_u128(0x5eed_0004).to_string();
        let second = old.join(format!("{RUN}.md")).to_string_lossy().into_owned();
        shell.outside_change_of(&second, text.replace(&id, &other).as_bytes(), {
            let second = second.clone();
            move |root| plans_file(root, &second)
        });
        let rows = encounter_rows(&mut shell, "tall");
        assert!(
            rows.contains(&format!("{RUN}: 2 files match:")),
            "the line names two files: {rows:?}"
        );
        assert_eq!(bare(&rows), plan_rows(&mut shell), "the plan's own rows");
        let words = painted(&mut shell);
        assert!(
            words.contains("2 files match:") && !words.contains("Resume"),
            "the row names the files and has no act: {words}"
        );
        shell.capture(&format!("screen-encounters__06-two-files__{suffix}"));
        // A sync copy with the same id, in the same folder, renamed: the same two-files state,
        // on the tile and in the plan. The copy from the step before goes first.
        let (path, text) = planned_file(&mut shell);
        let folder = std::path::Path::new(&path).parent().expect("its folder");
        fs::remove_dir_all(shell.campaign().path.join(folder).join("Old"))
            .expect("the other folder goes");
        // The DM renamed the copy: the line finds it by its id, not by its name.
        let copy = folder
            .join(format!("{RUN} (conflict).md"))
            .to_string_lossy()
            .into_owned();
        shell.outside_change_of(
            &copy,
            text.replace(
                &format!("splat_name: {RUN}\n"),
                &format!("splat_name: {RUN} at the ford\n"),
            )
            .as_bytes(),
            {
                let copy = copy.clone();
                move |root| {
                    plans_file(root, &copy)
                        && !root
                            .app
                            .encounters
                            .plan_fights()
                            .iter()
                            .any(|fight| fight.path.contains("Old"))
                }
            },
        );
        let rows = encounter_rows(&mut shell, "tall");
        assert!(
            rows.contains(&format!("{RUN}: 2 files match:")),
            "the same id in two files: {rows:?}"
        );
        assert_eq!(bare(&rows), plan_rows(&mut shell), "the plan's own rows");
        // The Sessions plan draws the same line as the two-files row, with both files: no
        // fight's row, so no Start fight.
        let row = plan_many(&mut shell, RUN).expect("the plan's two-files row");
        let paths = row.paths;
        assert_eq!(paths.len(), 2, "both files: {paths:?}");
        assert!(
            paths
                .iter()
                .any(|path| path.ends_with(&format!("{RUN} (conflict).md")))
                && paths
                    .iter()
                    .any(|path| path.ends_with(&format!("{RUN}.md"))),
            "the copy and the first file: {paths:?}"
        );
        shell.press("alt-1 down down");
        assert_eq!(
            row_with_keyboard(&mut shell),
            Some(1),
            "on the two-files row"
        );
        shell.capture(&format!("screen-encounters__06-two-files-chosen__{suffix}"));
        shell.expect_bounds(
            in_table("least", &format!("Open Session for {RUN}")),
            "the tile opens the conflicting plan",
        );
        // Its removal edits only the session note, so the open fight, which holds a fight's
        // start, does not hold it: on the Sessions plan, the line goes.
        assert!(
            shell.read_app(|app| app.encounters.run().is_some()),
            "a fight is open"
        );
        shell.press("enter");
        assert_eq!(shell.page(), Page::Sessions);
        assert!(shell.read_app(|app| app.sessions.agenda_open()));
        // The played fight has the same name. Use the conflicting plan line's own menu.
        shell.click(Query::under(
            format!("plan-menu-button-many-false-{}", row.position),
            &format!("More actions for {RUN}"),
        ));
        shell.click(Query::menu("Remove from plan"));
        assert!(
            plan_many(&mut shell, RUN).is_none(),
            "Remove from plan takes the two-files fight line out while a fight is open"
        );
        shell.click("DM screen");
        // With nothing left, the empty state.
        // The open fight begins: it is played now, the fight played last, and open, so no
        // other fight continues. With no plan line left, nothing is still to come.
        shell.update_and_notify(|root| {
            let run = root.app.encounters.run_mut().expect("the run");
            for index in 0..run.state().participants.len() {
                run.apply(crate::encounter_run::Command::Initiative(
                    index,
                    Some(20 - index as i64),
                ))
                .expect("an initiative");
            }
            run.apply(crate::encounter_run::Command::Begin)
                .expect("the fight begins");
        });
        change_note_outside(&mut shell, |_, file| {
            file.replace("[[", "").replace("]]", "")
        });
        assert_eq!(encounter_rows(&mut shell, "tall"), Vec::<String>::new());
        assert!(plan_rows(&mut shell).is_empty(), "nor in the plan");
        assert!(
            words_in(&mut shell, "tall").contains("No upcoming fights or groups."),
            "an empty plan need not imply earlier fights"
        );
        shell.expect_unclipped(in_table("least", "Open Session"));
        shell.capture(&format!("screen-encounters__07-empty__{suffix}"));
        // A long name at the default span: cut with its end mark, inside the tile, and no
        // narrower than its least width.
        const LONG: &str = "The Long Watch at the Flooded Lantern Market Beneath the Old Quarter \
                            of the Harbour Town";
        shell.update_and_notify(|root| {
            let campaign = root.app.campaigns.active_campaign().expect("a campaign");
            let modules = root.app.campaigns.modules().to_vec();
            let file = root
                .app
                .encounters
                .plan_fights()
                .into_iter()
                .find(|fight| fight.name == SHRINE)
                .map(|fight| campaign.path.join(&fight.path))
                .expect("an encounter file");
            let text = fs::read_to_string(&file).expect("the encounter");
            let id = text
                .lines()
                .find_map(|line| line.strip_prefix("splat_id: "))
                .expect("its id")
                .to_owned();
            let other = uuid::Uuid::from_u128(0x5eed_0005).to_string();
            fs::write(
                file.with_file_name(format!("{LONG}.md")),
                text.replace(&id, &other).replace(SHRINE, LONG),
            )
            .expect("the long encounter");
            root.app.encounters.refresh_now(&campaign, &modules);
            root.app.sessions.add_to_plan(LONG);
        });
        write_screen(
            &mut shell,
            r#"{ "version": 1, "grids": [ { "id": "table", "name": "Table", "tiles": [
  { "id": "fights-and-groups", "col": 0, "row": 0, "cols": 4, "rows": 4, "kind": "encounters" }
] } ] }"#,
        );
        let rows = encounter_rows(&mut shell, "fights-and-groups");
        assert_eq!(
            bare(&rows),
            [LONG.to_owned()],
            "the long name's row: {rows:?}"
        );
        let tile = shell.expect_bounds("tile Fights and groups", "the tile");
        let name = shell
            .text_bounds(|words| words == LONG)
            .expect("the long name is drawn");
        assert!(
            name.right() <= tile.right() && name.size.width >= px(super::tiles::NAME_LEAST),
            "the name is cut inside the tile at its least width or more: {name:?} {tile:?}"
        );
        // The link as laid out, not its seen part: the tile's clip hides a name that runs past
        // the tile's edge, and that name pushes the row's act out of the tile.
        let link = link_of(&format!("fight-{}", LONG.to_lowercase()));
        let link = shell.bounds(&link).expect("the long name's link");
        assert!(
            link.right() <= tile.right() && link.size.height < Type::Body.line_px() * 2.0,
            "the linked name is cut on one line inside the tile (a row has one height): \
             {link:?} {tile:?}"
        );
        shell.capture(&format!("screen-encounters__08-long-name__{suffix}"));
        // A refusal is its tile's own: it ends with the grid it was said in and in Arrange,
        // and is never said in the page's footer.
        let refuse = |shell: &mut Shell| {
            shell.press("alt-1 down tab tab enter");
            assert!(
                painted(shell).contains(&blocked),
                "the held Start fight says why in its tile"
            );
        };
        refuse(&mut shell);
        write_screen(
            &mut shell,
            r#"{ "version": 1, "grids": [ { "id": "table", "name": "Table", "tiles": [
  { "id": "fights-and-groups", "col": 0, "row": 0, "cols": 4, "rows": 4, "kind": "encounters" }
] }, { "id": "party", "name": "Party", "tiles": [
  { "id": "party", "col": 0, "row": 0, "cols": 4, "rows": 3, "kind": "party" }
] } ] }"#,
        );
        assert!(
            painted(&mut shell).contains(&blocked),
            "a read of the same grid keeps it"
        );
        shell.press("ctrl-pagedown");
        assert_eq!(grid_shown(&mut shell), "Party");
        assert!(
            !painted(&mut shell).contains(&blocked),
            "not on another grid, nor in the page's footer"
        );
        shell.press("ctrl-pageup");
        assert_eq!(grid_shown(&mut shell), "Table");
        assert!(
            !painted(&mut shell).contains(&blocked),
            "back on its grid, the refusal is over"
        );
        refuse(&mut shell);
        shell.click("Arrange");
        assert!(
            !painted(&mut shell).contains(&blocked),
            "Arrange ends it, and the page's footer does not take it"
        );
        shell.click("Done");
        assert!(
            !painted(&mut shell).contains(&blocked),
            "back in Play, the refusal is over"
        );
        // A name that an encounter and a group share: the line names both files, on the tile
        // and in the plan, and acts on neither.
        let groups = std::path::Path::new("Encounter Groups");
        let text = fs::read_to_string(
            shell
                .campaign()
                .path
                .join(groups.join(format!("{GROUP_GOBLINS}.md"))),
        )
        .expect("the group");
        let id = text
            .lines()
            .find_map(|line| line.strip_prefix("splat_id: "))
            .expect("its id")
            .to_owned();
        let other = uuid::Uuid::from_u128(0x5eed_0006).to_string();
        shell.outside_change_of(
            &groups.join(format!("{LONG}.md")).to_string_lossy(),
            text.replace(&id, &other)
                .replace(GROUP_GOBLINS, LONG)
                .as_bytes(),
            |root| {
                root.app
                    .encounters
                    .plan_groups()
                    .iter()
                    .any(|group| group.name == LONG)
            },
        );
        let rows = encounter_rows(&mut shell, "fights-and-groups");
        assert_eq!(
            rows,
            [format!("{LONG}: 2 files match:")],
            "an encounter and a group of one name"
        );
        assert_eq!(bare(&rows), plan_rows(&mut shell), "the plan's own rows");
        let paths = plan_many(&mut shell, LONG)
            .expect("the plan's two-files row")
            .paths;
        assert!(
            paths.len() == 2
                && paths
                    .iter()
                    .any(|path| path.starts_with("Encounter Groups/")),
            "the encounter and the group: {paths:?}"
        );
        shell.capture(&format!("screen-encounters__09-fight-and-group__{suffix}"));
        // #1021: a sync conflict's copy of a group, renamed, with the group's id, and made the
        // group of one encounter (the long one): the group's line names both files, on the
        // tile and in the plan, and acts on neither. The copy that belongs to an encounter is
        // one of the two files the id names, not a file the plan may leave out.
        add_to_plan(&mut shell, &[GROUP_GOBLINS]);
        assert!(
            bare(&encounter_rows(&mut shell, "fights-and-groups"))
                .contains(&GROUP_GOBLINS.to_owned()),
            "one group file: its own row"
        );
        let copy = groups
            .join(format!("{GROUP_GOBLINS} (conflict).md"))
            .to_string_lossy()
            .into_owned();
        // The copy in the form Splat writes, with the group's id, for the long encounter.
        let copied = splat::content::formats::fixture(
            &copy,
            &format!(
                "splat_id: {id}\nsplat_kind: encounter_group\nsplat_name: {GROUP_GOBLINS} at the \
                 ford\nsplat_encounter_group:\n  side: enemies\n  encounter: {{id: {}}}\n  \
                 members:\n  - creature: {{key: 'dnd2024:creatures/goblin_warrior'}}\n    count: 3\n",
                uuid::Uuid::from_u128(0x5eed_0005)
            ),
            "",
        )
        .expect("the copy's text");
        assert!(
            copied.contains("splat_encounter"),
            "the copy is one encounter's"
        );
        shell.outside_change_of(
            &copy,
            copied.as_bytes(),
            // The campaign's groups lost the group that two files now claim.
            |root| {
                !root
                    .app
                    .encounters
                    .plan_groups()
                    .iter()
                    .any(|group| group.name == GROUP_GOBLINS && group.problem.is_none())
            },
        );
        let rows = encounter_rows(&mut shell, "fights-and-groups");
        assert!(
            rows.contains(&format!("{GROUP_GOBLINS}: 2 files match:")),
            "the same group id in two files: {rows:?}"
        );
        assert_eq!(bare(&rows), plan_rows(&mut shell), "the plan's own rows");
        let paths = plan_many(&mut shell, GROUP_GOBLINS)
            .expect("the plan's two-files row")
            .paths;
        assert!(
            paths.len() == 2
                && paths
                    .iter()
                    .any(|path| path.ends_with(&format!("{GROUP_GOBLINS} (conflict).md")))
                && paths
                    .iter()
                    .any(|path| path.ends_with(&format!("{GROUP_GOBLINS}.md"))),
            "the copy and the first file: {paths:?}"
        );
        shell.capture(&format!("screen-encounters__09b-two-group-files__{suffix}"));
        // #1021: the tile reads the played session's plan by itself. An older session that the
        // DM chose on the Sessions page stays chosen, with its scene's result and Undo (which a
        // select ends), while the DM screen shows tonight's rows.
        let played = shell.selected_session();
        let tonight = session_file(&mut shell);
        let older = uuid::Uuid::from_u128(0x5eed_0007);
        fs::write(
            session_file(&mut shell).with_file_name("Session 0.md"),
            format!(
                "---\nsession_id: {older}\nsession_number: 0\nsession_title: The Old Road\n\
                 session_date: 2025-12-01\n---\n\nNotes.\n"
            ),
        )
        .expect("an older session's note");
        shell.update_and_notify(|root| {
            root.app.sessions.scan_folder_now();
            root.app.sessions.check_disk_now();
        });
        shell.click("Session");
        shell.choose_menu("Left panel view", "All sessions");
        shell.click(&format!("id:session-row-{older}"));
        shell.expect_unclipped("Add a scene");
        // Scene is a button of the plan's Add strip; its field opens with the keyboard.
        shell.click_through(&["Add a scene", "Plan a scene: words, a person or a place"]);
        shell.type_text("Meet the ferryman");
        shell.press("enter");
        let chosen = |shell: &mut Shell| {
            (
                shell.selected_session(),
                shell.has_target("Undo add scene “Meet the ferryman”"),
            )
        };
        assert_eq!(
            chosen(&mut shell),
            (Some(older), true),
            "the older session's scene"
        );
        shell.click("DM screen");
        assert_eq!(
            encounter_rows(&mut shell, "fights-and-groups"),
            rows,
            "the tile shows the played session's plan"
        );
        assert_eq!(
            shell.selected_session(),
            Some(older),
            "the DM screen changes no selection"
        );
        shell.click("Session");
        assert_eq!(
            chosen(&mut shell),
            (Some(older), true),
            "back on Sessions: the older session, with its result and Undo"
        );
        // A frame with no change, while another session is chosen, searches no list of notes
        // and reads no note.
        shell.click("DM screen");
        let quiet = |shell: &mut Shell| {
            shell.display_frame(std::time::Duration::from_millis(16));
            crate::sessions::page::gpui_facade::COMING_WORK.set(0);
            shell.display_frame(std::time::Duration::from_millis(16));
            shell.display_frame(std::time::Duration::from_millis(16));
            crate::sessions::page::gpui_facade::COMING_WORK.get()
        };
        assert_eq!(
            quiet(&mut shell),
            0,
            "an unchanged frame reads the played note none"
        );
        // A sync leaves a second file of tonight's note: the tile names both files and offers
        // no act, and the old rows do not stay as if they were tonight's.
        let rescan = |shell: &mut Shell| {
            shell.update_and_notify(|root| {
                root.app.sessions.scan_folder_now();
                root.app.sessions.check_disk_now();
            });
        };
        let second = tonight.with_file_name("Tonight (conflict).md");
        fs::copy(&tonight, &second).expect("a second file of tonight's note");
        rescan(&mut shell);
        assert!(
            encounter_rows(&mut shell, "fights-and-groups").is_empty()
                && painted(&mut shell).contains("Two files claim this session’s note: ")
                && painted(&mut shell).contains(" and Sessions/Tonight (conflict).md."),
            "two files of tonight's note: {}",
            painted(&mut shell)
        );
        let warning = crate::gui::kit::probe::unique_name(|name| {
            name.starts_with("Warning: Two files claim this session’s note:")
        })
        .expect("the encounter tile marks the conflicting files");
        assert!(
            painted_in(&mut shell, "Fights and groups").contains("keep one copy in the campaign")
        );
        shell.capture(&format!("screen-encounters__09c-two-note-files__{suffix}"));
        fs::remove_file(&second).expect("the second file goes");
        rescan(&mut shell);
        assert_eq!(
            encounter_rows(&mut shell, "fights-and-groups"),
            rows,
            "one file again: tonight's rows"
        );
        shell.expect_no_target(&warning, "the files no longer conflict");
        // Tonight's plan changes on Sessions and is saved; with the older session chosen again,
        // the tile reads the new plan, not the one it read before.
        shell.update_and_notify(|root| {
            root.app.sessions.select(played);
            root.app.sessions.add_to_plan(GROUP_LOST);
            root.app.sessions.flush();
            root.app.sessions.select(Some(older));
        });
        assert!(
            bare(&encounter_rows(&mut shell, "fights-and-groups")).contains(&GROUP_LOST.to_owned()),
            "the tile reads tonight's plan as saved: {:?}",
            encounter_rows(&mut shell, "fights-and-groups")
        );
        shell.update_and_notify(|root| root.app.sessions.select(played));
        // Leave the plan closed. Edit group must still open its editor from the draft.
        shell.click_through(&["Session", "Plan", "DM screen"]);
        // Reading the group in Lookup is safe even when a draft prevents editing it.
        add_to_plan(&mut shell, &[GROUP_RIVALS]);
        let group = format!("group-{}", GROUP_RIVALS.to_lowercase());
        let link = link_of(&group);
        shell.click(&link);
        assert_eq!(shell.page(), Page::Screen);
        assert_eq!(shell.lookup_entry_name().as_deref(), Some(GROUP_RIVALS));
        shell.press("escape");
        let row = format!("Read group: {GROUP_RIVALS}");
        shell.right_click(&row);
        shell.expect_unclipped("Edit group");
        shell.capture(&format!("screen-encounters__09d-group-menu__{suffix}"));
        shell.click("Edit group");
        assert_eq!(
            shell.page(),
            Page::Sessions,
            "the Sessions page shows the group"
        );
        assert!(
            shell.read_app(|app| app.encounters.group_open_in_plan()),
            "with the group's editor open"
        );
        shell.expect_unclipped("Back to the plan");
        shell.update_and_notify(|root| {
            let _ = root.app.encounters.new_group_in_plan();
        });
        let reason = shell
            .read_app(|app| app.encounters.plan_group_blocked())
            .expect("an unsaved group blocks another");
        shell.click("DM screen");
        let link = link_of(&group);
        shell.click(&link);
        assert_eq!(shell.page(), Page::Screen);
        assert_eq!(shell.lookup_entry_name().as_deref(), Some(GROUP_RIVALS));
        shell.press("escape");
        shell.right_click(&row);
        shell.click("Edit group");
        assert_eq!(
            shell.page(),
            Page::Screen,
            "a refused edit keeps the DM screen"
        );
        assert!(
            footer_words(&mut shell).contains(reason),
            "the reason is in the shared footer"
        );
        shell.capture(&format!("screen-encounters__10-group-refused__{suffix}"));
    }
}

/// The Lookup tile is the window's one Lookup, in the grid in place of the side panel, at each
/// size: Ctrl+K and the rail's `Lookup` give it the keyboard with its search selected and open no
/// panel; typed words find and open an entry in it; Ctrl+T shows Trackers in it and goes back;
/// Alt+Left is Lookup's Back; Escape does not close it; an entry opened from a link anywhere
/// opens in it, and the side panel stays closed.
#[test]
fn the_lookup_tile_is_the_windows_lookup() {
    use crate::lookup::Place;
    for window in SIZES {
        let suffix = dims(window);
        let mut shell = at(&sized("screen-lookup", window), window);
        playing(&mut shell);
        shell.expect_index();
        let (party, look) = (tile(&mut shell, "Party"), tile(&mut shell, "Lookup"));
        assert!(apart(party, look), "{party:?} {look:?}");
        // The field's probe fills the inside of its border. Compare its outer edge.
        assert_eq!(
            shell.expect_unclipped(crate::lookup::SEARCH_NAME).left()
                - crate::gui::theme::HAIRLINE_WIDTH,
            look.left(),
            "Lookup's search starts at the tile's text edge"
        );
        assert_eq!(
            lookup_place(&mut shell),
            Place::Tile,
            "the built-in grid has it"
        );
        assert!(!side_panel(&mut shell), "no side panel beside its grid");
        let help = painted(&mut shell);
        assert!(
            help.contains(crate::lookup::SEARCH_HELP) && !help.contains("Escape"),
            "the tile's help says what Lookup finds, and not that Escape closes it"
        );
        let plan = painted_in(&mut shell, "Fights and groups");
        assert!(
            plan.contains("No session note is being played")
                && !plan.contains(super::tiles::NOTHING_LEFT),
            "a fight is open without a session note: {plan}"
        );
        for title in ["Current section", "What happened", "Fights and groups"] {
            let words = painted_in(&mut shell, title);
            assert!(
                words.contains("No session note is being played") && words.contains("Open Session"),
                "{title} explains why it is empty and how to start: {words}"
            );
        }
        shell.capture(&format!("screen-lookup__01-empty__{suffix}"));
        shell.click(in_table("what-happened", "Open Session"));
        assert_eq!(shell.page(), Page::Sessions);
        shell.click("DM screen");
        shell.press("ctrl-k");
        assert_eq!(
            focused_tile(&mut shell).as_deref(),
            Some("lookup"),
            "Ctrl+K gives the tile the keyboard"
        );
        assert!(!side_panel(&mut shell), "Ctrl+K opens no panel");
        assert!(!shell.lookup_open(), "nor marks one open");
        // The short creation actions stand S apart even in the half-window tile.
        shell.type_text("Zzyzzq");
        let npc = shell.expect_bounds("New NPC “Zzyzzq”", "New NPC");
        let location = shell.expect_bounds("New location “Zzyzzq”", "New location");
        assert_eq!(location.top(), npc.top());
        assert_eq!(location.left(), npc.right() + crate::gui::theme::S);
        shell.press("ctrl-a");
        shell.type_text("goblin");
        assert_eq!(
            shell.lookup_query(),
            "goblin",
            "the typed words are Lookup's search"
        );
        let goblin = shell
            .lookup_entry_name()
            .expect("the best match opens in the tile");
        assert_eq!(lookup_place(&mut shell), Place::Tile);
        crate::gui::pages::reader::entry::assert_quiet_frame(&mut shell, "the Lookup tile");
        shell.expect_no_target(
            "id:lookup-new-0",
            "matching notes take priority over creation",
        );
        shell.capture(&format!("screen-lookup__02-entry-focused__{suffix}"));
        // A second entry gives the tile its own Back and Forward.
        let other = shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            index
                .items
                .iter()
                .find(|item| item.entry.kind == "creature" && item.entry.name != goblin)
                .map(|item| item.entry.id)
                .unwrap()
        });
        shell.update_app(|app| app.lookup.open_id(other));
        shell.capture(&format!("screen-lookup__02-back__{suffix}"));
        let arrows = |shell: &mut Shell| {
            ["id:lookup-tile-back", "id:lookup-tile-forward"].map(|id| shell.expect_unclipped(id))
        };
        let slots = arrows(&mut shell);
        shell.click("id:lookup-tile-back");
        assert_eq!(slots, arrows(&mut shell));
        assert_eq!(
            shell.lookup_entry_name().as_deref(),
            Some(goblin.as_str()),
            "the tile's Back goes back to the first entry"
        );
        shell.expect_unclipped("id:lookup-tile-forward");
        shell.click("id:lookup-tile-forward");
        assert_eq!(shell.read_app(|app| app.lookup.current_id()), Some(other));
        shell.click("id:lookup-tile-back");
        // Ctrl+T shows Trackers in the tile. Both the rail and Ctrl+K return to Lookup.
        shell.press("ctrl-t");
        assert!(shell.trackers_open());
        shell.capture(&format!("screen-lookup__03-trackers__{suffix}"));
        shell.expect_no_target("Lookup (open)", "only Trackers is showing in the tile");
        shell.click("id:nav-lookup");
        assert!(!shell.trackers_open());
        assert_eq!(shell.lookup_entry_name().as_deref(), Some(goblin.as_str()));
        shell.click("id:nav-trackers");
        assert!(shell.trackers_open());
        shell.press("ctrl-k");
        assert!(
            !shell.trackers_open(),
            "Ctrl+K shows Lookup before any typing"
        );
        shell.type_text("wolf");
        assert_eq!(
            shell.read_app(|app| (app.lookup.query().to_owned(), app.lookup.on_trackers())),
            ("wolf".to_owned(), false),
            "Ctrl+K above Trackers reaches the search field"
        );
        if window != SIZES[1] {
            continue;
        }
        // Ctrl+K again: the words are selected, so typing replaces them.
        shell.press("f6 ctrl-k");
        assert_eq!(focused_tile(&mut shell).as_deref(), Some("lookup"));
        shell.type_text("minion");
        assert_eq!(shell.lookup_query(), "minion", "Ctrl+K selects the search");
        let wolf = shell.lookup_entry_name().expect("another entry");
        assert_ne!(wolf, goblin);
        // A link opens another entry: one step on Back's trail (one search is one step).
        shell.update_app(|app| {
            let index = app.lookup.index().expect("the index");
            let at = index
                .items
                .iter()
                .position(|item| item.entry.name == "Ashfall")
                .expect("the spell");
            app.lookup.open_position(at);
        });
        assert_eq!(shell.lookup_entry_name().as_deref(), Some("Ashfall"));
        // The tile itself has the keyboard (the field keeps Alt+Left for its words).
        shell.press("alt-3");
        assert_eq!(focused_tile(&mut shell).as_deref(), Some("lookup"));
        shell.press("alt-left");
        assert_eq!(
            shell.lookup_entry_name().as_deref(),
            Some(wolf.as_str()),
            "Alt+Left is Lookup's Back in the tile"
        );
        // The mouse's Forward over the tile's title line is Lookup's too; the window stays.
        let page = shell.page();
        shell.button_at(
            gpui::point(look.left() + gpui::px(40.0), look.top() + gpui::px(12.0)),
            gpui::MouseButton::Navigate(gpui::NavigationDirection::Forward),
            gpui::Modifiers::default(),
        );
        assert_eq!(
            shell.lookup_entry_name().as_deref(),
            Some("Ashfall"),
            "the side button over the tile steps Lookup"
        );
        assert_eq!(shell.page(), page, "not the window");
        shell.button_at(
            gpui::point(look.left() + gpui::px(40.0), look.top() + gpui::px(12.0)),
            gpui::MouseButton::Navigate(gpui::NavigationDirection::Back),
            gpui::Modifiers::default(),
        );
        assert_eq!(
            shell.lookup_entry_name().as_deref(),
            Some(wolf.as_str()),
            "mouse Back in the tile"
        );
        assert_eq!(shell.page(), page);
        // Ctrl+T shows Trackers in the tile, and again goes back; no panel opens.
        shell.press("ctrl-t");
        assert!(shell.trackers_open(), "Trackers in the tile");
        assert_eq!(lookup_place(&mut shell), Place::Tile);
        assert!(!side_panel(&mut shell), "Ctrl+T opens no panel");
        assert!(
            painted(&mut shell)
                .replace('\u{200a}', "")
                .contains("TRACKERS"),
            "the tile title shows Trackers"
        );
        shell.press("ctrl-t");
        assert!(!shell.trackers_open(), "back");
        assert_eq!(shell.lookup_entry_name().as_deref(), Some(wolf.as_str()));
        assert_eq!(
            shell.lookup_query(),
            "minion",
            "Back kept the search with the reference"
        );
        // Escape does not close a tile.
        shell.press("escape");
        assert_eq!(
            lookup_place(&mut shell),
            Place::Tile,
            "Escape leaves the tile"
        );
        // The rail's Lookup is Ctrl+K here.
        shell.press("f6");
        shell.click("id:nav-lookup");
        assert_eq!(
            focused_tile(&mut shell).as_deref(),
            Some("lookup"),
            "the rail's Lookup gives the tile the keyboard"
        );
        assert!(!side_panel(&mut shell), "the rail's Lookup opens no panel");
        // A link anywhere opens its entry through Lookup: here, in the tile.
        let id = shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            index
                .items
                .iter()
                .find(|item| item.entry.kind == "creature" && item.entry.name != goblin)
                .map(|item| (item.entry.id, item.entry.name.clone()))
                .unwrap()
        });
        shell.update_app(|app| app.lookup.open_id(id.0));
        assert_eq!(
            shell.lookup_entry_name(),
            Some(id.1.clone()),
            "it opens in the tile"
        );
        assert!(!side_panel(&mut shell), "and no panel opens");
        assert!(!shell.lookup_open());
        // Arrange shows the selected entry without the live host or its shortcuts.
        shell.click("Arrange");
        assert_eq!(lookup_place(&mut shell), Place::Arranged);
        assert!(painted_in(&mut shell, "Lookup").contains(&id.1));
        shell.expect_no_target("id:lookup-tile-back", "the preview has no live Back");
        shell.press("ctrl-k");
        shell.expect_unclipped("Done and open Lookup");
        shell.press("ctrl-t delete");
        shell.expect_unclipped("Done and open Trackers");
        assert_ne!(
            focused_tile(&mut shell).as_deref(),
            Some("lookup"),
            "Ctrl+K in Arrange"
        );
        assert!(!shell.trackers_open(), "Ctrl+T in Arrange");
        assert!(!side_panel(&mut shell), "no panel in Arrange");
        assert_eq!(lookup_place(&mut shell), Place::Arranged, "the tile stays");
        // Back in Play, nothing of them happened: no Trackers, the same entry.
        shell.click("Done");
        assert_eq!(lookup_place(&mut shell), Place::Tile);
        assert!(
            !shell.trackers_open(),
            "Ctrl+T in Arrange showed no Trackers"
        );
        shell.click("Arrange");
        shell.press("ctrl-t");
        shell.click("Done and open Trackers");
        assert!(shell.trackers_open() && !arranging(&mut shell));
    }
}

/// Lookup keeps its search, its history and its entry across a change of grid and of page: on a
/// grid without the tile it is the side panel (Ctrl+K opens it, moves into it and closes it); on
/// the grid with the tile the panel does not show, and comes back on the other grid as the DM
/// left it.
#[test]
fn lookup_follows_the_grid_and_the_page() {
    use crate::lookup::Place;
    let mut shell = playing_screen("screen-lookup-grids", SIZES[1], LOOKUP_GRIDS);
    shell.expect_index();
    shell.press("ctrl-k");
    shell.type_text("goblin");
    let goblin = shell.lookup_entry_name().expect("an entry");
    shell.press("ctrl-2");
    assert_eq!(grid_shown(&mut shell), "Notes");
    assert_eq!(lookup_place(&mut shell), Place::Closed, "no tile, no panel");
    assert!(!side_panel(&mut shell));
    shell.press("ctrl-k");
    assert_eq!(
        lookup_place(&mut shell),
        Place::Panel,
        "Ctrl+K opens the panel"
    );
    assert!(side_panel(&mut shell));
    assert_eq!(
        shell.lookup_query(),
        "goblin",
        "the panel has the tile's search"
    );
    assert_eq!(shell.lookup_entry_name().as_deref(), Some(goblin.as_str()));
    shell.capture("screen-lookup-grids__01-panel-on-notes__1920x1080");
    shell.press("ctrl-1");
    assert_eq!(lookup_place(&mut shell), Place::Tile);
    assert!(
        !side_panel(&mut shell),
        "the panel does not open on the tile's grid"
    );
    assert_eq!(shell.lookup_entry_name().as_deref(), Some(goblin.as_str()));
    shell.press("ctrl-2");
    assert_eq!(
        lookup_place(&mut shell),
        Place::Panel,
        "the panel comes back as the DM left it"
    );
    // The keyboard is on the grid: Ctrl+K moves it into the panel, and from there closes it.
    shell.press("ctrl-k");
    assert_eq!(
        lookup_place(&mut shell),
        Place::Panel,
        "Ctrl+K moves into the open panel"
    );
    shell.press("ctrl-k");
    assert_eq!(lookup_place(&mut shell), Place::Closed, "Ctrl+K closes it");
    shell.press("ctrl-1");
    shell.click("Session");
    assert_eq!(shell.page(), Page::Sessions);
    assert_eq!(
        lookup_place(&mut shell),
        Place::Closed,
        "no panel on another page"
    );
    shell.press("ctrl-k");
    assert_eq!(lookup_place(&mut shell), Place::Panel);
    assert_eq!(
        shell.lookup_entry_name().as_deref(),
        Some(goblin.as_str()),
        "the entry across a change of page"
    );
    shell.press("ctrl-k");
    shell.click("DM screen");
    assert_eq!(lookup_place(&mut shell), Place::Tile);
    assert_eq!(
        shell.lookup_query(),
        "goblin",
        "the search across a change of page"
    );
    assert_eq!(shell.lookup_entry_name().as_deref(), Some(goblin.as_str()));
    // #1016: a found session note keeps its reading place when Lookup changes host (the tile
    // on `Table`, the side panel on `Notes`): its scroll is kept by the note, not by the
    // result's place. A frame where nothing changed builds none of its found lines and compares
    // none of its words.
    new_session(&mut shell);
    let long: String = (1..=80)
        .map(|at| format!("Line {at}: the ferry waits at the Quillback ford.\n\n"))
        .collect();
    let long = long.replacen(
        "Line 1:",
        &format!(
            "{}Line 1:",
            "The brdge over the river is still closed. ".repeat(12)
        ),
        1,
    );
    load_session(
        &mut shell,
        &format!("# Session\n\n[[Quillback|Quay]]\n\n{long}"),
    );
    // The tile reads the found notes again when it comes into view.
    shell.press("ctrl-2 ctrl-1");
    assert_eq!(lookup_place(&mut shell), Place::Tile);
    shell.update_and_notify(|root| root.app.lookup.set_query("quillback"));
    let written = |shell: &mut Shell| {
        shell.read_app(|app| {
            matches!(
                app.lookup.showing(),
                crate::lookup::panel_view::Showing::Written(_)
            )
        })
    };
    assert!(written(&mut shell), "the found note is open in the tile");
    let scroll = |shell: &mut Shell| {
        shell.read(|root| {
            let view = root
                .pages
                .lookup
                .written
                .as_ref()
                .expect("the found note's view");
            (view.scroll.offset().y, view.scroll.max_offset().y)
        })
    };
    let (_, most) = scroll(&mut shell);
    assert!(
        most > px(300.0),
        "the note is long enough to scroll: {most:?}"
    );
    shell.update_and_notify(|root| {
        let view = root
            .pages
            .lookup
            .written
            .as_ref()
            .expect("the found note's view");
        view.scroll.set_offset(gpui::point(px(0.0), px(-240.0)));
    });
    shell.capture("screen-lookup-grids__02-found-note-tile__1920x1080");
    shell.press("ctrl-2 ctrl-k");
    assert_eq!(lookup_place(&mut shell), Place::Panel);
    assert!(written(&mut shell), "the found note is open in the panel");
    assert_eq!(
        scroll(&mut shell).0,
        px(-240.0),
        "the found note keeps its reading place in the panel"
    );
    shell.capture("screen-lookup-grids__03-found-note-panel__1920x1080");
    let found = crate::gui::pages::lookup::FOUND_LINES.get();
    let compared = crate::gui::kit::markdown::WORDS_COMPARED.get();
    shell.update(|_, _, cx| cx.notify());
    assert_eq!(
        (
            crate::gui::pages::lookup::FOUND_LINES.get(),
            crate::gui::kit::markdown::WORDS_COMPARED.get(),
        ),
        (found, compared),
        "a frame where nothing changed builds no found lines and compares no words"
    );
    let underlines = |shell: &mut Shell| {
        shell.in_window(|window, _| {
            window
                .painted_underlines()
                .iter()
                .filter(|line| line.wavy.as_bool())
                .count()
        })
    };
    let reader_marks = underlines(&mut shell);
    assert_eq!(reader_marks, 0, "read-only matches have no spelling marks");
    shell.update_and_notify(|root| {
        root.pages
            .lookup
            .written
            .as_ref()
            .unwrap()
            .scroll
            .set_offset(gpui::point(px(0.), px(0.)))
    });
    shell.click("Open this session");
    let first = shell
        .read(crate::gui::pages::sessions::note::visible_editor)
        .expect("first session passage");
    assert_eq!(
        shell.inspect(|cx| first.read(cx).selection.end),
        session_words(&mut shell).find("Quillback ford").unwrap(),
        "automatic Open skips a hidden link target"
    );
    let third = "Line 3: the ferry waits at the Quillback ford.";
    shell.scroll_into_view(third);
    let excerpt = shell.target_starting("…");
    assert!(
        excerpt.contains("Quillback")
            && excerpt.chars().count() <= crate::matching::MATCH_LINE_WIDTH + 2,
        "{excerpt}"
    );
    shell.click(third);
    assert_eq!(
        shell.read(|root| root.pages.lookup.jump.find.current()),
        Some(2)
    );
    shell.expect_unclipped("Find");
    shell.click("Open this session");
    assert_eq!(shell.page(), Page::Sessions);
    let editor = shell
        .read(crate::gui::pages::sessions::note::visible_editor)
        .expect("session editor");
    let caret = shell.inspect(|cx| editor.read(cx).selection.end);
    let body = session_words(&mut shell);
    assert!(
        underlines(&mut shell) > reader_marks,
        "the editor marks words for correction"
    );
    assert_eq!(
        body.match_indices("Quillback ford").nth(2).unwrap().0,
        caret,
        "Open keeps the repeated match"
    );

    shell.click("id:nav-back");
    assert_eq!(
        shell.page(),
        Page::Screen,
        "Back returns from the session to the grid"
    );
    shell.click("id:nav-forward");
    if !shell.lookup_open() {
        shell.click("Lookup");
    }
    let gate = shell.campaign().path.join("Gate.md");
    fs::write(
        gate,
        format!(
            "# Gate\n\nFirst hinges.\n\n{}## Floodgate\n\nRust on the hinges.\n",
            "A long road.\n\n".repeat(80)
        ),
    )
    .unwrap();
    shell.reload_index(None);
    shell.update_and_notify(|root| root.app.lookup.set_query("Floodgate"));
    shell.expect_unclipped("Pin section…");
    shell.expect_unclipped("id:lookup-world-pin");
    shell.click("Pin section…");
    assert!(
        shell.shows_text("Pin “Floodgate” to"),
        "Pin keeps the chosen heading"
    );
    shell.click("id:pin-cancel");
    shell.click("id:lookup-world-sections");
    shell.click(Query::menu("Floodgate"));
    shell.expect_unclipped("Pin section…");
    shell.click("Open in World");
    assert_eq!(shell.page(), Page::World);
    let down = shell.update(|root, _, _| {
        root.pages
            .world
            .jump
            .scroll(crate::world::note_id("Gate.md"))
            .offset()
            .y
    });
    assert!(
        down < px(0.),
        "World shows the passage at the end of the note"
    );
    shell.click("id:nav-back");
    assert_eq!(
        shell.page(),
        Page::Sessions,
        "Back returns from World to the session"
    );
    shell.click("id:nav-forward");
    let path = shell.campaign().path.join("Locks.md");
    fs::write(
        path,
        format!(
            "{}\n\nFirst hinges.\n\n{}Last hinges at the copper ford.\n",
            crate::library::note_text("Copperlocks", "rule", None),
            "A long road.\n\n".repeat(80)
        ),
    )
    .unwrap();
    shell.reload_index(None);
    for (name, destination) in [
        ("Gate", "Open in World"),
        ("Copperlocks", "Open in Library"),
    ] {
        shell.click("Lookup");
        shell.replace_in(crate::lookup::SEARCH_NAME, name);
        shell.press("enter ctrl-f");
        shell.replace_in("Find", "hinges");
        shell.press("enter");
        assert_eq!(
            shell.read(|root| root.pages.lookup.jump.find.current()),
            Some(1),
            "Lookup found the second hinges in {name}"
        );
        shell.click(destination);
        shell.settle();
        if name == "Gate" {
            let id = crate::world::note_id("Gate.md");
            let campaign = shell.campaign().id;
            let caret = shell.update(|root, window, cx| {
                root.pages
                    .world
                    .jump
                    .editor(campaign, id, window, cx)
                    .caret(cx)
            });
            let words = shell.read_app(|app| {
                app.world_notes
                    .texts()
                    .snapshot(campaign, id)
                    .unwrap()
                    .words
                    .clone()
            });
            assert_eq!(
                caret,
                words.rfind("hinges").unwrap(),
                "World shows the second match"
            );
            assert_eq!(
                shell
                    .read_app(|app| app
                        .world_page
                        .place()?
                        .passage_detail(app.lookup.index()?.as_ref()))
                    .as_deref(),
                Some("Line 165 · character 13"),
                "history identifies the later occurrence in the editor"
            );
        } else {
            assert_eq!(
                shell.read(|root| root.pages.library.find.current()),
                Some(1),
                "Library keeps the second match"
            );
            assert!(
                shell.has_text(|line| line.contains("copper ford")),
                "Library reveals the later line"
            );
        }
    }
    shell.click("id:nav-back");
    assert_eq!(
        shell.page(),
        Page::World,
        "Back returns from Library to the World passage"
    );
    shell.click("Lookup");
    shell.replace_in(crate::lookup::SEARCH_NAME, "copper ford");
    shell.click("Open in Library");
    shell.settle();
    assert_eq!(
        shell.read(|root| root.pages.library.find.current()),
        Some(0),
        "Library prose opens at the matching line"
    );
}

/// The Setting note links to Verori under the label “The home country”.
/// A filter picked in Lookup follows the search into its tile on the next grid.
#[test]
fn lookup_filter_hosts_layout() {
    let chip = "Remove filter mentions:Verori";
    let views = crate::gui::harness::layout(
        "lookup-filters",
        Seed::World,
        |shell| {
            playing(shell);
            write_screen(shell, LOOKUP_GRIDS);
            shell.expect_index();
            shell.press("ctrl-2 ctrl-k");
            let window = shell.size();
            let suffix = dims((f32::from(window.width), f32::from(window.height)));
            if window == size(px(960.), px(640.)) {
                shell.type_text("mentions:veror");
                shell.press("escape");
                assert!(
                    shell.lookup_open() && shell.lookup_query() == "mentions:veror",
                    "Escape leaves the partial query in the open Lookup panel"
                );
                shell.click("id:lookup-search-clear");
            }
            shell.click("Filter World notes");
            for action in ["In place", "Note type", "Mentions"] {
                shell.expect_unclipped(Query::menu(action));
            }
            shell.capture(&format!("lookup-filters__menu__{suffix}"));
            shell.click(Query::menu("Mentions"));
            shell.type_text("veror");
            shell.capture(&format!("lookup-filters__suggestions__{suffix}"));
            assert!(
                shell.has_text(|text| text == "Choose a note.")
                    && !shell.has_text(|text| text.contains("No entries or notes match.")),
                "Lookup waits for a filter value before reporting an empty search"
            );
            shell.press("enter");
            shell.type_text("inner");
            assert!(
                shell.lookup_query() == "mentions:Verori inner"
                    && shell.lookup_entry_name().as_deref() == Some("Setting"),
                "Enter accepts the suggestion, keeps typing in Lookup and finds the linked note"
            );
        },
        |shell| {
            shell.expect_unclipped("Filter World notes");
            shell.expect_unclipped(chip);
            let height = shell.update(|root, _, _| {
                let id = root.app.lookup.current_id().unwrap();
                root.pages.lookup.jump.scroll(id).bounds().size.height
            });
            shell.press("ctrl-1");
            let window = shell.size();
            let suffix = dims((f32::from(window.width), f32::from(window.height)));
            shell.capture(&format!("lookup-filters__tile__{suffix}"));
            shell.expect_unclipped("Filter World notes");
            let width = shell
                .expect_unclipped(crate::lookup::SEARCH_NAME)
                .size
                .width;
            assert!(
                lookup_place(shell) == crate::lookup::Place::Tile
                    && shell.lookup_entry_name().as_deref() == Some("Setting"),
                "the tile keeps the panel’s filtered note"
            );
            shell.click("Filter World notes");
            shell.expect_unclipped(Query::menu(chip));
            shell.capture(&format!("lookup-filters__tile-menu__{suffix}"));
            shell.click(Query::menu(chip));
            assert_eq!(
                shell.lookup_query(),
                "inner",
                "the tile removes just Mentions"
            );
            if window == size(px(960.), px(640.)) {
                for end in ["North", "South"] {
                    let dir =
                        shell
                            .campaign()
                            .path
                            .join(format!("{}{}", "longfolder".repeat(6), end));
                    fs::create_dir_all(&dir).unwrap();
                    fs::write(dir.join("TarnGate.md"), "A road.").unwrap();
                }
                shell.reload_index(None);
                for host in ["tile", "panel"] {
                    if host == "panel" {
                        shell.press("ctrl-2 ctrl-k");
                    }
                    shell.replace_in(crate::lookup::SEARCH_NAME, "q");
                    let indexed = crate::gui::kit::key_list::ROWS_INDEXED.get();
                    crate::gui::kit::key_list::take_visits();
                    let measured = shell.read(|root| root.pages.lookup.measured);
                    shell.update_and_notify(|root| {
                        let lookup = &mut root.app.lookup;
                        lookup.show_all_results();
                        let last = lookup.result_count() - 1;
                        lookup.results().preview(lookup, last);
                    });
                    let old = shell.read_app(|app| app.lookup.results());
                    shell.reload_index(None);
                    assert!(
                        shell
                            .read_app(|app| app.lookup.highlighted()
                                == Some(app.lookup.result_count() - 1)),
                        "{host} keeps the last result after refresh"
                    );
                    assert!(
                        !shell.update_app(|app| old.open(&mut app.lookup, 0)),
                        "{host} rejects stale result actions"
                    );
                    assert!(
                        crate::gui::kit::key_list::ROWS_INDEXED.get() - indexed < 200,
                        "{host} indexes only visible rows"
                    );
                    assert!(
                        crate::gui::kit::key_list::take_visits() < 200,
                        "{host} looks up visible keys only"
                    );
                    assert!(
                        shell.read(|root| root.pages.lookup.measured) - measured < 200,
                        "{host} fits only visible labels"
                    );
                    shell.replace_in(crate::lookup::SEARCH_NAME, "TarnGate");
                    for end in ["North", "South"] {
                        assert!(
                            shell.has_text(|text| text.starts_with('…') && text.ends_with(end)),
                            "{host} distinguishes {end} before selection"
                        );
                    }
                    shell.capture(&format!("lookup-folders__{host}__{suffix}"));
                    shell.press("down");
                    let chosen = shell.read_app(|app| {
                        let row = app.lookup.highlighted().unwrap();
                        app.lookup.result_file(row).unwrap().path
                    });
                    shell.press("shift-f10 enter");
                    let link = shell.clipboard_text().unwrap();
                    assert!(
                        link.contains(chosen.trim_end_matches(".md")),
                        "{host} copies the chosen path: {link}"
                    );
                }
            }
            size(width, height)
        },
    );
    assert!(
        views.desktop.width > views.compact.width
            && views.full_4k.width > views.desktop.width
            && views.narrow.height > views.minimum.height
            && views.tall.height > views.desktop.height,
        "a wider tile gives the query more room and a taller panel shows more text: {views:?}"
    );
}

/// The Lookup tile at its least span and on a tall span, and a second Lookup tile on one grid,
/// which the file can hold: it says so in its place and the first works.
#[test]
fn lookup_tile_spans_and_a_second_one() {
    let mut widths = Vec::new();
    for window in [
        crate::gui::WINDOW_MIN_SIZE,
        SIZES[0],
        crate::gui::WINDOW_SIZE,
        SIZES[1],
        TALL_WINDOW,
        (3840., 2160.),
    ] {
        let suffix = dims(window);
        let mut shell = playing_screen(
            &sized("screen-lookup-spans", window),
            window,
            r#"{ "version": 1, "grids": [ { "id": "t", "name": "Table", "tiles": [
              { "id": "look", "col": 0, "row": 0, "cols": 4, "rows": 6, "kind": "lookup" },
              { "id": "tall", "col": 4, "row": 0, "cols": 8, "rows": 12, "kind": "lookup" }
            ] } ] }"#,
        );
        shell.expect_index();
        shell.press("ctrl-k");
        shell.type_text("goblin");
        assert_eq!(focused_tile(&mut shell).as_deref(), Some("look"));
        assert!(
            painted(&mut shell).contains("This grid has another Lookup tile. A grid shows one."),
            "the second tile says so"
        );
        shell.expect_unclipped("Remove this tile");
        let reader = |shell: &mut Shell| {
            shell.update(|root, _, _| {
                let id = root.app.lookup.current_id().expect("the chosen creature");
                root.pages.lookup.jump.scroll(id).bounds().size
            })
        };
        let short = reader(&mut shell);
        widths.push(short.width);
        assert!(
            short.height > Type::Body.line_px() * 8.0,
            "the reader has room for facts"
        );
        shell.expect_unclipped("id:lookup-result-0");
        shell.expect_unclipped("id:lookup-show-all");
        shell.capture(&format!(
            "screen-lookup-spans__01-least-and-second__{suffix}"
        ));
        shell.press("down");
        assert_eq!(shell.read_app(|app| app.lookup.highlighted()), Some(1));
        shell.expect_unclipped("id:lookup-result-1");
        if window == crate::gui::WINDOW_MIN_SIZE {
            shell.replace_in(crate::lookup::SEARCH_NAME, "fire");
            shell.press("down down down down pagedown");
            assert_eq!(shell.read_app(|app| app.lookup.highlighted()), Some(5));
            shell.expect_unclipped("id:lookup-result-5");
            shell.replace_in(crate::lookup::SEARCH_NAME, "goblin");
            shell.press("down");
        }
        shell.click("id:lookup-show-all");
        assert!(
            reader(&mut shell).height < short.height,
            "Show all opens more rows"
        );
        let file = shell.read_app(|app| app.screen.file().unwrap());
        let before = file.read().unwrap();
        let selected = shell.lookup_entry_name();
        shell.click("Remove this tile");
        shell.expect_no_target("Remove this tile", "the duplicate is gone");
        assert_eq!(shell.lookup_entry_name(), selected);
        assert_ne!(file.read().unwrap(), before);
        shell.click("Undo remove extra Lookup tile");
        shell.expect_unclipped("Remove this tile");
        assert_eq!(file.read().unwrap(), before);
        assert_eq!(shell.lookup_entry_name(), selected);
        if window == crate::gui::WINDOW_SIZE {
            // Removing a second Lookup tab leaves all of its siblings in place.
            write_screen(
                &mut shell,
                r#"{ "version": 2, "grids": [ { "id": "t", "name": "Table", "tiles": [
                { "id": "look", "col": 0, "row": 0, "cols": 4, "rows": 6, "tabs": [{ "id": "first", "kind": "lookup" }] },
                { "id": "tabs", "col": 4, "row": 0, "cols": 8, "rows": 8, "tabs": [
                    { "id": "second", "kind": "lookup" }, { "id": "other", "kind": "party" }
                ] }
            ] } ] }"#,
            );
            let saved = file.read().unwrap();
            shell.expect_no_target("Remove this tile", "another tab shares this tile");
            shell.click("Remove this tab");
            shell.expect_unclipped("Tab actions for Party");
            assert_eq!(shell.lookup_entry_name(), selected);
            shell.click("Undo remove tab “Lookup”");
            shell.expect_unclipped("Remove this tab");
            assert_eq!(file.read().unwrap(), saved);
        }
        write_screen(
            &mut shell,
            r#"{ "version": 1, "grids": [ { "id": "t", "name": "Table", "tiles": [
              { "id": "tall", "col": 0, "row": 0, "cols": 4, "rows": 14, "kind": "lookup" },
              { "id": "party", "col": 4, "row": 0, "cols": 8, "rows": 3, "kind": "party" }
            ] } ] }"#,
        );
        assert!(shell.lookup_entry_name().is_some(), "the entry stays");
        assert!(reader(&mut shell).height > short.height);
        shell.capture(&format!("screen-lookup-spans__02-tall__{suffix}"));
        // The list can start below the first result. Find the spell by name.
        let name = shell.target_starting("Antipathy/Sympathy · Spell");
        let spell = shell.expect_unclipped(&name);
        let (words, detail) = shell
            .unique_text(|words, bounds| {
                words.starts_with(" · Spell") && spell.contains(&bounds.center())
            })
            .expect("the spell row shows its kind");
        let right = detail.left()
            + shell.read_window(|window, _| {
                crate::gui::kit::measure::width(window, Type::Small, &words)
            });
        assert!(
            right <= spell.right() - crate::gui::theme::S,
            "the spell detail fits inside the row: {words} ends at {right:?} in {spell:?}"
        );
    }
    assert!(
        widths[3] > widths[2] && widths[5] > widths[3],
        "wider tiles show more per line"
    );
}

/// The pin of the entry named `name` in the fixture's index: its reference and name, as the
/// file keeps it.
fn pin_of(shell: &mut Shell, name: &str) -> serde_json::Value {
    shell.read_app(|app| {
        let index = app.lookup.index().expect("the index");
        let at = index
            .items
            .iter()
            .position(|item| item.entry.name == name)
            .unwrap_or_else(|| panic!("the entry {name}"));
        let one = *crate::screen::resolve_at(&index, at)
            .one()
            .unwrap_or_else(|| panic!("one file gives {name}"));
        let pin = crate::screen::Pin::of(&index, one);
        serde_json::json!({ "entry": pin.entry.as_str(), "name": pin.name })
    })
}

/// The middle of the link "The home country" in `Setting`: its own target, not its paragraph's
/// (a paragraph of one link has the link's words as its name).
fn link_at(shell: &mut Shell) -> gpui::Point<Pixels> {
    link_named(shell, "pins", "The home country")
}

/// The middle of the link of `words`: its own target, not its paragraph's.
fn link_named(shell: &mut Shell, id: &str, words: &str) -> gpui::Point<Pixels> {
    shell.settle();
    shell
        .expect_bounds(
            in_table(id, words).role(gpui::Role::Link),
            "the link in the tile",
        )
        .center()
}

/// A grid with an entry tile of `pins` at `cols` × `rows`, and the Lookup tile beside it.
fn entries_screen(pins: &[serde_json::Value], cols: u16, rows: u32) -> String {
    serde_json::json!({ "version": 1, "grids": [ { "id": "table", "name": "Table", "tiles": [
        { "id": "pins", "col": 0, "row": 0, "cols": cols, "rows": rows, "kind": "entries",
          "pins": pins },
        { "id": "look", "col": 6, "row": 0, "cols": 6, "rows": 10, "kind": "lookup" } ] } ] })
    .to_string()
}

/// The same prose in a World storyline and a structured rule. Give each enough
/// work to fill even a tall window. Both use the editable Section’s line height.
#[test]
fn pinned_prose_layout() {
    use crate::gui::theme::{Density, S, UNDERLINE_WIDTH};
    #[derive(Debug)]
    struct View {
        wrapping: Pixels,
        tasks: usize,
    }
    let line = Type::Prose.line_px();
    let views = crate::gui::harness::layout(
        "screen-pinned-prose",
        Seed::World,
        |shell| {
            playing(shell);
            fs::write(
                shell.campaign().path.join("Court hours.md"),
                "# Court hours\n\nThe court opens at dawn.\n",
            )
            .unwrap();
            let extra: String = (1..=90)
                .map(|i| format!("- [ ] Check court record {i}.\n"))
                .collect();
            let entries = [
                (
                    "The seal",
                    "world",
                    "splat_type: storyline\nsplat_status: pursuing",
                ),
                ("Court procedure", "rule", "splat_rule: {}"),
            ];
            for (name, kind, fields) in entries {
                let path = format!("{name}.md");
                let id = splat::character::stable_id(&path);
                let words = format!(
                    "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: {kind}\nsplat_name: {name}\n\
                     {fields}\n---\n\n# {name}\n\nThe party has a writ.\n\n## Party plan\n\n\
                     - [ ] Find the clerk in [[Verori]].\n- [ ] Get the seal.\n- [ ] Return the writ.\n\n\
                     ## Waiting for\n\nThe court has two weeks to answer. The party needs a way into \
                     the city archive before the next hearing at dawn.\n\n## Reminders\n\n\
                     - [[Verori]]: Ask the clerk who else has a key to the archive.\n\n\
                     ---\n\n![[Court hours]]\n\n{extra}"
                );
                fs::write(shell.campaign().path.join(path), words).unwrap();
            }
            shell.reload_index(Some(splat::character::stable_id("Court procedure.md")));
            let tiles = entries.map(|(name, _, _)| {
                let col = if name == "The seal" { 0 } else { 6 };
                serde_json::json!({
                    "id": format!("pin-{col}"), "col": col, "row": 0, "cols": 6, "rows": 26,
                    "kind": "entries", "pins": [pin_of(shell, name)]
                })
            });
            let grid = serde_json::json!({ "id": "table", "name": "Table", "tiles": tiles });
            let screen = serde_json::json!({ "version": 1, "grids": [grid] });
            write_screen(shell, &screen.to_string());
        },
        |shell| {
            let texts = shell.texts();
            let measure = |shell: &mut Shell, id: &str, name: &str| {
                let tile = tile_box(shell, id);
                let rule = tile.top() + Density::Read.row() + UNDERLINE_WIDTH;
                let within = |bounds: &Bounds<Pixels>| tile.contains(&bounds.center());
                let at = |words: &str| {
                    texts
                        .iter()
                        .find(|(text, bounds)| within(bounds) && text.contains(words))
                        .unwrap_or_else(|| panic!("{name} is missing {words}"))
                        .1
                };
                let intro = at("The party has a writ.");
                let first = at("Find the clerk");
                let second = at("Get the seal.");
                let third = at("Return the writ.");
                let waiting = at("Waiting for");
                if shell.size().width >= px(1920.) {
                    assert!(
                        at("The court has two weeks").size.width
                            > crate::gui::theme::READER_MEASURE,
                        "pinned prose uses the wider tile measure"
                    );
                }
                assert_eq!(
                    at("The court opens at dawn.").size.height,
                    line,
                    "{name} keeps the tile’s line height inside an embedded note"
                );
                assert_eq!(
                    [
                        intro.top() - rule,
                        intro.size.height,
                        at("Party plan").top() - intro.bottom(),
                        second.top() - first.top(),
                        third.top() - second.top(),
                        waiting.top() - third.bottom(),
                    ],
                    [S, line, line, line, line, line],
                    "{name} inset, line height, heading gap, two task pitches and next heading gap"
                );
                View {
                    wrapping: at("Reminders").top() - waiting.bottom(),
                    tasks: texts
                        .iter()
                        .filter(|(text, bounds)| {
                            within(bounds)
                                && text.contains("Check court record")
                                && bounds.size.height == line
                        })
                        .count(),
                }
            };
            [
                measure(shell, "pin-0", "The seal"),
                measure(shell, "pin-6", "Court procedure"),
            ]
        },
    );
    for pin in 0..2 {
        assert!(
            views.narrow[pin].wrapping > views.desktop[pin].wrapping
                && views.compact[pin].wrapping >= views.desktop[pin].wrapping
                && views.full_4k[pin].wrapping == views.desktop[pin].wrapping,
            "wider prose wraps less until it reaches the reader measure: {views:?}"
        );
        assert!(
            views.minimum[pin].tasks > 0
                && views.compact[pin].tasks > views.minimum[pin].tasks
                && views.desktop[pin].tasks > views.compact[pin].tasks
                && views.tall[pin].tasks > views.desktop[pin].tasks
                && views.full_4k[pin].tasks >= views.tall[pin].tasks,
            "taller windows show more complete tasks: {views:?}"
        );
    }
}

/// The name of the tab the entry tile `pins` shows, by its kept reference.
fn tab_shown(shell: &mut Shell) -> Option<String> {
    shell.update(|root, _, _| {
        let Some(crate::screen::View::Grid(shown)) = super::view(root) else {
            return None;
        };
        let tile = crate::screen::TileId("pins".into());
        let data = shown.grid.tile(&tile)?;
        let kept = root
            .app
            .screen_kept
            .tab(shown.campaign, &shown.grid.id, &tile);
        Some(data.tabs().selected(kept)?.tab().kind().title().to_string())
    })
}

/// The entry tile at each size: its tabs with the shown one underlined and its `Close`, the
/// Reader of the shown entry with its live parts (a roll table), a tab whose entry no package
/// gives says so by name while the others work, Ctrl+Tab and Ctrl+Shift+Tab go round, a press on
/// a tab shows it, the tab shown is kept for the campaign, grid and tile, and `Open in Lookup`
/// opens the shown entry in Lookup (here the Lookup tile).
#[test]
fn entry_tile_shows_its_pins_as_tabs() {
    // Each host's quiet frame, asserted together at the end.
    let mut loud = Vec::new();
    for window in SIZES {
        let suffix = dims(window);
        let mut shell = world_at(&sized("screen-entries", window), window);
        playing(&mut shell);
        shell.expect_index();
        let mut pins: Vec<serde_json::Value> = ["Gate Mechanics", "Setting", "Goblin Boss"]
            .into_iter()
            .map(|name| pin_of(&mut shell, name))
            .collect();
        pins.insert(
            2,
            serde_json::json!({ "entry": "gone:thing/lost-lantern", "name": "Lost Lantern" }),
        );
        write_screen(&mut shell, &entries_screen(&pins, 6, 8));
        shell.expect_index();
        assert_eq!(tab_shown(&mut shell).as_deref(), Some("Gate Mechanics"));
        for name in ["Gate Mechanics", "Setting", "Lost Lantern", "Goblin Boss"] {
            shell.expect_bounds(&format!("tab {name}"), &format!("a tab for {name}"));
        }
        shell.expect_bounds("Tab actions for Gate Mechanics", "the shown tab's close");
        shell.expect_no_target("Tab actions for Setting", "only the shown tab's");
        shell.capture(&format!("screen-entries__01-tabs__{suffix}"));
        let words = painted(&mut shell);
        assert!(
            words.contains("Every forced trip rolls here.") && words.contains("Reliability"),
            "the Reader shows the shown note, every section: {words}"
        );
        shell.expect_bounds("Roll 1d20", "with its roll table live");
        shell.press("alt-1 ctrl-f");
        shell.expect_unclipped("Find");
        shell.type_text("forced trip");
        assert!(shell.read_window(|window, _| crate::gui::kit::find::bar_has_keyboard(window)));
        shell.press("escape");
        shell.expect_no_target("Find", "Escape returns to the pin");
        loud.extend(
            crate::gui::pages::reader::entry::quiet_frame(&mut shell, "the entry tile, a note")
                .err(),
        );
        shell.click("tab Lost Lantern");
        assert_eq!(
            tab_shown(&mut shell).as_deref(),
            Some("Lost Lantern"),
            "a press on a tab shows it"
        );
        assert!(
            painted(&mut shell).contains("Splat cannot find “Lost Lantern”."),
            "a missing entry's tab says so by name"
        );
        let entries = tile(&mut shell, "Entries");
        wrong_reference(
            &mut shell,
            entries,
            "Splat cannot find “Lost Lantern”.",
            &[],
        );
        shell.capture(&format!("screen-entries__02-missing__{suffix}"));
        // The first match is another tab. Only an explicit move changes the choice.
        let path = shell.read_app(|app| app.screen.file().unwrap());
        let original = path.read().unwrap();
        shell.type_in("Replace entry", "goblin");
        shell.press("enter");
        shell.expect_bounds(
            "Search for a replacement entry",
            "a refused replacement stays open",
        );
        assert!(painted(&mut shell).contains("Already pinned here"));
        assert_eq!(path.read().unwrap(), original);
        shell.capture(&format!("screen-entries__08-replace-pinned__{suffix}"));
        shell.press("enter");
        assert_eq!(
            path.read().unwrap(),
            original,
            "a second press cannot replace a different tab"
        );
        assert!(painted(&mut shell).contains("Goblin Minion"));
        shell.press("down enter");
        let names = pins_in_file(&path);
        assert_eq!(names.len(), 4);
        assert_ne!(names[2], "Lost Lantern");
        assert_ne!(names[2], "Goblin Boss");
        assert_eq!(tab_shown(&mut shell).as_deref(), Some(names[2].as_str()));
        shell.click(&format!("Undo replace “{}”", names[2]));
        assert_eq!(path.read().unwrap(), original);
        shell.press("alt-1");
        assert_eq!(focused_tile(&mut shell).as_deref(), Some("pins"));
        shell.press("ctrl-tab");
        assert_eq!(
            tab_shown(&mut shell).as_deref(),
            Some("Goblin Boss"),
            "the other tabs work"
        );
        assert!(
            painted(&mut shell).contains("Goblin Boss")
                && shell.has_target("Tab actions for Goblin Boss")
        );
        shell.capture(&format!("screen-entries__03-focused__{suffix}"));
        loud.extend(
            crate::gui::pages::reader::entry::quiet_frame(&mut shell, "the entry tile, an entry")
                .err(),
        );
        // One state at each size: the spans come before the steps of one size only.
        spans(&mut shell, &pins, &suffix);
        if window != SIZES[1] {
            continue;
        }
        write_screen(&mut shell, &entries_screen(&pins, 6, 8));
        shell.expect_index();
        shell.click("tab Goblin Boss");
        shell.press("alt-1 ctrl-tab");
        assert_eq!(
            tab_shown(&mut shell).as_deref(),
            Some("Gate Mechanics"),
            "Ctrl+Tab at the last tab goes round to the first"
        );
        shell.press("ctrl-shift-tab");
        assert_eq!(
            tab_shown(&mut shell).as_deref(),
            Some("Goblin Boss"),
            "Ctrl+Shift+Tab at the first goes round to the last"
        );
        shell.click("tab Goblin Boss");
        shell.press("alt-1 ctrl-shift-tab");
        assert_eq!(tab_shown(&mut shell).as_deref(), Some("Lost Lantern"));
        // The tab shown is kept for the window and campaign, by the grid and the tile.
        let kept = shell.read_app(|app| {
            let campaign = app.campaigns.active_id().unwrap();
            app.screen_kept
                .tabs
                .get(&campaign)
                .cloned()
                .unwrap_or_default()
        });
        assert_eq!(kept.len(), 1, "the tab shown is kept");
        assert_eq!(
            (kept[0].grid.as_str(), kept[0].tile.as_str()),
            ("table", "pins")
        );
        assert_eq!(kept[0].tab.as_str(), "entry:gone:thing/lost-lantern");
        shell.click_through(&["tab Setting", "Open in Lookup"]);
        assert_eq!(
            shell.lookup_entry_name().as_deref(),
            Some("Setting"),
            "Open in Lookup opens the shown entry in Lookup"
        );
        assert_eq!(lookup_place(&mut shell), crate::lookup::Place::Tile);
        // A missing tab's `Close tab`, in a narrow tile: the pin is closed in the file, and the
        // result and its Undo fit the shared footer.
        write_screen(&mut shell, &entries_screen(&pins, 3, 6));
        shell.expect_index();
        shell.press("alt-1 ctrl-tab");
        assert_eq!(tab_shown(&mut shell).as_deref(), Some("Lost Lantern"));
        // At the least width the missing tab's mark stands beside `+`, inside the title line.
        let narrow = tile(&mut shell, "Entries");
        wrong_reference(&mut shell, narrow, "Splat cannot find “Lost Lantern”.", &[]);
        shell.capture(&format!("screen-entries__07-missing-narrow__{suffix}"));
        let path = shell.read_app(|app| app.screen.file().expect("a campaign"));
        let original = path.read().unwrap();
        shell.type_in("Replace entry", "wolf");
        shell.press("enter");
        assert_eq!(
            pins_in_file(&path),
            ["Gate Mechanics", "Setting", "Wolf", "Goblin Boss"],
            "the replacement takes the original position"
        );
        assert_eq!(
            tab_shown(&mut shell).as_deref(),
            Some("Wolf"),
            "the same tab stays selected by its id"
        );
        shell.click("Undo replace “Wolf”");
        assert_eq!(
            path.read().unwrap(),
            original,
            "Undo restores the original bytes"
        );
        remove_tab(&mut shell, "Lost Lantern");
        assert_eq!(
            pins_in_file(&path),
            ["Gate Mechanics", "Setting", "Goblin Boss"],
            "Remove tab removes the missing pin from the file"
        );
        let undo = undo_named(&mut shell, "Undo remove");
        result_at_footer(&mut shell, &undo);
        shell.capture(&format!("screen-entries__08-closed-narrow__{suffix}"));
    }
    assert_eq!(loud, Vec::<String>::new(), "each host's quiet frame");

    /// The tile at its least span, at its tallest, and with no pin.
    fn spans(shell: &mut Shell, pins: &[serde_json::Value], suffix: &str) {
        for (name, cols, rows, pins) in [
            ("04-least", 3, 3, pins),
            ("05-tall", 4, 14, pins),
            ("06-empty", 4, 6, &[][..]),
        ] {
            write_screen(shell, &entries_screen(pins, cols, rows));
            shell.expect_index();
            if name == "05-tall" {
                // A detail row's value keeps `VALUE_LEAST` beside its label; in the narrow
                // tile the label stands above it.
                let entries = tile(shell, "Entries");
                let texts = shell.texts();
                let at = |words: &str| {
                    texts
                        .iter()
                        .find(|(shown, bounds)| {
                            shown == words && entries.contains(&bounds.center())
                        })
                        .map(|(_, bounds)| *bounds)
                        .unwrap_or_else(|| panic!("{words} in the Entries tile"))
                };
                let (label, value) = (at("Gear"), at("Chain Shirt, Scimitar, Shield, Shortbow"));
                let under = (value.left() - label.left()).abs() < px(0.5)
                    && value.top() >= label.bottom() - px(0.5);
                let beside = (value.top() - label.top()).abs() < px(0.5)
                    && value.size.width
                        >= crate::gui::pages::reader::entry::parts::VALUE_LEAST - px(0.5);
                assert!(
                    under || beside,
                    "Gear {label:?} has its value {value:?} beside it or under it"
                );
                assert_eq!(
                    under,
                    suffix.starts_with("960x"),
                    "the value goes under its label in the narrow tile only: {value:?}"
                );
            }
            shell.capture(&format!("screen-entries__{name}__{suffix}"));
            if name == "04-least" {
                if suffix.starts_with("960x") {
                    let tab = shell.expect_unclipped("tab Goblin Boss");
                    assert!(
                        shell
                            .texts()
                            .iter()
                            .any(|(text, at)| text == "Goblin Boss" && at.top() > tab.bottom()),
                        "a cut tab has a full name above the details"
                    );
                }
                least_missing_and_closed(shell, suffix);
            }
        }
    }
    /// At the least span: the missing tab's mark stands beside `+` in the title line (#1013
    /// item 5); closed, its result's Undo shows `Undo` at 960 × 1080 (item 7), beside its words
    /// when both fit, else under them at their edge (FK3).
    fn least_missing_and_closed(shell: &mut Shell, suffix: &str) {
        shell.press("alt-1");
        for _ in 0..4 {
            if tab_shown(shell).as_deref() == Some("Lost Lantern") {
                break;
            }
            shell.press("ctrl-tab");
        }
        assert_eq!(tab_shown(shell).as_deref(), Some("Lost Lantern"));
        let least = tile(shell, "Entries");
        wrong_reference(shell, least, "Splat cannot find “Lost Lantern”.", &[]);
        shell.capture(&format!("screen-entries__04-least-missing__{suffix}"));
        remove_tab(shell, "Lost Lantern");
        let whole = undo_named(shell, "Undo remove");
        let undo = one_target(shell, &whole);
        assert_eq!(undo, result_at_footer(shell, &whole));
        assert!(
            undo.top() >= least.bottom(),
            "the shared result area is below the tile"
        );
        shell.capture(&format!("screen-entries__04-least-closed__{suffix}"));
    }
}

/// One pin is a package creature. The other is a member made by hand with the same name
/// and actions. The Lookup tile and a pin share a result only for the same file.
#[test]
fn pinned_rolls_follow_the_file_in_lookup() {
    for window in SIZES {
        let mut shell = at(&sized("screen-preview", window), window);
        playing(&mut shell);
        shell.expect_index();
        let wolf = crate::fixtures::module_entry_id("cinder_wolf");
        let pin = pin_of(&mut shell, "Cinder Wolf");
        let body = shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            index.items[index.position(wolf).unwrap()]
                .entry
                .body
                .clone()
        });
        let (path, mut note) = splat_party::members::new_note(&splat_party::members::Form {
            name: "Cinder Wolf".into(),
            level: "1".into(),
            armor_class: "13".into(),
            max_hp: "22".into(),
            ..Default::default()
        })
        .unwrap();
        note.push_str(&body);
        let member = splat::content::Entry::parse(&path, &note).unwrap().id;
        fs::write(shell.campaign().path.join(path), note).unwrap();
        shell.reload_index(Some(member));
        let hand = serde_json::json!({ "entry": member, "name": "Cinder Wolf" });
        write_screen(&mut shell, &entries_screen(&[pin, hand], 6, 12));
        let twins = crate::gui::kit::probe::names()
            .into_iter()
            .filter(|name| name.starts_with("tab ") && name.contains("Cinder Wolf · "))
            .collect::<Vec<_>>();
        assert_eq!(
            twins.len(),
            2,
            "both duplicate pin names include their source"
        );
        assert_ne!(twins[0], twins[1]);
        assert!(
            twins
                .iter()
                .all(|name| name.starts_with("tab Cinder Wolf · "))
        );
        assert!(twins.iter().any(|name| name.ends_with(" · Campaign")));
        shell.click("Bite");
        let original = shell
            .attack_preview("Bite")
            .expect("the package pin rolled");
        shell.press("alt-1 ctrl-tab");
        assert_eq!(
            shell.attack_preview("Bite"),
            None,
            "the member has not rolled"
        );
        shell.click("Bite");
        let other = shell.attack_preview("Bite").expect("the member rolled");
        assert_ne!(other, original);
        shell.click("Open in Lookup");
        assert_eq!(crate::gui::kit::probe::find_all(&other).len(), 2);
        shell.update_app(|app| app.lookup.open_id(wolf));
        shell.expect_unclipped(&other);
        shell.expect_unclipped(&original);
        shell.capture(&format!(
            "screen-preview__01-pin-and-lookup__{}",
            dims(window)
        ));
        shell.press("alt-1 ctrl-tab");
        assert_eq!(crate::gui::kit::probe::find_all(&original).len(), 2);
        shell.update_app(|app| app.lookup.open_id(member));
        shell.expect_unclipped(&original);
        shell.expect_unclipped(&other);
        shell.capture(&format!("screen-preview__02-swapped__{}", dims(window)));
    }
}

/// A link in the entry tile's Reader: a plain press opens it in Lookup (the Lookup tile on this
/// grid, else the side panel), and Ctrl with the press on an entry pinned already shows its tab.
#[test]
fn a_grid_before_play_opens_links_without_starting_a_session() {
    let mut shell = world_at("screen-rehearse", (960., 640.));
    shell.click("DM screen");
    shell.expect_index();
    shell.click("View grid");
    shell.expect_no_target(
        "Rest party (short, no Hit Dice)",
        "a rehearsal cannot record a rest",
    );
    assert!(
        painted(&mut shell).contains("Play a session to use this tile."),
        "live controls wait"
    );
    shell.click("Session choices");
    crate::gui::pages::sessions::tests::new_session_on_page(&mut shell, "The ferry");
    shell.selected_session().expect("the prepared session");
    shell.click("DM screen");
    shell.expect_index();
    let pins = [pin_of(&mut shell, "Setting")];
    write_screen(&mut shell, &entries_screen(&pins, 6, 8));
    shell.expect_index();
    shell.click("View grid");
    let link = link_at(&mut shell);
    shell.click_at(link);
    assert_eq!(
        shell.update_app(|app| app.sessions.gv_explicit_play()),
        None,
        "following a link must not start the prepared session"
    );
    assert_eq!(
        shell.lookup_entry_name().as_deref(),
        Some("Verori"),
        "rehearse a link in Lookup"
    );
    assert_eq!(lookup_place(&mut shell), crate::lookup::Place::Tile);
    shell.capture("screen-rehearse__link__960x640");
    shell.click("Session choices");
    shell.expect_unclipped("View grid");
    assert_eq!(
        shell.update_app(|app| app.sessions.gv_explicit_play()),
        None
    );
}

#[test]
fn entry_tile_links_open_in_lookup() {
    use crate::lookup::Place;
    let mut shell = world_at("screen-entries-links", SIZES[1]);
    playing(&mut shell);
    shell.expect_index();
    let pins = [pin_of(&mut shell, "Setting"), pin_of(&mut shell, "Verori")];
    write_screen(&mut shell, &entries_screen(&pins, 6, 8));
    shell.expect_index();
    assert_eq!(tab_shown(&mut shell).as_deref(), Some("Setting"));
    shell.expect_no_target("More tabs after", "two tabs fit: no arrow");
    let link = link_at(&mut shell);
    shell.click_at(link);
    assert_eq!(
        shell.lookup_entry_name().as_deref(),
        Some("Verori"),
        "a plain press opens the link in Lookup"
    );
    assert_eq!(lookup_place(&mut shell), Place::Tile, "in the Lookup tile");
    assert!(!side_panel(&mut shell), "no panel opens");
    shell.capture("screen-entries-links__00-in-lookup-tile__1920x1080");
    assert_eq!(
        tab_shown(&mut shell).as_deref(),
        Some("Setting"),
        "the tile stays"
    );
    // The file, not the grid: a load reads a second pin of one entry as one tab, so only the
    // bytes show a second pin written.
    let path = shell.read_app(|app| app.screen.file().expect("a campaign"));
    let held = path.read().unwrap();
    let link = link_at(&mut shell);
    shell.click_at_with(
        link,
        Modifiers {
            control: true,
            ..Modifiers::default()
        },
    );
    assert_eq!(
        tab_shown(&mut shell).as_deref(),
        Some("Verori"),
        "Ctrl with the press shows the entry's tab, pinned already, not twice"
    );
    assert_eq!(
        path.read().unwrap(),
        held,
        "nothing is pinned twice: the file is not written"
    );
    // A bold name is a link like a note link: Ctrl with the press pins the entry it names.
    let campaign = shell.read_app(|app| {
        let campaign = app.campaigns.active_campaign();
        campaign.expect("a campaign").path
    });
    fs::write(
        campaign.join("Watch.md"),
        "# Watch\n\nThe **Goblin Boss** keeps watch.\n",
    )
    .unwrap();
    shell.reload_index(None);
    shell.expect_index();
    let watch = [
        pins[0].clone(),
        pins[1].clone(),
        pin_of(&mut shell, "Watch"),
    ];
    write_screen(&mut shell, &entries_screen(&watch, 6, 8));
    shell.expect_index();
    shell.click("tab Watch");
    let bold = link_named(&mut shell, "pins", "Goblin Boss");
    shell.click_at_with(
        bold,
        Modifiers {
            control: true,
            ..Modifiers::default()
        },
    );
    assert_eq!(
        tab_shown(&mut shell).as_deref(),
        Some("Goblin Boss"),
        "Ctrl with a press on a bold name pins it"
    );
    // The read-only contents of both tiles in Arrange.
    shell.click("Arrange");
    assert!(arranging(&mut shell));
    shell.capture("screen-entries-links__02-arrange__1920x1080");
    shell.click("Done");
    // A plain press on a note link with a heading opens the note in Lookup at that heading,
    // through Lookup's own route.
    let filler: String = (1..=60)
        .map(|n| format!("Line {n} of the keep.\n\n"))
        .collect();
    fs::write(
        campaign.join("Keep.md"),
        format!("# Keep\n\n{filler}## Vault\n\nThe vault is under the keep.\n"),
    )
    .unwrap();
    fs::write(
        campaign.join("Gate.md"),
        "# Gate\n\nSee [[Keep#Vault|the vault]].\n",
    )
    .unwrap();
    // Two notes from one template: one roll table each, one key.
    let trip = |name: &str| {
        format!(
            "# {name}\n\n<!-- splat:rolls key=trip dice=1d20 -->\n\n| d20 | Trip |\n|---|---|\n\
             | 1-10 | Rough. |\n| 11-20 | Clean. |\n"
        )
    };
    fs::write(campaign.join("Trip A.md"), trip("Trip A")).unwrap();
    fs::write(campaign.join("Trip B.md"), trip("Trip B")).unwrap();
    shell.reload_index(None);
    shell.expect_index();
    let notes = [
        pin_of(&mut shell, "Gate"),
        pin_of(&mut shell, "Trip A"),
        pin_of(&mut shell, "Trip B"),
    ];
    write_screen(&mut shell, &entries_screen(&notes, 6, 8));
    shell.expect_index();
    shell.click("tab Gate");
    let vault = link_named(&mut shell, "pins", "the vault");
    shell.click_at(vault);
    assert_eq!(shell.lookup_entry_name().as_deref(), Some("Keep"));
    let look = tile(&mut shell, "Lookup");
    // Without the heading, Lookup opens Keep at its top, and the heading is far below the tile.
    assert!(
        shell
            .texts()
            .into_iter()
            .any(|(words, at)| words == "Vault" && look.contains(&at.center())),
        "the heading is in view in Lookup"
    );
    // A typed roll is the table's in its own note: another note from the template has none. A
    // field's words are not painted text, so Enter shows them: an empty field rolls nothing.
    let result = || {
        crate::gui::kit::probe::unique_name(|name| {
            name.starts_with(&format!("{}: ", crate::gui::kit::markdown::ROLL_RESULT))
        })
    };
    shell.click_through(&["tab Trip A", "Your roll for Trip"]);
    shell.type_text("17");
    shell.click_through(&["tab Trip B", "Your roll for Trip"]);
    shell.press("enter");
    assert_eq!(result(), None, "Trip B's field has none of Trip A's roll");
    shell.click_through(&["tab Trip A", "Your roll for Trip"]);
    shell.press("enter");
    let rolled = result().expect("Trip A keeps its own typed roll");
    assert!(rolled.contains("17"), "{rolled}");
    // On a grid without the Lookup tile, a plain press opens the side panel.
    let no_lookup = serde_json::json!({ "version": 1, "grids": [ { "id": "table", "name": "Table",
        "tiles": [ { "id": "pins", "col": 0, "row": 0, "cols": 6, "rows": 8, "kind": "entries",
                     "pins": pins } ] } ] });
    write_screen(&mut shell, &no_lookup.to_string());
    shell.expect_index();
    shell.click("tab Setting");
    let link = link_at(&mut shell);
    shell.click_at(link);
    assert_eq!(
        lookup_place(&mut shell),
        Place::Panel,
        "the side panel opens"
    );
    assert_eq!(shell.lookup_entry_name().as_deref(), Some("Verori"));
    shell.capture("screen-entries-links__01-panel__1920x1080");
    let same = serde_json::json!({"version":2,"grids":[{"id":"table","name":"Table","tiles":[
        {"id":"pins","col":0,"row":0,"cols":6,"rows":8,"tabs":[
            {"id":"setting","kind":"entry","pin":pins[0]},
            {"id":"lookup","kind":"lookup"}]},
        {"id":"other","col":6,"row":0,"cols":6,"rows":8,"tabs":[{"id":"due","kind":"due"}]}
    ]}]});
    write_screen(&mut shell, &same.to_string());
    shell.expect_index();
    shell.click("tab Setting");
    assert_eq!(lookup_place(&mut shell), Place::Panel);
    let link = link_at(&mut shell);
    shell.click_at(link);
    assert_eq!(tab_shown(&mut shell).as_deref(), Some("Lookup"));
    shell.click("id:lookup-tile-back");
    assert_eq!(
        tab_shown(&mut shell).as_deref(),
        Some("Setting"),
        "Back returns to the source tab"
    );
    assert_eq!(
        lookup_place(&mut shell),
        Place::Panel,
        "Back preserves an open panel"
    );
    shell.click("tab Lookup");
    let to = tile(&mut shell, "Due").center();
    let pin = shell.scroll_into_view("Pin to DM screen");
    shell.drag(pin, to);
    shell.settle();
    shell.expect_bounds(
        "Tab actions for Verori",
        "dropping on the centre selects the added tab",
    );
    let held = path.read().unwrap();
    let verori = shell.read_app(|app| app.lookup.current_id().unwrap());
    shell.click("tab Due");
    shell.click("Pin to DM screen");
    shell.click("Select existing tab in Due +1");
    assert!(painted(&mut shell).contains("Already pinned · Table · Due +1"));
    shell.click("Select existing tab");
    shell.expect_bounds("Tab actions for Verori", "the existing tab is selected");
    assert_eq!(
        path.read().unwrap(),
        held,
        "selecting an existing pin writes nothing"
    );
    let undo = undo_named(&mut shell, "Undo pin");
    shell.click("tab Due");
    shell.show_page(Page::Library);
    shell.update_app(|app| app.lookup.open_id(verori));
    shell.scroll_into_view("Pin to DM screen");
    shell.click_through(&["Pin to DM screen", "Select existing tab in Due +1"]);
    shell.capture("screen-entries-links__03-existing__1920x1080");
    shell.press("enter");
    assert_eq!(shell.page(), Page::Library);
    let answer = "Selected “Verori” in Table, with “Due”.";
    assert!(painted(&mut shell).contains(answer));
    assert!(
        !undo_names(&mut shell)
            .iter()
            .any(|name| name.starts_with("Undo pin"))
    );
    assert_eq!(path.read().unwrap(), held);
    shell.show_page(Page::Screen);
    assert!(!painted(&mut shell).contains(answer));
    shell.expect_bounds("Tab actions for Verori", "the selection is ready in Play");
    shell.click(&undo);
    assert_eq!(
        path.read_to_string().unwrap(),
        same.to_string(),
        "the original pin still owns Undo"
    );

    // On a tall grid a repeat pin can select a tab below the visible rows.
    let mut deep: serde_json::Value = serde_json::from_slice(&held).unwrap();
    deep["grids"][0]["tiles"][1]["row"] = 16.into();
    let deep = deep.to_string();
    write_screen(&mut shell, &deep);
    shell.expect_index();
    shell.press("alt-2");
    shell.click("tab Due");
    shell.press("alt-1");
    shell.click("tab Lookup");
    shell.update_app(|app| app.lookup.open_id(verori));
    let grid = shell.expect_bounds("screen-grid", "the page scroll");
    assert!(tile_box(&mut shell, "other").top() >= grid.bottom());
    shell.click_through(&["Pin to DM screen", "Select existing tab in Due +1"]);
    shell.press("enter");
    shell.expect_unclipped("Tab actions for Verori");
    assert_eq!(path.read_to_string().unwrap(), deep);
    shell.capture("screen-entries-links__04-reveal-existing__1920x1080");

    let mut far: serde_json::Value = serde_json::from_str(&entries_screen(&pins, 6, 8)).unwrap();
    far["grids"][0]["tiles"][1]["row"] = 30.into();
    write_screen(&mut shell, &far.to_string());
    shell.press("alt-1");
    shell.click("tab Setting");
    let link = link_at(&mut shell);
    shell.click_at(link);
    shell.expect_unclipped("tile Lookup");
    assert!(
        words_in(&mut shell, "look").contains("Verori"),
        "the distant reader shows the linked entry"
    );
    shell.press("alt-1");
    crate::gui::pages::party::tests::tab_to_entry(&mut shell, "Open in Lookup");
    shell.press("enter");
    assert!(
        words_in(&mut shell, "look").contains("Setting"),
        "Enter reveals the distant reader"
    );

    let file = campaign.join("Keep.md");
    let keep = uuid::Uuid::from_u128(0x5e55_1012);
    let unique = format!(
        "---\nsplat_schema: 2\nsplat_id: {keep}\nsplat_kind: world\nsplat_name: Keep\n\
         splat_world: {{type: location}}\n---\n\n# Keep\n\n## Tower\n\n\
         {filler}## Vault\n\nThe vault is under the keep.\n"
    );
    fs::write(&file, &unique).unwrap();
    fs::write(
        campaign.join("Gate.md"),
        format!("# Gate\n\n{filler}See [[Keep#Vault|the vault]].\n"),
    )
    .unwrap();
    shell.reload_index(Some(keep));
    let mut sibling = same.clone();
    sibling["grids"][0]["tiles"][0]["tabs"][0]["pin"] = notes[0].clone();
    write_screen(&mut shell, &sibling.to_string());
    shell.press("alt-1");
    shell.click("tab Gate");
    shell.press("alt-1 end");
    let gate = tab_state(&mut shell, "pins", |tab| tab.body.offset().y);
    assert!(gate < px(0.), "the Gate link is below the first screen");
    let vault = link_named(&mut shell, "pins", "the vault");
    shell.click_at(vault);
    let passage = shell.read_app(|app| app.lookup.passage());
    shell.click("id:lookup-world-sections");
    shell.click(Query::menu("Tower"));
    let tower = shell.read_app(|app| app.lookup.passage());
    shell.click("id:lookup-tile-back");
    assert_eq!(
        shell.read_app(|app| app.lookup.passage()),
        passage,
        "Back restores Vault before leaving Lookup"
    );
    shell.click("id:lookup-tile-forward");
    assert_eq!(
        shell.read_app(|app| app.lookup.passage()),
        tower,
        "Forward restores Tower"
    );
    shell.press("alt-left alt-left");
    assert_eq!(
        tab_shown(&mut shell).as_deref(),
        Some("Gate"),
        "the second Back returns to Gate"
    );
    assert_eq!(
        tab_state(&mut shell, "pins", |tab| tab.body.offset().y),
        gate,
        "Gate keeps its scroll"
    );
    let vault = link_named(&mut shell, "pins", "the vault");
    shell.click_at(vault);
    let before = path.read().unwrap();
    shell.click("Pin section…");
    fs::write(&file, format!("{unique}\n## Vault\n\nAnother vault.\n")).unwrap();
    shell.press("enter");
    assert_eq!(
        path.read().unwrap(),
        before,
        "a new duplicate heading prevents placement"
    );
    fs::write(&file, unique.replace("## Vault", "## Cellar")).unwrap();
    shell.press("enter");
    assert_eq!(
        path.read().unwrap(),
        before,
        "a renamed heading prevents placement before Lookup refreshes"
    );
    assert!(
        shell.shows_text("This heading is gone. Choose another section."),
        "the map explains why the heading cannot be pinned"
    );
    fs::write(&file, &unique).unwrap();
    shell.click("Try again");
    assert!(
        painted_in(&mut shell, "Vault").contains("The vault is under the keep."),
        "the repaired pin shows the section"
    );

    // The outline offers a new heading before autosave. Pinning it must not save the note.
    crate::gui::pages::sessions::tests::new_session_on_page(&mut shell, "The keep");
    let session = session_file(&mut shell);
    let saved = fs::read(&session).unwrap();
    shell.update_and_notify(|root| {
        root.app
            .sessions
            .gv_note_set("## Ramparts\n\nTwo guards.\n")
    });
    shell.choose_menu("Left panel view", "Outline");
    shell.click_through(&["Ramparts", "id:outline-pin"]);
    let layout = path.read().unwrap();
    fs::write(&session, [saved.as_slice(), b"\nOutside edit.\n"].concat()).unwrap();
    shell.press("enter");
    assert_eq!(
        path.read().unwrap(),
        layout,
        "a draft cannot supply a heading over an outside edit"
    );
    fs::write(&session, &saved).unwrap();
    shell.click("Try again");
    assert!(
        path.read_to_string().unwrap().contains("Ramparts"),
        "a new heading in the open draft can be pinned"
    );
    assert_eq!(
        fs::read(&session).unwrap(),
        saved,
        "the heading is still local"
    );
}

/// Tabs that do not fit at a narrow span scroll sideways: `›` while there is more after, `‹`
/// while there is more before, and the shown tab is scrolled whole into view each time it
/// changes, at both ends. A tab that the strip cuts at an end is not drawn, so no part of a name
/// shows beside an arrow.
#[test]
fn entry_tile_tabs_scroll_sideways() {
    let mut shell = world_at("screen-entries-narrow", SIZES[0]);
    playing(&mut shell);
    shell.expect_index();
    let names: Vec<String> = shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        index
            .items
            .iter()
            .filter(|item| item.entry.kind == "creature")
            .map(|item| item.entry.name.clone())
            .take(8)
            .collect()
    });
    let pins: Vec<serde_json::Value> = names.iter().map(|name| pin_of(&mut shell, name)).collect();
    write_screen(&mut shell, &entries_screen(&pins, 3, 4));
    shell.expect_index();
    let strip = shell.expect_bounds("tabs pins", "the tabs' line");
    let whole = |shell: &mut Shell, name: &str| {
        let tab = shell.bounds(&format!("tab {name}")).expect("the tab");
        tab.left() >= strip.left() - px(0.5) && tab.right() <= strip.right() + px(0.5)
    };
    // Each tab name that is drawn is on a tab that the strip shows whole.
    let none_cut = |shell: &mut Shell, when: &str| {
        let strip = shell.expect_bounds("tabs pins", "the tabs' line");
        let drawn: Vec<String> = shell
            .texts()
            .into_iter()
            // The active pin now repeats its name in the reader underneath.
            // Check every name in the strip's row, including outside its width.
            .filter(|(words, at)| {
                names.contains(words)
                    && at.center().y >= strip.top()
                    && at.center().y < strip.bottom()
            })
            .map(|(words, _)| words)
            .collect();
        assert!(
            !drawn.is_empty(),
            "a tab is drawn {when}: {strip:?} {:?}",
            names
                .iter()
                .map(|name| (name, shell.bounds(&format!("tab {name}"))))
                .collect::<Vec<_>>()
        );
        for name in drawn {
            let tab = shell.bounds(&format!("tab {name}")).expect("the tab");
            assert!(
                tab.left() >= strip.left() - px(0.5) && tab.right() <= strip.right() + px(0.5),
                "no part of {name:?} shows {when}: {tab:?} {strip:?}"
            );
        }
    };
    shell.expect_bounds("More tabs after", "› while more is after");
    shell.expect_no_target("More tabs before", "no ‹ at the start");
    assert!(whole(&mut shell, &names[0]), "the first tab is whole");
    none_cut(&mut shell, "at the start");
    shell.capture("screen-entries-narrow__01-start__960x1080");
    shell.press("alt-1 ctrl-shift-tab");
    assert_eq!(tab_shown(&mut shell).as_deref(), Some(names[7].as_str()));
    let strip = shell.expect_bounds("tabs pins", "the tabs' line");
    let last = shell
        .bounds(&format!("tab {}", names[7]))
        .expect("the last tab");
    assert!(
        last.left() >= strip.left() - px(0.5) && last.right() <= strip.right() + px(0.5),
        "the shown tab is scrolled whole into view: {last:?} {strip:?}"
    );
    shell.expect_bounds("More tabs before", "‹ while more is before");
    shell.expect_no_target("More tabs after", "no › at the end");
    none_cut(&mut shell, "at the end");
    shell.capture("screen-entries-narrow__02-end__960x1080");
    shell.click("More tabs before");
    shell.expect_unclipped(&format!("Tab actions for {}", names[7]));
    shell.expect_bounds("More tabs after", "‹ scrolled back");
    none_cut(&mut shell, "after ‹");
    shell.press("ctrl-tab");
    assert_eq!(
        tab_shown(&mut shell).as_deref(),
        Some(names[0].as_str()),
        "round"
    );
    let strip = shell.expect_bounds("tabs pins", "the tabs' line");
    let first = shell
        .bounds(&format!("tab {}", names[0]))
        .expect("the first tab");
    assert!(
        first.left() >= strip.left() - px(0.5),
        "the first tab whole again"
    );
    // A middle tab shown: both arrows, no name cut.
    shell.press("alt-1");
    for _ in 0..4 {
        shell.press("ctrl-tab");
    }
    assert_eq!(tab_shown(&mut shell).as_deref(), Some(names[4].as_str()));
    assert!(
        shell.has_target("More tabs before") && shell.has_target("More tabs after"),
        "both arrows beside a middle tab"
    );
    assert!(whole(&mut shell, &names[4]), "the middle tab is whole");
    none_cut(&mut shell, "at a middle tab");
    shell.capture("screen-entries-narrow__03-middle__960x1080");
    // The Reader's scroll place is the shown tab's: another tab starts at its top. Two
    // creatures, each taller than the tile: a shorter body would bring any scroll back to 0.
    // Where the first stat line (`ARMOR CLASS`, drawn with hair spaces) is in the body, if it is.
    let strip = shell.expect_bounds("tabs pins", "the tabs' line");
    let first_line = |shell: &mut Shell| {
        shell
            .unique_text(|words, at| {
                words.replace('\u{200a}', "") == "ARMOR CLASS" && at.top() > strip.bottom()
            })
            .map(|(_, at)| at.top())
    };
    shell.press("ctrl-tab");
    let top = first_line(&mut shell).expect("the next creature's first stat line");
    shell.press("ctrl-shift-tab");
    let shown = first_line(&mut shell);
    shell.press("alt-1 pagedown");
    assert_ne!(
        first_line(&mut shell),
        shown,
        "Page Down moves the pinned creature"
    );
    shell.press("end home");
    assert_eq!(
        first_line(&mut shell),
        shown,
        "Home returns to the same pin's first line"
    );
    let body = tile(&mut shell, "Entries").center();
    shell.scroll(
        body,
        gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-400.0))),
        Modifiers::default(),
    );
    assert_ne!(first_line(&mut shell), shown, "the shown creature scrolled");
    shell.press("ctrl-tab");
    assert_eq!(
        first_line(&mut shell),
        Some(top),
        "another tab starts at its top"
    );
    // The `+` search at the least span and the narrowest window: the field and its results fit
    // the tile.
    write_screen(&mut shell, &entries_screen(&pins, 3, 3));
    shell.expect_index();
    shell.press("alt-1 alt-n");
    shell.type_text("goblin");
    let (entries, field) = (
        tile(&mut shell, "Entries"),
        shell.expect_bounds("Search entries to pin", "the field"),
    );
    assert!(
        entries.contains(&field.origin) && entries.contains(&field.bottom_right()),
        "the field fits the tile: {field:?} in {entries:?}"
    );
    let words = shell.expect_unclipped("Search entries to pin words");
    let query = shell
        .read_window(|window, _| crate::gui::kit::measure::width(window, Type::Body, "goblin"));
    assert!(
        words.size.width >= query + crate::gui::kit::field::CARET_WIDTH,
        "the typed query and caret fit between the search and clear icons: {words:?}"
    );
    shell.expect_unclipped("Clear search");
    shell.expect_bounds("id:screen-row-press-table-pins-0", "the results");
    shell.capture("screen-entries-narrow__04-search-least__960x1080");
    shell.expect_unclipped("Cancel");
    shell.click("Cancel");
    shell.expect_no_target("Search entries to pin", "Cancel restores the active tab");
    assert!(tile_has_keyboard(&mut shell, "pins"));

    // The last tab must fit even with a die beside its name and the grid at its minimum.
    shell.press("ctrl-j");
    assert!(shell.notes_open());
    click_in(&mut shell, "pins", "Add tab");
    shell.click("Rolls");
    assert_eq!(tab_shown(&mut shell).as_deref(), Some("Rolls"));
    let gap = f32::from(crate::gui::theme::L);
    let column = crate::screen::column_width(crate::screen::MIN_GRID_WIDTH, gap);
    assert_eq!(
        tile_box(&mut shell, "pins").size.width,
        px(3. * column + 2. * gap),
        "Notes leaves three columns at minimum grid width"
    );
    let strip = shell.expect_unclipped("tabs pins");
    let rolls = shell.expect_unclipped("tab Rolls");
    let needed = shell.read_window(|window, _| {
        use crate::gui::{kit, theme};
        kit::measure::width(window, Type::Small, "Rolls") + theme::ICON_SLOT + XS + theme::S * 2.
    });
    assert!(
        rolls.size.width >= needed - px(1.)
            && rolls.left() >= strip.left() - px(0.5)
            && rolls.right() <= strip.right() + px(0.5)
            && shell
                .texts()
                .iter()
                .any(|(name, at)| name == "Rolls" && rolls.contains(&at.center())),
        "the selected Rolls tab fits its name and die: {rolls:?} in {strip:?}"
    );
    shell.capture("screen-entries-narrow__05-rolls__960x1080");
}

/// An empty tile offers Entry under Add tab. The search button and Alt+N open the search in
/// the tabs' place with the keyboard; it reads Lookup's index once for each change of its words
/// (an unchanged frame searches nothing); Up and Down choose; Enter on an entry pinned already
/// shows its tab; Escape clears the search, then closes the empty field.
#[test]
fn entry_tile_search() {
    let mut shell = world_at("screen-entries-search", SIZES[1]);
    playing(&mut shell);
    shell.expect_index();
    write_screen(&mut shell, &entries_screen(&[], 4, 6));
    shell.expect_index();
    assert!(
        painted(&mut shell).contains("No tabs"),
        "an empty tile says No tabs"
    );
    shell.capture("screen-entries-search__01-empty__1920x1080");
    // The field's Escape comes before the shell's, which would close the Notes panel.
    shell.press("ctrl-j");
    assert!(shell.notes_open(), "Notes open");
    shell.screen_reader();
    assert_eq!(
        shell.accessible("Link", "Add tab")["expanded"],
        false,
        "the empty tile announces its closed Add tab menu"
    );
    click_in(&mut shell, "pins", "Add tab");
    assert_eq!(shell.accessible("Link", "Add tab")["expanded"], true);
    shell.click("Entry");
    shell.expect_bounds("Search entries to pin", "choosing Entry opens the search");
    assert_eq!(
        focused_tile(&mut shell).as_deref(),
        Some("pins"),
        "choosing Entry gives its tile the keyboard"
    );
    // With its results showing (a raised layer), F6 and Shift+F6 leave the keyboard in the
    // search, so Escape still goes to the field.
    shell.type_text("gob");
    let focused = |shell: &mut Shell| shell.read_window(|window, cx| window.focused(cx));
    let in_search = focused(&mut shell);
    assert!(
        in_search.is_some() && painted(&mut shell).contains("Goblin"),
        "the search has the keyboard and its results show"
    );
    shell.press("f6");
    assert!(
        focused(&mut shell) == in_search,
        "F6 leaves the keyboard in the search"
    );
    shell.press("shift-f6");
    assert!(
        focused(&mut shell) == in_search,
        "Shift+F6 leaves the keyboard in the search"
    );
    shell.press("escape");
    shell.expect_unclipped("Search entries to pin");
    shell.expect_no_target("Clear search", "Escape clears the words");
    shell.expect_no_target("id:screen-row-press-table-pins-0", "the results are gone");
    assert!(
        focused(&mut shell) == in_search,
        "Escape keeps the field focused"
    );
    assert!(shell.notes_open());
    shell.press("escape");
    shell.expect_no_target("Search entries to pin", "Escape closes it");
    assert!(shell.notes_open(), "and leaves the Notes panel open");
    shell.press("ctrl-j");
    // The search is part of the Play view: Arrange ends it, so Escape in Arrange is Arrange's
    // (Done), and the search does not come back with Play.
    click_in(&mut shell, "pins", "Add tab");
    shell.click_through(&["Entry", "Arrange"]);
    shell.press("alt-1 escape");
    assert!(!arranging(&mut shell), "Escape in Arrange is Done");
    shell.expect_no_target(
        "Search entries to pin",
        "the search ended with the Play view",
    );
    let only_pin = pin_of(&mut shell, "Goblin Boss");
    write_screen(&mut shell, &entries_screen(&[only_pin], 4, 6));
    shell.expect_index();
    let frame = shell.expect_bounds("id:screen-tile-table-pins-box", "the entry tile");
    let title_end = frame.top() + crate::gui::theme::Density::Read.row();
    assert!(
        shell
            .texts()
            .iter()
            .any(|(words, bounds)| words == "Goblin Boss"
                && frame.contains(&bounds.origin)
                && bounds.bottom() <= title_end),
        "a single pin supplies the tile's title"
    );
    shell.expect_no_target("tabs pins", "a single tab has no second strip");
    shell.click("Tab actions for Goblin Boss");
    shell.expect_no_target("Move left", "there is only one tab");
    shell.expect_no_target("Move right", "there is only one tab");
    shell.press("escape");
    shell.capture("screen-entries-search__00-single__1920x1080");
    let pins = [
        pin_of(&mut shell, "Goblin Boss"),
        pin_of(&mut shell, "Setting"),
    ];
    write_screen(&mut shell, &entries_screen(&pins, 4, 6));
    shell.expect_index();
    shell.press("alt-1");
    // Another tab is shown, so the pinned entry's tab must be shown by the search.
    shell.press("ctrl-tab");
    assert_eq!(tab_shown(&mut shell).as_deref(), Some("Setting"));
    shell.press("alt-n");
    shell.expect_bounds("Search entries to pin", "Alt+N opens it");
    shell.expect_no_target("tab Setting", "in the tabs' place");
    let before = super::tiles::entries::SEARCHES.get();
    shell.type_text("goblin");
    let after = super::tiles::entries::SEARCHES.get();
    assert!(after > before, "the words search the index");
    shell.frame_cost(3);
    assert_eq!(
        super::tiles::entries::SEARCHES.get(),
        after,
        "an unchanged frame searches nothing"
    );
    shell.expect_bounds("id:screen-row-press-table-pins-0", "the results");
    shell.capture("screen-entries-search__02-results__1920x1080");
    let path = shell.read_app(|app| app.screen.file().expect("a campaign"));
    let held = path.read().unwrap();
    shell.press("down up enter");
    shell.expect_no_target("Search entries to pin", "Enter closes the field");
    assert_eq!(
        tab_shown(&mut shell).as_deref(),
        Some("Goblin Boss"),
        "an entry pinned already is shown"
    );
    assert_eq!(path.read().unwrap(), held, "and nothing is written");
    // A new pin is written at once as the last tab and shown, with its Undo in the shared
    // footer; that Undo puts back the exact bytes from before it, so the pin was one write.
    shell.press("alt-n");
    shell.type_text("wolf");
    shell.press("enter");
    assert_eq!(
        pins_in_file(&path),
        ["Goblin Boss", "Setting", "Wolf"],
        "Alt+N after a search, and the new pin is written as the last tab"
    );
    assert_eq!(
        tab_shown(&mut shell).as_deref(),
        Some("Wolf"),
        "the new pin is shown"
    );
    assert!(
        painted(&mut shell).contains("Pinned “Wolf”."),
        "the pin's result line"
    );
    shell.capture("screen-entries-search__03-pinned__1920x1080");
    let undo = undo_named(&mut shell, "Undo pin");
    let (entries, line) = (
        tile(&mut shell, "Entries"),
        shell.bounds(&undo).expect("the Undo"),
    );
    assert_eq!(line, result_at_footer(&mut shell, &undo));
    assert!(
        line.top() >= entries.bottom(),
        "the pin's Undo is below the tile"
    );
    shell.click(&undo);
    assert_eq!(
        path.read().unwrap(),
        held,
        "the pin's Undo: the bytes before it"
    );
    // Down then Enter pins the second result (Down, Up and Enter above showed the first again).
    let second = shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        let mut rows: Vec<usize> = Vec::new();
        for at in index.search("goblin") {
            let entry = index.entry_of(at);
            if !rows.contains(&entry) {
                rows.push(entry);
            }
        }
        index.items[rows[1]].entry.name.clone()
    });
    assert!(
        !["Goblin Boss", "Setting"].contains(&second.as_str()),
        "the second result is not pinned yet: {second}"
    );
    shell.press("alt-1 alt-n");
    shell.type_text("goblin");
    shell.press("down enter");
    assert_eq!(
        pins_in_file(&path),
        ["Goblin Boss", "Setting", second.as_str()],
        "Down then Enter pins the second result"
    );
    let undo = undo_named(&mut shell, "Undo pin");
    shell.click(&undo);
    assert_eq!(path.read().unwrap(), held, "its Undo");
    // Remove tab removes the shown tab, written at once, and shows the one before it; its Undo puts
    // back the exact bytes.
    shell.press("alt-1 alt-n");
    shell.type_text("wolf");
    shell.press("enter");
    // A write of the parsed screen would lose this prefix.
    let mut pinned = b" \n".to_vec();
    pinned.extend(path.read().unwrap());
    shell.outside_change(&pinned);
    shell.press("alt-1");
    remove_tab(&mut shell, "Wolf");
    assert_eq!(
        pins_in_file(&path),
        ["Goblin Boss", "Setting"],
        "Remove tab removes the shown tab in the file"
    );
    assert_eq!(
        tab_shown(&mut shell).as_deref(),
        Some("Setting"),
        "the tab before it is shown"
    );
    assert!(
        painted(&mut shell).contains("Removed tab “Wolf”."),
        "the close's result line"
    );
    shell.capture("screen-entries-search__04-closed__1920x1080");
    let undo = undo_named(&mut shell, "Undo remove");
    shell.click(&undo);
    assert_eq!(
        path.read().unwrap(),
        pinned,
        "Undo remove restores the hand-formatted bytes"
    );
    assert_eq!(
        tab_shown(&mut shell).as_deref(),
        Some("Wolf"),
        "and its tab is shown again"
    );
    // A close, then a rename. Undo restores the closed tab and keeps the rename.
    shell.press("alt-1");
    remove_tab(&mut shell, "Wolf");
    assert!(painted(&mut shell).contains("Removed tab “"));
    shell.update_and_notify(|root| {
        let Some(crate::screen::View::Grid(shown)) = super::view(root) else {
            panic!("a grid");
        };
        let held = root.app.screen.hold(shown.grid_key()).expect("the grid");
        let renamed = root
            .app
            .screen
            .commit(held, crate::screen::OnGrid::Rename("Night".into()));
        assert!(renamed.is_ok(), "the grid's rename is written");
    });
    shell.click("1 older result");
    assert!(painted(&mut shell).contains("Removed tab “Wolf”."));
    assert_eq!(pins_in_file(&path).len(), 2, "the close stays until Undo");
    let undo = undo_named(&mut shell, "Undo remove");
    shell.click(&undo);
    assert_eq!(pins_in_file(&path), ["Goblin Boss", "Setting", "Wolf"]);
    assert_eq!(tab_shown(&mut shell).as_deref(), Some("Wolf"));
    assert_eq!(grid_shown(&mut shell), "Night");
    assert!(
        String::from_utf8(path.read().unwrap())
            .unwrap()
            .contains("Night"),
        "and the unrelated write"
    );
    // A change from outside of the tile's pins while the search is open: the search was over
    // the pins as they were, so it closes; a new search pins onto what the file holds now.
    shell.press("alt-1 alt-n");
    shell.type_text("goblin b");
    let outside = [pin_of(&mut shell, "Setting"), pin_of(&mut shell, "Verori")];
    write_screen(&mut shell, &entries_screen(&outside, 4, 6));
    shell.expect_index();
    shell.expect_no_target(
        "Search entries to pin",
        "a search over pins that changed closes",
    );
    shell.press("alt-1 alt-n");
    shell.type_text("goblin b");
    shell.press("enter");
    assert_eq!(
        pins_in_file(&path),
        ["Setting", "Verori", "Goblin Boss"],
        "the outside change is kept"
    );
    // The first match has a sync copy. Clicking it must leave the field ready for Enter.
    // World gives copies separate path identities. A creature and its conflict copy
    // keep one ID, so the picker must decline to pin either file.
    let creature = crate::library::note_text("Wayglass", "creature", None);
    fs::write(campaign_file(&mut shell, "Wayglass.md"), &creature).unwrap();
    fs::write(
        campaign_file(&mut shell, "Wayglass (conflict).md"),
        format!("{creature}\nOther numbers.\n"),
    )
    .unwrap();
    let next = crate::gui::pages::lookup::tests::world_entry(
        &mut shell,
        "NPCs/Wayglass Guide.md",
        "Wayglass Guide",
        "npc",
        "",
    );
    shell.reload_index(Some(next));
    let claims = shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        let first = index.pin_candidates("wayglass")[0];
        index.files_with_id(index.items[first].entry.id).len()
    });
    assert_eq!(claims, 2, "two files claim the first result");
    let before = path.read().unwrap();
    shell.press("alt-1 alt-n");
    shell.type_text("wayglass");
    shell.click("id:screen-row-press-table-pins-0");
    shell.expect_bounds(
        "Search entries to pin",
        "an ambiguous result keeps the search open",
    );
    assert!(painted(&mut shell).contains("In more than one file"));
    assert_eq!(path.read().unwrap(), before);
    shell.capture("screen-entries-search__04-ambiguous__1920x1080");
    shell.press("enter");
    assert_eq!(
        path.read().unwrap(),
        before,
        "a repeated Enter stays on the ambiguous result"
    );
    assert!(painted(&mut shell).contains("Wayglass Guide"));
    shell.press("down enter");
    assert_eq!(tab_shown(&mut shell).as_deref(), Some("Wayglass Guide"));
    shell.click("Undo pin “Wayglass Guide”");
    assert_eq!(path.read().unwrap(), before);
}

/// A singleton's settings in either an outside legacy fixture or a saved tab.
fn settings_in_file<'a>(file: &'a serde_json::Value, id: &str) -> &'a serde_json::Value {
    let tiles = file["grids"][0]["tiles"]
        .as_array()
        .expect("the test grid's tiles");
    let tile = tiles
        .iter()
        .find(|tile| tile["id"] == id)
        .expect("the test tile");
    match file["version"].as_u64() {
        Some(1) => tile,
        Some(2) => {
            let tabs = tile["tabs"].as_array().expect("the saved tab list");
            let [settings] = tabs.as_slice() else {
                panic!("one tab for {id}");
            };
            settings
        }
        other => panic!("unexpected DM screen version {other:?}"),
    }
}

/// The names of the entry tile `pins`' pins in `DM screen.json`, as the file holds them.
fn pins_in_file(path: &crate::screen::ScreenFile) -> Vec<String> {
    let file: serde_json::Value = serde_json::from_slice(&path.read().unwrap()).unwrap();
    let data = file["grids"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|grid| grid["tiles"].as_array().unwrap())
        .find(|tile| tile["id"] == "pins")
        .expect("the entries tile");
    if let Some(tabs) = data["tabs"].as_array() {
        tabs.iter()
            .map(|tab| {
                tab["pin"]["name"]
                    .as_str()
                    .expect("the pin's name")
                    .to_owned()
            })
            .collect()
    } else {
        assert_eq!(
            file["version"], 1,
            "only the legacy format stores pins directly"
        );
        data["pins"]
            .as_array()
            .expect("the legacy fixture's pins")
            .iter()
            .map(|pin| {
                pin["name"]
                    .as_str()
                    .expect("the legacy pin's name")
                    .to_owned()
            })
            .collect()
    }
}

/// The names of the Undo actions laid out now.
fn undo_names(shell: &mut Shell) -> Vec<String> {
    shell.settle();
    crate::gui::kit::probe::names()
        .into_iter()
        .filter(|name| name.starts_with("Undo"))
        .collect()
}

/// The one Undo action laid out now whose name starts with `start`.
fn undo_named(shell: &mut Shell, start: &str) -> String {
    let names = undo_names(shell);
    let found: Vec<&String> = names
        .iter()
        .filter(|name| name.starts_with(start))
        .collect();
    assert_eq!(found.len(), 1, "one {start}: {names:?}");
    found[0].clone()
}

// The section tile (`tiles::section`).

/// A session note's words for the section tile's checks (invented): two sections and a plan.
const SESSION_WORDS: &str = "# Session\n\n## Plan for tonight\n\n- Meet the miller\n\n\
## What happened\n\nWolves at the ford.\n\nHobb paid the toll.\n\nThe ferry ropes were cut.\n\n\
## Open threads\n\n- Who cut the ropes?\n";

/// One grid of tiles: `(id, col, row, cols, rows, settings)`, each a section tile.
fn sections_file(tiles: &[(&str, u16, u32, u16, u32, &str)]) -> String {
    let tiles: Vec<String> = tiles
        .iter()
        .map(|(id, col, row, cols, rows, settings)| {
            format!(
                r#"{{ "id": "{id}", "col": {col}, "row": {row}, "cols": {cols}, "rows": {rows}, "kind": "section", {settings} }}"#
            )
        })
        .collect();
    format!(
        r#"{{ "version": 1, "grids": [ {{ "id": "notes", "name": "Notes", "tiles": [ {} ] }},
          {{ "id": "party", "name": "Party", "tiles": [
            {{ "id": "party", "col": 0, "row": 0, "cols": 4, "rows": 3, "kind": "party" }} ] }} ] }}"#,
        tiles.join(",\n")
    )
}

/// A new session note, made as the DM makes one (the form, then Create), the one being played
/// now; then back to the DM screen.
fn new_session(shell: &mut Shell) {
    shell.update_app(|app| {
        app.sessions.gv_start_new_session();
        app.sessions.gv_form_create();
        let id = app.sessions.selected().unwrap();
        assert!(app.sessions.gv_start_play(id));
    });
    assert!(
        !shell.read_app(|app| app.sessions.gv_form_open()),
        "the session was made"
    );
    if shell.page() != Page::Screen {
        shell.click("DM screen");
    }
}

/// The open session note's words, as its draft holds them.
fn session_words(shell: &mut Shell) -> String {
    shell.read_app(|app| {
        app.sessions
            .gv_note_snapshot()
            .map(|now| now.words.to_string())
            .unwrap_or_default()
    })
}

fn relative_session_path(shell: &mut Shell, path: &std::path::Path) -> String {
    path.strip_prefix(shell.campaign().path)
        .expect("the note is in the campaign")
        .to_string_lossy()
        .into_owned()
}

fn load_session(shell: &mut Shell, words: &str) {
    load_note_from_disk(shell, words, session_words);
    assert_eq!(session_words(shell), words, "the note took the words");
}

/// What `read` reads of the window state of the shown grid's tile `id`.
fn tab_state<R>(shell: &mut Shell, id: &str, read: impl FnOnce(&super::TabState) -> R) -> R {
    let id = id.to_owned();
    shell.update(move |root, _, _| {
        let Some(crate::screen::View::Grid(shown)) = super::view(root) else {
            panic!("a grid is shown");
        };
        let key = shown
            .tile_key(&crate::screen::TileId(id.clone()))
            .expect("the tile");
        let tab = super::current_tab(root, &key).expect("the selected tab");
        read(
            root.pages
                .screen
                .tab_if(&tab)
                .expect("the selected tab has shown"),
        )
    })
}

/// Tile `id`'s editor of its note, as it is now.
fn section_note(shell: &mut Shell, id: &str) -> crate::gui::kit::NoteHandle {
    section_editor(shell, id).expect("the tile has an editor")
}

/// Tile `id`'s editor of its note's one draft, if it has one now.
fn section_editor(shell: &mut Shell, id: &str) -> Option<crate::gui::kit::NoteHandle> {
    let id = id.to_owned();
    shell.update(move |root, _, _| {
        let Some(crate::screen::View::Grid(shown)) = super::view(root) else {
            panic!("a grid is shown");
        };
        let (key, section) = shown
            .tiles()
            .into_iter()
            .find_map(|(key, tile)| {
                if tile.id.0 != id {
                    return None;
                }
                let tab = super::selected(root, &key, tile)?.tab();
                match tab.kind() {
                    crate::screen::Kind::Section(section) => {
                        Some((key.tab_key(tab), section.clone()))
                    }
                    _ => None,
                }
            })
            .expect("the section tile");
        super::tiles::editor_of(root, &key, &section)
    })
}

/// Tile `id`'s editor's selection and window, bytes of the whole note.
fn section_read(shell: &mut Shell, id: &str) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
    let note = section_note(shell, id);
    shell.inspect(|cx| (note.read(cx).selection, note.window(cx)))
}

/// The words in tile `id`'s open text area: the block the caret is in, which the probe of
/// painted words does not read. Empty while no block is open.
fn open_in(shell: &mut Shell, id: &str) -> String {
    let note = section_note(shell, id);
    shell.update(move |_, _, cx| {
        if note.model(cx, |model| model.seat().is_some()) {
            note.input(cx).read(cx).value().to_string()
        } else {
            String::new()
        }
    })
}

/// The bytes under `heading` in `words`: what a section tile's window holds at rest, from its
/// first line after the blank lines under the heading.
fn under(words: &str, heading: &str) -> std::ops::Range<usize> {
    let section = crate::sessions::section(words, heading).expect("the heading");
    let blank = words[section.words.clone()].len()
        - words[section.words.clone()].trim_start_matches('\n').len();
    let end = if section.words.end < words.len() {
        section.words.end - 1
    } else {
        section.words.end
    };
    section.words.start + blank..end
}

/// The words each tile painted: the texts inside each tile's box, by its title.
fn painted_in(shell: &mut Shell, title: &str) -> String {
    let tile = tile(shell, title);
    words_in_box(shell, tile)
}

/// A section tile is a window on the note with a start and an end. Enter on the tile gives
/// the editor the keyboard at the window's end; Up on the first row, Down on
/// the last row, Ctrl+Home, Ctrl+End and Ctrl+A act on the window. A heading typed in it ends
/// the section there, and the window keeps the caret's block until the caret leaves it. Ctrl+S
/// saves the note. A change of grid and back keeps the caret, the selection and the scroll
/// place; on a grid with no section tile, Ctrl+J opens the Notes panel.
#[test]
fn a_section_tile_is_a_window_with_two_edges() {
    let mut shell = plain_session_screen("screen-section-edges", (1920.0, 1080.0));
    write_screen(
        &mut shell,
        &sections_file(&[
            ("happened", 0, 0, 6, 4, r#""heading": "What happened""#),
            ("threads", 6, 0, 6, 4, r#""heading": "open threads""#),
        ]),
    );
    load_session(&mut shell, SESSION_WORDS);
    let words = session_words(&mut shell);
    let window = under(&words, "What happened");
    let happened = painted_in(&mut shell, "What happened");
    assert!(
        happened.contains("Wolves at the ford.") && !happened.contains("Meet the miller"),
        "the window starts under its heading: {happened}"
    );
    assert!(
        !happened.contains("Who cut the ropes?"),
        "the window ends before the next heading: {happened}"
    );
    assert!(
        painted_in(&mut shell, "open threads").contains("Who cut the ropes?"),
        "the heading is found without regard to case"
    );
    shell.press("alt-1 enter");
    assert_eq!(
        session_words(&mut shell),
        words,
        "opening an existing section adds no text"
    );
    assert_eq!(
        focused_tile(&mut shell).as_deref(),
        Some("happened"),
        "Enter edits the chosen section"
    );
    assert!(!shell.notes_open(), "Enter leaves the Notes panel closed");
    let (selection, shown) = section_read(&mut shell, "happened");
    assert_eq!(shown, window, "the window is the section's words");
    assert_eq!(
        selection,
        window.end..window.end,
        "the caret at the window's end"
    );
    let before = tile(&mut shell, "What happened");
    shell.press("ctrl-home ctrl-shift-j");
    assert_eq!(
        section_read(&mut shell, "happened").0,
        window.end..window.end,
        "the shortcut moves the existing caret to the log end"
    );
    assert_eq!(
        tile(&mut shell, "What happened"),
        before,
        "the shortcut keeps the grid in place"
    );
    shell.press("ctrl-home");
    let body = tile(&mut shell, "What happened");
    shell.click_at(gpui::point(
        body.center().x,
        body.bottom() - crate::gui::theme::L,
    ));
    assert_eq!(
        section_read(&mut shell, "happened").0,
        window.end..window.end,
        "below the last line starts at the section end"
    );
    shell.capture("screen-section-edges__01-focused__1920x1080");
    for _ in 0..8 {
        shell.press("up");
    }
    let (top, _) = section_read(&mut shell, "happened");
    assert!(
        top.start >= window.start && words[window.start..top.start].find('\n').is_none(),
        "Up stops on the window's first row: {top:?} {window:?}"
    );
    shell.press("up");
    assert_eq!(
        section_read(&mut shell, "happened").0,
        top,
        "Up stays there"
    );
    shell.press("ctrl-home");
    assert_eq!(
        section_read(&mut shell, "happened").0,
        window.start..window.start,
        "Ctrl+Home goes to the window's start"
    );
    shell.press("ctrl-end");
    assert_eq!(
        section_read(&mut shell, "happened").0,
        window.end..window.end,
        "Ctrl+End goes to the window's end"
    );
    shell.press("down");
    assert_eq!(
        section_read(&mut shell, "happened").0,
        window.end..window.end,
        "Down on the last row stays"
    );
    shell.press("ctrl-a");
    assert_eq!(
        section_read(&mut shell, "happened").0,
        window.clone(),
        "Ctrl+A selects the window"
    );
    // A heading typed at the start of the section's first line ends the section before it: the
    // editor keeps the keyboard while the DM writes in it, its window on the caret's block, and
    // the next letter lands at the caret.
    shell.press("ctrl-home");
    shell.type_text("## ");
    let note = section_note(&mut shell, "happened");
    assert!(
        shell.update(move |_, window, cx| note.focused(window, cx)),
        "the tile's editor keeps the keyboard"
    );
    let (caret, shown) = section_read(&mut shell, "happened");
    assert!(
        shown.start <= caret.start && caret.end <= shown.end,
        "the window keeps the caret's block: {caret:?} {shown:?}"
    );
    shell.type_text("x");
    let now = session_words(&mut shell);
    assert!(
        now.contains("## What happened\n\n## xWolves at the ford."),
        "the letter lands at the caret: {now:?}"
    );
    for _ in 0..4 {
        if session_words(&mut shell) != words {
            shell.press("ctrl-z");
        }
    }
    assert_eq!(session_words(&mut shell), words, "Ctrl+Z takes it back");
    // A heading of the section's level typed at its end ends the section there; the words
    // being typed stay in view while the caret is in their block.
    shell.press("ctrl-end enter");
    shell.type_text("## Later");
    shell.press("enter enter");
    shell.type_text("Rain at dusk.");
    let now = session_words(&mut shell);
    assert!(
        now.contains("cut.\n\n## Later\n\nRain at dusk.\n## Open threads"),
        "Enter after the typed heading goes on to the next line: {now:?}"
    );
    assert_eq!(
        under(&now, "What happened").end,
        now.find("\n## Later").unwrap(),
        "the typed heading ends the section"
    );
    let (caret, window) = section_read(&mut shell, "happened");
    assert!(
        window.start <= caret.start && caret.end <= window.end,
        "the window keeps the caret's block: {caret:?} {window:?}"
    );
    assert!(
        open_in(&mut shell, "happened").contains("Rain at dusk.")
            && painted_in(&mut shell, "What happened").contains("Later"),
        "the words being typed stay in view"
    );
    // Ctrl+S saves the note (a capture saves too, as the autosave would: so before it).
    let path = session_file(&mut shell);
    assert!(!fs::read_to_string(&path).unwrap().contains("## Later"));
    shell.press("ctrl-s");
    assert!(
        fs::read_to_string(&path).unwrap().contains("## Later"),
        "Ctrl+S saves the note"
    );
    let picture = shell.capture_pixels("screen-section-edges__02-typed-heading__1920x1080");
    // In a tile a heading draws no rule: the tile's title rule is the only rule across it, and
    // a rule of the heading's would end short of it, as the head of a second tile.
    let happened = tile(&mut shell, "What happened");
    let later = shell
        .unique_text(|words, bounds| words == "Later" && happened.contains(&bounds.center()))
        .map(|(_, bounds)| bounds)
        .expect("the typed heading is drawn");
    let hairline = gpui::Rgba::from(crate::gui::theme::colors().hairline);
    let hairline = [hairline.r, hairline.g, hairline.b].map(|at| (at * 255.0).round() as i32);
    let left = f32::from(later.left()) as u32;
    let right = f32::from(happened.right() - crate::gui::theme::SCROLL_BAR_WIDTH) as u32;
    let top = f32::from(later.bottom()) as u32;
    let ruled = (top..top + f32::from(crate::gui::theme::L) as u32)
        .filter(|y| {
            (left..right)
                .filter(|x| {
                    let pixel = picture.get_pixel(*x, *y);
                    (0..3).all(|at| (i32::from(pixel[at]) - hairline[at]).abs() <= 6)
                })
                .count()
                > ((right - left) / 2) as usize
        })
        .collect::<Vec<_>>();
    assert!(
        ruled.is_empty(),
        "no rule under the heading {later:?} in the tile {happened:?}: rows {ruled:?}"
    );
    shell.press("ctrl-home");
    let left = format!(
        "{}\n{}",
        painted_in(&mut shell, "What happened"),
        open_in(&mut shell, "happened")
    );
    assert!(
        !left.contains("Rain at dusk.") && !left.contains("Later"),
        "the caret left the block: the window ends at the typed heading: {left}"
    );
    shell.press("ctrl-end");
    assert_eq!(
        section_read(&mut shell, "happened").0.start,
        under(&session_words(&mut shell), "What happened").end,
        "Ctrl+End stops before the typed heading"
    );
    // A change of grid and back keeps the caret, the selection and the scroll place.
    shell.press("shift-up");
    let kept = section_read(&mut shell, "happened");
    let scroll = tab_state(&mut shell, "happened", |state| state.body.offset());
    shell.press("ctrl-pagedown");
    assert_eq!(grid_shown(&mut shell), "Party");
    shell.press("ctrl-pageup");
    assert_eq!(grid_shown(&mut shell), "Notes");
    assert_eq!(
        section_read(&mut shell, "happened"),
        kept,
        "the selection stays"
    );
    assert_eq!(
        tab_state(&mut shell, "happened", |state| state.body.offset()),
        scroll,
        "the scroll place stays"
    );
    shell.press("ctrl-j");
    assert!(
        shell.notes_open(),
        "Ctrl+J opens Notes on a grid with Section tabs"
    );
    shell.click("id:nav-notes");
    assert!(
        !shell.notes_open(),
        "the Notes button toggles the same panel"
    );
    // On a grid with no section tile on this session's note, Notes is the side panel.
    shell.press("ctrl-pagedown ctrl-j");
    assert!(
        shell.notes_open(),
        "Ctrl+J opens the Notes panel on a grid without a section tile"
    );
    // Issue 988: the DM composes after `cut.` under the heading, with the Notes panel open on
    // the same draft. One sync changes a line above it in the section and a line under the next
    // heading, and leaves the composed sentence as it is: the tile keeps its editor, the
    // composed letters are saved after `cut.`, and every other word of the note is the sync's.
    shell.press("ctrl-pageup");
    assert_eq!(grid_shown(&mut shell), "Notes");
    load_session(&mut shell, SESSION_WORDS);
    shell.update_and_notify(|root| {
        root.app.sessions.notes_open = true;
    });
    let note = section_note(&mut shell, "happened");
    let after = SESSION_WORDS.find("ropes were cut.").unwrap() + "ropes were cut.".len();
    shell.update(|_, window, cx| {
        note.set_caret(after, window, cx);
        note.focus(window, cx);
        note.compose("か", window, cx);
    });
    let synced = SESSION_WORDS
        .replace("Wolves at the ford.", "Crows at the ford.")
        .replace("- Who cut the ropes?", "- Who paid Hobb?");
    load_session(&mut shell, &synced);
    shell.update(move |_, window, cx| note.commit("楓", window, cx));
    shell.update_app(|app| app.sessions.save_pending());
    let file = fs::read_to_string(session_file(&mut shell)).unwrap();
    let expected = synced.replace("ropes were cut.", "ropes were cut.楓");
    assert!(
        file.ends_with(&expected),
        "the composed letters are saved in their sentence: {file:?}"
    );
}

#[test]
fn a_section_tile_opens_a_table_in_its_cells() {
    let mut shell = plain_session_screen("screen-section-table", (1920.0, 1080.0));
    write_screen(
        &mut shell,
        &sections_file(&[("people", 0, 0, 6, 8, r#""heading": "Important NPCs""#)]),
    );
    let words = "## Important NPCs\n\n| Name | Race | Features |\n|------|------|----------|\n\
        | [[Gale]] | Elf | A [[Ring\\|silver ring]] |\n| Guard | Human | |\n## Plans\n\nWait.\n";
    load_session(&mut shell, words);
    let note = section_note(&mut shell, "people");
    let cell = |shell: &mut Shell| {
        shell.inspect(|cx| note.model(cx, |m| m.active_cell().map(|c| (c.row, c.column))))
    };
    shell.press("alt-1 enter");
    assert_eq!(cell(&mut shell), Some((2, 2)), "Enter opens the empty cell");
    shell.type_text("Tall");
    assert_eq!(
        session_words(&mut shell),
        words.replace("Human | |", "Human |Tall |")
    );
    shell.press("ctrl-z");
    assert_eq!(session_words(&mut shell), words);

    let race = shell.text_bounds(|s| s == "Elf").expect("formatted row");
    let divider = race.left() - XS - crate::gui::kit::markdown::table::TABLE_GAP / 2.;
    shell.click_at(gpui::point(divider, race.center().y));
    assert_eq!(cell(&mut shell), Some((2, 2)), "a divider keeps the grid");
    shell.click_at(race.center());
    assert_eq!(cell(&mut shell), Some((1, 1)));
    shell.press("tab");
    assert_eq!(cell(&mut shell), Some((1, 2)));
    let body = tile(&mut shell, "Important NPCs");
    shell.click_at(gpui::point(
        body.center().x,
        body.bottom() - crate::gui::theme::L,
    ));
    assert_eq!(cell(&mut shell), Some((2, 2)), "below the last row");
    shell.capture("screen-section-table__01-last-cell__1920x1080");

    shell.click("Open note");
    assert_eq!(shell.page(), Page::Sessions);
    crate::gui::pages::sessions::tests::expect_table_caret(&mut shell, 0, 0, "Name");
    assert_eq!(session_words(&mut shell), words);
}

/// Two section tiles on one section and one on another, with the Notes panel: an edit in one
/// shows in the others, Ctrl+Z in tile A takes back the step made in tile B's section (A shows
/// no change), and no view writes the file: the draft's autosave does, once. Then an outside
/// edit under unsaved words: the tiles show the choice's place, and the draft keeps both texts.
#[test]
fn section_tiles_are_views_of_the_notes_one_draft() {
    let mut shell = plain_session_screen("screen-section-draft", (1920.0, 1080.0));
    write_screen(
        &mut shell,
        &sections_file(&[
            ("a", 0, 0, 4, 5, r#""heading": "What happened""#),
            ("a2", 4, 0, 4, 5, r#""heading": "What happened""#),
            ("b", 8, 0, 4, 5, r#""heading": "Open threads""#),
        ]),
    );
    load_session(&mut shell, SESSION_WORDS);
    let path = session_file(&mut shell);
    // Tile C names the same file by its path: it shows the note's one draft, never the index's
    // copy of the file.
    let relative = relative_session_path(&mut shell, &path);
    write_screen(
        &mut shell,
        &sections_file(&[
            ("a", 0, 0, 4, 5, r#""heading": "What happened""#),
            ("a2", 4, 0, 4, 5, r#""heading": "What happened""#),
            ("b", 8, 0, 4, 5, r#""heading": "Open threads""#),
            (
                "c",
                0,
                5,
                4,
                4,
                &format!(r#""note": "{relative}", "heading": "What happened""#),
            ),
        ]),
    );
    shell.expect_index();
    shell.update_app(|app| app.sessions.notes_open = true);
    shell.press("alt-1 enter");
    assert_eq!(focused_tile(&mut shell).as_deref(), Some("a"));
    // The caret is at the window's end, as at the note's end in the Notes panel: the line after
    // the section's last words.
    shell.type_text("Rain.");
    // Each view on its own: tile A's editor, tile A2 (beside A on the top row: tile C is
    // under A) and the Notes panel (right of the grid).
    assert_eq!(
        crate::gui::kit::probe::find_all("tile What happened").len(),
        3,
        "tiles A, A2 and C"
    );
    let happened = |shell: &mut Shell, id: &str| {
        shell.expect_bounds(
            Query::under(format!("screen-tile-notes-{id}-box"), "tile What happened"),
            "the tile on the note",
        )
    };
    let a2 = happened(&mut shell, "a2");
    let grid_right = tile(&mut shell, "Open threads").right();
    let texts = shell.texts();
    let rain_where = |inside: &dyn Fn(Bounds<Pixels>) -> bool| {
        texts
            .iter()
            .any(|(words, bounds)| words.contains("Rain.") && inside(*bounds))
    };
    assert!(
        open_in(&mut shell, "a").contains("Rain."),
        "the edit shows in tile A"
    );
    assert!(
        rain_where(&|bounds| a2.contains(&bounds.center())),
        "the edit shows in tile A2, the other tile on the section"
    );
    assert!(
        rain_where(&|bounds| bounds.center().x > grid_right),
        "the edit shows in the Notes panel"
    );
    let (_, c) = section_read(&mut shell, "c");
    assert!(
        session_words(&mut shell)[c].contains("Rain."),
        "the tile on the note's file by its path shows the one draft"
    );
    shell.capture("screen-section-draft__01-one-edit-three-views__1920x1080");
    // Files held over tile B, then released over tile A2, which has no caret: A2 takes them,
    // on the indicated word of its own section, and B's
    // hold ends. Its Undo takes the image back.
    let outside = tempfile::tempdir().expect("a folder outside the campaign");
    let ford = outside.path().join("Ford.png");
    #[allow(
        clippy::disallowed_methods,
        reason = "a test's file outside the campaign"
    )]
    fs::write(&ford, b"\x89PNG\r\n\x1a\nford").expect("the dropped file");
    let ford = ford.to_string_lossy().into_owned();
    let before = session_words(&mut shell);
    // A painted line of each tile: inside its editor.
    let line_in = |shell: &mut Shell, words: &str, inside: Bounds<Pixels>| {
        shell
            .unique_text(|text, bounds| text.contains(words) && inside.contains(&bounds.center()))
            .map(|(_, bounds)| bounds.center())
            .expect("the line")
    };
    let b_tile = tile(&mut shell, "Open threads");
    let b_tile = line_in(&mut shell, "Who cut the ropes?", b_tile);
    let a2_note = section_note(&mut shell, "a2");
    let target = before.find("toll.").unwrap();
    let mut a2_line = shell.inspect(|cx| a2_note.drawn_point(target, cx).expect("the toll in A2"));
    a2_line.y += crate::gui::theme::Type::Prose.line_px() / 2.;
    assert!(a2.contains(&a2_line));
    let b_note = section_note(&mut shell, "b");
    let held = b_note.clone();
    shell.hold_files(b_tile, &[ford.as_str()]);
    assert!(shell.inspect(|cx| held.holds_drop(cx)), "B holds the files");
    shell.release_files(a2_line);
    let now = session_words(&mut shell);
    let campaign = shell.campaign().path;
    let inside = path
        .parent()
        .and_then(|folder| folder.strip_prefix(&campaign).ok())
        .expect("the note is in the campaign")
        .to_string_lossy()
        .into_owned();
    let embed = format!("![[{inside}/Ford.png]]");
    let at = now.find(&embed).expect("A2 took the files");
    assert_eq!(
        format!("{}{}", &now[..at], &now[at + embed.len()..]),
        before,
        "one embed went in, and nothing else changed"
    );
    assert_eq!(at, target, "the release picks A2's paragraph: {now:?}");
    assert!(!shell.inspect(|cx| b_note.holds_drop(cx)), "B's hold ended");
    shell.update_app(|app| app.sessions.save_pending());
    assert!(
        fs::read_to_string(&path).unwrap().ends_with(&now),
        "the saved note is the draft"
    );
    shell.click("Undo add “Ford.png”");
    assert_eq!(
        session_words(&mut shell),
        before,
        "Undo took the embed back"
    );
    // The other way: held over A2, released over B. A2 sees the release first, and its hold
    // from the last move does not make it take the files: only the note the release is inside
    // does.
    let held = a2_note.clone();
    shell.hold_files(a2_line, &[ford.as_str()]);
    assert!(
        shell.inspect(|cx| held.holds_drop(cx)),
        "A2 holds the files"
    );
    shell.release_files(b_tile);
    let now = session_words(&mut shell);
    let at = now.find(&embed).expect("a note took the files");
    assert!(
        at > now.find("## Open threads").unwrap(),
        "B took the files, in its own section: {now:?}"
    );
    assert!(
        !shell.inspect(|cx| a2_note.holds_drop(cx)),
        "A2's hold ended"
    );
    shell.click("Undo add “Ford.png”");
    assert_eq!(session_words(&mut shell), before);
    shell.update_app(|app| app.sessions.save_pending());
    // Each editor folds independently, even over the same draft. The words get a heading
    // inside `What happened`, which tiles A, A2 and C and the Notes panel all draw.
    let unfolded = session_words(&mut shell);
    let ford = unfolded.replace(
        "Hobb paid the toll.",
        "### At the ford\n\nHobb paid the toll.",
    );
    load_session(&mut shell, &ford);
    let [a, a2, c] = ["a", "a2", "c"].map(|id| happened(&mut shell, id));
    let in_panel = move |bounds: Bounds<Pixels>| bounds.center().x > grid_right;
    let shows = |shell: &mut Shell, words: &str, inside: &dyn Fn(Bounds<Pixels>) -> bool| {
        shell
            .texts()
            .iter()
            .any(|(text, bounds)| text.contains(words) && inside(*bounds))
    };
    // Only A changes presentation. Its input is on the final paragraph, so
    // the heading has to come from a different row of the same section.
    let editor = section_note(&mut shell, "a");
    shell.update(|_, window, cx| editor.focus(window, cx));
    let original = section_read(&mut shell, "a");
    shell.press("ctrl-e");
    assert!(shows(&mut shell, "### At the ford", &|r| a.contains(&r.center())));
    assert!(!shows(&mut shell, "### At the ford", &|r| a2.contains(&r.center())));
    for outside in ["Meet the miller", "## Open threads", "Who cut the ropes?"] {
        assert!(!shows(&mut shell, outside, &|r| a.contains(&r.center())));
    }
    assert_eq!(section_read(&mut shell, "a"), original);
    shell.press("ctrl-e");
    assert_eq!(section_read(&mut shell, "a"), original);
    assert_eq!(session_words(&mut shell), ford);
    // The Notes panel folds `Open threads` by its control: its words go from the panel. Tile
    // B's window is that section's words (its heading is not in it): B shows them still, so no
    // tile is left with nothing and no way to open it.
    let threads = crate::gui::kit::probe::find_all("Section: Open threads");
    let [control] = threads[..] else {
        panic!("only the panel draws the heading of Open threads: {threads:?}");
    };
    assert!(in_panel(control), "the control is the panel's");
    assert!(
        control.size.width >= px(24.0) && control.size.height >= px(24.0),
        "the control is a full target: {control:?}"
    );
    shell.click_at(control.center());
    assert!(
        !shows(&mut shell, "Who cut the ropes?", &in_panel),
        "the panel hides the folded section"
    );
    assert!(
        painted_in(&mut shell, "Open threads").contains("Who cut the ropes?"),
        "tile B shows the words of its own section"
    );
    // A fold at the end of a tile's words: `At the ford` runs to the end of tile A's window.
    // Every view that draws the heading draws its control.
    let ford_controls = crate::gui::kit::probe::find_all("Section: At the ford");
    assert_eq!(ford_controls.len(), 4, "tiles A, A2 and C, and the panel");
    let a2_control = shell.expect_bounds(
        Query::under("screen-tile-notes-a2-box", "Section: At the ford"),
        "A2’s control",
    );
    assert!(a2.contains(&a2_control.center()));
    type Inside<'a> = &'a dyn Fn(Bounds<Pixels>) -> bool;
    let inside: [(&str, Inside<'_>); 4] = [
        ("screen-tile-notes-a-box", &|bounds| {
            a.contains(&bounds.center())
        }),
        ("screen-tile-notes-a2-box", &|bounds| {
            a2.contains(&bounds.center())
        }),
        ("screen-tile-notes-c-box", &|bounds| {
            c.contains(&bounds.center())
        }),
        ("column-lookup", &in_panel),
    ];
    // A's retained caret is inside the words that A2 folds. It must not reopen A2.
    let heading_end = ford.find("### At the ford").unwrap() + "### At the ford".len();
    assert!(
        section_read(&mut shell, "a").0.start > heading_end,
        "A's caret is in the section"
    );
    shell.click_at(a2_control.center());
    for (view, inside) in &inside {
        assert_eq!(
            shows(&mut shell, "Hobb paid the toll.", inside),
            *view != "screen-tile-notes-a2-box",
            "{view}: only A2 folded"
        );
    }
    // Close the same fold separately in the other views. With A's caret above
    // the heading it stays where it is.
    let wolves = ford.find("Wolves at the ford.").unwrap();
    let note = section_note(&mut shell, "a");
    let handle = note.clone();
    shell.update(move |_, window, cx| handle.set_caret(wolves, window, cx));
    for (view, inside) in &inside {
        if *view != "screen-tile-notes-a2-box" {
            let pane = *view;
            let control = shell.expect_bounds(
                Query::under(pane, "Section: At the ford"),
                "each view’s own fold control",
            );
            assert!(inside(control));
            shell.click_at(control.center());
        }
    }
    for (view, inside) in &inside {
        assert!(
            !shows(&mut shell, "Hobb paid the toll.", inside),
            "{view} hides the folded words"
        );
    }
    for (view, inside) in &inside[1..] {
        assert!(
            shows(&mut shell, "Wolves at the ford.", inside),
            "{view} shows the words above the heading"
        );
    }
    assert_eq!(section_read(&mut shell, "a").0, wolves..wolves);
    assert_eq!(
        open_in(&mut shell, "a"),
        "Wolves at the ford.",
        "A's open block, above the heading, is as it was"
    );
    assert_eq!(
        crate::gui::kit::probe::find_all("Section: At the ford").len(),
        4,
        "every view keeps the control"
    );
    // The folded lines take no room. Only the heading gap separates the sections.
    let panel_line = |shell: &mut Shell, words: &str| {
        shell
            .unique_text(|text, bounds| text == words && in_panel(bounds))
            .map(|(_, bounds)| bounds)
            .expect("the panel's line")
    };
    let (ford_line, threads_line) = (
        panel_line(&mut shell, "At the ford"),
        panel_line(&mut shell, "Open threads"),
    );
    assert!(
        threads_line.top() - ford_line.bottom() >= crate::gui::theme::S,
        "a gap separates the folded heading from the next: {ford_line:?} {threads_line:?}"
    );
    assert!(
        threads_line.top() - ford_line.bottom() < px(40.0),
        "no room where the folded lines were: {ford_line:?} {threads_line:?}"
    );
    shell.capture("screen-section-draft__01b-folded-in-every-view__1920x1080");
    // A caret that enters the folded words opens the fold only in its own view: Right in tile A, from
    // the end of the heading line (which opens nothing), then Down to the hidden line.
    shell.press("alt-1 enter");
    assert_eq!(focused_tile(&mut shell).as_deref(), Some("a"));
    let handle = note.clone();
    shell.update(move |_, window, cx| handle.set_caret(heading_end, window, cx));
    assert!(
        !shows(&mut shell, "Hobb paid the toll.", inside[1].1),
        "a caret at the end of the heading line opens nothing"
    );
    shell.press("right down");
    let hobb = ford.find("Hobb paid").unwrap();
    assert_eq!(
        section_read(&mut shell, "a").0,
        hobb..hobb,
        "A's caret is on the line that was hidden"
    );
    assert!(
        open_in(&mut shell, "a").contains("Hobb paid the toll."),
        "A's open block holds the words: {:?}",
        open_in(&mut shell, "a")
    );
    for (view, inside) in &inside[1..] {
        assert!(
            !shows(&mut shell, "Hobb paid the toll.", inside),
            "{view} keeps its own fold"
        );
    }
    // Ctrl+Shift+[ in tile A folds the section the caret is in, and the caret goes to the end
    // of its heading line; a typed word goes there, never into the hidden words, and that edit
    // of the heading opens the fold. Ctrl+Shift+] opens a fold.
    shell.press("ctrl-shift-[");
    assert_eq!(section_read(&mut shell, "a").0, heading_end..heading_end);
    assert!(
        !shows(&mut shell, "Hobb paid the toll.", inside[0].1),
        "A hides the words it folded"
    );
    shell.press("ctrl-shift-]");
    assert!(
        shows(&mut shell, "Hobb paid the toll.", inside[0].1)
            && !shows(&mut shell, "Hobb paid the toll.", inside[1].1),
        "Ctrl+Shift+] opens A alone"
    );
    shell.press("ctrl-shift-[");
    shell.type_text("!");
    let now = session_words(&mut shell);
    assert_eq!(
        now,
        ford.replace("### At the ford", "### At the ford!"),
        "the word went on the heading line"
    );
    assert!(
        shows(&mut shell, "Hobb paid the toll.", inside[1].1),
        "the edit of the heading line opened the fold"
    );
    load_session(&mut shell, &unfolded);
    shell.update_app(|app| app.sessions.save_pending());
    // The capture saved the note, as the autosave would.
    let file = fs::read_to_string(&path).unwrap();
    let a = section_read(&mut shell, "a");
    shell.press("alt-3 enter");
    assert_eq!(focused_tile(&mut shell).as_deref(), Some("b"));
    shell.type_text("Ask Hobb.");
    assert!(session_words(&mut shell).contains("ropes?\nAsk Hobb."));
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        file,
        "no view writes the file"
    );
    shell.press("alt-1 enter ctrl-z");
    let now = session_words(&mut shell);
    assert!(
        !now.contains("Ask Hobb.") && now.contains("cut.\nRain."),
        "Ctrl+Z in A takes back the note's last text step, made in B: {now:?}"
    );
    assert_eq!(
        section_read(&mut shell, "a").0,
        a.0,
        "A's window does not hold the step: it shows no change"
    );
    assert!(
        !painted_in(&mut shell, "Open threads").contains("Ask Hobb.")
            && !open_in(&mut shell, "b").contains("Ask Hobb."),
        "B's words on screen go back with the data"
    );
    shell.update_app(|app| app.sessions.save_pending());
    let saved = fs::read_to_string(&path).unwrap();
    assert!(
        saved.contains("ropes were cut.\nRain.") && !saved.contains("Ask Hobb."),
        "the draft's autosave writes the note: {saved:?}"
    );
    // An outside edit under unsaved words: the draft's rule holds, and the tiles say where the
    // choice is.
    shell.press("ctrl-y");
    assert!(session_words(&mut shell).contains("Ask Hobb."));
    let mut continued = session_words(&mut shell);
    continued.replace_range(section_read(&mut shell, "a").0, " Fog.");
    // The autosave meets the other bytes: the draft keeps both texts for the DM's choice. The
    // edit, its disk check and the save land in one update, with no draw between them and the
    // checks of the draft and the file.
    let conflict = shell.update(|root, _, cx| {
        fs::write(&path, saved.replace("Wolves", "Crows")).unwrap();
        root.app.sessions.check_disk_now();
        root.app.sessions.save_pending();
        cx.notify();
        root.app.sessions.gv_conflict()
    });
    assert!(conflict, "the draft keeps both texts");
    assert!(
        fs::read_to_string(&path).unwrap().contains("Crows"),
        "the outside words stay in the file"
    );
    // The conflict stops saves. The tile keeps its editor and the caret.
    shell.settle();
    let words = words_in_notes(&mut shell, "a");
    assert!(
        words.contains("changed on disk."),
        "the tile says what happened, in one line: {words}"
    );
    shell.expect_bounds(
        Query::under("screen-tile-notes-a-box", "Choose in Notes"),
        "the choice is in the Notes panel beside the page",
    );
    shell.type_text(" Fog.");
    assert_eq!(
        session_words(&mut shell),
        continued,
        "typing in the tile during a conflict stays in the shared draft"
    );
    assert!(open_in(&mut shell, "a").contains("Fog."));
    shell.press("ctrl-s");
    shell.capture("screen-section-draft__02-changed-on-disk__1920x1080");
    assert!(shell.read_app(|app| app.sessions.gv_conflict()));
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        saved.replace("Wolves", "Crows"),
        "Ctrl+S and autosave both leave the outside file intact"
    );
    shell.update_and_notify(|root| {
        root.app.sessions.notes_open = false;
    });
    shell.expect_bounds(
        Query::under("screen-tile-notes-a-box", "Choose in Session"),
        "with no Notes panel, the choice is in Session",
    );
}

/// Two risk states of a tile on this session's note. A sync that takes the tile's heading away
/// while the input method composes in the tile: the tile's editor stays until the composition
/// ends, the letters land in the note's one draft, and then the tile says the heading is gone.
/// A sync that breaks the note's file before Sessions opens it: each tile on the note (this
/// session's, and by the file's path) names the file. No tile makes a second draft of a session
/// note (`world::edit::editable` takes world notes only).
#[test]
fn a_section_tile_keeps_a_composition_and_names_a_note_not_opened() {
    let mut shell = plain_session_screen("screen-section-sync", (1920.0, 1080.0));
    load_session(&mut shell, SESSION_WORDS);
    let path = session_file(&mut shell);
    let relative = relative_session_path(&mut shell, &path);
    write_screen(
        &mut shell,
        &sections_file(&[
            ("a", 0, 0, 4, 5, r#""heading": "What happened""#),
            (
                "c",
                4,
                0,
                4,
                5,
                &format!(r#""note": "{relative}", "heading": "Open threads""#),
            ),
        ]),
    );
    shell.expect_index();
    shell.press("alt-1 enter");
    assert_eq!(focused_tile(&mut shell).as_deref(), Some("a"));
    shell.type_text("Rain");
    shell.update_app(|app| app.sessions.save_pending());
    let note = section_note(&mut shell, "a");
    shell.update(move |_, window, cx| note.compose("か", window, cx));
    // The sync renames the heading, and the app's next check of the note reads it.
    let file = fs::read_to_string(&path).unwrap();
    shell.update_and_notify(|root| {
        fs::write(&path, file.replace("## What happened", "## What we saw")).unwrap();
        root.app.sessions.check_disk_now();
    });
    assert!(session_words(&mut shell).contains("## What we saw"));
    let note = section_note(&mut shell, "a");
    shell.update(move |_, window, cx| note.commit("楓", window, cx));
    let words = session_words(&mut shell);
    assert_eq!(
        words.matches("Rain楓").count(),
        1,
        "the letters land where they were composed, once: {words:?}"
    );
    shell.update_app(|app| app.sessions.save_pending());
    // The whole note as saved: the sync's words, with the composed letters in their sentence.
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        file.replace("## What happened", "## What we saw")
            .replacen("Rain", "Rain楓", 1),
        "the saved note holds the sync's words and the composed letters"
    );
    assert!(
        painted_in(&mut shell, "What happened")
            .contains("No “What happened” heading in this session’s note."),
        "after the composition, the tile says the heading is gone"
    );
    // A sync breaks the note's file while Sessions shows no note; the DM screen opens it.
    let played = shell.read_app(|app| app.sessions.gv_selected().expect("the note"));
    let filename = path.file_name().unwrap().to_string_lossy().into_owned();
    let label = shell.update_app(move |app| {
        let label = app
            .sessions
            .gv_note_of(played)
            .map(crate::sessions::Note::label)
            .expect("the note");
        app.sessions.select(None);
        let mut bytes = fs::read(&path).unwrap();
        bytes.extend_from_slice(b"\xff\xfe");
        fs::write(&path, bytes).unwrap();
        label
    });
    shell.settle();
    assert_eq!(
        shell.selected_session(),
        Some(played),
        "the DM screen asked Sessions for the note"
    );
    for (id, title) in [("a", "What happened"), ("c", "Open threads")] {
        let words = painted_in(&mut shell, title);
        assert!(
            words.contains(&format!("“{label}” could not be opened.")),
            "{id} names the file: {words}"
        );
        let bounds = tile(&mut shell, title);
        assert!(
            words.contains(&filename)
                && crate::gui::kit::probe::find_all(&format!("Show file: {filename}"))
                    .iter()
                    .any(|link| bounds.contains(&link.center())),
            "{id} gives the file name and a way to find that file: {words}"
        );
    }
    shell.capture("screen-section-sync__01-not-opened__1920x1080");
    // The index reads the campaign again and leaves the broken file out: the tile on its path
    // still names it, by Sessions' note, not by the index.
    shell.reload_index(None);
    let held = relative.clone();
    assert!(
        shell.read_app(move |app| app
            .lookup
            .index()
            .is_some_and(|index| index.at_path(&held).is_none())),
        "the index does not hold the broken file"
    );
    // Sessions' scan of its folder (every five seconds) cannot read the note either: the note
    // keeps its last read, so the session is still played and the DM screen keeps its tiles.
    shell.update_app(|app| app.sessions.scan_folder_now());
    assert_eq!(
        shell.update_app(|app| app.sessions.played_session()),
        crate::sessions::page::Played::Session(played),
        "the scan keeps the session whose note it cannot read"
    );
    let words = painted_in(&mut shell, "Open threads");
    assert!(
        words.contains(&format!("“{label}” could not be opened.")),
        "the tile on its path names the file: {words}"
    );
}

/// A plain note stays read-only even when the DM is editing it in Lookup.
#[test]
fn world_section_draft_layout() {
    use crate::world::texts::Place;
    let views = crate::gui::harness::layout(
        "screen-world-draft",
        Seed::World,
        |shell| {
            playing(shell);
            shell.expect_index();
            write_screen(
                shell,
                &sections_file(&[
                    (
                        "trips",
                        0,
                        0,
                        4,
                        7,
                        r#""note": "Gate Mechanics", "heading": "Forced trips""#,
                    ),
                    (
                        "rules",
                        4,
                        0,
                        8,
                        7,
                        r#""note": "Gate Mechanics.md", "heading": "New rules""#,
                    ),
                ]),
            );
            shell.update_and_notify(|root| {
                let campaign = root.app.campaigns.active_campaign().unwrap();
                let index = root.app.lookup.index().unwrap();
                let item = &index.items[index.at_path("Gate Mechanics.md").unwrap()];
                let texts = root.app.world_notes.texts();
                texts.view(&campaign, item, Place::Lookup).unwrap();
                let id = item.entry.id;
                texts.edited(
                    campaign.id,
                    id,
                    Place::Lookup,
                    "## Forced trips\n\nCross at dusk.\n\n## New rules\n\nBring a lantern.\n",
                );
                texts.fail_writes(campaign.id, id, Some(28));
                texts.save_now(campaign.id, id);
            });
        },
        |shell| {
            let trips = painted_in(shell, "Forced trips");
            let rules = painted_in(shell, "New rules");
            assert!(
                trips.contains("Cross at dusk.")
                    && !trips.contains("Every forced trip")
                    && rules.contains("Bring a lantern.")
                    && section_editor(shell, "trips").is_none(),
                "plain tiles read the live body and the new heading without an editor: {trips} / {rules}"
            );
            assert!(
                trips.contains("Disk is full")
                    && trips.contains("Ctrl+S")
                    && rules.contains("Disk is full"),
                "a failed write shows the reason and retry beside the live words: {trips} / {rules}"
            );
            let offered = |shell: &mut Shell, undo| {
                shell.update(|root, _, cx| {
                    let settings = super::tiles::section::Settings::of(&crate::screen::Section {
                        target: crate::screen::Target::Note("Gate Mechanics.md".into()),
                        heading: "New rules".into(),
                    });
                    if undo {
                        let index = root.app.lookup.index().unwrap();
                        let gate = &index.items[index.at_path("Gate Mechanics.md").unwrap()];
                        root.app.world_notes.texts().step(
                            root.app.campaigns.active_id().unwrap(),
                            gate.entry.id,
                            Place::Lookup,
                            true,
                        );
                        cx.notify();
                    }
                    settings
                        .offered(root)
                        .unwrap()
                        .headings
                        .unwrap()
                        .names
                        .clone()
                })
            };
            let before = offered(shell, false);
            let after = offered(shell, true);
            assert!(
                before == ["Forced trips", "New rules"]
                    && after == ["Forced trips", "Reliability"]
                    && painted_in(shell, "Forced trips").contains("Every forced trip"),
                "the picker and the tile follow the same live edit and Undo: {before:?} / {after:?}"
            );
            // Reload leaves a clean note in the store for Undo after Lookup closes.
            let campaign = shell.campaign();
            let path = campaign.path.join("Gate Mechanics.md");
            let texts = shell.read_app(|app| app.world_notes.texts().clone());
            let index = shell.read_app(|app| app.lookup.index().unwrap());
            let gate = &index.items[index.at_path("Gate Mechanics.md").unwrap()];
            let id = gate.entry.id;
            texts.fail_writes(campaign.id, id, None);
            texts.view(&campaign, gate, Place::Lookup).unwrap();
            texts.edited(campaign.id, id, Place::Lookup, "My draft.");
            fs::write(&path, "## Forced trips\n\nFirst change.\n").unwrap();
            texts.save_now(campaign.id, id);
            let conflict = texts.disk(campaign.id, id).is_some();
            texts.reload(campaign.id, id).unwrap();
            shell.update_and_notify(|_| {});
            fs::write(&path, "## Forced trips\n\nSecond change.\n\n## Floods\n").unwrap();
            shell.reload_index(Some(id));
            let headings = offered(shell, false);
            let trips = painted_in(shell, "Forced trips");
            assert!(
                conflict
                    && texts.reloaded(campaign.id, id)
                    && trips.contains("Second change.")
                    && headings == ["Forced trips", "Floods"],
                "the tile and picker follow the next outside edit after reload: {trips} / {headings:?}"
            );

            // Open the current bytes, type and leave Lookup with only the tile showing.
            texts.reload(campaign.id, id).unwrap();
            texts.view(&campaign, gate, Place::Lookup).unwrap();
            let leaving = "## Forced trips\n\nOn leaving.\n";
            texts.edited(campaign.id, id, Place::Lookup, leaving);
            shell.update_and_notify(|_| {});
            shell.update_and_notify(|_| {});
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                leaving,
                "the plain tile does not delay saving on leave after reload"
            );
            let width = tile(shell, "Forced trips").size.width;
            let height = shell
                .expect_bounds("screen-grid", "room for tiles")
                .size
                .height;
            (width, height)
        },
    );
    assert!(
        views.minimum.1 < views.narrow.1
            && views.compact.0 < views.desktop.0
            && views.desktop.0 < views.full_4k.0
            && views.desktop.1 < views.tall.1,
        "the live section gains width and the grid gains height"
    );
}

/// A, an unrelated B, and Undo of A across two tiles on two notes (this session's, and a world
/// note of the DM's): B's words stay, and A's go back on screen with its data. A note Splat does
/// not write (a plain note) is read in the tile: two tiles on one roll table keep two results,
/// and a roll writes nothing to the note.
#[test]
fn section_tiles_on_two_notes_keep_their_own_steps_and_rolls() {
    let mut shell = Shell::sized("screen-section-notes", Seed::World, 1920.0, 1080.0);
    playing(&mut shell);
    new_session(&mut shell);
    shell.expect_index();
    let ferryman = uuid::Uuid::from_u128(0x5e55_1011);
    let root = shell.campaign().path;
    fs::create_dir_all(root.join("NPCs")).unwrap();
    fs::write(
        root.join("NPCs/Ferryman.md"),
        format!(
            "---\nsplat_schema: 2\nsplat_id: {ferryman}\nsplat_kind: world\nsplat_name: Ferryman\n\
             splat_world: {{type: npc, status: alive}}\n---\n\n# Ferryman\n\n## Crossings\n\n\
             The ferry runs at dawn.\n\n## Tolls\n\nTwo coppers a head.\n"
        ),
    )
    .unwrap();
    shell.reload_index(Some(ferryman));
    let ferry_file = root.join("NPCs/Ferryman.md");
    let original = fs::read(&ferry_file).unwrap();
    // The index knows the file but the first read can no longer open it.
    fs::write(&ferry_file, [0xff]).unwrap();
    let layout = sections_file(&[
        ("happened", 0, 0, 4, 5, r#""heading": "What happened""#),
        (
            "crossings",
            4,
            0,
            4,
            5,
            r#""note": "NPCs/Ferryman.md", "heading": "Crossings""#,
        ),
        (
            "trips",
            8,
            0,
            4,
            6,
            r#""note": "Gate Mechanics.md", "heading": "Forced trips""#,
        ),
        (
            "trips-2",
            0,
            5,
            4,
            6,
            r#""note": "Gate Mechanics", "heading": "Forced trips""#,
        ),
    ]);
    write_screen(&mut shell, &layout);
    let unreadable = painted_in(&mut shell, "Crossings");
    assert!(
        unreadable.contains("NPCs/Ferryman.md")
            && unreadable.contains("cannot read")
            && section_editor(&mut shell, "crossings").is_none(),
        "a failed first read names the file and stops the tile: {unreadable}"
    );
    fs::write(&ferry_file, original).unwrap();
    load_session(&mut shell, SESSION_WORDS);
    assert!(
        painted_in(&mut shell, "Crossings").contains("The ferry runs at dawn."),
        "a note's heading, by its path"
    );
    assert!(
        !painted_in(&mut shell, "Crossings").contains("Two coppers"),
        "the window ends at the next heading"
    );
    let tables = ["trips", "trips-2"];
    let both_tables_read = |shell: &mut Shell| {
        tables
            .iter()
            .all(|id| words_in_notes(shell, id).contains("Every forced trip rolls here."))
    };
    assert!(
        both_tables_read(&mut shell),
        "a note Splat does not write is read"
    );
    shell.press("alt-3 enter");
    assert!(painted(&mut shell).contains("This section is read-only. Open the note in Lookup."));
    shell.press("alt-1 enter");
    shell.type_text("Rain.");
    assert!(
        !painted(&mut shell).contains("This section is read-only."),
        "editing a different section ends the earlier read-only message"
    );
    shell.press("alt-2 enter");
    assert_eq!(focused_tile(&mut shell).as_deref(), Some("crossings"));
    shell.type_text("Fast.");
    let ferry = |shell: &mut Shell| {
        shell.read_app(|app| {
            let campaign = app.campaigns.active_id().unwrap();
            app.world_page
                .reader
                .texts()
                .words(campaign, ferryman)
                .unwrap()
        })
    };
    assert!(
        ferry(&mut shell).contains("dawn.\nFast."),
        "B's words: {:?}",
        ferry(&mut shell)
    );
    shell.press("alt-1 enter ctrl-z");
    assert!(
        !session_words(&mut shell).contains("Rain."),
        "Undo of A takes back A's words"
    );
    assert!(
        ferry(&mut shell).contains("dawn.\nFast."),
        "B's change stays"
    );
    assert!(
        !painted_in(&mut shell, "What happened").contains("Rain.")
            && !open_in(&mut shell, "happened").contains("Rain."),
        "A's words on screen go back with its data"
    );
    assert!(
        format!(
            "{}{}",
            painted_in(&mut shell, "Crossings"),
            open_in(&mut shell, "crossings")
        )
        .contains("Fast."),
        "B's words stay on screen"
    );
    shell.press("alt-2 enter ctrl-z");
    assert!(
        !ferry(&mut shell).contains("Fast."),
        "Undo in the World tile takes back its own edit"
    );
    shell.press("ctrl-y");
    // Rolls: each tile is its own reader.
    let gate = root.join("Gate Mechanics.md");
    let before = fs::read_to_string(&gate).unwrap();
    let rolls = crate::gui::kit::probe::find_all("Roll 1d20");
    assert_eq!(rolls.len(), 2, "each tile has the table's roll control");
    let trips_tile = |id: &str, name| Query::under(format!("screen-tile-notes-{id}-box"), name);
    shell.click(trips_tile("trips", "Roll 1d20"));
    let results = crate::gui::kit::probe::find_all(crate::gui::kit::markdown::ROLL_RESULT);
    assert_eq!(results.len(), 1, "one result, in the tile rolled");
    let trips = crate::gui::kit::probe::find_all("tile Forced trips");
    assert_eq!(trips.len(), 2);
    // In a tile a table runs to the text width: the tile less its scroll lane.
    for id in tables {
        let trip = shell.expect_bounds(trips_tile(id, "tile Forced trips"), "a tile with a table");
        let table = shell.expect_bounds(
            trips_tile(id, crate::gui::kit::markdown::TABLE),
            "the tile’s table",
        );
        assert!(trip.contains(&table.center()));
        assert!(
            (table.right() - (trip.right() - crate::gui::theme::SCROLL_BAR_WIDTH)).abs() < px(1.0),
            "the table {table:?} ends at the lane of {trip:?}"
        );
    }
    assert!(
        trips[0].contains(&results[0].center()) != trips[1].contains(&results[0].center()),
        "the result is in one tile on the table"
    );
    shell.expect_bounds(
        trips_tile("trips", crate::gui::kit::markdown::ROLL_RESULT),
        "the first tile rolled",
    );
    shell.click(trips_tile("trips-2", "Roll 1d20"));
    assert_eq!(
        crate::gui::kit::probe::find_all(crate::gui::kit::markdown::ROLL_RESULT).len(),
        2,
        "two tiles on one table keep two results"
    );
    // Roll and the field for the DM's own dice share a top and a bottom, and the result line
    // starts the paragraph gap `S` under them.
    for id in tables {
        let roll = shell.expect_bounds(trips_tile(id, "Roll 1d20"), "one roll in each tile");
        let typed = shell.expect_bounds(
            trips_tile(id, "Your roll for Forced trip"),
            "the field for the DM’s own roll",
        );
        let result = shell.expect_bounds(
            trips_tile(id, crate::gui::kit::markdown::ROLL_RESULT),
            "one result in each tile",
        );
        assert!(
            (roll.top() - typed.top()).abs() < px(0.5)
                && (roll.bottom() - typed.bottom()).abs() < px(0.5),
            "Roll {roll:?} and the field {typed:?} share a top and a bottom"
        );
        // A control's name is on its frame's inside: its edge is a hairline further out.
        let below = roll.bottom() + crate::gui::theme::HAIRLINE_WIDTH;
        assert!(
            (result.top() - below - crate::gui::theme::S).abs() < px(0.5),
            "the result {result:?} is `S` under Roll {roll:?}"
        );
    }
    shell.update_app(|app| app.world_page.reader.texts().save_pending());
    assert_eq!(
        fs::read_to_string(&gate).unwrap(),
        before,
        "a roll writes nothing to the note"
    );
    shell.capture("screen-section-notes__01-two-notes-two-rolls__1920x1080");

    // A save fault keeps the editor. Losing the file or meeting another version
    // stops only this tile, and restoring the file lets the same words save.
    let campaign = shell.campaign();
    let texts = shell.read_app(|app| app.world_notes.texts().clone());
    shell.press("alt-2 enter");
    shell.type_text("Beacon.");
    texts.fail_writes(campaign.id, ferryman, Some(28));
    shell.press("ctrl-s");
    shell.capture("screen-section-notes__03-failed__1920x1080");
    let failed = painted_in(&mut shell, "Crossings") + &open_in(&mut shell, "crossings");
    texts.fail_writes(campaign.id, ferryman, None);
    shell.press("ctrl-s");
    assert!(
        failed.contains("Disk is full")
            && failed.contains("Beacon.")
            && !painted_in(&mut shell, "Crossings").contains("Disk is full")
            && fs::read_to_string(&ferry_file).unwrap().contains("Beacon."),
        "a failed World tile keeps the words and Ctrl+S retries: {failed}"
    );
    let saved = fs::read_to_string(&ferry_file).unwrap();
    shell.type_text("Before.");
    let outside = format!("{saved}Outside.\n");
    fs::write(&ferry_file, &outside).unwrap();
    shell.press("ctrl-s");
    shell.type_text("After.");
    shell.press("ctrl-s");
    assert!(
        shell.has_target("Choose in Lookup")
            && ferry(&mut shell).contains("Before.After.")
            && fs::read_to_string(&ferry_file).unwrap() == outside,
        "a conflict during typing leaves this section editing its local draft"
    );
    shell.press("alt-1");
    fs::write(&ferry_file, &saved).unwrap();
    texts.reload(campaign.id, ferryman).unwrap();
    shell.reload_index(Some(ferryman));
    for (outside, choice) in [
        (None, "Copy draft text"),
        (Some("Changed."), "Choose in Lookup"),
    ] {
        let held = format!("## Crossings\n\nHeld for {choice}.\n");
        texts.edited(
            campaign.id,
            ferryman,
            crate::world::texts::Place::World,
            &held,
        );
        match outside {
            None => fs::remove_file(&ferry_file).unwrap(),
            Some(words) => fs::write(&ferry_file, format!("{saved}{words}")).unwrap(),
        }
        texts.save_now(campaign.id, ferryman);
        shell.update_and_notify(|_| {});
        let state = if outside.is_none() {
            "missing"
        } else {
            "conflict"
        };
        shell.capture(&format!("screen-section-notes__04-{state}__1920x1080"));
        let stopped = painted_in(&mut shell, "Crossings");
        assert!(
            shell
                .bounds(choice)
                .is_some_and(|at| tile(&mut shell, "Crossings").contains(&at.center()))
                && !stopped.contains("Held for")
                && section_editor(&mut shell, "crossings").is_none()
                && both_tables_read(&mut shell),
            "only the affected World tile stops and offers recovery: {choice} / {stopped}"
        );
        if outside.is_none() {
            let before = shell.expect_unclipped(choice);
            shell.click(choice);
            shell.settle();
            assert_eq!(
                (shell.bounds(choice), shell.bounds("Copied")),
                (Some(before), Some(before)),
                "the copy confirmation keeps the button’s name and size"
            );
            assert_eq!(
                shell.clipboard_text().as_deref(),
                Some(held.as_str()),
                "copy returns the entire missing note draft"
            );
        } else {
            let mut screen: serde_json::Value = serde_json::from_str(&layout).unwrap();
            screen["grids"][0]["tiles"]
                .as_array_mut()
                .unwrap()
                .push(serde_json::json!({
                    "id": "far", "col": 0, "row": 30, "cols": 6, "rows": 6,
                    "kind": "lookup"
                }));
            write_screen(&mut shell, &screen.to_string());
            shell.click(choice);
            assert!(
                painted_in(&mut shell, "Lookup").contains("Ferryman"),
                "the conflict opens the distant reader"
            );
            shell.press("alt-2");
            crate::gui::pages::party::tests::tab_to_entry(&mut shell, choice);
            shell.press("enter");
            assert!(
                painted_in(&mut shell, "Lookup").contains("Ferryman"),
                "Enter reveals the conflict reader"
            );
            shell.press("alt-2");
            write_screen(&mut shell, &layout);
        }
        fs::write(&ferry_file, &saved).unwrap();
        texts.reload(campaign.id, ferryman).unwrap();
        shell.reload_index(Some(ferryman));
    }

    // A sync leaves repeated headings in an editable world note and a plain note. Both
    // spellings of the table's path must lead to the actual file, including its extension.
    for (file, heading) in [(&ferry_file, "Crossings"), (&gate, "Forced trips")] {
        let words = fs::read_to_string(file).unwrap();
        fs::write(file, format!("{words}\n\n## {heading}\n\nAnother place.\n")).unwrap();
    }
    shell.update_app(|app| app.world_page.reader.texts().check_next_poll());
    shell.reload_index(Some(ferryman));
    shell.capture("screen-section-notes__02-repeated__1920x1080");
    shell.click("Show file: NPCs/Ferryman.md");
    let links = crate::gui::kit::probe::find_all("Show file: Gate Mechanics.md");
    assert_eq!(links.len(), 2, "both table tiles offer the file");
    for link in links {
        shell.click_at(link.center());
    }
    let gate_url = crate::design::outcome::file_url(&gate).unwrap();
    assert_eq!(
        shell.read(|root| root.opened_files.clone()),
        [
            crate::design::outcome::file_url(&ferry_file).unwrap(),
            gate_url.clone(),
            gate_url,
        ],
        "each tile opens its own file"
    );
}

/// A heading the note does not have: the tile says so by name with `Add the heading`, which
/// appends it as a text step of the note (Ctrl+Z takes it back); a section with no line yet has
/// `Write here`. When the session being played changes to a new one, the tile follows to the new
/// note's heading: an old session's words are never shown.
#[test]
fn a_missing_heading_and_the_next_session() {
    let mut shell = plain_session_screen("screen-section-missing", (1920.0, 1080.0));
    write_screen(
        &mut shell,
        &sections_file(&[
            ("npcs", 0, 0, 4, 4, r#""heading": "NPCs""#),
            ("happened", 4, 0, 4, 4, r#""heading": "What happened""#),
        ]),
    );
    load_session(&mut shell, SESSION_WORDS);
    let missing = painted_in(&mut shell, "NPCs");
    assert!(
        missing.contains("No “NPCs” heading in this session’s note."),
        "the tile says what is missing, by name: {missing}"
    );
    shell.capture("screen-section-missing__01-no-heading__1920x1080");
    shell.click_through(&["Choose heading…", "Open threads"]);
    assert_eq!(
        session_words(&mut shell),
        SESSION_WORDS,
        "choosing another heading changes only the pin"
    );
    let undo = undo_named(&mut shell, "Undo change to settings");
    shell.click(&undo);
    shell.click("Add the heading");
    let added = session_words(&mut shell);
    assert!(
        added.starts_with(SESSION_WORDS) && added.ends_with("\n\n## NPCs\n"),
        "the heading is appended: {added:?}"
    );
    assert_eq!(focused_tile(&mut shell).as_deref(), Some("npcs"));
    shell.type_text("Hobb the miller.");
    assert!(session_words(&mut shell).ends_with("## NPCs\nHobb the miller."));
    shell.capture("screen-section-missing__02-added__1920x1080");
    shell.press("ctrl-z ctrl-z");
    assert_eq!(
        session_words(&mut shell),
        SESSION_WORDS,
        "Ctrl+Z takes back the words, then the heading"
    );
    assert!(painted_in(&mut shell, "NPCs").contains("No “NPCs” heading"));
    // A heading the note's own reading would not find at its end (the note ends in an open
    // code block): the tile says why, offers no way to add it, and the note stays as it is.
    load_session(&mut shell, "## What happened\n\n```\nlet x = 1;\n");
    let npcs = painted_in(&mut shell, "NPCs");
    assert!(
        npcs.contains("Splat cannot add it") && !npcs.contains("Add the heading"),
        "a heading that would not read as one is not added: {npcs}"
    );
    // The section's only line goes by an outside change while the DM writes in it: the caret
    // stands at the one place before the next heading, and the next letter is a new line of
    // the section there, never a change of the next heading.
    load_session(&mut shell, "## NPCs\nRook\n## Loot\nGold\n");
    shell.press("alt-1 enter");
    assert!(
        section_editor(&mut shell, "npcs").is_some(),
        "the DM writes in the section"
    );
    load_session(&mut shell, "## NPCs\n## Loot\nGold\n");
    shell.type_text("x");
    assert_eq!(
        session_words(&mut shell),
        "## NPCs\nx\n## Loot\nGold\n",
        "the next letter is a new line of the section, before the next heading"
    );
    // A heading with nothing under it, before the next heading: `Write here`.
    load_session(
        &mut shell,
        "## What happened\n## Open threads\n\n- Who cut the ropes?\n",
    );
    assert!(painted_in(&mut shell, "What happened").contains("Nothing under “What happened” yet"));
    shell.press("alt-2 enter");
    assert_eq!(
        session_words(&mut shell),
        "## What happened\n\n## Open threads\n\n- Who cut the ropes?\n",
        "a line under the heading"
    );
    shell.type_text("Fog.");
    let fog = session_words(&mut shell);
    assert!(
        fog.starts_with("## What happened\nFog.\n## Open threads"),
        "{fog:?}"
    );
    // The next session: the tile follows to its note.
    load_session(&mut shell, SESSION_WORDS);
    shell.update_app(|app| app.sessions.save_pending());
    let old = session_file(&mut shell);
    let old_session = shell.selected_session();
    new_session(&mut shell);
    // The DM opens the old session's note on Sessions: the tile still shows the one played.
    shell.update_and_notify(|root| root.app.sessions.select(old_session));
    let words = painted_in(&mut shell, "What happened");
    assert!(
        !words.contains("Wolves at the ford."),
        "an old session's words are never shown: {words}"
    );
    assert_ne!(
        session_file(&mut shell),
        old,
        "the new session's note is open"
    );
    shell.capture("screen-section-missing__03-next-session__1920x1080");
    // An Arrange preview reads tonight's section without replacing the session open in Prep.
    load_session(
        &mut shell,
        "## What happened\n\nThe boats left at sunset.\n",
    );
    shell.update_app(|app| app.sessions.save_pending());
    shell.click("Arrange");
    shell.update_and_notify(|root| root.app.sessions.select(old_session));
    assert_eq!(shell.selected_session(), old_session);
    assert!(painted_in(&mut shell, "What happened").contains("The boats left at sunset."));
    shell.expect_no_target("Add the heading", "Arrange cannot edit the note");
    shell.click("Done");
    assert_ne!(session_file(&mut shell), old);
    // The DM switches to a synced session while composing in the tile, after words not saved
    // yet. The tile stays on the note it composes in, and Sessions keeps that draft open, until
    // the composition ends (`tiles::Composing`); the letters land where they were composed, the
    // note is saved with them, and only then does the tile follow to the newer note. Each file
    // holds exactly its own words.
    load_session(&mut shell, SESSION_WORDS);
    let first = session_file(&mut shell);
    let first_session = shell.selected_session();
    let saved = fs::read_to_string(&first).unwrap();
    let prefix = saved
        .strip_suffix(SESSION_WORDS)
        .expect("the file holds the words")
        .to_owned();
    shell.press("alt-2 enter");
    shell.type_text("Rain");
    let typed = session_words(&mut shell);
    assert!(
        typed.contains("Rain"),
        "the DM writes in the tile: {typed:?}"
    );
    let note = section_note(&mut shell, "happened");
    shell.update(move |_, window, cx| note.compose("か", window, cx));
    let newer = uuid::Uuid::from_u128(0x5e55_0999);
    let synced: String = saved
        .split_inclusive('\n')
        .map(|line| {
            if line.starts_with("session_id:") {
                format!("session_id: {newer}\n")
            } else if line.starts_with("session_number:") {
                "session_number: 99\n".to_owned()
            } else {
                line.to_owned()
            }
        })
        .collect();
    let newer_file = first.with_file_name("99 Synced.md");
    fs::write(&newer_file, &synced).unwrap();
    shell.update_and_notify(|root| root.app.sessions.scan_folder_now());
    assert_eq!(
        shell.update_app(|app| app.sessions.gv_played()),
        first_session,
        "a sync alone cannot switch play"
    );
    shell.update_and_notify(|root| assert!(root.app.sessions.switch_play(newer)));
    assert_eq!(
        shell.update_app(|app| app.sessions.played_session()),
        crate::sessions::page::Played::Session(newer),
        "the synced session is the one played"
    );
    assert_eq!(
        shell.selected_session(),
        first_session,
        "the note composed in stays open"
    );
    let note = section_note(&mut shell, "happened");
    shell.update(move |_, window, cx| note.commit("楓", window, cx));
    assert_eq!(
        shell.selected_session(),
        Some(newer),
        "after the composition, the tile follows to the newer note"
    );
    assert_eq!(
        fs::read_to_string(&first).unwrap(),
        format!("{prefix}{}", typed.replacen("Rain", "Rain楓", 1)),
        "the note composed in holds the words and the letters, saved"
    );
    assert_eq!(
        fs::read_to_string(&newer_file).unwrap(),
        synced,
        "the newer note holds its own words only"
    );
    assert!(
        !painted_in(&mut shell, "What happened").contains("Rain"),
        "the tile shows the newer note"
    );
}

/// Each state of the section tile at each size: words in a wide and in a narrow tall span, a
/// section with no line yet, a heading the note does not have, a note that is not there, and a
/// tile with the keyboard. A frame where nothing changed reads no note's headings again.
#[test]
fn section_tile_states() {
    for window in SIZES {
        let name = sized("screen-section-states", window);
        let mut shell = Shell::with_size(&name, Seed::World, size(px(window.0), px(window.1)));
        playing(&mut shell);
        new_session(&mut shell);
        shell.expect_index();
        // The note with the missing heading is long: a frame that read its headings again
        // would cost with its length.
        let campaign = shell.campaign().path;
        let gate = campaign.join("Gate Mechanics.md");
        let lore: String = (1..=400)
            .map(|line| format!("Lore line {line}: the gate hums at dusk.\n"))
            .collect();
        let words = fs::read_to_string(&gate).unwrap();
        // Read through the app's own check of the files (`Shell::outside_change_of`).
        shell.outside_change_of(
            "Gate Mechanics.md",
            format!("{words}\n## Lore\n\n{lore}").as_bytes(),
            |root| {
                root.app.lookup.index().is_some_and(|index| {
                    index
                        .at_path("Gate Mechanics.md")
                        .is_some_and(|at| index.items[at].entry.body.contains("Lore line 400"))
                })
            },
        );
        // The grid, with the headings of the tiles `happened` and `plan`.
        let screen = |happened: &str, plan: &str| {
            let (happened, plan) = (
                format!(r#""heading": "{happened}""#),
                format!(r#""heading": "{plan}""#),
            );
            sections_file(&[
                ("happened", 0, 0, 6, 4, &happened),
                ("threads", 6, 0, 3, 8, r#""heading": "Open threads""#),
                ("plan", 9, 0, 3, 2, &plan),
                ("npcs", 9, 2, 3, 3, r#""heading": "NPCs""#),
                (
                    "gone",
                    0,
                    4,
                    6,
                    2,
                    r#""note": "World/Gone.md", "heading": "Ships""#,
                ),
                (
                    "trips",
                    0,
                    6,
                    6,
                    4,
                    r#""note": "Gate Mechanics.md", "heading": "Forced trips""#,
                ),
                // One tile per heading of a note Splat reads, and a heading it does not have,
                // in words too long for the title line: the title is cut, and the note's name
                // has no room.
                (
                    "reliability",
                    6,
                    8,
                    6,
                    2,
                    r#""note": "Gate Mechanics.md", "heading": "Reliability""#,
                ),
                (
                    "ships",
                    9,
                    5,
                    3,
                    3,
                    r#""note": "Gate Mechanics.md", "heading": "Ships that crossed the strait in the great autumn storm""#,
                ),
            ])
        };
        write_screen(&mut shell, &screen("What happened", "Recap"));
        // What happened runs past its tile: the body scrolls.
        let long: String = (1..=12)
            .map(|day| format!("Day {day}: the road north, rain and mud.\n\n"))
            .collect();
        load_session(
            &mut shell,
            // Recap has blank lines only under it: nothing under it yet.
            &format!(
                "## Recap\n\n\n{}",
                SESSION_WORDS
                    .replace(
                        "- Who cut the ropes?\n",
                        "- Who cut the ropes?\n- Where did the cart go?\n- Who paid the toll?\n\
                         - Who lit the fires?\n"
                    )
                    .replace(
                        "The ferry ropes were cut.\n\n",
                        &format!("The ferry ropes were cut.\n\n{long}")
                    )
            ),
        );
        let words = painted(&mut shell);
        for state in [
            "Wolves at the ford.",
            "Nothing under “Recap” yet",
            "No “NPCs” heading in this session’s note.",
            "No note at “World/Gone.md”.",
            "Change section…",
            "Every forced trip rolls here.",
            "No “Ships that crossed the strait in the great autumn storm” heading in “Gate Mechanics”.",
        ] {
            assert!(words.contains(state), "{state}: {words}");
        }
        let threads = tile(&mut shell, "Open threads");
        let close = one_target(&mut shell, "Tab actions for Open threads");
        let change = shell.expect_bounds(
            Query::under("screen-tile-notes-threads-box", "Change section…"),
            "the narrow tile keeps Change section",
        );
        assert!(threads.contains(&change.center()));
        assert_eq!(change.top(), close.top(), "one row of section controls");
        assert!(
            change.size.width >= MIN_TARGET
                && change.size.height >= MIN_TARGET
                && change.right() <= threads.right() - crate::gui::theme::SCROLL_BAR_WIDTH,
            "Change section fits the header: {change:?} in {threads:?}"
        );
        assert_eq!(
            change.size.width,
            crate::gui::theme::Density::Read.control(),
            "the icon keeps space for the source name"
        );
        assert!(
            close.left() >= threads.left(),
            "the close button stays clear of the adjacent tile’s scroll lane: {close:?}, {threads:?}"
        );
        let ships = tile(&mut shell, "Ships");
        wrong_reference(&mut shell, ships, "No note at “World/Gone.md”.", &[]);
        // A heading the note does not have is a wrong reference too, with its way to mend it.
        let npcs = tile(&mut shell, "NPCs");
        wrong_reference(
            &mut shell,
            npcs,
            "No “NPCs” heading in this session’s note.",
            &[],
        );
        // The source immediately follows the heading in the same caption.
        let trips = tile(&mut shell, "Forced trips");
        let titles = shell
            .texts()
            .into_iter()
            .filter(|(text, bounds)| {
                text.contains("Gate Mechanics") && trips.contains(&bounds.center())
            })
            .collect::<Vec<_>>();
        assert_eq!(titles.len(), 1, "one source: {titles:?}");
        assert!(titles[0].0.starts_with("Forced trips · Gate Mechanics"));
        assert!(titles[0].1.right() <= trips.right() - crate::gui::theme::SCROLL_BAR_WIDTH);
        let change = shell.expect_unclipped("id:screen-notes-4:gone-view-change-section");
        assert!(
            ships.contains(&change.center()),
            "the repair link is in the broken tile"
        );
        let suffix = dims(window);
        shell.capture(&format!("screen-section-states__01-states__{suffix}"));
        shell.press("alt-1 enter");
        shell.capture(&format!("screen-section-states__02-focused__{suffix}"));
        // The capture saves the note. Draw with an index that includes that save before
        // measuring a quiet frame, so a late reload cannot count as work on an idle screen.
        shell.new_index_in_one_frame();
        shell.settle();
        let read = splat_content_ui::note_draft::headings::headings_read();
        crate::sessions::page::NOTE_SCANS.set(0);
        assert!(!shell.closed_after_a_frame(), "the quiet frame was drawn");
        assert_eq!(
            splat_content_ui::note_draft::headings::headings_read(),
            read,
            "a frame where nothing changed reads no headings"
        );
        assert_eq!(
            crate::sessions::page::NOTE_SCANS.get(),
            0,
            "a frame where nothing changed goes through no list of session notes"
        );
        // The note editor's link picker in a tile on this session's note (`Recap`, a narrow span
        // at the grid's right edge): `/` opens it at the `/`, inside the window; a command acts on
        // the note's one draft; Escape closes it, and the caret stays in the tile.
        shell.click("Write here");
        assert_eq!(focused_tile(&mut shell).as_deref(), Some("plan"));
        shell.type_text("/");
        for prefix in [
            "Link a note",
            "Create NPC",
            "Create location",
            "Create organization",
            "Create event",
            "Create storyline",
            "Generate NPC",
            "Image from a file…",
        ] {
            let name = shell.target_starting(prefix);
            shell.expect_unclipped(&name);
        }
        shell.capture(&format!("screen-section-states__05-slash-menu__{suffix}"));
        shell.type_text("lin");
        shell.press("enter");
        shell.type_text("gate");
        shell.expect_bounds("Link picker", "the picker finds the note");
        shell.press("enter");
        let words = session_words(&mut shell);
        let recap = crate::sessions::section(&words, "Recap").expect("the heading");
        assert!(
            words[recap.words].starts_with("[[Gate"),
            "the link goes into the note's one draft, where the / was: {words:?}"
        );
        shell.type_text(" [[ga");
        shell.expect_bounds("Link picker", "the picker opens");
        shell.press("escape");
        shell.expect_no_target("Link picker", "Escape closes the picker");
        assert_eq!(
            focused_tile(&mut shell).as_deref(),
            Some("plan"),
            "the keyboard stays in the tile"
        );
        let (caret, shown) = section_read(&mut shell, "plan");
        assert!(
            shown.start <= caret.start && caret.end <= shown.end,
            "the caret stays in the window: {caret:?} {shown:?}"
        );
        shell.type_text("x");
        let words = session_words(&mut shell);
        let recap = crate::sessions::section(&words, "Recap").expect("the heading");
        assert!(
            words[recap.words].trim_end().ends_with("]] [[gax"),
            "Escape leaves the words, and they go on at the caret: {words:?}"
        );
        // The picker belongs to the editor it opened in: once the tile shows another heading, it
        // reads as closed. The body's scroll place belongs to its note and heading too: another
        // heading starts at the top.
        shell.type_text(" /");
        shell.expect_bounds("Link picker", "the picker opens");
        // The picker ends when its tile leaves the screen: after a change of grid and back it does
        // not show again without a key. A new `/` in the tile opens it again.
        shell.press("ctrl-2");
        assert_eq!(grid_shown(&mut shell), "Party");
        shell.press("ctrl-1");
        assert_eq!(grid_shown(&mut shell), "Notes");
        shell.expect_no_target("Link picker", "a change of grid and back ended the picker");
        shell.press("alt-3 enter");
        assert_eq!(focused_tile(&mut shell).as_deref(), Some("plan"));
        shell.type_text(" /");
        shell.expect_bounds("Link picker", "a new / opens it again");
        let scrolled = tab_state(&mut shell, "happened", |state| state.body.offset().y);
        assert!(
            scrolled < px(0.0),
            "What happened is scrolled: {scrolled:?}"
        );
        write_screen(&mut shell, &screen("what happened", "Open threads"));
        shell.expect_no_target(
            "Link picker",
            "the picker of an editor no longer shown is closed",
        );
        assert_eq!(
            tab_state(&mut shell, "happened", |state| state.body.offset().y),
            px(0.0),
            "another heading starts at the top"
        );
        // The settings of the tile on a note that is not there (Arrange mode, its `Settings`):
        // the path names no note; the heading is chosen from the note's headings once the
        // path names one; `Save` waits for a heading, and writes the note and the heading the
        // form shows.
        shell.click_through(&["Arrange", "Change section… · Ships"]);
        let words = painted(&mut shell);
        assert!(words.contains("Change section · Ships"), "{words}");
        assert!(words.contains("No note at this path."), "{words}");
        shell.capture(&format!("screen-section-states__03-settings__{suffix}"));
        shell.expect_unclipped("Save without a matching note");
        shell.replace_in("id:screen-section-note", "gate mech");
        shell.expect_unclipped("Gate Mechanics.md");
        shell.click("Gate Mechanics.md");
        shell.expect_no_target("Save without a matching note", "the selected path resolves");
        assert!(
            painted(&mut shell).contains("Finds “Gate Mechanics”."),
            "the path names the note"
        );
        shell.click("id:screen-section-heading");
        shell.press("ctrl-a backspace");
        assert!(
            painted(&mut shell).contains("Choose or type a heading."),
            "Save waits for a heading"
        );
        shell.click("id:screen-section-headings");
        shell.capture(&format!("screen-section-states__04-headings__{suffix}"));
        let choices = shell.expect_unclipped("Headings");
        let save = shell.expect_unclipped("id:screen-settings-save");
        assert!(
            choices.bottom() <= save.top(),
            "the list leaves Save in reach"
        );
        // The note's headings in its order: `Forced trips`, `Reliability`, then `Lore`.
        let rows = ["Forced trips", "Reliability", "Lore"].map(|heading| {
            shell
                .bounds(&format!("id:screen-section-headings-menu-{heading}"))
                .unwrap_or_else(|| panic!("the row {heading}"))
                .top()
        });
        assert!(
            rows[0] < rows[1] && rows[1] < rows[2],
            "the rows are the note's headings in its order: {rows:?}"
        );
        shell.click_through(&[
            "id:screen-section-headings-menu-Forced trips",
            "id:screen-settings-save",
            "Done",
        ]);
        let path = shell.read_app(|app| app.screen.file().expect("a campaign"));
        let file: serde_json::Value =
            serde_json::from_str(&path.read_to_string().expect("the file")).expect("JSON");
        let gone = file["grids"][0]["tiles"]
            .as_array()
            .expect("the tiles")
            .iter()
            .find(|tile| tile["id"] == "gone")
            .expect("the tile");
        assert_eq!(
            (&gone["tabs"][0]["note"], &gone["tabs"][0]["heading"]),
            (
                &serde_json::json!("Gate Mechanics.md"),
                &serde_json::json!("Forced trips")
            ),
            "Save writes the note and the heading the form shows"
        );
        assert_eq!(
            painted(&mut shell)
                .matches("Every forced trip rolls here.")
                .count(),
            2,
            "the tile shows the section chosen"
        );

        // Leave room to scroll the grid in either direction behind a long section.
        write_screen(
            &mut shell,
            &sections_file(&[
                ("road", 0, 0, 6, 4, r#""heading": "What happened""#),
                ("plan", 0, 30, 6, 2, r#""heading": "Recap""#),
            ]),
        );
        let body = tab_state(&mut shell, "road", |state| state.body.clone());
        let grid = shell.expect_bounds("screen-grid", "the page scroll");
        let wheel = |lines| gpui::ScrollDelta::Lines(gpui::point(0.0, lines));
        let top = body.bounds().top();
        shell.scroll(grid.center(), wheel(-1.0), Modifiers::default());
        let view = body.bounds();
        assert!(view.top() < top, "scrolling outside tiles moves the grid");
        let at = view.center();
        shell.scroll(at, wheel(-1.0), Modifiers::default());
        assert!(body.offset().y < px(0.0), "the wheel scrolls the section");
        assert_eq!(body.bounds(), view, "the wheel leaves the grid in place");
        for (direction, end) in [(-1.0, -body.max_offset().y), (1.0, px(0.0))] {
            let view = body.bounds();
            let swipe = |phase| {
                gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                    position: view.center(),
                    delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(direction * 4000.0))),
                    touch_phase: phase,
                    ..Default::default()
                })
            };
            shell.pointer_batch(vec![swipe(gpui::TouchPhase::Started)]);
            assert_eq!(body.offset().y, end, "the swipe reaches the section's end");
            assert_eq!(body.bounds(), view, "the swipe leaves the grid in place");
            shell.pointer_batch(vec![
                swipe(gpui::TouchPhase::Moved),
                swipe(gpui::TouchPhase::Ended),
            ]);
            assert_eq!(body.bounds(), view, "the same swipe stays in the section");
            shell.scroll(view.center(), wheel(direction), Modifiers::default());
            assert_eq!(body.offset().y, end);
            assert!(
                (body.bounds().top() - view.top()) * direction > px(0.0),
                "a fresh wheel step at the end moves the grid"
            );
        }
    }
}

/// The DM screen's model as read now, by the tile's id in the grid shown.
fn place_of(shell: &mut Shell, tile: &str) -> Option<crate::screen::Place> {
    shell.read_app(|app| {
        app.screen.screen().ok().and_then(|screen| {
            screen
                .grids()
                .iter()
                .find_map(|grid| grid.tile(&crate::screen::TileId(tile.into())))
                .map(|tile| tile.place)
        })
    })
}

fn arranging(shell: &mut Shell) -> bool {
    shell.read(|root| root.pages.screen.mode.last().arranging())
}

/// A removal stays available after a move. Opening the history must still leave
/// enough grid to see the selected tile, even in the smallest window.
#[test]
fn arrange_results_layout() {
    let fight_before = std::cell::Cell::new(None);
    let views = crate::gui::harness::layout(
        "screen-arrange-results",
        Seed::Campaign,
        |shell| {
            playing(shell);
            write_screen(shell, NO_LOOKUP);
            shell.click("Arrange");
            for n in 2..=4 {
                shell.click_through(&["Add grid", &format!("Keep Grid {n}")]);
            }
            shell.press("ctrl-1");
            fight_before.set(Some(
                place_of(shell, "fight").expect("the original Fight tile"),
            ));
            shell.click("Remove tile “Fight”");
            shell.press("alt-1 down f6");
            assert_eq!(
                shell
                    .read_window(|window, _| crate::gui::kit::pane_step::keyboard_pane(window))
                    .as_deref(),
                Some("screen-page"),
                "F6 reaches the band"
            );
            assert!(
                footer_words(shell).contains("Ctrl+Z"),
                "the band keeps the layout shortcut"
            );
            shell.press("ctrl-z");
            assert_eq!(place_of(shell, "party").unwrap().row(), 0);
            shell.press("alt-1 down");
            shell.click("Add tile");
            assert!(
                footer_words(shell).contains("Ctrl+Z"),
                "an Arrange menu keeps layout Undo labelled"
            );
            shell.press("ctrl-z");
            assert_eq!(
                place_of(shell, "party").unwrap().row(),
                0,
                "an Arrange menu keeps layout Undo"
            );
            shell.expect_no_target("Empty tile", "Undo closes the old menu");
            shell.press("alt-1 down");
            assert_eq!(place_of(shell, "party").unwrap().row(), 1);
            assert!(place_of(shell, "fight").is_none());
        },
        |shell| {
            let grid = shell.expect_unclipped("screen-grid");
            let results = shell.expect_unclipped("DM screen results");
            let width = tile(shell, "Party").size.width;
            assert!(grid.bottom() <= results.top());
            shell.expect_unclipped("Undo move “Party”");
            shell.expect_no_target("Undo remove tile “Fight”", "only the latest move shows");
            assert!(results.size.height <= crate::gui::theme::Density::Read.row() * 3.);
            shell.click("4 older results");
            shell.expect_unclipped("Undo remove tile “Fight”");
            assert_eq!(shell.expect_unclipped("screen-grid"), grid);
            shell.click("Undo remove tile “Fight”");
            assert_eq!(place_of(shell, "fight"), fight_before.take());
            // The strip owns the round. The restored tile shows the sides and injuries.
            let round = shell.read_run(|run| run.state_words(false));
            let words = painted(shell);
            assert_eq!(words.matches("Round ").count(), 1, "{words}");
            assert!(words.lines().any(|word| word == round));
            let fight = painted_in(shell, "Fight");
            assert!(
                fight.contains("Party ") && fight.contains("Bloodied: Kestrel"),
                "the restored Fight tile shows the live summary: {fight}"
            );
            assert_eq!(place_of(shell, "party").unwrap().row(), 1, "the move stays");
            shell.click("Undo move “Party”");
            assert_eq!(place_of(shell, "party").unwrap().row(), 0);
            (grid.size.height, width)
        },
    );
    assert!(views.minimum.0 < views.narrow.0);
    assert!(views.compact.0 < views.desktop.0 && views.compact.1 < views.desktop.1);
    assert!(views.desktop.0 < views.tall.0 && views.tall.1 < views.full_4k.1);
}

/// Arrange mode by the pointer: `Arrange` turns it on; a drag on a tile moves an outline at whole
/// cells, in the accent over free cells and `Taken` over another tile; a release over taken
/// cells puts the tile back, over free ones moves it, with its result and `Undo` in the page's
/// footer; Undo puts back the file's bytes; an Undo after a change from outside puts nothing
/// back and says why.
#[test]
fn arrange_mode_moves_a_tile_by_the_pointer() {
    const PLACES: &str = r#"{ "version": 1, "grids": [ { "id": "table", "name": "Table", "tiles": [
  { "id": "party", "col": 0, "row": 0, "cols": 4, "rows": 3, "kind": "party" },
  { "id": "fight", "col": 4, "row": 0, "cols": 3, "rows": 2, "kind": "run" },
  { "id": "what-happened", "col": 7, "row": 0, "cols": 4, "rows": 5, "kind": "section",
    "heading": "What happened" }
] } ] }"#;
    use crate::gui::harness::MouseInput::{Down, Move, Up};
    let none = Modifiers::default();
    for window in SIZES {
        let suffix = dims(window);
        let mut shell = at(&sized("screen-arrange", window), window);
        playing(&mut shell);
        // The places this test was written for: the party, the fight beside it, and a section
        // tile at the fight's right, with free cells under the fight.
        write_screen(&mut shell, PLACES);
        let row_press = row_press(&mut shell, "table", "party", 0);
        let first = shell.read_app(|app| app.party.reader.members[0].name.clone());
        shell.click("Arrange");
        assert!(arranging(&mut shell), "Arrange turns Arrange mode on");
        // Actual contents, without the commands that open the sheet or the fight.
        shell.expect_no_target(&row_press, "the preview cannot open a sheet");
        shell.expect_no_target(
            "id:screen-table-fight-open-fight",
            "the preview cannot open the fight",
        );
        assert!(painted_in(&mut shell, "Party").contains(first.split_whitespace().next().unwrap()));
        let words = painted(&mut shell);
        let round = shell.read_run(|run| run.state_words(false));
        assert_eq!(words.matches("Round ").count(), 1, "{words}");
        assert!(words.lines().any(|word| word == round));
        let tile_words = painted_in(&mut shell, "Fight");
        assert!(
            tile_words.contains("Party ") && tile_words.contains("Bloodied: Kestrel"),
            "{tile_words}"
        );
        shell.capture(&format!("screen-arrange__01-idle__{suffix}"));
        let from = place_of(&mut shell, "fight").expect("the fight");
        let fight = shell.expect_bounds("move Fight", "the fight's cover");
        let party = shell.expect_bounds("move Party", "the party's cover");
        // A row and its gap: the party's tile is a row taller than the fight's.
        let row = tile(&mut shell, "Party").size.height - tile(&mut shell, "Fight").size.height;
        // A column and its gap: the fight's tile spans three.
        let column = tile(&mut shell, "Fight").size.width / 3.0;
        // One column right and five rows down: free (the built-in section tile is at the fight's
        // right, five rows tall, and the Lookup tile under the party). Both of the tile's
        // coordinates change, so a drag that kept either one is seen.
        shell.mouse(Down, fight.center(), none);
        let free = gpui::point(fight.center().x + column, fight.center().y + row * 5.0);
        shell.mouse(Move, free, none);
        shell.expect_bounds("drag outline", "the outline over free cells");
        shell.capture(&format!("screen-arrange__02-drag-free__{suffix}"));
        // A move over one compatible tile offers an exchange.
        shell.mouse(Move, party.center(), none);
        shell.expect_bounds("drag outline swap", "the outline shows the available swap");
        shell.capture(&format!("screen-arrange__03-drag-taken__{suffix}"));
        shell.mouse(Up, party.center(), none);
        assert_eq!(place_of(&mut shell, "party"), Some(from));
        assert!(tile_has_keyboard(&mut shell, "fight"));
        shell.press("ctrl-z");
        assert_eq!(
            place_of(&mut shell, "fight"),
            Some(from),
            "Ctrl+Z from the dragged tile reverses both sides of the swap"
        );
        // The corner handle: the outline shows the span the tile reaches; Escape drops it.
        let handle = shell.expect_bounds("resize Fight", "the fight's handle");
        let wider = gpui::point(handle.center().x + column * 2.0, handle.center().y);
        shell.mouse(Down, handle.center(), none);
        shell.mouse(Move, wider, none);
        shell.expect_bounds("drag outline", "the outline of the new span");
        shell.capture(&format!("screen-arrange__06-resize__{suffix}"));
        shell.press("escape");
        shell.mouse(Up, wider, none);
        assert!(
            arranging(&mut shell) && !shell.has_target("drag outline"),
            "Escape drops the resize, and Arrange stays"
        );
        assert_eq!(place_of(&mut shell, "fight"), Some(from), "with no write");
        // Over free cells, a release moves it.
        shell.mouse(Down, fight.center(), none);
        shell.mouse(Move, free, none);
        shell.mouse(Up, free, none);
        let moved = place_of(&mut shell, "fight").expect("the fight");
        assert_eq!(
            (moved.col(), moved.row()),
            (from.col() + 1, from.row() + 5),
            "a release over free cells moves the tile to the cells under the pointer"
        );
        assert!(
            painted(&mut shell).contains("Moved “Fight”."),
            "the move's result is in the page's footer"
        );
        shell.capture(&format!("screen-arrange__04-undo-line__{suffix}"));
        let path = shell.read_app(|app| app.screen.file().unwrap());
        let written = path.read().expect("the first act wrote the file");
        if window == SIZES[1] {
            shell.click("Undo move “Fight”");
            assert_eq!(
                place_of(&mut shell, "fight"),
                Some(from),
                "Undo puts the tile back"
            );
            assert_eq!(
                path.read().ok().as_deref(),
                Some(PLACES.as_bytes()),
                "and the file's bytes from before: the places this test wrote"
            );
            let tall = PLACES.replace(r#""col": 7, "row": 0"#, r#""col": 7, "row": 30"#);
            write_screen(&mut shell, &tall);
            let scroll = shell.read(|root| root.pages.screen.arrange.scroll.clone());
            let fight = shell.expect_unclipped("move Fight");
            let edge = gpui::point(fight.center().x, scroll.bounds().bottom() - XS);
            shell.mouse(Down, fight.center(), none);
            shell.mouse(Move, edge, none);
            let start = scroll.offset().y;
            shell.asked_frames();
            let later = scroll.offset().y;
            assert!(
                later < start,
                "holding the pointer at the bottom pans the grid"
            );
            shell.asked_frames();
            assert!(
                scroll.offset().y < later,
                "the drag keeps scrolling without a new pointer event"
            );
            shell.press("escape");
            shell.mouse(Up, edge, none);
            let stopped = scroll.offset();
            shell.asked_frames();
            assert_eq!(scroll.offset(), stopped, "Escape stops scrolling");
            assert_eq!(path.read_to_string().unwrap(), tall);
            continue;
        }
        // A change from outside before the press: Undo puts nothing back and says why. (One
        // update, so the page's one-second look cannot read the change first.)
        let outside = String::from_utf8(written)
            .unwrap()
            .replace("Table", "Night");
        shell.update_and_notify(|root| {
            Shell::unread_screen_change(root, outside.as_bytes());
            use crate::design::outcome::{Messages, PaneFrame};
            let frame = PaneFrame::new();
            let mut messages = Messages::new();
            root.app
                .screen
                .footer(&frame, &mut messages, crate::screen::FooterAct::Undo);
            let ticket = messages
                .into_plain()
                .iter()
                .find_map(|line| line.press_undo())
                .and_then(|press| press.ticket)
                .expect("the move's Undo");
            let _ = root.app.screen.undo(ticket);
        });
        assert_eq!(
            path.read_to_string().unwrap(),
            outside,
            "nothing was put back"
        );
        assert!(
            painted(&mut shell).contains("Nothing was put back. DM screen.json changed since."),
            "the Undo says why"
        );
        shell.capture(&format!("screen-arrange__05-undo-refused__{suffix}"));
        // Two events with no frame drawn between them: the mode is the page's at each event.
        // A press and its release before the next frame (a touchpad tap): the release ends the
        // drag, so a later move and release elsewhere move nothing.
        let from = place_of(&mut shell, "fight").expect("the fight");
        let fight = shell.expect_bounds("move Fight", "the fight's cover");
        let elsewhere = gpui::point(fight.center().x, fight.center().y + row * 3.0);
        shell.pointer_batch(vec![
            button(true, fight.center()),
            button(false, fight.center()),
        ]);
        assert!(
            shell.read(|root| root.pages.screen.mode.last().drag().is_none()),
            "a tap’s release ends its drag before the next frame"
        );
        shell.mouse(Move, elsewhere, none);
        shell.mouse(Up, elsewhere, none);
        assert_eq!(
            place_of(&mut shell, "fight"),
            Some(from),
            "and a later release moves nothing"
        );
        // A grab, then another grid shown by its key and the release before the next frame:
        // the drag went with its grid, and the release writes nothing.
        shell.click_through(&["Add grid", "Keep Grid 2"]);
        shell.press("ctrl-1");
        shell.mouse(Down, fight.center(), none);
        shell.mouse(Move, elsewhere, none);
        shell.expect_bounds("drag outline", "a drag in progress");
        shell.pointer_batch(vec![keystroke("ctrl-2"), button(false, elsewhere)]);
        assert_eq!(
            grid_shown(&mut shell),
            "Grid 2",
            "the key showed another grid"
        );
        assert_eq!(
            place_of(&mut shell, "fight"),
            Some(from),
            "a release after another grid shows writes nothing"
        );
        // Another grid shown by its key, then a press on `Remove` of the first grid's tile as
        // the last frame painted it, before the next frame: the control's act takes the grid
        // shown at the event, so it removes nothing. (A key between the press and its release
        // ends the press: no click.)
        shell.press("ctrl-1");
        let remove = shell.expect_bounds("Remove tile “Fight”", "the fight's Remove");
        shell.pointer_batch(vec![
            keystroke("ctrl-2"),
            button(true, remove.center()),
            button(false, remove.center()),
        ]);
        assert_eq!(grid_shown(&mut shell), "Grid 2", "the key showed grid 2");
        assert_eq!(
            place_of(&mut shell, "fight"),
            Some(from),
            "a control of a grid no longer shown removes nothing"
        );
    }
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

/// Arrange mode by the keys: with a tile holding the keyboard the arrows move it a cell, Shift
/// with an arrow changes its span (never under the kind's least), Delete removes it, and a
/// place that is not free does nothing; Enter and Escape end Arrange mode. A write over a change
/// from outside keeps the change and says so.
#[test]
fn arrange_mode_by_the_keys() {
    let mut shell = at("screen-arrange-keys", SIZES[1]);
    playing(&mut shell);
    shell.click("Arrange");
    // Remove Fights and Lookup. Party can then move down without meeting another tile.
    shell.press("alt-4 delete alt-3 delete");
    assert_eq!(place_of(&mut shell, "fights-and-groups"), None);
    assert_eq!(
        place_of(&mut shell, "lookup"),
        None,
        "Delete removes the Lookup tile"
    );
    let party = place_of(&mut shell, "party").expect("the party");
    // A key moves the tile before the next frame. The button still on screen
    // belongs to the old place, even though both the tile and grid ids match.
    shell.press("alt-1");
    let remove = shell.expect_unclipped("Remove tile “Party”");
    shell.pointer_batch(vec![
        keystroke("down"),
        button(true, remove.center()),
        button(false, remove.center()),
    ]);
    assert_eq!(
        place_of(&mut shell, "party").map(|place| place.row()),
        Some(party.row() + 1),
        "a stale Remove cannot delete the moved tile"
    );
    shell.press("ctrl-z");
    assert_eq!(place_of(&mut shell, "party"), Some(party));
    shell.press("alt-1 down");
    let now = place_of(&mut shell, "party").expect("the party");
    assert_eq!(now.row(), party.row() + 1, "Down moves the tile a cell");
    shell.press("right");
    assert_eq!(
        place_of(&mut shell, "party"),
        Some(now),
        "a move onto the scene's cells does nothing"
    );
    assert!(painted(&mut shell).contains("Taken by “Current section”."));
    shell.press("up up");
    assert_eq!(
        place_of(&mut shell, "party").map(|place| place.row()),
        Some(0),
        "a move past the first row does nothing"
    );
    shell.press("shift-down");
    assert_eq!(
        place_of(&mut shell, "party").map(|place| place.span().rows),
        Some(party.span().rows + 1),
        "Shift+Down adds a row"
    );
    shell.press("shift-right");
    assert_eq!(
        place_of(&mut shell, "party").map(|place| place.span().cols),
        Some(party.span().cols),
        "a span onto the scene's cells does nothing"
    );
    for _ in 0..5 {
        shell.press("shift-left");
    }
    assert_eq!(
        place_of(&mut shell, "party").map(|place| place.span().cols),
        Some(2),
        "Shift+Left stops at the kind's least span"
    );
    assert!(painted(&mut shell).contains("This tile needs at least 2 columns"));
    for row in 1..=20 {
        shell.press("down");
        assert_eq!(place_of(&mut shell, "party").unwrap().row(), row);
        assert!(tile_has_keyboard(&mut shell, "party"));
        shell.expect_unclipped("tile Party");
    }
    shell.press("shift-down");
    shell.expect_unclipped("tile Party");
    shell.capture("screen-arrange-keys__02-moved__1920x1080");
    shell.press("delete");
    assert_eq!(
        place_of(&mut shell, "party"),
        None,
        "Delete removes the tile"
    );
    assert!(painted(&mut shell).contains("Removed tile “Party”."));
    // A write over a change from outside keeps it and says so (one update: the page's look
    // cannot read the change first).
    let path = shell.read_app(|app| app.screen.file().unwrap());
    let outside = path.read_to_string().unwrap().replace("Table", "Night");
    shell.update_and_notify(|root| {
        Shell::unread_screen_change(root, outside.as_bytes());
        let Some(crate::screen::View::Grid(shown)) = super::view(root) else {
            panic!("a grid");
        };
        let held = root.app.screen.hold(shown.grid_key()).expect("the grid");
        let _ = root
            .app
            .screen
            .commit(held, crate::screen::OnGrid::Rename("Dawn".into()));
    });
    assert_eq!(
        path.read_to_string().unwrap(),
        outside,
        "the outside change stays"
    );
    assert!(
        painted(&mut shell)
            .contains("DM screen.json changed outside Splat. Your last change was not saved."),
        "the page says the change was not saved"
    );
    shell.capture("screen-arrange-keys__01-conflict__1920x1080");
    // The file turns unreadable just before an act, the rename's Save: the page shows the
    // file's fault, and the answer to the act is still in the page's result area. Arrange waits
    // with its form: the rename's words stay, unseen and unwritten, until the file reads again.
    assert_eq!(
        grid_shown(&mut shell),
        "Night",
        "the outside change was read"
    );
    shell.click_through(&["More actions for grid “Night”", "Rename…"]);
    shell.type_text("Dawn");
    let rename_owner = |shell: &mut Shell| {
        shell.read(|root| match root.pages.screen.mode.last().form() {
            Some(super::Form::Rename(open)) => open.owner,
            _ => panic!("rename is open"),
        })
    };
    let dawn = rename_owner(&mut shell);
    shell.update(|root, window, cx| {
        Shell::unread_screen_change(root, b"{ broken");
        super::arrange::save_rename(root, dawn, window, cx);
    });
    let words = painted(&mut shell);
    assert!(
        words.contains("Splat cannot read line 1 of DM screen.json.")
            && words
                .contains("DM screen.json changed outside Splat. Your last change was not saved."),
        "the answer shows beside the file's fault: {words}"
    );
    shell.capture("screen-arrange-keys__02-unreadable-answer__1920x1080");
    let waiting = |shell: &mut Shell| {
        shell.read(|root| match root.pages.screen.mode.last().waiting() {
            Some(Some(super::Form::Rename(open))) => Some(open.pending.draft().clone()),
            _ => None,
        })
    };
    assert!(
        !arranging(&mut shell),
        "no grid to arrange while the file cannot be read"
    );
    assert_eq!(
        waiting(&mut shell).as_deref(),
        Some("Dawn"),
        "the rename waits with its words"
    );
    shell.press("enter");
    shell.expect_no_target(
        "id:screen-rename-name",
        "the form is not drawn while it waits",
    );
    assert_eq!(
        path.read().unwrap(),
        b"{ broken",
        "and nothing writes its words"
    );
    shell.outside_change(outside.as_bytes());
    assert!(
        arranging(&mut shell),
        "Arrange comes back as the file reads again"
    );
    shell.expect_bounds("id:screen-rename-name", "with the rename dialog");
    assert!(
        !painted(&mut shell).contains("Not saved. Splat cannot read DM screen.json."),
        "and the form's refusal ended as the file read again"
    );
    shell.press("enter");
    assert_eq!(
        grid_shown(&mut shell),
        "Dawn",
        "and its words, not typed again, are written"
    );
    shell.press("escape");
    assert!(!arranging(&mut shell), "Escape ends Arrange mode");
    shell.click("Arrange");
    shell.press("enter");
    assert!(!arranging(&mut shell), "Enter ends Arrange mode");
    // A form that waited is not given back over another grid: the file reads again with the
    // rename's grid under another id, and Arrange comes back with no form.
    let kept = path.read_to_string().unwrap();
    shell.click_through(&["Arrange", "More actions for grid “Dawn”"]);
    shell.type_in("Rename…", "Dusk");
    let dusk = rename_owner(&mut shell);
    shell.update(|root, window, cx| {
        // A late Save or Escape from the first opening cannot act on this new draft.
        super::arrange::save_rename(root, dawn, window, cx);
        dawn.close(root, window, cx);
    });
    assert_eq!(path.read_to_string().unwrap(), kept);
    shell.update(|root, window, cx| {
        Shell::unread_screen_change(root, b"{ broken");
        super::arrange::save_rename(root, dusk, window, cx);
    });
    assert_eq!(
        waiting(&mut shell).as_deref(),
        Some("Dusk"),
        "the second rename waits"
    );
    let other = kept.replace(r#""id": "table""#, r#""id": "dusk""#);
    shell.outside_change(other.as_bytes());
    assert!(
        arranging(&mut shell),
        "Arrange comes back on the other grid"
    );
    shell.expect_no_target(
        "id:screen-rename-name",
        "with no rename dialog: the form's grid is not shown",
    );
    shell.press("enter");
    assert_eq!(
        path.read_to_string().unwrap(),
        other,
        "and nothing wrote its words"
    );
}

/// Arrange mode's band: grids as tabs, `Add grid`, `Rename` and `Remove grid` (never the last),
/// `Add tile` (a new tile at the first free place of its default span) and `Row height` (in
/// steps of 4, kept for this computer). Arrange stays open beside Lookup.
#[test]
fn arrange_mode_grids_tiles_and_row_height() {
    let mut shell = at("screen-arrange-band", SIZES[1]);
    playing(&mut shell);
    new_session(&mut shell);
    load_session(&mut shell, SESSION_WORDS);
    let pitch = |shell: &mut Shell| {
        shell.read_root_window(|root, window, _| super::row_height(root, window))
    };
    let original = pitch(&mut shell);
    shell.click_through(&["Arrange", "Add grid", "Keep Grid 2"]);
    assert_eq!(
        pitch(&mut shell),
        original,
        "saving the grid keeps its row height"
    );
    assert_eq!(grid_shown(&mut shell), "Grid 2", "a new grid is shown");
    shell.click("Add tile");
    // Each kind says what it shows, from its own row of the kinds.
    let words = painted(&mut shell);
    assert!(
        footer_words(&mut shell).contains("Ctrl+Z"),
        "Add tile keeps the layout shortcut"
    );
    for make in super::arrange::ADDABLE {
        let about = make().spec().about;
        assert!(words.contains(about), "`Add tile` says {about}: {words}");
    }
    shell.capture("screen-arrange-band__01b-add-tile-menu__1920x1080");
    // An item's two lines are one target: a press on the line under `Party` adds a Party tile.
    let about = crate::screen::Kind::Party.spec().about;
    let line = shell
        .text_bounds(|words| words == about)
        .map(|bounds| bounds.center())
        .expect("the Party item paints its detail line");
    shell.click_at(line);
    assert!(
        focused_tile(&mut shell).is_some(),
        "Add tile hands the new tile the keyboard"
    );
    shell.expect_bounds(
        "tile Party",
        "a press on the line under `Party` adds a Party tile",
    );
    // `Keys` lists every key of the page's tables, the ones the keys dispatch by, and the app's.
    // The table starts with the active page's keys. Read all the way down, including
    // rows in the middle that may be outside both the first and last viewport.
    shell.click("Keys");
    let mut words = painted(&mut shell);
    assert!(words.contains("Go to tile N"));
    shell.capture("screen-arrange-band__01c-keys__1920x1080");
    let scroll = shell
        .read_window(crate::gui::kit::menu::layer_scroll)
        .expect("the Keys panel is open");
    while -scroll.offset().y < scroll.max_offset().y {
        let before = scroll.offset().y;
        shell.scroll(
            scroll.bounds().center(),
            gpui::ScrollDelta::Lines(gpui::point(0.0, -12.0)),
            Modifiers::default(),
        );
        assert!(scroll.offset().y < before, "the Keys panel scrolls");
        words.push('\n');
        words.push_str(&painted(&mut shell));
    }
    for section in crate::gui::keys::sections(crate::Page::Screen) {
        for (keys, row) in section.lines() {
            assert!(
                words.contains(keys) && words.contains(row),
                "`Keys` lists {keys} ({row}): {words}"
            );
        }
    }
    shell.capture("screen-arrange-band__01d-keys-end__1920x1080");
    shell.click("Keys");
    let added = shell.read_app(|app| {
        app.screen.screen().unwrap().grids()[1]
            .tiles()
            .iter()
            .map(|tile| (tile.title().to_string(), tile.place.col(), tile.place.row()))
            .collect::<Vec<_>>()
    });
    assert_eq!(
        added,
        [("Party".to_owned(), 0, 0)],
        "at the first free place"
    );
    // Both creation paths wait for a heading before they write.
    let path = shell.read_app(|app| app.screen.file().unwrap());
    let before = path.read().unwrap();
    shell.click_through(&["Add tab", "Fight"]);
    shell.expect_unclipped("Tile actions for “Fight +1”");
    assert!(arranging(&mut shell));
    shell.click("Undo add “Fight”");
    assert_eq!(
        path.read().unwrap(),
        before,
        "Undo add tab in Arrange restores the original tile"
    );
    shell.click_through(&["Add tile", "Section", "Cancel"]);
    assert_eq!(
        path.read().unwrap(),
        before,
        "Cancel leaves the grid unchanged"
    );
    // A campaign NPC and the package creature have the same name.
    shell.expect_index();
    let creature = pin_of(&mut shell, "Cinder Wolf");
    let npc = crate::gui::pages::lookup::tests::world_entry(
        &mut shell,
        "NPCs/Cinder Wolf.md",
        "Cinder Wolf",
        "npc",
        "",
    );
    shell.reload_index(Some(npc));
    for (source, reference) in [
        ("Campaign", serde_json::json!(npc.to_string())),
        ("Ashen Marches", creature["entry"].clone()),
    ] {
        shell.click_through(&["Add tile", "Entry"]);
        shell.type_text("cinder wolf");
        let row = crate::gui::kit::probe::unique_name(|label| {
            label.starts_with("Cinder Wolf · ") && label.contains(source)
        })
        .unwrap_or_else(|| panic!("a result naming {source}"));
        if source == "Campaign" {
            shell.capture("screen-arrange-band__07-pin-sources__1920x1080");
        }
        shell.click(&row);
        shell.expect_no_target("Pin here", "Add tile never asks for a second destination");
        let file: serde_json::Value = serde_json::from_slice(&path.read().unwrap()).unwrap();
        assert_eq!(
            file["grids"][1]["tiles"][1]["tabs"][0]["pin"]["entry"], reference,
            "Add tile gives the chosen entry its own tile"
        );
        shell.click("Undo add “Cinder Wolf”");
        assert_eq!(path.read().unwrap(), before);
        shell.click_through(&["Add tab", "Entry"]);
        shell.type_text("cinder wolf");
        shell.expect_unclipped(&row);
        shell.click(&row);
        let file: serde_json::Value = serde_json::from_slice(&path.read().unwrap()).unwrap();
        assert_eq!(
            file["grids"][1]["tiles"][0]["tabs"][1]["pin"]["entry"],
            reference
        );
        shell.click("Undo pin “Cinder Wolf”");
        assert_eq!(path.read().unwrap(), before);
    }
    for kind in ["Section", "Quick actions"] {
        shell.click_through(&["Add tile", kind, "Cancel"]);
        assert_eq!(path.read().unwrap(), before, "Cancel leaves no {kind} tile");
    }
    shell.click_through(&["Add tile", "Quick actions", "Save actions"]);
    shell.click("Undo add “Quick actions”");
    shell.click_through(&["Add tile", "Section", "What happened"]);
    // Add a Lookup and an empty tile; the grid then blocks a second Lookup.
    for kind in ["Lookup", "Empty tile"] {
        shell.choose_menu("Add tile", kind);
    }
    let kinds = shell.read_app(|app| {
        app.screen.screen().unwrap().grids()[1]
            .tiles()
            .iter()
            .map(|tile| tile.title().to_string())
            .collect::<Vec<_>>()
    });
    assert_eq!(
        kinds,
        ["Party", "What happened", "Lookup", "Empty tile"],
        "Add tile creates a Lookup and an empty tile"
    );
    shell.click("Add tile");
    assert!(
        painted(&mut shell).contains("This grid has the Lookup tile."),
        "a second Lookup is blocked, and says why"
    );
    shell.capture("screen-arrange-band__06-lookup-blocked__1920x1080");
    shell.click(Query::menu("Lookup"));
    let count = shell.read_app(|app| app.screen.screen().unwrap().grids()[1].tiles().len());
    assert_eq!(count, 4, "a press on the blocked Lookup adds nothing");
    shell.press("escape");
    shell.press("f2");
    shell.expect_unclipped("id:screen-rename-name");
    shell.click("Cancel");
    shell.click_through(&["More actions for grid “Grid 2”", "Rename…"]);
    shell.type_text(" ");
    shell.press("enter");
    assert!(
        painted(&mut shell).contains("Give it a name."),
        "a blank name is refused, and says why"
    );
    shell.capture("screen-arrange-band__02-rename-refused__1920x1080");
    assert_eq!(grid_shown(&mut shell), "Grid 2", "nothing was written");
    shell.press("backspace");
    shell.type_text("Table");
    shell.press("enter");
    assert_eq!(grid_shown(&mut shell), "Table", "the grid is renamed");
    // Two grids of one name are two tabs, each by its grid's id.
    let ids = shell.read_app(|app| {
        app.screen
            .screen()
            .unwrap()
            .grids()
            .iter()
            .map(|grid| grid.id.0.clone())
            .collect::<Vec<_>>()
    });
    let tabs: Vec<_> = ids
        .iter()
        .map(|id| shell.bounds(&format!("id:screen-grid-tabs-{id}")))
        .collect();
    assert!(
        tabs.iter().all(Option::is_some) && tabs[0] != tabs[1],
        "two tabs: {tabs:?}"
    );
    shell.capture("screen-arrange-band__01-grids__1920x1080");
    shell.click_through(&["More actions for grid “2 · Table”", "Remove grid"]);
    assert_eq!(
        shell.read_app(|app| app.screen.screen().unwrap().grids().len()),
        1,
        "the grid is removed"
    );
    assert_eq!(grid_shown(&mut shell), "Table");
    assert_eq!(
        pitch(&mut shell),
        original,
        "returning to the starter keeps its height"
    );
    shell.replace_in("id:screen-row-height-well", "72");
    shell.press("enter");
    let before = tile(&mut shell, "Party").size.height;
    shell.click("Increase Row height");
    assert_eq!(
        shell.read_app(|app| app.screen_kept.row_height),
        Some(76),
        "a step of 4, kept for this computer"
    );
    shell.replace_in("id:screen-row-height-well", "92");
    shell.press("escape");
    assert!(arranging(&mut shell));
    assert_eq!(shell.read_app(|app| app.screen_kept.row_height), Some(76));
    // A typed height is taken whole, fitted to the step.
    shell.replace_in("id:screen-row-height-well", "118");
    shell.press("enter");
    assert_eq!(
        shell.read_app(|app| app.screen_kept.row_height),
        Some(120),
        "118 typed is 120, not one step"
    );
    assert!(
        tile(&mut shell, "Party").size.height > before,
        "the rows are taller"
    );
    shell.click("Automatic");
    assert_eq!(
        shell.read_app(|app| app.screen_kept.row_height),
        None,
        "Automatic clears the setting for all campaigns"
    );
    // A sync can remove the destination without removing its grid. A search
    // opened for Add tab must never turn into an untargeted Add tile search.
    let one = r#"{"version":2,"grids":[{"id":"table","name":"Table","tiles":[
        {"id":"left","col":0,"row":0,"cols":6,"rows":6,"tabs":[{"id":"party","kind":"party"}]}
    ]}]}"#;
    write_screen(&mut shell, one);
    shell.click_through(&["Add tab", "Entry"]);
    shell.expect_unclipped("id:arrange-entry-search");
    let outside = one.replace("left", "right");
    write_screen(&mut shell, &outside);
    shell.expect_no_target("id:arrange-entry-search", "the old tile is gone");
    assert_eq!(path.read_to_string().unwrap(), outside);
    shell.click("Done");
    // The band and Arrange stay available beside Lookup on half a screen.
    let mut narrow = at("screen-arrange-stacked", SIZES[0]);
    playing(&mut narrow);
    // A grid without the Lookup tile, so Lookup is the side panel.
    write_screen(
        &mut narrow,
        r#"{ "version": 1, "grids": [ { "id": "table", "name": "Table", "tiles": [
          { "id": "party", "col": 0, "row": 0, "cols": 4, "rows": 3, "kind": "party" },
          { "id": "fight", "col": 4, "row": 0, "cols": 3, "rows": 2, "kind": "run" }
        ] } ] }"#,
    );
    narrow.click("Arrange");
    assert!(arranging(&mut narrow));
    // A drag, then Ctrl+K and the release before the next frame: Lookup opens beside the page
    // and changes the viewport at the key. The old drag drops before the next frame.
    {
        use crate::gui::harness::MouseInput::{Down, Move};
        let none = Modifiers::default();
        let from = place_of(&mut narrow, "fight").expect("the fight");
        let fight = narrow.bounds("move Fight").expect("the fight's cover");
        let row = tile(&mut narrow, "Party").size.height - tile(&mut narrow, "Fight").size.height;
        let free = gpui::point(fight.center().x, fight.center().y + row * 3.0);
        narrow.mouse(Down, fight.center(), none);
        narrow.mouse(Move, free, none);
        assert!(
            narrow.bounds("drag outline").is_some(),
            "a drag over free cells"
        );
        narrow.pointer_batch(vec![keystroke("ctrl-k"), button(false, free)]);
        assert!(
            side_panel(&mut narrow),
            "Ctrl+K opened Lookup beside the page"
        );
        assert_eq!(
            place_of(&mut narrow, "fight"),
            Some(from),
            "a release after Ctrl+K narrowed the grid writes nothing"
        );
        assert!(arranging(&mut narrow), "the narrower grid keeps Arrange");
        narrow.expect_unclipped("Done");
        narrow.expect_unclipped("Add tile");
        narrow.press("ctrl-k");
        assert!(!side_panel(&mut narrow), "Ctrl+K closed Lookup");
        assert!(arranging(&mut narrow));
    }
    // The same at 1920 px, where Lookup beside the page makes its
    // columns narrower: a grab with Lookup closed, then Ctrl+K, a move and the release before
    // the next frame. The drag holds the measures that made its cells, so the move under the
    // new measures drops it, and the release writes nothing. It is a second window, made while
    // the first stays open: each shell reads its own window's frame (`Shell::own_frame`), so
    // the narrow window's checks after it hold.
    {
        use crate::gui::harness::MouseInput::Down;
        let mut wide = playing_screen(
            "screen-arrange-remeasured",
            SIZES[1],
            r#"{ "version": 1, "grids": [ { "id": "table", "name": "Table", "tiles": [
              { "id": "party", "col": 0, "row": 0, "cols": 4, "rows": 3, "kind": "party" },
              { "id": "fight", "col": 4, "row": 0, "cols": 3, "rows": 2, "kind": "run" }
            ] } ] }"#,
        );
        wide.click("Arrange");
        let from = place_of(&mut wide, "fight").expect("the fight");
        let fight = wide.bounds("move Fight").expect("the fight's cover");
        let row = tile(&mut wide, "Party").size.height - tile(&mut wide, "Fight").size.height;
        let free = gpui::point(fight.center().x + row * 4.0, fight.center().y + row * 3.0);
        wide.mouse(Down, fight.center(), Modifiers::default());
        wide.pointer_batch(vec![keystroke("ctrl-k"), moved(free), button(false, free)]);
        assert!(
            side_panel(&mut wide),
            "Ctrl+K opened Lookup beside the page"
        );
        assert!(arranging(&mut wide), "Arrange stays");
        assert_eq!(
            place_of(&mut wide, "fight"),
            Some(from),
            "a release after Ctrl+K changed the grid's measures writes nothing"
        );
    }
    // The band at the narrowest size, with two grids, and its `Add tile` menu.
    narrow.click_through(&["Add grid", "Keep Grid 2"]);
    narrow.capture("screen-arrange-band__03-two-grids__960x1080");
    narrow.click("Add tile");
    narrow.capture("screen-arrange-band__04-add-tile-menu__960x1080");
    narrow.press("escape");
    assert!(
        arranging(&mut narrow),
        "Escape closes the menu and Arrange stays"
    );
    // An empty grid in Play gives its next step, `Arrange`.
    narrow.click("Done");
    assert!(painted(&mut narrow).contains("This grid has no tiles."));
    narrow.expect_unclipped("id:screen-arrange");
    assert_eq!(
        crate::gui::kit::probe::find_all("Arrange").len(),
        1,
        "the band has the only Arrange control"
    );
    narrow.capture("screen-arrange-band__05-empty-grid__960x1080");
    narrow.click("Arrange");
    assert!(
        arranging(&mut narrow),
        "the empty grid's Arrange opens Arrange"
    );
    // A panel does not interrupt a rename or submit it.
    narrow.click("More actions for grid “Grid 2”");
    narrow.click("Rename…");
    narrow.type_text("Camp");
    narrow.update_app(|app| app.toggle_lookup());
    assert!(arranging(&mut narrow));
    assert!(side_panel(&mut narrow));
    narrow.expect_unclipped("id:screen-rename-name");
    assert!(narrow.read(|root| {
        matches!(root.pages.screen.mode.last().form(),
            Some(super::Form::Rename(open)) if open.pending.draft() == "Camp")
    }));
    assert_eq!(grid_shown(&mut narrow), "Grid 2", "nothing was written");
    narrow.press("enter");
    assert_eq!(
        grid_shown(&mut narrow),
        "Camp",
        "the words survived the resize"
    );
    narrow.click("Done");
    narrow.press("ctrl-1");
    narrow.click("Arrange");
    assert!(arranging(&mut narrow), "Arrange opens beside Lookup");
    narrow.press("ctrl-2");
    narrow.capture("screen-arrange-compact__01-two-lines__960x1080");
    narrow.click("Close Lookup");
    // Make the names too wide for tabs. The grid selector and every action must
    // still fit on the same line below the previous action's Undo.
    for name in [
        "Merchants and their wares",
        "Questions at the watchtower",
        "Chase through the old city",
    ] {
        narrow.click("Add grid");
        narrow.expect_unclipped("id:screen-rename-name");
        narrow.type_text(name);
        narrow.press("enter");
        assert_eq!(grid_shown(&mut narrow), name);
    }
    let last = narrow.read_app(|app| app.screen.screen().unwrap().grids()[4].id.0.clone());
    let results = narrow.expect_unclipped("DM screen results");
    let mut right = px(0.0);
    for control in [
        "Switch grid",
        "Add grid",
        "More actions for grid “Chase through the old city”",
        "Add tile",
        "Decrease Row height",
        "id:screen-row-height-well",
        "Increase Row height",
        "Automatic",
        "Done",
    ] {
        let target = narrow.expect_unclipped(control);
        assert!(
            target.left() >= right && target.top() >= results.bottom(),
            "{control} at {target:?} must clear its neighbour at {right:?} and {results:?}"
        );
        right = target.right();
    }
    narrow.press("ctrl-1");
    narrow.click("Switch grid");
    narrow.capture("screen-arrange-band__07-grid-names__960x1080");
    narrow.click(&format!("id:screen-grid-picker-{last}"));
    assert_eq!(grid_shown(&mut narrow), "Chase through the old city");
    narrow.press("ctrl-1");
    narrow.click("Switch grid");
    narrow.press("end enter");
    assert_eq!(grid_shown(&mut narrow), "Chase through the old city");
}

/// A stamped view value reads only while what it names is as it was made from.
#[test]
fn a_stamped_value_reads_only_while_its_stamp_holds() {
    let mut shown = super::tile::Stamped::new("pin-1".to_owned(), 2_usize);
    assert_eq!(shown.get(&"pin-1".to_owned()), Some(&2));
    assert_eq!(shown.get(&"pin-2".to_owned()), None, "another pin: empty");
    assert!(shown.get_mut(&"pin-2".to_owned()).is_none());
}

/// The tile contract's handlers, as a source check: a kind's control gets its handler only from
/// the contract (`tile::on`, `tile::on_act`, a row's act, `settings::on_draft`), which acts only
/// while the page plays the tile's grid at the event. So a kind's source makes no listener and
/// takes no way to the root of its own: none of the ways below, and no page's helper that makes
/// one. The one exception is listed with its reason and count.
#[test]
fn a_tile_kind_makes_no_handler_of_its_own() {
    /// The ways to a handler on the root that go around the contract.
    const BANNED: &[&str] = &[
        ".listener(",
        ".processor(",
        ".entity()",
        ".weak_entity()",
        "on_mouse_event(",
        "settings::act",
        "trackers::act",
        "world::act",
    ];
    /// (file, way, count, why).
    const EXCEPTIONS: &[(&str, &str, usize, &str)] = &[(
        "section.rs",
        ".weak_entity()",
        2,
        "the editor's typed edits and its steps land in the note's draft in any mode: the \
         editor holds them already, and a gate would part it from its draft",
    )];
    let folder =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/gui/pages/screen/tiles");
    let mut faults = Vec::new();
    let mut read = 0;
    for item in fs::read_dir(&folder).expect("the kinds' folder") {
        let path = item.expect("a file").path();
        let name = path
            .file_name()
            .expect("a name")
            .to_string_lossy()
            .to_string();
        let text = fs::read_to_string(&path).expect("a kind's source");
        read += 1;
        // The code only: a comment may name a way.
        let code: String = text
            .lines()
            .map(|line| line.split("//").next().unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n");
        for way in BANNED {
            let found = code.matches(way).count();
            let allowed = EXCEPTIONS
                .iter()
                .find(|(file, allowed, ..)| *file == name && allowed == way)
                .map_or(0, |(_, _, count, _)| *count);
            if found != allowed {
                faults.push(format!("{name}: `{way}` {found} times, {allowed} allowed"));
            }
        }
    }
    assert!(read >= 8, "the check reads the kinds' sources: {read}");
    assert!(
        faults.is_empty(),
        "a kind's control gets its handler from the tile contract (`tile::on`):\n{}",
        faults.join("\n")
    );
}

/// The Tournament's quick actions as a quick-action tile chooses them: two from the race clock,
/// the one that asks for an amount, and one on a line of the seals.
const RACE_ACTIONS: &str = r#"[
          { "tracker": "race_clock", "label": "Enter room", "does": { "add": 10 } },
          { "tracker": "race_clock", "label": "Cistern or Sands", "does": { "add": 20 } },
          { "tracker": "race_clock", "label": "Fight minute", "does": { "add": "ask" } },
          { "tracker": "seals", "for": "Party", "label": "Take seal", "does": { "add": 1 } }
        ]"#;

/// A grid of the trackers' tiles: a quick-action tile with the race's actions (3 rows, so its
/// buttons and a result line show whole at each size), the same at its least span (2 × 1, so its buttons wrap and scroll), one with none chosen, and two Due tiles,
/// one at its least span (2 × 2).
fn tracker_tiles() -> String {
    format!(
        r#"{{
  "version": 1,
  "grids": [
    {{ "id": "table", "name": "Table", "tiles": [
      {{ "id": "quick", "col": 0, "row": 0, "cols": 4, "rows": 3, "kind": "quick-actions",
        "actions": {RACE_ACTIONS} }},
      {{ "id": "due", "col": 4, "row": 0, "cols": 4, "rows": 4, "kind": "due" }},
      {{ "id": "narrow", "col": 8, "row": 0, "cols": 2, "rows": 1, "kind": "quick-actions",
        "actions": {RACE_ACTIONS} }},
      {{ "id": "small", "col": 9, "row": 2, "cols": 3, "rows": 2, "kind": "due" }},
      {{ "id": "none", "col": 0, "row": 3, "cols": 3, "rows": 2, "kind": "quick-actions" }}
    ] }}
  ]
}}"#
    )
}

/// The Tournament's note in play, tonight's session, and the DM screen with the trackers' tiles.
fn trackers_screen(name: &str, window: (f32, f32)) -> Shell {
    let mut shell = at(name, window);
    prepare_trackers_screen(&mut shell);
    shell
}

fn prepare_trackers_screen(shell: &mut Shell) {
    crate::gui::pages::trackers::tests::race_in_play(shell);
    crate::gui::pages::trackers::tests::the_race_session(shell);
    shell.click("DM screen");
    assert_eq!(shell.page(), Page::Screen);
    write_screen(shell, &tracker_tiles());
}

#[test]
fn hidden_tracker_shortcuts_reveal_before_acting() {
    let mut shell = trackers_screen("screen-hidden-shortcuts", (960., 640.));
    let deep = tracker_tiles().replace(r#""col": 8, "row": 0"#, r#""col": 8, "row": 30"#);
    write_screen(&mut shell, &deep);
    bell_proposes_favor(&mut shell);
    shell.press("alt-1 alt-down alt-down 2");
    assert_eq!(
        race_clock(&mut shell),
        0,
        "the first digit only reveals the hidden tile"
    );
    shell.expect_unclipped("id:screen-quick-table-5:quick-view-1");
    shell.press("2");
    assert_eq!(
        race_clock(&mut shell),
        20,
        "the deliberate second digit acts"
    );
    shell.press("alt-2 down alt-down alt-down delete");
    assert_eq!(
        shell.due_count(),
        1,
        "the first Delete only reveals the hidden notice"
    );
    shell.press("delete");
    assert_eq!(
        shell.due_count(),
        0,
        "the deliberate second Delete dismisses the notice"
    );
}

/// The dialog keeps the available choices still beside the assigned keys.
#[test]
fn tracker_choices_layout() {
    let choose = |shell: &mut Shell| {
        shell.click_through(&[
            "Enter room · Elapsed race time",
            "Cistern or Sands · Elapsed race time",
            "Reach Kitchens seal · Elapsed race time",
        ]);
    };
    let sizes = crate::gui::harness::layout(
        "screen-tracker-choices",
        Seed::Campaign,
        |shell| {
            prepare_trackers_screen(shell);
            shell.press("alt-5");
            shell.click("Change actions…");
            choose(shell);
        },
        |shell| {
            let save = shell.expect_unclipped("Save actions");
            shell.expect_unclipped("Move key 3 up");
            let reach = shell.expect_unclipped("Reach Kitchens seal · Elapsed race time");
            shell.click_through(&["Cancel", "Arrange", "Add tile", "Quick actions"]);
            choose(shell);
            let size = shell.size();
            let suffix = dims((f32::from(size.width), f32::from(size.height)));
            shell.capture(&format!("screen-tracker-choices__add__{suffix}"));
            if size == gpui::size(px(960.), px(640.)) {
                let last = "Missed twice or Ring reset · Practice Ring activation";
                let first = shell.expect_unclipped("Move key 1 down");
                shell.scroll(
                    reach.center(),
                    gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-1000.))),
                    Modifiers::default(),
                );
                shell.click(last);
                assert_eq!(
                    shell.expect_unclipped("Move key 1 down"),
                    first,
                    "the first key stays put beside the last choice"
                );
                shell.expect_unclipped("Move key 4 up");
                shell.capture("screen-tracker-choices__last__960x640");
                shell.click_through(&[
                    last,
                    "Take seal: Convicts · Seals",
                    "Lose seal: Convicts · Seals",
                    "Lose member: Old Guard · Team members left",
                    "Lose member: Keyring · Team members left",
                    "Lose member: Convicts · Team members left",
                ]);
                shell.press("tab tab space");
                shell.expect_unclipped("Move key 9 up");
                shell.expect_unclipped(last);
                shell.capture("screen-tracker-choices__ninth__960x640");
                shell.expect_unclipped("Cancel");
            }
            assert_eq!(
                shell.expect_unclipped("Save actions").right(),
                save.right(),
                "adding and changing actions give both columns the same room"
            );
            shell.expect_unclipped("Move key 3 up");
            save.top() - reach.bottom()
        },
    );
    assert!(sizes.minimum < sizes.compact && sizes.compact <= sizes.desktop);
    assert_eq!(
        sizes.desktop, sizes.full_4k,
        "all choices fit at desktop height"
    );

    // A new tile has no tab to reopen. Resume its draft from the rail before play.
    let name = "screen-new-actions";
    let mut shell = at(name, crate::gui::WINDOW_SIZE);
    crate::gui::pages::trackers::tests::race_in_play(&mut shell);
    shell.click("DM screen");
    let empty = r#"{"version":2,"grids":[{"id":"table","name":"Table","tiles":[]}]}"#;
    write_screen(&mut shell, empty);
    shell.click_through(&["Arrange the DM screen", "Add tile", "Quick actions"]);
    choose(&mut shell);
    shell.click("Move key 3 up");
    let mut shell = shell.reopen(name);
    shell.expect_index();
    shell.click_through(&[
        "Draft saved locally",
        "DM screen · Table · New quick actions tile",
    ]);
    let path = shell.read_app(|app| app.screen.file().unwrap());
    assert_eq!(
        path.read().unwrap(),
        empty.as_bytes(),
        "recovering the choices must not add a tile"
    );
    shell.expect_unclipped("Move key 3 up");
    shell.click("Save actions");
    let saved: serde_json::Value = serde_json::from_slice(&path.read().unwrap()).unwrap();
    let actions = &saved["grids"][0]["tiles"][0]["tabs"][0]["actions"];
    assert_eq!(
        actions
            .as_array()
            .unwrap()
            .iter()
            .map(|action| action["label"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["Enter room", "Reach Kitchens seal", "Cistern or Sands"],
        "Save keeps the recovered key order"
    );
    shell.click("Undo add “Quick actions”");
    assert_eq!(
        path.read().unwrap(),
        empty.as_bytes(),
        "Undo removes the tile"
    );
}

/// The tile and the panel share one result, including the Timeline action.
/// A wider or taller window leaves more room for the grid beside Trackers.
#[test]
fn tracker_result_layout() {
    let sizes = crate::gui::harness::layout(
        "screen-tracker-result",
        Seed::Campaign,
        |shell| {
            prepare_trackers_screen(shell);
            // A checked change makes Dismiss differ from Done. Check both targets.
            bell_proposes_favor(shell);
            shell.click("id:screen-quick-table-5:quick-view-1");
            shell.expect_unclipped("Add to Timeline");
            let row = row_press(shell, "table", "due", 0);
            // The row includes the Done button. Activate the notice itself from
            // the keyboard and keep its tile in view when the panel takes focus.
            shell.press("alt-2 down");
            assert_eq!(focused_tile(shell).as_deref(), Some("due"));
            assert_eq!(row_with_keyboard(shell), Some(0));
            shell.expect_unclipped(&row);
            shell.press("enter");
            assert!(shell.trackers_open());
            crate::gui::pages::trackers::tests::expect_focus(shell, "Roll Rival Track");
            shell.expect_unclipped(&row);
            assert_eq!(shell.due_count(), 1, "reading keeps the notice due");
        },
        |shell| {
            let grid = shell
                .expect_bounds("screen-grid", "the space for the grid")
                .size;
            if shell.size().width == px(960.) {
                use crate::gui::theme::{Density, S};
                let row = row_press(shell, "table", "due", 0);
                let height = shell.expect_unclipped(&row).size.height;
                shell.expect_unclipped("id:screen-quick-table-5:quick-view-0");
                assert!(
                    painted(shell).contains("Alt+Shift+wheel"),
                    "the compact grid says how to pan sideways"
                );
                assert!(
                    height
                        > Type::Body.line_px() * 2.0
                            + Type::Small.line_px()
                            + Density::Read.control()
                            + S,
                    "a tall Due tile gives the notice more than two lines"
                );
            }
            for name in ["Undo: Cistern or Sands", "Show notice", "Add to Timeline"] {
                assert_eq!(
                    crate::gui::kit::probe::find_all(name).len(),
                    1,
                    "one {name}"
                );
                assert_eq!(result_at_footer(shell, name), shell.expect_unclipped(name));
            }
            let events = |shell: &mut Shell| shell.read_app(|app| app.timeline.events().len());
            let before = events(shell);
            shell.click("Add to Timeline");
            assert_eq!(events(shell), before + 1);
            assert!(shell.read_app(|app| {
                app.timeline.events().iter().any(|event| {
                    event.title.starts_with("Cistern or Sands")
                        && event.notes == "Elapsed race time changed to 20. Bell is due."
                })
            }));
            if shell.size().width == px(1200.) {
                shell.press("ctrl-t");
                shell.click("id:screen-quick-table-5:quick-view-0");
                shell.click("Add to Timeline");
                let undo_b = undo_named(shell, "Undo add");
                shell.click(&undo_b);
                shell.click("Undo: Enter room");
                shell.expect_unclipped("Show event");
                shell.press("ctrl-t");
                assert_eq!(events(shell), before + 1, "only A’s event remains");
            }
            shell.expect_unclipped("Show event");
            shell.expect_unclipped("Show notice");
            assert!(shell.has_text(|words| {
                words.contains("Undo the add first, then undo the tracker change.")
            }));
            let undo = undo_named(shell, "Undo add");
            shell.click(&undo);
            assert_eq!(events(shell), before);
            assert_eq!(
                shell.due_count(),
                1,
                "Undo add kept the original tracker action"
            );
            shell.expect_unclipped("Add to Timeline");
            // The other Due tile can start beyond the edge of the scrollable grid.
            // Bring it into view and check that even its two-row height fits the controls.
            shell.press("alt-4");
            assert!(tile_has_keyboard(shell, "small"));
            let row = row_press(shell, "table", "small", 0);
            for part in ["link", "act", "aside"] {
                shell.expect_unclipped(
                    &row.replace("screen-row-press-", &format!("screen-row-{part}-")),
                );
            }
            let ring = shell.expect_unclipped(&row);
            let action =
                shell.expect_unclipped(&row.replace("screen-row-press-", "screen-row-act-"));
            let notice = words_in(shell, "small");
            assert!(
                notice.contains("Crowd Favor +1") || notice.contains("Review"),
                "show the consequence before allowing Done: {notice}"
            );
            if shell.size().width == px(960.) {
                let link =
                    shell.expect_unclipped(&row.replace("screen-row-press-", "screen-row-link-"));
                assert!(link.right() <= action.left());
                assert!(notice.contains("Open"), "the short link is whole: {notice}");
            }
            let aside =
                shell.expect_unclipped(&row.replace("screen-row-press-", "screen-row-aside-"));
            assert!(
                ring.contains(&aside.center()),
                "Dismiss belongs inside the notice"
            );
            let size = shell.size();
            let suffix = dims((f32::from(size.width), f32::from(size.height)));
            shell.capture(&format!("screen-tracker-result__short-notice__{suffix}"));
            crate::gui::pages::trackers::tests::check_later_roll(
                shell,
                &format!("screen-tracker-result__review__{suffix}"),
            );
            shell.click("Add to Timeline");
            let event = shell.read_app(|app| app.trackers.added().unwrap().event.clone());
            shell.click("Show event");
            assert_eq!(shell.page(), Page::Timeline);
            assert_eq!(
                shell.read_app(|app| app.timeline_page.selected.clone()),
                Some(event),
                "Show event selects this addition"
            );
            grid
        },
    );
    assert!(sizes.minimum.height < sizes.narrow.height);
    assert!(sizes.narrow.width < sizes.desktop.width);
    assert!(
        sizes.compact.width < sizes.desktop.width && sizes.compact.height < sizes.desktop.height
    );
    assert!(sizes.desktop.height < sizes.tall.height && sizes.tall.width < sizes.full_4k.width);
}

/// An outside edit of the Tournament's house rule note, read through the app's own check of the
/// files: it waits until the trackers' definitions are the note's new ones.
fn tournament_changed(shell: &mut Shell, bytes: &[u8]) {
    let before = shell.read_app(|app| format!("{:?}", app.trackers.rules.trackers));
    shell.outside_change_of("Tournament.md", bytes, move |root| {
        format!("{:?}", root.app.trackers.rules.trackers) != before
    });
}

fn bell_proposes_favor(shell: &mut Shell) {
    let mut note = fs::read_to_string(campaign_file(shell, "Tournament.md")).unwrap();
    let bell = "Roll each rival. Check d6 for wandering.\n";
    let at = note.find(bell).expect("the first Bell") + bell.len();
    note.insert_str(at, ">       changes:\n>       - {tracker: favor, add: 1}\n");
    tournament_changed(shell, note.as_bytes());
}

fn in_table<'a>(id: &str, name: &'a str) -> Query<'a> {
    Query::under(format!("screen-tile-table-{id}-box"), name)
}

/// The tile `id`'s box on the grid `Table`.
fn tile_box(shell: &mut Shell, id: &str) -> Bounds<Pixels> {
    shell
        .bounds(&format!("id:screen-tile-table-{id}-box"))
        .unwrap_or_else(|| panic!("the tile {id}"))
}

/// The words painted in the tile `id`, joined.
fn words_in(shell: &mut Shell, id: &str) -> String {
    let tile = tile_box(shell, id);
    words_in_box(shell, tile)
}

fn words_in_notes(shell: &mut Shell, id: &str) -> String {
    let tile = shell.expect_bounds(&format!("id:screen-tile-notes-{id}-box"), "the Notes tile");
    words_in_box(shell, tile)
}

fn words_in_box(shell: &mut Shell, tile: Bounds<Pixels>) -> String {
    shell
        .texts()
        .into_iter()
        .filter(|(_, at)| tile.contains(&at.center()))
        .map(|(words, _)| words)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether a target named `name` lies in the tile `id`.
fn in_tile(shell: &mut Shell, id: &str, name: &str) -> bool {
    let tile = tile_box(shell, id);
    crate::gui::kit::probe::find_all(name)
        .iter()
        .any(|at| tile.contains(&at.center()))
}

fn race_clock(shell: &mut Shell) -> i64 {
    shell.read_app(|app| {
        let trackers = &app.trackers;
        trackers.state.value(&trackers.rules, "race_clock", None)
    })
}

/// The trackers' newest entries as a press made them, without what tells two presses apart
/// (ids, the session, the press's own id).
fn newest_change(shell: &mut Shell) -> Vec<(Option<String>, Option<i64>, Option<String>)> {
    shell.read_app(|app| {
        app.trackers
            .newest()
            .iter()
            .map(|entry| (entry.tracker.clone(), entry.add, entry.why.clone()))
            .collect()
    })
}

/// Whether tile `id` itself has the keyboard (not a row or a control in it).
fn tile_has_keyboard(shell: &mut Shell, id: &str) -> bool {
    let id = id.to_owned();
    shell.update(move |root, window, _| {
        root.pages.screen.loaded.as_ref().is_some_and(|loaded| {
            loaded
                .tiles
                .iter()
                .any(|(key, state)| key.tile().0 == id && state.focus.is_focused(window))
        })
    })
}

/// The Due tile is one more view of the trackers' Due list: after a press that makes a notice
/// due, its rows are Trackers' notices in their order. Enter on a row reads the notice.
/// Only Done applies its choices. Undo brings it back in both views. Delete is Dismiss. Its result is
/// the trackers' one result: after A (Done in the tile) and an unrelated B on Trackers, Undo is
/// B's by the trackers' rule (the newest act), B's change stays until then, and the tile offers
/// no Undo of A while B is newest. The keyboard goes with the notice, not the place: when the
/// notice before it goes, it stays on its own; when its own goes, the tile takes it. Captures:
/// empty, a notice with proposed changes, focused, with its result, several notices with a
/// chosen row.
#[test]
fn the_due_tile_is_the_trackers_due_list() {
    for window in SIZES {
        let suffix = dims(window);
        let mut shell = trackers_screen(&sized("screen-due", window), window);
        bell_proposes_favor(&mut shell);
        assert!(
            words_in(&mut shell, "due").contains(super::tiles::NOTHING_DUE),
            "nothing is due yet"
        );
        assert!(
            words_in(&mut shell, "none").contains(super::tiles::NONE_CHOSEN),
            "a quick-action tile with none chosen says so"
        );
        shell.capture(&format!("screen-trackers__01-empty__{suffix}"));
        // A press that passes a mark: the Bell is due, in the tile as on Trackers.
        shell.click("id:screen-quick-table-5:quick-view-1");
        let due: Vec<String> = shell.read_app(|app| {
            crate::trackers::view::due_rows(&app.trackers)
                .into_iter()
                .map(|row| row.parts.done_name)
                .collect()
        });
        assert_eq!(due, ["Done: Bell"], "the trackers' Due list");
        assert!(
            words_in(&mut shell, "due").contains("Done applies Crowd Favor +1"),
            "the proposed change under its words: {}",
            words_in(&mut shell, "due")
        );
        for (at, name) in due.iter().enumerate() {
            let row = row_press(&mut shell, "table", "due", at);
            assert!(
                shell.has_target(&row) && in_tile(&mut shell, "due", name),
                "row {at} of the tile is {name}"
            );
        }
        assert_eq!(
            row_ids(&mut shell, "table", "due").len(),
            due.len(),
            "and no other row"
        );
        result_at_footer(&mut shell, "Undo: Cistern or Sands");
        shell.click("Show notice");
        crate::gui::pages::trackers::tests::expect_focus(&mut shell, "Roll Rival Track");
        shell.click("Crowd Favor +1");
        assert!(words_in(&mut shell, "due").contains("Done applies no changes"));
        click_in(&mut shell, "due", "Done: Bell");
        shell.click("Undo: Bell done");
        assert!(
            words_in(&mut shell, "due").contains("Done applies no changes"),
            "Undo Done reticked a rejected change"
        );
        shell.click(Query::under("trackers-scroll", "Done: Bell"));
        shell.click("Undo: Bell done");
        shell.click("Crowd Favor +1");
        assert!(words_in(&mut shell, "due").contains("Done applies Crowd Favor +1"));
        shell.press("ctrl-t");
        assert!(
            !shell.lookup_open(),
            "the link opened the panel, Ctrl+T closes it"
        );
        let before = newest_change(&mut shell);
        let read = |shell: &mut Shell| {
            assert_eq!(shell.due_count(), 1, "the Bell stays due");
            assert_eq!(newest_change(shell), before, "reading writes no change");
            assert!(shell.trackers_open(), "the notice opens in Trackers");
            crate::gui::pages::trackers::tests::expect_focus(shell, "Roll Rival Track");
            shell.expect_unclipped("Crowd Favor +1");
            let detail = painted(shell);
            assert!(
                detail.contains("Roll each rival. Check d6 for wandering.")
                    && detail.contains("Done applies Crowd Favor +1"),
                "the full instructions and changes can be read"
            );
        };
        let open = if in_tile(&mut shell, "due", "Open in Trackers") {
            "Open in Trackers"
        } else {
            "Open"
        };
        click_in(&mut shell, "due", open);
        read(&mut shell);
        shell.capture(&format!("screen-due-detail__{suffix}"));
        shell.press("ctrl-t");
        let tile = tile_box(&mut shell, "due");
        let text = shell
            .unique_text(|words, at| tile.contains(&at.center()) && words.starts_with("Bell."))
            .expect("notice text in the Due tile")
            .1;
        shell.click_at(text.center());
        read(&mut shell);
        shell.press("ctrl-t");
        shell.capture(&format!("screen-trackers__02-notice-and-result__{suffix}"));
        // Enter on the row reads. Enter on its Done button applies the checked change.
        shell.press("alt-2 down");
        assert_eq!(row_with_keyboard(&mut shell), Some(0));
        shell.capture(&format!("screen-trackers__03-due-focused__{suffix}"));
        shell.press("enter");
        read(&mut shell);
        shell.press("ctrl-t alt-2 down tab tab");
        let done = row_press(&mut shell, "table", "due", 0)
            .replace("screen-row-press-", "screen-row-act-");
        crate::gui::pages::trackers::tests::expect_focus(&mut shell, &done);
        shell.press("enter");
        assert_eq!(shell.due_count(), 0, "Done ended it");
        let undo = "Undo: Bell done";
        result_at_footer(&mut shell, undo);
        // Trackers beside the page: the notice is gone there too, and its footer shows the one
        // result.
        shell.press("ctrl-t");
        assert!(shell.trackers_open());
        assert!(
            !crate::gui::kit::probe::names()
                .iter()
                .any(|name| name.starts_with("id:trackers-due-")),
            "Trackers has no Due row"
        );
        assert_eq!(
            crate::gui::kit::probe::find_all(undo).len(),
            1,
            "the shared footer shows one result across tiles and the Trackers panel"
        );
        shell.capture(&format!("screen-trackers__04-due-result__{suffix}"));
        // The tile's Undo brings the notice back in both.
        let undo_at = result_at_footer(&mut shell, undo);
        shell.click_at(undo_at.center());
        assert_eq!(shell.due_count(), 1, "Undo: back");
        assert!(
            {
                let row = row_press(&mut shell, "table", "due", 0);
                shell.has_target(&row)
            } && crate::gui::kit::probe::names()
                .iter()
                .any(|name| name.starts_with("id:trackers-due-") && name.ends_with("-done")),
            "in the tile and on Trackers"
        );
        shell.press("ctrl-t");
        assert!(shell.read_app(|app| !app.lookup.open), "Lookup closes");
        // Delete on the row is `Dismiss`.
        shell.press("alt-2 down delete");
        assert_eq!(shell.due_count(), 0, "dismissed");
        result_at_footer(&mut shell, "Undo: Bell dismissed");
        if window == SIZES[0] {
            // A chosen row in a tile whose body scrolls: its words on the tile's text edge, its
            // ring before the scroll lane.
            shell.click("Undo: Bell dismissed");
            for _ in 0..3 {
                shell.click("id:screen-quick-table-5:quick-view-1");
            }
            assert_eq!(shell.due_count(), 4, "four Bells");
            shell.press("alt-2 down down");
            assert_eq!(row_with_keyboard(&mut shell), Some(1));
            let tile = tile_box(&mut shell, "due");
            let last = row_press(&mut shell, "table", "due", 3);
            let last = shell.bounds(&last);
            assert!(
                last.is_none_or(|last| last.bottom() > tile.bottom()),
                "the body scrolls: the last row is below the tile"
            );
            shell.capture(&format!("screen-trackers__06-chosen-scrolls__{suffix}"));
        }
        if window != SIZES[1] {
            continue;
        }
        // A, an unrelated B, and Undo by the trackers' rule.
        shell.click("Undo: Bell dismissed");
        assert_eq!(shell.due_count(), 1);
        click_in(&mut shell, "due", "Done: Bell");
        assert_eq!(shell.due_count(), 0, "A: Done");
        let favor = |shell: &mut Shell| {
            shell.read_app(|app| {
                let trackers = &app.trackers;
                trackers.state.value(&trackers.rules, "favor", None)
            })
        };
        // A's Done applied its proposed change.
        let after_a = favor(&mut shell);
        assert_eq!(after_a, 1, "A applied the Bell's change");
        shell.press("ctrl-t");
        shell.click("Crowd loves it");
        assert_eq!(favor(&mut shell), after_a + 1, "B: on Trackers");
        shell.expect_no_target(
            undo,
            "while B is the newest act, the footer offers no Undo of A",
        );
        assert_eq!(shell.due_count(), 0, "A stays");
        assert_eq!(
            crate::gui::kit::probe::find_all("Undo: Crowd loves it").len(),
            1,
            "the shared footer shows the panel's result once"
        );
        shell.click("Undo: Crowd loves it");
        assert_eq!(favor(&mut shell), after_a, "Undo takes the newest act, B");
        assert_eq!(shell.due_count(), 0, "A stays");
        result_at_footer(&mut shell, undo);
        // Two notices, the keyboard on the second. When the first goes, the keyboard stays on
        // its notice, now the first row; when its own goes, the tile takes it.
        shell.press("ctrl-t");
        shell.click_through(&[
            "id:screen-quick-table-5:quick-view-1",
            "id:screen-quick-table-5:quick-view-1",
        ]);
        let notices = |shell: &mut Shell| {
            shell.read_app(|app| {
                crate::trackers::view::due_rows(&app.trackers)
                    .into_iter()
                    .map(|row| row.notice.id)
                    .collect::<Vec<_>>()
            })
        };
        let both = notices(&mut shell);
        assert_eq!(both.len(), 2, "two Bells are due");
        shell.press("alt-2 down down");
        assert_eq!(row_with_keyboard(&mut shell), Some(1));
        shell.capture(&format!("screen-trackers__05-several-chosen__{suffix}"));
        shell.update_and_notify(|root| {
            let first = crate::trackers::view::due_rows(&root.app.trackers).remove(0);
            let asker = root
                .app
                .trackers
                .asker(crate::trackers::view::AskedIn::Trackers);
            root.app
                .trackers
                .press_done(&first.notice, &first.parts.ticks, asker);
        });
        assert_eq!(notices(&mut shell), both[1..], "the first is done");
        assert_eq!(
            row_with_keyboard(&mut shell),
            Some(0),
            "the keyboard stayed on its notice"
        );
        // Tab through Open in Trackers to Done. The row keeps the keyboard. When
        // its notice goes, the keyboard goes back to the tile from there too.
        shell.press("tab tab");
        assert!(
            row_with_keyboard(&mut shell) == Some(0) && !tile_has_keyboard(&mut shell, "due"),
            "a control in the row has the keyboard"
        );
        shell.update_and_notify(|root| {
            let last = crate::trackers::view::due_rows(&root.app.trackers).remove(0);
            let asker = root
                .app
                .trackers
                .asker(crate::trackers::view::AskedIn::Trackers);
            root.app
                .trackers
                .press_done(&last.notice, &last.parts.ticks, asker);
        });
        assert!(notices(&mut shell).is_empty(), "its own is done");
        assert!(
            tile_has_keyboard(&mut shell, "due"),
            "its row is gone: the tile has the keyboard"
        );
        shell.press("enter");
        assert!(
            tile_has_keyboard(&mut shell, "due") && notices(&mut shell).is_empty(),
            "Enter acts on nothing"
        );
        // A gap in the clock is visible both with and without working value notices.
        let note = fs::read_to_string(campaign_file(&mut shell, "Tournament.md")).unwrap();
        let dated = note.replacen(
            "> trackers:\n",
            "> day_marks:\n>   market: {name: Market, every: 2, say: Market.}\n> trackers:\n",
            1,
        );
        shell.outside_change_of("Tournament.md", dated.as_bytes(), |root| {
            !root.app.trackers.rules.day_marks.is_empty()
        });
        shell.update_and_notify(|root| {
            root.app.timeline.moved_under_edit = Some("Timeline.md changed.".to_owned());
            root.app
                .trackers
                .follow_clock(crate::trackers::clock(&root.app.timeline));
        });
        assert!(
            words_in(&mut shell, "due").contains("Day notices paused"),
            "the tile reports a paused clock"
        );
        click_in(&mut shell, "due", "Open Trackers");
        assert!(shell.trackers_open());
        assert!(shell.has_text(|words| words.contains("No day mark shows")));
        shell.press("ctrl-t");
        shell.click("id:screen-quick-table-5:quick-view-3");
        assert_eq!(
            shell.due_count(),
            1,
            "a working value notice remains available"
        );
        assert!(words_in(&mut shell, "due").contains("Day notices paused"));
        shell.update_and_notify(|root| {
            root.app.timeline.moved_under_edit = None;
            let timeline = &mut root.app.timeline;
            timeline.add(crate::timeline::Kind::Day, None);
            let road = timeline.add(crate::timeline::Kind::Travel, None);
            timeline.event_mut(&road).unwrap().duration = "5 days".into();
            timeline.touch();
            timeline.save();
        });
        assert_eq!(shell.due_count(), 2);
        shell.press("alt-2 down shift-f10");
        shell.expect_unclipped("Dismiss 2 days of Market");
        shell.capture(&format!("screen-due-series__menu__{suffix}"));
        shell.click("Dismiss 2 days of Market");
        assert_eq!(
            shell.due_count(),
            1,
            "dismissing Market keeps the value notice"
        );
        let ledger = shell.read_app(|app| app.trackers.ledger_path().unwrap());
        fs::write(ledger, "---\ntrackers_version: [\n---\n").unwrap();
        shell.update_and_notify(|root| root.app.trackers.read_disk());
        for id in ["due", "quick"] {
            assert!(
                words_in(&mut shell, id).contains("Open Trackers (Ctrl+T) to mend it."),
                "{id} explains how to repair the ledger"
            );
        }
    }
}

/// The shared footer can point into Trackers while it is in the grid. The rail jumps there
/// again after a second action, with the first notice still open.
#[test]
fn trackers_in_the_lookup_tile() {
    use crate::gui::pages::trackers::tests::expect_focus;
    // The actions fit a tall tile, so Trackers adds room below them to keep their place.
    for window in SIZES.into_iter().chain([TALL_WINDOW]) {
        let suffix = dims(window);
        let mut shell = trackers_screen(&sized("screen-trackers-lookup", window), window);
        write_screen(
            &mut shell,
            r#"{
          "version": 1,
          "grids": [{ "id": "table", "name": "Table", "tiles": [
            { "id": "lookup", "col": 0, "row": 0, "cols": 4, "rows": 8, "kind": "lookup" }
          ] }]
        }"#,
        );
        shell.press("ctrl-t");
        shell.capture(&format!("screen-trackers__07-in-lookup__{suffix}"));
        crate::gui::pages::trackers::tests::repeated_presses(&mut shell, |shell| {
            shell.press("ctrl-z")
        });
        shell.click("Cistern or Sands");
        shell.click("Show notice");
        expect_focus(&mut shell, "Roll Rival Track");
        crate::gui::pages::trackers::tests::check_later_roll(
            &mut shell,
            &format!("screen-trackers__07a-review__{suffix}"),
        );
        shell.click("Roll Rival Track");
        assert!(
            shell.has_text(|words| words.starts_with("Keyring: ")),
            "the tile rolls for the next rival"
        );
        crate::gui::pages::trackers::tests::press_in_view(&mut shell, "Take seal: Party");
        shell.click("Show notice");
        expect_focus(&mut shell, "Done: First seal for Party");
        shell.click("id:nav-trackers");
        assert!(!shell.trackers_open());
        shell.click("First due notice");
        expect_focus(&mut shell, "Roll Rival Track");
        assert!(in_tile(&mut shell, "lookup", "Roll Rival Track"));
        shell.capture(&format!("screen-trackers__08-notices-in-lookup__{suffix}"));
        if window == SIZES[1] {
            // Carry the player's d6 past an unrelated time change and the rail.
            shell.type_in("Enter a roll for Rival Track", "6");
            crate::gui::pages::trackers::tests::press_in_view(&mut shell, "Enter room");
            shell.click("id:nav-trackers");
            shell.click("First due notice");
            shell.click("Undo: Enter room");
            shell.click("Use roll");
            assert!(
                shell.has_text(|words| words.starts_with("Convicts: 6 · Takes a seal")),
                "the physical roll stays with the third rival"
            );
            use crate::gui::pages::trackers::tests::value;
            assert_eq!(
                value(&mut shell, "race_clock", None),
                20,
                "Undo restores the time"
            );
            assert_eq!(
                value(&mut shell, "seals", Some("Party")),
                1,
                "the Party keeps its seal"
            );
        }
        if window == SIZES[0] {
            shell.click_through(&["id:nav-trackers", "Arrange", "First due notice"]);
            assert!(arranging(&mut shell), "the due count waits for Done");
            shell.click("Done and open Trackers");
            expect_focus(&mut shell, "Roll Rival Track");
        }
        crate::gui::pages::trackers::tests::press_in_view(&mut shell, "History of Seals");
        expect_focus(&mut shell, "Seals history");
        assert!(in_tile(&mut shell, "lookup", "Seals history 1"));
        shell.click("id:lookup-tile-back");
        expect_focus(&mut shell, "History of Seals");
        shell.press("ctrl-t");
        assert!(!shell.trackers_open(), "Ctrl+T returns to Lookup");
    }
}

/// The campaign's file `name`.
fn campaign_file(shell: &mut Shell, name: &str) -> std::path::PathBuf {
    shell.read_app(|app| {
        app.campaigns
            .active_campaign()
            .expect("a campaign")
            .path
            .join(name)
    })
}

/// Press the target `name` in the tile `id` (two tiles can show one result).
fn click_in(shell: &mut Shell, id: &str, name: &str) {
    shell.click(in_table(id, name));
}

/// Whether `a` comes before `b` in reading order: a line above, or on one line to its left.
fn reads_before(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
    let (a, b) = (a.center(), b.center());
    let line = px(12.0);
    a.y + line < b.y || ((a.y - b.y).abs() < line && a.x < b.x)
}

/// Where the words `words` were painted in the tile `id`.
fn words_at(shell: &mut Shell, id: &str, words: &str) -> Bounds<Pixels> {
    shell.expect_text(in_table(id, words))
}

/// The quick-action tile presses the trackers' own actions: a press and digit N make the change
/// the Trackers page's own button makes, with the trackers' result and Undo in the tile; a digit
/// typed in the amount field is the field's, and the field is the tile's alone (Trackers beside it
/// draws its button, and Trackers' blur does not close it); an action taken out of play by an
/// outside edit of the note shows as missing in its own slot while the later ones keep their
/// digits; the settings' Save writes the tile's actions in the order they were ticked, with the
/// page's Undo, and a Save after an outside change of the tile says so. Two actions with one
/// label: the tile's reference names both and presses neither, and the settings tell them apart
/// by what they do (`does`), so a tile presses the one it names, also after an edit swaps the
/// two, and shows that act's result only. Captures:
/// content and least span, focused with a footer line, the amount field and its refusal, a
/// missing action, the settings dialog, and the result of an act that recorded nothing.
#[test]
fn the_quick_action_tile_presses_the_trackers_actions() {
    for window in SIZES {
        let suffix = dims(window);
        let mut shell = trackers_screen(&sized("screen-quick", window), window);
        // The legal two-column, one-row tile keeps a complete action even at the
        // smallest row height. Its handle must never steal a press on Remove or Move.
        for height in [48, 56, 72] {
            shell.click("Arrange");
            shell.replace_in("id:screen-row-height-well", &height.to_string());
            shell.press("enter");
            assert_eq!(
                shell.read_app(|app| app.screen_kept.row_height),
                Some(height)
            );
            let narrow = tile_box(&mut shell, "narrow");
            assert!(
                words_in(&mut shell, "narrow").contains("Enter room"),
                "the narrow preview shows the first chosen action"
            );
            shell.expect_no_target(
                "id:screen-quick-table-6:narrow-view-0",
                "a preview has no buttons",
            );
            let mut control = |name: &str| {
                shell.expect_bounds(in_table("narrow", name), "the narrow preview control")
            };
            let resize = control("resize Tile 3 · Quick actions");
            let drag = control("move Tile 3 · Quick actions");
            let remove = control("Remove tile “Tile 3 · Quick actions”");
            for target in [drag, resize, remove] {
                assert!(target.size.height >= MIN_TARGET && target.size.width >= MIN_TARGET);
                assert_eq!(target.intersect(&narrow), target);
            }
            assert!(apart(drag, resize) && apart(resize, remove) && apart(drag, remove));
            if height == 48 {
                if window == SIZES[0] {
                    assert!(
                        words_in(&mut shell, "narrow")
                            .lines()
                            .any(|word| word == "4")
                    );
                }
                shell.click_at(drag.center());
                shell.press("1");
                assert_eq!(race_clock(&mut shell), 0, "the preview cannot act");
                shell.capture(&format!("screen-quick__09-short-arrange__{suffix}"));
            }
            shell.click("Done");
            let name = "id:screen-quick-table-6:narrow-view-0";
            shell.expect_unclipped(name);
            if height == 48 && window == SIZES[0] {
                shell.press("alt-3 end");
                assert!(
                    tab_state(&mut shell, "narrow", |tab| tab.body.offset().y) < px(0.),
                    "End scrolls the Quick actions tile"
                );
                shell.press("home");
            }
            shell.press("alt-3 tab tab tab");
            // A scrolling body offers its own keyboard stop before the first action.
            if in_tile(&mut shell, "narrow", "Reading area") {
                shell.press("tab");
            }
            crate::gui::pages::trackers::tests::expect_focus(&mut shell, name);
            if height == 48 {
                shell.capture(&format!("screen-quick__10-short-focus__{suffix}"));
            }
        }
        // A press in the tile, and the same action on Trackers: one change.
        shell.click("id:screen-quick-table-5:quick-view-0");
        assert_eq!(race_clock(&mut shell), 10);
        let from_tile = newest_change(&mut shell);
        // The result is in the page's shared footer, outside the tile, and it is the tile's
        // (`kit::undo_key`). F6 gives the next tile the keyboard, on its box: Ctrl+Z there
        // presses no Undo of this tile, and its line shows no key.
        let labelled = |shell: &mut Shell| {
            let undo = result_at_footer(shell, "Undo: Enter room");
            shell
                .texts()
                .iter()
                .any(|(words, seen)| words == "Ctrl+Z" && undo.contains(&seen.center()))
        };
        shell.press("f6");
        assert!(
            focused_tile(&mut shell).is_some_and(|tile| tile != "quick"),
            "another tile has the keyboard"
        );
        assert!(!labelled(&mut shell), "no key on another tile's line");
        shell.press("ctrl-z");
        assert_eq!(race_clock(&mut shell), 10, "another tile's Ctrl+Z");
        // The tile's own box has the keyboard (Alt+1): its line shows the key, and Ctrl+Z
        // presses its Undo.
        shell.press("alt-1");
        assert!(tile_has_keyboard(&mut shell, "quick"), "the box has it");
        assert!(labelled(&mut shell), "the tile's line shows Ctrl+Z");
        shell.press("ctrl-z");
        assert_eq!(
            race_clock(&mut shell),
            0,
            "Ctrl+Z in the tile: the tile's Undo"
        );
        // At the least span (2 × 1, one grid row) the buttons wrap and scroll, and the body keeps
        // its row while the result shows in the shared footer.
        shell.click("id:screen-quick-table-6:narrow-view-0");
        assert_eq!(race_clock(&mut shell), 10);
        let narrow = tile_box(&mut shell, "narrow");
        let first = shell.expect_unclipped("id:screen-quick-table-6:narrow-view-0");
        assert!(
            narrow.contains(&first.center()),
            "the body keeps its row in the least span"
        );
        let lane = narrow.right() - crate::gui::theme::SCROLL_BAR_WIDTH;
        assert!(
            first.right() + crate::gui::theme::HAIRLINE_WIDTH <= lane + px(0.5),
            "the button {first:?} must end before the scroll bar at {lane:?}"
        );
        result_at_footer(&mut shell, "Undo: Enter room");
        shell.capture(&format!("screen-quick__00-result-least-span__{suffix}"));
        shell.click("Undo: Enter room");
        assert_eq!(race_clock(&mut shell), 0, "its Undo");
        shell.press("ctrl-t");
        shell.click(Query::under("trackers-scroll", "Enter room"));
        assert_eq!(race_clock(&mut shell), 10);
        assert_eq!(
            newest_change(&mut shell),
            from_tile,
            "the tile's press is Trackers' press"
        );
        // Digit N presses action N while the tile has the keyboard; each button shows its digit.
        shell.press("alt-1 1");
        assert_eq!(race_clock(&mut shell), 20, "1 is Enter room");
        assert_eq!(newest_change(&mut shell), from_tile, "the same change");
        // Trackers beside the grid shows the same result; it stays the tile's: Ctrl+Z in the
        // tile presses its Undo.
        shell.press("ctrl-z");
        assert_eq!(
            race_clock(&mut shell),
            10,
            "beside Trackers, the tile's Undo"
        );
        shell.press("1");
        assert_eq!(race_clock(&mut shell), 20);
        // Tab reaches the first button, which draws the focus ring; the digits stay the tile's.
        shell.press("tab");
        assert!(
            !tile_has_keyboard(&mut shell, "quick")
                && focused_tile(&mut shell).as_deref() == Some("quick"),
            "Tab moves to a button in the tile"
        );
        shell.capture(&format!("screen-quick__01-focused-result__{suffix}"));
        if window == SIZES[0] {
            crate::gui::pages::trackers::tests::press_in_view(
                &mut shell,
                "id:trackers-action-race_clock--0-4",
            );
            shell.type_text("7");
            shell.press("ctrl-t alt-1 1");
            assert_eq!(
                race_clock(&mut shell),
                20,
                "a hidden field must keep shortcuts paused"
            );
            click_in(&mut shell, "quick", "Return to amount");
            shell.press("escape");
            assert!(
                !shell.read_app(|app| app.trackers.asking_open()),
                "cancel the resumed amount"
            );
            shell.press("alt-1");
        }
        // Action 3 asks for an amount: its field opens in its place with the keyboard, in this
        // tile only; Trackers beside it draws its button. A digit typed there is the field's,
        // never action 2's press.
        let fourth = "id:screen-quick-table-5:quick-view-3";
        let next = shell.expect_unclipped(fourth);
        shell.press("3");
        assert!(shell.read_app(|app| app.trackers.asking_open()), "it asks");
        let fields = crate::gui::kit::probe::find_all("Fight minute words");
        assert!(
            fields.len() == 1 && tile_box(&mut shell, "quick").contains(&fields[0].center()),
            "one field, in the tile"
        );
        shell.expect_bounds(
            "id:trackers-action-race_clock--0-4",
            "Trackers draws its button",
        );
        // Trackers' own blur closes only a field opened on Trackers.
        shell.update_app(|app| {
            app.trackers
                .end_asking(&crate::trackers::view::AskedIn::Trackers, false)
        });
        assert!(shell.read_app(|app| app.trackers.asking_open()), "it stays");
        crate::gui::pages::trackers::tests::mistype_number(&mut shell);
        shell.capture(&format!("screen-quick__02b-check-amount__{suffix}"));
        shell.type_text("2");
        assert_eq!(race_clock(&mut shell), 20, "the typed 2 pressed nothing");
        assert_eq!(
            shell.expect_unclipped(fourth),
            next,
            "the amount field keeps the next action in place"
        );
        shell.press("tab");
        assert_eq!(
            shell.read_app(|app| app.trackers.test_typed().map(str::to_owned)),
            Some("2".to_owned()),
            "focus change keeps a tile amount"
        );
        shell.click("Fight minute words");
        shell.capture(&format!("screen-quick__02-amount__{suffix}"));
        shell.press("enter");
        assert_eq!(
            race_clock(&mut shell),
            22,
            "Enter presses it with the amount"
        );
        shell.press("ctrl-t");
        // An act that records nothing: the note changed on disk since the app read it, so the
        // typed amount is refused. The field opens again in the tile with the number, and the
        // tile's footer says why.
        let note = campaign_file(&mut shell, "Tournament.md");
        let text = fs::read_to_string(&note).unwrap();
        fs::write(&note, text.replace("goal: 120", "goal: 121")).unwrap();
        shell.press("alt-1 3");
        shell.type_text("5");
        shell.press("enter");
        assert_eq!(race_clock(&mut shell), 22, "it recorded nothing");
        assert!(
            shell.read_app(|app| app.trackers.unrecorded().is_some()),
            "and says why"
        );
        assert_eq!(
            shell.read_app(|app| app.trackers.test_typed().map(str::to_owned)),
            Some("5".to_owned()),
            "the field keeps the number"
        );
        assert_eq!(
            crate::gui::kit::probe::find_all("Fight minute words").len(),
            1,
            "in the tile"
        );
        let refusal_first = |shell: &mut Shell| {
            let words = footer_words(shell);
            let refusal = words
                .find("Nothing was recorded for Fight minute.")
                .unwrap();
            let saved = words.find("Last change:").unwrap();
            assert!(
                refusal < saved && words.contains("Elapsed race time changed to 22."),
                "{words}"
            );
            result_at_footer(shell, "Undo: Fight minute");
        };
        refusal_first(&mut shell);
        shell.capture(&format!("screen-quick__06-amount-refused__{suffix}"));
        shell.press("escape");
        // The amount field opens in tonight's session. The DM switches to a synced one
        // before Enter. The press is for the session its field opened
        // in (`trackers::view::Asker`): it records under neither, and the tile says why.
        shell.press("alt-1 3");
        shell.type_text("6");
        assert_eq!(
            shell.read_app(|app| app.trackers.test_typed().map(str::to_owned)),
            Some("6".to_owned()),
            "the field is open with the number"
        );
        let ledger = shell
            .read_app(|app| app.trackers.ledger_path())
            .expect("Trackers.md");
        let ledger_before = fs::read(&ledger).ok();
        let tonight = session_file(&mut shell);
        let tonight_text = fs::read_to_string(&tonight).unwrap();
        let newer: String = tonight_text
            .split_inclusive('\n')
            .map(|line| {
                if line.starts_with("session_id:") {
                    format!("session_id: {}\n", uuid::Uuid::from_u128(0x5e55_0998))
                } else if line.starts_with("session_number:") {
                    "session_number: 98\n".to_owned()
                } else {
                    line.to_owned()
                }
            })
            .collect();
        let newer_file = tonight.with_file_name("98 Synced.md");
        fs::write(&newer_file, &newer).unwrap();
        let rescan = |shell: &mut Shell| {
            shell.update_and_notify(|root| root.app.sessions.scan_folder_now());
        };
        let previous = shell.selected_session().unwrap();
        rescan(&mut shell);
        assert_eq!(
            shell.update_app(|app| app.sessions.gv_played()),
            Some(previous)
        );
        shell.update_and_notify(|root| {
            assert!(
                root.app
                    .sessions
                    .switch_play(uuid::Uuid::from_u128(0x5e55_0998))
            )
        });
        assert_eq!(
            shell.update_app(|app| app.sessions.played_session()),
            crate::sessions::page::Played::Session(uuid::Uuid::from_u128(0x5e55_0998)),
            "the synced session is the one played"
        );
        shell.press("enter");
        assert_eq!(
            fs::read(&ledger).ok(),
            ledger_before,
            "neither session receives the press"
        );
        assert!(
            footer_words(&mut shell).contains("The session being played changed."),
            "the tile says why: {}",
            words_in(&mut shell, "quick")
        );
        shell.press("escape");
        shell.update_and_notify(|root| assert!(root.app.sessions.switch_play(previous)));
        fs::remove_file(&newer_file).unwrap();
        rescan(&mut shell);
        // The rule changes while the amount field is open: Enter presses the action the field
        // was opened for, so the write finds no such action, says why in the shared footer, and
        // the number stays in the field.
        shell.press("alt-1 3");
        shell.type_text("4");
        let minus = fs::read_to_string(&note).unwrap().replace(
            ">     - label: Fight minute\n>       add: ask",
            ">     - label: Fight minute\n>       add: -ask",
        );
        let before = shell.read_app(|app| format!("{:?}", app.trackers.rules.trackers));
        shell.synced_change_of("Tournament.md", minus.as_bytes(), move |root| {
            format!("{:?}", root.app.trackers.rules.trackers) != before
        });
        let clock = race_clock(&mut shell);
        shell.press("enter");
        assert_eq!(
            (
                race_clock(&mut shell),
                shell.read_app(|app| app.trackers.unrecorded().is_some()),
                shell.read_app(|app| app.trackers.test_typed().map(str::to_owned)),
            ),
            (clock, true, Some("4".to_owned())),
            "a changed action records nothing, says why, and keeps the number"
        );
        // The reason is the answer of the tile that asked, and of no other view: not the Due
        // tiles, not the narrow tile with the same action (which has no room for a footer, and
        // would give it to the page's footer), not the page.
        let reason = "That action changed in its note.";
        assert_eq!(
            painted(&mut shell).matches(reason).count(),
            1,
            "the reason shows once: {}",
            painted(&mut shell)
        );
        assert!(
            footer_words(&mut shell).contains(reason),
            "in the tile that asked"
        );
        refusal_first(&mut shell);
        shell.capture(&format!("screen-quick__08-action-changed__{suffix}"));
        shell.press("escape");
        // Trackers did not ask: beside the page, it does not show it either.
        shell.press("ctrl-t");
        assert!(side_panel(&mut shell), "Trackers is open beside the page");
        assert_eq!(
            painted(&mut shell).matches(reason).count(),
            1,
            "Trackers shows no reason of a tile's act"
        );
        shell.press("ctrl-t");
        // A sync that takes the tile out of the file: it leaves the screen, and its answer ends
        // with it (`screen::tiles_hidden`); the same tile back does not bring the answer back.
        write_screen(
            &mut shell,
            &tracker_tiles().replacen(r#""id": "quick""#, r#""id": "elsewhere""#, 1),
        );
        assert_eq!(
            painted(&mut shell).matches(reason).count(),
            0,
            "the tile left"
        );
        write_screen(&mut shell, &tracker_tiles());
        assert!(
            in_tile(&mut shell, "quick", "Enter room"),
            "the tile is back: {}",
            words_in(&mut shell, "quick")
        );
        assert_eq!(
            painted(&mut shell).matches(reason).count(),
            0,
            "its answer does not come back with it"
        );
        // An outside edit of the house rule note takes the second action out of play, read as
        // the app reads it: its slot names it, muted, and the later actions keep their slots and
        // digits.
        let without = text.replace(">     - label: Cistern or Sands\n>       add: 20\n", "");
        tournament_changed(&mut shell, without.as_bytes());
        let missing = "Cistern or Sands (not in play)";
        shell.expect_no_target(
            "id:screen-quick-table-5:quick-view-1",
            "slot 2 is not a button",
        );
        let missing_at = words_at(&mut shell, "quick", missing);
        // A wrong reference: the title line's warning mark names it, above its slot (each tile
        // of the file has its own).
        let marks = crate::gui::kit::probe::find_all("Warning: “Cistern or Sands” is not in play.");
        assert!(
            marks.iter().any(|mark| mark.bottom() <= missing_at.top()
                && missing_at.top() - mark.bottom() < crate::gui::theme::Density::Read.row() * 2.0
                && mark.left() > missing_at.left()),
            "a warning mark {marks:?} is in the title line above {missing_at:?}"
        );
        let slot = |shell: &mut Shell, n: usize| {
            shell
                .bounds(&format!("id:screen-quick-table-5:quick-view-{n}"))
                .unwrap_or_else(|| panic!("slot {n} is a button"))
        };
        let (first, third) = (slot(&mut shell, 0), slot(&mut shell, 2));
        assert!(
            reads_before(first, missing_at) && reads_before(missing_at, third),
            "the missing action is in its own slot, the second"
        );
        let seals = |shell: &mut Shell| {
            shell.read_app(|app| {
                let trackers = &app.trackers;
                trackers
                    .state
                    .value(&trackers.rules, "seals", Some("Party"))
            })
        };
        let clock = race_clock(&mut shell);
        shell.press("alt-1 2");
        assert_eq!(race_clock(&mut shell), clock, "its digit does nothing");
        assert!(
            !shell.read_app(|app| app.trackers.asking_open()),
            "and opens nothing"
        );
        shell.press("4");
        assert_eq!(seals(&mut shell), 1, "4 is still Take seal: Party");
        shell.press("3");
        assert!(
            shell.read_app(|app| app.trackers.asking_open()),
            "3 is still Fight minute"
        );
        shell.press("escape");
        // A grid key from the amount field hides the tile: the field ends at the key, in the
        // trackers, and the digit and Enter after it in the same batch press nothing.
        shell.click_through(&["Arrange", "Add grid", "Keep Grid 2", "Done"]);
        shell.press("ctrl-1 alt-1 3");
        assert!(
            shell.read_app(|app| app.trackers.asking_open()),
            "the field is open"
        );
        let clock = race_clock(&mut shell);
        shell.type_text("17");
        shell.pointer_batch(vec![
            keystroke("ctrl-2"),
            keystroke("5"),
            keystroke("enter"),
        ]);
        assert_eq!(grid_shown(&mut shell), "Grid 2", "Ctrl+2 showed grid 2");
        assert!(
            !shell.read_app(|app| app.trackers.asking_open()),
            "the tile's amount field ended at the key that hid it"
        );
        assert_eq!(race_clock(&mut shell), clock, "and nothing was pressed");
        shell.press("ctrl-1");
        if window == SIZES[0] {
            shell.click("Resume Fight minute…");
            shell.press("enter");
            assert_eq!(
                race_clock(&mut shell),
                clock + 17,
                "resume applies only the parked digits once"
            );
            shell.press("alt-1 ctrl-z 3");
            shell.type_text("17");
            shell.press("ctrl-2 ctrl-1");
            shell.click("Resume Fight minute…");
            shell.press("escape alt-1 3");
            assert_eq!(
                shell.read_app(|app| app.trackers.test_typed().map(str::to_owned)),
                Some(String::new()),
                "Escape discards the parked amount"
            );
            shell.type_text("17");
            shell.press("ctrl-2");
            let changed = without.replace(
                "label: Fight minute\n>       add: ask",
                "label: Fight minute\n>       add: -ask",
            );
            tournament_changed(&mut shell, changed.as_bytes());
            let file = shell.read_app(|app| app.screen.file().unwrap());
            let original = file.read_to_string().unwrap();
            let mut grid: serde_json::Value = serde_json::from_str(&original).unwrap();
            grid["grids"][0]["tiles"][0]["tabs"][0]["actions"][2]["does"]["add"] = "-ask".into();
            write_screen(&mut shell, &grid.to_string());
            shell.press("ctrl-1 alt-1 3");
            assert_eq!(
                shell.read_app(|app| app.trackers.test_typed().map(str::to_owned)),
                Some(String::new()),
                "the changed rule cannot inherit the old amount"
            );
            shell.press("escape");
            write_screen(&mut shell, &original);
            tournament_changed(&mut shell, without.as_bytes());
        }
        let path = shell.read_app(|app| app.screen.file().unwrap());
        let kept: serde_json::Value =
            serde_json::from_slice(&path.read().expect("the DM screen file")).unwrap();
        assert_eq!(
            &settings_in_file(&kept, "quick")["actions"][1],
            &serde_json::json!({ "tracker": "race_clock", "label": "Cistern or Sands", "does": { "add": 20 } }),
            "the file keeps the reference in its slot"
        );
        shell.capture(&format!("screen-quick__03-missing__{suffix}"));
        // The settings: tick two in the tile with none, the second first; Save writes them in
        // that order, and the page's Undo puts the file back.
        shell.click("Change actions…");
        shell.capture(&format!("screen-quick__04-settings__{suffix}"));
        let reach = "Reach Kitchens seal · Elapsed race time";
        let enter = "Enter room · Elapsed race time";
        let previous = shell.expect_unclipped(reach);
        shell.click(reach);
        shell.press("tab space");
        shell.click(enter);
        assert_eq!(
            shell.expect_unclipped(reach),
            previous,
            "ticking adjacent actions moved the list"
        );
        shell.capture(&format!("screen-quick__04a-ordered__{suffix}"));
        shell.click("Alcove rest · Elapsed race time");
        shell.click("Move key 2 up");
        shell.expect_unclipped("Move key 1 down");
        shell.click("Move key 1 down");
        let before = path.read().expect("the file");
        shell = shell.reopen(&sized("screen-quick", window));
        shell.expect_index();
        assert_eq!(
            path.read().unwrap(),
            before,
            "close keeps the choices local"
        );
        shell.click("Resume session");
        shell.click("Change actions…");
        shell.expect_unclipped("Save actions");
        shell.press("ctrl-s");
        let mut written: serde_json::Value = serde_json::from_slice(&path.read().unwrap()).unwrap();
        let none = written["grids"][0]["tiles"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|tile| tile["id"] == "none")
            .unwrap();
        assert_eq!(
            none["tabs"][0]["actions"],
            serde_json::json!([
                { "tracker": "race_clock", "label": "Reach Kitchens seal", "does": { "add": 10 } },
                { "tracker": "race_clock", "label": "Enter room", "does": { "add": 10 } },
            ]),
            "the actions in the order they were ticked"
        );
        assert!(
            painted(&mut shell).contains("Changed settings for “Quick actions”."),
            "the page's result"
        );
        click_in(&mut shell, "none", "Tab actions for Quick actions");
        shell.click_through(&[
            "Change actions…",
            "Cancel",
            "Undo change to settings for “Quick actions”",
        ]);
        assert_eq!(path.read().unwrap(), before, "Undo: the bytes from before");
        // A Save after an outside change of the tile: the dialog stays, and says so.
        shell.click_through(&["Change actions…", "Enter room · Elapsed race time"]);
        // Edit the current format, so startup does not convert a legacy fixture under the test.
        none["tabs"][0]["actions"] = serde_json::from_str(RACE_ACTIONS).unwrap();
        write_screen(&mut shell, &written.to_string());
        shell.click("Save actions");
        assert!(
            painted(&mut shell)
                .contains("This tile changed in DM screen.json since you opened it."),
            "the changed tile's state"
        );
        shell.capture(&format!("screen-quick__05-settings-changed__{suffix}"));
        let outside = path.read().unwrap();
        shell.press("escape");
        shell.settle();
        click_in(&mut shell, "none", "Tab actions for Quick actions");
        shell.click("Change actions…");
        shell.expect_bounds("Keep editing", "Escape keeps the pending conflict");
        shell = shell.reopen(&sized("screen-quick", window));
        shell.expect_index();
        shell.click("Resume session");
        click_in(&mut shell, "none", "Tab actions for Quick actions");
        shell.click("Change actions…");
        shell.expect_bounds("Keep editing", "the outside change still needs a decision");
        shell.click("Discard");
        assert_eq!(
            path.read().unwrap(),
            outside,
            "Discard kept the outside edit"
        );
        if window != SIZES[1] {
            continue;
        }
        // Nine at most. An outside edit names ten in the tile with none: `Enter room`, then nine
        // that are not in play. The tile holds the first nine and says how many more the file
        // names; its settings block a tenth box, say that the rest stay in the file, and Save
        // writes them back after the nine, as they are.
        let gone = |n: u32| {
            format!(
                r#"{{ "tracker": "race_clock", "label": "Gone {n}", "does": {{ "add": {n} }} }}"#
            )
        };
        let enter = r#"{ "tracker": "race_clock", "label": "Enter room", "does": { "add": 10 } }"#;
        let ten: Vec<String> = std::iter::once(enter.to_owned())
            .chain((1..=9).map(gone))
            .collect();
        write_screen(
            &mut shell,
            &tracker_tiles().replace(
                r#"{ "id": "none", "col": 0, "row": 3, "cols": 3, "rows": 2, "kind": "quick-actions" }"#,
                &format!(
                    r#"{{ "id": "none", "col": 0, "row": 3, "cols": 3, "rows": 5, "kind": "quick-actions", "actions": [{}] }}"#,
                    ten.join(", ")
                ),
            ),
        );
        let words = words_in(&mut shell, "none");
        assert!(
            words.contains("Gone 8 (not in play)")
                && !words.contains("Gone 9")
                && words.contains("This tile shows nine. 1 more is chosen."),
            "the tile holds nine and names the rest: {words}"
        );
        shell.capture(&format!("screen-quick__09-nine-and-more__{suffix}"));
        let actions_of_none = || {
            let written: serde_json::Value = serde_json::from_slice(&path.read().unwrap()).unwrap();
            settings_in_file(&written, "none")["actions"].clone()
        };
        let listed = |actions: &[String]| -> serde_json::Value {
            serde_json::from_str(&format!("[{}]", actions.join(", "))).unwrap()
        };
        shell.click_through(&["Arrange", "id:screen-settings-table-none"]);
        assert!(
            painted(&mut shell).contains(
                "This tile shows nine. 1 more is chosen. They stay in the file as they are, after these."
            ),
            "the settings say what the save does with the rest"
        );
        shell.capture(&format!("screen-quick__10-settings-nine__{suffix}"));
        let enter = "Enter room · Elapsed race time";
        let reach = "Reach Kitchens seal · Elapsed race time";
        assert!(
            shell.expect_unclipped("Move key 9 up").left() > shell.expect_unclipped(reach).right(),
            "the ordered keys are beside the checkboxes"
        );
        let first = shell.expect_unclipped(enter);
        shell.click("Move key 1 down");
        assert_eq!(
            shell.expect_unclipped(enter),
            first,
            "a swap must leave the checkbox in place"
        );
        let chosen = shell.read(|root| {
            let Some(super::settings::DraftRef::QuickActions(draft)) = super::settings::draft(root)
            else {
                panic!("quick settings are still open");
            };
            draft.chosen.as_slice()[1].label.clone()
        });
        assert_eq!(chosen, "Enter room", "moving an action swaps its digit");
        shell.click("Move key 2 up");
        // A tenth box is blocked: a press ticks nothing.
        shell.click_through(&["Reach Kitchens seal · Elapsed race time", "Save actions"]);
        assert_eq!(
            actions_of_none(),
            listed(&ten),
            "no tenth, and the file's tenth entry stays where it was"
        );
        // With room, a tick goes last of the nine, and the rest follow it, as they are.
        shell.click_through(&[
            "id:screen-settings-table-none",
            "Enter room · Elapsed race time",
            "Reach Kitchens seal · Elapsed race time",
            "Save actions",
        ]);
        let reach =
            r#"{ "tracker": "race_clock", "label": "Reach Kitchens seal", "does": { "add": 10 } }"#;
        let mut moved: Vec<String> = (1..=8).map(gone).collect();
        moved.push(reach.to_owned());
        moved.push(gone(9));
        assert_eq!(
            actions_of_none(),
            listed(&moved),
            "the nine as ticked, then the file's rest"
        );
        shell.click("Done");
        write_screen(&mut shell, &tracker_tiles());
        // Two equal actions: an edit makes `Cistern or Sands` an `Enter room` that adds 10 too.
        // The tile's `Enter room` names both: it says so, and presses neither.
        let cistern = ">     - label: Cistern or Sands\n>       add: 20";
        let equal = text.replace(cistern, ">     - label: Enter room\n>       add: 10");
        tournament_changed(&mut shell, equal.as_bytes());
        assert!(
            words_in(&mut shell, "quick")
                .contains("Enter room (+10) (more than one action has this name)"),
            "{}",
            words_in(&mut shell, "quick")
        );
        assert!(!shell.has_target("id:screen-quick-table-5:quick-view-0"));
        let clock = race_clock(&mut shell);
        shell.press("alt-1 1");
        assert_eq!(race_clock(&mut shell), clock, "1 presses neither");
        // An `Enter room` that asks beside it, which Trackers leaves out, and a sync that puts
        // it first: the tile's `Enter room` is still the one that adds 10, and its digit opens
        // no amount field.
        let asks = text.replace(cistern, ">     - label: Enter room\n>       add: ask");
        let asks_first = asks.replacen(
            ">     - label: Enter room\n>       add: 10\n>     - label: Enter room\n>       add: ask",
            ">     - label: Enter room\n>       add: ask\n>     - label: Enter room\n>       add: 10",
            1,
        );
        assert_ne!(asks_first, asks, "the edit puts the asking one first");
        tournament_changed(&mut shell, asks_first.as_bytes());
        shell.press("alt-1 1");
        assert_eq!(
            (
                race_clock(&mut shell),
                shell.read_app(|app| app.trackers.asking_open())
            ),
            (clock + 10, false),
            "1 is still the Enter room that adds 10, and asks for nothing"
        );
        // Two actions with one label that do different things: `Cistern or Sands` (+20) is an
        // `Enter room` too. The tile's `Enter room` still names the one that adds 10.
        let twice = text.replace("label: Cistern or Sands", "label: Enter room");
        tournament_changed(&mut shell, twice.as_bytes());
        assert!(
            shell.has_target("Enter room (+10)"),
            "the tile's button says which: {}",
            painted(&mut shell)
        );
        let clock = race_clock(&mut shell);
        // The settings tell them apart: the tile with none takes the second.
        shell.click("Arrange");
        assert_eq!(
            crate::gui::kit::probe::find_all("Undo: Enter room").len(),
            1
        );
        let undo = result_at_footer(&mut shell, "Undo: Enter room");
        shell.click_at(undo.center());
        assert_eq!(
            race_clock(&mut shell),
            clock - 10,
            "the shared Undo works in Arrange"
        );
        // The result belongs to Trackers. Adding a grid writes the screen file and hides the
        // originating tab, while both results remain available.
        shell.click("Done");
        click_in(&mut shell, "quick", "Enter room (+10)");
        assert_eq!(race_clock(&mut shell), clock, "the action records again");
        shell.click_through(&["Arrange", "Add grid", "Keep Grid 2"]);
        assert_eq!(grid_shown(&mut shell), "Grid 2", "the new grid is shown");
        let screen_after_add = path.read().unwrap();
        let undo = result_at_footer(&mut shell, "Undo: Enter room");
        shell.click_at(undo.center());
        assert_eq!(
            race_clock(&mut shell),
            clock - 10,
            "Tracker Undo works after the originating grid is hidden"
        );
        assert_eq!(
            path.read().unwrap(),
            screen_after_add,
            "Tracker Undo keeps the new grid"
        );
        let undo_grid = undo_named(&mut shell, "Undo add");
        shell.click(&undo_grid);
        shell.click("id:screen-settings-table-none");
        let clock = race_clock(&mut shell);
        shell.capture(&format!("screen-quick__07-two-of-one-label__{suffix}"));
        shell.click_through(&["Enter room (+20) · Elapsed race time", "Save actions"]);
        let written: serde_json::Value = serde_json::from_slice(&path.read().unwrap()).unwrap();
        let none = written["grids"][0]["tiles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tile| tile["id"] == "none")
            .unwrap()
            .clone();
        assert_eq!(
            none["tabs"][0]["actions"],
            serde_json::json!([{ "tracker": "race_clock", "label": "Enter room", "does": { "add": 20 } }]),
            "the reference names the second by what it does"
        );
        shell.click("Done");
        // An edit swaps the two: the reference still names the one that adds 20.
        let swapped = twice.replacen(
            ">     - label: Enter room\n>       add: 10\n>     - label: Enter room\n>       add: 20",
            ">     - label: Enter room\n>       add: 20\n>     - label: Enter room\n>       add: 10",
            1,
        );
        assert_ne!(swapped, twice, "the edit swaps them");
        tournament_changed(&mut shell, swapped.as_bytes());
        shell.click("id:screen-quick-table-4:none-view-0");
        assert_eq!(race_clock(&mut shell), clock + 20, "the second: +20");
        result_at_footer(&mut shell, "Undo: Enter room");
        // The other, pressed on Trackers (second now), is not this tile's act.
        shell.press("ctrl-t");
        for name in ["Enter room (+10)", "Enter room (+20)"] {
            assert!(
                crate::gui::kit::probe::find_all(name).len() > 1,
                "the panel and tile distinguish {name}"
            );
        }
        crate::gui::pages::trackers::tests::press_in_view(
            &mut shell,
            "id:trackers-action-race_clock--0-1",
        );
        assert_eq!(race_clock(&mut shell), clock + 30, "the other: +10");
        result_at_footer(&mut shell, "Undo: Enter room");
        // After a sync the result still shows once in the shared footer for its action.
        tournament_changed(&mut shell, twice.as_bytes());
        result_at_footer(&mut shell, "Undo: Enter room");
        shell.press("ctrl-t");
        // Identical labels from different trackers must name their destinations.
        let both = text.replace("label: Crowd loves it", "label: Fight minute");
        tournament_changed(&mut shell, both.as_bytes());
        let labels = tracker_tiles().replace(
            r#"{ "tracker": "race_clock", "label": "Enter room", "does": { "add": 10 } }"#,
            r#"{ "tracker": "favor", "label": "Fight minute", "does": { "add": 1 } }"#,
        );
        write_screen(&mut shell, &labels);
        shell.expect_bounds(
            in_table("quick", "Crowd Favor · Fight minute"),
            "a duplicate names its tracker",
        );
        shell.expect_bounds(
            in_table("quick", "Elapsed race time · Fight minute…"),
            "the prompt also names its tracker",
        );
        shell.press("alt-1 3");
        shell.expect_bounds(
            "Elapsed race time · Fight minute words",
            "the field keeps the name",
        );
        shell.press("escape");
        tournament_changed(&mut shell, twice.as_bytes());
        // A digit typed in a section tile's note editor is the note's: no quick action presses.
        write_screen(
            &mut shell,
            &tracker_tiles().replace(
                r#"{ "id": "none", "col": 0, "row": 3, "cols": 3, "rows": 2, "kind": "quick-actions" }"#,
                r#"{ "id": "happened", "col": 0, "row": 3, "cols": 4, "rows": 3, "kind": "section", "heading": "What happened" }"#,
            ),
        );
        shell.press("alt-5 enter");
        let note = section_note(&mut shell, "happened");
        assert!(shell.update(move |_, window, cx| note.focused(window, cx)));
        let (clock, words) = (race_clock(&mut shell), session_words(&mut shell));
        shell.type_text("1");
        assert_eq!(
            race_clock(&mut shell),
            clock,
            "a digit in a section tile presses nothing"
        );
        assert_eq!(
            session_words(&mut shell).len(),
            words.len() + 1,
            "the digit is the note's"
        );
        // A tracker's action in the Lookup tile's Trackers, painted in Play, then `Arrange` and
        // a press on the action before the next frame: the tile's gate stops the press, so the
        // tracker's data stays.
        write_screen(
            &mut shell,
            &tracker_tiles().replace(
                r#"{ "id": "none", "col": 0, "row": 3, "cols": 3, "rows": 2, "kind": "quick-actions" }"#,
                r#"{ "id": "lookup", "col": 0, "row": 4, "cols": 8, "rows": 8, "kind": "lookup" }"#,
            ),
        );
        shell.press("ctrl-t");
        assert!(shell.trackers_open(), "Trackers in the Lookup tile");
        let arrange = shell.expect_bounds("Arrange", "the band's Arrange");
        let action =
            shell.expect_bounds("id:trackers-action-race_clock--0-0", "a tracker's action");
        assert!(
            tile_box(&mut shell, "lookup").contains(&action.center()),
            "the action is in the Lookup tile"
        );
        let clock = race_clock(&mut shell);
        shell.pointer_batch(vec![
            button(true, arrange.center()),
            button(false, arrange.center()),
            button(true, action.center()),
            button(false, action.center()),
        ]);
        assert!(arranging(&mut shell), "Arrange began at the first press");
        assert_eq!(
            race_clock(&mut shell),
            clock,
            "a tracker's action painted in Play does nothing once Arrange began"
        );
        shell.click_through(&["Done", "id:trackers-action-race_clock--0-0"]);
        assert_ne!(race_clock(&mut shell), clock, "and acts in Play");
    }
}

/// The test tile's rows from now, drawn and settled.
fn set_rows(shell: &mut Shell, rows: &[(&str, super::tile::RowParts)]) {
    super::tiles::test_rows::set(rows);
    shell.update(|_, _, cx| cx.notify());
}

const ROWS_SCREEN: &str = r#"{
  "version": 1,
  "grids": [
    { "id": "table", "name": "Table", "tiles": [
      { "id": "narrow", "col": 0, "row": 0, "cols": 3, "rows": 4, "kind": "test-rows" },
      { "id": "wide", "col": 3, "row": 0, "cols": 7, "rows": 4, "kind": "test-rows" },
      { "id": "fight", "col": 10, "row": 0, "cols": 2, "rows": 1, "kind": "run" }
    ] }
  ]
}"#;

/// The rows contract through the renderer (`tile::rows`, with a test kind's rows): a press on a
/// row's link runs only the link; the keyboard on a control that goes away, on an item that goes,
/// and on a row when the rows go goes to the tile, and Down then moves in the tile; it follows its
/// item when the order changes; of two equal items, when one goes the other is new, and Enter
/// acts on nothing; a narrow tile's rows all keep the second act's line, so none draws over the
/// next; a result for a tile that has no room for a footer line shows in the page's footer, and
/// its Undo works there.
#[test]
fn rows_follow_their_items_in_a_tile() {
    use super::tile::RowParts;
    use super::tiles::test_rows::pressed;
    let parts = |act: bool, link: bool, aside: bool| RowParts {
        act,
        link,
        asides: u8::from(aside),
        menu: false,
    };
    let window = SIZES[0];
    let mut shell = at(&sized("screen-rows", window), window);
    playing(&mut shell);
    super::tiles::test_rows::set(&[
        ("a", parts(true, true, false)),
        ("b", parts(false, true, true)),
        ("c", parts(true, false, false)),
    ]);
    write_screen(&mut shell, ROWS_SCREEN);
    let link_b = "id:screen-row-link-table-4:wide-view-b~1of1";
    // A press on a row's link runs the link only.
    shell.click("id:screen-row-link-table-4:wide-view-a~1of1");
    assert_eq!(pressed(), ["link a"], "only the link's act");
    shell.click("id:screen-row-act-table-4:wide-view-a~1of1");
    assert_eq!(pressed(), ["go a"], "the button runs only its own action");
    // A control owns its press from mouse down: down on it, up on the rest of the row, and
    // neither the control nor the row acts.
    let row_a = row_press(&mut shell, "table", "wide", 0);
    let row_a = shell.bounds(&row_a).expect("row a");
    let off = gpui::point(row_a.left() + px(6.0), row_a.center().y);
    for control in [
        "id:screen-row-link-table-4:wide-view-a~1of1",
        "id:screen-row-act-table-4:wide-view-a~1of1",
        "id:screen-row-aside-table-4:wide-view-b~1of1",
    ] {
        let at = shell.expect_bounds(control, control).center();
        shell.mouse(
            crate::gui::harness::MouseInput::Down,
            at,
            gpui::Modifiers::default(),
        );
        shell.mouse(
            crate::gui::harness::MouseInput::Move,
            off,
            gpui::Modifiers::default(),
        );
        shell.mouse(
            crate::gui::harness::MouseInput::Up,
            off,
            gpui::Modifiers::default(),
        );
        assert_eq!(
            pressed(),
            Vec::<String>::new(),
            "a press given up off {control} runs no act"
        );
    }
    // The keyboard on b's link; b's name stops being a link: the tile takes the keyboard, and
    // Down moves in the tile.
    shell.press("alt-2 down down tab");
    assert!(
        row_with_keyboard(&mut shell) == Some(1) && !tile_has_keyboard(&mut shell, "wide"),
        "b's link has the keyboard"
    );
    assert!(shell.has_target(link_b));
    set_rows(
        &mut shell,
        &[
            ("a", parts(true, true, false)),
            ("b", parts(false, false, true)),
            ("c", parts(true, false, false)),
        ],
    );
    shell.expect_no_target(link_b, "b's name is plain words");
    assert!(
        tile_has_keyboard(&mut shell, "wide"),
        "the control went: the tile has the keyboard"
    );
    shell.press("down");
    assert_eq!(
        row_with_keyboard(&mut shell),
        Some(0),
        "Down moves in the tile"
    );
    // The order changes: the keyboard stays on its item, `a`, now the third row.
    set_rows(
        &mut shell,
        &[
            ("c", parts(true, false, false)),
            ("b", parts(false, false, true)),
            ("a", parts(true, true, false)),
        ],
    );
    assert_eq!(row_with_keyboard(&mut shell), Some(2), "with its item");
    shell.press("enter");
    assert_eq!(pressed(), ["act a"], "Enter acts on its item");
    // A frame where nothing changed reads no row to find the one with the keyboard.
    let reads = || super::tile::HELD_READS.get();
    let before = reads();
    shell.update(|_, _, cx| cx.notify());
    assert_eq!(reads(), before, "a quiet frame reads no row");
    // Its item goes: the tile takes the keyboard.
    set_rows(
        &mut shell,
        &[
            ("c", parts(true, false, false)),
            ("b", parts(false, false, true)),
        ],
    );
    assert!(tile_has_keyboard(&mut shell, "wide"), "the item went");
    // The rows go while a row has the keyboard: the tile takes it, and their state goes.
    shell.press("down");
    assert_eq!(row_with_keyboard(&mut shell), Some(0));
    let cleared = || super::tile::CLEARED.get();
    let before = cleared();
    set_rows(&mut shell, &[]);
    assert!(tile_has_keyboard(&mut shell, "wide"), "the rows went");
    assert!(row_ids(&mut shell, "table", "wide").is_empty());
    // A second frame with no rows: the state went once, in the first.
    shell.update(|_, _, cx| cx.notify());
    assert_eq!(
        cleared() - before,
        2,
        "each tile's rows' state goes once across two frames with no rows (narrow and wide)"
    );
    // Two equal items, the keyboard on the second; the first goes: the one left is new.
    let x = parts(true, false, false);
    set_rows(&mut shell, &[("x", x), ("x", x)]);
    assert_eq!(row_ids(&mut shell, "table", "wide"), ["x~1of2", "x~2of2"]);
    shell.press("down down");
    assert_eq!(row_with_keyboard(&mut shell), Some(1));
    set_rows(&mut shell, &[("x", x)]);
    assert!(
        tile_has_keyboard(&mut shell, "wide"),
        "which is left is not known"
    );
    shell.press("enter");
    assert!(pressed().is_empty(), "Enter acts on nothing");
    // A narrow tile whose first row has no second act: every row keeps that act's line.
    set_rows(
        &mut shell,
        &[
            ("a", parts(false, false, false)),
            ("d", parts(false, false, true)),
            ("e", parts(false, false, false)),
        ],
    );
    let drop_d = shell.expect_bounds(
        "id:screen-row-aside-table-6:narrow-view-d~1of1",
        "d's second act",
    );
    let e = row_press(&mut shell, "table", "narrow", 2);
    let e = shell.bounds(&e).expect("row e");
    assert!(
        drop_d.bottom() <= e.top(),
        "d's second act stays above the next row: {drop_d:?} {e:?}"
    );
    shell.capture(&format!("screen-rows__01-narrow__{}", dims(window)));
    // A result of the fight tile, which has no room for a footer line: on the page's footer.
    let renamed = ROWS_SCREEN.replace("\"Table\"", "\"Night\"");
    shell.update_and_notify(move |root| {
        root.app.screen.test_tile_act("Fight", renamed.into_bytes())
    });
    assert_eq!(grid_shown(&mut shell), "Night");
    let fight = tile_box(&mut shell, "fight");
    let undo = one_target(&mut shell, "Undo change to “Fight”");
    assert!(!fight.contains(&undo.center()), "not in the tile");
    shell.capture(&format!("screen-rows__02-page-footer__{}", dims(window)));
    shell.click_at(undo.center());
    assert_eq!(grid_shown(&mut shell), "Table", "its Undo works there");
    // Tile-owned results use the same footer even when the tile has room for them.
    set_rows(&mut shell, &[("r", parts(false, false, true))]);
    write_screen(&mut shell, FOOTER_SCREEN);
    let renamed = FOOTER_SCREEN.replace("\"Table\"", "\"Night\"");
    shell.update_and_notify(move |root| {
        super::tiles::test_rows::did(root, "short", "Wolf");
        super::tiles::test_rows::did(root, "tiny", "Bell");
        super::tiles::test_rows::did(root, "tall", TALL);
        root.app.screen.test_tile_act("Short", renamed.into_bytes());
    });
    let first = result_at_footer(&mut shell, "Undo change to “Short”");
    let second = result_at_footer(&mut shell, "Undo change to “Wolf”");
    let bell = result_at_footer(&mut shell, "Undo change to “Bell”");
    let tall_undo = format!("Undo change to “{TALL}”");
    let long = result_at_footer(&mut shell, &tall_undo);
    assert!(
        first.top() <= second.top() && second.top() <= bell.top() && bell.top() <= long.top(),
        "the screen result comes first, then the tile results in reading order"
    );
    shell.capture(&format!("screen-rows__03-shared-footer__{}", dims(window)));
    let measured = || crate::gui::kit::messages::MEASURED.get();
    let before = measured();
    shell.update(|_, _, cx| cx.notify());
    assert_eq!(measured(), before, "a quiet frame measures no Undo");
    shell.click_at(second.center());
    assert_eq!(pressed(), ["undo Wolf"], "the kind's handler runs its Undo");
    shell.click_at(bell.center());
    assert_eq!(pressed(), ["undo Bell"], "the kind's handler runs its Undo");
}

/// A short tile, a tile with no room for a footer line and a narrow tall tile, all of the test
/// kind.
const FOOTER_SCREEN: &str = r#"{
  "version": 1,
  "grids": [
    { "id": "table", "name": "Table", "tiles": [
      { "id": "short", "col": 0, "row": 0, "cols": 3, "rows": 2, "kind": "test-rows" },
      { "id": "tiny", "col": 4, "row": 0, "cols": 2, "rows": 1, "kind": "test-rows" },
      { "id": "tall", "col": 7, "row": 0, "cols": 3, "rows": 5, "kind": "test-rows" }
    ] }
  ]
}"#;

/// The tall tile's result: words too long for its Undo's whole label.
const TALL: &str = "Bell of the Long Night at the North Gate of the Old Harbour Town";

/// The one target named `name` (two would make a press on the first prove nothing).
/// #1013: a wrong reference in the tile `tile`: its words start at the tile's text edge, as
/// every other state's do, and its warning mark is a status at the title line's end, named by
/// the words, inside the title line, clear of the scroll lane and of the title's `actions`.
fn wrong_reference(shell: &mut Shell, tile: Bounds<Pixels>, words: &str, actions: &[&str]) {
    let mark = one_target(shell, &format!("Warning: {words}"));
    let line = shell
        .unique_text(|text, bounds| text == words && tile.contains(&bounds.center()))
        .map(|(_, bounds)| bounds)
        .unwrap_or_else(|| panic!("the words {words} in the tile"));
    assert_eq!(
        line.left(),
        tile.left(),
        "{words}: the words at the text edge"
    );
    let lane = tile.right() - crate::gui::theme::SCROLL_BAR_WIDTH;
    assert!(
        mark.left() >= tile.left()
            && mark.top() >= tile.top()
            && mark.bottom() <= tile.top() + crate::gui::theme::Density::Read.row()
            && mark.right() <= lane,
        "{words}: the mark {mark:?} is in the title line of {tile:?}, clear of the lane"
    );
    // With no action after it, it ends the title line where every status does.
    assert!(
        !actions.is_empty() || (mark.right() - lane).abs() < px(1.0),
        "{words}: the mark {mark:?} ends at the lane of {tile:?}"
    );
    for action in actions {
        let action = one_target(shell, action);
        assert!(
            mark.right() + XS <= action.left()
                || action.right() + XS <= mark.left()
                || mark.bottom() <= action.top()
                || action.bottom() <= mark.top(),
            "{words}: the mark {mark:?} is clear of the action {action:?}"
        );
    }
}

fn remove_tab(shell: &mut Shell, name: &str) {
    shell.click(&format!("Tab actions for {name}"));
    shell.click("Remove tab");
}

fn footer_words(shell: &mut Shell) -> String {
    let footer = shell.expect_bounds("DM screen results", "the shared footer");
    shell
        .texts()
        .into_iter()
        .filter(|(_, at)| footer.contains(&at.center()))
        .map(|(words, _)| words)
        .collect::<Vec<_>>()
        .join(" ")
}

fn result_at_footer(shell: &mut Shell, name: &str) -> Bounds<Pixels> {
    let footer = shell.expect_bounds("DM screen results", "the shared footer");
    let at = shell.expect_bounds(
        Query::under("screen-results", name),
        "the shared footer result",
    );
    assert!(footer.contains(&at.center()));
    at
}

fn one_target(shell: &mut Shell, name: &str) -> Bounds<Pixels> {
    let found = crate::gui::kit::probe::find_all(name);
    assert_eq!(
        found.len(),
        1,
        "one target named {name}: {found:?} in {}",
        painted(shell)
    );
    found[0]
}

// The same container hosts a list, Lookup, and an entry added through the normal UI.
#[test]
fn tile_tabs_mix_views_and_undo_restores_one_selection() {
    const FILE: &str = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
      { "id": "mixed", "col": 0, "row": 0, "cols": 6, "rows": 8, "tabs": [
        { "id": "party", "kind": "party" }, { "id": "lookup", "kind": "lookup" }
      ] },
      { "id": "other", "col": 6, "row": 0, "cols": 6, "rows": 5, "tabs": [
        { "id": "fights", "kind": "encounters" }, { "id": "due", "kind": "due" }
      ] }
    ] } ] }"#;
    for window in SIZES {
        let mut shell = world_at(&sized("tile-tabs-mixed", window), window);
        playing(&mut shell);
        write_screen(&mut shell, FILE);
        shell.expect_index();
        let mixed = "id:screen-tile-table-mixed-box";
        shell.press("alt-1 tab right");
        shell.expect_unclipped("Tab actions for Lookup");
        shell.press("left");
        shell.expect_unclipped("Tab actions for Party");
        let frame = shell.expect_bounds(mixed, "the mixed tile");
        let strip = shell.bounds("tabs mixed");
        assert!(
            strip
                .is_some_and(|strip| strip.top()
                    < frame.top() + crate::gui::theme::Density::Read.row() / 2.0),
            "a mixed tile starts with the tab strip in place of a separate title"
        );
        assert!(
            !shell
                .texts()
                .iter()
                .any(|(words, _)| words.replace('\u{200a}', "").eq_ignore_ascii_case("Tabs")),
            "a mixed tile has no generic Tabs caption"
        );
        shell.press("ctrl-k");
        shell.expect_bounds(
            "Tab actions for Lookup",
            "Ctrl+K selects the background Lookup tab",
        );
        shell.type_text("gate");
        assert!(
            painted(&mut shell).contains("Gate Mechanics"),
            "Ctrl+K hands typing to the Lookup search"
        );
        shell.click("id:screen-table-mixed-tabs-add");
        shell.capture(&format!("screen-tile-tabs__01-add__{}", dims(window)));
        let pin = |shell: &mut Shell| {
            shell.type_in("Entry", "gate mechanics");
            shell.press("enter");
        };
        pin(&mut shell);
        assert!(
            painted(&mut shell).contains("Every forced trip rolls here."),
            "add Entry opens the Reader for the selected search result"
        );
        assert_eq!(
            shell.bounds(mixed),
            Some(frame),
            "the mixed tile keeps its box when views change"
        );
        shell.click("Undo pin “Gate Mechanics”");
        shell.expect_bounds(
            "Tab actions for Lookup",
            "Undo of Pin returns to the non-first tab shown before it",
        );
        shell.click("id:screen-table-mixed-tabs-add");
        pin(&mut shell);
        shell.click_through(&["tab Party", "Undo pin “Gate Mechanics”"]);
        shell.expect_bounds(
            "Tab actions for Party",
            "Undo of Pin leaves a tab the DM chose later selected",
        );
        shell.click("id:screen-table-mixed-tabs-add");
        pin(&mut shell);
        shell.capture(&format!("screen-tile-tabs__02-entry__{}", dims(window)));

        shell.click("Tab actions for Gate Mechanics");
        if window == SIZES[0] {
            shell.capture("screen-tile-tabs__04-actions__960x1080");
        }
        shell.click("Move left");
        shell.expect_bounds(
            "Tab actions for Gate Mechanics",
            "the moved tab stays selected",
        );
        shell.press("ctrl-tab");
        shell.expect_bounds(
            "Tab actions for Lookup",
            "the moved tab now precedes Lookup",
        );
        shell.click_through(&["Undo move tab “Gate Mechanics”", "tab Gate Mechanics"]);
        remove_tab(&mut shell, "Gate Mechanics");
        shell.click_through(&["tab Due", "Undo remove tab “Gate Mechanics”"]);
        shell.expect_bounds(
            "Tab actions for Gate Mechanics",
            "Undo selects the restored entry in its own tile",
        );
        shell.expect_bounds(
            "Tab actions for Due",
            "Undo leaves the other tile on the tab it chose",
        );
        write_screen(
            &mut shell,
            r#"{"version":2,"grids":[{"id":"table","name":"Table","tiles":[
                {"id":"other","col":0,"row":0,"cols":6,"rows":5,"tabs":[
                    {"id":"party","kind":"party"}
                ]}
            ]}]}"#,
        );
        shell.press("alt-1");
        let path = shell.read_app(|app| app.screen.file().unwrap());
        let before = path.read().unwrap();
        shell.press("ctrl-w");
        assert_eq!(
            path.read().unwrap(),
            before,
            "Ctrl+W cannot remove a saved tab"
        );
        remove_tab(&mut shell, "Party");
        let empty = shell.expect_bounds(
            "id:screen-tile-table-other-box",
            "the tile remains after its last tab closes",
        );
        let words = |name: &str, shell: &mut Shell| {
            shell.texts().iter().any(|(text, bounds)| {
                text.replace('\u{200a}', "").eq_ignore_ascii_case(name)
                    && empty.contains(&bounds.center())
            })
        };
        assert!(
            words("Empty tile", &mut shell),
            "the last close gives the tile a generic title: {}",
            painted(&mut shell)
        );
        assert!(
            words("No tabs.", &mut shell),
            "the last close gives the tile an empty body"
        );
        shell.capture(&format!("screen-tile-tabs__03-empty__{}", dims(window)));
        shell.click("Undo remove tab “Party”");
        shell.expect_bounds(
            "Tab actions for Party",
            "Undo of the last close shows the restored tab",
        );
        remove_tab(&mut shell, "Party");
        let file = shell.read_app(|app| app.screen.file().unwrap());
        let empty = file.read().unwrap();
        shell.click("Remove empty tile");
        assert!(
            place_of(&mut shell, "other").is_none(),
            "Play can remove an empty tile"
        );
        shell.click("Undo remove tile “Empty tile”");
        assert_eq!(file.read().unwrap(), empty);
    }
}

#[test]
fn a_tab_switch_ends_the_old_fight_presentation() {
    let mut shell = playing_screen(
        "tile-tabs-stale-click",
        SIZES[1],
        r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
      { "id": "mixed", "col": 0, "row": 0, "cols": 5, "rows": 5, "tabs": [
        { "id": "fight", "kind": "run" }, { "id": "party", "kind": "party" }
      ] }
    ] } ] }"#,
    );
    shell.press("alt-1");
    let before = shell.update(|root, _, _| {
        let Some(crate::screen::View::Grid(shown)) = super::view(root) else {
            panic!("the grid is shown");
        };
        let (tile, _) = &shown.tiles()[0];
        let fight = super::current_tab(root, tile).expect("the Fight tab is selected");
        super::tabs::presentation(root, &fight).expect("the Fight body was drawn")
    });
    shell.press("ctrl-tab ctrl-tab");
    assert!(
        !shell.read(|root| before.is_current(root)),
        "a switch away and back ends the earlier Fight presentation"
    );
    shell.click("id:screen-table-mixed-open-fight");
    assert_eq!(
        shell.page(),
        Page::Run,
        "the current Fight action opens the Run page"
    );
}

#[test]
fn section_tabs_keep_their_carets_and_the_original_composition() {
    let mut shell = plain_session_screen("tile-tabs-compose", (960.0, 1080.0));
    load_session(&mut shell, SESSION_WORDS);
    write_screen(
        &mut shell,
        r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
      { "id": "note", "col": 0, "row": 0, "cols": 6, "rows": 6, "tabs": [
        { "id": "happened", "kind": "section", "heading": "What happened" }
      ] }
    ] } ] }"#,
    );
    shell.press("ctrl-k");
    assert!(side_panel(&mut shell), "the pickers work beside Lookup");
    shell.expect_unclipped("Arrange");
    let screen_path = shell.read_app(|app| app.screen.file().unwrap());
    let original = screen_path.read().unwrap();
    let add_section = |shell: &mut Shell| {
        shell.click_through(&["Add tab", "Section"]);
    };
    shell.click("Add tab");
    shell.capture("screen-section-picker__00-add-menu__960x1080");
    shell.click("Section");
    shell.capture("screen-section-picker__01-add__960x1080");
    shell.press("escape");
    assert_eq!(
        screen_path.read().unwrap(),
        original,
        "cancelling the picker adds no tab"
    );

    // The saved tab was unique until a sync. Even headings at another level with different
    // case, spaces or emphasis name the same section. Never open the first match for editing.
    shell.press("alt-1 enter");
    assert!(section_editor(&mut shell, "note").is_some());
    let repeated = format!(
        "{SESSION_WORDS}\n### What   *HAPPENED*\n\nAt the tower.\n\n### Open threads\n\nFind Hobb.\n"
    );
    load_session(&mut shell, &repeated);
    let file = session_file(&mut shell);
    let saved = fs::read(&file).unwrap();
    shell.press("alt-1 enter");
    assert!(section_editor(&mut shell, "note").is_none());
    let words = words_in(&mut shell, "note");
    assert!(
        words.contains("occurs more than once") && !words.contains("Wolves"),
        "a repeated heading stops only this tile: {words}"
    );
    add_section(&mut shell);
    shell.click("id:screen-section-heading-choice-2");
    shell.expect_bounds("Headings", "a click cannot add a repeated heading");
    shell.capture("screen-section-picker__03-repeated__960x1080");
    shell.press("escape");
    shell.click("Change section…");
    shell.press("down enter");
    shell.expect_bounds(
        "Headings",
        "Enter cannot switch to the repeated Open threads",
    );
    shell.click("Choose another note…");
    shell.replace_in("id:screen-section-heading", "WHAT    happened");
    shell.click("id:screen-settings-save");
    shell.expect_bounds("Heading", "typing the same name cannot bypass the picker");
    shell.click("id:screen-section-headings");
    shell.click("id:screen-section-headings-menu-Open threads");
    shell.expect_bounds(
        "id:screen-section-headings-menu-Open threads",
        "the menu keeps repeated headings disabled",
    );
    shell.press("escape");
    shell.click("Cancel");
    assert_eq!(screen_path.read().unwrap(), original);
    let played = shell.selected_session().expect("the played session");
    shell.capture("screen-section-picker__04-repeated-tile__960x1080");
    shell.click("Open Session");
    assert_eq!(shell.page(), Page::Sessions);
    assert_eq!(shell.selected_session(), Some(played));
    assert_eq!(session_words(&mut shell), repeated);
    assert_eq!(fs::read(&file).unwrap(), saved);
    shell.click("DM screen");
    load_session(&mut shell, SESSION_WORDS);
    assert!(section_editor(&mut shell, "note").is_some());

    add_section(&mut shell);
    let mut outside: serde_json::Value = serde_json::from_slice(&original).unwrap();
    outside["grids"][0]["tiles"][0]["cols"] = serde_json::json!(5);
    let outside = serde_json::to_vec(&outside).unwrap();
    shell.outside_change(&outside);
    shell.click("Open threads");
    assert_eq!(
        screen_path.read().unwrap(),
        outside,
        "an add picker holds the tile as it was opened"
    );
    shell.click("Discard");

    add_section(&mut shell);
    shell.click("Open threads");
    shell.expect_bounds(
        "Tab actions for Open threads",
        "the picked heading becomes the new tab",
    );
    shell.click("Change section…");
    shell.press("up down");
    let picture = shell.capture_pixels("screen-section-picker__02-change__960x1080");
    shell.expect_focus_ring(&picture, "Headings");
    shell.click("Choose another note…");
    shell.expect_bounds("Heading", "the Play picker opens the full form");
    shell.click_through(&["Cancel", "Tab actions for Open threads"]);
    shell.press("c enter");
    assert!(
        shell.has_target("Headings"),
        "the tab menu opens Change section"
    );
    shell.press("up up enter");
    shell.expect_bounds(
        "Tab actions for Plan for tonight",
        "changing a heading updates the active tab",
    );
    shell.click("Undo change to settings for “Plan for tonight”");
    shell.expect_bounds(
        "Tab actions for Open threads",
        "Undo restores the active tab's previous heading",
    );
    shell.expect_unclipped("tab What happened");
    shell.click("tab What happened");
    shell.expect_unclipped("Tab actions for What happened");
    shell.press("alt-1 enter");
    shell.type_text("Rain");
    shell.update_app(|app| app.sessions.save_pending());
    let path = session_file(&mut shell);
    let before = fs::read_to_string(&path).unwrap();
    let first = section_note(&mut shell, "note");
    shell.update(move |_, window, cx| first.compose("か", window, cx));
    shell.press("ctrl-tab");
    shell.expect_bounds(
        "Tab actions for What happened",
        "a tab switch leaves a composing editor selected",
    );
    let first = section_note(&mut shell, "note");
    shell.update(move |_, window, cx| first.commit("楓", window, cx));
    shell.update_app(|app| app.sessions.save_pending());
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        before.replacen("Rain", "Rain楓", 1),
        "the composed text is saved at the outgoing tab's caret"
    );
    let first = section_note(&mut shell, "note");
    let first_caret = shell.inspect(|cx| first.caret(cx));
    // Open the other note view at its heading, then return to the first.
    shell.click("tab Open threads");
    shell.press("enter");
    let other = section_note(&mut shell, "note");
    shell.update(move |_, window, cx| other.compose("か", window, cx));
    shell.press("ctrl-shift-j");
    assert!(
        shell.has_target("Tab actions for Open threads"),
        "composition keeps Open threads selected"
    );
    let other = section_note(&mut shell, "note");
    shell.update(move |_, window, cx| other.commit("楓", window, cx));
    shell.click("tab What happened");
    let first = section_editor(&mut shell, "note");
    assert_eq!(
        shell.inspect(|cx| first.map(|handle| handle.caret(cx))),
        Some(first_caret),
        "a second Section tab has its own caret"
    );
}

/// A DM signed in to D&D Beyond on the DM screen, with no run open, once every member's sheet is
/// read.
fn resting(name: &str, window: (f32, f32)) -> Shell {
    let mut shell = at(name, window);
    prepare_resting(&mut shell);
    shell
}

fn prepare_resting(shell: &mut Shell) {
    shell.update_app(|app| {
        app.settings.simulate(crate::settings::Account::Connected);
    });
    for _ in 0..400 {
        let read = shell.read_app(|app| {
            let reader = &app.party.reader;
            !reader.loading()
                && !reader.members.is_empty()
                && reader
                    .members
                    .iter()
                    .all(|member| reader.sheets.contains_key(&member.id))
        });
        if read {
            break;
        }
        shell.wait(std::time::Duration::from_millis(50));
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    shell.click("DM screen");
    // Tonight's session, made as the DM makes one: it is the one being played.
    new_session(shell);
    assert_eq!(shell.read(|root| root.app.page), Page::Screen);
}

/// A wide party tile (its rests beside each row) and a narrow one under it (no room for them).
const REST_SCREEN: &str = r#"{ "version": 1, "grids": [ { "id": "table", "name": "Table", "tiles": [
  { "id": "wide", "col": 0, "row": 0, "cols": 12, "rows": 4, "kind": "party" },
  { "id": "narrow", "col": 0, "row": 4, "cols": 3, "rows": 5, "kind": "party" } ] } ] }"#;

/// A built-in tile's one tab as its rows' element ids name it: `4:wide-view`.
fn tab_of(tile: &str) -> String {
    format!("{}:{tile}-view", tile.len())
}

/// The party's members' ids and names, in the party's order.
fn members(shell: &mut Shell) -> Vec<(String, String)> {
    shell.read_app(|app| {
        app.party
            .reader
            .members
            .iter()
            .map(|member| (member.id.clone(), member.name.clone()))
            .collect()
    })
}

/// The Timeline's rest events of the session being played, by kind.
fn rest_events(shell: &mut Shell) -> Vec<crate::timeline::Kind> {
    shell.update(|root, _, _| {
        let played = root.app.sessions.gv_played();
        root.app
            .timeline
            .events()
            .iter()
            .filter(|event| event.own_session().is_some() && event.own_session() == played)
            .map(|event| event.kind)
            .filter(|kind| {
                matches!(
                    kind,
                    crate::timeline::Kind::LongRest | crate::timeline::Kind::ShortRest
                )
            })
            .collect()
    })
}

/// Every sheet's answer to the rest on its way: each takes it, but `failing`, which gets
/// `why`. The next frame reads them.
fn answer_rests(shell: &mut Shell, failing: Option<(&str, &str)>) {
    let (failing, why) = failing.map_or((String::new(), String::new()), |(id, why)| {
        (id.to_owned(), why.to_owned())
    });
    for (id, _) in members(shell) {
        let taken = if id == failing {
            Err(why.clone())
        } else {
            Ok(())
        };
        shell.update_app(move |app| app.simulate_rest_answer(&id, taken));
    }
    shell.wait(std::time::Duration::from_millis(50));
}

/// The party tile's rests. A wide tile has `Short rest` and `Long rest` beside each row; a
/// narrow one has none, and its rows' menus hold them. The foot's `Long rest` asks in that tile's
/// footer only; `Take long rest` puts a long rest on tonight's Timeline and sends it to every
/// sheet, and every rest control is off while D&D Beyond has not answered. The answers come into
/// the result in both tiles: the sheets that took it, and a fault line for the one that did not,
/// which its close icon ends. `Undo add` takes the event off and the result with it. Captures at
/// each size: the ask, the result with its fault line.
#[test]
fn the_party_tile_rests_the_party() {
    for window in SIZES {
        let mut shell = resting(&sized("screen-rests", window), window);
        write_screen(&mut shell, REST_SCREEN);
        let party = members(&mut shell);
        let (last, last_name) = party.last().cloned().expect("a party");
        let wide = row_ids(&mut shell, "table", "wide");
        assert!(
            shell
                .bounds(&format!(
                    "id:screen-row-aside-table-{}-{}",
                    tab_of("wide"),
                    wide[0]
                ))
                .is_some(),
            "a wide tile's row has its rests beside it"
        );
        let narrow = row_ids(&mut shell, "table", "narrow");
        assert!(
            shell
                .bounds(&format!(
                    "id:screen-row-aside-table-{}-{}",
                    tab_of("narrow"),
                    narrow[0]
                ))
                .is_none(),
            "a narrow tile's row has no room for them"
        );
        shell.click("id:screen-table-wide-party-long");
        let names = party
            .iter()
            .map(|(_, name)| name.as_str())
            .collect::<Vec<_>>();
        let ask = format!(
            "Take a long rest for the party? It goes to {} sheets on D&D Beyond, which cannot undo it.",
            party.len()
        );
        let words = painted(&mut shell);
        assert_eq!(
            words.matches("Take a long rest").count(),
            1,
            "the page footer shows the ask once: {words}"
        );
        assert!(words.contains(&ask), "{words}");
        assert!(
            !words.contains("Send to "),
            "do not repeat every name: {words}"
        );
        let rest = shell.expect_unclipped(&format!(
            "id:screen-row-aside-table-{}-{}",
            tab_of("wide"),
            wide[0]
        ));
        let stats = shell.expect_unclipped("wide row 0 stat 0");
        assert!(rest.left() > stats.right() && rest.left() - stats.right() < px(320.));
        if window == SIZES[0] {
            assert!(
                words_in(&mut shell, "narrow").contains("Brannoch"),
                "the tall narrow tile wraps the name before shortening it to B."
            );
        }
        assert!(
            rest_events(&mut shell).is_empty(),
            "nothing is done before the ask's answer"
        );
        shell.capture(&sized("screen-rests__01-ask", window));
        shell.click("Take long rest");
        assert_eq!(
            rest_events(&mut shell),
            vec![crate::timeline::Kind::LongRest]
        );
        let sending = format!("Sending it to {} sheets on D&D Beyond.", party.len());
        let words = painted(&mut shell);
        assert!(
            words.contains("Everyone starts the next fight at full HP in Splat.")
                && words.contains(&sending),
            "{words}"
        );
        assert_eq!(
            shell.update(|root, _, _| root.app.rest_blocker(&crate::rests::Who::Party)),
            Some("Wait for D&D Beyond to answer the last rest.".to_owned()),
            "no other rest goes while one waits"
        );
        let why = "This sign-in cannot edit this character on D&D Beyond.";
        answer_rests(&mut shell, Some((&last, why)));
        assert_eq!(
            painted(&mut shell).matches("did not take").count(),
            1,
            "two party tiles show the fault line once"
        );
        let took = format!("{} of {} sheets", names.len() - 1, names.len());
        let words = painted(&mut shell);
        assert!(
            words.contains(&format!("D&D Beyond took the long rest for {took}."))
                && words.contains("Everyone starts the next fight at full HP in Splat.")
                && words.contains("Undo takes it off the Timeline only.")
                && words.contains(&format!(
                    "{last_name}’s sheet did not take the long rest: {why}"
                )),
            "{words}"
        );
        let member = shell.target_starting(in_table("wide", "Brannoch Vale · HP "));
        assert!(
            member.starts_with("Brannoch Vale · HP 62/62 · after the long rest"),
            "{member}"
        );
        shell.capture(&sized("screen-rests__02-result", window));
        shell.click("Dismiss this message");
        assert!(
            !painted(&mut shell).contains("did not take"),
            "the close icon ends the fault line"
        );
        assert!(
            painted(&mut shell).contains("D&D Beyond took the long rest"),
            "and keeps the result"
        );
        shell.click("Undo add Long rest");
        assert!(
            rest_events(&mut shell).is_empty(),
            "Undo takes the event off"
        );
        let words = painted(&mut shell);
        assert!(
            !words.contains("Added “Long rest” to")
                && words.contains("D&D Beyond took the long rest"),
            "the event's words go, and what the sheets answered stays: {words}"
        );
        assert_eq!(
            shell.update(|root, _, _| root.app.rest_blocker(&crate::rests::Who::Party)),
            None
        );
    }
}

/// One player's rests. Tab reaches a row's rest icons after the row. Shift+F10 on a row opens
/// its menu with the keyboard on `Short rest for <name>`; Escape closes it and gives the
/// keyboard back to the row. A right-click opens it too, and the narrow tile, with no icons,
/// keeps the rests there. A rest for one player asks in its tile, Cancel ends the ask and
/// nothing goes; taken, it goes to that sheet only, adds nothing to the Timeline and has no
/// Undo. Captures: the menu opened from the keyboard, at the narrowest size.
#[test]
fn a_party_tile_row_rests_one_player() {
    let views = crate::gui::harness::layout(
        "screen-party-rest-layout",
        Seed::Campaign,
        |shell| {
            prepare_resting(shell);
            write_screen(
                shell,
                r#"{ "version": 1, "grids": [ { "id": "table", "name": "Table", "tiles": [
              { "id": "wide", "col": 0, "row": 0, "cols": 9, "rows": 5, "kind": "party" },
              { "id": "narrow", "col": 9, "row": 0, "cols": 3, "rows": 5, "kind": "party" }
            ] } ] }"#,
            );
            shell.press("alt-1 down tab");
        },
        |shell| {
            shell.expect_no_target("Party conditions", "the rest button has its own hint");
            let first = row_press(shell, "table", "narrow", 0);
            let row = shell.expect_unclipped(&first);
            let wide = row_press(shell, "table", "wide", 0);
            let rest =
                shell.expect_unclipped(&wide.replace("screen-row-press-", "screen-row-aside-"));
            let ac = shell.expect_unclipped("wide row 0 stat 0");
            assert!(rest.left() > ac.right() && rest.left() - ac.right() < px(320.));
            let view = (row.size, words_in(shell, "narrow").contains("Brannoch"));
            shell.update_app(|app| {
                app.settings
                    .simulate(crate::settings::Account::NotConnected)
            });
            shell.settle();
            let words = words_in(shell, "narrow");
            if shell.size() == size(px(960.), px(640.)) {
                assert!(
                    words.contains("3h"),
                    "the narrow offline tile keeps its sheet age: {words}"
                );
            }
            assert!(
                ["Rest party in Splat only", "Rest in Splat", "Local rest"]
                    .iter()
                    .any(|label| words.contains(label)),
                "a narrow party footer names local rests: {words}"
            );
            shell.expect_unclipped("id:screen-table-narrow-party-short");
            let size = shell.size();
            let suffix = dims((f32::from(size.width), f32::from(size.height)));
            shell.capture(&format!("screen-party-rest-layout__offline__{suffix}"));
            if size.height == px(640.) {
                shell.update_and_notify(|root| {
                    let party = &mut root.app.party;
                    for member in party.reader.members.clone() {
                        let mut sheet = party.sheet(&member.id).unwrap().clone();
                        sheet.source.fetched_at = crate::hermetic::now();
                        party.take_read(sheet);
                    }
                });
                for id in ["wide", "narrow"] {
                    assert!(
                        words_in(shell, id).contains("now"),
                        "fresh sheet age in {id}"
                    );
                }
            }
            view
        },
    );
    assert!(views.narrow.1 && views.narrow.0.height > views.desktop.0.height);
    assert!(
        views.minimum.0.width < views.compact.0.width
            && views.compact.0.width < views.desktop.0.width
    );
    assert_eq!(views.desktop.0.height, views.tall.0.height);
    assert_eq!(
        views.tall.0.height, views.full_4k.0.height,
        "all names fit on one line"
    );
    let window = SIZES[0];
    let mut shell = resting(&sized("screen-rest-one", window), window);
    write_screen(&mut shell, REST_SCREEN);
    let party = members(&mut shell);
    let (first, name) = party[0].clone();
    let wide = row_ids(&mut shell, "table", "wide");
    // Tab from the row reaches its two rests.
    shell.press("alt-1 down");
    assert_eq!(
        row_with_keyboard(&mut shell),
        Some(0),
        "Down reaches the first row"
    );
    shell.press("tab");
    let focused_name = |shell: &mut Shell| {
        shell.read_root_window(|root, window, _| {
            root.pages.screen.loaded.as_ref().and_then(|loaded| {
                loaded.tabs.iter().find_map(|(key, state)| {
                    (key.tile().0 == "wide")
                        .then(|| state.row_focus.handles_focused_aside(window))
                        .flatten()
                })
            })
        })
    };
    assert_eq!(
        focused_name(&mut shell),
        Some((0, 0)),
        "Tab: the row's short rest"
    );
    shell.press("tab");
    assert_eq!(focused_name(&mut shell), Some((0, 1)), "Tab: its long rest");
    // Shift+F10 on the row: the menu, with the keyboard on its first choice.
    shell.press("shift-tab shift-tab");
    assert_eq!(row_with_keyboard(&mut shell), Some(0));
    shell.press("shift-f10");
    // Whether a menu is open, and whether it holds the keyboard.
    let menu_focus = |shell: &mut Shell| {
        shell.read_window(|window, cx| {
            (
                crate::gui::kit::menu::any_open(window, cx),
                crate::gui::kit::menu::keyboard_inside(window, cx),
            )
        })
    };
    assert_eq!(
        menu_focus(&mut shell),
        (true, true),
        "Shift+F10 opens the row's menu, which takes the keyboard"
    );
    shell.capture(&sized("screen-rest-one__01-menu", window));
    let menu = gpui::ElementId::Name(
        format!("screen-row-menu-table-{}-{}", tab_of("wide"), wide[0]).into(),
    );
    for choice in [
        format!("Short rest for {name}…"),
        format!("Long rest for {name}…"),
        "Rest party (short)…".to_owned(),
        "Rest party (long)…".to_owned(),
    ] {
        let item =
            gpui::ElementId::NamedChild(std::sync::Arc::new(menu.clone()), choice.clone().into());
        assert!(
            shell
                .bounds(&crate::gui::kit::button::element_name(&item))
                .is_some(),
            "the menu offers {choice}"
        );
    }
    shell.press("escape");
    assert_eq!(menu_focus(&mut shell), (false, false), "Escape closes it");
    assert_eq!(
        row_with_keyboard(&mut shell),
        Some(0),
        "and the row has the keyboard again"
    );
    // Enter on the first choice from the keyboard asks.
    shell.press("shift-f10 enter");
    let ask = format!(
        "Take a short rest for {name}? It goes to {name}’s sheet on D&D Beyond, which cannot undo it. This spends no Hit Dice."
    );
    assert!(
        painted(&mut shell).contains(&ask),
        "{}",
        painted(&mut shell)
    );
    shell.click("Cancel");
    assert!(
        !painted(&mut shell).contains("Take a short rest"),
        "Cancel ends the ask"
    );
    assert!(
        !shell.read(|root| root.app.rests.waiting()),
        "and nothing goes"
    );
    // Tonight's fights gave this player a value (a fight's run); a long rest on their sheet
    // replaces it.
    let fight = uuid::Uuid::from_u128(0xf16);
    let member = shell.update({
        let first = first.clone();
        move |root, _, _| {
            let member = root.app.party.reader.sheets[&first].definition.splat_id;
            let mut tonight = splat_party::party::Tonight::new(0, false);
            tonight.after_fight(
                fight,
                "Bridge Ambush",
                std::collections::BTreeMap::from([(member, (5, 0))]),
            );
            root.app.party.set_tonight(Some(tonight));
            member
        }
    });
    // The narrow tile: a right-click on its row, then the long rest.
    let row = row_press(&mut shell, "table", "narrow", 0);
    shell.right_click(&row);
    shell.click(&format!("Long rest for {name}…"));
    assert!(painted(&mut shell).contains(&format!("Take a long rest for {name}?")));
    shell.click("Take long rest");
    assert!(
        rest_events(&mut shell).is_empty(),
        "one player's rest adds no event"
    );
    assert!(painted(&mut shell).contains(&format!("Sending it to {name}’s sheet on D&D Beyond.")));
    shell.update({
        let first = first.clone();
        move |root, _, _| root.app.simulate_rest_answer(&first, Ok(()))
    });
    shell.wait(std::time::Duration::from_millis(50));
    let words = painted(&mut shell);
    assert!(
        words.contains(&format!("D&D Beyond took the long rest for {name}.")),
        "{words}"
    );
    assert!(
        !words.contains("Undo"),
        "one player's rest has no Undo: {words}"
    );
    assert_eq!(
        shell.read(move |root| root.app.party.rested_after(member)),
        Some(fight),
        "the sheet now gives the player's HP in place of tonight's fight"
    );
    let choose_dice = |shell: &mut Shell| {
        let row = row_press(shell, "table", "narrow", 0);
        shell.right_click(&row);
        shell.click(&format!("Short rest for {name}…"));
        shell.expect_unclipped("Choose Hit Dice…");
        shell.click("Choose Hit Dice…");
        assert_eq!(shell.page(), Page::Party);
    };
    choose_dice(&mut shell);
    shell.wait_until("the selected player's sheet", |root| {
        root.app.party.combat().is_some()
    });
    assert_eq!(
        shell.read_app(|app| app.party.selected_sheet().map(str::to_owned)),
        Some(first)
    );
    let owner = shell.read_app(|app| app.party.selected_owner().unwrap());
    let finish = shell.update_app(|app| {
        crate::gui::pages::party::tests::receive_sheet(app);
        app.party.editor_mut(owner).unwrap().hold_read()
    });
    shell.settle();
    assert!(shell.shows_text("Reading…"));
    assert!(
        !shell.has_target("Take short rest"),
        "the cached sheet waits for the next read"
    );
    shell.update_app(|app| finish(app.party.editor_mut(owner).unwrap()));
    shell.settle();
    assert!(
        shell.read_app(|app| app.party.combat().is_some_and(|sync| sync.preparing_rest())),
        "the player's rest opens with Hit Dice"
    );
    shell.expect_unclipped("Take short rest");
    shell.click("Increase Fighter (d10)");
    assert!(!shell.shows_text("This spends no Hit Dice."));
    shell.click("Cancel");
    assert!(!shell.read_app(|app| app.rests.waiting()));
    // A draft recovered on this sheet must survive a request for another rest.
    shell.click("DM screen");
    shell.update_app(|app| {
        let sync = app.party.editor_mut(owner).unwrap();
        sync.open_rest(true);
        sync.set_rest_exhaustion(false);
    });
    choose_dice(&mut shell);
    assert!(
        shell.shows_text("Finish or cancel this form before choosing Hit Dice for a short rest."),
        "the retained long rest explains why Hit Dice did not open"
    );
    shell.expect_unclipped("Take long rest");
    assert!(
        shell.read_app(|app| matches!(
            app.party.combat().unwrap().rest(),
            splat_party::combat_sync::view::Rest::Long {
                reduce_exhaustion: false,
                ..
            }
        )),
        "the existing long rest keeps the DM's choice"
    );
    shell.click("Cancel");
    shell.settle();
    assert!(
        !shell.read_app(|app| app.party.combat().unwrap().recovery_open()),
        "closing the draft does not start another rest"
    );
}

/// A party rest's Undo is the Timeline's own Undo of its add. After A (a party long rest,
/// answered) and an unrelated B (a Day added to tonight's plan), Undo of A takes A's event and
/// A's line, and B's Day stays. A rest whose event the DM then edits (its notes) loses its Undo,
/// and the event keeps the DM's words; the sheets' answers stay said.
#[test]
fn a_rest_undo_is_the_timelines_undo_of_its_add() {
    let window = SIZES[1];
    let mut shell = resting(&sized("screen-rest-later", window), window);
    write_screen(&mut shell, REST_SCREEN);
    let kinds = |shell: &mut Shell| {
        shell.update_app(|app| {
            app.timeline
                .events()
                .iter()
                .map(|event| event.kind)
                .collect::<Vec<_>>()
        })
    };
    let take = |shell: &mut Shell| {
        shell.click_through(&["id:screen-table-wide-party-long", "Take long rest"]);
    };
    // Undo while the sheets have not answered: it takes the event only, and the result still
    // says what each sheet answers, a refusal too.
    take(&mut shell);
    shell.click("Undo add Long rest");
    assert!(
        !kinds(&mut shell).contains(&crate::timeline::Kind::LongRest),
        "Undo takes the event"
    );
    let (last, last_name) = members(&mut shell).last().cloned().expect("a party");
    let why = "This sign-in cannot edit this character on D&D Beyond.";
    answer_rests(&mut shell, Some((&last, why)));
    let words = painted(&mut shell);
    assert!(
        words.contains(&format!(
            "{last_name}’s sheet did not take the long rest: {why}"
        )) && words.contains("D&D Beyond took the long rest for")
            && !words.contains("Added “Long rest” to"),
        "the sheets' answers stay after the Undo: {words}"
    );
    take(&mut shell);
    answer_rests(&mut shell, None);
    let words = painted(&mut shell);
    assert!(
        words.contains("D&D Beyond took the long rest for the party.")
            && shell.bounds("Undo add Long rest").is_some(),
        "{words}"
    );
    shell.update(|root, _, _| {
        crate::gui::pages::sessions::plan_act(
            root,
            crate::sessions::page::gpui_facade::PlanAct::Add(crate::timeline::Kind::Day),
        );
    });
    shell.click("Undo add Long rest");
    let now = kinds(&mut shell);
    assert!(
        !now.contains(&crate::timeline::Kind::LongRest),
        "Undo of A takes A's event"
    );
    assert!(now.contains(&crate::timeline::Kind::Day), "B's day stays");
    assert!(
        !painted(&mut shell).contains("Added “Long rest” to"),
        "A's words about the event go with A's event"
    );
    // A second rest, then the DM writes in its event: its Undo goes, and the event stays.
    take(&mut shell);
    answer_rests(&mut shell, None);
    let rest = shell.update_app(|app| {
        app.timeline
            .events()
            .iter()
            .rfind(|event| event.kind == crate::timeline::Kind::LongRest)
            .map(|event| event.id.clone())
            .expect("the rest's event")
    });
    let edited = rest.clone();
    shell.update_app(move |app| {
        app.timeline
            .edit_event(&edited, |event| event.notes = "We camp by the well.".into());
    });
    let words = painted(&mut shell);
    shell.expect_no_target(
        "Undo add Long rest",
        &format!("an edit of the rest's event ends its Undo: {words}"),
    );
    assert!(
        words.contains("D&D Beyond took the long rest for the party."),
        "the sheets' answers stay said: {words}"
    );
    let notes = shell.update_app(move |app| {
        app.timeline
            .events()
            .iter()
            .find(|event| event.id == rest)
            .map(|event| event.notes.clone())
    });
    assert_eq!(
        notes.as_deref(),
        Some("We camp by the well."),
        "the DM's words stay"
    );
}

/// A disconnected party can record a rest on the Timeline. Sending it to a sheet still
/// needs a connection. A run blocks both.
#[test]
fn party_tile_rests_say_why_they_are_off() {
    for window in SIZES {
        let mut shell = resting(&sized("screen-rest-off", window), window);
        write_screen(&mut shell, REST_SCREEN);
        shell.update_app(|app| {
            app.settings
                .simulate(crate::settings::Account::NotConnected);
        });
        let connect =
            Some("Connect to D&D Beyond in Settings to send rests to the sheets.".to_owned());
        let first = members(&mut shell)[0].0.clone();
        assert_eq!(
            shell.update(|root, _, _| root.app.rest_blocker(&crate::rests::Who::Party)),
            connect
        );
        assert_eq!(
            shell.update(move |root, _, _| root.app.rest_blocker(&crate::rests::Who::One(first))),
            connect
        );
        shell.expect_no_target(
            "Short rest for Brannoch Vale",
            "offline players keep rests in the menu",
        );
        shell.expect_no_target(
            "Long rest for Brannoch Vale",
            "offline players keep rests in the menu",
        );
        assert!(painted(&mut shell).contains("Rest party in Splat only"));
        shell.click("id:screen-table-wide-party-long");
        assert!(
            !painted(&mut shell).contains("Take a long rest"),
            "a rest on the Timeline needs no confirmation"
        );
        assert!(
            !shell.read_app(|app| app.rest_on_sheets(&crate::rests::Who::Party)),
            "without a connection the party rest stays in Splat"
        );
        assert_eq!(
            rest_events(&mut shell),
            vec![crate::timeline::Kind::LongRest]
        );
        let words = painted(&mut shell);
        assert!(
            words.contains("Everyone starts the next fight at full HP in Splat."),
            "{words}"
        );
        assert!(!shell.read_app(|app| app.rests.waiting()));
        shell.capture(&sized("screen-rest-off__01-not-connected", window));
        shell.click("Undo add Long rest");
        assert!(rest_events(&mut shell).is_empty());
        shell.click("id:screen-table-narrow-party-short");
        assert_eq!(
            rest_events(&mut shell),
            vec![crate::timeline::Kind::ShortRest]
        );
        assert!(painted(&mut shell).contains("No Hit Dice spent."));
        shell.click("Undo add Short rest");
        assert!(rest_events(&mut shell).is_empty());
        shell.update_app(|app| {
            app.settings.simulate(crate::settings::Account::Connected);
        });
        // A sheet becomes unavailable between the question and the answer.
        // Send nothing until the DM approves the new list.
        shell.click("id:screen-table-wide-party-long");
        let count = members(&mut shell).len();
        assert!(painted(&mut shell).contains(&format!("It goes to {count} sheets on D&D Beyond")));
        let (unread, name) = members(&mut shell)[1].clone();
        let gone = unread.clone();
        shell.update_app(move |app| {
            app.party.reader.sheets.remove(&gone);
        });
        for word in ["Short rest", "Long rest"] {
            shell.expect_unclipped(&format!("{word} for {name}"));
        }
        let one = unread.clone();
        assert_eq!(
            shell.update(move |root, _, _| root.app.rest_blocker(&crate::rests::Who::One(one))),
            Some(format!("{name}’s sheet: Splat has not read it yet."))
        );
        assert_eq!(
            shell.update(|root, _, _| root.app.rest_blocker(&crate::rests::Who::Party)),
            None,
            "one unread sheet does not stop the party's rest"
        );
        assert_eq!(
            shell.update(|root, _, _| root.app.plan_rest_blocker()),
            None
        );
        shell.click("Take long rest");
        assert!(rest_events(&mut shell).is_empty());
        assert!(!shell.read_app(|app| app.rests.waiting()));
        assert!(
            painted(&mut shell).contains(&format!("It goes to {} sheets on D&D Beyond", count - 1)),
            "the ask counts only the sheets that can take the rest"
        );
        assert!(painted(&mut shell).contains(&format!("Skip {name} on D&D Beyond.")));
        shell.click("Take long rest");
        assert!(
            painted(&mut shell).contains(&format!(
                "{name}’s sheet did not take the long rest: Splat has not read it yet."
            )),
            "{}",
            painted(&mut shell)
        );
        answer_rests(&mut shell, None);
        playing(&mut shell);
        assert_eq!(
            shell.update(|root, _, _| root.app.rest_blocker(&crate::rests::Who::Party)),
            Some("Close the open fight before a rest.".to_owned())
        );
        shell.update_app(|app| {
            app.settings
                .simulate(crate::settings::Account::NotConnected);
        });
        let before = rest_events(&mut shell);
        shell.click("id:screen-table-wide-party-long");
        assert_eq!(
            rest_events(&mut shell),
            before,
            "the run blocks offline rests too"
        );
    }
}

/// The session plan's `Rest party`, on the session being played, is the party's rest: it
/// asks under the Add strip, then goes on the Timeline and to D&D Beyond. The plan shows the
/// event once, with the sheets' answers and the limit of Undo on the same line.
#[test]
fn the_plan_rest_for_the_played_session_is_the_partys() {
    for window in SIZES {
        let mut shell = resting(&sized("screen-rest-plan", window), window);
        shell.click_through(&["Session", "Plan"]);
        let original = session_words(&mut shell);
        let played = shell.selected_session().expect("the open session");
        shell.click_through(&["Rest", "Plan long rest"]);
        assert!(shell.shows_text("Reminder added."));
        assert!(session_words(&mut shell).contains("- [ ] Long rest"));
        let reminder = "Undo add reminder “Long rest”";
        shell.click(reminder);
        assert_eq!(session_words(&mut shell), original);
        shell.click_through(&["Rest", "Plan long rest"]);
        assert!(rest_events(&mut shell).is_empty());
        assert!(!shell.read_app(|app| app.rests.waiting()));
        shell.expect_no_target("Take long rest", "a plan is only a reminder");
        shell.click_through(&["Rest", "Add long rest to Timeline"]);
        let rest = shell.read_app(|app| app.timeline.events().last().unwrap().clone());
        assert_eq!(rest.kind, crate::timeline::Kind::LongRest);
        assert!(!rest.restores && rest.played_order == 0);
        assert!(!shell.read_app(|app| app.rests.waiting()));
        shell.expect_no_target("Take long rest", "recording never asks about sheets");
        shell.click("Undo add Long rest");
        assert!(rest_events(&mut shell).is_empty());
        assert!(session_words(&mut shell).contains("- [ ] Long rest"));
        shell.click_through(&["Rest", "Rest party (long)…"]);
        let words = painted(&mut shell);
        let count = members(&mut shell).len();
        assert!(
            words.contains(&format!(
                "Take a long rest for the party? It goes to {count} sheets on D&D Beyond, which cannot undo it."
            )),
            "{words}"
        );
        assert!(
            rest_events(&mut shell).is_empty(),
            "nothing is added before the answer"
        );
        shell.capture(&sized("screen-rest-plan__01-ask", window));
        shell.click("Take long rest");
        assert_eq!(
            rest_events(&mut shell),
            vec![crate::timeline::Kind::LongRest]
        );
        assert!(shell.read_app(|app| app.timeline.events().last().unwrap().restores));
        answer_rests(&mut shell, None);
        let words = painted(&mut shell);
        assert!(
            words.contains("D&D Beyond took the long rest for the party."),
            "{words}"
        );
        assert_eq!(
            words.matches("Added “Long rest” to").count(),
            1,
            "the plan shows the event once: {words}"
        );
        assert!(
            words.contains("Undo takes it off the Timeline only."),
            "{words}"
        );
        shell.capture(&sized("screen-rest-plan__02-result", window));
        assert!(session_words(&mut shell).contains("- [x] Long rest"));
        shell.expect_no_target(reminder, "the checkbox edit ends the old reminder result");
        shell.expect_unclipped("Undo add Long rest");
        shell.click("Undo add Long rest");
        assert_eq!(shell.selected_session(), Some(played));
        assert_eq!(
            shell.update_app(|app| app.sessions.gv_played()),
            Some(played)
        );
        assert!(
            rest_events(&mut shell).is_empty(),
            "Undo takes it off the Timeline"
        );
        assert!(session_words(&mut shell).contains("- [x] Long rest"));
        shell.expect_no_target("Undo add Long rest", "the Timeline event is gone");
        shell.click("Done: Long rest");
        assert!(session_words(&mut shell).contains("- [ ] Long rest"));
        assert!(painted(&mut shell).contains("D&D Beyond took the long rest for the party."));
    }
}

#[test]
fn rest_menu_keeps_the_three_choices_together() {
    let views = crate::gui::harness::layout(
        "session-rest-menu",
        Seed::Campaign,
        |shell| {
            prepare_resting(shell);
            shell.update_and_notify(|root| {
                let session = root.app.sessions.gv_played();
                for _ in 0..48 {
                    root.app.timeline.add(crate::timeline::Kind::Day, session);
                }
            });
            // With an outline open, both panes can use the extra width.
            // A lone note reaches its reading width by 1200 px.
            shell.click("Session");
            shell.choose_menu("Left panel view", "Outline");
            shell.click_through(&["Plan", "Rest"]);
        },
        |shell| {
            for choice in [
                "Plan short rest",
                "Plan long rest",
                "Add short rest to Timeline",
                "Add long rest to Timeline",
                "Rest party (short)…",
                "Rest party (long)…",
            ] {
                shell.expect_unclipped(choice);
            }
            let rows = shell.whole_rows("plan-event-t-");
            let note = shell.expect_unclipped("Note text");
            let split = shell.expect_unclipped("Resize sessions column");
            assert!(split.right() <= note.left());
            assert!(rows > 0);
            (note.size.width, rows)
        },
    );
    assert!(views.minimum.1 < views.narrow.1);
    assert!(views.compact.1 < views.desktop.1 && views.desktop.1 < views.tall.1);
    assert!(
        views.compact.0 < views.desktop.0 && views.tall.0 <= views.full_4k.0,
        "{views:?}"
    );
}

#[test]
fn resting_after_recording_keeps_the_session_in_play() {
    let name = "screen-rest-live";
    let mut shell = resting(name, (1200., 800.));
    write_screen(&mut shell, REST_SCREEN);
    let live = shell.update_app(|app| app.sessions.gv_played()).unwrap();
    shell.click("Session");
    shell.update_app(|app| app.processing.simulate_input("table.mic"));
    shell.click_through(&["Record", "Start recording"]);
    crate::gui::pages::sessions::tests::new_session(&mut shell, "Next week");
    let prepared = shell.selected_session().unwrap();
    assert_ne!(live, prepared);
    shell.click_through(&["Plan", "Rest", "Plan short rest"]);
    assert!(session_words(&mut shell).contains("- [ ] Short rest"));
    assert!(shell.update_app(|app| app.plan_rest_blocker()).is_some());
    shell.click("id:session-stop-recording");
    assert_eq!(shell.update_app(|app| app.sessions.gv_played()), Some(live));
    shell.click_through(&["DM screen", "id:screen-table-wide-party-short"]);
    assert!(painted(&mut shell).contains("This spends no Hit Dice."));
    shell.click("Take short rest");
    answer_rests(&mut shell, None);
    let mut shell = shell.reopen(name);
    shell.click("DM screen");
    assert!(shell.update_app(|app| app.sessions.gv_played()).is_none());
    assert!(
        shell
            .update_app(|app| app.tile_rest_blocker(&crate::rests::Who::Party))
            .is_some()
    );
    shell.click("Resume session");
    assert_eq!(shell.update_app(|app| app.sessions.gv_played()), Some(live));
    assert_eq!(rest_events(&mut shell), [crate::timeline::Kind::ShortRest]);
    assert!(!shell.read_app(|app| app.rests.waiting()));
    assert!(shell.read_app(|app| {
        app.timeline
            .events()
            .iter()
            .all(|event| event.own_session() != Some(prepared))
    }));
}

#[test]
fn placement_map_layout() {
    let views = crate::gui::harness::layout(
        "screen-pin-places",
        Seed::World,
        |shell| {
            playing(shell);
            write_screen(
                shell,
                &TWO_GRIDS.replace(r#""col": 5, "row": 0"#, r#""col": 5, "row": 44"#),
            );
            shell.update(|root, window, cx| {
                super::placement::open(
                    root,
                    crate::screen::Kind::Section(crate::screen::Section::this_session("Market")),
                    window,
                    cx,
                )
            });
        },
        |shell| {
            shell.expect_unclipped("Pin here");
            shell.expect_unclipped("Add tab to Party");
            shell.expect_unclipped("New tile at column 1, row 47");
            shell.update(|root, _, _| {
                root.pages
                    .screen
                    .placement
                    .as_ref()
                    .expect("the map")
                    .scroll
                    .bounds()
                    .size
            })
        },
    );
    assert!(views.minimum.height <= views.compact.height);
    assert!(views.compact.height <= views.desktop.height);
    assert_eq!(
        views.desktop.height, views.tall.height,
        "the long empty gap folds away"
    );
    assert_eq!(views.tall, views.full_4k);
    assert_eq!(views.minimum.width, views.narrow.width);
}

#[test]
fn placement_map_checks_the_preview_and_undo_keeps_other_tabs() {
    const FILE: &str = r#"{"version":2,"grids":[{"id":"table","name":"Table","tiles":[
        {"id":"left","col":0,"row":0,"cols":6,"rows":6,"tabs":[{"id":"party","kind":"party"}]},
        {"id":"right","col":6,"row":0,"cols":6,"rows":6,"tabs":[{"id":"due","kind":"due"},{"id":"run","kind":"run"}]},
        {"id":"lower","col":0,"row":6,"cols":6,"rows":3,"tabs":[{"id":"fight","kind":"run"},{"id":"other","kind":"party"}]}
    ]},{"id":"other","name":"Table","tiles":[]}]}"#;
    for window in SIZES {
        let mut shell = playing_screen(&sized("map", window), window, FILE);
        let open = |shell: &mut Shell| {
            shell.update(|root, window, cx| {
                super::placement::open(
                    root,
                    crate::screen::Kind::Section(crate::screen::Section::this_session("Market")),
                    window,
                    cx,
                )
            });
            shell.settle();
        };
        let path = shell.read_app(|app| app.screen.file().unwrap());
        open(&mut shell);
        shell.click("id:pin-grid");
        shell.press("down enter");
        let picker = shell.expect_bounds("id:pin-grid", "destination selector");
        assert_eq!(
            shell.expect_unclipped("2 · Table"),
            picker,
            "the picker identifies the second Table before confirmation"
        );
        assert!(
            shell.has_text(|text| text.starts_with("New tile,")),
            "the second grid can share the first grid’s name"
        );
        shell.press("escape");
        open(&mut shell);
        shell.expect_no_target("Split left of Party", "Play preserves existing tiles");
        assert!(
            shell.has_text(|text| text.starts_with("New tile,")),
            "the first choice leaves occupied tiles alone"
        );
        shell.press("home");
        shell.expect_unclipped("Add tab to Party");
        shell.press("pagedown");
        assert!(shell.has_text(|text| text.starts_with("New tab in Due")));
        shell.press("pagedown pagedown");
        assert!(shell.has_text(|text| text.starts_with("New tile,")));
        shell.expect_unclipped("New tile at column 7, row 7");
        shell.capture(&format!("screen-map__04-play__{}", dims(window)));
        shell.press("enter");
        assert_eq!(place_of(&mut shell, "left").unwrap().span().cols, 6);
        assert_eq!(place_of(&mut shell, "right").unwrap().span().cols, 6);
        let pinned = path.read().unwrap();
        open(&mut shell);
        shell.press("enter");
        assert_eq!(
            path.read().unwrap(),
            pinned,
            "Enter reuses the same note and heading"
        );
        shell.update(|root, window, cx| {
            super::placement::open(
                root,
                crate::screen::Kind::Section(crate::screen::Section {
                    target: crate::screen::Target::Note("Other.md".into()),
                    heading: "Market".into(),
                }),
                window,
                cx,
            );
        });
        shell.settle();
        assert!(
            shell.has_text(|text| text.starts_with("New tile,")),
            "a different note may also have a Market"
        );
        shell.press("escape");
        shell.click("Undo add “Market”");
        assert_eq!(path.read_to_string().unwrap(), FILE);
        shell.click("Arrange");
        open(&mut shell);
        shell.press("home pagedown");
        assert!(
            shell.has_text(|text| text.starts_with("Left of Party")),
            "Page Down steps through every destination in order"
        );
        shell.press("pageup");
        assert!(shell.has_text(|text| text.starts_with("New tab in Party")));
        shell.press("right");
        shell.capture(&format!("screen-map__01-split__{}", dims(window)));
        shell.press("escape");
        assert_eq!(
            path.read_to_string().unwrap(),
            FILE,
            "cancelling a split wrote nothing"
        );
        open(&mut shell);
        shell.press("home right enter");
        assert_eq!(
            place_of(&mut shell, "left").unwrap().span().cols,
            3,
            "the arrow chose a split"
        );
        shell.click("Done");
        click_in(&mut shell, "right", "tab Fight");
        shell.click("Undo pin “Market”");
        assert_eq!(
            path.read_to_string().unwrap(),
            FILE,
            "split and pin undo restores exact bytes"
        );
        shell.expect_bounds(
            in_table("right", "Tab actions for Fight"),
            "the other tile kept its selection",
        );
        assert!(in_tile(&mut shell, "right", "Tab actions for Fight"));
        open(&mut shell);
        shell.expect_bounds("Add tab to Tile 2 · Fight +1", "the second tab is visible");
        shell.expect_bounds(
            "Add tab to Tile 3 · Fight +1",
            "the other stack has a distinct name",
        );
        let outside = FILE.replace("Table", "Elsewhere");
        write_screen(&mut shell, &outside);
        shell.press("right enter");
        assert_eq!(
            path.read_to_string().unwrap(),
            outside,
            "a stale map cannot edit the new layout"
        );
        shell.click("Refresh map");
        shell.expect_unclipped("1 · Elsewhere");
        shell.expect_no_target("Refresh map", "the map follows the new grid revision");
        shell.press("escape");
        shell.click("Arrange");
        shell.expect_bounds(
            "Remove tile “Tile 2 · Fight +1”",
            "remove names the visible tab",
        );
        shell.click("Tile actions for “Party”");
        shell.capture(&format!("screen-map__02-swap__{}", dims(window)));
        shell.expect_bounds("Swap with “Tile 3 · Fight +1”", "both choices are distinct");
        shell.click("Swap with “Tile 2 · Fight +1”");
        assert_eq!(place_of(&mut shell, "left").unwrap().col(), 6);
        assert_eq!(place_of(&mut shell, "right").unwrap().col(), 0);
        shell.click("Undo swap “Party” and “Tile 2 · Fight +1”");
        assert_eq!(path.read_to_string().unwrap(), outside);
        assert_eq!(place_of(&mut shell, "left").unwrap().col(), 0);
        assert_eq!(place_of(&mut shell, "right").unwrap().col(), 6);

        // The lower half begins in view, but its split button is below the map's fold.
        let tall = sections_file(&[("tall", 0, 6, 3, 8, r#""heading": "Clues""#)]);
        write_screen(&mut shell, &tall);
        open(&mut shell);
        shell.press("home pagedown pagedown");
        assert!(shell.has_text(|text| text.starts_with("Below Clues")));
        shell.expect_unclipped("Split below Clues");
        shell.capture(&format!("screen-map__03-split-below__{}", dims(window)));
        shell.press("escape");
        assert_eq!(path.read_to_string().unwrap(), tall);
    }
}

/// Exercise the same campaign packet as the live stream. No roll has an effect on a fight.
fn beyond_packet(id: usize, who: &str, action: &str, face: i64) -> String {
    let mut message = serde_json::json!({
        "gameId":"12", "id":id, "eventType":"dice/roll/fulfilled",
        "messageScope":"gameId", "messageTarget":"12",
        "data": {"context":{"name":who},"action":action,
            "rolls":[{"rollType":"check","diceNotationStr":"1d20+4",
                "result":{"total":face+4,"values":[face]}}]}
    });
    if id == 2 {
        message["messageScope"] = serde_json::json!("userId");
        message["messageTarget"] = serde_json::json!("7");
    }
    if id == 3 {
        let roll = &mut message["data"]["rolls"][0];
        roll["rollKind"] = serde_json::json!("advantage");
        roll["diceNotationStr"] = serde_json::json!("2d20kh1+4");
        roll["diceNotation"] = serde_json::json!({"set":[{"dieType":"d20","dice":[{"dieValue":3},{"dieValue":face}]}]});
    }
    message.to_string()
}

/// Pass a burst through the usual parser, then draw its result once.
fn beyond_packets(
    shell: &mut Shell,
    ids: impl IntoIterator<Item = usize>,
    who: &str,
    action: &str,
    face: i64,
) {
    shell.update_and_notify(|root| {
        for id in ids {
            let packet = beyond_packet(id, who, action, face);
            root.app.party.reader.simulate_message(&packet, "12", "7");
        }
    });
}

#[test]
fn beyond_rolls_during_play() {
    let views = crate::gui::harness::layout(
        "screen-beyond-rolls",
        Seed::Campaign,
        |shell| {
            shell.update_app(|app| {
                app.settings
                    .simulate(crate::settings::Account::NotConnected)
            });
            let size = shell.size();
            let size = dims((size.width.into(), size.height.into()));
            shell.click("DM screen");
            new_session(shell);
            shell.click("tab Rolls");
            shell.expect_unclipped("Open Settings");
            shell.capture(&format!("screen-beyond-rolls__offline__{size}"));
            shell.click("Open Settings");
            assert_eq!(shell.page(), Page::Settings);
            assert!(shell.read_app(|app| app.settings_tab == crate::SettingsTab::Account));
            shell.click("DM screen");
            shell.click("tab What happened");
            shell.update_app(|app| app.settings.simulate(crate::settings::Account::Connected));
            beyond_packets(shell, [10], "Oren", "Arcana", 12);
            shell.expect_unclipped("Show recent D&D Beyond rolls");
            shell.capture(&format!("screen-beyond-rolls__table__{size}"));
            let latest = shell.expect_unclipped("Show recent D&D Beyond rolls");
            shell.click("Show recent D&D Beyond rolls");
            let history = shell.expect_unclipped("Recent D&D Beyond rolls");
            assert!(history.bottom() <= latest.top() && history.right() >= latest.center().x);
            shell.press("escape");
            let rail = shell.expect_unclipped("Recent rolls");
            shell.click("Recent rolls");
            let from_rail = shell.expect_unclipped("Recent D&D Beyond rolls");
            assert!(from_rail.left() >= rail.right() && from_rail.bottom() >= rail.top());
            assert!(from_rail.left() < history.left());
            shell.press("escape");
            new_session(shell);
            shell.click("Encounters");
            playing(shell);
            let prep = shell.expect_unclipped("Prep");
            let section = shell.expect_unclipped("id:play-current");
            // The button probe is inside the section picker's border.
            assert_eq!(
                section.left() - prep.right(),
                crate::gui::theme::S + crate::gui::theme::HAIRLINE_WIDTH,
                "the section already names the session"
            );
            assert!(shell.read_app(|app| app.party.reader.rolls.entries().is_empty()));
            let before = shell.expect_unclipped("tab Rolls");
            let actions = shell.expect_unclipped("Tab actions for What happened");
            assert_eq!(
                actions.center().y,
                before.center().y,
                "a second title row must not displace the section"
            );
            let turn = shell.expect_unclipped("Next turn");
            beyond_packets(shell, [1], "Sable", "Stealth", 8);
            shell.update_and_notify(|root| {
                root.app.party.reader.simulate_connection(false);
            });
            shell.expect_unclipped(Query::under("latest-beyond-roll", "Rolls offline"));
            shell.update_and_notify(|root| {
                root.app.party.reader.simulate_connection(true);
            });
            beyond_packets(shell, [2], "Kestrel", "Investigation", 9);
            shell.expect_unclipped("Private roll. Show recent D&D Beyond rolls");
            shell.capture(&format!("screen-beyond-rolls__private__{size}"));
            beyond_packets(shell, [3], "Iselle", "Perception", 15);
            assert_eq!(shell.read_app(|app| app.party.reader.rolls.unread()), 3);
            assert_eq!(before, shell.expect_unclipped("tab Rolls"));
            assert!(
                shell
                    .texts()
                    .iter()
                    .any(|(s, bounds)| s == "3" && before.contains(&bounds.center())),
                "the tab names the unread count without moving"
            );
            assert_eq!(turn, shell.expect_unclipped("Next turn"));
            assert!(
                shell
                    .expect_unclipped("Show recent D&D Beyond rolls")
                    .size
                    .width
                    >= px(100.0)
            );
            shell.expect_unclipped("Recent rolls");
            shell.capture(&format!("screen-beyond-rolls__new__{size}"));
            let who = shell.read_run(|run| run.strip().current.unwrap());
            assert!(
                shell.texts().iter().any(|(words, bounds)| {
                    bounds.center().y < turn.bottom() && words.starts_with(&who)
                }),
                "keep the active creature’s number in the strip: {who}"
            );
            shell.press("alt-r");
            let history = shell.expect_unclipped("Recent D&D Beyond rolls");
            assert!(history.top() >= turn.bottom(), "history covers the turn");
            assert!(painted(shell).contains("Reconnected. Some rolls may be missing."));
            assert!(shell.shows_text("advantage · 2d20+4 · rolled 3, 15"));
            assert!(shell.shows_text("19:00") && !shell.shows_text("19:00:00"));
            assert!(shell.shows_text("Private · 1d20+4 · rolled 9"));
            shell.capture(&format!("screen-beyond-rolls__history__{size}"));
            shell.press("escape");
            shell.expect_no_target("Recent D&D Beyond rolls", "Escape closes history");
            assert_eq!(shell.page(), Page::Screen);
            shell.click("Back to fight");
            shell.expect_unclipped("Show recent D&D Beyond rolls");
            shell.capture(&format!("screen-beyond-rolls__fight__{size}"));
            shell.click("DM screen");
            shell.click("tab Rolls");
            assert_eq!(
                actions.right(),
                shell.expect_unclipped("Tab actions for Rolls").right()
            );
            assert_eq!(shell.read_app(|app| app.party.reader.rolls.unread()), 0);
            assert!(shell.shows_text("Perception check"));
            beyond_packets(shell, [4], "Iselle", "Perception", 6);
            assert_eq!(
                shell.read_app(|app| app.party.reader.rolls.entries().len()),
                6
            );
            assert_eq!(shell.read_app(|app| app.party.reader.rolls.unread()), 0);
            shell.click("Arrange");
            beyond_packets(shell, [5], "Iselle", "Insight", 7);
            assert!(shell.shows_text("Insight check"));
            assert_eq!(
                shell.read_app(|app| app.party.reader.rolls.unread()),
                1,
                "arranging the layout leaves new rolls unread"
            );
            shell.capture(&format!("screen-beyond-rolls__arrange__{size}"));
            shell.click("Done");
            assert_eq!(shell.read_app(|app| app.party.reader.rolls.unread()), 0);
        },
        |shell| {
            shell.expect_unclipped("tab Rolls");
            shell.expect_unclipped("Next turn");
            let bounds = tile(shell, "What happened");
            // Iselle has three rolls. Compare the name on the line of her 10.
            let total = shell.expect_text(in_table("what-happened", "10"));
            let (_, name) = shell
                .unique_text(|text, at| {
                    text == "Iselle"
                        && bounds.contains(&at.center())
                        && at.top() < total.bottom()
                        && total.top() < at.bottom()
                })
                .expect("Iselle’s roll of 10");
            assert!(
                bounds.contains(&total.center()) && total.left() < name.left(),
                "the total leads"
            );
            beyond_packets(shell, 11..=32, "Oren Thistlewick", "Investigation", 8);
            assert_eq!(
                shell.read_app(|app| app.party.reader.rolls.entries().len()),
                7 + 22
            );
            let offset = |shell: &mut Shell| {
                tab_state(shell, "what-happened", |state| state.body.offset().y)
            };
            assert_eq!(offset(shell), px(0.0));
            let size = shell.size();
            let dims = dims((size.width.into(), size.height.into()));
            shell.capture(&format!("screen-beyond-rolls__busy__{dims}"));
            let visible = shell
                .texts()
                .iter()
                .filter(|(s, b)| s == "Investigation check" && bounds.contains(&b.center()))
                .count();
            if size.height == px(640.0) {
                shell.press("alt-5 pagedown");
                let before = offset(shell);
                assert!(before < px(0.0));
                shell.press("ctrl-shift-j");
                shell.click("tab Rolls");
                assert_eq!(
                    offset(shell),
                    before,
                    "Rolls keeps its place after writing in the log"
                );
                shell.press("alt-5");
                beyond_packets(shell, [33], "Sable", "Stealth", 13);
                assert_eq!(offset(shell), before);
                assert_eq!(shell.read_app(|app| app.party.reader.rolls.unread()), 1);
                shell.press("home");
                assert_eq!(offset(shell), px(0.0));
                assert_eq!(shell.read_app(|app| app.party.reader.rolls.unread()), 0);
            }
            visible
        },
    );
    assert!(
        views.minimum > 0
            && views.minimum <= views.compact
            && views.compact < views.desktop
            && views.narrow < views.desktop
            && views.tall <= views.full_4k
            && views.desktop <= views.tall,
        "more rolls fit without wrapping or scrolling: {views:?}"
    );
}
