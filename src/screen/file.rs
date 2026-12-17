//! `DM screen.json`: its serde types, the lenient load, the whole file as Splat writes it, and
//! the built-in DM screen a campaign has before its file is first written.
//!
//! ```json
//! {
//!   "version": 2,
//!   "grids": [
//!     {
//!       "id": "table",
//!       "name": "Table",
//!       "tiles": [
//!         {"id":"party","col":0,"row":0,"cols":4,"rows":3,"tabs":[{"id":"view","kind":"party"}]}
//!       ]
//!     }
//!   ]
//! }
//! ```
//!
//! Tiles hold geometry and ordered tabs. A tab holds its kind and settings. Unknown fields
//! survive a checked write, including the content of a tab this Splat cannot show.
use super::{
    CannotShow, Change, Grid, GridId, Kind, Place, Screen, TabId, Tabs, Tile, TileId, Unreadable,
};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{Map, Value};
use std::collections::HashMap;

/// The version of the file this Splat reads and writes.
pub const VERSION: u32 = 2;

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

// The two stacks and the Lookup column share the height that the window fits.
const TOP_ROWS: u32 = 3;
const BOTTOM_ROWS: u32 = 4;
pub const STARTER_ROWS: u32 = TOP_ROWS + BOTTOM_ROWS;

impl Grid {
    /// Match the built-in cells regardless of names, tab changes or file order.
    /// The screen rejects overlaps, so each place can occur only once.
    pub(crate) fn has_starter_layout(&self) -> bool {
        static PLACES: std::sync::LazyLock<Vec<Place>> = std::sync::LazyLock::new(|| {
            built_in().grids()[0]
                .tiles()
                .iter()
                .map(|tile| tile.place)
                .collect()
        });
        self.tiles().len() == PLACES.len()
            && self.tiles().iter().all(|tile| PLACES.contains(&tile.place))
    }
}

/// The DM screen of a campaign that has no `DM screen.json`. Keep the IDs stable
/// across changes to the labels. The DM's first arrange act writes the layout.
pub fn built_in() -> Screen {
    let mut grid = Grid::new(GridId("table".to_owned()), "Table");
    let section = Kind::Section(super::Section::this_session(crate::sessions::WHAT_HAPPENED));
    let cols = super::COLUMNS / 3;
    for (id, col, row, rows, tabs) in [
        ("party", 0, 0, TOP_ROWS, Tabs::single(Kind::Party)),
        (
            "current-scene",
            cols,
            0,
            TOP_ROWS,
            Tabs::single(Kind::CurrentScene),
        ),
        (
            "what-happened",
            cols,
            TOP_ROWS,
            BOTTOM_ROWS,
            Tabs::from_fields([
                ("view".to_owned(), section, Map::new()),
                ("rolls".to_owned(), Kind::Rolls, Map::new()),
            ]),
        ),
        (
            "fights-and-groups",
            0,
            TOP_ROWS,
            BOTTOM_ROWS,
            Tabs::single(Kind::Encounters),
        ),
        (
            "lookup",
            cols * 2,
            0,
            STARTER_ROWS,
            Tabs::single(Kind::Lookup),
        ),
    ] {
        let place = Place::new(col, row, super::Span { cols, rows })
            .expect("the starter tiles fit the grid");
        let id = TileId(id.to_owned());
        grid.apply(Change::Add(Tile::with_tabs(id, place, tabs, Map::new())))
            .expect("the starter tiles have disjoint places");
    }
    Screen::new(vec![grid])
}

/// Read the file's bytes: the DM screen they hold, or why they cannot be read. The load is
/// lenient where the design says so, and these changes are not written until the DM's next act:
/// a place outside the 12 columns is brought inside them (and up to its kind's least span); a
/// tile that shares a cell with an earlier one moves down to the first free rows; a second tile
/// of a grid, or a second grid, with one id gets a new one; a file with no grid has one empty
/// grid; a second Lookup tile on one grid is kept whole, as a tile this Splat cannot show, and
/// says so in its place. Two grids may each have a tile of one id (the window keeps their state
/// apart by `TileKey`). With the DM screen comes each tile's object as the file holds it, by its
/// grid's and its own id (after the load made them unique): what [`FileSaid::read`] compares.
pub(super) fn read_said(bytes: &[u8]) -> Result<(Screen, Objects), Unreadable> {
    let file: File = serde_json::from_slice(bytes).map_err(|error| Unreadable::of(&error))?;
    if !matches!(file.version, 1 | VERSION) {
        return Err(Unreadable::version(file.version));
    }
    let raw: RawFile = serde_json::from_slice(bytes).map_err(|error| Unreadable::of(&error))?;
    let mut grids: Vec<Grid> = Vec::with_capacity(file.grids.len());
    let mut objects = Objects::new();
    for (at, (grid, raw)) in file.grids.into_iter().zip(raw.grids).enumerate() {
        let id = unique(grid.id, at, |id| grids.iter().any(|grid| grid.id.0 == id));
        let mut laid = Grid::new(GridId(id), grid.name);
        laid.extra = grid.extra;
        for (number, (tile, whole)) in grid.tiles.into_iter().zip(raw.tiles).enumerate() {
            let said = whole.clone();
            let (tabs, extra) = read_tabs(file.version, whole, laid.has_lookup());
            let place = Place::inside(tile.col, tile.row, tile.cols, tile.rows, tabs.least());
            let place = laid.free_below(place);
            let id = unique(tile.id, number, |id| {
                laid.tile(&TileId(id.to_owned())).is_some()
            });
            let id = TileId(id);
            objects.insert((laid.id.clone(), id.clone()), said);
            laid.apply(Change::Add(Tile::with_tabs(id, place, tabs, extra)))
                .expect("the first free rows under a place are free, and its id is new");
        }
        grids.push(laid);
    }
    if grids.is_empty() {
        grids.push(Grid::new(GridId("grid-1".to_owned()), "Grid 1"));
    }
    let mut screen = Screen::new(grids);
    screen.extra = file.extra;
    Ok((screen, objects))
}

pub(super) fn is_legacy(bytes: &[u8]) -> bool {
    #[derive(Deserialize)]
    struct Version {
        version: u32,
    }
    serde_json::from_slice::<Version>(bytes).is_ok_and(|file| file.version == 1)
}

/// Import v1 directly into the tab model. The next checked write advances the file to v2.
fn read_tabs(
    version: u32,
    mut fields: Map<String, Value>,
    mut has_lookup: bool,
) -> (Tabs, Map<String, Value>) {
    for key in ["id", "col", "row", "cols", "rows"] {
        fields.shift_remove(key);
    }
    if version == 1 {
        if fields.get("kind").and_then(Value::as_str) == Some("entries") {
            let kind = fields.remove("kind").expect("checked entries");
            let mut entries = Map::from_iter([("kind".to_owned(), kind)]);
            if let Some(pins) = fields.remove("pins") {
                entries.insert("pins".to_owned(), pins);
            }
            return (
                Tabs::from_fields(read_entries("view".to_owned(), entries)),
                fields,
            );
        }
        let (kind, extra) = read_kind(fields, &mut has_lookup);
        return (
            Tabs::from_fields([("view".to_owned(), kind, extra)]),
            Map::new(),
        );
    }

    if !fields.get("tabs").is_some_and(Value::is_array) {
        let why = CannotShow::Unreadable("The tabs field must be a list.".to_owned());
        return (Tabs::single(Kind::kept(fields, why)), Map::new());
    }
    let Some(Value::Array(raw_tabs)) = fields.remove("tabs") else {
        unreachable!("checked list")
    };
    let tabs = Tabs::from_fields(raw_tabs.into_iter().flat_map(|tab| {
        let mut fields = match tab {
            Value::Object(fields) => fields,
            value => Map::from_iter([("value".to_owned(), value)]),
        };
        let id = fields
            .remove("id")
            .and_then(|id| id.as_str().map(str::to_owned))
            .unwrap_or_default();
        // Only migration writes this recovery record. A hand edit can make its pins readable.
        if fields.get("kind").and_then(Value::as_str) == Some("entries")
            && fields
                .keys()
                .all(|key| matches!(key.as_str(), "kind" | "pins"))
        {
            read_entries(id, fields)
        } else {
            let (kind, extra) = read_kind(fields, &mut has_lookup);
            vec![(id, kind, extra)]
        }
    }));
    (tabs, fields)
}

fn read_entries(id: String, fields: Map<String, Value>) -> Vec<(String, Kind, Map<String, Value>)> {
    match super::pins::read_legacy(fields.get("pins")) {
        Ok(pins) => pins
            .into_iter()
            .map(|pin| {
                let id = TabId::legacy_entry(&pin.entry).as_str().to_owned();
                (id, Kind::Entry(pin), Map::new())
            })
            .collect(),
        Err(reason) => {
            let why = CannotShow::Unreadable(super::kind::sentence(&reason));
            vec![(id, Kind::kept(fields, why), Map::new())]
        }
    }
}

fn read_kind(fields: Map<String, Value>, has_lookup: &mut bool) -> (Kind, Map<String, Value>) {
    if fields.get("kind").and_then(Value::as_str) == Some("lookup") {
        if *has_lookup {
            return (Kind::kept(fields, CannotShow::SecondLookup), Map::new());
        }
        *has_lookup = true;
    }
    Kind::read(fields)
}

/// Tests only: [`read_said`]'s DM screen.
#[cfg(test)]
pub fn read(bytes: &[u8]) -> Result<Screen, Unreadable> {
    read_said(bytes).map(|(screen, _)| screen)
}

/// Each tile's object in the file, by its grid's id and its own.
pub(super) type Objects = HashMap<(GridId, TileId), Map<String, Value>>;

/// Each tile's object as this Splat writes it.
pub(super) fn objects_of(screen: &Screen) -> Objects {
    let mut objects = Objects::new();
    for grid in screen.grids() {
        for tile in grid.tiles() {
            objects.insert((grid.id.clone(), tile.id.clone()), tile_fields(tile));
        }
    }
    objects
}

/// A revision of what the file said for one tile. It is never written: it moves when a read
/// finds the tile's object other than the last one the file held for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SaidRevision(u64);

/// What the file said for each tile, kept in one place: the last object the file held for it,
/// and its revision. A hold of a tile keeps the revision and a commit compares it, so a hand
/// edit that the lenient load repairs to the same tile (a row of `-1` loads at row 0) is still a
/// change. Splat's own write of the whole file records what it wrote ([`Self::wrote`]), so it
/// moves no revision: it changes no hold of a tile it did not act on.
#[derive(Default)]
pub struct FileSaid {
    last: HashMap<(GridId, TileId), (Map<String, Value>, SaidRevision)>,
    next: u64,
}

impl FileSaid {
    /// The revision of what the file said for tile `tile` of grid `grid`.
    pub(super) fn of(&self, grid: &GridId, tile: &TileId) -> Option<SaidRevision> {
        self.last
            .get(&(grid.clone(), tile.clone()))
            .map(|(_, revision)| *revision)
    }

    /// A read of the file: a tile whose object is the last one keeps its revision, any other
    /// gets a new one. One pass, by id.
    pub(super) fn read(&mut self, objects: Objects) {
        let mut last = std::mem::take(&mut self.last);
        self.last = objects
            .into_iter()
            .map(|(key, object)| {
                let revision = match last.remove(&key) {
                    Some((was, revision)) if was == object => revision,
                    _ => self.revise(),
                };
                (key, (object, revision))
            })
            .collect();
    }

    /// Splat wrote `screen` whole: each tile's object is now what Splat wrote for it, with the
    /// revision it had (a new tile gets one), so the read of these bytes moves none.
    pub(super) fn wrote(&mut self, screen: &Screen) {
        let objects = objects_of(screen);
        let mut last = std::mem::take(&mut self.last);
        self.last = objects
            .into_iter()
            .map(|(key, object)| {
                let revision = match last.remove(&key) {
                    Some((_, revision)) => revision,
                    None => self.revise(),
                };
                (key, (object, revision))
            })
            .collect();
    }

    fn revise(&mut self) -> SaidRevision {
        self.next += 1;
        SaidRevision(self.next)
    }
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
    let mut fields = tile.extra.clone();
    fields.insert("id".to_owned(), Value::from(tile.id.0.clone()));
    fields.insert("col".to_owned(), Value::from(place.col()));
    fields.insert("row".to_owned(), Value::from(place.row()));
    fields.insert("cols".to_owned(), Value::from(place.span().cols));
    fields.insert("rows".to_owned(), Value::from(place.span().rows));
    fields.insert(
        "tabs".to_owned(),
        Value::Array(
            tile.tabs()
                .as_slice()
                .iter()
                .map(|tab| Value::Object(tab.fields()))
                .collect(),
        ),
    );
    fields
}

/// `id`, or, when it is blank or `taken`, a new one from it and its place in the file.
pub(super) fn unique(id: String, at: usize, taken: impl Fn(&str) -> bool) -> String {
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
