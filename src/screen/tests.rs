//! The DM screen's model: the grid rule over sequences of changes, the mode's moves, the file's
//! lenient load and the built-in DM screen.
use super::file::{built_in, read};
use super::grid::Refused;
use super::*;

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
/// other tiles) and its span is at least the kind's least; a refused change changes nothing;
/// no two tiles ever share a cell, and no place leaves the 12 columns.
#[test]
fn a_grid_never_holds_two_tiles_on_one_cell() {
    let kinds = [Kind::Party, Kind::Run];
    for seed in 1..=40_u64 {
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut grid = Grid::new(GridId("g".into()), "Grid");
        let mut next = 0;
        for _ in 0..200 {
            let before = grid.clone();
            let span = Span {
                cols: 1 + dice.roll(u64::from(COLUMNS)) as u16,
                rows: 1 + dice.roll(4) as u32,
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
                    let kind = kinds[dice.roll(2) as usize].clone();
                    let tile = Tile {
                        id: TileId(format!("t{next}")),
                        place,
                        kind: kind.clone(),
                    };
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
            let expected = if span.cols < least.cols || span.rows < least.rows {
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
        grid.apply(Change::Add(Tile {
            id: TileId(id.into()),
            place,
            kind: Kind::Party,
        }))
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

/// The mode's moves over every sequence of three: Arrange starts only from Play and never while
/// the grid is stacked; Done and a stacked grid end it; tiles act exactly in Play.
#[test]
fn the_mode_moves_by_its_one_function() {
    let moves = [Move::Arrange, Move::Done, Move::Stacked];
    for a in moves {
        for b in moves {
            for c in moves {
                for stacked in [false, true] {
                    let mut mode = Mode::default();
                    let mut model_arranging = false;
                    for to in [a, b, c] {
                        mode = mode.go(to, stacked);
                        model_arranging = match to {
                            Move::Arrange => model_arranging || !stacked,
                            Move::Done | Move::Stacked => false,
                        };
                        assert_eq!(mode == Mode::Arrange, model_arranging, "{a:?} {b:?} {c:?}");
                        assert_eq!(mode.tiles_act(), !model_arranging);
                    }
                }
            }
        }
    }
}

/// The lenient load: a place outside the 12 columns comes inside them; a tile on another's cell
/// moves down to the first free rows; a second id gets a new one; a kind this Splat does not know
/// keeps its fields.
#[test]
fn the_file_loads_leniently() {
    let file = br#"{
      "version": 1,
      "grids": [
        { "id": "table", "name": "Table", "tiles": [
          { "id": "a", "col": 10, "row": 0, "cols": 4, "rows": 2, "kind": "party" },
          { "id": "b", "col": 9, "row": 1, "cols": 3, "rows": 1, "kind": "run" },
          { "id": "a", "col": 0, "row": 0, "cols": 2, "rows": 1, "kind": "run" },
          { "id": "c", "col": 0, "row": 5, "cols": 3, "rows": 2, "kind": "entries",
            "pins": ["Goblin"], "shown": null },
          { "id": "d", "col": 3, "row": 5, "cols": 4, "rows": 5, "kind": "section",
            "heading": "Forced trips", "note": "World/Gate Mechanics.md" },
          { "id": "e", "col": 7, "row": 5, "cols": 4, "rows": 5, "kind": "section",
            "heading": "NPCs" },
          { "id": "f", "col": 0, "row": 10, "cols": 4, "rows": 5, "kind": "section",
            "heading": 3 }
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
    assert_eq!(unknown.word(), Some("entries"));
    assert_eq!(
        serde_json::to_string(unknown.fields()).unwrap(),
        r#"{"kind":"entries","pins":["Goblin"],"shown":null}"#,
        "its fields are kept as the file holds them"
    );
    assert_eq!(
        grid.tile(&TileId("c".into())).unwrap().kind.title(),
        "Entries"
    );
    // A section tile: a note's heading by its path, or this session's heading; its title is
    // the heading's words, and its settings go back to the file as they came.
    let kind = |id: &str| grid.tile(&TileId(id.into())).unwrap().kind.clone();
    let Kind::Section(note) = kind("d") else {
        panic!("a section tile");
    };
    assert_eq!(
        note.target,
        Target::Note("World/Gate Mechanics.md".into())
    );
    assert_eq!(kind("d").title(), "Forced trips");
    assert_eq!(
        serde_json::to_string(&note.fields()).unwrap(),
        r#"{"kind":"section","note":"World/Gate Mechanics.md","heading":"Forced trips"}"#
    );
    assert_eq!(kind("e"), Kind::Section(Section::this_session("NPCs")));
    assert_eq!(
        serde_json::to_string(&Section::this_session("NPCs").fields()).unwrap(),
        r#"{"kind":"section","heading":"NPCs"}"#,
        "this session's heading has no note"
    );
    // A heading that is not words: kept whole, as a kind this Splat cannot show.
    assert!(matches!(kind("f"), Kind::Unknown(_)));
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
        [("party", 0, 0), ("fight", 4, 0), ("what-happened", 7, 0)],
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
    let screen = built_in();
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
