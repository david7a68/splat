//! `DM screen.json`: its serde types, layout validation, the whole file as Splat writes it, and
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
use super::grid::Refused;
use super::{
    CannotShow, Change, Grid, GridId, Kind, Place, Screen, Tabs, Tile, TileId, Unreadable,
};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{Map, Value};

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

#[derive(Debug, Deserialize)]
struct FileTile {
    id: String,
    col: u16,
    row: u32,
    cols: u16,
    rows: u32,
    tabs: Vec<FileTab>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Debug, Deserialize)]
struct FileTab {
    id: String,
    #[serde(flatten)]
    fields: Map<String, Value>,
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
            ])
            .expect("distinct starter tabs"),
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

/// Use the same place and grid checks as Arrange. No layout correction can
/// enter a later write as a side effect of editing another tile.
pub(super) fn read(bytes: &[u8]) -> Result<Screen, Unreadable> {
    let file: File = serde_json::from_slice(bytes).map_err(|error| Unreadable::of(&error))?;
    if file.version != VERSION {
        return Err(Unreadable::version(file.version));
    }
    let invalid = |reason| Unreadable { reason, line: None };
    if file.grids.is_empty() {
        return Err(invalid("The DM screen needs at least one grid.".to_owned()));
    }
    let mut grids: Vec<Grid> = Vec::with_capacity(file.grids.len());
    for grid in file.grids {
        if grid.id.trim().is_empty() {
            return Err(invalid(format!("Grid “{}” needs an ID.", grid.name)));
        }
        if grids.iter().any(|g| g.id.0 == grid.id) {
            return Err(invalid(format!("Two grids have the ID “{}”.", grid.id)));
        }
        let grid_id = grid.id;
        let mut laid = Grid::new(GridId(grid_id.clone()), grid.name);
        laid.extra = grid.extra;
        for tile in grid.tiles {
            let id = tile.id;
            if id.trim().is_empty() {
                return Err(invalid(format!(
                    "A tile in grid “{}” needs an ID.",
                    laid.id.0
                )));
            }
            let fault = |why: &str| invalid(format!("Tile “{id}” in grid “{grid_id}” {why}"));
            let span = super::Span {
                cols: tile.cols,
                rows: tile.rows,
            };
            let place = Place::new(tile.col, tile.row, span)
                .ok_or_else(|| fault("has an invalid position or size."))?;
            let mut has_lookup = laid.has_lookup();
            let tabs = Tabs::from_fields(tile.tabs.into_iter().map(|tab| {
                let (kind, extra) = read_kind(tab.fields, &mut has_lookup);
                (tab.id, kind, extra)
            }))
            .map_err(|why| fault(&why))?;
            let tile = Tile::with_tabs(TileId(id.clone()), place, tabs, tile.extra);
            laid.apply(Change::Add(tile)).map_err(|why| {
                fault(match why {
                    Refused::Taken => "overlaps another tile.",
                    Refused::UnderLeast => "is too small for its tabs.",
                    Refused::SameId => "has the same ID as another tile.",
                    _ => "cannot be added.",
                })
            })?;
        }
        grids.push(laid);
    }
    let mut screen = Screen::new(grids);
    screen.extra = file.extra;
    Ok(screen)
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

/// One tile's JSON text, including each tab and its settings.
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
