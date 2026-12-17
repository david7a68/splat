//! What the DM screen page shows: one value, made by one function ([`DmScreen::view`]), that
//! drawing matches on and the keys take. A grid's tile is named for the window's own state
//! (focus, scroll) by a [`TileKey`], which only the shown grid makes.
use super::{DmScreen, Grid, GridId, Kept, ScreenFile, Tab, TabId, Tile, TileId, Unreadable};
use crate::design::memo::Revision;
use std::collections::HashSet;
use uuid::Uuid;

/// One tile of one campaign's DM screen, for the window's state kept for it. Only a
/// [`ShownGrid`] makes one, so no other id can stand for a tile, and two grids' tiles of one id
/// never share state.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TileKey {
    file: ScreenFile,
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
    pub fn file(&self) -> &ScreenFile {
        &self.file
    }
}

/// A tab in one tile. A stale key can only find the same identity.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TabKey {
    tile: TileKey,
    tab: TabId,
}

impl TabKey {
    pub fn tile_key(&self) -> &TileKey {
        &self.tile
    }
    pub fn tab(&self) -> &TabId {
        &self.tab
    }
    pub fn grid(&self) -> &GridId {
        self.tile.grid()
    }
    pub fn tile(&self) -> &TileId {
        self.tile.tile()
    }
    pub fn file(&self) -> &ScreenFile {
        self.tile.file()
    }

    pub fn local_name(&self) -> String {
        format!(
            "{}:{}-{}",
            self.tile().0.len(),
            self.tile().0,
            self.tab.as_str()
        )
    }

    pub fn element_name(&self) -> String {
        format!("{}-{}", self.grid().0, self.local_name())
    }
}

impl TileKey {
    pub(super) fn with_tab(&self, tab: TabId) -> TabKey {
        TabKey {
            tile: self.clone(),
            tab,
        }
    }

    pub fn tab_key(&self, tab: &Tab) -> TabKey {
        self.with_tab(tab.id().clone())
    }
}

/// One grid of one campaign's DM screen, for an act on it (`DmScreen::hold`). Only a
/// [`ShownGrid`] makes one.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GridKey {
    file: ScreenFile,
    grid: GridId,
}

impl GridKey {
    pub fn grid(&self) -> &GridId {
        &self.grid
    }

    pub fn file(&self) -> &ScreenFile {
        &self.file
    }
}

/// One campaign's whole DM screen, for an act on it (`DmScreen::hold`). Only a [`ShownGrid`]
/// makes one.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ScreenKey {
    file: ScreenFile,
}

impl ScreenKey {
    pub fn file(&self) -> &ScreenFile {
        &self.file
    }
}

/// What the page shows.
pub enum View {
    /// No session is being played, and the page does not arrange: the empty state.
    NotPlayed,
    /// `DM screen.json` cannot be read: its fault.
    Fault(Unreadable),
    /// A grid.
    Grid(ShownGrid),
}

/// The grid shown: its place among the grids, a copy of it, and every grid's id and label.
pub struct ShownGrid {
    pub campaign: Uuid,
    pub at: usize,
    pub grid: Grid,
    pub grids: Vec<(GridId, String)>,
    file: ScreenFile,
    revision: Revision,
}

impl ShownGrid {
    /// A control belongs to the read that supplied its layout. A grid id alone
    /// survives a reload, even when the tile under the pointer has changed.
    pub fn revision(&self) -> Revision {
        self.revision
    }

    pub fn label(&self) -> &str {
        &self.grids[self.at].1
    }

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

    pub fn lookup_tab(&self) -> Option<TabKey> {
        self.first_tab(|tab| tab.kind().is_lookup())
    }

    /// First matching tab in reading order, without sorting a copy of the grid.
    pub fn first_tab(&self, matches: impl Fn(&Tab) -> bool) -> Option<TabKey> {
        let (tile, tab) = self
            .grid
            .tiles()
            .iter()
            .filter_map(|tile| {
                let tab = tile.tabs().as_slice().iter().find(|tab| matches(tab))?;
                Some((tile, tab))
            })
            .min_by_key(|(tile, _)| tile.reading_position())?;
        Some(self.key(tile).tab_key(tab))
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

impl super::Screen {
    /// The band and the return links use the same names. Number the whole list
    /// when a name repeats. A grid may itself be named “2 · Table”.
    pub(crate) fn named_grids(&self) -> impl Iterator<Item = (&Grid, String)> {
        let mut names = HashSet::new();
        let number = self.grids().iter().any(|grid| !names.insert(&grid.name));
        self.grids().iter().enumerate().map(move |(i, grid)| {
            let label = if number {
                format!("{} · {}", i + 1, grid.name)
            } else {
                grid.name.clone()
            };
            (grid, label)
        })
    }
}

impl DmScreen {
    /// What the page shows now, for `campaign`: the empty state while no session is played and
    /// the page does not arrange (`grid` false), the file's fault, or the grid kept as shown
    /// (`Kept::shown`).
    pub fn view(&self, campaign: Option<Uuid>, grid: bool, kept: &Kept) -> Option<View> {
        let campaign = campaign?;
        self.file()?;
        if !grid {
            return Some(View::NotPlayed);
        }
        let screen = match self.displayed() {
            Ok(screen) => screen,
            Err(unreadable) => return Some(View::Fault(unreadable.clone())),
        };
        let at = kept.shown(campaign, screen);
        self.preview(campaign, at).map(View::Grid)
    }

    /// Preview a destination without changing the window's current grid.
    pub fn preview(&self, campaign: Uuid, at: usize) -> Option<ShownGrid> {
        let screen = self.displayed().ok()?;
        Some(ShownGrid {
            campaign,
            at,
            file: self.file()?,
            revision: self.revision(),
            grid: screen.grids().get(at)?.clone(),
            grids: screen
                .named_grids()
                .map(|(grid, name)| (grid.id.clone(), name))
                .collect(),
        })
    }

    /// Whether `key` still names a tile of this DM screen.
    pub fn holds(&self, key: &TileKey) -> bool {
        self.tile(key).is_some()
    }

    pub fn tab(&self, key: &TabKey) -> Option<&Tab> {
        self.tile(key.tile_key())?.tabs().get(key.tab())
    }

    /// The tile `key` names, while this DM screen still has it.
    pub fn tile(&self, key: &TileKey) -> Option<&Tile> {
        if self.file().as_ref() != Some(&key.file) {
            return None;
        }
        let screen = self.displayed().ok()?;
        screen
            .grids()
            .iter()
            .find(|grid| grid.id == key.grid)?
            .tile(&key.tile)
    }
}
