//! What this computer keeps for the DM screen: the row height, and the grid and tabs shown.
use super::Screen;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

/// 48 to 120 px in steps of 4.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowHeight(u16);

impl RowHeight {
    pub const LEAST: u16 = 48;
    pub const MOST: u16 = 120;
    pub const STEP: u16 = 4;

    pub fn new(px: i64) -> Self {
        let px = px.clamp(Self::LEAST.into(), Self::MOST.into()) as u16;
        Self((px + Self::STEP / 2) / Self::STEP * Self::STEP)
    }

    pub fn px(self) -> f32 {
        self.0.into()
    }

    pub fn get(self) -> u16 {
        self.0
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    #[serde(default)]
    pub row_height: Option<u16>,
    /// The grid shown in each campaign.
    #[serde(default)]
    pub shown: BTreeMap<Uuid, String>,
    #[serde(default)]
    pub tabs: BTreeMap<Uuid, Vec<ShownTab>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShownTab {
    pub grid: String,
    pub tile: String,
    pub tab: String,
}

impl Kept {
    pub fn shown(&self, campaign: Uuid, screen: &Screen) -> usize {
        let id = self.shown.get(&campaign);
        let at = id.and_then(|id| screen.grids.iter().position(|grid| grid.id == *id));
        at.unwrap_or(0)
    }

    pub fn row_height(&self) -> RowHeight {
        RowHeight::new(self.row_height.unwrap_or(72).into())
    }

    pub fn tab(&self, campaign: Uuid, key: &super::TileKey) -> Option<&str> {
        let tabs = self.tabs.get(&campaign)?;
        let shown = tabs.iter().find(|tab| tab.of(key))?;
        Some(&shown.tab)
    }

    pub fn select_tab(&mut self, campaign: Uuid, key: &super::TileKey, tab: Option<String>) {
        let tabs = self.tabs.entry(campaign).or_default();
        tabs.retain(|shown| !shown.of(key));
        tabs.extend(tab.map(|tab| ShownTab {
            grid: key.grid.clone(),
            tile: key.tile.clone(),
            tab,
        }));
    }
}

impl ShownTab {
    fn of(&self, key: &super::TileKey) -> bool {
        self.grid == key.grid && self.tile == key.tile
    }
}
