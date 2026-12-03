//! What the DM screen page shows: one value, made by one function ([`DmScreen::view`]), that
//! drawing matches on and the keys take. A grid's tile is named for the window's own state
//! (focus, scroll) by a [`TileKey`], which only the shown grid makes.
use super::{DmScreen, Grid, GridId, Kept, Tile, TileId, Unreadable};
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// One tile of one campaign's DM screen, for the window's state kept for it. Only a
/// [`ShownGrid`] makes one, so no other id can stand for a tile, and two grids' tiles of one id
/// never share state.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TileKey {
    file: PathBuf,
    grid: GridId,
    tile: TileId,
}

impl TileKey {
    pub fn grid(&self) -> &GridId {
        &self.grid
    }

    pub fn tile(&self) -> &TileId {
        &self.tile
    }

    /// The DM screen file this tile is in.
    pub fn file(&self) -> &Path {
        &self.file
    }
}

/// One grid of one campaign's DM screen, for an act on it (`DmScreen::hold`). Only a
/// [`ShownGrid`] makes one.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GridKey {
    file: PathBuf,
    grid: GridId,
}

impl GridKey {
    pub fn grid(&self) -> &GridId {
        &self.grid
    }

    pub fn file(&self) -> &Path {
        &self.file
    }
}

/// One campaign's whole DM screen, for an act on it (`DmScreen::hold`). Only a [`ShownGrid`]
/// makes one.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ScreenKey {
    file: PathBuf,
}

impl ScreenKey {
    pub fn file(&self) -> &Path {
        &self.file
    }
}

/// What the page shows.
pub enum View {
    /// No session is being played: the empty state.
    NotPlayed,
    /// `DM screen.json` cannot be read: its fault.
    Fault(Unreadable),
    /// A grid.
    Grid(ShownGrid),
}

/// The grid shown: its place among the grids, a copy of it, and every grid's id and name.
pub struct ShownGrid {
    pub campaign: Uuid,
    pub at: usize,
    pub grid: Grid,
    pub grids: Vec<(GridId, String)>,
    file: PathBuf,
}

impl ShownGrid {
    /// The key of `tile`, which `tiles` takes from this grid.
    fn key(&self, tile: &Tile) -> TileKey {
        TileKey {
            file: self.file.clone(),
            grid: self.grid.id.clone(),
            tile: tile.id.clone(),
        }
    }

    /// The key of the grid shown.
    pub fn grid_key(&self) -> GridKey {
        GridKey {
            file: self.file.clone(),
            grid: self.grid.id.clone(),
        }
    }

    /// The key of the whole DM screen.
    pub fn screen_key(&self) -> ScreenKey {
        ScreenKey {
            file: self.file.clone(),
        }
    }

    /// The key of the tile of the grid shown with id `id`, while it has one.
    pub fn tile_key(&self, id: &TileId) -> Option<TileKey> {
        self.grid.tile(id).map(|tile| self.key(tile))
    }

    /// The grid's tiles in reading order, each with its key.
    pub fn tiles(&self) -> Vec<(TileKey, &Tile)> {
        self.grid
            .reading_order()
            .into_iter()
            .map(|tile| (self.key(tile), tile))
            .collect()
    }
}

impl DmScreen {
    /// What the page shows now, for `campaign`: the empty state while no session is `played`,
    /// the file's fault, or the grid kept as shown (`Kept::shown`).
    pub fn view(&self, campaign: Option<Uuid>, played: bool, kept: &Kept) -> Option<View> {
        let campaign = campaign?;
        let file = self.path()?;
        if !played {
            return Some(View::NotPlayed);
        }
        let screen = match self.screen() {
            Ok(screen) => screen,
            Err(unreadable) => return Some(View::Fault(unreadable.clone())),
        };
        let at = kept.shown(campaign, screen);
        Some(View::Grid(ShownGrid {
            campaign,
            at,
            grid: screen.grids()[at].clone(),
            grids: screen
                .grids()
                .iter()
                .map(|grid| (grid.id.clone(), grid.name.clone()))
                .collect(),
            file,
        }))
    }

    /// Whether `key` still names a tile of this DM screen.
    pub fn holds(&self, key: &TileKey) -> bool {
        self.tile(key).is_some()
    }

    /// The tile `key` names, while this DM screen still has it.
    pub fn tile(&self, key: &TileKey) -> Option<&Tile> {
        if self.path().as_deref() != Some(key.file.as_path()) {
            return None;
        }
        let screen = self.screen().ok()?;
        screen
            .grids()
            .iter()
            .find(|grid| grid.id == key.grid)?
            .tile(&key.tile)
    }
}
