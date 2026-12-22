use super::file::{built_in, read, write};
use super::*;
use crate::design::acts;
use crate::state_context::StateContext;
use serde_json::json;
use splat_campaign::file_batch::outside;
use std::path::Path;

const LAYOUT: &str = r#"{"version":2,"grids":[{"id":"table","name":"Table","tiles":[
    {"id":"party","col":0,"row":0,"cols":4,"rows":3,"tabs":[{"id":"a","kind":"party"}]},
    {"id":"fight","col":4,"row":0,"cols":4,"rows":3,"tabs":[{"id":"b","kind":"run"}]}
]}]}"#;

fn look(screen: &mut DmScreen, folder: &Path) {
    screen.follow(Some(folder), false, true, &StateContext::new());
}

struct Desk {
    folder: tempfile::TempDir,
    screen: DmScreen,
}

impl Desk {
    fn new(text: Option<&str>) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let mut desk = Self {
            folder,
            screen: DmScreen::default(),
        };
        if let Some(text) = text {
            desk.outside(text);
        }
        look(&mut desk.screen, desk.folder.path());
        desk
    }

    fn outside(&self, text: &str) {
        outside::write(&self.folder.path().join(FILE), text).unwrap();
    }

    fn disk(&self) -> Option<String> {
        std::fs::read_to_string(self.folder.path().join(FILE)).ok()
    }

    fn key(&self, tile: &str) -> TileKey {
        TileKey {
            grid: "table".into(),
            tile: tile.into(),
        }
    }

    fn move_to(&mut self, tile: &str, col: u16, row: u32) -> Result<(), String> {
        let key = self.key(tile);
        let span = self.screen.tile(&key).unwrap().place.span;
        let to = Place::new(col, row, span).unwrap();
        self.screen.place_tile(&key, to)
    }

    fn words(&self) -> Vec<&str> {
        let acts = self.screen.acts.newest_first();
        acts.map(|act| act.words.as_str()).collect()
    }

    fn undo(&mut self, words: &str) -> Option<String> {
        let acts = &self.screen.acts;
        let act = acts.newest_first().find(|act| act.words == words);
        let id = act.expect(words).id;
        acts::undo(&mut self.screen, |screen| &mut screen.acts, id);
        let mut acts = self.screen.acts.newest_first();
        acts.find(|act| act.id == id)?.refused.clone()
    }
}

#[test]
fn each_tile_keeps_its_last_undo() {
    let mut desk = Desk::new(Some(LAYOUT));
    desk.screen.remove_tile(&desk.key("fight")).unwrap();
    desk.move_to("party", 2, 3).unwrap();
    desk.screen.add_grid().unwrap();
    let all = ["Added “Grid 2”.", "Moved “Party”.", "Removed tile “Fight”."];
    assert_eq!(desk.words(), all);
    assert_eq!(
        &read(desk.disk().unwrap().as_bytes()).unwrap(),
        desk.screen.screen().unwrap()
    );
    // A later act on the same tile takes the place of the older one.
    desk.move_to("party", 0, 6).unwrap();
    assert_eq!(desk.words(), [all[1], all[0], all[2]]);
    let held = desk.disk();
    assert!(desk.screen.rename_grid("table", " ").is_err());
    assert!(desk.move_to("party", 0, 6).is_ok(), "the same place");
    assert_eq!((desk.disk(), desk.words().len()), (held, 3));
    assert_eq!(desk.undo(all[1]), None);
    assert_eq!(desk.undo(all[2]), None);
    assert_eq!(desk.undo(all[0]), None);
    let tiles = &desk.screen.screen().unwrap().grids[0].tiles;
    let places: Vec<_> = tiles
        .iter()
        .map(|tile| (&*tile.id, tile.place.col, tile.place.row))
        .collect();
    assert_eq!(places, [("party", 2, 3), ("fight", 4, 0)]);

    // An Undo with no room says so and stays. When all is undone, the DM's own bytes are back.
    let mut desk = Desk::new(Some(LAYOUT));
    desk.screen.remove_tile(&desk.key("fight")).unwrap();
    desk.move_to("party", 4, 0).unwrap();
    let why = desk.undo(all[2]).expect("a refused Undo");
    assert!(why.starts_with("Another tile uses this space."), "{why}");
    assert_eq!(desk.undo(all[1]), None);
    assert_eq!(desk.undo(all[2]), None);
    assert_eq!(desk.disk().as_deref(), Some(LAYOUT));

    let mut desk = Desk::new(None);
    desk.screen.remove_tile(&desk.key("party")).unwrap();
    assert!(desk.disk().is_some());
    desk.undo("Removed tile “Party”.");
    assert_eq!(desk.disk(), None, "no file, as before the first act");
}

#[test]
fn a_write_keeps_a_change_from_outside() {
    let changed = LAYOUT.replace("Table", "Dawn");
    let broken = &LAYOUT[..60];
    for outside in [changed.as_str(), broken] {
        let mut desk = Desk::new(Some(LAYOUT));
        desk.move_to("party", 0, 6).unwrap();
        desk.outside(outside);
        let why = desk.move_to("party", 0, 9).unwrap_err();
        assert!(why.contains("changed outside Splat"), "{why}");
        assert_eq!(desk.disk().as_deref(), Some(outside));
        assert!(desk.words().is_empty(), "the older Undo ends");

        let mut desk = Desk::new(Some(LAYOUT));
        desk.move_to("party", 0, 6).unwrap();
        desk.outside(outside);
        desk.undo("Moved “Party”.");
        assert_eq!(desk.disk().as_deref(), Some(outside));
        assert_eq!(
            desk.words(),
            ["Nothing was put back. DM screen.json changed since."]
        );
    }

    // The system refuses a write or a read: nothing changes and the Undo works later.
    use std::os::unix::fs::PermissionsExt;
    let mut desk = Desk::new(None);
    desk.move_to("party", 0, 8).unwrap();
    let written = desk.disk();
    let file = desk.folder.path().join(FILE);
    let folder = desk.folder.path().to_owned();
    for (path, shut, open) in [(folder, 0o555, 0o755), (file, 0o000, 0o644)] {
        let mode = |mode| std::fs::set_permissions(&path, PermissionsExt::from_mode(mode));
        mode(shut).unwrap();
        let why = desk.undo("Moved “Party”.").expect("a refused Undo");
        mode(open).unwrap();
        assert!(why.contains("could not put DM screen.json back"), "{why}");
        assert_eq!(desk.disk(), written);
    }
    assert_eq!(desk.undo("Moved “Party”."), None);
    assert_eq!(desk.disk(), None);

    // Another campaign with the same bytes: the result does not go along.
    let mut desk = Desk::new(None);
    desk.screen.add_grid().unwrap();
    let other = Desk::new(desk.disk().as_deref());
    look(&mut desk.screen, other.folder.path());
    assert!(desk.words().is_empty());
}

#[test]
fn a_write_keeps_what_this_splat_does_not_know() {
    let tab = |id: &str, fields: Value| {
        let mut tab = json!({ "id": id });
        let fields = fields.as_object().unwrap().clone();
        tab.as_object_mut().unwrap().extend(fields);
        tab
    };
    let unknown = [
        json!({ "kind": "dice_tray", "faces": [6, 20], "shown": null }),
        json!({ "kind": "section", "heading": 3 }),
        json!({ "kind": "entry", "pin": 3 }),
        json!({ "kind": "quick-actions", "actions": [{ "tracker": 3 }] }),
        json!({ "kind": "lookup", "note": 1 }),
    ];
    let known = [
        json!({ "kind": "lookup" }),
        json!({ "kind": "party", "later": 1 }),
        json!({ "kind": "section", "heading": "NPCs", "later": [2] }),
        json!({ "kind": "section", "heading": "Trips", "note": "World/Gate.md" }),
        json!({ "kind": "entry", "pin": { "entry": "srd:creature/goblin", "name": "Goblin", "later": 3 } }),
        json!({ "kind": "quick-actions", "actions": [
            { "tracker": "seals", "for": "Ash", "label": "Take seal", "does": { "add": 1 } }] }),
    ];
    let tabs = known.iter().chain(&unknown).enumerate();
    let tabs: Vec<_> = tabs
        .map(|(at, fields)| tab(&format!("t{at}"), fields.clone()))
        .collect();
    let file = json!({ "version": 2, "later": true, "grids": [
        { "id": "table", "name": "Table", "later": "grid", "tiles": [
            { "id": "a", "col": 0, "row": 0, "cols": 6, "rows": 8, "later": "tile", "tabs": tabs }] },
    ] });
    let mut desk = Desk::new(Some(&file.to_string()));
    let tile = desk.screen.tile(&desk.key("a")).unwrap();
    let (shown, kept) = tile.tabs.split_at(known.len());
    let is_unknown = |tab: &Tab| matches!(tab.kind, Kind::Unknown { .. });
    assert!(!shown.iter().any(is_unknown) && kept.iter().all(is_unknown));
    let titles: Vec<_> = tile.tabs.iter().map(|tab| tab.kind.title()).collect();
    assert_eq!(titles[3], Title::Words("Trips".into()));
    assert_eq!(titles[6], Title::Kind("Dice tray".into()));
    let summary = |at: usize| tile.tabs[at].kind.summary().unwrap();
    assert_eq!(summary(2), "This session · NPCs");
    assert_eq!(summary(3), "Gate · Trips");
    assert_eq!(summary(10), "This grid has another Lookup tile");
    desk.move_to("a", 3, 2).unwrap();
    let mut expected = file;
    expected["grids"][0]["tiles"][0]["col"] = 3.into();
    expected["grids"][0]["tiles"][0]["row"] = 2.into();
    let written: Value = serde_json::from_str(&desk.disk().unwrap()).unwrap();
    assert_eq!(written, expected);
}

#[test]
fn a_wrong_file_says_where() {
    let fault = read(b"{\n  \"version\": 2,\n  \"grids\": [ { \"id\": 3 ] }\n").unwrap_err();
    assert_eq!(fault.line, Some(3));
    assert!(
        fault.reason.contains("“3”") && !fault.reason.contains("line"),
        "{fault:?}"
    );
    let second = r#""tabs":[{"id":"b""#;
    for (from, to, reason) in [
        (r#""version":2"#, r#""version":3"#, "version 3"),
        (r#""col":4"#, r#""col":9"#, "invalid position"),
        (r#""col":4"#, r#""col":3"#, "overlaps"),
        (r#""rows":3"#, r#""rows":1"#, "too small"),
        (r#""id":"fight""#, r#""id":"party""#, "same ID"),
        (r#""id":"table""#, r#""id":" ""#, "needs an ID"),
        (
            second,
            r#""tabs":[{"id":"b","kind":"due"},{"id":"b""#,
            "two tabs",
        ),
    ] {
        let fault = read(LAYOUT.replacen(from, to, 1).as_bytes()).unwrap_err();
        assert!(fault.reason.contains(reason), "{fault:?}");
    }
    assert!(read(br#"{ "version": 2, "grids": [] }"#).is_err());
    let screen = built_in();
    assert_eq!(read(&write(&screen)).unwrap(), screen);
}

#[test]
fn a_place_stays_on_the_grid_and_clear_of_other_tiles() {
    let span = |cols, rows| Span { cols, rows };
    let place = |col, row, cols, rows| Place::new(col, row, span(cols, rows)).unwrap();
    for (col, cols) in [(9, 4), (0, 0), (0, 13)] {
        assert!(Place::new(col, 0, span(cols, 1)).is_none());
    }
    let inside = |col, row, cols, rows| Place::inside(col, row, cols, rows, span(2, 1));
    assert_eq!(inside(11, -3, 4, 0), place(8, 0, 4, 1));
    assert_eq!(inside(0, 2, 30, 2), place(0, 2, 12, 2));
    assert_eq!(inside(5, 0, 1, 1), place(5, 0, 2, 1));

    let screen = read(LAYOUT.as_bytes()).unwrap();
    let grid = &screen.grids[0];
    assert_eq!(grid.first_free(span(4, 2)), place(8, 0, 4, 2));
    assert_eq!(grid.first_free(span(5, 2)), place(0, 3, 5, 2));
    let party = grid.tile("party").unwrap();
    for ((cols, rows), reached) in [
        ((8, 5), place(0, 0, 4, 5)),
        ((30, 1), place(0, 0, 4, 2)),
        ((-4, -4), place(0, 0, 2, 2)),
    ] {
        assert_eq!(grid.reach(party, cols, rows), reached);
    }

    // The columns keep their least width in a narrow window.
    let tiles = || vec![((), party.place)];
    let (laid, height) = lay(tiles(), 12.0 * 50.0 + 11.0 * 16.0, 72.0, 16.0);
    assert_eq!((laid[0].1.width, height), (248.0, 248.0));
    assert_eq!(
        lay(tiles(), 400.0, 72.0, 16.0),
        lay(tiles(), MIN_GRID_WIDTH, 72.0, 16.0)
    );
    assert_eq!(cell_at(70.0, 89.0, 50.0, 72.0, 16.0), (1, 1));
}
