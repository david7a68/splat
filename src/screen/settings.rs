//! The DM screen's settings that are not the campaign's: the row height, kept for this computer
//! (it follows the monitor), and the grid shown, kept for this window and campaign. Both are in
//! the UI state ([`Kept`]); callers read them through [`settings`] and [`Kept::shown`], so the
//! place they are kept can change without a change to a caller.
use super::{GridId, PinRef, Screen, TabId, TileId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

/// The height of one grid row: 72 px by default, 48 to 120 px in steps of 4.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowHeight(u16);

impl RowHeight {
    pub const DEFAULT: Self = Self(72);
    pub const LEAST: u16 = 48;
    pub const MOST: u16 = 120;
    pub const STEP: u16 = 4;

    /// The height nearest `px` that the setting allows.
    pub fn new(px: i64) -> Self {
        let clamped = px.clamp(i64::from(Self::LEAST), i64::from(Self::MOST));
        let step = i64::from(Self::STEP);
        let snapped = (clamped + step / 2) / step * step;
        Self(snapped.clamp(i64::from(Self::LEAST), i64::from(Self::MOST)) as u16)
    }

    pub fn px(self) -> f32 {
        f32::from(self.0)
    }

    /// Its whole pixels.
    pub fn get(self) -> u16 {
        self.0
    }
}

/// What the UI state keeps for the DM screen.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    /// The row height, when the DM changed it on this computer.
    #[serde(default)]
    pub row_height: Option<u16>,
    /// The grid shown, by campaign. Private: only [`Kept::show`] changes it (with the page's
    /// mode), and a saved one comes back whole through serde at startup.
    #[serde(default)]
    shown: BTreeMap<Uuid, String>,
    /// The tab shown in each tile, by campaign.
    #[serde(default)]
    pub tabs: BTreeMap<Uuid, Vec<ShownTab>>,
}

/// The tab shown in one tile, by its grid, tile and tab IDs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "StoredTab")]
pub struct ShownTab {
    pub grid: String,
    pub tile: String,
    pub tab: TabId,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StoredTab {
    Current {
        grid: String,
        tile: String,
        tab: TabId,
    },
    Legacy {
        grid: String,
        tile: String,
        pin: PinRef,
    },
}

impl From<StoredTab> for ShownTab {
    fn from(value: StoredTab) -> Self {
        match value {
            StoredTab::Current { grid, tile, tab } => Self { grid, tile, tab },
            StoredTab::Legacy { grid, tile, pin } => Self {
                grid,
                tile,
                tab: TabId::legacy_entry(&pin),
            },
        }
    }
}

impl Kept {
    /// The index of the grid shown in `campaign`'s DM screen: the one kept for it while the
    /// screen still has it, else the first.
    pub fn shown(&self, campaign: Uuid, screen: &Screen) -> usize {
        self.shown
            .get(&campaign)
            .and_then(|id| {
                screen
                    .grids()
                    .iter()
                    .position(|grid| grid.id == GridId(id.clone()))
            })
            .unwrap_or(0)
    }

    /// The id of the grid kept as shown for `campaign`, if any.
    #[cfg(test)]
    pub fn shown_id(&self, campaign: Uuid) -> Option<&str> {
        self.shown.get(&campaign).map(String::as_str)
    }

    /// A `Kept` that shows `grid` in `campaign` (a saved UI state, for a test).
    #[cfg(test)]
    pub fn showing(campaign: Uuid, grid: &GridId) -> Self {
        Self {
            row_height: None,
            shown: BTreeMap::from([(campaign, grid.0.clone())]),
            tabs: BTreeMap::new(),
        }
    }

    /// Keep `height` as this computer's row height.
    pub fn keep_row_height(&mut self, height: RowHeight) {
        self.row_height = Some(height.get());
    }

    /// Show `grid` in `campaign`'s DM screen: the one way the grid shown changes. It takes the
    /// page's mode, so the grid shown and the mode never disagree, not even before the next
    /// frame (a drag on another grid drops at once).
    pub fn show<F: super::ArrangeForm>(
        &mut self,
        campaign: Uuid,
        grid: &GridId,
        mode: &mut super::PageMode<F>,
        screen: &super::DmScreen,
    ) {
        self.shown.insert(campaign, grid.0.clone());
        mode.shows(grid, screen);
    }

    /// The remembered tab. The current tab list resolves it before use.
    pub fn tab(&self, campaign: Uuid, grid: &GridId, tile: &TileId) -> Option<&TabId> {
        self.tabs
            .get(&campaign)?
            .iter()
            .find(|tab| tab.grid == grid.0 && tab.tile == tile.0)
            .map(|tab| &tab.tab)
    }

    pub fn select_tab(&mut self, campaign: Uuid, grid: &GridId, tile: &TileId, id: Option<TabId>) {
        if let Some(id) = id {
            self.show_tab(campaign, grid, tile, id);
        } else if let Some(tabs) = self.tabs.get_mut(&campaign) {
            tabs.retain(|tab| tab.grid != grid.0 || tab.tile != tile.0);
        }
    }

    /// Remember one tab for this tile.
    pub fn show_tab(&mut self, campaign: Uuid, grid: &GridId, tile: &TileId, id: TabId) {
        let tabs = self.tabs.entry(campaign).or_default();
        match tabs
            .iter_mut()
            .find(|tab| tab.grid == grid.0 && tab.tile == tile.0)
        {
            Some(tab) => tab.tab = id,
            None => tabs.push(ShownTab {
                grid: grid.0.clone(),
                tile: tile.0.clone(),
                tab: id,
            }),
        }
    }
}

/// The DM screen's settings now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub row_height: RowHeight,
}

/// The one way to the DM screen's settings.
pub fn settings(kept: &Kept) -> Settings {
    Settings {
        row_height: kept
            .row_height
            .map_or(RowHeight::DEFAULT, |px| RowHeight::new(i64::from(px))),
    }
}
