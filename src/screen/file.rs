//! `DM screen.json`: its serde types, the lenient load, the whole file as Splat writes it, and
//! the built-in DM screen a campaign has before its file is first written.
//!
//! ```json
//! {
//!   "version": 1,
//!   "grids": [
//!     {
//!       "id": "table",
//!       "name": "Table",
//!       "tiles": [
//!         {"id":"party","col":0,"row":0,"cols":4,"rows":3,"kind":"party"}
//!       ]
//!     }
//!   ]
//! }
//! ```
//!
//! A tile's `kind` and that kind's settings are its other fields. Every level keeps the fields
//! this Splat does not know (a newer Splat on another computer wrote them): the file's, a
//! grid's, a tile's; a tile of a kind this Splat does not know is kept whole
//! ([`super::Unknown`]), and only its id and place are written anew. Key order and whitespace
//! of what Splat writes are not words: Splat writes the file whole, two spaces deep, one line
//! for each tile.
use super::{Change, Grid, GridId, Kind, Place, Screen, Tile, TileId, Unreadable};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{Map, Value};

/// The version of the file this Splat reads and writes.
pub const VERSION: u32 = 1;

/// The file, read for its faults: a field of the wrong type stops the read with its line.
#[derive(Debug, Deserialize)]
struct File {
    version: u32,
    grids: Vec<FileGrid>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Debug, Deserialize)]
struct FileGrid {
    id: String,
    name: String,
    #[serde(default)]
    tiles: Vec<FileTile>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

/// A tile as the file holds it. Its place is read as any whole number, so a place outside the
/// grid is brought inside it rather than refused.
#[derive(Debug, Deserialize)]
struct FileTile {
    id: String,
    col: i64,
    row: i64,
    cols: i64,
    rows: i64,
}

/// The same file's tiles, each as the whole object the file holds (read once the typed read
/// worked, so a fault keeps the line the typed read gave).
#[derive(Deserialize)]
struct RawFile {
    grids: Vec<RawGrid>,
}

#[derive(Deserialize)]
struct RawGrid {
    #[serde(default)]
    tiles: Vec<Map<String, Value>>,
}

/// The kinds the built-in DM screen holds, in reading order: each takes the first free place of
/// its default span. A built kind joins it with one line here.
const BUILT_IN: &[fn() -> Kind] = &[
    || Kind::Party,
    || Kind::Encounters,
    || Kind::Section(super::Section::this_session(crate::sessions::WHAT_HAPPENED)),
    || Kind::Lookup,
];

/// The DM screen of a campaign that has no `DM screen.json`: one grid, `Table`, with the
/// built-in tiles ([`BUILT_IN`]). It is first written by the DM's first arrange act.
pub fn built_in() -> Screen {
    let mut grid = Grid::new(GridId("table".to_owned()), "Table");
    for kind in BUILT_IN.iter().map(|kind| kind()) {
        let place = grid.first_free(kind.spec().default);
        let id = TileId(
            kind.title()
                .words()
                .to_lowercase()
                .replace(char::is_whitespace, "-"),
        );
        grid.apply(Change::Add(Tile::new(id, place, kind)))
            .expect("a first free place is free");
    }
    Screen::new(vec![grid])
}

/// Read the file's bytes: the DM screen they hold, or why they cannot be read. The load is
/// lenient where the design says so, and these changes are not written until the DM's next act:
/// a place outside the 12 columns is brought inside them (and up to its kind's least span); a
/// tile that shares a cell with an earlier one moves down to the first free rows; a second tile
/// of a grid, or a second grid, with one id gets a new one; a file with no grid has one empty
/// grid; a second Lookup tile on one grid is kept whole, as a tile this Splat cannot show, and
/// says so in its place. Two grids may each have a tile of one id (the window keeps their state apart by
/// `TileKey`).
pub fn read(bytes: &[u8]) -> Result<Screen, Unreadable> {
    let file: File = serde_json::from_slice(bytes).map_err(|error| Unreadable::of(&error))?;
    if file.version != VERSION {
        return Err(Unreadable::version(file.version));
    }
    let raw: RawFile = serde_json::from_slice(bytes).map_err(|error| Unreadable::of(&error))?;
    let mut grids: Vec<Grid> = Vec::with_capacity(file.grids.len());
    for (at, (grid, raw)) in file.grids.into_iter().zip(raw.grids).enumerate() {
        let id = unique(grid.id, at, |id| grids.iter().any(|grid| grid.id.0 == id));
        let mut laid = Grid::new(GridId(id), grid.name);
        laid.extra = grid.extra;
        for (number, (tile, whole)) in grid.tiles.into_iter().zip(raw.tiles).enumerate() {
            let said = whole.clone();
            let (mut kind, mut extra) = Kind::read(whole.clone());
            if kind.is_lookup() && laid.has_lookup() {
                (kind, extra) = (
                    Kind::kept(whole, super::CannotShow::SecondLookup),
                    Map::new(),
                );
            }
            let place = Place::inside(tile.col, tile.row, tile.cols, tile.rows, kind.spec().least);
            let place = laid.free_below(place);
            let id = unique(tile.id, number, |id| {
                laid.tile(&TileId(id.to_owned())).is_some()
            });
            let mut tile = Tile {
                id: TileId(id),
                place,
                kind,
                extra,
                read_as: None,
            };
            // Words of the file's own only: this Splat's form of the tile needs no record.
            if tile_fields(&tile) != said {
                tile.read_as = Some(super::grid::AsRead(Box::new(said)));
            }
            laid.apply(Change::Add(tile))
                .expect("the first free rows under a place are free, and its id is new");
        }
        grids.push(laid);
    }
    if grids.is_empty() {
        grids.push(Grid::new(GridId("grid-1".to_owned()), "Grid 1"));
    }
    let mut screen = Screen::new(grids);
    screen.extra = file.extra;
    Ok(screen)
}

#[derive(Serialize)]
struct OutFile<'a> {
    version: u32,
    grids: Vec<OutGrid<'a>>,
    #[serde(flatten)]
    extra: &'a Map<String, Value>,
}

#[derive(Serialize)]
struct OutGrid<'a> {
    id: &'a str,
    name: &'a str,
    tiles: Vec<Box<RawValue>>,
    #[serde(flatten)]
    extra: &'a Map<String, Value>,
}

/// The whole file's bytes for `screen`: two-space indents and one line for each tile, with
/// every field this Splat does not know where it was.
pub fn write(screen: &Screen) -> Vec<u8> {
    let grids = screen
        .grids()
        .iter()
        .map(|grid| OutGrid {
            id: &grid.id.0,
            name: &grid.name,
            tiles: grid.tiles().iter().map(tile_text).collect(),
            extra: &grid.extra,
        })
        .collect();
    let mut bytes = serde_json::to_vec_pretty(&OutFile {
        version: VERSION,
        grids,
        extra: &screen.extra,
    })
    .expect("plain data serializes");
    bytes.push(b'\n');
    bytes
}

/// One tile's JSON text. A tile of a kind this Splat does not know is its whole object, with only
/// its id and place written anew; a known tile is its id and place, its kind and settings, then
/// the fields this Splat does not know.
fn tile_text(tile: &Tile) -> Box<RawValue> {
    serde_json::value::to_raw_value(&tile_fields(tile)).expect("plain data serializes")
}

/// One tile's fields, as [`tile_text`] writes them.
fn tile_fields(tile: &Tile) -> Map<String, Value> {
    let place = tile.place;
    let mut fields = match &tile.kind {
        Kind::Unknown(unknown) => unknown.raw().clone(),
        _ => Map::new(),
    };
    fields.insert("id".to_owned(), Value::from(tile.id.0.clone()));
    fields.insert("col".to_owned(), Value::from(place.col()));
    fields.insert("row".to_owned(), Value::from(place.row()));
    fields.insert("cols".to_owned(), Value::from(place.span().cols));
    fields.insert("rows".to_owned(), Value::from(place.span().rows));
    if !matches!(tile.kind, Kind::Unknown(_)) {
        fields.extend(tile.kind.fields());
        for (key, value) in &tile.extra {
            fields.entry(key.clone()).or_insert_with(|| value.clone());
        }
    }
    fields
}

/// What the file said for each tile, carried through a new read of it (`now`, read after
/// `before`): a tile whose values did not change, and whose object in the file is now this
/// Splat's own form of them (no record), keeps the record of the words it had before. So Splat's
/// write of the whole file changes no hold of a tile it did not act on; any other words are a
/// change.
pub(super) fn carry_read_as(before: &Screen, now: &mut Screen) {
    for grid in now.grids_mut() {
        if let Some(old) = before.grids().iter().find(|old| old.id == grid.id) {
            grid.carry_read_as(old);
        }
    }
}

/// `id`, or, when it is blank or `taken`, a new one from it and its place in the file.
fn unique(id: String, at: usize, taken: impl Fn(&str) -> bool) -> String {
    let id = if id.trim().is_empty() {
        format!("{}", at + 1)
    } else {
        id
    };
    if !taken(&id) {
        return id;
    }
    (2..)
        .map(|n| format!("{id}-{n}"))
        .find(|candidate| !taken(candidate))
        .expect("a free id")
}
