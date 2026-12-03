//! The DM screen in Play: both tiles while a fight is open, the empty state, two grids with the
//! band's dots and preview, the keys of the tile contract, the stacked form, an unreadable file,
//! a change from outside, a kind that needs a newer Splat and the lenient load (`screen__*`
//! captures at 960×1080, 1920×1080 and 1920×2160).
use crate::Page;
use crate::fixtures::Seed;
use crate::gui::harness::{Batched, Shell};
use crate::gui::theme::{MIN_TARGET, Type, XS};
use gpui::{Bounds, Modifiers, MouseMoveEvent, Pixels, PlatformInput, px, size};
use std::fs;

/// Half a 1080p screen, a whole one, and half a 4K screen.
const SIZES: [(f32, f32); 3] = [(960.0, 1080.0), (1920.0, 1080.0), (1920.0, 2160.0)];

fn at(name: &str, (width, height): (f32, f32)) -> Shell {
    Shell::with_size(name, Seed::Campaign, size(px(width), px(height)))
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
    shell.update(|root, _, _| {
        let campaign = root.app.campaigns.active_campaign().expect("a campaign");
        let modules = root.app.campaigns.modules().to_vec();
        root.app.encounters.refresh_now(&campaign, &modules);
        let path = root
            .app
            .encounters
            .saved_runs()
            .iter()
            .find(|run| run.encounter == crate::fixtures::RUN)
            .expect("the fixture's saved run")
            .path
            .clone();
        root.app.encounters.open_saved_run(&path, &campaign);
    });
    shell.click("DM screen");
    assert_eq!(shell.read(|root| root.app.page), Page::Screen);
}

/// Write `DM screen.json` in the campaign's root, as a sync or an editor would: the page takes
/// it through its follower (`Shell::outside_change`).
fn write_screen(shell: &mut Shell, text: &str) {
    shell.outside_change(text.as_bytes());
}

/// The words the page painted, joined.
fn painted(shell: &mut Shell) -> String {
    shell
        .texts()
        .into_iter()
        .map(|(words, _)| words)
        .collect::<Vec<_>>()
        .join("\n")
}

/// The tile that holds the keyboard, by its id.
fn focused_tile(shell: &mut Shell) -> Option<String> {
    shell.update(|root, window, cx| {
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

/// The party tile's row that has the keyboard, in the grid shown.
fn row_with_keyboard(shell: &mut Shell) -> Option<usize> {
    shell.update(|root, window, _| {
        root.pages
            .screen
            .loaded
            .as_ref()?
            .tiles
            .values()
            .find_map(|state| {
                state
                    .row_focus
                    .iter()
                    .position(|focus| focus.is_focused(window))
            })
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

/// Two grids: `Table` with the party and the fight, and `Notes` with a section tile this Splat
/// has not built, beside the party.
const TWO_GRIDS: &str = r#"{
  "version": 1,
  "grids": [
    { "id": "table", "name": "Table", "tiles": [
      { "id": "party", "col": 0, "row": 0, "cols": 5, "rows": 3, "kind": "party" },
      { "id": "fight", "col": 5, "row": 0, "cols": 3, "rows": 2, "kind": "run" }
    ] },
    { "id": "notes", "name": "Notes", "tiles": [
      { "id": "npcs", "col": 0, "row": 0, "cols": 4, "rows": 4, "kind": "section",
        "heading": "NPCs" },
      { "id": "party", "col": 4, "row": 0, "cols": 8, "rows": 1, "kind": "party" }
    ] }
  ]
}"#;

/// While a fight is open the built-in DM screen shows the party and the fight, side by side and
/// whole, at each size; `Open the fight` shows the Run page and a player opens the sheet.
#[test]
fn play_shows_the_party_and_the_fight() {
    for window in SIZES {
        let name = sized("screen-play", window);
        let mut shell = at(&name, window);
        playing(&mut shell);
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
        if window == SIZES[1] {
            // A frame with no change works out neither the session being played nor the party
            // tile's items (each is kept for its inputs).
            shell.display_frame(std::time::Duration::from_millis(16));
            crate::sessions::page::PLAYED_WORK.with(|work| work.set(0));
            super::tiles::PARTY_WORK.with(|work| work.set(0));
            shell.display_frame(std::time::Duration::from_millis(16));
            shell.display_frame(std::time::Duration::from_millis(16));
            assert_eq!(
                crate::sessions::page::PLAYED_WORK.with(std::cell::Cell::get),
                0,
                "an unchanged frame does not work out the session being played"
            );
            assert_eq!(
                super::tiles::PARTY_WORK.with(std::cell::Cell::get),
                0,
                "an unchanged frame does not work out the party tile's items"
            );
            shell.click("Open the fight");
            assert_eq!(
                shell.read(|root| root.app.page),
                Page::Run,
                "Open the fight shows the Run page"
            );
            shell.click("DM screen");
            let first = shell.read(|root| root.app.party.reader.members[0].name.clone());
            let row = shell
                .texts()
                .into_iter()
                .find(|(words, _)| first.starts_with(words.as_str()) && !words.is_empty())
                .map(|(_, bounds)| bounds.center())
                .expect("the first player's name");
            shell.click_at(row);
            assert_eq!(
                shell.read(|root| root.app.page),
                Page::Party,
                "a press on a player opens the sheet"
            );
        }
    }
}

/// With no session being played the page is its empty state, and `Go to Sessions` goes there.
#[test]
fn no_session_played_is_the_empty_state() {
    for window in SIZES {
        let name = sized("screen-empty", window);
        let mut shell = at(&name, window);
        shell.click("DM screen");
        let words = painted(&mut shell);
        assert!(
            words.contains("No session is being played"),
            "the empty state: {words}"
        );
        assert!(shell.bounds("tile Party").is_none(), "no tile shows");
        shell.capture(&format!("screen-empty__01-not-played__{}", dims(window)));
        if window == SIZES[0] {
            // With no grid drawn, the grid's keys do nothing: no grid is kept as shown, and no
            // tile takes the keyboard.
            write_screen(&mut shell, TWO_GRIDS);
            shell.press("ctrl-2");
            shell.press("ctrl-pagedown");
            assert!(
                shell.read(|root| root.app.screen_kept == crate::screen::Kept::default()),
                "Ctrl+2 keeps no grid while the empty state shows"
            );
            shell.press("f6");
            assert_eq!(
                focused_tile(&mut shell),
                None,
                "F6 gives no tile the keyboard while the empty state shows"
            );
            shell.click("Go to Sessions");
            assert_eq!(shell.read(|root| root.app.page), Page::Sessions);
        }
    }
}

/// Two grids: one dot for each in the band, the preview on hover and on keyboard focus, and a
/// tile of a kind this Splat has not built says so in its place while the others work.
#[test]
fn two_grids_show_dots_and_a_preview() {
    for window in SIZES {
        let name = sized("screen-grids", window);
        let mut shell = at(&name, window);
        playing(&mut shell);
        write_screen(&mut shell, TWO_GRIDS);
        assert_eq!(
            grid_shown(&mut shell),
            "Table",
            "the first grid shows first"
        );
        let suffix = dims(window);
        shell.capture(&format!("screen-grids__01-table__{suffix}"));
        let dot = shell
            .bounds("Show grid “Notes”")
            .expect("a dot for each grid");
        assert!(dot.size.width >= px(24.0) && dot.size.height >= px(24.0));
        assert!(shell.bounds("preview Notes").is_none(), "no preview yet");
        shell.pointer_batch(vec![PlatformInput::MouseMove(MouseMoveEvent {
            position: dot.center(),
            pressed_button: None,
            modifiers: Modifiers::default(),
        })]);
        let preview = shell
            .bounds("preview Notes")
            .expect("hover shows the grid's preview");
        assert!(
            preview.bottom() <= dot.top(),
            "above the dot: {preview:?} {dot:?}"
        );
        shell.capture(&format!("screen-grids__02-preview-hover__{suffix}"));
        shell.pointer_batch(vec![PlatformInput::MouseMove(MouseMoveEvent {
            position: gpui::point(dot.center().x, dot.top() - px(400.0)),
            pressed_button: None,
            modifiers: Modifiers::default(),
        })]);
        assert!(shell.bounds("preview Notes").is_none(), "the preview goes");
        // The keyboard reaches the dot by Tab, so it draws the focus ring.
        shell.update(|root, window, cx| {
            let focus = root.pages.screen.dots[0].clone();
            window.focus(&focus, cx);
        });
        shell.press("tab");
        assert!(
            shell.update(|root, window, _| root.pages.screen.dots[1].is_focused(window)),
            "Tab reaches the next dot"
        );
        assert!(
            shell.bounds("preview Notes").is_some(),
            "keyboard focus shows the preview"
        );
        shell.capture(&format!("screen-grids__03-preview-focus__{suffix}"));
        shell.click("Show grid “Notes”");
        assert_eq!(
            grid_shown(&mut shell),
            "Notes",
            "a press on its dot shows the grid"
        );
        assert!(
            painted(&mut shell).contains("This tile needs a newer Splat."),
            "a kind this Splat has not built says so"
        );
        assert!(shell.bounds("tile Party").is_some(), "the other tile works");
        shell.capture(&format!("screen-grids__04-notes__{suffix}"));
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
            let row = shell
                .bounds("id:screen-row-press-notes-party-2")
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

/// The contract's keys: F6 and Shift+F6 go round the tiles in reading order, Alt+N goes to tile
/// N, Ctrl+PageDown and Ctrl+PageUp show the next and previous grid and stop at the ends, Ctrl+N
/// shows grid N; in the party tile Up, Down and Enter choose a player and open the sheet; in the
/// fight's tile Enter shows the Run page. The grid shown is kept for the campaign.
#[test]
fn keys_move_between_tiles_and_grids() {
    let mut shell = at("screen-keys", SIZES[1]);
    playing(&mut shell);
    write_screen(&mut shell, TWO_GRIDS);
    assert_eq!(focused_tile(&mut shell), None);
    shell.press("f6");
    assert_eq!(
        focused_tile(&mut shell).as_deref(),
        Some("party"),
        "F6 goes to the first tile"
    );
    shell.capture("screen-keys__01-party-focused__1920x1080");
    shell.press("f6");
    assert_eq!(
        focused_tile(&mut shell).as_deref(),
        Some("fight"),
        "F6 goes to the next tile"
    );
    shell.press("f6");
    assert_eq!(
        focused_tile(&mut shell).as_deref(),
        Some("party"),
        "F6 wraps"
    );
    shell.press("shift-f6");
    assert_eq!(
        focused_tile(&mut shell).as_deref(),
        Some("fight"),
        "back, wrapping"
    );
    shell.press("alt-1");
    assert_eq!(
        focused_tile(&mut shell).as_deref(),
        Some("party"),
        "Alt+1 goes to tile 1"
    );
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
        shell.read(|root| {
            let campaign = root.app.campaigns.active_id().unwrap();
            root.app.screen_kept.shown_id(campaign).map(str::to_owned)
        }),
        Some("notes".to_owned()),
        "the grid shown is kept for the campaign"
    );
    shell.press("ctrl-1");
    // The party tile: Tab reaches the first player's row; Down moves the keyboard to the next
    // player, and Enter opens that player's sheet, never the row Tab reached.
    shell.press("alt-1");
    shell.press("tab");
    assert_eq!(
        row_with_keyboard(&mut shell),
        Some(0),
        "Tab reaches the first player's row"
    );
    shell.press("down");
    shell.press("down");
    shell.press("up");
    assert_eq!(
        row_with_keyboard(&mut shell),
        Some(1),
        "Down and Up move the keyboard"
    );
    let chosen = shell.read(|root| root.app.party.reader.members[1].id.clone());
    shell.press("enter");
    assert_eq!(
        shell.read(|root| root.app.page),
        Page::Party,
        "Enter on the party tile opens the sheet on Party"
    );
    assert_eq!(
        shell.read(|root| root.app.party.reader.selected.clone()),
        Some(chosen),
        "Enter opens the chosen player's sheet"
    );
    shell.click("DM screen");
    shell.press("alt-2");
    shell.press("enter");
    assert_eq!(
        shell.read(|root| root.app.page),
        Page::Run,
        "Enter on the fight's tile shows the Run page"
    );
}

/// In a room narrower than 720 px (Lookup beside the page) the grid is one column: every tile at
/// the full width, one under another in reading order.
#[test]
fn a_narrow_room_stacks_the_tiles() {
    let mut shell = at("screen-stacked", SIZES[0]);
    playing(&mut shell);
    shell.update(|root, _, _| root.app.toggle_lookup());
    assert!(shell.read(|root| root.app.lookup.open));
    let (party, fight) = (tile(&mut shell, "Party"), tile(&mut shell, "Fight"));
    assert_eq!(party.left(), fight.left(), "one column");
    assert_eq!(party.size.width, fight.size.width, "the full width");
    assert!(party.bottom() < fight.top(), "in reading order");
    shell.capture("screen-stacked__01-lookup-open__960x1080");
}

/// A file that does not parse stops only the DM screen: the page says so with the reason, its
/// line and `Open the folder`; the rest of the campaign works; a repaired file is read when it
/// lands.
#[test]
fn an_unreadable_file_stops_only_the_page() {
    for window in SIZES {
        let name = sized("screen-unreadable", window);
        let mut shell = at(&name, window);
        playing(&mut shell);
        write_screen(
            &mut shell,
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
        assert!(shell.bounds("Open the folder").is_some());
        assert!(shell.bounds("tile Party").is_none());
        shell.capture(&format!("screen-unreadable__01-fault__{}", dims(window)));
        if window == SIZES[1] {
            shell.click("Session");
            assert_eq!(shell.read(|root| root.app.page), Page::Sessions);
            shell.click("DM screen");
            write_screen(&mut shell, TWO_GRIDS);
            assert!(
                shell.bounds("tile Party").is_some(),
                "the repaired file shows"
            );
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
    let path = shell.read(|root| root.app.screen.path().expect("a campaign"));
    fs::write(&path, TWO_GRIDS.replace("\"Table\"", "\"Dawn\"")).unwrap();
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
    let mut shell = at("screen-lenient", SIZES[1]);
    playing(&mut shell);
    write_screen(
        &mut shell,
        r#"{ "version": 1, "grids": [ { "id": "t", "name": "Table", "tiles": [
          { "id": "party", "col": 10, "row": 0, "cols": 4, "rows": 3, "kind": "party" },
          { "id": "fight", "col": 9, "row": 1, "cols": 3, "rows": 2, "kind": "run" }
        ] } ] }"#,
    );
    let (party, fight) = (tile(&mut shell, "Party"), tile(&mut shell, "Fight"));
    let grid = shell.bounds("screen-grid").expect("the grid");
    assert!(apart(party, fight), "{party:?} {fight:?}");
    assert!(
        party.right() <= grid.right() - crate::gui::theme::SCROLL_BAR_WIDTH,
        "inside the columns, clear of the scroll lane: {party:?} {grid:?}"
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
    shell.update(|root, _, _| root.app.encounters.wait_for_load());
    shell.settle();
    shell.click("New session");
    shell.type_text("Ash on the Road");
    shell.click("Create session");
    shell.update(|root, _, cx| {
        for name in [RUN, RUN, SHRINE, SHRINE, GROUP_GOBLINS, GROUP_RIVALS] {
            root.app.sessions.add_to_plan(name);
        }
        cx.notify();
    });
    shell.settle();
    for name in [RUN, SHRINE] {
        play_to_the_end(shell, name);
    }
}

/// Fight `name` of the plan started, every row given an initiative, begun (the Timeline takes it
/// in tonight's session), ended and closed.
fn play_to_the_end(shell: &mut Shell, name: &str) {
    use crate::encounter_run::Command;
    shell.update(|root, _, cx| {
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
        for index in 0..run.state.participants.len() {
            run.apply(Command::Initiative(index, Some(20 - index as i64)))
                .expect("an initiative");
        }
        run.apply(Command::Begin).expect("the fight begins");
        cx.notify();
    });
    // The Timeline takes the fight as it begins, then its end.
    shell.settle();
    shell.update(|root, _, cx| {
        let run = root.app.encounters.run_mut().expect("the fight");
        run.apply(Command::End("Party won".into()))
            .expect("the fight ends");
        cx.notify();
    });
    shell.settle();
    shell.update(|root, _, cx| {
        let campaign = root.app.campaigns.active_campaign().expect("a campaign");
        root.app.encounters.close_shown_run(&campaign);
        cx.notify();
    });
    shell.settle();
}

/// The encounter tile's rows as drawn: each row control's accessible name (`Start fight:
/// Shrine of Cinders`), top to bottom, in the first encounter tile on screen.
fn encounter_rows(shell: &mut Shell) -> Vec<String> {
    shell.settle();
    let tile = shell
        .bounds("tile Fights and groups")
        .expect("an encounter tile");
    let height = MIN_TARGET + Type::Small.line() + XS * 2.0;
    let mut rows: Vec<(Pixels, String)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for name in crate::gui::kit::probe::names() {
        // A row control by its accessible name: not the tile, nor a press's element id.
        if name.starts_with("id:") || name.starts_with("tile ") || !seen.insert(name.clone()) {
            continue;
        }
        for bounds in crate::gui::kit::probe::find_all(&name) {
            // A row, not a link in it: the chosen row's ring takes a little of its height.
            let inside = tile.contains(&bounds.center()) && bounds.size.height < tile.size.height;
            if inside && bounds.size.height >= height * 0.75 {
                rows.push((bounds.origin.y, name.clone()));
            }
        }
    }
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
                .filter_map(|row| match row {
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

/// The rows' names without their act's word.
fn bare(rows: &[String]) -> Vec<String> {
    rows.iter()
        .filter(|row| !row.starts_with("Continue fight: "))
        .map(|row| match row.split_once(": ") {
            Some((name, many)) if many.ends_with("files match:") => name.to_owned(),
            Some((_, name)) => name.to_owned(),
            None => row.clone(),
        })
        .collect()
}

/// Tonight's note, saved, then changed outside Splat by `change`, and read by the disk check.
// outside_change after step 5
fn change_note_outside(shell: &mut Shell, change: impl Fn(&str) -> String) {
    shell.update(|root, _, _| root.app.sessions.flush());
    let path = shell
        .read(|root| {
            root.app
                .sessions
                .gv_selected_note()
                .map(|note| note.path.clone())
        })
        .expect("the open note");
    let file = fs::read_to_string(&path).expect("the note's file");
    fs::write(&path, change(&file)).expect("the outside edit");
    shell.update(|root, _, cx| {
        root.app.sessions.check_disk_now();
        cx.notify();
    });
    shell.settle();
}

/// The encounter tile (`Fights and groups`): the plan's fights and groups still to come, in the
/// plan's order, by the plan's own rules; `Continue fight` only on the fight played last; a
/// fight's row opens the Run page by the plan's act; a group joins the open run and stays here,
/// with the run's result and Undo in the tile's footer; the empty state; the least and a tall
/// span (`screen-encounters__*` captures at each size).
#[test]
fn the_encounter_tile_lists_what_the_plan_has_left() {
    use crate::fixtures::{GROUP_GOBLINS, GROUP_RIVALS, RUN};
    for window in SIZES {
        let suffix = dims(window);
        let mut shell = Shell::with_size(
            &sized("screen-encounters", window),
            Seed::Groups,
            size(px(window.0), px(window.1)),
        );
        tonight(&mut shell);
        shell.click("DM screen");
        assert_eq!(shell.read(|root| root.app.page), Page::Screen);
        // The fight played last may continue; the one before it may not; one of each fight is
        // still to come (the fixture's paused run of the first resumes, as in the plan), then
        // the groups, in the plan's order. With no run open a group's row has no act.
        let rows = encounter_rows(&mut shell);
        assert_eq!(
            rows,
            [
                format!("Continue fight: {SHRINE}"),
                format!("Resume: {RUN}"),
                format!("Start fight: {SHRINE}"),
                GROUP_GOBLINS.to_owned(),
                GROUP_RIVALS.to_owned(),
            ],
            "the rows still to come"
        );
        assert_eq!(bare(&rows), plan_rows(&mut shell), "the plan's own rows");
        let words = painted(&mut shell);
        for name in [SHRINE, RUN, GROUP_GOBLINS, GROUP_RIVALS] {
            assert!(words.contains(name), "{name} shows in the tile: {words}");
        }
        assert!(
            words.contains("Continue fight") && words.contains("Start fight"),
            "each fight's row says its act: {words}"
        );
        shell.capture(&format!("screen-encounters__01-rows__{suffix}"));
        if window == SIZES[1] {
            // A frame with no change works the rows out none.
            shell.display_frame(std::time::Duration::from_millis(16));
            crate::sessions::page::gpui_facade::COMING_WORK.with(|work| work.set(0));
            shell.display_frame(std::time::Duration::from_millis(16));
            shell.display_frame(std::time::Duration::from_millis(16));
            assert_eq!(
                crate::sessions::page::gpui_facade::COMING_WORK.with(std::cell::Cell::get),
                0,
                "an unchanged frame does not work out the encounter tile's rows"
            );
        }
        // The keyboard: Alt+2 is the tile, Down its rows; the chosen row is the row with it.
        shell.press("alt-2");
        assert_eq!(
            focused_tile(&mut shell).as_deref(),
            Some("fights-and-groups")
        );
        shell.press("down down down down");
        assert_eq!(row_with_keyboard(&mut shell), Some(3), "Down moves by rows");
        // A group's row with no run open: chosen, with no act.
        shell.capture(&format!("screen-encounters__02-chosen-group__{suffix}"));
        shell.press("up");
        assert_eq!(row_with_keyboard(&mut shell), Some(2), "Up moves back");
        shell.capture(&format!("screen-encounters__02-chosen-row__{suffix}"));
        // Enter on a fight's row starts it by the plan's act: the Run page with that fight.
        shell.press("enter");
        assert_eq!(
            shell.read(|root| root.app.page),
            Page::Run,
            "Start fight opens the Run page"
        );
        assert_eq!(
            shell.read(|root| root.app.encounters.run().map(|run| run.strip().name)),
            Some(SHRINE.to_owned()),
            "with that fight"
        );
        shell.click("DM screen");
        // While the run is open (in its setup, so not yet played): the fight played last and
        // the paused one are the plan's blocked acts, with the plan's words in hover, and do
        // nothing; the open fight's row opens it; a group's row adds it to the fight.
        let rows = encounter_rows(&mut shell);
        assert_eq!(
            rows,
            [
                format!("Continue fight: {SHRINE}"),
                format!("Resume: {RUN}"),
                format!("Open the fight: {SHRINE}"),
                format!("Add to fight: {GROUP_GOBLINS}"),
                format!("Add to fight: {GROUP_RIVALS}"),
            ],
            "with a run open"
        );
        assert_eq!(bare(&rows), plan_rows(&mut shell), "the plan's own rows");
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
        shell.press("alt-2");
        shell.press("down");
        shell.press("enter");
        assert_eq!(
            shell.read(|root| root.app.page),
            Page::Screen,
            "a blocked Continue fight starts nothing"
        );
        assert!(
            painted(&mut shell).contains(&blocked),
            "Enter on a blocked row says why, in the tile's footer"
        );
        shell.capture(&format!("screen-encounters__03-blocked__{suffix}"));
        shell.press("down down down");
        assert_eq!(row_with_keyboard(&mut shell), Some(3));
        let before = shell.read(|root| {
            root.app
                .encounters
                .run()
                .map_or(0, |run| run.state.participants.len())
        });
        shell.press("enter");
        let after = shell.read(|root| {
            root.app
                .encounters
                .run()
                .map_or(0, |run| run.state.participants.len())
        });
        assert!(after > before, "the group joined the fight");
        assert!(
            !painted(&mut shell).contains(&blocked),
            "the next act ends the refusal"
        );
        assert_eq!(
            shell.read(|root| root.app.page),
            Page::Screen,
            "and the page stays"
        );
        let added = format!("Added “{GROUP_GOBLINS}” to the fight.");
        assert!(
            painted(&mut shell).contains(&added),
            "the run's result in the tile's footer"
        );
        let undo = crate::gui::kit::probe::names()
            .into_iter()
            .find(|name| name.starts_with("Undo") && name.contains(GROUP_GOBLINS))
            .unwrap_or_else(|| panic!("the add's Undo: {:?}", crate::gui::kit::probe::names()));
        shell.capture(&format!("screen-encounters__04-added__{suffix}"));
        // An unrelated act in the run is its newest step: the add's line goes. The run's own
        // Undo takes back its newest step first, and the add's line is back with its step.
        shell.update(|root, _, cx| {
            let run = root.app.encounters.run_mut().expect("the run");
            run.apply(crate::encounter_run::Command::Initiative(0, Some(3)))
                .expect("an initiative");
            cx.notify();
        });
        shell.settle();
        assert!(
            !painted(&mut shell).contains(&added),
            "a later step in the run ends the add's line"
        );
        shell.update(|root, _, cx| {
            root.app.encounters.run_mut().expect("the run").undo();
            cx.notify();
        });
        shell.settle();
        assert!(
            painted(&mut shell).contains(&added),
            "the run's Undo of the later step brings the add's line back"
        );
        shell.click(&undo);
        assert_eq!(
            shell.read(|root| root
                .app
                .encounters
                .run()
                .map_or(0, |run| run.state.participants.len())),
            before,
            "the tile's Undo takes the group out of the fight"
        );
        assert!(!painted(&mut shell).contains(&added), "and its line goes");
        // The keyboard is on a row by its plan line, not by its place: a change from outside
        // takes a line before it away, and Enter still acts on its own line.
        let in_fight = |shell: &mut Shell| {
            shell.read(|root| {
                root.app
                    .encounters
                    .run()
                    .map_or(0, |run| run.state.participants.len())
            })
        };
        shell.press("alt-2");
        shell.press("down down down down down");
        assert_eq!(
            row_with_keyboard(&mut shell),
            Some(4),
            "on the last group's row"
        );
        change_note_outside(&mut shell, |file| {
            file.replacen(&format!("[[{GROUP_GOBLINS}]]"), GROUP_GOBLINS, 1)
        });
        let rows = encounter_rows(&mut shell);
        assert_eq!(
            bare(&rows),
            plan_rows(&mut shell),
            "the plan's own rows: {rows:?}"
        );
        assert_eq!(
            rows.last(),
            Some(&format!("Add to fight: {GROUP_RIVALS}")),
            "the line before it left: {rows:?}"
        );
        assert_eq!(
            row_with_keyboard(&mut shell),
            Some(3),
            "the keyboard follows its line"
        );
        shell.press("enter");
        let joined = format!("Added “{GROUP_RIVALS}” to the fight.");
        assert!(
            painted(&mut shell).contains(&joined),
            "Enter acts on the row's own line"
        );
        shell.update(|root, _, cx| {
            root.app.encounters.run_mut().expect("the run").undo();
            cx.notify();
        });
        shell.settle();
        assert_eq!(in_fight(&mut shell), before, "the run's Undo takes it out");
        // Its own line goes: the keyboard goes back to the tile, and Enter acts on nothing.
        change_note_outside(&mut shell, |file| {
            file.replacen(&format!("[[{GROUP_RIVALS}]]"), GROUP_RIVALS, 1)
        });
        let rows = encounter_rows(&mut shell);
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
        assert_eq!(shell.read(|root| root.app.page), Page::Screen);
        // The least span and a tall one, side by side; a group planned again, by the plan's
        // own act.
        shell.update(|root, _, cx| {
            root.app.sessions.add_to_plan(GROUP_GOBLINS);
            cx.notify();
        });
        write_screen(
            &mut shell,
            r#"{ "version": 1, "grids": [ { "id": "table", "name": "Table", "tiles": [
  { "id": "least", "col": 0, "row": 0, "cols": 3, "rows": 2, "kind": "encounters" },
  { "id": "tall", "col": 4, "row": 0, "cols": 4, "rows": 10, "kind": "encounters" }
] } ] }"#,
        );
        assert!(
            shell.bounds("tile Fights and groups").is_some(),
            "the tiles at their spans"
        );
        shell.capture(&format!("screen-encounters__05-spans__{suffix}"));
        shell.press("alt-1");
        assert_eq!(focused_tile(&mut shell).as_deref(), Some("least"));
        shell.press("down down down down");
        assert_eq!(row_with_keyboard(&mut shell), Some(3), "on the group's row");
        shell.capture(&format!("screen-encounters__05-least-chosen__{suffix}"));
        shell.press("enter");
        assert!(
            painted(&mut shell).contains(&added),
            "the add's line, in the least span"
        );
        shell.capture(&format!("screen-encounters__05-least-added__{suffix}"));
        shell.update(|root, _, cx| {
            root.app.encounters.run_mut().expect("the run").undo();
            cx.notify();
        });
        shell.settle();
        assert_eq!(in_fight(&mut shell), before, "the run's Undo takes it out");
        // A second encounter of the same name, in another folder: its plan line names two
        // files, which its row names, and it acts on neither.
        // outside_change after step 5
        shell.update(|root, _, cx| {
            let campaign = root.app.campaigns.active_campaign().expect("a campaign");
            let modules = root.app.campaigns.modules().to_vec();
            let path = crate::gui::pages::sessions::with_plan(root, |_, _, _, plan| {
                plan.fights
                    .iter()
                    .find(|fight| fight.name == RUN)
                    .map(|fight| fight.path.clone())
            })
            .flatten()
            .expect("the planned fight");
            let file = campaign.path.join(&path);
            let folder = file.parent().expect("its folder").join("Old");
            fs::create_dir_all(&folder).expect("another folder");
            let text = fs::read_to_string(&file).expect("the encounter");
            let id = text
                .lines()
                .find_map(|line| line.strip_prefix("splat_id: "))
                .expect("its id")
                .to_owned();
            let other = uuid::Uuid::from_u128(0x5eed_0004).to_string();
            fs::write(folder.join(format!("{RUN}.md")), text.replace(&id, &other))
                .expect("the second encounter");
            root.app.encounters.refresh_now(&campaign, &modules);
            cx.notify();
        });
        shell.settle();
        let rows = encounter_rows(&mut shell);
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
        // A sync copy with the same id, in the same folder: the same two-files state, on the
        // tile and in the plan. The copy from the step before goes first.
        // outside_change after step 5
        shell.update(|root, _, cx| {
            let campaign = root.app.campaigns.active_campaign().expect("a campaign");
            let modules = root.app.campaigns.modules().to_vec();
            let path = crate::gui::pages::sessions::with_plan(root, |_, _, _, plan| {
                plan.fights
                    .iter()
                    .find(|fight| fight.name == RUN && !fight.path.contains("Old"))
                    .map(|fight| fight.path.clone())
            })
            .flatten()
            .expect("the planned fight");
            let file = campaign.path.join(&path);
            let folder = file.parent().expect("its folder");
            fs::remove_dir_all(folder.join("Old")).expect("the other folder goes");
            fs::copy(&file, folder.join(format!("{RUN} (conflict).md"))).expect("the sync copy");
            root.app.encounters.refresh_now(&campaign, &modules);
            cx.notify();
        });
        shell.settle();
        let rows = encounter_rows(&mut shell);
        assert!(
            rows.contains(&format!("{RUN}: 2 files match:")),
            "the same id in two files: {rows:?}"
        );
        assert_eq!(bare(&rows), plan_rows(&mut shell), "the plan's own rows");
        shell.press("alt-1");
        shell.press("down down");
        assert_eq!(
            row_with_keyboard(&mut shell),
            Some(1),
            "on the two-files row"
        );
        shell.capture(&format!("screen-encounters__06-two-files-chosen__{suffix}"));
        // With nothing left, the empty state.
        // The open fight begins: it is played now, the fight played last, and open, so no
        // other fight continues. With no plan line left, nothing is still to come.
        shell.update(|root, _, cx| {
            let run = root.app.encounters.run_mut().expect("the run");
            for index in 0..run.state.participants.len() {
                run.apply(crate::encounter_run::Command::Initiative(
                    index,
                    Some(20 - index as i64),
                ))
                .expect("an initiative");
            }
            run.apply(crate::encounter_run::Command::Begin)
                .expect("the fight begins");
            cx.notify();
        });
        shell.settle();
        change_note_outside(&mut shell, |file| file.replace("[[", "").replace("]]", ""));
        assert_eq!(encounter_rows(&mut shell), Vec::<String>::new());
        assert!(plan_rows(&mut shell).is_empty(), "nor in the plan");
        assert!(
            painted(&mut shell).contains(super::tiles::NOTHING_LEFT),
            "the empty state"
        );
        shell.capture(&format!("screen-encounters__07-empty__{suffix}"));
        // A long name at the default span: cut with its end mark, inside the tile, and no
        // narrower than its least width.
        const LONG: &str = "The Long Watch at the Flooded Lantern Market Beneath the Old Quarter \
                            of the Harbour Town";
        shell.update(|root, _, cx| {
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
            cx.notify();
        });
        write_screen(
            &mut shell,
            r#"{ "version": 1, "grids": [ { "id": "table", "name": "Table", "tiles": [
  { "id": "fights-and-groups", "col": 0, "row": 0, "cols": 4, "rows": 4, "kind": "encounters" }
] } ] }"#,
        );
        let rows = encounter_rows(&mut shell);
        assert_eq!(
            bare(&rows),
            [LONG.to_owned()],
            "the long name's row: {rows:?}"
        );
        let tile = shell.bounds("tile Fights and groups").expect("the tile");
        let name = shell
            .texts()
            .into_iter()
            .find(|(words, _)| words == LONG)
            .map(|(_, bounds)| bounds)
            .expect("the long name is drawn");
        assert!(
            name.right() <= tile.right() && name.size.width >= px(super::tiles::NAME_LEAST),
            "the name is cut inside the tile at its least width or more: {name:?} {tile:?}"
        );
        shell.capture(&format!("screen-encounters__08-long-name__{suffix}"));
    }
}

/// The DM screen's model as read now, by the tile's id in the grid shown.
fn place_of(shell: &mut Shell, tile: &str) -> Option<crate::screen::Place> {
    shell.read(|root| {
        root.app.screen.screen().ok().and_then(|screen| {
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

/// Arrange mode by the pointer: `Arrange` turns it on; a drag on a tile moves an outline at whole
/// cells, in the accent over free cells and `Taken` over another tile; a release over taken
/// cells puts the tile back, over free ones moves it, with its result and `Undo` in the page's
/// footer; Undo puts back the file's bytes; an Undo after a change from outside puts nothing
/// back and says why.
#[test]
fn arrange_mode_moves_a_tile_by_the_pointer() {
    use crate::gui::harness::MouseInput::{Down, Move, Up};
    let none = Modifiers::default();
    for window in SIZES {
        let suffix = dims(window);
        let mut shell = at(&sized("screen-arrange", window), window);
        playing(&mut shell);
        shell.click("Arrange");
        assert!(arranging(&mut shell), "Arrange turns Arrange mode on");
        // Each tile shows its stand-in: the kind's view is not built.
        assert!(
            shell.bounds("party row 0 stat 0").is_none(),
            "no row of the party tile is built in Arrange"
        );
        let words = painted(&mut shell);
        assert!(
            !words.contains("Round ") && !words.contains("Next: "),
            "nor the fight's lines: {words}"
        );
        shell.capture(&format!("screen-arrange__01-idle__{suffix}"));
        let from = place_of(&mut shell, "fight").expect("the fight");
        let fight = shell.bounds("move Fight").expect("the fight's cover");
        let party = shell.bounds("move Party").expect("the party's cover");
        // Three half-heights of the fight: free rows under it.
        let row = tile(&mut shell, "Fight").size.height / 2.0;
        // Over free cells (below the fight: the Lookup tile is beside it): the outline in the
        // accent.
        shell.mouse(Down, fight.center(), none);
        let free = gpui::point(fight.center().x, fight.center().y + row * 3.0);
        shell.mouse(Move, free, none);
        assert!(
            shell.bounds("drag outline").is_some(),
            "the outline over free cells"
        );
        shell.capture(&format!("screen-arrange__02-drag-free__{suffix}"));
        // Over the party: `Taken`, and a release there puts the tile back.
        shell.mouse(Move, party.center(), none);
        assert!(
            shell.bounds("drag outline taken").is_some(),
            "the outline says Taken over another tile"
        );
        shell.capture(&format!("screen-arrange__03-drag-taken__{suffix}"));
        shell.mouse(Up, party.center(), none);
        assert_eq!(
            place_of(&mut shell, "fight"),
            Some(from),
            "a release over taken cells puts the tile back"
        );
        // The corner handle: the outline shows the span the tile reaches (down: the Lookup tile
        // is beside it); Escape drops it.
        let handle = shell.bounds("resize Fight").expect("the fight's handle");
        let taller = gpui::point(handle.center().x, handle.center().y + row * 2.0);
        shell.mouse(Down, handle.center(), none);
        shell.mouse(Move, taller, none);
        assert!(
            shell.bounds("drag outline").is_some(),
            "the outline of the new span"
        );
        shell.capture(&format!("screen-arrange__06-resize__{suffix}"));
        shell.press("escape");
        shell.mouse(Up, taller, none);
        assert!(
            arranging(&mut shell) && shell.bounds("drag outline").is_none(),
            "Escape drops the resize, and Arrange stays"
        );
        assert_eq!(place_of(&mut shell, "fight"), Some(from), "with no write");
        // Over free cells, a release moves it.
        shell.mouse(Down, fight.center(), none);
        shell.mouse(Move, free, none);
        shell.mouse(Up, free, none);
        let moved = place_of(&mut shell, "fight").expect("the fight");
        assert!(
            moved.col() == from.col() && moved.row() > from.row(),
            "a release over free cells moves the tile: {from:?} to {moved:?}"
        );
        assert!(
            painted(&mut shell).contains("Moved “Fight”."),
            "the move's result is in the page's footer"
        );
        shell.capture(&format!("screen-arrange__04-undo-line__{suffix}"));
        let path = shell.read(|root| root.app.screen.path().unwrap());
        let written = fs::read(&path).expect("the first act wrote the file");
        if window == SIZES[1] {
            shell.click("Undo move “Fight”");
            assert_eq!(
                place_of(&mut shell, "fight"),
                Some(from),
                "Undo puts the tile back"
            );
            assert!(!path.exists(), "and the file's bytes from before: no file");
            continue;
        }
        // A change from outside before the press: Undo puts nothing back and says why. (One
        // update, so the page's one-second look cannot read the change first.)
        let outside = String::from_utf8(written)
            .unwrap()
            .replace("Table", "Night");
        shell.update(|root, _, cx| {
            fs::write(&path, &outside).unwrap();
            use crate::design::outcome::{Messages, PaneFrame};
            let frame = PaneFrame::new();
            let mut messages = Messages::new();
            root.app.screen.footer(
                &frame,
                &mut messages,
                &crate::screen::Footer::Page,
                |_, _| false,
                crate::screen::FooterAct::Undo,
            );
            let ticket = messages
                .into_plain()
                .iter()
                .find_map(|line| line.press_undo())
                .and_then(|press| press.ticket)
                .expect("the move's Undo");
            let _ = root.app.screen.undo(ticket);
            cx.notify();
        });
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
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
        let fight = shell.bounds("move Fight").expect("the fight's cover");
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
        shell.click("Add grid");
        shell.press("ctrl-1");
        shell.mouse(Down, fight.center(), none);
        shell.mouse(Move, elsewhere, none);
        assert!(shell.bounds("drag outline").is_some(), "a drag in progress");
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
        let remove = shell.bounds("Remove “Fight”").expect("the fight's Remove");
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

/// The left button down (`down`) or up at `at`, as one platform event.
fn button(down: bool, at: gpui::Point<Pixels>) -> Batched {
    let (button, modifiers) = (gpui::MouseButton::Left, Modifiers::default());
    Batched::Input(if down {
        PlatformInput::MouseDown(gpui::MouseDownEvent {
            button,
            position: at,
            modifiers,
            click_count: 1,
            first_mouse: false,
        })
    } else {
        PlatformInput::MouseUp(gpui::MouseUpEvent {
            button,
            position: at,
            modifiers,
            click_count: 1,
        })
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
    let party = place_of(&mut shell, "party").expect("the party");
    shell.press("alt-1");
    shell.press("down");
    let now = place_of(&mut shell, "party").expect("the party");
    assert_eq!(now.row(), party.row() + 1, "Down moves the tile a cell");
    shell.press("right");
    assert_eq!(
        place_of(&mut shell, "party"),
        Some(now),
        "a move onto the fight's cells does nothing"
    );
    shell.press("up");
    shell.press("up");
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
        "a span onto the fight's cells does nothing"
    );
    for _ in 0..5 {
        shell.press("shift-left");
    }
    assert_eq!(
        place_of(&mut shell, "party").map(|place| place.span().cols),
        Some(2),
        "Shift+Left stops at the kind's least span"
    );
    shell.press("delete");
    assert_eq!(
        place_of(&mut shell, "party"),
        None,
        "Delete removes the tile"
    );
    assert!(painted(&mut shell).contains("Removed “Party”."));
    // A write over a change from outside keeps it and says so (one update: the page's look
    // cannot read the change first).
    let path = shell.read(|root| root.app.screen.path().unwrap());
    let outside = fs::read_to_string(&path).unwrap().replace("Table", "Night");
    shell.update(|root, _, cx| {
        fs::write(&path, &outside).unwrap();
        let Some(crate::screen::View::Grid(shown)) = super::view(root) else {
            panic!("a grid");
        };
        let held = root.app.screen.hold(shown.grid_key()).expect("the grid");
        let _ = root
            .app
            .screen
            .commit(held, crate::screen::OnGrid::Rename("Dawn".into()));
        cx.notify();
    });
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        outside,
        "the outside change stays"
    );
    assert!(
        painted(&mut shell)
            .contains("DM screen.json changed outside Splat. Your last change was not saved."),
        "the page says the change was not saved"
    );
    shell.capture("screen-arrange-keys__01-conflict__1920x1080");
    // The file turns unreadable just before an act: the page shows the file's fault, and the
    // answer to the act is still in the page's result area.
    shell.update(|root, _, cx| {
        fs::write(&path, "{ broken").unwrap();
        let Some(crate::screen::View::Grid(shown)) = super::view(root) else {
            panic!("a grid");
        };
        let held = root
            .app
            .screen
            .hold(shown.screen_key())
            .expect("the screen");
        let _ = root.app.screen.commit(
            held,
            crate::screen::OnScreen::AddGrid(crate::screen::GridId("later".into())),
        );
        cx.notify();
    });
    let words = painted(&mut shell);
    assert!(
        words.contains("Splat cannot read line 1 of DM screen.json.")
            && words
                .contains("DM screen.json changed outside Splat. Your last change was not saved."),
        "the answer shows beside the file's fault: {words}"
    );
    shell.capture("screen-arrange-keys__02-unreadable-answer__1920x1080");
    shell.outside_change(outside.as_bytes());
    shell.press("escape");
    assert!(!arranging(&mut shell), "Escape ends Arrange mode");
    shell.click("Arrange");
    shell.press("enter");
    assert!(!arranging(&mut shell), "Enter ends Arrange mode");
}

/// Arrange mode's band: grids as tabs, `Add grid`, `Rename` and `Remove grid` (never the last),
/// `Add tile` (a new tile at the first free place of its default span) and `Row height` (in
/// steps of 4, kept for this computer); `Arrange` waits while the grid is stacked, and a grid
/// that becomes stacked ends Arrange mode.
#[test]
fn arrange_mode_grids_tiles_and_row_height() {
    let mut shell = at("screen-arrange-band", SIZES[1]);
    playing(&mut shell);
    shell.click("Arrange");
    shell.click("Add grid");
    assert_eq!(grid_shown(&mut shell), "Grid 2", "a new grid is shown");
    shell.click("Add tile");
    shell.click("Party");
    let added = shell.read(|root| {
        root.app.screen.screen().unwrap().grids()[1]
            .tiles()
            .iter()
            .map(|tile| (tile.kind.title(), tile.place.col(), tile.place.row()))
            .collect::<Vec<_>>()
    });
    assert_eq!(
        added,
        [("Party".to_owned(), 0, 0)],
        "at the first free place"
    );
    shell.click("More for grid “Grid 2”");
    shell.click("Rename");
    shell.type_text(" ");
    shell.press("enter");
    assert!(
        shell.bounds("screen-rename-name").is_some()
            || painted(&mut shell).contains("Give it a name."),
        "a blank name is refused, and the dialog stays open"
    );
    assert!(
        painted(&mut shell).contains("Give it a name."),
        "and says why"
    );
    shell.capture("screen-arrange-band__02-rename-refused__1920x1080");
    assert_eq!(grid_shown(&mut shell), "Grid 2", "nothing was written");
    shell.press("backspace");
    shell.type_text("Table");
    shell.press("enter");
    assert_eq!(grid_shown(&mut shell), "Table", "the grid is renamed");
    // Two grids of one name are two tabs, each by its grid's id.
    let ids = shell.read(|root| {
        root.app
            .screen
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
    shell.click("More for grid “Table”");
    shell.click("Remove grid");
    assert_eq!(
        shell.read(|root| root.app.screen.screen().unwrap().grids().len()),
        1,
        "the grid is removed"
    );
    assert_eq!(grid_shown(&mut shell), "Table");
    let before = tile(&mut shell, "Party").size.height;
    shell.click("Increase Row height");
    assert_eq!(
        shell.read(|root| root.app.screen_kept.row_height),
        Some(76),
        "a step of 4, kept for this computer"
    );
    // A typed height is taken whole, fitted to the step.
    shell.click("id:screen-row-height-well");
    shell.press("ctrl-a");
    shell.type_text("118");
    shell.press("enter");
    assert_eq!(
        shell.read(|root| root.app.screen_kept.row_height),
        Some(120),
        "118 typed is 120, not one step"
    );
    assert!(
        tile(&mut shell, "Party").size.height > before,
        "the rows are taller"
    );
    shell.click("Done");
    // Stacked (Lookup beside a half-screen window): a grid that becomes stacked ends Arrange
    // mode, and Arrange waits while it is.
    let mut narrow = at("screen-arrange-stacked", SIZES[0]);
    playing(&mut narrow);
    narrow.click("Arrange");
    assert!(arranging(&mut narrow));
    // The band at the narrowest size, with two grids, and its `Add tile` menu.
    narrow.click("Add grid");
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
    narrow.capture("screen-arrange-band__05-empty-grid__960x1080");
    narrow.click("Arrange this grid");
    assert!(
        arranging(&mut narrow),
        "the empty grid's Arrange opens Arrange"
    );
    // The rename dialog open, words typed: a grid that stacks ends Arrange mode, and the form
    // goes with it, its words not written (not even by its Enter).
    narrow.click("More for grid “Grid 2”");
    narrow.click("Rename");
    narrow.type_text("Lost");
    narrow.update(|root, _, _| root.app.toggle_lookup());
    assert!(!arranging(&mut narrow), "a stacked grid ends Arrange mode");
    narrow.press("enter");
    assert!(
        narrow.bounds("screen-rename-name").is_none(),
        "the rename dialog went with Arrange"
    );
    assert_eq!(
        grid_shown(&mut narrow),
        "Grid 2",
        "and its words were not written"
    );
    narrow.click("Arrange");
    assert!(
        !arranging(&mut narrow),
        "Arrange waits while the grid is stacked"
    );
    narrow.capture("screen-arrange-stacked__01-blocked__960x1080");
}

/// A stamped view value reads only while what it names is as it was made from.
#[test]
fn a_stamped_value_reads_only_while_its_stamp_holds() {
    let mut shown = super::tile::Stamped::new("pin-1".to_owned(), 2_usize);
    assert_eq!(shown.get(&"pin-1".to_owned()), Some(&2));
    assert_eq!(shown.get(&"pin-2".to_owned()), None, "another pin: empty");
    assert!(shown.get_mut(&"pin-2".to_owned()).is_none());
}

/// The rule of the tile kinds' kept state, as a source check: a kind keeps only view state in
/// its tile's state (`tiles::Kept` and each kind's `Kept`): handles that live while the tile
/// lives, caches keyed by revisions, and `Stamped` values. An index, a reference into the
/// tile's data, a result, an Undo, a draft or a message of its own does not pass.
#[test]
fn a_tile_kind_keeps_only_view_state() {
    const ALLOWED: &[&str] = &[
        "Stamped<",
        "Memo<",
        "Option<Revised<",
        "ScrollHandle",
        "UniformListScrollHandle",
        "FocusHandle",
        "Vec<FocusHandle>",
        "Option<FocusHandle>",
        "NoteHandle",
        "EditorHandle",
        "Option<NoteHandle>",
        "Option<EditorHandle>",
        // A row's own control's keyboard, by its item's identity (the encounter tile's links).
        "HashMap<ComingId, FocusHandle>",
    ];
    let folder =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/gui/pages/screen/tiles");
    let mut faults = Vec::new();
    let mut seen = 0;
    for item in std::fs::read_dir(&folder).expect("the kinds' folder") {
        let path = item.expect("a file").path();
        let text = std::fs::read_to_string(&path).expect("a kind's source");
        let Some(start) = text.find("pub(crate) struct Kept {") else {
            continue;
        };
        seen += 1;
        let body = &text[start..start + text[start..].find("\n}").expect("its end")];
        for line in body.lines().skip(1) {
            let line = line.trim();
            if line.starts_with("//") || line.is_empty() {
                continue;
            }
            let Some((_, ty)) = line.split_once(": ") else {
                continue;
            };
            let ty = ty.trim_end_matches(',');
            let kind_kept = ty.ends_with("::Kept");
            if !kind_kept && !ALLOWED.iter().any(|allowed| ty.starts_with(allowed)) {
                faults.push(format!("{}: `{line}`", path.display()));
            }
        }
    }
    assert!(seen >= 2, "the check reads the kinds' kept state");
    assert!(
        faults.is_empty(),
        "a tile kind keeps only view state (see `tile::Stamped`):\n{}",
        faults.join("\n")
    );
}
