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
        outside::write(self.folder.path().join(FILE), text).unwrap();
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
        self.move_by(By::Pointer, tile, col, row)
    }

    fn move_by(&mut self, by: By, tile: &str, col: u16, row: u32) -> Result<(), String> {
        let key = self.key(tile);
        let span = self.screen.tile(&key).unwrap().place.span;
        let to = Place::new(col, row, span).unwrap();
        self.screen.place_tile(&key, to, by)
    }

    fn words(&self) -> Vec<&str> {
        let acts = self.screen.acts.newest_first();
        acts.map(|act| act.words.as_str()).collect()
    }

    fn undo(&mut self, words: &str) -> Option<String> {
        let acts = &self.screen.acts;
        let act = acts.newest_first().find(|act| act.words == words);
        let id = act.expect(words).id;
        acts::undo(&mut self.screen, |screen| &mut screen.acts, id)
    }

    /// Ctrl+Z or Ctrl+Shift+Z: the words of the step, or why it stays.
    fn step(&mut self, redo: bool) -> Option<String> {
        let step = self.screen.acts.next(redo)?;
        let why = acts::undo(&mut self.screen, |screen| &mut screen.acts, step.id);
        Some(why.unwrap_or(step.label))
    }
}

#[test]
fn each_tile_keeps_its_last_undo() {
    let mut desk = Desk::new(Some(LAYOUT));
    desk.screen.remove_tile(&desk.key("fight")).unwrap();
    desk.move_to("party", 2, 3).unwrap();
    desk.screen.add_grid("Grid 2").unwrap();
    let all = [
        "Added “Grid 2”.",
        "Moved “Party” in Table, column 3, row 4.",
        "Removed “Fight”.",
    ];
    assert_eq!(desk.words(), all);
    assert_eq!(
        &read(desk.disk().unwrap().as_bytes()).unwrap(),
        desk.screen.screen().unwrap()
    );
    // A later act on the same tile takes the place of the older one.
    desk.move_to("party", 0, 6).unwrap();
    let again = "Moved “Party” in Table, column 1, row 7.";
    assert_eq!(desk.words(), [again, all[0], all[2]]);
    let held = desk.disk();
    assert!(desk.screen.rename_grid("table", " ").is_err());
    assert!(desk.move_to("party", 0, 6).is_ok(), "the same place");
    assert_eq!((desk.disk(), desk.words().len()), (held, 3));
    assert_eq!(desk.undo(again), None);
    assert_eq!(desk.undo(all[2]), None);
    assert_eq!(desk.undo(all[0]), None);
    let tiles = &desk.screen.screen().unwrap().grids[0].tiles;
    let places: Vec<_> = tiles
        .iter()
        .map(|tile| (&*tile.id, tile.place.col, tile.place.row))
        .collect();
    assert_eq!(places, [("party", 2, 3), ("fight", 4, 0)]);
    // The history ends when the campaign changes. The return does not bring it back.
    desk.move_to("party", 0, 6).unwrap();
    assert_eq!(desk.words(), [again]);
    let other = tempfile::tempdir().unwrap();
    for root in [other.path(), desk.folder.path()] {
        look(&mut desk.screen, root);
        assert!(desk.screen.acts.is_empty());
    }

    // An Undo with no room says so and stays. When all is undone, the DM's own bytes are back.
    let mut desk = Desk::new(Some(LAYOUT));
    desk.screen.remove_tile(&desk.key("fight")).unwrap();
    desk.move_to("party", 4, 0).unwrap();
    let why = desk.undo(all[2]).expect("a refused Undo");
    assert!(why.starts_with("Another tile uses this space."), "{why}");
    assert_eq!(desk.undo("Moved “Party” in Table, column 5, row 1."), None);
    assert_eq!(desk.undo(all[2]), None);
    assert_eq!(desk.disk().as_deref(), Some(LAYOUT));
    // The DM frees the space, and Ctrl+Z tries the refused step before the move that freed it.
    desk.screen.remove_tile(&desk.key("fight")).unwrap();
    desk.move_to("party", 4, 0).unwrap();
    desk.undo(all[2]).expect("a refused Undo");
    desk.move_to("party", 2, 0).unwrap();
    desk.move_to("party", 0, 6).unwrap();
    for (redo, words) in [(false, all[2]), (true, all[2]), (false, again)] {
        assert_eq!(desk.step(redo).as_deref(), Some(words));
    }
    // Two refused steps go back in their order, the newest first.
    let wide =
        r#"{"id":"due","col":0,"row":6,"cols":8,"rows":3,"tabs":[{"id":"c","kind":"due"}]},"#;
    let third = LAYOUT.replace(r#"{"id":"party""#, &format!(r#"{wide}{{"id":"party""#));
    let mut desk = Desk::new(Some(&third));
    desk.screen.remove_tile(&desk.key("party")).unwrap();
    desk.screen.remove_tile(&desk.key("fight")).unwrap();
    desk.move_to("due", 0, 0).unwrap();
    let gone = ["Removed “Fight”.", "Removed “Party”."];
    for words in gone {
        desk.undo(words).expect("a refused Undo");
    }
    desk.move_to("due", 0, 9).unwrap();
    for words in gone {
        assert_eq!(desk.step(false).as_deref(), Some(words));
    }

    // A run of arrow keys frees the space with its first key and goes on.
    let taken = || {
        let mut desk = Desk::new(Some(LAYOUT));
        desk.screen.remove_tile(&desk.key("fight")).unwrap();
        desk.move_to("party", 4, 0).unwrap();
        desk.undo(all[2]).expect("a refused Undo");
        desk
    };
    let mut desk = taken();
    for row in 3..6 {
        desk.move_by(By::Arrow, "party", 4, row).unwrap();
    }
    let run = "Moved “Party” in Table, column 5, row 6.";
    assert_eq!(desk.words()[0], run);
    for (redo, words) in [(false, all[2]), (true, all[2]), (false, run)] {
        assert_eq!(desk.step(redo).as_deref(), Some(words));
    }
    // The run comes back to the space: the refused step waits again.
    let mut desk = taken();
    for row in [1, 2, 3, 2, 1, 0] {
        desk.move_by(By::Arrow, "party", 4, row).unwrap();
    }
    let into = "Moved “Party” in Table, column 5, row 1.";
    for words in [into, all[2]] {
        assert_eq!(desk.step(false).as_deref(), Some(words));
    }
    assert_eq!(desk.disk().as_deref(), Some(LAYOUT));
    // So does a Redo that fills the space again.
    let mut desk = taken();
    for (redo, words) in [(false, into), (true, into), (false, into), (false, all[2])] {
        assert_eq!(desk.step(redo).as_deref(), Some(words));
    }
    assert_eq!(desk.disk().as_deref(), Some(LAYOUT));
    // Fight is back in the space, so both moves refuse. Without it they go back in their order.
    let mut desk = taken();
    desk.move_to("party", 0, 6).unwrap();
    assert_eq!(desk.step(false).as_deref(), Some(all[2]));
    for why in ["Another tile uses this space.", "Nothing was put back."] {
        let said = desk.step(false).unwrap();
        assert!(said.starts_with(why), "{said}");
    }
    for (redo, words) in [
        (true, all[2]),
        (false, again),
        (false, into),
        (false, all[2]),
    ] {
        assert_eq!(desk.step(redo).as_deref(), Some(words));
    }
    assert_eq!(desk.disk().as_deref(), Some(LAYOUT));
    // The last grid stays until there is another one.
    let mut desk = Desk::new(Some(LAYOUT));
    desk.screen.add_grid("Grid 2").unwrap();
    desk.screen.remove_grid("table").unwrap();
    let why = desk.undo(all[0]).expect("a refused Undo");
    assert!(why.starts_with("The DM screen needs one grid."), "{why}");
    desk.screen.add_grid("Grid 3").unwrap();
    assert_eq!(desk.step(false).as_deref(), Some(all[0]));

    let mut desk = Desk::new(None);
    desk.screen.remove_tile(&desk.key("party")).unwrap();
    assert!(desk.disk().is_some());
    desk.undo("Removed “Party”.");
    assert_eq!(desk.disk(), None, "no file, as before the first act");
}

/// The layout with these empty grids after `Table`.
fn with_grids(ids: &[&str]) -> String {
    let mut file: Value = serde_json::from_str(LAYOUT).unwrap();
    let grids = file["grids"].as_array_mut().unwrap();
    grids.extend(
        ids.iter()
            .map(|id| json!({ "id": id, "name": id, "tiles": [] })),
    );
    file.to_string()
}

/// A tile on its way to another grid is one step over two grids, there and back.
#[test]
fn a_tile_goes_to_another_grid_in_one_step() {
    let grids = |desk: &Desk| {
        let grids = desk.screen.screen().unwrap().grids.iter();
        let tiles = grids.map(|grid| {
            let tiles = grid.tiles.iter();
            let tiles = tiles.map(|tile| (tile.title(), tile.place.col, tile.place.row));
            tiles.collect::<Vec<_>>()
        });
        tiles.collect::<Vec<_>>()
    };
    let tile = |title: &str, col, row| (title.to_owned(), col, row);
    let file = with_grids(&["Notes"]);
    let mut desk = Desk::new(Some(&file));
    let start = grids(&desk);

    // The same cells are free there.
    desk.move_to("fight", 8, 0).unwrap();
    let sent = desk
        .screen
        .send_tile(&desk.key("fight"), "Notes", std::iter::empty())
        .unwrap();
    let words = "Moved “Fight” to Notes, column 9, row 1.";
    assert_eq!(desk.words(), [words], "the older result of the tile ends");
    assert_eq!((&*sent.grid, &*sent.tile), ("Notes", "fight"));
    let there = [vec![tile("Party", 0, 0)], vec![tile("Fight", 8, 0)]];
    assert_eq!(grids(&desk), there);
    assert_eq!(desk.step(false).as_deref(), Some(words));
    let turned = desk.screen.turned.take().unwrap();
    assert_eq!(
        (&*turned.grid, turned.tiles),
        ("table", vec!["fight".into()])
    );
    assert!(grids(&desk)[1].is_empty());
    desk.step(true);
    let turned = desk.screen.turned.take().unwrap();
    assert_eq!(
        (&*turned.grid, turned.tiles),
        ("Notes", vec!["fight".into()])
    );
    assert_eq!(grids(&desk), there);
    // A later change of either grid stays.
    let party = desk.key("party");
    desk.screen.rename_grid("Notes", "Quay").unwrap();
    desk.move_to("party", 0, 4).unwrap();
    assert_eq!(desk.undo(words), None);
    let back = vec![tile("Party", 0, 4), tile("Fight", 8, 0)];
    assert_eq!(grids(&desk), [back, vec![]]);
    for _ in 0..3 {
        desk.step(false);
    }
    assert_eq!(grids(&desk), start);
    assert_eq!(desk.disk(), Some(file));

    // The cells are taken in a copy, and the copy has a tile of the same id.
    let copy = desk.screen.copy_grid("table").unwrap();
    let sent = desk
        .screen
        .send_tile(&party, &copy, std::iter::empty())
        .unwrap();
    assert_ne!(sent.tile, "party");
    let words = "Moved “Party” to Table copy, column 9, row 1.";
    assert_eq!(desk.words()[0], words);
    let mut all = start[0].clone();
    all.push(tile("Party", 8, 0));
    let here = vec![tile("Fight", 4, 0)];
    assert_eq!(grids(&desk), [here, vec![], all.clone()]);
    // No cells of its size are free, so it goes under the others.
    desk.screen
        .send_tile(&desk.key("fight"), &copy, std::iter::empty())
        .unwrap();
    all.push(tile("Fight", 0, 3));
    assert_eq!(grids(&desk), [vec![], vec![], all]);
    desk.step(false);
    // Another tile took the cells: the way back says so and waits.
    let fight = desk.key("fight");
    let to = Place::new(0, 0, Span { cols: 4, rows: 3 }).unwrap();
    desk.screen.place_tile(&fight, to, By::Pointer).unwrap();
    desk.screen.moved.clear();
    let why = desk.undo(words).expect("a refused Undo");
    assert!(why.starts_with("Another tile uses this space."), "{why}");
    assert!(
        desk.screen.moved.is_empty(),
        "a refused Undo moved no drafts"
    );

    // Two identical sets of tabs, moved in the opposite order from their grids.
    let mut desk = Desk::new(Some(&with_grids(&["a", "b"])));
    front(&mut desk, true);
    let copy = desk.screen.copy_grid("table").unwrap();
    let other = TileKey {
        grid: copy,
        tile: party.tile.clone(),
    };
    desk.screen.arrange(true);
    let a = desk
        .screen
        .send_tile(&other, "a", std::iter::empty())
        .unwrap();
    let b = desk
        .screen
        .send_tile(&party, "b", std::iter::empty())
        .unwrap();
    let expected = [(a, other), (b, party)];
    desk.screen.moved.clear();
    desk.screen.put_layout_back().unwrap();
    let check_reset = |desk: &mut Desk| {
        let mut moves = std::mem::take(&mut desk.screen.moved);
        moves.sort();
        assert_eq!(moves, expected, "each copy goes to its own grid");
    };
    check_reset(&mut desk);
    desk.step(false).unwrap();
    let mut moves = std::mem::take(&mut desk.screen.moved);
    moves.sort_by_key(|(_, key)| key.clone());
    assert_eq!(moves, expected.clone().map(|(from, to)| (to, from)));
    desk.step(true).unwrap();
    check_reset(&mut desk);

    // Each grid has one Lookup.
    let lookup = |screen: &mut DmScreen| {
        let place = Place::new(8, 0, Kind::Lookup.spec().least).unwrap();
        let tab = Tab::new("l", Kind::Lookup);
        let tile = Tile::new("lookup", place, vec![tab]);
        screen.add("table", New::Tile { tile, beside: None }, None)
    };
    let mut desk = Desk::new(Some(&with_grids(&["Notes"])));
    lookup(&mut desk.screen).unwrap();
    let key = desk.key("lookup");
    desk.screen
        .send_tile(&key, "Notes", std::iter::empty())
        .unwrap();
    lookup(&mut desk.screen).unwrap();
    let held = desk.disk();
    let why = desk
        .screen
        .send_tile(&key, "Notes", std::iter::empty())
        .unwrap_err();
    assert_eq!(why, "This grid already has Lookup.");
    assert_eq!(desk.disk(), held);
}

/// The page shows the screen, or another page is in front of it.
fn front(desk: &mut Desk, shown: bool) {
    let folder = desk.folder.path().to_owned();
    let ctx = StateContext::new();
    desk.screen.follow(Some(&folder), shown, true, &ctx);
}

/// Each step of a visit to Arrange goes back in order, to the bytes at its start, and forward
/// again. The way back in one press is a step too.
#[test]
fn a_visit_to_arrange_is_one_history() {
    let file = with_grids(&["b", "c"]);
    let mut desk = Desk::new(Some(&file));
    front(&mut desk, true);
    desk.screen.arrange(true);
    assert_eq!(desk.screen.layout_waits(), Some("The layout is as it was."));
    let party = desk.key("party");
    let arrow = |desk: &mut Desk, row, rows| {
        let span = Span { cols: 4, rows };
        let to = Place::new(0, row, span).unwrap();
        desk.screen.place_tile(&party, to, By::Arrow).unwrap();
    };
    let layout = |desk: &Desk| desk.screen.screen().unwrap().clone();
    let mut layouts = vec![layout(&desk)];
    let mut kept = |desk: &Desk| layouts.push(layout(desk));
    desk.screen.remove_tile(&desk.key("fight")).unwrap();
    kept(&desk);
    for row in [1, 2, 3] {
        arrow(&mut desk, row, 3);
    }
    kept(&desk);
    for rows in [4, 5] {
        arrow(&mut desk, 3, rows);
    }
    kept(&desk);
    desk.move_to("party", 6, 0).unwrap();
    kept(&desk);
    let second = desk.screen.add_grid("Shop").unwrap();
    kept(&desk);
    desk.screen.rename_grid(&second, "Market").unwrap();
    kept(&desk);
    desk.screen.move_grid(&second, false).unwrap();
    kept(&desk);
    for _ in 0..2 {
        desk.screen.move_grid("b", true).unwrap();
        kept(&desk);
    }
    desk.screen.remove_grid("b").unwrap();
    kept(&desk);
    desk.screen.remove_grid("table").unwrap();
    kept(&desk);

    let end = layouts.len() - 1;
    for visit in 0..3 {
        // The last time, the way back in one press comes before the steps.
        if visit == 2 {
            assert_eq!(desk.screen.layout_waits(), None);
            desk.screen.put_layout_back().unwrap();
            assert_eq!(desk.disk().as_deref(), Some(&*file));
            assert_eq!(desk.words(), ["Put back the layout."]);
            assert_eq!(desk.step(false).as_deref(), Some("Put back the layout."));
            assert_eq!(layout(&desk), layouts[end]);
        }
        for at in (0..end).rev() {
            desk.step(false).expect("a step back");
            assert_eq!(layout(&desk), layouts[at], "back to {at}");
        }
        assert_eq!(desk.step(false), None, "nothing before the start");
        assert_eq!(desk.disk().as_deref(), Some(&*file), "the DM's own bytes");
        for (at, then) in layouts.iter().enumerate().skip(1) {
            desk.step(true).expect("a step forward");
            assert_eq!(layout(&desk), *then, "forward to {at}");
        }
    }
    assert_eq!(desk.step(true).as_deref(), Some("Put back the layout."));
    assert_eq!(desk.disk().as_deref(), Some(&*file));
}

#[test]
fn a_run_of_arrows_is_one_step() {
    let mut desk = Desk::new(Some(LAYOUT));
    let party = desk.key("party");
    let arrow = |desk: &mut Desk, row| {
        let to = Place::new(0, row, Span { cols: 4, rows: 3 }).unwrap();
        desk.screen.place_tile(&party, to, By::Arrow).unwrap();
        desk.words().len()
    };
    // A run that ends where it began leaves no step.
    assert_eq!([1, 2, 1, 0].map(|row| arrow(&mut desk, row)), [1, 1, 1, 0]);
    assert_eq!(desk.disk().as_deref(), Some(LAYOUT));
    assert_eq!(desk.step(false), None);
    // Another act ends the run, on this page or on another one. So does an Undo.
    arrow(&mut desk, 1);
    desk.move_to("fight", 8, 0).unwrap();
    arrow(&mut desk, 2);
    crate::design::ResultOrder::step(crate::design::HasUndo::No("a roll"));
    arrow(&mut desk, 3);
    let row = |desk: &Desk| desk.screen.tile(&desk.key("party")).unwrap().place.row;
    desk.step(false).unwrap();
    assert_eq!(row(&desk), 2);
    arrow(&mut desk, 5);
    for (steps, at) in [(1, 2), (1, 1), (2, 0)] {
        (0..steps).for_each(|_| drop(desk.step(false).unwrap()));
        assert_eq!(row(&desk), at);
    }
}

/// A pin from another page, or a change of the file, came between: the layout does not go back as
/// a whole, and a step from before the change of the file says why it stays.
#[test]
fn a_change_from_another_path_stops_the_way_back() {
    let mut desk = Desk::new(Some(LAYOUT));
    front(&mut desk, true);
    desk.screen.arrange(true);
    desk.move_to("party", 0, 6).unwrap();
    front(&mut desk, false);
    let pin = New::tab("fight", Kind::Due);
    desk.screen.add("table", pin, None).unwrap();
    front(&mut desk, true);
    let held = desk.disk();
    let why = desk.screen.layout_waits().expect("why it waits");
    assert!(why.contains("changed outside Arrange"), "{why}");
    assert!(!why.contains("Ctrl+Z"), "the key can refuse: {why}");
    assert_eq!(desk.screen.put_layout_back(), Err(why.to_owned()));
    assert_eq!(desk.disk(), held, "the pin stays");
    desk.step(false).expect("the pin goes first");
    assert_eq!(desk.screen.layout_waits(), None);
    desk.step(true).expect("the pin again");
    assert!(desk.screen.layout_waits().is_some());
    // A step on top of the pin does not bring the pin into the visit.
    let tiles = &desk.screen.screen().unwrap().grids[0].tiles;
    let pinned = tiles.last().unwrap().id.clone();
    desk.move_to(&pinned, 0, 20).unwrap();
    for redo in [None, Some(false), Some(true), Some(false)] {
        if let Some(redo) = redo {
            desk.step(redo).unwrap();
        }
        assert!(desk.screen.layout_waits().is_some(), "{redo:?}");
    }
    desk.step(false).unwrap();
    assert_eq!(desk.screen.layout_waits(), None);
    desk.step(false).unwrap();
    assert_eq!(desk.disk().as_deref(), Some(LAYOUT));

    desk.move_to("party", 0, 6).unwrap();
    let outside = LAYOUT.replace("Table", "Dawn");
    desk.outside(&outside);
    front(&mut desk, true);
    assert!(desk.words().is_empty(), "no result of the old file");
    assert!(desk.screen.layout_waits().is_some());
    desk.move_to("fight", 8, 0).unwrap();
    assert_eq!(
        desk.step(false).as_deref(),
        Some("Moved “Fight” in Dawn, column 9, row 1.")
    );
    let why = "Nothing was put back. DM screen.json changed since.";
    assert_eq!(desk.step(false).as_deref(), Some(why));
    assert_eq!(desk.disk().as_deref(), Some(&*outside));
    assert_eq!(desk.step(false), None);
    assert!(
        desk.step(true).is_some(),
        "the step after the change is still there"
    );
    assert_eq!(desk.screen.tile(&desk.key("fight")).unwrap().place.col, 8);

    // An outside change can first stop either key. Keep every name removed
    // by Undo, even after dismissal. No old layout can return.
    for redo in [true, false] {
        let mut desk = Desk::new(Some(LAYOUT));
        let first = "The last night of the hunt";
        let second = "The ferryman’s promise";
        desk.screen.add_grid(first).unwrap();
        let add = desk.screen.acts.next(false).unwrap().id;
        desk.screen.add_grid(second).unwrap();
        desk.step(false).unwrap();
        let later = desk.screen.acts.next(true).unwrap().id;
        if redo {
            desk.step(false).unwrap();
            assert_eq!(desk.disk().as_deref(), Some(LAYOUT));
        }
        assert_eq!(desk.screen.acts.next(redo).unwrap().id, add);
        desk.outside(&outside);
        let refusal = desk.step(redo).unwrap();
        assert!(refusal.contains(why), "{refusal}");
        assert_eq!(desk.disk().as_deref(), Some(&*outside));
        desk.screen.acts.take_refusal().unwrap();
        assert_eq!(desk.step(false), None);
        assert_eq!(desk.step(true), None);
        assert!(desk.screen.acts.refused_redo().is_none());
        let copies = desk
            .screen
            .acts
            .copies()
            .map(|(id, _, copy, _)| (id, &**copy));
        let copies = copies.collect::<Vec<_>>();
        if redo {
            assert_eq!(copies, [(add, first), (later, second)]);
        } else {
            assert_eq!(copies, [(later, second)]);
        }
    }

    // An Undo in Arrange of a pin from another page is a step of the visit.
    for before in [true, false] {
        let mut desk = Desk::new(Some(LAYOUT));
        front(&mut desk, true);
        if !before {
            desk.screen.arrange(true);
        }
        front(&mut desk, false);
        let pin = New::tab("fight", Kind::Due);
        desk.screen.add("table", pin, None).unwrap();
        front(&mut desk, true);
        if before {
            desk.screen.arrange(true);
        }
        let start = desk.disk();
        let pinned = desk.words()[0].to_owned();
        desk.move_to("party", 0, 6).unwrap();
        assert_eq!(desk.undo(&pinned), None);
        assert_eq!(desk.screen.layout_waits(), None, "pinned before: {before}");
        // Redo of the pin and a second Undo stay in the visit that had the pin.
        if before {
            assert_eq!(desk.step(true).as_ref(), Some(&pinned));
            assert_eq!(desk.screen.layout_waits(), None, "Redo of the pin");
            assert_eq!(desk.undo(&pinned), None);
        }
        desk.screen.put_layout_back().unwrap();
        let start = if before {
            start.as_deref()
        } else {
            Some(LAYOUT)
        };
        assert_eq!(desk.disk().as_deref(), start);
    }

    // Redo in Arrange of a pin that another page made and took back is a step of the visit. An Undo
    // from another page leaves a step of the visit in it.
    let mut desk = Desk::new(Some(LAYOUT));
    front(&mut desk, false);
    let pin = New::tab("fight", Kind::Due);
    desk.screen.add("table", pin, None).unwrap();
    desk.step(false).unwrap();
    front(&mut desk, true);
    desk.screen.arrange(true);
    desk.step(true).unwrap();
    assert_eq!(desk.screen.layout_waits(), None, "Redo of the pin");
    desk.move_to("party", 0, 6).unwrap();
    front(&mut desk, false);
    desk.step(false).unwrap();
    front(&mut desk, true);
    assert_eq!(desk.screen.layout_waits(), None, "Undo from another page");
    desk.screen.put_layout_back().unwrap();
    assert_eq!(desk.disk().as_deref(), Some(LAYOUT));

    // Another program moved the tile. A run of arrow keys through its old row does not bring that
    // change into the visit.
    let mut desk = Desk::new(Some(LAYOUT));
    front(&mut desk, true);
    desk.move_to("party", 0, 4).unwrap();
    desk.screen.arrange(true);
    let own = desk.disk().unwrap();
    let program = own.replace(r#""row":4"#, r#""row":6"#);
    assert_ne!(program, own);
    desk.outside(&program);
    front(&mut desk, true);
    let party = desk.key("party");
    for row in [5, 4, 3] {
        let to = Place::new(0, row, Span { cols: 4, rows: 3 }).unwrap();
        desk.screen.place_tile(&party, to, By::Arrow).unwrap();
    }
    for redo in [None, Some(false), Some(true)] {
        if let Some(redo) = redo {
            desk.step(redo).unwrap();
        }
        let why = desk.screen.layout_waits().expect("an outside change");
        assert!(why.contains("changed outside Arrange"), "{redo:?}: {why}");
    }

    // The DM removes two pins of another page and takes that back. The pins stay outside the visit.
    for tabs in [true, false] {
        let mut desk = Desk::new(Some(LAYOUT));
        front(&mut desk, true);
        desk.screen.arrange(true);
        front(&mut desk, false);
        for (id, kind, row) in [("one", Kind::Due, 10), ("two", Kind::Rolls, 14)] {
            let tab = Tab::new(id, kind);
            let place = Place::new(0, row, Span { cols: 4, rows: 3 }).unwrap();
            let new = match tabs {
                true => New::Tab {
                    tile: "fight".into(),
                    tab,
                },
                false => New::Tile {
                    tile: Tile::new(id, place, vec![tab]),
                    beside: None,
                },
            };
            desk.screen.add("table", new, None).unwrap();
        }
        front(&mut desk, true);
        desk.move_to("party", 0, 6).unwrap();
        let held = desk.disk();
        let remove = |desk: &mut Desk, id| match tabs {
            true => drop(desk.screen.remove_tab(&desk.key("fight").with(id)).unwrap()),
            false => desk.screen.remove_tile(&desk.key(id)).unwrap(),
        };
        let outside = "The layout also changed outside Arrange. Put the tiles back yourself.";
        for id in ["one", "two"] {
            remove(&mut desk, id);
            for redo in [false, true, false] {
                desk.step(redo).unwrap();
                let why = desk.screen.layout_waits();
                assert_eq!(why, Some(outside), "{id}, tabs {tabs}, Redo {redo}");
            }
        }
        remove(&mut desk, "one");
        remove(&mut desk, "two");
        assert_eq!(desk.screen.layout_waits(), None, "both pins are away");
        for _ in 0..2 {
            desk.step(false).unwrap();
            assert_eq!(desk.screen.put_layout_back(), Err(outside.to_owned()));
        }
        assert_eq!(desk.disk(), held, "the pins stay");
    }
}

/// The same tiles in another order are the same layout.
#[test]
fn the_order_of_tiles_stops_no_undo() {
    let mut desk = Desk::new(Some(LAYOUT));
    front(&mut desk, true);
    let copy = desk.screen.copy_grid("table").unwrap();
    desk.screen.arrange(true);
    let tiles = &desk.screen.screen().unwrap().grid(&copy).unwrap().tiles;
    let tiles: Vec<_> = tiles.iter().map(|tile| tile.id.clone()).collect();
    let mut removed = Vec::new();
    for tile in tiles {
        let grid = copy.clone();
        desk.screen.remove_tile(&TileKey { grid, tile }).unwrap();
        removed.push(desk.words()[0].to_owned());
    }
    for words in &removed {
        assert_eq!(desk.undo(words), None);
    }
    assert_eq!(desk.screen.layout_waits(), Some("The layout is as it was."));
    assert_eq!(desk.step(false).as_deref(), Some("Added “Table copy”."));
}

#[test]
fn removed_grids_go_back_to_their_places() {
    for (removed, undone) in [("abc", "acb"), ("cba", "bca"), ("bac", "abc")] {
        let file = with_grids(&["a", "b", "c", "d"]);
        let mut desk = Desk::new(Some(&file));
        for id in removed.chars() {
            desk.screen.remove_grid(&id.to_string()).unwrap();
        }
        for id in undone.chars() {
            assert_eq!(desk.undo(&format!("Removed grid “{id}”.")), None);
        }
        let grids = desk.screen.screen().unwrap().grids.iter();
        let order: String = grids.skip(1).map(|grid| &*grid.id).collect();
        assert_eq!(order, "abcd", "removed {removed}, undone {undone}");
        assert_eq!(desk.disk(), Some(file));
    }

    // The move goes back while the other grid is away.
    let file = with_grids(&["a", "b", "c", "d"]);
    let mut desk = Desk::new(Some(&file));
    desk.screen.move_grid("a", true).unwrap();
    desk.screen.remove_grid("b").unwrap();
    assert_eq!(desk.undo("Moved grid “a”."), None);
    assert_eq!(desk.undo("Removed grid “b”."), None);
    assert_eq!(desk.disk().as_ref(), Some(&file));

    // The other grid was away at the move, and is back before the move goes back.
    desk.screen.remove_grid("a").unwrap();
    desk.screen.move_grid("c", false).unwrap();
    assert_eq!(desk.undo("Removed grid “a”."), None);
    assert_eq!(desk.undo("Moved grid “c”."), None);
    assert_eq!(desk.disk(), Some(file));

    // Two of one name: each result keeps the number that its grid had at the act.
    let mut desk = Desk::new(Some(&LAYOUT.replace("Table", "Grid 2")));
    let twin = desk.screen.add_grid("Grid 3").unwrap();
    desk.screen.rename_grid(&twin, "Grid 2").unwrap();
    desk.screen.remove_grid("table").unwrap();
    let words = ["Removed grid “1 · Grid 2”.", "Renamed “2 · Grid 2”."];
    assert_eq!(desk.words(), words);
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
        desk.undo("Moved “Party” in Table, column 1, row 7.");
        assert_eq!(desk.disk().as_deref(), Some(outside));
        assert_eq!(
            desk.words(),
            ["Nothing was put back. DM screen.json changed since."]
        );
    }

    // The system refuses a write or a read: nothing changes and the Undo works later.
    use std::os::unix::fs::PermissionsExt;
    let mut desk = Desk::new(Some(LAYOUT));
    desk.move_to("party", 0, 8).unwrap();
    let moved = "Moved “Party” in Table, column 1, row 9.";
    let written = desk.disk();
    let file = desk.folder.path().join(FILE);
    let folder = desk.folder.path().to_owned();
    for (path, shut, open) in [(folder, 0o555, 0o755), (file, 0o000, 0o644)] {
        let mode = |mode| std::fs::set_permissions(&path, PermissionsExt::from_mode(mode));
        mode(shut).unwrap();
        assert!(desk.move_to("party", 0, 12).is_err());
        let why = desk.undo(moved).expect("a refused Undo");
        mode(open).unwrap();
        assert!(why.contains("could not put DM screen.json back"), "{why}");
        assert_eq!(desk.disk(), written);
    }
    assert_eq!(desk.undo(moved), None);
    assert_eq!(desk.disk().as_deref(), Some(LAYOUT), "the DM's own bytes");

    // The name is no longer in the file. A refused Redo leaves the moved tile in place.
    let name = "The ferryman’s promise";
    desk.screen.rename_grid("table", name).unwrap();
    desk.move_to("party", 0, 8).unwrap();
    let (renamed, before) = (format!("Renamed “{name}”."), desk.disk());
    let config = tempfile::tempdir().unwrap();
    let history = splat_campaign::history::broken(config.path(), desk.folder.path());
    let why = desk
        .undo(&renamed)
        .expect("the history cannot keep the name");
    assert!(why.contains("history.sqlite"), "{why}");
    assert_eq!(desk.disk(), before);
    drop(history);
    assert_eq!(desk.undo(&renamed), None);
    let before = desk.disk();
    assert_eq!(desk.screen.tile(&desk.key("party")).unwrap().place.row, 8);
    let redo = desk.screen.acts.next(true).unwrap();
    let mode = |mode| std::fs::set_permissions(desk.folder.path(), PermissionsExt::from_mode(mode));
    mode(0o555).unwrap();
    let why = acts::undo(&mut desk.screen, |screen| &mut screen.acts, redo.id);
    mode(0o755).unwrap();
    assert!(why.unwrap().contains("could not put DM screen.json back"));
    assert_eq!(desk.disk(), before);
    desk.screen.acts.take_refusal().unwrap();
    let (id, _, copy, _) = desk
        .screen
        .acts
        .copies()
        .next()
        .expect("the saved grid name");
    assert_eq!((id, &**copy), (redo.id, name));

    // Another campaign with the same bytes: the result does not go along.
    let mut desk = Desk::new(None);
    desk.screen.add_grid("Grid 2").unwrap();
    let other = Desk::new(desk.disk().as_deref());
    look(&mut desk.screen, other.folder.path());
    assert!(desk.words().is_empty());
}

#[test]
fn a_refused_redo_keeps_a_future_section() {
    use std::os::unix::fs::PermissionsExt;
    let mut desk = Desk::new(Some(LAYOUT));
    let path = "World/Red Steps.md";
    let heading = "What the ferryman will ask for";
    let section = Kind::Section(Section {
        target: Target::Note(path.into()),
        heading: heading.into(),
    });
    desk.screen
        .add("table", New::tab("party", section.clone()), None)
        .unwrap();
    let key = desk.key("party");
    let added = desk.screen.tile(&key).unwrap().tabs.last().unwrap();
    assert_eq!(added.kind, section);
    let tab = key.with(&added.id);
    let initial = desk.disk();
    let changed = Kind::Section(Section {
        target: Target::ThisSession,
        heading: "Where the river leads".into(),
    });
    desk.screen.set_kind(&tab, &section, changed).unwrap();
    desk.step(false).unwrap();
    assert_eq!(desk.disk(), initial);
    let edit = desk.screen.acts.next(true).unwrap().id;
    desk.step(false).unwrap();
    assert_eq!(desk.disk().as_deref(), Some(LAYOUT));
    let add = desk.screen.acts.next(true).unwrap().id;
    let mode = |mode| std::fs::set_permissions(desk.folder.path(), PermissionsExt::from_mode(mode));
    mode(0o555).unwrap();
    let why = acts::undo(&mut desk.screen, |screen| &mut screen.acts, add);
    mode(0o755).unwrap();
    assert!(why.unwrap().contains("could not put DM screen.json back"));
    assert_eq!(desk.screen.acts.next(true).unwrap().id, edit);
    // The tab that the settings belonged to is still missing.
    assert!(acts::undo(&mut desk.screen, |screen| &mut screen.acts, edit).is_some());
    assert_eq!(desk.disk().as_deref(), Some(LAYOUT));
    desk.screen.acts.take_refusal().unwrap();
    let copies = desk
        .screen
        .acts
        .copies()
        .map(|(id, _, text, _)| (id, &**text));
    let words = format!("{path}\n{heading}");
    assert_eq!(
        copies.collect::<Vec<_>>(),
        [(add, words.as_str()), (edit, "Where the river leads")]
    );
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
        json!({ "kind": "section", "heading": "Log", "note": null }),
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
    assert_eq!(titles[3], "Trips");
    assert_eq!(titles[7], "Dice tray");
    let summary = |at: usize| tile.tabs[at].kind.summary().unwrap();
    assert_eq!(summary(2), "This session · NPCs");
    assert_eq!(summary(3), "Gate · Trips");
    assert_eq!(summary(11), "This grid has another Lookup tile");
    desk.move_to("a", 3, 2).unwrap();
    let mut expected = file;
    expected["grids"][0]["tiles"][0]["col"] = 3.into();
    expected["grids"][0]["tiles"][0]["row"] = 2.into();
    let session = &mut expected["grids"][0]["tiles"][0]["tabs"][4];
    session.as_object_mut().unwrap().remove("note");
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

/// A line moves each tile that touches it, and stops at the least size and at another tile.
#[test]
fn a_line_between_tiles_moves_them_together() {
    let mut desk = Desk::new(Some(LAYOUT));
    for (tile, col, row, cols, rows) in [("party", 0, 0, 4, 3), ("fight", 4, 0, 4, 6)] {
        let place = Place::new(col, row, Span { cols, rows }).unwrap();
        desk.screen
            .place_tile(&desk.key(tile), place, By::Pointer)
            .unwrap();
    }
    let low = Place::new(0, 3, Span { cols: 4, rows: 3 }).unwrap();
    let low = Tile::new("low".to_owned(), low, vec![Tab::new("c", Kind::Due)]);
    let new = New::Tile {
        tile: low,
        beside: None,
    };
    desk.screen.add("table", new, None).unwrap();
    let grid = desk.screen.screen().unwrap().grids[0].clone();
    let seams = grid.seams();
    assert_eq!(seams.len(), 2, "{seams:?}");
    let down = seams.iter().find(|seam| !seam.across).unwrap();
    assert_eq!((down.at, down.along.clone()), (4, 0..6));
    let cols = |to| {
        let mut places = grid.slide(down, to);
        places.sort_by_key(|(id, _)| id.clone());
        let cols = places
            .into_iter()
            .map(|(_, place)| (place.col, place.span.cols));
        cols.collect::<Vec<_>>()
    };
    assert_eq!(cols(5), [(5, 3), (0, 5), (0, 5)], "fight, low, party");
    assert_eq!(cols(4), []);
    let least = grid.tile("fight").unwrap().least().cols;
    assert_eq!(cols(12)[0], (8 - least, least), "as far as it goes");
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
    let (laid, height) = lay(tiles(), 12.0 * 50.0 + 11.0 * 16.0, 72.0);
    assert_eq!((laid[0].1.width, height), (248.0, 248.0));
    assert_eq!(
        lay(tiles(), 400.0, 72.0),
        lay(tiles(), MIN_GRID_WIDTH, 72.0)
    );
    assert_eq!(cell_at(70.0, 89.0, 50.0, 72.0), (1, 1));
}
