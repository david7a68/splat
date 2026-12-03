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
//! A tile's `kind` and that kind's settings are its other fields, so a kind this Splat does not
//! know keeps them all ([`super::Unknown`]). Its JSON text is written back as it was read while
//! its id and place are as read.
use super::{Change, Grid, GridId, Kind, Place, Screen, Tile, TileId, Unreadable};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{Map, Value};

/// The version of the file this Splat reads and writes.
pub const VERSION: u32 = 1;

#[derive(Debug, Deserialize)]
struct File {
    version: u32,
    grids: Vec<FileGrid>,
}

#[derive(Debug, Deserialize)]
struct FileGrid {
    id: String,
    name: String,
    #[serde(default)]
    tiles: Vec<FileTile>,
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
    /// Its `kind` and that kind's settings.
    #[serde(flatten)]
    kind: Map<String, Value>,
}

/// The same file, each tile as its own JSON text (read only once the typed read worked, so a
/// fault keeps the line the typed read gave).
#[derive(Deserialize)]
struct RawFile {
    grids: Vec<RawGrid>,
}

#[derive(Deserialize)]
struct RawGrid {
    #[serde(default)]
    tiles: Vec<Box<RawValue>>,
}

/// The kinds the built-in DM screen holds, in reading order: each takes the first free place of
/// its default span. A built kind joins it with one line here.
const BUILT_IN: &[fn() -> Kind] = &[|| Kind::Party, || Kind::Run, || Kind::Lookup];

/// The DM screen of a campaign that has no `DM screen.json`: one grid, `Table`, with the
/// built-in tiles ([`BUILT_IN`]). It is first written by the DM's first arrange act.
pub fn built_in() -> Screen {
    let mut grid = Grid::new(GridId("table".to_owned()), "Table");
    for kind in BUILT_IN.iter().map(|kind| kind()) {
        let place = grid.first_free(kind.spec().default);
        let id = TileId(
            kind.title()
                .to_lowercase()
                .replace(char::is_whitespace, "-"),
        );
        grid.apply(Change::Add(Tile { id, place, kind }))
            .expect("a first free place is free");
    }
    Screen::new(vec![grid])
}

/// Read the file's bytes: the DM screen they hold, or why they cannot be read. The load is
/// lenient where the design says so, and these changes are not written until the DM's next act:
/// a place outside the 12 columns is brought inside them (and up to its kind's least span); a
/// tile that shares a cell with an earlier one moves down to the first free rows; a second tile
/// of a grid, or a second grid, with one id gets a new one; a file with no grid has one empty
/// grid; a second Lookup tile on one grid is kept whole, as a kind this Splat cannot show, and
/// says so in its place. Two grids may each have a tile of one id (the window keeps their state
/// apart by `TileKey`).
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
        for (number, (tile, text)) in grid.tiles.into_iter().zip(raw.tiles).enumerate() {
            let mut kind = Kind::read(tile.kind.clone());
            if kind.is_lookup() && laid.has_lookup() {
                kind = Kind::kept(tile.kind, super::CannotShow::SecondLookup);
            }
            let place = Place::inside(tile.col, tile.row, tile.cols, tile.rows, kind.spec().least);
            let place = laid.free_below(place);
            let read_id = tile.id.clone();
            let id = unique(tile.id, number, |id| {
                laid.tile(&TileId(id.to_owned())).is_some()
            });
            let as_read = id == read_id
                && [tile.col, tile.row, tile.cols, tile.rows]
                    == [
                        i64::from(place.col()),
                        i64::from(place.row()),
                        i64::from(place.span().cols),
                        i64::from(place.span().rows),
                    ];
            if let Kind::Unknown(unknown) = &mut kind
                && as_read
            {
                unknown.keep_text(text.get().to_owned(), place);
            }
            laid.apply(Change::Add(Tile {
                id: TileId(id),
                place,
                kind,
            }))
            .expect("the first free rows under a place are free, and its id is new");
        }
        grids.push(laid);
    }
    if grids.is_empty() {
        grids.push(Grid::new(GridId("grid-1".to_owned()), "Grid 1"));
    }
    Ok(Screen::new(grids))
}

#[derive(Serialize)]
struct OutFile<'a> {
    version: u32,
    grids: Vec<OutGrid<'a>>,
}

#[derive(Serialize)]
struct OutGrid<'a> {
    id: &'a str,
    name: &'a str,
    tiles: Vec<Box<RawValue>>,
}

/// The whole file's bytes for `screen`: two-space indents, one line for each tile, and a tile
/// of a kind this Splat does not know as its own text while its id and place are as read.
pub fn write(screen: &Screen) -> Vec<u8> {
    let grids = screen
        .grids()
        .iter()
        .map(|grid| OutGrid {
            id: &grid.id.0,
            name: &grid.name,
            tiles: grid.tiles().iter().map(tile_text).collect(),
        })
        .collect();
    let mut bytes = serde_json::to_vec_pretty(&OutFile {
        version: VERSION,
        grids,
    })
    .expect("plain data serializes");
    bytes.push(b'\n');
    bytes
}

/// One tile's JSON text.
fn tile_text(tile: &Tile) -> Box<RawValue> {
    if let Kind::Unknown(unknown) = &tile.kind
        && let Some(text) = unknown.text_at(tile.place)
    {
        return RawValue::from_string(text.to_owned()).expect("text read as JSON");
    }
    let place = tile.place;
    let mut fields = Map::new();
    fields.insert("id".to_owned(), Value::from(tile.id.0.clone()));
    fields.insert("col".to_owned(), Value::from(place.col()));
    fields.insert("row".to_owned(), Value::from(place.row()));
    fields.insert("cols".to_owned(), Value::from(place.span().cols));
    fields.insert("rows".to_owned(), Value::from(place.span().rows));
    fields.extend(tile.kind.fields());
    serde_json::value::to_raw_value(&fields).expect("plain data serializes")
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
