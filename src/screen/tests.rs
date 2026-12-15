//! The DM screen's model: the grid rule over sequences of changes, the mode's moves, the file's
//! lenient load and the built-in DM screen.
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use super::file::{built_in, read};
use super::grid::Refused;
use super::resolved::Resolved;
use super::state::FILE;
use super::write::{Shows, Undone};
use super::*;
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

fn only_kind(tile: &Tile) -> &Kind {
    let [tab] = tile.tabs().as_slice() else {
        panic!("one tab in {}", tile.id.0);
    };
    tab.kind()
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
    let kinds = [Kind::Party, Kind::Encounters, Kind::Run, Kind::Lookup];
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
                    let kind = only_kind(grid.tile(&id).unwrap()).clone();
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
                    .filter(|tile| tile.tabs().has_lookup())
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
    add(&mut grid, "c", Place::new(10, 0, span(2, 2)).unwrap()).unwrap();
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
    // A resize stops at the tile in its way: the party (4 by 3 at 0, 0) drawn out to the right
    // and down past the fight (3 by 2 at 4, 0) takes the free span short of it with the most
    // cells; it never goes under the least, past the columns, or onto another tile.
    let grid = two_tiles().grids()[0].clone();
    let party = TileId("party".into());
    assert_eq!(
        grid.reach(&party, 8, 5),
        Place::new(0, 0, span(4, 5)),
        "stopped at the fight's column"
    );
    assert_eq!(
        grid.reach(&party, 30, 1),
        Place::new(0, 0, span(4, 2)),
        "a party is at least two rows"
    );
    assert_eq!(grid.reach(&party, 6, 6), Place::new(0, 0, span(4, 6)));
    let fight = TileId("fight".into());
    assert_eq!(
        grid.reach(&fight, 20, 3),
        Place::new(4, 0, span(8, 3)),
        "to the last column"
    );
    assert_eq!(
        grid.reach(&fight, -4, -4),
        Place::new(4, 0, span(2, 1)),
        "the least"
    );
    for cols in -2..14 {
        for rows in -2..8 {
            let to = grid.reach(&party, cols, rows).unwrap();
            assert!(grid.is_free(to, Some(&party)), "{cols} by {rows}: free");
            assert_eq!((to.col(), to.row()), (0, 0), "from its first cell");
        }
    }
}

/// The hold and the one commit, with the mode's drag, over long random sequences of holds,
/// outside changes (read now, or not yet), grid switches, drags and commits. Against the file
/// as it was just before each written commit: the commit's target was as it was held, and the
/// file after is that file with only the act made on its target. A drag drops when the grid
/// shown changes, when its tile changed or went, when the grid's measures changed under it (a
/// side panel opened), and on Escape, Done or leaving the grid; a move
/// keeps the grabbed cell (any cell of the tile, modelled apart from the mode) under the
/// pointer, a resize keeps its corner; a release whose span the grid can reach (`Grid::reach`),
/// or whose move is free, is written. The steps aim at drags (a grab in Arrange, the pointer and
/// the release during a drag), and the pointer goes over another tile's cells half the time, so
/// a quarter of the resizes at least are released into a tile that the reach stops at.
#[test]
fn a_commit_changes_only_its_target_as_it_was_held() {
    use super::hold::Target;
    use super::mode::Release;
    let first = br#"{ "version": 1, "grids": [
      { "id": "a", "name": "A", "tiles": [
        { "id": "party", "col": 0, "row": 0, "cols": 4, "rows": 3, "kind": "party" },
        { "id": "fight", "col": 4, "row": 0, "cols": 3, "rows": 2, "kind": "run" } ] },
      { "id": "b", "name": "B", "tiles": [
        { "id": "fight", "col": 0, "row": 0, "cols": 3, "rows": 2, "kind": "run" },
        { "id": "notes", "col": 6, "row": 0, "cols": 2, "rows": 2, "kind": "section" } ] } ] }"#;
    /// A commit, checked against the file just before it.
    fn checked<T: Target + Clone>(
        screen: &mut DmScreen,
        path: &std::path::Path,
        held: Held<T>,
        act: T::Act,
        seed: u64,
    ) -> Result<Committed, Reason>
    where
        T::Act: Clone,
        T::Was: Clone + std::fmt::Debug,
    {
        let (target, was) = (held.target().clone(), held.was().clone());
        let before = fs::read(path)
            .ok()
            .map_or_else(built_in, |bytes| read(&bytes).unwrap());
        let made = screen
            .commit(held, act.clone())
            .map_err(|refused| refused.reason);
        if matches!(made, Ok(Committed::Written | Committed::TabsChanged(_))) {
            let after = read(&fs::read(path).unwrap()).unwrap();
            assert_eq!(
                target.find(&before).as_ref(),
                Some(&was),
                "seed {seed}: a commit writes only over its target as it was held"
            );
            let mut expected = before.clone();
            target.apply(&mut expected, act).expect("it applied");
            // Compared as written: a tile of an unknown kind is written with its place anew.
            assert_eq!(
                String::from_utf8(file::write(&after)).unwrap(),
                String::from_utf8(file::write(&expected)).unwrap(),
                "seed {seed}: and changes only its target"
            );
        }
        made
    }
    let mut written = 0;
    let mut closed = 0;
    let mut refused_changed = 0;
    let mut ended_with_a_drag = 0;
    // Releases of a resize that moved, and of those the ones whose pointer was over another
    // tile (the reach stopped them before it).
    let (mut resized, mut resized_into_a_tile) = (0, 0);
    // Drags dropped as the grid's measures changed under them (the side panel opened).
    let mut remeasured = 0;
    // Two layouts of the grid: a room as wide as the window, and narrower beside a panel.
    let gauges = [
        Gauge {
            viewport: 1376.0,
            column: 100.0,
            row_height: 72.0,
            gap: 16.0,
        },
        Gauge {
            viewport: 1136.0,
            column: 80.0,
            row_height: 72.0,
            gap: 16.0,
        },
    ];
    // Keep the pointer still as Fight moves out of the way, then back into Party's
    // resize before the next frame can draw it.
    {
        let (dir, mut screen) = following();
        let path = dir.path().join(FILE);
        fs::write(&path, first).unwrap();
        screen.read_file();
        let mut mode = Mode::<()>::default();
        let gauge = gauges[0];
        let held = screen.hold(tile_key(&screen, "party")).unwrap();
        mode.go(Move::Arrange, &screen);
        mode.go(
            Move::Grab {
                held: Box::new(held),
                resize: true,
                cell: Cell { col: 3, row: 2 },
                gauge,
            },
            &screen,
        );
        mode.go(
            Move::Over {
                cell: Cell { col: 7, row: 3 },
                gauge,
            },
            &screen,
        );
        let span = |cols| Span { cols, rows: 4 };
        let move_fight = |screen: &mut DmScreen, col| {
            assert_eq!(
                act(
                    screen,
                    |s| tile_key(s, "fight"),
                    OnTile::Move { col, row: 0 }
                ),
                Ok(Committed::Written)
            );
        };
        assert_eq!(mode.drag().unwrap().to().span(), span(4));
        move_fight(&mut screen, 8);
        mode.go(Move::Read, &screen);
        assert_eq!(mode.drag().unwrap().to().span(), span(8));
        move_fight(&mut screen, 6);
        let Release { held, act } = mode.go(Move::Release { gauge }, &screen).unwrap();
        assert_eq!(act, OnTile::Resize(span(6)));
        assert_eq!(
            checked(&mut screen, &path, held, act, 0),
            Ok(Committed::Written)
        );
    }
    // Keep the original walks, then exercise more occupied cells. A resize
    // that stops exactly at its starting edge produces no release to count.
    for seed in 1..=120_u64 {
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let (dir, mut screen) = following();
        let path = dir.path().join(FILE);
        fs::write(&path, first).unwrap();
        let look = |screen: &mut DmScreen| {
            screen.follow(
                Some(dir.path()),
                false,
                true,
                &crate::state_context::StateContext::new(),
            )
        };
        look(&mut screen);
        let mut mode = Mode::<()>::default();
        // The model of the drag: whether it resizes, the grabbed cell from the tile's top left
        // cell, and the measures of its cells.
        let mut grabbed: Option<(bool, (u16, u32), Gauge)> = None;
        // The grid's measures now.
        let mut gauge = gauges[0];
        // Whether the pointer's last cell lay in another tile.
        let mut over_taken = false;
        let mut at = 0_usize;
        // An outside change Splat has not read yet: a commit then finds other bytes.
        let mut unread = false;
        let mut tiles: Vec<Held<TileKey>> = Vec::new();
        let mut tabs: Vec<Held<TabKey>> = Vec::new();
        let mut grids: Vec<Held<GridKey>> = Vec::new();
        let mut seen = screen.revision();
        for step in 0..120 {
            // As the page's poll: a new read (an outside change, a write) is a move of the mode.
            if screen.revision() != seen {
                seen = screen.revision();
                mode.go(Move::Read, &screen);
                if mode.drag().is_none() {
                    grabbed = None;
                }
            }
            let grid_count = screen.screen().map_or(1, |screen| screen.grids().len());
            at = at.min(grid_count - 1);
            let shown = shown_at(&screen, at);
            // A drag is aimed at: in Arrange a grab comes often, and during a drag the pointer
            // and the release do; else any step.
            let roll = match (grabbed.is_some(), mode.arranging()) {
                (true, _) if dice.roll(2) == 0 => 10 + dice.roll(2),
                (false, true) if dice.roll(3) == 0 => 9,
                _ => dice.roll(12),
            };
            match roll {
                // Hold a tile or a grid of the grid shown.
                0 | 1 => {
                    let order = shown.tiles();
                    if !order.is_empty() {
                        let (key, tile) = &order[dice.roll(order.len() as u64) as usize];
                        tiles.extend(screen.hold(key.clone()));
                        if let Some(tab) = tile.tabs().as_slice().last() {
                            tabs.extend(screen.hold(key.tab_key(tab)));
                        }
                    }
                    grids.extend(screen.hold(shown.grid_key()));
                }
                // A change from outside: a tile moved or removed, a grid renamed, read now or not.
                2 | 3 => {
                    let mut outside = fs::read(&path)
                        .ok()
                        .map_or_else(built_in, |bytes| read(&bytes).unwrap());
                    let g = dice.roll(outside.grids().len() as u64) as usize;
                    let grid = &mut outside.grids_mut()[g];
                    match (
                        dice.roll(3),
                        grid.reading_order().first().map(|t| (*t).clone()),
                    ) {
                        (0, Some(tile)) => {
                            let below = Place::new(
                                tile.place.col(),
                                tile.place.row() + 1 + dice.roll(3) as u32,
                                tile.place.span(),
                            )
                            .expect("inside");
                            let to = grid.free_below(below);
                            let _ = grid.apply(Change::Place { tile: tile.id, to });
                        }
                        (1, Some(tile)) => {
                            let _ = grid.apply(Change::Remove(tile.id));
                        }
                        _ => grid.name = format!("Outside {step}"),
                    }
                    fs::write(&path, file::write(&outside)).unwrap();
                    if dice.roll(2) == 0 {
                        look(&mut screen);
                        unread = false;
                    } else {
                        unread = true;
                    }
                }
                // Another grid shows.
                4 => {
                    at = dice.roll(grid_count as u64) as usize;
                    let shown = shown_at(&screen, at);
                    let held = mode.drag().map(|drag| drag.key().grid().clone());
                    mode.go(Move::Shown(shown.grid.id.clone()), &screen);
                    if held.is_some_and(|grid| grid != shown.grid.id) {
                        assert!(
                            mode.drag().is_none(),
                            "seed {seed}: a switch drops the drag"
                        );
                        grabbed = None;
                    }
                }
                // Commit a tile hold with an act.
                5 | 6 if !tiles.is_empty() => {
                    let held = tiles.swap_remove(dice.roll(tiles.len() as u64) as usize);
                    let act = match dice.roll(4) {
                        0 => OnTile::Move {
                            col: dice.roll(10) as u16,
                            row: dice.roll(6) as u32,
                        },
                        1 => OnTile::Resize(Span {
                            cols: 1 + dice.roll(5) as u16,
                            rows: 1 + dice.roll(4) as u32,
                        }),
                        2 => OnTile::Remove,
                        _ => OnTile::add_tab(Kind::Due, None),
                    };
                    let changed = !screen.still_as_held(&held);
                    let made = checked(&mut screen, &path, held, act, seed);
                    if changed {
                        assert!(made.is_err(), "seed {seed}: a changed target is refused");
                        refused_changed += 1;
                    }
                    if matches!(made, Ok(Committed::Written | Committed::TabsChanged(_))) {
                        written += 1;
                        unread = false;
                    }
                }
                // Close a tab held on an earlier step.
                7 if step % 2 == 0 && !tabs.is_empty() => {
                    let held = tabs.swap_remove(dice.roll(tabs.len() as u64) as usize);
                    let changed = !screen.still_as_held(&held);
                    let made = checked(&mut screen, &path, held, OnTab::Remove, seed);
                    if changed {
                        assert!(made.is_err(), "seed {seed}: a changed tab is refused");
                        refused_changed += 1;
                    }
                    if matches!(made, Ok(Committed::TabsChanged(_))) {
                        closed += 1;
                        written += 1;
                        unread = false;
                    }
                }
                // Commit a grid hold: a new name.
                7 if !grids.is_empty() => {
                    let held = grids.swap_remove(dice.roll(grids.len() as u64) as usize);
                    let changed = !screen.still_as_held(&held);
                    let made = checked(
                        &mut screen,
                        &path,
                        held,
                        OnGrid::Rename(format!("Named {step}")),
                        seed,
                    );
                    if changed {
                        assert!(made.is_err(), "seed {seed}: a changed grid is refused");
                    }
                    if made == Ok(Committed::Written) {
                        written += 1;
                        unread = false;
                    }
                }
                // The mode: Arrange, Done, a change away from the grid, a grab, the pointer over a cell,
                // Escape, a release.
                8 => {
                    // During a drag `Arrange` does nothing: Done or leaving the grid, then.
                    let to = match dice.roll(if grabbed.is_some() { 2 } else { 4 }) {
                        0 => Move::Done,
                        1 => Move::NotPlayed,
                        _ => Move::Arrange,
                    };
                    let ends = matches!(to, Move::Done | Move::NotPlayed);
                    if ends && grabbed.is_some() {
                        ended_with_a_drag += 1;
                    }
                    mode.go(to, &screen);
                    if ends {
                        assert!(
                            !mode.arranging(),
                            "seed {seed}: Done and leaving the grid end Arrange, and its drag"
                        );
                        grabbed = None;
                    }
                }
                9 => {
                    let order = shown.tiles();
                    if mode.arranging() && !order.is_empty() {
                        let (key, tile) = &order[dice.roll(order.len() as u64) as usize];
                        // Any cell of the tile.
                        let span = tile.place.span();
                        let off = (
                            dice.roll(u64::from(span.cols)) as u16,
                            dice.roll(u64::from(span.rows)) as u32,
                        );
                        let cell = Cell {
                            col: tile.place.col() + off.0,
                            row: tile.place.row() + off.1,
                        };
                        let resize = dice.roll(2) == 0;
                        if let Some(held) = screen.hold(key.clone()) {
                            mode.go(
                                Move::Grab {
                                    held: Box::new(held),
                                    resize,
                                    cell,
                                    gauge,
                                },
                                &screen,
                            );
                            assert!(mode.drag().is_some(), "seed {seed}: a grab in Arrange");
                            grabbed = Some((resize, off, gauge));
                            over_taken = false;
                        }
                    }
                }
                10 => {
                    // Now and then the measures change before the pointer's event: a drag of
                    // the old ones drops, with no write.
                    if dice.roll(10) == 0 {
                        gauge = gauges[usize::from(gauge == gauges[0])];
                    }
                    if grabbed.is_some_and(|(_, _, made)| made != gauge) {
                        mode.go(
                            Move::Over {
                                cell: Cell { col: 0, row: 0 },
                                gauge,
                            },
                            &screen,
                        );
                        assert!(
                            mode.drag().is_none() && mode.arranging(),
                            "seed {seed}: a drag whose measures changed drops, in Arrange"
                        );
                        grabbed = None;
                        remeasured += 1;
                        continue;
                    }
                    // Aim half the first walks and all the extra walks at a neighbour
                    // when one exists. The reach must stop the resize before it.
                    let others: Vec<Place> = mode.drag().map_or_else(Vec::new, |drag| {
                        shown
                            .tiles()
                            .into_iter()
                            .filter(|(key, _)| key.tile() != drag.key().tile())
                            .map(|(_, tile)| tile.place)
                            .collect()
                    });
                    let cell = if !others.is_empty() && (seed > 60 || dice.roll(2) == 0) {
                        let place = others[dice.roll(others.len() as u64) as usize];
                        let span = place.span();
                        Cell {
                            col: place.col() + dice.roll(u64::from(span.cols)) as u16,
                            row: place.row() + dice.roll(u64::from(span.rows)) as u32,
                        }
                    } else {
                        Cell {
                            col: dice.roll(12) as u16,
                            row: dice.roll(8) as u32,
                        }
                    };
                    over_taken = others.iter().any(|place| {
                        (place.col()..place.col() + place.span().cols).contains(&cell.col)
                            && (place.row()..place.row() + place.span().rows).contains(&cell.row)
                    });
                    mode.go(Move::Over { cell, gauge }, &screen);
                    if let (Some(drag), Some((resize, off, _))) = (mode.drag(), grabbed) {
                        let (to, from) = (drag.to(), drag.from());
                        assert!(to.col() + to.span().cols <= COLUMNS, "inside the columns");
                        if resize {
                            assert_eq!(
                                (to.col(), to.row()),
                                (from.col(), from.row()),
                                "seed {seed}: a resize keeps its corner"
                            );
                        } else {
                            assert_eq!(to.span(), from.span(), "a move keeps the span");
                            // Where no edge stops it, the grabbed cell stays under the pointer.
                            let fits = cell.col >= off.0
                                && cell.col - off.0 + to.span().cols <= COLUMNS
                                && cell.row >= off.1;
                            if fits {
                                assert_eq!(
                                    (to.col() + off.0, to.row() + off.1),
                                    (cell.col, cell.row),
                                    "seed {seed}: the grabbed cell stays under the pointer"
                                );
                            }
                        }
                    }
                }
                _ => {
                    if dice.roll(4) == 0 {
                        let dragging = mode.drag().is_some();
                        mode.go(Move::Escape, &screen);
                        if dragging {
                            assert!(mode.drag().is_none(), "seed {seed}: Escape drops the drag");
                            assert!(mode.arranging(), "seed {seed}: and stays in Arrange");
                        }
                        grabbed = None;
                        continue;
                    }
                    if dice.roll(10) == 0 {
                        gauge = gauges[usize::from(gauge == gauges[0])];
                    }
                    if grabbed.is_some_and(|(_, _, made)| made != gauge) {
                        assert!(
                            mode.go(Move::Release { gauge }, &screen).is_none()
                                && mode.drag().is_none(),
                            "seed {seed}: a release under other measures gives no act"
                        );
                        grabbed = None;
                        remeasured += 1;
                        continue;
                    }
                    let drag = mode.drag().map(|drag| {
                        let free = screen.screen().ok().is_some_and(|read| {
                            read.grids()
                                .iter()
                                .find(|grid| grid.id == *drag.key().grid())
                                .is_some_and(|grid| {
                                    grid.is_free(drag.to(), Some(drag.key().tile()))
                                })
                        });
                        (drag.to() != drag.from(), free)
                    });
                    let release = mode.go(Move::Release { gauge }, &screen);
                    assert!(
                        mode.drag().is_none(),
                        "seed {seed}: a release ends the drag"
                    );
                    grabbed = None;
                    match (release, drag) {
                        (Some(Release { held, act }), Some((true, free))) => {
                            let resize = matches!(act, OnTile::Resize(_));
                            if resize {
                                resized += 1;
                                if over_taken {
                                    resized_into_a_tile += 1;
                                }
                            }
                            let made = checked(&mut screen, &path, held, act, seed);
                            if !unread && (resize || free) {
                                assert_eq!(
                                    made,
                                    Ok(Committed::Written),
                                    "seed {seed}: a drop the grid can take is written"
                                );
                            }
                            if made == Ok(Committed::Written) {
                                written += 1;
                                unread = false;
                            }
                        }
                        (None, Some((true, _))) => {
                            panic!("seed {seed}: a drag that moved gives its act")
                        }
                        (Some(_), _) => panic!("seed {seed}: no release without a moved drag"),
                        (None, _) => {}
                    }
                }
            }
            // A drag is only of the grid shown, and only of a tile as it was held; the model
            // and the mode agree on it.
            if let Some(drag) = mode.drag() {
                assert_eq!(*drag.key().grid(), shown_at(&screen, at).grid.id);
            }
            assert_eq!(
                mode.drag().is_some(),
                grabbed.is_some(),
                "seed {seed}: the model and the mode agree on the drag"
            );
        }
    }
    assert!(written > 150, "the sequences write: {written}");
    assert!(closed > 0, "the sequences close tabs");
    assert!(
        ended_with_a_drag > 4,
        "Done and leaving the grid meet drags: {ended_with_a_drag}"
    );
    assert!(
        refused_changed > 10,
        "and meet changed targets: {refused_changed}"
    );
    assert!(
        remeasured >= 10,
        "drags meet changed measures: {remeasured}"
    );
    assert!(
        resized_into_a_tile >= 10 && resized_into_a_tile * 4 >= resized,
        "a quarter of the resizes are released into another tile: \
         {resized_into_a_tile} of {resized}"
    );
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
          { "id": "c", "col": 0, "row": 5, "cols": 3, "rows": 2, "kind": "dice_tray",
            "faces": [6, 20], "shown": null },
          { "id": "d", "col": 3, "row": 5, "cols": 4, "rows": 5, "kind": "section",
            "heading": "Forced trips", "note": "World/Gate Mechanics.md" },
          { "id": "e", "col": 7, "row": 5, "cols": 4, "rows": 5, "kind": "section",
            "heading": "NPCs" },
          { "id": "f", "col": 0, "row": 10, "cols": 4, "rows": 5, "kind": "section",
            "heading": 3 },
          { "id": "look", "col": 4, "row": 10, "cols": 4, "rows": 6, "kind": "lookup" },
          { "id": "look-2", "col": 8, "row": 10, "cols": 4, "rows": 6, "kind": "lookup",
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
    let Kind::Unknown(unknown) = only_kind(grid.tile(&TileId("c".into())).unwrap()) else {
        panic!("a kind this Splat does not know");
    };
    assert_eq!(unknown.word(), Some("dice_tray"));
    assert_eq!(
        serde_json::to_string(unknown.raw()).unwrap(),
        r#"{"kind":"dice_tray","faces":[6,20],"shown":null}"#,
        "its fields are kept as the file holds them"
    );
    assert_eq!(
        grid.tile(&TileId("c".into())).unwrap().title(),
        crate::screen::Title::Kind("Dice tray".into())
    );
    // A section tile: a note's heading by its path, or this session's heading; its title is
    // the heading's words, and its settings go back to the file as they came.
    let kind = |id: &str| only_kind(grid.tile(&TileId(id.into())).unwrap()).clone();
    let Kind::Section(note) = kind("d") else {
        panic!("a section tile");
    };
    assert_eq!(note.target, Target::Note("World/Gate Mechanics.md".into()));
    assert_eq!(
        kind("d").title(),
        crate::screen::Title::Words("Forced trips".into()),
        "a section's title is the DM's words"
    );
    assert_eq!(
        kind("d").summary().as_deref(),
        Some("Gate Mechanics · Forced trips")
    );
    assert_eq!(
        Kind::Section(Section::this_session("NPCs"))
            .summary()
            .as_deref(),
        Some("This session · NPCs")
    );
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
    // A heading that is not words: kept whole, as a tile whose settings do not read.
    assert!(matches!(
        kind("f"),
        Kind::Unknown(unknown) if matches!(unknown.why(), CannotShow::Unreadable(_))
    ));
    assert_eq!(
        only_kind(grid.tile(&TileId("look".into())).unwrap()),
        &Kind::Lookup
    );
    let Kind::Unknown(second) = only_kind(grid.tile(&TileId("look-2".into())).unwrap()) else {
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
    let newer = read(br#"{ "version": 3, "grids": [] }"#).unwrap_err();
    assert_eq!(newer.line, None);
    assert!(newer.reason.contains("version 3"));
    // No grid at all: one empty grid.
    let empty = read(br#"{ "version": 1, "grids": [] }"#).unwrap();
    assert_eq!(empty.grids().len(), 1);
    assert!(empty.grids()[0].tiles().is_empty());
}

/// The built-in DM screen fills three columns with seven rows each. The same tabs and ids
/// survive the first write.
#[test]
fn the_built_in_screen() {
    let screen = built_in();
    assert_eq!(read(&file::write(&screen)).unwrap(), screen);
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
        [
            ("party", 0, 0),
            ("current-scene", 4, 0),
            ("lookup", 8, 0),
            ("fights-and-groups", 0, 3),
            ("what-happened", 4, 3)
        ],
        "Lookup has a column of its own"
    );
    for (tile, rows) in grid.reading_order().into_iter().zip([3, 3, 7, 4, 4]) {
        assert_eq!(tile.place.span(), Span { cols: 4, rows });
    }
    // The design's list (`docs/design-system.md`, The file), made from the built-in kinds in
    // their order: a kind added to or taken from the built-in screen, or a change of the
    // design's list alone, fails here.
    let named: Vec<&str> = grid
        .reading_order()
        .into_iter()
        .map(|tile| match tile.tabs().as_slice() {
            [tab] if tab.kind() == &Kind::Party => "a party tile",
            [tab] if tab.kind() == &Kind::CurrentScene => "a Current section tile",
            [tab] if tab.kind() == &Kind::Encounters => "an encounter tile",
            [section, rolls] => {
                assert_eq!(section.id().as_str(), "view");
                assert_eq!(
                    section.kind(),
                    &Kind::Section(Section::this_session(crate::sessions::WHAT_HAPPENED))
                );
                assert_eq!(rolls.id().as_str(), "rolls");
                assert_eq!(rolls.kind(), &Kind::Rolls);
                "a tile with `What happened` and `Rolls` tabs"
            }
            [tab] if tab.kind() == &Kind::Lookup => "the Lookup tile",
            other => panic!("built-in tabs the design does not list: {other:?}"),
        })
        .collect();
    let (last, first) = named.split_last().expect("built-in tiles");
    let list = format!("{}, and {last}", first.join(", "));
    let design = include_str!("../../docs/design-system.md").replace("\n  ", " ");
    assert!(
        design.contains(&format!("one grid, `Table`, with {list}.")),
        "the design lists the built-in screen as: {list}"
    );
}

/// The row height: 72 px by default, 48 to 120 px in steps of 4; the grid shown is the one kept
/// while the screen has it.
#[test]
fn settings_come_from_one_place() {
    assert_eq!(settings(&Kept::default()).row_height.px(), 72.0);
    let kept = |px| {
        let mut kept = Kept::default();
        kept.row_height = Some(px);
        kept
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
    let (mut mode, none) = (PageMode::<()>::default(), DmScreen::default());
    kept.show(campaign, &GridId("b".into()), &mut mode, &none);
    assert_eq!(kept.shown(campaign, &screen), 1, "the grid kept is shown");
    assert_eq!(kept.shown(uuid::Uuid::from_u128(2), &screen), 0);
    kept.show(campaign, &GridId("gone".into()), &mut mode, &none);
    assert_eq!(kept.shown(campaign, &screen), 0);
}

/// The grid keeps its columns beside a panel, with a minimum width for small tiles.
#[test]
fn tiles_keep_their_columns_in_a_narrow_viewport() {
    let screen = three_tiles();
    let grid = &screen.grids()[0];
    // 12 columns of 50 and 11 gaps of 16.
    let width = 12.0 * 50.0 + 11.0 * 16.0;
    let tiles = || {
        grid.reading_order()
            .into_iter()
            .map(|tile| (tile.id.clone(), tile.place))
            .collect::<Vec<_>>()
    };
    let (laid, height) = lay(tiles(), width, 72.0, 16.0);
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
    // The grid is as tall as its tallest tile: the section tile, 5 rows.
    assert_eq!(height, 5.0 * 72.0 + 4.0 * 16.0);
    let compact = lay(tiles(), 400.0, 72.0, 16.0);
    assert_eq!(compact, lay(tiles(), MIN_GRID_WIDTH, 72.0, 16.0));
    assert_eq!(compact.1, height);
    let narrow = &compact.0;
    assert_eq!(narrow[0].1.y, narrow[1].1.y);
    assert!(narrow[1].1.x >= narrow[0].1.width + 16.0);
    assert!(narrow[0].1.width < party.width);
    assert!(narrow[2].1.x + narrow[2].1.width > 400.0);
    // The cells the page draws are not places: a cell under the last row a place may start on
    // is still a cell, and the index of taken cells answers for it.
    let mut deep = Grid::new(GridId("deep".into()), "Deep");
    deep.apply(Change::Add(Tile::new(
        TileId("low".into()),
        Place::new(2, 9_999, Span { cols: 3, rows: 2 }).unwrap(),
        Kind::Run,
    )))
    .unwrap();
    let occupied = Occupied::of(&deep);
    assert_eq!(occupied.end(), 10_001);
    assert!(!occupied.is_free(Cell {
        col: 3,
        row: 10_000
    }));
    assert!(occupied.is_free(Cell {
        col: 5,
        row: 10_000
    }));
    assert!(occupied.is_free(Cell {
        col: 0,
        row: 10_001
    }));
    assert_eq!(
        cell_at(70.0, 10_000.0 * 88.0 + 1.0, 50.0, 72.0, 16.0),
        Cell {
            col: 1,
            row: 10_000
        }
    );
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
    let tile = |id: &str| grid.tile(&TileId(id.into())).unwrap();
    let entries = tile("e").tabs();
    let names: Vec<_> = entries
        .as_slice()
        .iter()
        .map(|tab| tab.kind().title().to_string())
        .collect();
    assert_eq!(
        names,
        ["Goblin", "Old Mill"],
        "legacy pins migrate once in their original order"
    );
    assert!(
        tile("none").tabs().as_slice().is_empty(),
        "absent legacy pins leave an empty container"
    );
    let Kind::Unknown(bad) = only_kind(tile("bad")) else {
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
    assert_eq!(tile("e").title(), Title::Kind("Entries".into()));
    let [goblin, mill] = entries.as_slice() else {
        panic!("two pins");
    };
    assert_eq!(
        entries.selected(None).unwrap().tab().id(),
        goblin.id(),
        "first tab with none remembered"
    );
    assert_eq!(
        entries.selected(Some(mill.id())).unwrap().tab().id(),
        mill.id(),
        "remembered tab by ID"
    );
    assert_eq!(
        entries.selected(Some(mill.id())).unwrap().step(1).id(),
        goblin.id(),
        "forward wraps at the last tab"
    );
    assert_eq!(
        entries.selected(Some(goblin.id())).unwrap().step(-1).id(),
        mill.id(),
        "backward wraps at the first tab"
    );
    let mut closed = entries.clone();
    let (removed, next) = closed.close(mill.id()).expect("a current tab can close");
    assert_eq!(removed.id(), mill.id(), "close removes the requested ID");
    assert_eq!(
        next.as_ref(),
        Some(goblin.id()),
        "close at the end chooses the predecessor"
    );
    assert_eq!(
        closed.selected(Some(mill.id())).map(|tab| tab.tab().id()),
        Some(goblin.id()),
        "an absent remembered ID falls back"
    );
    closed.close(goblin.id()).expect("the last tab can close");
    assert!(
        closed.selected(Some(goblin.id())).is_none(),
        "closing the last tab leaves an empty selection"
    );
    let campaign = uuid::Uuid::from_u128(1);
    let (a, b) = (GridId("a".into()), GridId("b".into()));
    let tile = TileId("e".into());
    let previous = serde_json::json!({ "tabs": { (campaign.to_string()): [
        {"grid": "a", "tile": "e", "pin": "6a1b54c4-7f73-4c51-9d3b-6c0b8f5b2f10"}
    ] }});
    let mut kept: Kept = serde_json::from_value(previous).unwrap();
    assert_eq!(
        kept.tab(campaign, &a, &tile),
        Some(mill.id()),
        "the saved legacy pin selects its migrated tab"
    );
    kept.show_tab(campaign, &b, &tile, goblin.id().clone());
    assert_eq!(
        kept.tab(campaign, &a, &tile),
        Some(mill.id()),
        "changing grid B's selection leaves grid A's selection"
    );
    assert_eq!(
        kept.tab(campaign, &b, &tile),
        Some(goblin.id()),
        "grid B stores the new selection"
    );
    assert_eq!(
        kept.tab(uuid::Uuid::from_u128(2), &a, &tile),
        None,
        "another campaign has no saved selection"
    );
    let saved: Kept = serde_json::from_str(&serde_json::to_string(&kept).unwrap()).unwrap();
    assert_eq!(saved, kept, "new IDs round-trip through the UI state");
    // One function resolves a reference: it counts the FILES that have the key or the id. A
    // key that two files have, or an id that two files have (a sync conflict's copy with other
    // numbers), names none of them; a pin of the entry is then by its own id while that is one
    // file's, and an entry whose id two files have cannot be pinned.
    let folder = tempfile::tempdir().unwrap();
    let campaign_folder = tempfile::tempdir().unwrap();
    let note = crate::library::note_text;
    fs::write(
        folder.path().join("Package.md"),
        note("Test", "package", Some("test")),
    )
    .unwrap();
    for (name, key) in [
        ("First", "test:wolf"),
        ("Second", "test:wolf"),
        ("Bear", "test:bear"),
    ] {
        let text = splat::content::formats::patch_model(
            &note(name, "creature", None),
            &[("splat_key", Some(key.into()))],
        )
        .unwrap();
        fs::write(folder.path().join(format!("{name}.md")), text).unwrap();
    }
    // A campaign note's copy with the same id whose key one side changed: the key is one
    // file's, the id two.
    let lynx = note("Lynx", "creature", None);
    for (file, key) in [("Lynx", "test:lynx"), ("Lynx (conflict)", "test:lynx-copy")] {
        let text = splat::content::formats::patch_model(&lynx, &[("splat_key", Some(key.into()))])
            .unwrap();
        fs::write(campaign_folder.path().join(format!("{file}.md")), text).unwrap();
    }
    let owl = note("Owl", "creature", None);
    fs::write(campaign_folder.path().join("Owl.md"), &owl).unwrap();
    fs::write(
        campaign_folder.path().join("Owl (conflict).md"),
        format!("{owl}\nOther numbers.\n"),
    )
    .unwrap();
    let campaign =
        crate::persistence::Campaign::local(uuid::Uuid::new_v4(), "Test", campaign_folder.path());
    let module = crate::library::local_module(folder.path()).unwrap();
    let index = crate::lookup::ContentIndex::load(&[module], Some(&campaign)).unwrap();
    // By the file: the built-in content has an Owl too.
    let at = |name: &str| {
        index
            .items
            .iter()
            .position(|item| item.entry.path == format!("{name}.md"))
            .unwrap()
    };
    let one = |name: &str| match crate::screen::resolve_at(&index, at(name)) {
        Resolved::One(one) => one,
        other => panic!("{name}: {other:?}"),
    };
    let reference =
        |words: &str| -> PinRef { serde_json::from_value(serde_json::json!(words)).unwrap() };
    let first = Pin::of(&index, one("First")).entry;
    assert_eq!(
        first.as_str(),
        index.items[at("First")].entry.id.to_string(),
        "a key that two files have: the entry's own id"
    );
    assert!(matches!(first.resolve(&index), Resolved::One(found) if found.at() == at("First")));
    assert!(
        matches!(reference("test:wolf").resolve(&index), Resolved::Many(files) if files.len() == 2),
        "a kept key that two files have names neither: never a guess"
    );
    let bear = one("Bear");
    assert_eq!(
        Pin::of(&index, bear).entry.as_str(),
        "test:bear",
        "one file: its key"
    );
    // Membership is by the resolved entry: a pin saved by id and the entry found by its key are
    // one tab.
    let by_id = Pin {
        entry: reference(&index.items[at("Bear")].entry.id.to_string()),
        name: "Bear".into(),
        ..Pin::of(&index, bear)
    };
    let by_id = Tabs::single(Kind::Entry(by_id));
    assert_eq!(
        by_id.entry(&index, bear).map(|tab| tab.id()),
        Some(by_id.as_slice()[0].id()),
        "membership uses the resolved entry across different reference spellings"
    );
    // Two files with one id and one key: none is shown, none can be pinned.
    let owl_id = index.items[at("Owl")].entry.id;
    assert!(
        matches!(
            reference(&owl_id.to_string()).resolve(&index),
            Resolved::Many(files) if files.len() == 2
        ),
        "a copy with the same id: {:?}",
        reference(&owl_id.to_string()).resolve(&index)
    );
    assert!(matches!(
        crate::screen::resolve_at(&index, at("Owl")),
        Resolved::Many(_)
    ));
    assert!(
        matches!(
            reference("test:lynx").resolve(&index),
            Resolved::Many(files) if files.len() == 2
        ),
        "a key one file has, on an id two files have: {:?}",
        reference("test:lynx").resolve(&index)
    );
}

/// A DM screen following a campaign root of its own.
/// The party (4 by 3 at 0, 0) and the fight (3 by 2 at 4, 0): a fixed grid for the layout's
/// rules, apart from what the built-in DM screen holds.
fn two_tiles() -> Screen {
    read(
        br#"{ "version": 1, "grids": [ { "id": "table", "name": "Table", "tiles": [
  { "id": "party", "col": 0, "row": 0, "cols": 4, "rows": 3, "kind": "party" },
  { "id": "fight", "col": 4, "row": 0, "cols": 3, "rows": 2, "kind": "run" }
] } ] }"#,
    )
    .expect("the two tiles")
}

/// The party, the fight beside it and a section tile at the fight's right, 5 rows tall: a
/// fixed grid, so a new built-in kind does not move these tests' tiles.
fn three_tiles() -> Screen {
    read(
        br#"{ "version": 1, "grids": [ { "id": "table", "name": "Table", "tiles": [
  { "id": "party", "col": 0, "row": 0, "cols": 4, "rows": 3, "kind": "party" },
  { "id": "fight", "col": 4, "row": 0, "cols": 3, "rows": 2, "kind": "run" },
  { "id": "what-happened", "col": 7, "row": 0, "cols": 4, "rows": 5, "kind": "section",
    "heading": "What happened" }
] } ] }"#,
    )
    .expect("the three tiles")
}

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

/// The shared footer's text and first Undo ticket.
fn footer_of(screen: &DmScreen) -> (Vec<String>, Option<crate::design::results::Ticket>) {
    use crate::design::outcome::{Messages, PaneFrame};
    let frame = PaneFrame::new();
    let mut messages = Messages::new();
    screen.footer(&frame, &mut messages, FooterAct::Undo);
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

const CAMPAIGN: uuid::Uuid = uuid::Uuid::from_u128(1);

/// Grid `at` as the page would show it: the only maker of keys.
fn shown_at(screen: &DmScreen, at: usize) -> ShownGrid {
    let mut kept = Kept::default();
    kept.show(
        CAMPAIGN,
        &grid_id(screen, at),
        &mut PageMode::<()>::default(),
        screen,
    );
    match screen.view(Some(CAMPAIGN), true, &kept) {
        Some(View::Grid(shown)) => shown,
        _ => panic!("a grid"),
    }
}

/// The key of tile `id` of the first grid.
fn tile_key(screen: &DmScreen, id: &str) -> TileKey {
    shown_at(screen, 0)
        .tiles()
        .into_iter()
        .find(|(_, tile)| tile.id.0 == id)
        .map(|(key, _)| key)
        .expect("the tile")
}

/// Hold `target` and commit `act` in one go, as a one-event act does.
fn act<T: super::hold::Target>(
    screen: &mut DmScreen,
    target: impl FnOnce(&DmScreen) -> T,
    act: T::Act,
) -> Result<Committed, Reason> {
    let target = target(screen);
    let held = screen.hold(target).ok_or(Reason::Gone)?;
    screen.commit(held, act).map_err(|refused| refused.reason)
}

/// A later change to the same tile replaces its ticket. An unrelated change stays
/// when Undo puts a tile back. A refused act writes nothing and keeps every ticket.
#[test]
fn each_tile_keeps_its_last_undo() {
    const LAYOUT: &[u8] = br#"{"version":2,"grids":[{"id":"table","name":"Table","tiles":[
        {"id":"party","col":0,"row":0,"cols":4,"rows":3,"tabs":[{"id":"a","kind":"party"}]},
        {"id":"fight","col":4,"row":0,"cols":4,"rows":3,"tabs":[{"id":"b","kind":"run"}]}
    ]}]}"#;
    let (dir, mut screen) = following();
    let path = dir.path().join(FILE);
    let disk = || fs::read(&path).ok();
    assert_eq!(disk(), None, "the built-in DM screen writes no file");
    fs::write(&path, LAYOUT).unwrap();
    screen.read_file();
    let mut tickets = Vec::new();
    // A: remove the fight. B: move the party. C: add a grid.
    for step in 0..3 {
        let made = match step {
            0 => act(&mut screen, |s| tile_key(s, "fight"), OnTile::Remove),
            1 => act(
                &mut screen,
                |s| tile_key(s, "party"),
                OnTile::Move { col: 2, row: 3 },
            ),
            _ => act(
                &mut screen,
                |s| shown_at(s, 0).screen_key(),
                OnScreen::AddGrid(GridId("second".into())),
            ),
        };
        assert_eq!(made, Ok(Committed::Written));
        let (words, ticket) = footer_of(&screen);
        assert_eq!(words.len(), step + 1, "one line per change: {words:?}");
        tickets.push(ticket.expect("its Undo"));
        assert_eq!(
            read(&disk().unwrap()).unwrap(),
            screen.screen().unwrap().clone(),
            "what shows is what the file holds"
        );
    }
    let (words, _) = footer_of(&screen);
    assert_eq!(
        words,
        ["Added “Grid 2”.", "Moved “Party”.", "Removed tile “Fight”."]
    );
    // D: a new span for the party, replacing B alone.
    let before_resize = disk();
    assert_eq!(
        act(
            &mut screen,
            |s| tile_key(s, "party"),
            OnTile::Resize(Span { cols: 5, rows: 3 }),
        ),
        Ok(Committed::Written)
    );
    assert_ne!(disk(), before_resize);
    tickets.push(footer_of(&screen).1.unwrap());
    // A refused act writes nothing.
    let held = disk();
    assert_eq!(
        act(
            &mut screen,
            |s| shown_at(s, 0).grid_key(),
            OnGrid::Rename("  ".into())
        ),
        Err(Reason::Rule(Why::BlankName))
    );
    assert_eq!(
        act(
            &mut screen,
            |s| tile_key(s, "party"),
            OnTile::Move { col: 10, row: 0 }
        ),
        Err(Reason::Rule(Why::Outside)),
        "a place past the columns"
    );
    assert_eq!(disk(), held, "a refused act writes nothing");
    assert!(
        footer_of(&screen).1.is_some(),
        "and keeps the Undo it found"
    );
    assert_eq!(footer_of(&screen).0.len(), 3);
    let [remove, moved, added, resize] = tickets.try_into().unwrap();
    let restored = Undone::PutBack(Shows::Nothing);
    assert_eq!(screen.undo(moved), Undone::Gone);
    assert_eq!(disk(), held, "the replaced ticket cannot write");
    assert_eq!(screen.undo(resize), restored);
    assert_eq!(disk(), before_resize, "the exact bytes from before D");
    assert_eq!(screen.undo(remove), restored);
    assert_eq!(footer_of(&screen).0, ["Added “Grid 2”."]);
    assert_eq!(screen.undo(added), restored);
    let mut expected = read(LAYOUT).unwrap();
    expected.grids_mut()[0]
        .apply(Change::Place {
            tile: TileId("party".into()),
            to: Place::new(2, 3, Span { cols: 4, rows: 3 }).unwrap(),
        })
        .unwrap();
    assert_eq!(read(&disk().unwrap()).unwrap(), expected, "B stays");
    assert!(footer_of(&screen).0.is_empty(), "each Undo ends its line");

    // A blocked Undo preserves the occupying tile and can be tried after its move is undone.
    fs::write(&path, LAYOUT).unwrap();
    screen.read_file();
    act(&mut screen, |s| tile_key(s, "fight"), OnTile::Remove).unwrap();
    let remove = footer_of(&screen).1.unwrap();
    act(
        &mut screen,
        |s| tile_key(s, "party"),
        OnTile::Move { col: 4, row: 0 },
    )
    .unwrap();
    let moved = footer_of(&screen).1.unwrap();
    let occupied = disk();
    assert_eq!(screen.undo(remove), Undone::Blocked);
    assert_eq!(disk(), occupied);
    assert!(
        footer_of(&screen)
            .0
            .iter()
            .any(|line| line.contains("Another tile uses this space"))
    );
    assert_eq!(screen.undo(moved), restored);
    assert_eq!(screen.undo(footer_of(&screen).1.unwrap()), restored);
    assert_eq!(disk().as_deref(), Some(LAYOUT), "the hand-written file");

    // Two tiles with the same title can be removed and restored in either order.
    let twins = std::str::from_utf8(LAYOUT)
        .unwrap()
        .replace("\"run\"", "\"party\"");
    fs::write(&path, &twins).unwrap();
    screen.read_file();
    act(&mut screen, |s| tile_key(s, "party"), OnTile::Remove).unwrap();
    let left = footer_of(&screen).1.unwrap();
    act(&mut screen, |s| tile_key(s, "fight"), OnTile::Remove).unwrap();
    let (lines, right) = footer_of(&screen);
    assert_eq!(lines.len(), 2);
    assert!(lines[0].contains("column 5") && lines[1].contains("column 1"));
    assert_eq!(screen.undo(left), restored);
    assert_eq!(screen.screen().unwrap().grids()[0].tiles()[0].id.0, "party");
    assert_eq!(screen.undo(right.unwrap()), restored);
    assert_eq!(disk().as_deref(), Some(twins.as_bytes()));

    // The first act's Undo takes the file away again.
    let (dir2, mut fresh) = following();
    act(&mut fresh, |s| tile_key(s, "party"), OnTile::Remove).unwrap();
    let file = dir2.path().join(FILE);
    assert!(file.exists());
    let ticket = footer_of(&fresh).1.unwrap();
    assert_eq!(fresh.undo(ticket), Undone::PutBack(Shows::Nothing));
    assert!(!file.exists(), "no file, as before the first act");
    assert_eq!(fresh.screen().unwrap().clone(), built_in());

    // A warning belongs to the write that landed, including Undo's removal of the file.
    let notices = |screen: &DmScreen| {
        footer_of(screen)
            .0
            .join(" ")
            .matches("did not confirm")
            .count()
    };
    splat_campaign::file_batch::fail_folder_sync(true);
    act(&mut fresh, |s| tile_key(s, "party"), OnTile::Remove).unwrap();
    let saved = notices(&fresh);
    let first = footer_of(&fresh).1.unwrap();
    splat_campaign::file_batch::fail_folder_sync(false);
    fresh.undo(first);
    let cleared = notices(&fresh);
    act(&mut fresh, |s| tile_key(s, "party"), OnTile::Remove).unwrap();
    let second = footer_of(&fresh).1.unwrap();
    splat_campaign::file_batch::fail_folder_sync(true);
    fresh.undo(second);
    splat_campaign::file_batch::fail_folder_sync(false);
    assert_eq!(
        (
            saved,
            cleared,
            notices(&fresh),
            footer_of(&fresh).1.is_none(),
            file.exists()
        ),
        (1, 0, 1, true, false),
        "Screen reports each completed write once and spends Undo"
    );
}

/// A change from outside: a write over it refuses and keeps it, says so, and shows what the file
/// holds; an Undo over it puts nothing back, says why and uses up its ticket. An Undo the system
/// refused keeps its ticket and says so in its own words, and works when pressed again.
#[test]
fn a_write_keeps_a_change_from_outside() {
    let (dir, mut screen) = following();
    let path = dir.path().join(FILE);
    let rename = |screen: &mut DmScreen, name: &str| {
        act(
            screen,
            |s| shown_at(s, 0).grid_key(),
            OnGrid::Rename(name.into()),
        )
    };
    rename(&mut screen, "Night").unwrap();
    let ticket = footer_of(&screen).1.unwrap();
    let outside = fs::read_to_string(&path).unwrap().replace("Night", "Dawn");
    fs::write(&path, &outside).unwrap();
    // The Undo finds other bytes than its act wrote: nothing goes back.
    assert_eq!(screen.undo(ticket), Undone::NothingPutBack);
    assert_eq!(fs::read_to_string(&path).unwrap(), outside);
    let (words, ticket) = footer_of(&screen);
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
    assert!(footer_of(&screen).1.is_none());
    rename(&mut screen, "Evening").unwrap();
    let ticket = footer_of(&screen).1.unwrap();
    fs::remove_file(&path).unwrap();
    let undone = screen.undo(ticket);
    let (words, ticket) = footer_of(&screen);
    assert!(
        undone == Undone::NothingPutBack
            && ticket.is_none()
            && words
                .iter()
                .any(|word| word.contains("Splat cannot find DM screen.json."))
            && !path.exists(),
        "A missing screen ends Undo and names the file: {words:?}"
    );
    // A write over a change Splat has not read yet keeps it and says so.
    let (dir, mut screen) = following();
    let path = dir.path().join(FILE);
    rename(&mut screen, "Night").unwrap();
    let outside = fs::read_to_string(&path).unwrap().replace("Night", "Dawn");
    fs::write(&path, &outside).unwrap();
    let held = screen.hold(shown_at(&screen, 0).screen_key()).unwrap();
    let Err(refused) = screen.commit(held, OnScreen::AddGrid(GridId("second".into()))) else {
        panic!("a write over an outside change is refused");
    };
    assert_eq!(
        refused.reason,
        Reason::Changed,
        "the screen it held changed outside"
    );
    assert!(
        refused.held_back.is_some(),
        "the hold comes back, as the screen is now"
    );
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        outside,
        "the outside bytes stay"
    );
    assert_eq!(screen.screen().unwrap().grids()[0].name, "Dawn", "and show");
    let (words, ticket) = footer_of(&screen);
    assert_eq!(
        words,
        ["DM screen.json changed outside Splat. Your last change was not saved."],
        "the conflict is said, and the older Undo ended with the outside change"
    );
    assert!(ticket.is_none());
    // The system refuses an Undo's write (a folder Splat may not write in): its ticket stays.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let (dir, mut screen) = following();
        let path = dir.path().join(FILE);
        rename(&mut screen, "Night").unwrap();
        let written = fs::read(&path).unwrap();
        let ticket = footer_of(&screen).1.unwrap();
        let open = fs::metadata(dir.path()).unwrap().permissions();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o555)).unwrap();
        let undone = screen.undo(ticket);
        fs::set_permissions(dir.path(), open).unwrap();
        // A user who may write anywhere (root) writes it: then it is put back.
        if undone != Undone::PutBack(Shows::Nothing) {
            assert_eq!(undone, Undone::NotSaved);
            assert_eq!(fs::read(&path).unwrap(), written, "nothing changed");
            let (words, again) = footer_of(&screen);
            assert!(
                words
                    .iter()
                    .any(|words| words.starts_with("Splat could not put DM screen.json back")),
                "in its own words: {words:?}"
            );
            // The cause in plain words, from the error's kind: never the system's number. The
            // rename made the file, so its Undo deletes it: the words name that act.
            assert!(
                words
                    .iter()
                    .any(|words| words.contains("Splat has no permission to delete ")
                        && words.contains("DM screen.json. Give your user account permission")),
                "plain-cause: {words:?}"
            );
            assert!(
                words.iter().all(|words| !words.contains("os error")),
                "no-number: {words:?}"
            );
            assert!(
                !words
                    .iter()
                    .any(|words| words.starts_with("Nothing was put back")),
                "never a refusal beside a live Undo: {words:?}"
            );
            assert_eq!(
                screen.undo(again.expect("its Undo stays")),
                Undone::PutBack(Shows::Nothing)
            );
        }
        // The file cannot be read for a moment (a sync tool between its two steps): an Undo
        // puts nothing back and keeps its ticket, and a commit keeps its hold; neither takes
        // a failed read for other bytes.
        let (dir, mut screen) = following();
        let path = dir.path().join(FILE);
        rename(&mut screen, "Night").unwrap();
        let written = fs::read(&path).unwrap();
        let ticket = footer_of(&screen).1.unwrap();
        let readable = fs::metadata(&path).unwrap().permissions();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        // A user who may read anything (root) reads it: then there is nothing to check.
        if fs::read(&path).is_err() {
            assert_eq!(
                screen.undo(ticket),
                Undone::NotRead,
                "an Undo over a file it cannot read puts nothing back"
            );
            let held = screen.hold(shown_at(&screen, 0).grid_key()).unwrap();
            let Err(refused) = screen.commit(held, OnGrid::Rename("Dawn".into())) else {
                panic!("a commit over a file it cannot read is refused");
            };
            assert_eq!(refused.reason, Reason::Unreadable, "and says so");
            assert!(
                refused.held_back.is_some(),
                "a commit over a file it cannot read keeps its hold"
            );
            fs::set_permissions(&path, readable).unwrap();
            assert_eq!(fs::read(&path).unwrap(), written, "nothing was written");
            let (words, again) = footer_of(&screen);
            assert!(
                words
                    .iter()
                    .any(|words| words.starts_with("Splat could not read DM screen.json")),
                "in its own words: {words:?}"
            );
            assert!(
                words
                    .iter()
                    .any(|words| words.contains("Splat has no permission to do this.")),
                "plain-read-cause: {words:?}"
            );
            assert!(
                words.iter().all(|words| !words.contains("os error")),
                "no-read-number: {words:?}"
            );
            assert_eq!(
                screen.undo(again.expect("an Undo over a file it cannot read stays")),
                Undone::PutBack(Shows::Nothing)
            );
        }
    }
    // A file that does not parse for a moment: `Gone` is only for a file that parses and has
    // no such target, so the hold stays, and writes once the file parses again.
    let (dir, mut screen) = following();
    let path = dir.path().join(FILE);
    rename(&mut screen, "Night").unwrap();
    let good = fs::read(&path).unwrap();
    let held = screen.hold(shown_at(&screen, 0).grid_key()).unwrap();
    fs::write(&path, br#"{ "version": 1, "grids": ["#).unwrap();
    let Err(refused) = screen.commit(held, OnGrid::Rename("Dawn".into())) else {
        panic!("a commit over a file that does not parse is refused");
    };
    assert_eq!(
        refused.reason,
        Reason::Unreadable,
        "a file that does not parse is not a gone grid"
    );
    let held = refused
        .held_back
        .expect("a file that does not parse keeps the hold");
    fs::write(&path, &good).unwrap();
    screen.read_file();
    assert_eq!(
        screen.commit(held, OnGrid::Rename("Dawn".into())).ok(),
        Some(Committed::Written)
    );
}

/// Every field this Splat does not know, at every level of generated files (the file's, a
/// grid's, a known tile's, an entry tile's pin's, and every field of a tile of an unknown kind,
/// also one whose id the load repaired), is still in the file with its value after any one act
/// and its write.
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
                let kind = ["party", "run", "section", "due", "quick-actions", "entries"]
                    [dice.roll(6) as usize];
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
                // A quick-action tile's chosen actions, in their order; now and then one that
                // does not read, which keeps the whole tile as it is.
                if kind == "quick-actions" {
                    tile["actions"] = match dice.roll(4) {
                        0 => json!([{ "tracker": 3 }]),
                        _ => json!([
                            { "tracker": "seals", "for": format!("G{g}"), "label": "Take seal", "does": { "add": 1 } },
                            { "tracker": "race_clock", "label": format!("Enter room {t}"), "does": { "add": t } },
                        ]),
                    };
                }
                if kind == "entries" {
                    tile["pins"] = json!([{
                        "entry": format!("srd:creature/c{g}{t}"), "name": "Goblin",
                        "later_pin": { "seed": seed },
                    }]);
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
        let shown = shown_at(&screen, 0);
        let made = match dice.roll(3) {
            0 => act(
                &mut screen,
                |_| shown.screen_key(),
                OnScreen::AddGrid(GridId("added".into())),
            ),
            1 => act(
                &mut screen,
                |_| shown.grid_key(),
                OnGrid::Rename("Renamed".into()),
            ),
            _ => {
                let (key, tile) = shown.tiles().swap_remove(0);
                let to = shown
                    .grid
                    .free_below(Place::new(0, 20, tile.place.span()).expect("inside"));
                act(
                    &mut screen,
                    |_| key,
                    OnTile::Move {
                        col: to.col(),
                        row: to.row(),
                    },
                )
            }
        };
        assert_eq!(
            made,
            Ok(Committed::Written),
            "seed {seed}: the act is written"
        );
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
                    .find(|kept| {
                        kept["later_tile"] == tile["later_tile"]
                            || kept["tabs"][0]["later_tile"] == tile["later_tile"]
                    })
                    .unwrap_or_else(|| {
                        panic!("seed {seed}: the tile's field {}", tile["later_tile"])
                    });
                let tabs = kept["tabs"]
                    .as_array()
                    .expect("the converted tile has a tab list");
                let [content] = tabs.as_slice() else {
                    panic!("seed {seed}: one converted tab");
                };
                if tile["kind"] == "entries" {
                    assert_eq!(
                        content["kind"], "entry",
                        "each legacy pin has its own Entry tab"
                    );
                    assert_eq!(
                        content["pin"], tile["pins"][0],
                        "seed {seed}: the whole pin is preserved"
                    );
                } else {
                    for field in ["kind", "heading", "later_list", "actions"] {
                        assert_eq!(
                            content.get(field),
                            tile.get(field),
                            "seed {seed}: preserved {field} of {}",
                            tile["later_tile"]
                        );
                    }
                }
            }
        }
    }
}

/// A settings draft holds its tile as it began: saved over a change it did not see, it comes
/// back (and then holds that change); over a tile gone, or with another kind, it comes back as
/// gone or refused; a draft of another campaign's tile is never issued here.
#[test]
fn a_settings_draft_writes_only_over_what_it_saw() {
    let (dir, mut screen) = following();
    let path = dir.path().join(FILE);
    let tile = tile_key(&screen, "what-happened");
    let fight = tile.tab_key(&screen.tile(&tile).unwrap().tabs().as_slice()[0]);
    let unchanged = || Section::this_session(crate::sessions::WHAT_HAPPENED);
    let mut draft = screen
        .tab_settings::<Section, _>(fight.clone(), |_| ())
        .expect("a draft");
    // Unchanged: the same settings write nothing and the draft is done.
    assert_eq!(
        screen.commit_pending(&mut draft, unchanged()),
        Ok(Committed::Unchanged)
    );
    assert!(!path.exists(), "the same settings write nothing");
    // A sync changes the tile's fields after the draft began.
    let mut draft = screen
        .tab_settings::<Section, _>(fight.clone(), |_| ())
        .expect("a draft");
    fs::write(
        &path,
        br#"{ "version": 1, "grids": [ { "id": "table", "name": "Table", "tiles": [
          { "id": "party", "col": 0, "row": 0, "cols": 4, "rows": 3, "kind": "party" },
          { "id": "what-happened", "col": 4, "row": 0, "cols": 4, "rows": 4, "kind": "section", "heading": "What happened", "later": 1 }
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
    assert_eq!(
        screen.commit_pending(&mut draft, unchanged()),
        Err(Reason::Changed),
        "a draft over a change it did not see is refused, and says so"
    );
    assert_eq!(fs::read(&path).unwrap(), held, "and nothing was written");
    // Kept on, it holds the change: a second Save is the DM's knowing choice.
    assert!(draft.target_here());
    assert!(screen.commit_pending(&mut draft, unchanged()).is_ok());
    // A hand edit that the lenient load repairs to the same tile (a row of `-1` loads at row 0)
    // is still a change of what the file said: a draft begun before it is refused.
    let mut draft = screen
        .tab_settings::<Section, _>(fight.clone(), |_| ())
        .expect("a draft");
    let before = screen.screen().unwrap().grids()[0].tiles().to_vec();
    // The second Save above was the same settings, so the file is still the sync's text.
    let edited = fs::read_to_string(&path)
        .unwrap()
        .replace(r#""col": 4, "row": 0"#, r#""col": 4, "row": -1"#);
    fs::write(&path, &edited).unwrap();
    screen.follow(
        Some(dir.path()),
        false,
        true,
        &crate::state_context::StateContext::new(),
    );
    let places = |tiles: &[crate::screen::Tile]| {
        tiles
            .iter()
            .map(|tile| (tile.id.clone(), tile.place))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        places(screen.screen().unwrap().grids()[0].tiles()),
        places(&before),
        "the load repairs the row to where it was"
    );
    assert_eq!(
        screen.commit_pending(&mut draft, unchanged()),
        Err(Reason::Changed),
        "a draft begun before a repaired hand edit is refused"
    );
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        edited,
        "and the edit stays"
    );
    // Splat's own write of the whole file puts the repaired tile in its own form: a draft of it
    // begun before is not refused for that.
    let mut draft = screen
        .tab_settings::<Section, _>(fight.clone(), |_| ())
        .expect("a draft");
    let party = screen.hold(tile_key(&screen, "party")).expect("the party");
    assert_eq!(
        screen.commit(party, OnTile::Move { col: 0, row: 4 }).ok(),
        Some(Committed::Written)
    );
    assert!(!fs::read_to_string(&path).unwrap().contains(r#""row": -1"#));
    assert_eq!(
        screen.commit_pending(&mut draft, unchanged()),
        Ok(Committed::Unchanged),
        "a draft is not refused for Splat's own write of its tile"
    );
    // A draft begun after that write, and a sync that puts the hand edit back before its Save:
    // the file said other words for the tile, so the Save is refused and the edit stays.
    let mut draft = screen
        .tab_settings::<Section, _>(fight.clone(), |_| ())
        .expect("a draft");
    let synced = fs::read_to_string(&path)
        .unwrap()
        .replace(r#""col":4,"row":0"#, r#""col":4,"row":-1"#);
    fs::write(&path, &synced).unwrap();
    screen.follow(
        Some(dir.path()),
        false,
        true,
        &crate::state_context::StateContext::new(),
    );
    assert_eq!(
        screen.commit_pending(&mut draft, unchanged()),
        Err(Reason::Changed),
        "a draft over words the file said again is refused"
    );
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        synced,
        "and the sync's words stay"
    );
    // Settings of another kind are refused; a tile that is gone ends the draft's hold.
    let mut draft = screen
        .tab_settings::<Section, _>(fight.clone(), |_| ())
        .expect("a draft");
    assert!(
        screen
            .tab_settings::<QuickActions, _>(fight.clone(), |_| ())
            .is_none(),
        "a Section tab cannot issue a Quick actions hold"
    );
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
    assert_eq!(
        screen.commit_pending(&mut draft, unchanged()),
        Err(Reason::Gone)
    );
    assert!(!draft.target_here(), "only Discard is left");
    // Another campaign's DM screen issues no draft for this tile.
    let (_other, elsewhere) = following();
    assert!(
        elsewhere
            .tab_settings::<Section, _>(fight, |_| ())
            .is_none()
    );
}

/// An Undo belongs to its campaign's DM screen: after a switch to another campaign whose file
/// holds the same bytes, the old ticket reaches nothing there (and never deletes its file).
#[test]
fn an_undo_never_reaches_another_campaigns_file() {
    let (a, mut screen) = following();
    act(
        &mut screen,
        |s| shown_at(s, 0).grid_key(),
        OnGrid::Rename("Night".into()),
    )
    .unwrap();
    let ticket = footer_of(&screen).1.expect("its Undo");
    let b = tempfile::tempdir().unwrap();
    let bytes = fs::read(a.path().join(FILE)).unwrap();
    fs::write(b.path().join(FILE), &bytes).unwrap();
    screen.follow(
        Some(b.path()),
        false,
        false,
        &crate::state_context::StateContext::new(),
    );
    assert_eq!(screen.undo(ticket), Undone::Gone);
    assert_eq!(
        fs::read(b.path().join(FILE)).ok(),
        Some(bytes),
        "the other campaign's file is as it was"
    );
}

/// The last grid stays, and another grid can go.
#[test]
fn a_screen_keeps_one_grid() {
    let (_dir, mut screen) = following();
    assert_eq!(
        act(&mut screen, |s| shown_at(s, 0).grid_key(), OnGrid::Remove),
        Err(Reason::Rule(Why::LastGrid)),
        "A DM screen has at least one grid."
    );
    act(
        &mut screen,
        |s| shown_at(s, 0).screen_key(),
        OnScreen::AddGrid(GridId("second".into())),
    )
    .unwrap();
    assert_eq!(
        act(&mut screen, |s| shown_at(s, 1).grid_key(), OnGrid::Remove),
        Ok(Committed::Written)
    );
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

#[test]
fn opening_a_legacy_screen_advances_to_tab_ids() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE);
    fs::write(
        &path,
        br#"{"version":1,"grids":[{"id":"table","name":"Table","tiles":[
        {"id":"pins","col":0,"row":0,"cols":4,"rows":4,"kind":"entries","pins":[
            {"entry":"srd:creature/goblin","name":"Goblin"},
            {"entry":"srd:creature/owl","name":"Owl"}]},
        {"id":"bad","col":4,"row":0,"cols":4,"rows":4,"kind":"entries","pins":3,
            "later":{"check":true}}]}]}"#,
    )
    .unwrap();
    let mut screen = DmScreen::default();
    screen.follow(
        Some(dir.path()),
        false,
        false,
        &crate::state_context::StateContext::new(),
    );
    let mut written: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(
        written["version"], 2,
        "opening the campaign advances its legacy file"
    );
    let ids: Vec<_> = written["grids"][0]["tiles"][0]["tabs"]
        .as_array()
        .expect("the converted tab list")
        .iter()
        .map(|tab| tab["id"].as_str().expect("a saved tab ID"))
        .collect();
    assert_eq!(
        ids,
        ["entry:srd:creature/goblin", "entry:srd:creature/owl"],
        "legacy IDs encode the pin references in file order"
    );
    assert!(
        matches!(
            only_kind(screen.screen().unwrap().grids()[0].tile(&TileId("bad".into())).unwrap()),
            Kind::Unknown(bad) if matches!(bad.why(), CannotShow::Unreadable(_))
        ),
        "a converted unreadable pin list keeps its parse error"
    );
    written["grids"][0]["tiles"][1]["tabs"][0]["pins"] = serde_json::json!([
        {"entry":"srd:creature/wolf","name":"Wolf"}
    ]);
    fs::write(&path, serde_json::to_vec(&written).unwrap()).unwrap();
    screen.read_file();
    let repaired = screen.screen().unwrap().grids()[0]
        .tile(&TileId("bad".into()))
        .unwrap();
    assert!(
        matches!(only_kind(repaired), Kind::Entry(pin) if pin.name == "Wolf"),
        "a corrected legacy pin list opens as entry tabs"
    );
    assert_eq!(
        repaired.extra.get("later"),
        Some(&serde_json::json!({"check":true})),
        "a repaired entry tile keeps its other fields"
    );
}

#[test]
fn a_tab_that_does_not_fit_is_refused_before_writing() {
    let (dir, mut screen) = following();
    let path = dir.path().join(FILE);
    let before = br#"{"version":2,"grids":[{"id":"table","name":"Table","tiles":[
        {"id":"short","col":0,"row":0,"cols":4,"rows":3,"tabs":[{"id":"party","kind":"party"}]}]}]}"#;
    fs::write(&path, before).unwrap();
    screen.read_file();
    assert_eq!(
        act(
            &mut screen,
            |screen| tile_key(screen, "short"),
            OnTile::add_tab(Kind::Lookup, None)
        ),
        Err(Reason::Rule(Why::Grid(Refused::UnderLeast))),
        "a background tab must fit before it is written"
    );
    assert_eq!(
        fs::read(path).unwrap(),
        before,
        "refusing the oversized tab preserves the original bytes"
    );
}
