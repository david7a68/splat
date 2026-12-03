//! The DM screen in Play: both tiles while a fight is open, the empty state, two grids with the
//! band's dots and preview, the keys of the tile contract, the stacked form, an unreadable file,
//! a change from outside, a kind that needs a newer Splat and the lenient load (`screen__*`
//! captures at 960×1080, 1920×1080 and 1920×2160).
use crate::Page;
use crate::fixtures::Seed;
use crate::gui::harness::{Batched, Shell};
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
            .find_map(|state| state.row_focus.held(window))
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
        let column = tile(&mut shell, "Fight").size.width / 3.0;
        // Over free cells: the outline in the accent.
        shell.mouse(Down, fight.center(), none);
        let free = gpui::point(fight.center().x + column * 4.0, fight.center().y);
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
        // The corner handle: the outline shows the span the tile reaches; Escape drops it.
        let handle = shell.bounds("resize Fight").expect("the fight's handle");
        let wider = gpui::point(handle.center().x + column * 2.0, handle.center().y);
        shell.mouse(Down, handle.center(), none);
        shell.mouse(Move, wider, none);
        assert!(
            shell.bounds("drag outline").is_some(),
            "the outline of the new span"
        );
        shell.capture(&format!("screen-arrange__06-resize__{suffix}"));
        shell.press("escape");
        shell.mouse(Up, wider, none);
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
        assert_eq!(
            moved.col(),
            from.col() + 4,
            "a release over free cells moves the tile"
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
        let elsewhere = gpui::point(fight.center().x, fight.center().y + column * 3.0);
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

/// The Tournament's quick actions as a quick-action tile chooses them: two from the race clock,
/// the one that asks for an amount, and one on a line of the seals.
const RACE_ACTIONS: &str = r#"[
          { "tracker": "race_clock", "label": "Enter room" },
          { "tracker": "race_clock", "label": "Cistern or Sands" },
          { "tracker": "race_clock", "label": "Fight minute" },
          { "tracker": "seals", "for": "Party", "label": "Take seal" }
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
      {{ "id": "small", "col": 10, "row": 0, "cols": 2, "rows": 2, "kind": "due" }},
      {{ "id": "none", "col": 0, "row": 3, "cols": 3, "rows": 2, "kind": "quick-actions" }}
    ] }}
  ]
}}"#
    )
}

/// The Tournament's note in play, tonight's session, and the DM screen with the trackers' tiles.
fn trackers_screen(name: &str, window: (f32, f32)) -> Shell {
    let mut shell = at(name, window);
    crate::gui::pages::trackers::tests::race_in_play(&mut shell);
    crate::gui::pages::trackers::tests::the_race_session(&mut shell);
    shell.click("DM screen");
    assert_eq!(shell.read(|root| root.app.page), Page::Screen);
    write_screen(&mut shell, &tracker_tiles());
    shell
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
    shell.read(|root| {
        let trackers = &root.app.trackers;
        trackers.state.value(&trackers.rules, "race_clock", None)
    })
}

/// The trackers' newest entries as a press made them, without what tells two presses apart
/// (ids, the session, the press's own id).
fn newest_change(shell: &mut Shell) -> Vec<(Option<String>, Option<i64>, Option<String>)> {
    shell.read(|root| {
        root.app
            .trackers
            .newest()
            .iter()
            .map(|entry| (entry.tracker.clone(), entry.add, entry.why.clone()))
            .collect()
    })
}

/// Whether the tile `id` itself holds the keyboard (not a row or a control in it).
fn tile_has_keyboard(shell: &mut Shell, id: &str) -> bool {
    shell.update(|root, window, _| {
        root.pages.screen.loaded.as_ref().is_some_and(|loaded| {
            loaded
                .tiles
                .iter()
                .any(|(key, state)| key.tile().0 == id && state.focus.is_focused(window))
        })
    })
}

/// The Due tile is one more view of the trackers' Due list: after a press that makes a notice
/// due, its rows are Trackers' notices in their order; Enter on a row is `Done` and the notice is
/// gone from Trackers; the tile's Undo brings it back in both; Delete is `Dismiss`. Its result is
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
        // The first Bell proposes a change: the crowd's favor.
        let note = campaign_file(&mut shell, "Tournament.md");
        let text = fs::read_to_string(&note).unwrap();
        let bell = "Roll each rival. Check d6 for wandering.\n";
        let at = text.find(bell).expect("the first Bell") + bell.len();
        let mut proposes = text.clone();
        proposes.insert_str(at, ">       changes:\n>       - {tracker: favor, add: 1}\n");
        shell.outside_change_of("Tournament.md", proposes.as_bytes());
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
        shell.click("id:screen-quick-table-quick-1");
        let due: Vec<String> = shell.read(|root| {
            crate::trackers::view::due_rows(&root.app.trackers)
                .into_iter()
                .map(|row| row.parts.done_name)
                .collect()
        });
        assert_eq!(due, ["Done: Bell"], "the trackers' Due list");
        assert!(
            words_in(&mut shell, "due").contains("Crowd Favor +1"),
            "the proposed change under its words: {}",
            words_in(&mut shell, "due")
        );
        for (at, name) in due.iter().enumerate() {
            assert!(
                shell
                    .bounds(&format!("id:screen-row-press-table-due-{at}"))
                    .is_some()
                    && in_tile(&mut shell, "due", name),
                "row {at} of the tile is {name}"
            );
        }
        assert!(
            shell
                .bounds(&format!("id:screen-row-press-table-due-{}", due.len()))
                .is_none(),
            "and no other row"
        );
        assert!(
            in_tile(&mut shell, "quick", "Undo: Cistern or Sands")
                && !in_tile(&mut shell, "due", "Undo: Cistern or Sands"),
            "the press's result is in the tile it was made in, not in the Due tile"
        );
        shell.capture(&format!("screen-trackers__02-notice-and-result__{suffix}"));
        // The keyboard on the Due tile's first row; Enter is `Done`.
        shell.press("alt-2 down");
        assert_eq!(row_with_keyboard(&mut shell), Some(0));
        shell.capture(&format!("screen-trackers__03-due-focused__{suffix}"));
        shell.press("enter");
        assert_eq!(
            shell.read(|root| root.app.trackers.due()),
            0,
            "Done ended it"
        );
        let undo = "Undo: Bell done";
        assert!(
            in_tile(&mut shell, "due", undo) && !in_tile(&mut shell, "quick", undo),
            "Done's result and its Undo are in the Due tile"
        );
        // Trackers beside the page: the notice is gone there too, and its footer shows the one
        // result.
        shell.press("ctrl-t");
        assert!(shell.read(|root| root.app.lookup.on_trackers()));
        assert!(
            !crate::gui::kit::probe::names()
                .iter()
                .any(|name| name.starts_with("id:trackers-due-")),
            "Trackers has no Due row"
        );
        assert_eq!(
            crate::gui::kit::probe::find_all(undo).len(),
            3,
            "the one result: in both Due tiles and on Trackers"
        );
        shell.capture(&format!("screen-trackers__04-due-result__{suffix}"));
        // The tile's Undo brings the notice back in both.
        let undo_at = crate::gui::kit::probe::find_all(undo)
            .into_iter()
            .find(|at| tile_box(&mut shell, "due").contains(&at.center()))
            .expect("the tile's Undo");
        shell.click_at(undo_at.center());
        assert_eq!(shell.read(|root| root.app.trackers.due()), 1, "Undo: back");
        assert!(
            shell.bounds("id:screen-row-press-table-due-0").is_some()
                && crate::gui::kit::probe::names()
                    .iter()
                    .any(|name| name.starts_with("id:trackers-due-") && name.ends_with("-done")),
            "in the tile and on Trackers"
        );
        shell.press("ctrl-t");
        assert!(shell.read(|root| !root.app.lookup.open), "Lookup closes");
        // Delete on the row is `Dismiss`.
        shell.press("alt-2 down delete");
        assert_eq!(shell.read(|root| root.app.trackers.due()), 0, "dismissed");
        assert!(
            in_tile(&mut shell, "due", "Undo: Bell dismissed"),
            "Dismiss's result is in the tile: {}",
            words_in(&mut shell, "due")
        );
        if window == SIZES[0] {
            // A chosen row in a tile whose body scrolls: its words on the tile's text edge, its
            // ring before the scroll lane.
            shell.click("Undo: Bell dismissed");
            for _ in 0..3 {
                shell.click("id:screen-quick-table-quick-1");
            }
            assert_eq!(shell.read(|root| root.app.trackers.due()), 4, "four Bells");
            shell.press("alt-2 down down");
            assert_eq!(row_with_keyboard(&mut shell), Some(1));
            let tile = tile_box(&mut shell, "due");
            let last = shell.bounds("id:screen-row-press-table-due-3");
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
        assert_eq!(shell.read(|root| root.app.trackers.due()), 1);
        shell.click("id:screen-row-press-table-due-0");
        assert_eq!(shell.read(|root| root.app.trackers.due()), 0, "A: Done");
        let favor = |shell: &mut Shell| {
            shell.read(|root| {
                let trackers = &root.app.trackers;
                trackers.state.value(&trackers.rules, "favor", None)
            })
        };
        // A's Done applied its proposed change.
        let after_a = favor(&mut shell);
        assert_eq!(after_a, 1, "A applied the Bell's change");
        shell.press("ctrl-t");
        shell.click("Crowd loves it");
        assert_eq!(favor(&mut shell), after_a + 1, "B: on Trackers");
        assert!(
            !in_tile(&mut shell, "due", undo),
            "while B is the newest act, the Due tile offers no Undo of A"
        );
        assert_eq!(shell.read(|root| root.app.trackers.due()), 0, "A stays");
        assert_eq!(
            crate::gui::kit::probe::find_all("Undo: Crowd loves it").len(),
            1,
            "B's result is on Trackers only: no tile offers its action"
        );
        shell.click("Undo: Crowd loves it");
        assert_eq!(favor(&mut shell), after_a, "Undo takes the newest act, B");
        assert_eq!(shell.read(|root| root.app.trackers.due()), 0, "A stays");
        assert!(
            in_tile(&mut shell, "due", undo),
            "A is the newest act again, with its Undo in the Due tile"
        );
        // Two notices, the keyboard on the second. When the first goes, the keyboard stays on
        // its notice, now the first row; when its own goes, the tile takes it.
        shell.press("ctrl-t");
        shell.click("id:screen-quick-table-quick-1");
        shell.click("id:screen-quick-table-quick-1");
        let notices = |shell: &mut Shell| {
            shell.read(|root| {
                crate::trackers::view::due_rows(&root.app.trackers)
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
        shell.update(|root, _, cx| {
            let first = crate::trackers::view::due_rows(&root.app.trackers).remove(0);
            root.app
                .trackers
                .press_done(&first.notice, &first.parts.ticks);
            cx.notify();
        });
        assert_eq!(notices(&mut shell), both[1..], "the first is done");
        assert_eq!(
            row_with_keyboard(&mut shell),
            Some(0),
            "the keyboard stayed on its notice"
        );
        shell.press("enter");
        assert!(notices(&mut shell).is_empty(), "Enter: its own is done");
        assert!(
            tile_has_keyboard(&mut shell, "due"),
            "its row is gone: the tile has the keyboard"
        );
    }
}

/// The campaign's file `name`.
fn campaign_file(shell: &mut Shell, name: &str) -> std::path::PathBuf {
    shell.read(|root| {
        root.app
            .campaigns
            .active_campaign()
            .expect("a campaign")
            .path
            .join(name)
    })
}

/// Press the target `name` in the tile `id` (two tiles can show one result).
fn click_in(shell: &mut Shell, id: &str, name: &str) {
    let tile = tile_box(shell, id);
    let at = crate::gui::kit::probe::find_all(name)
        .into_iter()
        .find(|at| tile.contains(&at.center()))
        .unwrap_or_else(|| panic!("{name:?} in the tile {id}"));
    shell.click_at(at.center());
}

/// Whether `a` comes before `b` in reading order: a line above, or on one line to its left.
fn reads_before(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
    let (a, b) = (a.center(), b.center());
    let line = px(12.0);
    a.y + line < b.y || ((a.y - b.y).abs() < line && a.x < b.x)
}

/// Where the words `words` were painted in the tile `id`.
fn words_at(shell: &mut Shell, id: &str, words: &str) -> Bounds<Pixels> {
    let tile = tile_box(shell, id);
    shell
        .texts()
        .into_iter()
        .find(|(painted, at)| painted == words && tile.contains(&at.center()))
        .map(|(_, at)| at)
        .unwrap_or_else(|| panic!("{words:?} in the tile {id}"))
}

/// The quick-action tile presses the trackers' own actions: a press and digit N make the change
/// the Trackers page's own button makes, with the trackers' result and Undo in the tile; a digit
/// typed in the amount field is the field's, and the field is the tile's alone (Trackers beside it
/// draws its button, and Trackers' blur does not close it); an action taken out of play by an
/// outside edit of the note shows as missing in its own slot while the later ones keep their
/// digits; the settings' Save writes the tile's actions in the order they were ticked, with the
/// page's Undo, and a Save after an outside change of the tile says so. Two actions with one
/// label: the tile's reference names both and presses neither, and the settings tell them apart
/// (`nth`), so a tile presses the one it names and shows that act's result only. Captures:
/// content and least span, focused with a footer line, the amount field and its refusal, a
/// missing action, the settings dialog, and the result of an act that recorded nothing.
#[test]
fn the_quick_action_tile_presses_the_trackers_actions() {
    for window in SIZES {
        let suffix = dims(window);
        let mut shell = trackers_screen(&sized("screen-quick", window), window);
        // A press in the tile, and the same action on Trackers: one change.
        shell.click("id:screen-quick-table-quick-0");
        assert_eq!(race_clock(&mut shell), 10);
        let from_tile = newest_change(&mut shell);
        assert!(
            in_tile(&mut shell, "quick", "Undo: Enter room"),
            "the result and its Undo are in the tile: {}",
            words_in(&mut shell, "quick")
        );
        click_in(&mut shell, "quick", "Undo: Enter room");
        assert_eq!(race_clock(&mut shell), 0, "the tile's Undo");
        // At the least span (2 × 1, one grid row) the buttons wrap and scroll, and the body keeps
        // its row: the footer has no room there, and the result shows in the taller tile.
        shell.click("id:screen-quick-table-narrow-0");
        assert_eq!(race_clock(&mut shell), 10);
        let narrow = tile_box(&mut shell, "narrow");
        let first = shell
            .bounds("id:screen-quick-table-narrow-0")
            .expect("its first button");
        assert!(
            narrow.contains(&first.center()),
            "the body keeps its row in the least span"
        );
        assert!(in_tile(&mut shell, "quick", "Undo: Enter room"));
        shell.capture(&format!("screen-quick__00-result-least-span__{suffix}"));
        click_in(&mut shell, "quick", "Undo: Enter room");
        assert_eq!(race_clock(&mut shell), 0, "its Undo");
        shell.press("ctrl-t");
        crate::gui::pages::trackers::tests::press_in_view(&mut shell, "Enter room");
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
        // Tab reaches the first button, which draws the focus ring; the digits stay the tile's.
        shell.press("tab");
        assert!(
            !tile_has_keyboard(&mut shell, "quick")
                && focused_tile(&mut shell).as_deref() == Some("quick"),
            "Tab moves to a button in the tile"
        );
        shell.capture(&format!("screen-quick__01-focused-result__{suffix}"));
        // Action 3 asks for an amount: its field opens in its place with the keyboard, in this
        // tile only; Trackers beside it draws its button. A digit typed there is the field's,
        // never action 2's press.
        shell.press("3");
        assert!(
            shell.read(|root| root.app.trackers.asking_open()),
            "it asks"
        );
        let fields = crate::gui::kit::probe::find_all("Fight minute words");
        assert!(
            fields.len() == 1 && tile_box(&mut shell, "quick").contains(&fields[0].center()),
            "one field, in the tile"
        );
        assert!(
            shell.bounds("id:trackers-action-race_clock--0-4").is_some(),
            "Trackers draws its button"
        );
        // Trackers' own blur closes only a field opened on Trackers.
        shell.update(|root, _, _| {
            root.app
                .trackers
                .end_asking(&crate::trackers::view::AskedIn::Trackers, false)
        });
        assert!(
            shell.read(|root| root.app.trackers.asking_open()),
            "it stays"
        );
        shell.type_text("2");
        assert_eq!(race_clock(&mut shell), 20, "the typed 2 pressed nothing");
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
            shell.read(|root| root.app.trackers.reason.is_some()),
            "and says why"
        );
        assert_eq!(
            shell.read(|root| root.app.trackers.test_typed().map(str::to_owned)),
            Some("5".to_owned()),
            "the field keeps the number"
        );
        assert_eq!(
            crate::gui::kit::probe::find_all("Fight minute words").len(),
            1,
            "in the tile"
        );
        shell.capture(&format!("screen-quick__06-amount-refused__{suffix}"));
        shell.press("escape");
        // An outside edit of the house rule note takes the second action out of play, read as
        // the app reads it: its slot names it, muted, and the later actions keep their slots and
        // digits.
        let without = text.replace(">     - label: Cistern or Sands\n>       add: 20\n", "");
        assert_ne!(without, text);
        shell.outside_change_of("Tournament.md", without.as_bytes());
        let missing = "Cistern or Sands (not in play)";
        assert!(
            shell.bounds("id:screen-quick-table-quick-1").is_none(),
            "slot 2 is not a button"
        );
        let missing_at = words_at(&mut shell, "quick", missing);
        let slot = |shell: &mut Shell, n: usize| {
            shell
                .bounds(&format!("id:screen-quick-table-quick-{n}"))
                .unwrap_or_else(|| panic!("slot {n} is a button"))
        };
        let (first, third) = (slot(&mut shell, 0), slot(&mut shell, 2));
        assert!(
            reads_before(first, missing_at) && reads_before(missing_at, third),
            "the missing action is in its own slot, the second"
        );
        let seals = |shell: &mut Shell| {
            shell.read(|root| {
                let trackers = &root.app.trackers;
                trackers
                    .state
                    .value(&trackers.rules, "seals", Some("Party"))
            })
        };
        let clock = race_clock(&mut shell);
        shell.press("alt-1 2");
        assert_eq!(race_clock(&mut shell), clock, "its digit does nothing");
        assert!(
            !shell.read(|root| root.app.trackers.asking_open()),
            "and opens nothing"
        );
        shell.press("4");
        assert_eq!(seals(&mut shell), 1, "4 is still Take seal: Party");
        shell.press("3");
        assert!(
            shell.read(|root| root.app.trackers.asking_open()),
            "3 is still Fight minute"
        );
        shell.press("escape");
        let path = shell.read(|root| root.app.screen.path().unwrap());
        let kept: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).expect("the DM screen file")).unwrap();
        let quick = kept["grids"][0]["tiles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tile| tile["id"] == "quick")
            .expect("the tile quick")
            .clone();
        assert_eq!(
            quick["actions"][1],
            serde_json::json!({ "tracker": "race_clock", "label": "Cistern or Sands" }),
            "the file keeps the reference in its slot"
        );
        shell.capture(&format!("screen-quick__03-missing__{suffix}"));
        // The settings: tick two in the tile with none, the second first; Save writes them in
        // that order, and the page's Undo puts the file back.
        shell.click("Arrange");
        shell.click("id:screen-settings-table-none");
        shell.capture(&format!("screen-quick__04-settings__{suffix}"));
        shell.click("Reach Kitchens seal · Elapsed race time");
        shell.click("Enter room · Elapsed race time");
        let before = fs::read(&path).expect("the file");
        shell.click("Save");
        let written: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let none = written["grids"][0]["tiles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tile| tile["id"] == "none")
            .unwrap()
            .clone();
        assert_eq!(
            none["actions"],
            serde_json::json!([
                { "tracker": "race_clock", "label": "Reach Kitchens seal" },
                { "tracker": "race_clock", "label": "Enter room" },
            ]),
            "the actions in the order they were ticked"
        );
        assert!(
            painted(&mut shell).contains("Changed “Quick actions”."),
            "the page's result"
        );
        shell.click("Undo change to “Quick actions”");
        assert_eq!(
            fs::read(&path).unwrap(),
            before,
            "Undo: the bytes from before"
        );
        // A Save after an outside change of the tile: the dialog stays, and says so.
        shell.click("id:screen-settings-table-none");
        shell.click("Enter room · Elapsed race time");
        write_screen(
            &mut shell,
            &tracker_tiles().replace(
                r#"{ "id": "none", "col": 0, "row": 3, "cols": 3, "rows": 2, "kind": "quick-actions" }"#,
                &format!(
                    r#"{{ "id": "none", "col": 0, "row": 3, "cols": 3, "rows": 2, "kind": "quick-actions", "actions": {RACE_ACTIONS} }}"#
                ),
            ),
        );
        shell.click("Save");
        assert!(
            painted(&mut shell)
                .contains("This tile changed in DM screen.json since you opened it."),
            "the changed tile's state"
        );
        shell.capture(&format!("screen-quick__05-settings-changed__{suffix}"));
        shell.click("Discard");
        if window != SIZES[1] {
            shell.click("Done");
            continue;
        }
        shell.click("Done");
        write_screen(&mut shell, &tracker_tiles());
        // Two actions with one label: an edit names `Cistern or Sands` (+20) `Enter room` too.
        // The tile's `Enter room` names both now: it says so, and presses neither.
        let twice = text.replace("label: Cistern or Sands", "label: Enter room");
        shell.outside_change_of("Tournament.md", twice.as_bytes());
        assert!(
            words_in(&mut shell, "quick")
                .contains("Enter room (more than one action has this name)"),
            "{}",
            words_in(&mut shell, "quick")
        );
        assert!(shell.bounds("id:screen-quick-table-quick-0").is_none());
        let clock = race_clock(&mut shell);
        shell.press("alt-1 1");
        assert_eq!(race_clock(&mut shell), clock, "1 presses neither");
        // The settings tell them apart: the tile with none takes the second.
        shell.click("Arrange");
        shell.click("id:screen-settings-table-none");
        shell.capture(&format!("screen-quick__07-two-of-one-label__{suffix}"));
        shell.click("Enter room (2) · Elapsed race time");
        shell.click("Save");
        let written: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let none = written["grids"][0]["tiles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tile| tile["id"] == "none")
            .unwrap()
            .clone();
        assert_eq!(
            none["actions"],
            serde_json::json!([{ "tracker": "race_clock", "label": "Enter room", "nth": 2 }]),
            "the reference names the second"
        );
        shell.click("Done");
        shell.click("id:screen-quick-table-none-0");
        assert_eq!(race_clock(&mut shell), clock + 20, "the second: +20");
        assert!(
            in_tile(&mut shell, "none", "Undo: Enter room"),
            "its result is in the tile that pressed it"
        );
        // The first, pressed on Trackers, is not this tile's act.
        shell.press("ctrl-t");
        crate::gui::pages::trackers::tests::press_in_view(
            &mut shell,
            "id:trackers-action-race_clock--0-0",
        );
        assert_eq!(race_clock(&mut shell), clock + 30, "the first: +10");
        assert!(
            !in_tile(&mut shell, "none", "Undo: Enter room"),
            "the tile shows no result of the first"
        );
        shell.press("ctrl-t");
    }
}
