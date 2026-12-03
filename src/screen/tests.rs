//! The DM screen's model: the grid rule over sequences of changes, the mode's moves, the file's
//! lenient load and the built-in DM screen.
use super::file::{built_in, read};
use super::grid::Refused;
use super::state::FILE;
use super::*;
use crate::design::outcome::Verb;
use std::fs;

/// A small repeatable random source, so a sequence repeats from run to run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) % sides
    }
}

/// Every cell of `grid`, counted: a cell held by two tiles counts 2.
fn cells(grid: &Grid) -> std::collections::HashMap<(u16, u32), usize> {
    let mut cells = std::collections::HashMap::new();
    for tile in grid.tiles() {
        let place = tile.place;
        for col in place.col()..place.col() + place.span().cols {
            for row in place.row()..place.end_row() {
                *cells.entry((col, row)).or_insert(0) += 1;
            }
        }
    }
    cells
}

/// Whether `place` holds no cell of `cells` (the cells of every tile but the one that moves).
fn free_in(cells: &std::collections::HashMap<(u16, u32), usize>, place: Place) -> bool {
    (place.col()..place.col() + place.span().cols)
        .all(|col| (place.row()..place.end_row()).all(|row| !cells.contains_key(&(col, row))))
}

/// The grid's one function over long random sequences of adds, moves, resizes and removes,
/// checked against a model of cells: a change is made exactly when its cells are free (of the
/// other tiles) and its span is at least the kind's least, and an add of a Lookup tile only while
/// the grid has none; a refused change changes nothing; no two tiles ever share a cell, no place
/// leaves the 12 columns, and no grid holds two Lookup tiles.
#[test]
fn a_grid_never_holds_two_tiles_on_one_cell() {
    let kinds = [Kind::Party, Kind::Run, Kind::Lookup];
    for seed in 1..=40_u64 {
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut grid = Grid::new(GridId("g".into()), "Grid");
        let mut next = 0;
        for _ in 0..200 {
            let before = grid.clone();
            let span = Span {
                cols: 1 + dice.roll(u64::from(COLUMNS)) as u16,
                rows: 1 + dice.roll(5) as u32,
            };
            let col = dice.roll(u64::from(COLUMNS - span.cols) + 1) as u16;
            let row = dice.roll(8) as u32;
            let place = Place::new(col, row, span).expect("inside the columns");
            let ids: Vec<TileId> = grid.tiles().iter().map(|tile| tile.id.clone()).collect();
            let (change, kind, moving) = match dice.roll(3) {
                0 | 1 if !ids.is_empty() && dice.roll(2) == 0 => {
                    let id = ids[dice.roll(ids.len() as u64) as usize].clone();
                    let kind = grid.tile(&id).unwrap().kind.clone();
                    (
                        Change::Place {
                            tile: id.clone(),
                            to: place,
                        },
                        kind,
                        Some(id),
                    )
                }
                2 if !ids.is_empty() => {
                    let id = ids[dice.roll(ids.len() as u64) as usize].clone();
                    let result = grid.apply(Change::Remove(id.clone()));
                    assert_eq!(result, Ok(()));
                    assert!(grid.tile(&id).is_none(), "a removed tile is gone");
                    assert_eq!(grid.tiles().len(), before.tiles().len() - 1);
                    continue;
                }
                _ => {
                    next += 1;
                    let kind = kinds[dice.roll(kinds.len() as u64) as usize].clone();
                    let tile = Tile::new(TileId(format!("t{next}")), place, kind.clone());
                    (Change::Add(tile), kind, None)
                }
            };
            let mut others = cells(&before);
            if let Some(id) = &moving {
                let old = before.tile(id).unwrap().place;
                for col in old.col()..old.col() + old.span().cols {
                    for row in old.row()..old.end_row() {
                        others.remove(&(col, row));
                    }
                }
            }
            let least = kind.spec().least;
            let adds = moving.is_none();
            let expected = if adds && kind.is_lookup() && before.has_lookup() {
                Err(Refused::SecondLookup)
            } else if span.cols < least.cols || span.rows < least.rows {
                Err(Refused::UnderLeast)
            } else if !free_in(&others, place) {
                Err(Refused::Taken)
            } else {
                Ok(())
            };
            let result = grid.apply(change);
            assert_eq!(result, expected, "seed {seed}: {place:?}");
            if result.is_err() {
                assert_eq!(grid, before, "a refused change changes nothing");
            }
            assert!(
                cells(&grid).values().all(|count| *count == 1),
                "seed {seed}: no two tiles share a cell"
            );
            assert!(
                grid.tiles()
                    .iter()
                    .filter(|tile| tile.kind.is_lookup())
                    .count()
                    <= 1,
                "seed {seed}: at most one Lookup tile"
            );
            assert!(
                grid.tiles()
                    .iter()
                    .all(|tile| { tile.place.col() + tile.place.span().cols <= COLUMNS })
            );
        }
    }
}

/// The first free place is the first in reading order (row, then column) where the span fits,
/// and a tile's id is its own in its grid.
#[test]
fn first_free_place_is_in_reading_order() {
    let mut grid = Grid::new(GridId("g".into()), "Grid");
    let span = |cols, rows| Span { cols, rows };
    let add = |grid: &mut Grid, id: &str, place: Place| {
        grid.apply(Change::Add(Tile::new(
            TileId(id.into()),
            place,
            Kind::Party,
        )))
    };
    assert_eq!(
        grid.first_free(span(4, 3)),
        Place::new(0, 0, span(4, 3)).unwrap()
    );
    let free = grid.first_free(span(4, 3));
    add(&mut grid, "a", free).unwrap();
    let free = grid.first_free(span(6, 2));
    add(&mut grid, "b", free).unwrap();
    assert_eq!(grid.tile(&TileId("b".into())).unwrap().place.col(), 4);
    // Two columns are left on rows 0 and 1, so a 3-wide tile goes to row 2, after `a`.
    assert_eq!(
        grid.first_free(span(3, 1)),
        Place::new(4, 2, span(3, 1)).unwrap()
    );
    assert_eq!(
        grid.first_free(span(2, 2)),
        Place::new(10, 0, span(2, 2)).unwrap()
    );
    let free = grid.first_free(span(2, 1));
    assert_eq!(add(&mut grid, "a", free), Err(Refused::SameId));
    // Reading order: by row, then by column.
    add(&mut grid, "c", Place::new(10, 0, span(2, 1)).unwrap()).unwrap();
    let order: Vec<&str> = grid
        .reading_order()
        .into_iter()
        .map(|tile| tile.id.0.as_str())
        .collect();
    assert_eq!(order, ["a", "b", "c"]);
}

/// A place is never outside the 12 columns: `new` refuses one, the lenient `inside` brings it in.
#[test]
fn a_place_stays_inside_the_columns() {
    let span = |cols, rows| Span { cols, rows };
    assert!(Place::new(9, 0, span(4, 1)).is_none());
    assert!(Place::new(0, 0, span(0, 1)).is_none());
    assert!(Place::new(0, 0, span(13, 1)).is_none());
    assert!(Place::new(8, 0, span(4, 1)).is_some());
    let least = span(2, 1);
    assert_eq!(
        Place::inside(11, -3, 4, 0, least),
        Place::new(8, 0, span(4, 1)).unwrap()
    );
    assert_eq!(
        Place::inside(0, 2, 30, 2, least),
        Place::new(0, 2, span(12, 2)).unwrap()
    );
    assert_eq!(
        Place::inside(5, 0, 1, 1, least),
        Place::new(5, 0, span(2, 1)).unwrap(),
        "a span under the kind's least grows to it"
    );
}

/// The mode's one function over long random sequences of moves, against a model: Arrange starts
/// only from Play and never while the grid is stacked; Done and a stacked grid end it (and any
/// drag with it); a drag exists only in Arrange; a move keeps the grabbed cell under the
/// pointer, a new span never goes under the kind's least or past column 12; a release gives the
/// one change its drag made, and nothing when the tile is where it was. Tiles act exactly in
/// Play.
#[test]
fn the_mode_moves_by_its_one_function() {
    let grid = built_in().grids()[0].clone();
    let party = grid.tile(&TileId("party".into())).unwrap().clone();
    let least = party.kind.spec().least;
    for seed in 1..=60_u64 {
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut mode = Mode::default();
        let mut arranging = false;
        let mut drag: Option<(bool, (u16, u32))> = None;
        for _ in 0..80 {
            let cell = (dice.roll(12) as u16, dice.roll(8) as u32);
            let stacked = dice.roll(5) == 0;
            let to = match dice.roll(6) {
                0 => Move::Arrange,
                1 => Move::Done,
                2 if stacked => Move::Stacked,
                2 | 3 => Move::Grab {
                    tile: party.id.clone(),
                    from: party.place,
                    resize: dice.roll(2) == 0,
                    cell: (
                        party.place.col() + dice.roll(u64::from(party.place.span().cols)) as u16,
                        party.place.row() + dice.roll(u64::from(party.place.span().rows)) as u32,
                    ),
                },
                4 => Move::Over { cell },
                _ => Move::Release,
            };
            let made = mode.go(to.clone(), stacked, &grid);
            match &to {
                Move::Arrange => arranging |= !stacked,
                Move::Done | Move::Stacked => {
                    arranging = false;
                    drag = None;
                }
                Move::Grab { resize, cell, .. } if arranging => drag = Some((*resize, *cell)),
                Move::Release => {
                    let held = drag.take().is_some();
                    match &made {
                        Some(Change::Place { tile, to }) => {
                            assert!(
                                held,
                                "seed {seed}: a release without a drag changes nothing"
                            );
                            assert_eq!(*tile, party.id);
                            assert_ne!(*to, party.place, "seed {seed}: only a move or a new span");
                        }
                        Some(other) => panic!("seed {seed}: a release gave {other:?}"),
                        None => {}
                    }
                }
                _ => {}
            }
            if !matches!(to, Move::Release) {
                assert_eq!(made, None, "seed {seed}: only a release changes the grid");
            }
            assert_eq!(mode.arranging(), arranging, "seed {seed}: {to:?}");
            assert_eq!(mode.tiles_act(), !arranging);
            assert_eq!(mode.drag().is_some(), drag.is_some(), "seed {seed}: {to:?}");
            if let (Some(held), Some((resize, grabbed))) = (mode.drag(), drag) {
                let place = held.to;
                assert!(
                    place.col() + place.span().cols <= COLUMNS,
                    "inside the columns"
                );
                if resize {
                    assert_eq!(
                        (place.col(), place.row()),
                        (party.place.col(), party.place.row())
                    );
                    assert!(place.span().cols >= least.cols && place.span().rows >= least.rows);
                } else {
                    assert_eq!(place.span(), party.place.span(), "a move keeps the span");
                    // Where no edge stops it, the grabbed cell stays under the pointer.
                    if let Move::Over { cell } = &to {
                        let off = (grabbed.0 - party.place.col(), grabbed.1 - party.place.row());
                        let fits = cell.0 >= off.0
                            && cell.0 - off.0 + place.span().cols <= COLUMNS
                            && cell.1 >= off.1;
                        if fits {
                            assert_eq!(
                                (place.col() + off.0, place.row() + off.1),
                                *cell,
                                "seed {seed}: the grabbed cell stays under the pointer"
                            );
                        }
                    }
                }
            }
        }
    }
}

/// The lenient load: a place outside the 12 columns comes inside them; a tile on another's cell
/// moves down to the first free rows; a second id gets a new one; a kind this Splat does not know
/// keeps its fields, and so does a second Lookup tile on one grid.
#[test]
fn the_file_loads_leniently() {
    let file = br#"{
      "version": 1,
      "grids": [
        { "id": "table", "name": "Table", "tiles": [
          { "id": "a", "col": 10, "row": 0, "cols": 4, "rows": 2, "kind": "party" },
          { "id": "b", "col": 9, "row": 1, "cols": 3, "rows": 1, "kind": "run" },
          { "id": "a", "col": 0, "row": 0, "cols": 2, "rows": 1, "kind": "run" },
          { "id": "c", "col": 0, "row": 5, "cols": 3, "rows": 2, "kind": "section",
            "heading": "NPCs", "note": null },
          { "id": "look", "col": 0, "row": 8, "cols": 4, "rows": 4, "kind": "lookup" },
          { "id": "look-2", "col": 4, "row": 8, "cols": 4, "rows": 4, "kind": "lookup",
            "note": 1 }
        ] },
        { "id": "table", "name": "Second", "tiles": [] }
      ]
    }"#;
    let screen = read(file).expect("it reads");
    let grid = &screen.grids()[0];
    let place = |id: &str| grid.tile(&TileId(id.into())).unwrap().place;
    // `a` is 4 wide from column 10: it comes in to column 8.
    assert_eq!(
        place("a"),
        Place::new(8, 0, Span { cols: 4, rows: 2 }).unwrap()
    );
    // `b` shares a cell with `a`: it goes down to the first free rows at its columns.
    assert_eq!(
        place("b"),
        Place::new(9, 2, Span { cols: 3, rows: 1 }).unwrap()
    );
    // The second `a` keeps its place and gets an id of its own.
    assert_eq!(place("a-2").col(), 0);
    let Kind::Unknown(unknown) = &grid.tile(&TileId("c".into())).unwrap().kind else {
        panic!("a kind this Splat does not know");
    };
    assert_eq!(unknown.word(), Some("section"));
    assert_eq!(
        serde_json::to_string(unknown.raw()).unwrap(),
        r#"{"id":"c","col":0,"row":5,"cols":3,"rows":2,"kind":"section","heading":"NPCs","note":null}"#,
        "its fields are kept as the file holds them"
    );
    assert_eq!(
        grid.tile(&TileId("c".into())).unwrap().kind.title(),
        "Section"
    );
    assert_eq!(
        grid.tile(&TileId("look".into())).unwrap().kind,
        Kind::Lookup
    );
    let Kind::Unknown(second) = &grid.tile(&TileId("look-2".into())).unwrap().kind else {
        panic!("a second Lookup tile is not a Lookup");
    };
    assert_eq!(
        (second.raw().get("kind"), second.raw().get("note")),
        (Some(&"lookup".into()), Some(&1.into())),
        "a second Lookup tile keeps its fields"
    );
    assert_eq!(second.why(), &CannotShow::SecondLookup);
    assert_eq!(screen.grids()[1].id, GridId("table-2".into()));
    assert!(
        cells(grid).values().all(|count| *count == 1),
        "the load leaves no cell shared"
    );
}

/// A file that does not parse says why and on which line; a file of another version is not read.
#[test]
fn a_file_that_does_not_parse_says_where() {
    let error = read(b"{\n  \"version\": 1,\n  \"grids\": [ { \"id\": 3 ] }\n").unwrap_err();
    assert_eq!(error.line, Some(3), "the parser's line is kept");
    assert!(error.reason.starts_with(char::is_uppercase), "{error:?}");
    assert!(error.reason.ends_with('.'), "{error:?}");
    assert!(
        !error.reason.contains("line"),
        "the line is kept apart: {error:?}"
    );
    assert!(error.reason.contains("“3”"), "curly quotes: {error:?}");
    assert!(error.words().starts_with("DM screen.json · line 3: "));
    let newer = read(br#"{ "version": 2, "grids": [] }"#).unwrap_err();
    assert_eq!(newer.line, None);
    assert!(newer.reason.contains("version 2"));
    // No grid at all: one empty grid.
    let empty = read(br#"{ "version": 1, "grids": [] }"#).unwrap();
    assert_eq!(empty.grids().len(), 1);
    assert!(empty.grids()[0].tiles().is_empty());
}

/// The built-in DM screen: one grid, `Table`, with the kinds built so far in reading order, each
/// at the first free place of its default span.
#[test]
fn the_built_in_screen() {
    let screen = built_in();
    assert_eq!(screen.grids().len(), 1);
    let grid = &screen.grids()[0];
    assert_eq!(grid.name, "Table");
    let tiles: Vec<(&str, u16, u32)> = grid
        .reading_order()
        .into_iter()
        .map(|tile| (tile.id.0.as_str(), tile.place.col(), tile.place.row()))
        .collect();
    assert_eq!(
        tiles,
        [("party", 0, 0), ("fight", 4, 0), ("lookup", 7, 0)],
        "the built-in kinds at their first free places"
    );
    for tile in grid.tiles() {
        assert_eq!(tile.place.span(), tile.kind.spec().default);
    }
}

/// The row height: 72 px by default, 48 to 120 px in steps of 4; the grid shown is the one kept
/// while the screen has it.
#[test]
fn settings_come_from_one_place() {
    assert_eq!(settings(&Kept::default()).row_height.px(), 72.0);
    let kept = |px| Kept {
        row_height: Some(px),
        ..Kept::default()
    };
    assert_eq!(settings(&kept(10)).row_height.px(), 48.0);
    assert_eq!(settings(&kept(999)).row_height.px(), 120.0);
    assert_eq!(settings(&kept(73)).row_height.px(), 72.0);
    assert_eq!(settings(&kept(75)).row_height.px(), 76.0);
    let screen = read(
        br#"{ "version": 1, "grids": [ { "id": "a", "name": "A" }, { "id": "b", "name": "B" } ] }"#,
    )
    .unwrap();
    let campaign = uuid::Uuid::from_u128(1);
    let mut kept = Kept::default();
    assert_eq!(kept.shown(campaign, &screen), 0);
    kept.show(campaign, &GridId("b".into()));
    assert_eq!(kept.shown(campaign, &screen), 1, "the grid kept is shown");
    assert_eq!(kept.shown(uuid::Uuid::from_u128(2), &screen), 0);
    kept.show(campaign, &GridId("gone".into()));
    assert_eq!(kept.shown(campaign, &screen), 0);
}

/// The layout: 12 columns share the room with the gap between tiles; stacked, every tile is at
/// the full width and its own height, in reading order.
#[test]
fn tiles_lay_out_on_the_columns_or_stacked() {
    let screen = read(
        br#"{ "version": 1, "grids": [ { "id": "t", "name": "Table", "tiles": [
          { "id": "party", "col": 0, "row": 0, "cols": 4, "rows": 3, "kind": "party" },
          { "id": "fight", "col": 4, "row": 0, "cols": 3, "rows": 2, "kind": "run" } ] } ] }"#,
    )
    .unwrap();
    let grid = &screen.grids()[0];
    // 12 columns of 50 and 11 gaps of 16.
    let width = 12.0 * 50.0 + 11.0 * 16.0;
    let (laid, height) = lay(grid, width, 72.0, 16.0, false);
    let party = laid.iter().find(|(id, _)| id.0 == "party").unwrap().1;
    assert_eq!(
        party,
        Rect {
            x: 0.0,
            y: 0.0,
            width: 4.0 * 50.0 + 3.0 * 16.0,
            height: 3.0 * 72.0 + 2.0 * 16.0,
        }
    );
    let fight = laid.iter().find(|(id, _)| id.0 == "fight").unwrap().1;
    assert_eq!(fight.x, 4.0 * 66.0);
    assert_eq!(height, party.height);
    let (stacked, height) = lay(grid, 400.0, 72.0, 16.0, true);
    assert_eq!(
        stacked[0].1.width, 400.0,
        "stacked tiles take the full width"
    );
    assert_eq!(stacked[1].1.y, party.height + 16.0);
    assert_eq!(height, party.height + 16.0 + fight.height);
}

/// The entry tile's pins: read from the tile's JSON (a missing field is no pin, a field that is
/// not a list of pins keeps the tile whole and says why), an entry pinned once, the tab shown
/// found by its reference (a reference no longer pinned shows the first tab), the tabs round for
/// Ctrl+Tab, the tab after a close, and the shown tab kept for each campaign, grid and tile.
#[test]
fn pins_keep_their_order_and_the_tab_shown() {
    let screen = read(
        br#"{ "version": 1, "grids": [ { "id": "t", "name": "Table", "tiles": [
          { "id": "e", "col": 0, "row": 0, "cols": 4, "rows": 6, "kind": "entries",
            "pins": [ { "entry": "srd:creature/goblin", "name": "Goblin" },
                      { "entry": "6a1b54c4-7f73-4c51-9d3b-6c0b8f5b2f10", "name": "Old Mill" },
                      { "entry": "srd:creature/goblin", "name": "Goblin again" } ] },
          { "id": "none", "col": 4, "row": 0, "cols": 4, "rows": 6, "kind": "entries" },
          { "id": "bad", "col": 8, "row": 0, "cols": 4, "rows": 6, "kind": "entries",
            "pins": 3 } ] } ] }"#,
    )
    .unwrap();
    let grid = &screen.grids()[0];
    let kind = |id: &str| grid.tile(&TileId(id.into())).unwrap().kind.clone();
    let Kind::Entries(mut pins) = kind("e") else {
        panic!("an entry tile");
    };
    let names: Vec<&str> = pins.iter().map(|pin| pin.name.as_str()).collect();
    assert_eq!(names, ["Goblin", "Old Mill"], "an entry is pinned once");
    assert_eq!(kind("none"), Kind::Entries(Pins::default()));
    let Kind::Unknown(bad) = kind("bad") else {
        panic!("pins that do not read keep the tile whole");
    };
    assert!(
        matches!(bad.why(), CannotShow::Unreadable(_)),
        "{:?}",
        bad.why()
    );
    assert!(
        bad.words()
            .starts_with("Splat cannot read this tile in DM screen.json: "),
        "{}",
        bad.words()
    );
    assert_eq!(
        (bad.raw().get("kind"), bad.raw().get("pins")),
        (Some(&"entries".into()), Some(&3.into())),
        "pins that do not read: the tile is kept whole"
    );
    assert_eq!(kind("e").title(), "Entries");
    let goblin = pins.get(0).unwrap().clone();
    let mill = pins.get(1).unwrap().clone();
    assert_eq!(pins.shown(None), Some(0), "the first tab with none kept");
    assert_eq!(pins.shown(Some(&mill.entry)), Some(1), "the kept tab");
    assert_eq!(
        pins.pin(goblin.clone()),
        Pinned::Already(0),
        "shown, not pinned twice"
    );
    assert_eq!(pins.len(), 2);
    assert_eq!(
        pins.step(1, 1).unwrap().name,
        "Goblin",
        "Ctrl+Tab goes round"
    );
    assert_eq!(pins.step(0, -1).unwrap().name, "Old Mill", "and back round");
    assert_eq!(pins.close(&mill.entry), Some((1, mill.clone())));
    assert_eq!(
        pins.shown(Some(&mill.entry)),
        Some(0),
        "a closed tab's reference shows the first tab"
    );
    assert_eq!(
        pins.after_close(1).unwrap().name,
        "Goblin",
        "the one before it"
    );
    assert_eq!(pins.close(&mill.entry), None);
    assert_eq!(pins.close(&goblin.entry).map(|(at, _)| at), Some(0));
    assert_eq!(pins.shown(Some(&goblin.entry)), None, "no tab");
    assert_eq!(pins.step(0, 1), None);
    assert_eq!(pins.pin(mill.clone()), Pinned::Added(0));
    assert_eq!(
        pins.to_value(),
        serde_json::json!([ { "entry": "6a1b54c4-7f73-4c51-9d3b-6c0b8f5b2f10", "name": "Old Mill" } ])
    );
    // The tab shown is kept by campaign, grid and tile: a tile id is its own only in its grid.
    let campaign = uuid::Uuid::from_u128(1);
    let mut kept = Kept::default();
    let (a, b) = (GridId("a".into()), GridId("b".into()));
    let tile = TileId("e".into());
    kept.show_tab(campaign, &a, &tile, goblin.entry.clone());
    kept.show_tab(campaign, &b, &tile, mill.entry.clone());
    assert_eq!(kept.tab(campaign, &a, &tile), Some(&goblin.entry));
    assert_eq!(kept.tab(campaign, &b, &tile), Some(&mill.entry));
    kept.show_tab(campaign, &a, &tile, mill.entry.clone());
    assert_eq!(kept.tab(campaign, &a, &tile), Some(&mill.entry));
    assert_eq!(kept.tab(uuid::Uuid::from_u128(2), &a, &tile), None);
    let saved: Kept = serde_json::from_str(&serde_json::to_string(&kept).unwrap()).unwrap();
    assert_eq!(saved, kept, "it is saved with the UI state");
}

/// A DM screen following a campaign root of its own.
fn following() -> (tempfile::TempDir, DmScreen) {
    let dir = tempfile::tempdir().expect("a folder");
    let mut screen = DmScreen::default();
    screen.follow(
        Some(dir.path()),
        false,
        false,
        &crate::state_context::StateContext::new(),
    );
    (dir, screen)
}

/// The footer lines of `footer`: each line's words, and the press of the first Undo.
fn footer_of(
    screen: &DmScreen,
    footer: &Footer,
) -> (Vec<String>, Option<crate::design::results::Ticket>) {
    use crate::design::outcome::{Messages, PaneFrame};
    let frame = PaneFrame::new();
    let mut messages = Messages::new();
    screen.footer(&frame, &mut messages, footer);
    let lines = messages.into_plain();
    let ticket = lines
        .iter()
        .find_map(|line| line.press_undo())
        .and_then(|press| press.ticket);
    (lines.into_iter().map(|line| line.words).collect(), ticket)
}

fn grid_id(screen: &DmScreen, at: usize) -> GridId {
    screen.screen().unwrap().grids()[at].id.clone()
}

/// The one write path over sequences of acts: each act's bytes reach the file; the newest act's
/// Undo puts back the exact bytes from before it (no file before the first act); an older
/// act's Undo ended at the next write, so pressing it changes nothing and a later act stays
/// (A, an unrelated B, Undo of A); a refused act writes nothing and keeps the Undo it found.
#[test]
fn every_write_goes_through_one_path_and_ends_the_older_undo() {
    let (dir, mut screen) = following();
    let path = dir.path().join(FILE);
    let disk = || fs::read(&path).ok();
    assert_eq!(disk(), None, "the built-in DM screen writes no file");
    let table = grid_id(&screen, 0);
    let fight = TileId("fight".into());
    let party = TileId("party".into());
    let place = |col, row, cols, rows| Place::new(col, row, Span { cols, rows }).unwrap();
    // A: remove the fight. B: move the party. C: add a grid.
    let acts = [
        Arrange::Tiles {
            grid: table.clone(),
            change: Change::Remove(fight.clone()),
        },
        Arrange::Tiles {
            grid: table.clone(),
            change: Change::Place {
                tile: party.clone(),
                to: place(2, 1, 4, 3),
            },
        },
        Arrange::AddGrid {
            id: GridId("second".into()),
        },
    ];
    let mut tickets = Vec::new();
    let mut befores = Vec::new();
    for act in acts {
        befores.push(disk());
        screen.arrange(act).expect("the act is written");
        let (words, ticket) = footer_of(&screen, &Footer::Page);
        assert_eq!(words.len(), 1, "one result line: {words:?}");
        tickets.push(ticket.expect("its Undo"));
        assert_eq!(
            read(&disk().unwrap()).unwrap(),
            screen.screen().unwrap().clone(),
            "what shows is what the file holds"
        );
    }
    let (words, _) = footer_of(&screen, &Footer::Page);
    assert_eq!(words, ["Added “Grid 2”."]);
    // D: a new span for the party.
    let held = disk();
    assert_eq!(
        screen.arrange(Arrange::Tiles {
            grid: table.clone(),
            change: Change::Place {
                tile: party.clone(),
                to: place(2, 1, 4, 4),
            },
        }),
        Ok(())
    );
    assert_ne!(disk(), held);
    befores.push(held);
    tickets.push(footer_of(&screen, &Footer::Page).1.unwrap());
    // A refused act writes nothing.
    let held = disk();
    assert_eq!(
        screen.arrange(Arrange::RenameGrid {
            grid: table.clone(),
            name: "  ".into(),
        }),
        Err(NotWritten::Refused(Why::BlankName))
    );
    assert_eq!(disk(), held, "a refused act writes nothing");
    assert!(
        footer_of(&screen, &Footer::Page).1.is_some(),
        "and keeps the Undo it found"
    );
    // The older acts' Undos ended at the next write: their presses change nothing.
    for ticket in tickets.drain(..3) {
        screen.undo(ticket).unwrap();
        assert_eq!(disk(), held, "an older act's Undo puts nothing back");
    }
    // The newest act's Undo puts back the exact bytes from before it.
    screen.undo(tickets.pop().unwrap()).unwrap();
    assert_eq!(disk(), befores[3], "the exact bytes from before the act");
    assert!(
        footer_of(&screen, &Footer::Page).0.is_empty(),
        "an Undo is the end of its line"
    );
    // The first act's Undo takes the file away again.
    let (dir2, mut fresh) = following();
    let table = grid_id(&fresh, 0);
    fresh
        .arrange(Arrange::Tiles {
            grid: table,
            change: Change::Remove(fight),
        })
        .unwrap();
    let file = dir2.path().join(FILE);
    assert!(file.exists());
    let ticket = footer_of(&fresh, &Footer::Page).1.unwrap();
    fresh.undo(ticket).unwrap();
    assert!(!file.exists(), "no file, as before the first act");
    assert_eq!(fresh.screen().unwrap().clone(), built_in());
}

/// A change from outside: a write over it refuses and keeps it, says so, and shows what the file
/// holds; an Undo over it puts nothing back and says why.
#[test]
fn a_write_keeps_a_change_from_outside() {
    let (dir, mut screen) = following();
    let path = dir.path().join(FILE);
    let table = grid_id(&screen, 0);
    screen
        .arrange(Arrange::RenameGrid {
            grid: table.clone(),
            name: "Night".into(),
        })
        .unwrap();
    let ticket = footer_of(&screen, &Footer::Page).1.unwrap();
    let outside = fs::read_to_string(&path).unwrap().replace("Night", "Dawn");
    fs::write(&path, &outside).unwrap();
    // The Undo finds other bytes than its act wrote: nothing goes back.
    screen.undo(ticket).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), outside);
    let (words, ticket) = footer_of(&screen, &Footer::Page);
    assert!(
        words.first().is_some_and(
            |words| words.starts_with("Nothing was put back. DM screen.json changed since.")
        ),
        "the Undo says why: {words:?}"
    );
    assert!(ticket.is_none(), "a refused Undo uses up its ticket");
    // The old bytes back from outside: nothing can run that Undo again.
    let before = fs::read_to_string(&path).unwrap().replace("Dawn", "Night");
    fs::write(&path, &before).unwrap();
    screen.follow(
        Some(dir.path()),
        false,
        true,
        &crate::state_context::StateContext::new(),
    );
    assert!(footer_of(&screen, &Footer::Page).1.is_none());
    // A write over a change Splat has not read yet keeps it and says so.
    let (dir, mut screen) = following();
    let path = dir.path().join(FILE);
    let table = grid_id(&screen, 0);
    screen
        .arrange(Arrange::RenameGrid {
            grid: table.clone(),
            name: "Night".into(),
        })
        .unwrap();
    let outside = fs::read_to_string(&path).unwrap().replace("Night", "Dawn");
    fs::write(&path, &outside).unwrap();
    assert_eq!(
        screen.arrange(Arrange::AddGrid {
            id: GridId("second".into())
        }),
        Err(NotWritten::ChangedOutside)
    );
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        outside,
        "the outside bytes stay"
    );
    assert_eq!(screen.screen().unwrap().grids()[0].name, "Dawn", "and show");
    let (words, ticket) = footer_of(&screen, &Footer::Page);
    assert_eq!(
        words,
        ["DM screen.json changed outside Splat. Your last change was not saved."],
        "the conflict is said, and the older Undo ended with the outside change"
    );
    assert!(ticket.is_none());
}

/// Every field this Splat does not know, at every level of generated files (the file's, a
/// grid's, a known tile's, and every field of a tile of an unknown kind, also one whose id the
/// load repaired), is still in the file with its value after any one act and its write.
#[test]
fn a_write_keeps_every_field_this_splat_does_not_know() {
    use serde_json::{Value, json};
    for seed in 1..=40_u64 {
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let grids = 1 + dice.roll(3) as usize;
        let mut file = json!({ "version": 1, "later_top": { "seed": seed }, "grids": [] });
        for g in 0..grids {
            let mut tiles = Vec::new();
            for t in 0..1 + dice.roll(4) {
                let kind = ["party", "run", "section"][dice.roll(3) as usize];
                // Now and then two tiles of a grid share an id: the load repairs the second.
                let id = if t == 0 || dice.roll(4) == 0 {
                    "same".to_owned()
                } else {
                    format!("t{t}")
                };
                let mut tile = json!({
                    "id": id, "col": (t % 3) * 4, "row": (t / 3) * 3, "cols": 4, "rows": 3,
                    "kind": kind, "later_tile": format!("g{g}t{t}"),
                });
                if kind == "section" {
                    tile["heading"] = json!(format!("H{g}{t}"));
                    tile["later_list"] = json!([seed, t]);
                }
                tiles.push(tile);
            }
            file["grids"].as_array_mut().unwrap().push(json!({
                "id": format!("g{g}"), "name": format!("Grid {g}"),
                "later_grid": [seed, g], "tiles": tiles,
            }));
        }
        let (dir, mut screen) = following();
        let path = dir.path().join(FILE);
        fs::write(&path, serde_json::to_vec_pretty(&file).unwrap()).unwrap();
        screen.follow(
            Some(dir.path()),
            false,
            true,
            &crate::state_context::StateContext::new(),
        );
        let first = grid_id(&screen, 0);
        let act = match dice.roll(3) {
            0 => Arrange::AddGrid {
                id: GridId("added".into()),
            },
            1 => Arrange::RenameGrid {
                grid: first,
                name: "Renamed".into(),
            },
            _ => {
                let grid = &screen.screen().unwrap().grids()[0];
                let tile = grid.reading_order()[0].clone();
                Arrange::Tiles {
                    grid: first,
                    change: Change::Place {
                        tile: tile.id.clone(),
                        to: grid.free_below(Place::new(0, 20, tile.place.span()).expect("inside")),
                    },
                }
            }
        };
        screen.arrange(act).expect("the act is written");
        let written: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            written["later_top"], file["later_top"],
            "seed {seed}: the file's field"
        );
        let tiles: Vec<&Value> = written["grids"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|grid| grid["tiles"].as_array().unwrap())
            .collect();
        for (g, grid) in file["grids"].as_array().unwrap().iter().enumerate() {
            let kept = written["grids"]
                .as_array()
                .unwrap()
                .iter()
                .find(|kept| kept["id"] == json!(format!("g{g}")))
                .unwrap_or_else(|| panic!("seed {seed}: grid {g} is written"));
            assert_eq!(
                kept["later_grid"], grid["later_grid"],
                "seed {seed}: grid {g}'s field"
            );
            for tile in grid["tiles"].as_array().unwrap() {
                let kept = tiles
                    .iter()
                    .find(|kept| kept["later_tile"] == tile["later_tile"])
                    .unwrap_or_else(|| {
                        panic!("seed {seed}: the tile's field {}", tile["later_tile"])
                    });
                for field in ["kind", "heading", "later_list"] {
                    assert_eq!(
                        kept.get(field),
                        tile.get(field),
                        "seed {seed}: the field {field} of {}",
                        tile["later_tile"]
                    );
                }
            }
        }
    }
}

/// A settings draft is bound to its tile as it began: saved over a change it did not see, it
/// comes back (and then begins from that change); over a tile gone, or of another kind, it
/// comes back as gone; a draft of another campaign's tile is never issued here.
#[test]
fn a_settings_draft_writes_only_over_what_it_saw() {
    let (dir, mut screen) = following();
    let path = dir.path().join(FILE);
    let campaign = uuid::Uuid::from_u128(1);
    let key = |screen: &DmScreen, id: &str| {
        let Some(View::Grid(shown)) = screen.view(Some(campaign), true, &Kept::default()) else {
            panic!("a grid");
        };
        shown
            .tiles()
            .into_iter()
            .find(|(_, tile)| tile.id.0 == id)
            .map(|(key, _)| key)
            .expect("the tile")
    };
    let fight = key(&screen, "fight");
    let draft = screen
        .draft_settings(&fight, |_| Some(()))
        .expect("a draft");
    // Unchanged: the same settings write nothing and the draft is done.
    assert!(screen.save_settings(draft, Kind::Run).is_ok());
    assert!(!path.exists(), "the same settings write nothing");
    // A sync changes the tile's fields after the draft began.
    let draft = screen
        .draft_settings(&fight, |_| Some(()))
        .expect("a draft");
    fs::write(
        &path,
        br#"{ "version": 1, "grids": [ { "id": "table", "name": "Table", "tiles": [
          { "id": "party", "col": 0, "row": 0, "cols": 4, "rows": 3, "kind": "party" },
          { "id": "fight", "col": 4, "row": 0, "cols": 3, "rows": 2, "kind": "run", "later": 1 }
        ] } ] }"#,
    )
    .unwrap();
    screen.follow(
        Some(dir.path()),
        false,
        true,
        &crate::state_context::StateContext::new(),
    );
    let held = fs::read(&path).unwrap();
    let Err(refused) = screen.save_settings(draft, Kind::Run) else {
        panic!("a draft over a change it did not see is refused");
    };
    let (draft, why) = *refused;
    assert_eq!(why, DraftRefused::Changed, "the change is said");
    assert_eq!(fs::read(&path).unwrap(), held, "and nothing was written");
    // Kept on, it begins from the change: a second Save is the DM's knowing choice.
    assert!(screen.save_settings(draft, Kind::Run).is_ok());
    // Settings of another kind, or for a tile that is gone, come back as gone.
    let draft = screen
        .draft_settings(&fight, |_| Some(()))
        .expect("a draft");
    let Err(refused) = screen.save_settings(draft, Kind::Party) else {
        panic!("settings of another kind are refused");
    };
    let (draft, why) = *refused;
    assert_eq!(why, DraftRefused::Gone);
    fs::write(
        &path,
        br#"{ "version": 1, "grids": [ { "id": "table", "name": "Table", "tiles": [] } ] }"#,
    )
    .unwrap();
    screen.follow(
        Some(dir.path()),
        false,
        true,
        &crate::state_context::StateContext::new(),
    );
    assert!(matches!(
        screen
            .save_settings(draft, Kind::Run)
            .map_err(|refused| refused.1),
        Err(DraftRefused::Gone)
    ));
    // Another campaign's DM screen issues no draft for this tile.
    let (_other, mut elsewhere) = following();
    elsewhere.follow(
        Some(_other.path()),
        false,
        true,
        &crate::state_context::StateContext::new(),
    );
    assert!(elsewhere.draft_settings(&fight, |_| Some(())).is_none());
}

/// An Undo belongs to its campaign's DM screen: after a switch to another campaign whose file
/// holds the same bytes, the old ticket reaches nothing there (and never deletes its file).
#[test]
fn an_undo_never_reaches_another_campaigns_file() {
    let (a, mut screen) = following();
    let table = grid_id(&screen, 0);
    screen
        .arrange(Arrange::RenameGrid {
            grid: table,
            name: "Night".into(),
        })
        .unwrap();
    let ticket = footer_of(&screen, &Footer::Page).1.expect("its Undo");
    let b = tempfile::tempdir().unwrap();
    let bytes = fs::read(a.path().join(FILE)).unwrap();
    fs::write(b.path().join(FILE), &bytes).unwrap();
    screen.follow(
        Some(b.path()),
        false,
        false,
        &crate::state_context::StateContext::new(),
    );
    screen.undo(ticket).unwrap();
    assert_eq!(
        fs::read(b.path().join(FILE)).ok(),
        Some(bytes),
        "the other campaign's file is as it was"
    );
}

/// A tile's own change goes through the same write: its result and Undo are in that tile's
/// footer only, the next write of any kind ends that Undo, and the last grid stays.
#[test]
fn a_tile_change_has_its_own_footer_and_the_same_undo_rule() {
    let (dir, mut screen) = following();
    let path = dir.path().join(FILE);
    let table = grid_id(&screen, 0);
    let party = TileId("party".into());
    let own = Footer::Tile {
        grid: table.clone(),
        tile: party.clone(),
    };
    assert_eq!(
        screen.edit_tile(&table, &party, |_| None),
        Err(NotWritten::Refused(Why::NoChange)),
        "an edit that changes nothing writes nothing"
    );
    assert!(!path.exists());
    screen
        .edit_tile(&table, &party, |kind| {
            *kind = Kind::Run;
            Some(Told::of(Verb::Change, "Party"))
        })
        .unwrap();
    let (words, ticket) = footer_of(&screen, &own);
    assert_eq!(words, ["Changed “Party”."], "in the tile's own footer");
    assert!(
        footer_of(&screen, &Footer::Page).0.is_empty(),
        "not the page's"
    );
    let before = fs::read(&path).unwrap();
    assert_eq!(
        screen.arrange(Arrange::RemoveGrid {
            grid: table.clone()
        }),
        Err(NotWritten::Refused(Why::LastGrid)),
        "A DM screen has at least one grid."
    );
    screen
        .arrange(Arrange::AddGrid {
            id: GridId("second".into()),
        })
        .unwrap();
    assert!(
        footer_of(&screen, &own).0.is_empty(),
        "the next write ended its Undo"
    );
    let added = fs::read(&path).unwrap();
    screen.undo(ticket.unwrap()).unwrap();
    assert_eq!(
        fs::read(&path).unwrap(),
        added,
        "so its press puts nothing back"
    );
    assert_ne!(added, before);
    screen
        .arrange(Arrange::RemoveGrid {
            grid: GridId("second".into()),
        })
        .unwrap();
    assert_eq!(screen.screen().unwrap().grids().len(), 1);
}

/// The file's follow owns its wake: while the page is shown it asks its own context for the
/// frame that reads next, a second on; it reads at once when the window comes back, and not
/// again within the second.
#[test]
fn the_follow_asks_for_the_frame_that_reads() {
    use crate::state_context::StateContext;
    use std::time::{Duration, Instant};
    let mut follow = super::state::Follow::default();
    let start = Instant::now();
    let ctx = StateContext::new();
    assert!(
        follow.due_at(start, true, false, &ctx),
        "the first look reads"
    );
    assert!(
        ctx.waker().pending(),
        "and asks for the frame that reads next"
    );
    let quiet = StateContext::new();
    assert!(
        !follow.due_at(start + Duration::from_millis(500), false, false, &quiet),
        "a page not shown reads nothing"
    );
    assert!(!quiet.waker().pending(), "and asks for no frame");
    let ctx = StateContext::new();
    assert!(!follow.due_at(start + Duration::from_millis(900), true, false, &ctx));
    assert!(ctx.waker().pending(), "a shown page asks again");
    assert!(
        follow.due_at(start + Duration::from_millis(1000), true, false, &ctx),
        "a second on"
    );
    assert!(
        follow.due_at(
            start + Duration::from_millis(1100),
            false,
            true,
            &StateContext::new()
        ),
        "the window coming back reads at once"
    );
}

/// An answer goes where the DM acted, and to the page once that tile is gone: a tile's own
/// change over an outside version that removed the tile is answered in the page's footer.
#[test]
fn an_answer_whose_tile_is_gone_shows_on_the_page() {
    let (dir, mut screen) = following();
    let path = dir.path().join(FILE);
    let table = grid_id(&screen, 0);
    fs::write(
        &path,
        br#"{ "version": 1, "grids": [ { "id": "table", "name": "Table", "tiles": [
          { "id": "fight", "col": 4, "row": 0, "cols": 3, "rows": 2, "kind": "run" } ] } ] }"#,
    )
    .unwrap();
    let party = TileId("party".into());
    let changed = screen.edit_tile(&table, &party, |kind| {
        *kind = Kind::Run;
        Some(Told::of(Verb::Change, "Party"))
    });
    assert_eq!(changed, Err(NotWritten::ChangedOutside));
    let own = Footer::Tile {
        grid: table,
        tile: party,
    };
    assert!(footer_of(&screen, &own).0.is_empty(), "the tile is gone");
    assert_eq!(
        footer_of(&screen, &Footer::Page).0,
        ["DM screen.json changed outside Splat. Your last change was not saved."],
        "its answer is on the page"
    );
}
