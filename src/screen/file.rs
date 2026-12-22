//! `DM screen.json`: how Splat reads it and writes it, and the screen of a campaign without one.
use super::store::Unreadable;
use super::{Clash, Grid, Kind, Place, Section, Span, Tab, Tile};
use serde::{Deserialize, Serialize};
use serde_json::value::{RawValue, to_raw_value};
use serde_json::{Map, Value, json};
use std::sync::Arc;

const VERSION: u32 = 2;

/// All grids, at least one.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub grids: Vec<Arc<Grid>>,
    pub(super) extra: Map<String, Value>,
}

#[derive(Deserialize)]
struct File {
    version: u32,
    grids: Vec<FileGrid>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Deserialize)]
struct FileGrid {
    id: String,
    name: String,
    #[serde(default)]
    tiles: Vec<FileTile>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Deserialize)]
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

#[derive(Deserialize)]
struct FileTab {
    id: String,
    #[serde(flatten)]
    fields: Map<String, Value>,
}

const TOP_ROWS: u32 = 3;
const BOTTOM_ROWS: u32 = 4;
pub const STARTER_ROWS: u32 = TOP_ROWS + BOTTOM_ROWS;

impl Grid {
    /// Whether the tiles have the built-in places, whatever they show.
    pub(crate) fn has_starter_layout(&self) -> bool {
        let starter = built_in();
        let starter = &starter.grids[0].tiles;
        self.tiles.len() == starter.len()
            && (self.tiles.iter()).all(|tile| starter.iter().any(|one| one.place == tile.place))
    }
}

pub fn built_in() -> Screen {
    let log = Kind::Section(Section::this_session(crate::sessions::WHAT_HAPPENED));
    let mut grid = Grid::new("table", "Table");
    let cols = super::COLUMNS / 3;
    let view = |kind| vec![Tab::new("view", kind)];
    for (id, col, row, rows, tabs) in [
        ("party", 0, 0, TOP_ROWS, view(Kind::Party)),
        ("current-scene", cols, 0, TOP_ROWS, view(Kind::CurrentScene)),
        (
            "what-happened",
            cols,
            TOP_ROWS,
            BOTTOM_ROWS,
            vec![Tab::new("view", log), Tab::new("rolls", Kind::Rolls)],
        ),
        (
            "fights-and-groups",
            0,
            TOP_ROWS,
            BOTTOM_ROWS,
            view(Kind::Encounters),
        ),
        ("lookup", cols * 2, 0, STARTER_ROWS, view(Kind::Lookup)),
    ] {
        let span = Span { cols, rows };
        grid.tiles
            .push(Tile::new(id, Place { col, row, span }, tabs));
    }
    Screen {
        grids: vec![Arc::new(grid)],
        extra: Map::new(),
    }
}

/// A layout with any fault is refused whole: Splat corrects nothing in passing.
pub(super) fn read(bytes: &[u8]) -> Result<Screen, Unreadable> {
    let invalid = |reason| Unreadable { reason, line: None };
    let file: File = serde_json::from_slice(bytes).map_err(|error| {
        let words = error.to_string();
        let words = words
            .rsplit_once(" at line ")
            .map_or(&*words, |(words, _)| words);
        Unreadable {
            reason: parser_sentence(words),
            line: (error.line() > 0).then_some(error.line()),
        }
    })?;
    if file.version != VERSION {
        return Err(invalid(format!(
            "It is version {}, and this Splat reads version {VERSION}.",
            file.version
        )));
    }
    if file.grids.is_empty() {
        return Err(invalid("The DM screen needs at least one grid.".to_owned()));
    }
    let mut grids: Vec<Arc<Grid>> = Vec::new();
    for from in file.grids {
        if from.id.trim().is_empty() {
            return Err(invalid(format!("Grid “{}” needs an ID.", from.name)));
        }
        if grids.iter().any(|grid| grid.id == from.id) {
            return Err(invalid(format!("Two grids have the ID “{}”.", from.id)));
        }
        let mut grid = Grid::new(from.id, from.name);
        grid.extra = from.extra;
        let mut has_lookup = false;
        for tile in from.tiles {
            read_tile(&mut grid, tile, &mut has_lookup).map_err(invalid)?;
        }
        grids.push(Arc::new(grid));
    }
    Ok(Screen {
        grids,
        extra: file.extra,
    })
}

fn read_tile(grid: &mut Grid, from: FileTile, has_lookup: &mut bool) -> Result<(), String> {
    let id = from.id;
    if id.trim().is_empty() {
        return Err(format!("A tile in grid “{}” needs an ID.", grid.id));
    }
    let fault = format!("Tile “{id}” in grid “{}”", grid.id);
    let span = Span {
        cols: from.cols,
        rows: from.rows,
    };
    let place = Place::new(from.col, from.row, span)
        .ok_or_else(|| format!("{fault} has an invalid position or size."))?;
    let mut tabs: Vec<Tab> = Vec::new();
    for tab in from.tabs {
        if tab.id.trim().is_empty() {
            return Err(format!("{fault} has a tab without an ID."));
        }
        if tabs.iter().any(|other| other.id == tab.id) {
            return Err(format!("{fault} has two tabs with the ID “{}”.", tab.id));
        }
        let (kind, extra) = Kind::read(tab.fields, has_lookup);
        tabs.push(Tab {
            id: tab.id,
            kind,
            extra,
        });
    }
    grid.tiles.push(Tile {
        id,
        place,
        tabs,
        extra: from.extra,
    });
    match grid.clash(grid.tiles.len() - 1) {
        None => Ok(()),
        Some(clash) => Err(match clash {
            Clash::Taken => format!("{fault} overlaps another tile."),
            Clash::UnderLeast => format!("{fault} is too small for its tabs."),
            Clash::SameId => format!("{fault} has the same ID as another tile."),
            Clash::SecondLookup => format!("{fault} has a second Lookup."),
        }),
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
    /// One line for each tile.
    tiles: Vec<Box<RawValue>>,
    #[serde(flatten)]
    extra: &'a Map<String, Value>,
}

pub(super) fn write(screen: &Screen) -> Vec<u8> {
    let out = OutFile {
        version: VERSION,
        grids: (screen.grids.iter())
            .map(|grid| OutGrid {
                id: &grid.id,
                name: &grid.name,
                tiles: grid.tiles.iter().map(tile_line).collect(),
                extra: &grid.extra,
            })
            .collect(),
        extra: &screen.extra,
    };
    let mut bytes = serde_json::to_vec_pretty(&out).expect("plain data");
    bytes.push(b'\n');
    bytes
}

fn tile_line(tile: &Tile) -> Box<RawValue> {
    let Place { col, row, span } = tile.place;
    let tabs = tile.tabs.iter().map(|tab| {
        let mut fields = tab.extra.clone();
        fields.extend(tab.kind.fields());
        fields.insert("id".to_owned(), tab.id.as_str().into());
        Value::Object(fields)
    });
    let known = json!({
        "id": tile.id, "col": col, "row": row, "cols": span.cols, "rows": span.rows,
        "tabs": tabs.collect::<Vec<_>>(),
    });
    let mut fields = tile.extra.clone();
    if let Value::Object(known) = known {
        fields.extend(known);
    }
    to_raw_value(&fields).expect("plain data")
}

/// The parser's words as a sentence, with its code marks as quotes.
fn parser_sentence(words: &str) -> String {
    let mut open = false;
    let words: String = words
        .chars()
        .map(|letter| match letter {
            '`' => {
                open = !open;
                if open { '“' } else { '”' }
            }
            letter => letter,
        })
        .collect();
    sentence(&words)
}

pub(super) fn sentence(words: &str) -> String {
    let mut letters = words.trim().chars();
    let first = letters.next().map(char::to_uppercase);
    let sentence: String = first.into_iter().flatten().chain(letters).collect();
    if sentence.ends_with(['.', '?', '!']) {
        sentence
    } else {
        sentence + "."
    }
}
