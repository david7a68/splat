//! The identity and location of a local campaign.
use std::path::{Component, Path, PathBuf};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq)]
pub struct Campaign {
    pub id: Uuid,
    pub name: String,
    pub path: PathBuf,
    pub dndbeyond_campaign_id: Option<String>,
    pub dndbeyond_campaign_name: Option<String>,
}

/// Which campaign storage setting names a folder.
#[derive(Clone, Copy)]
pub enum StorageFolder {
    Sessions,
    Runs,
}

impl Campaign {
    /// A local campaign before the DM links it to D&D Beyond.
    pub fn local(id: Uuid, name: impl Into<String>, path: impl Into<PathBuf>) -> Self {
        Self {
            id,
            name: name.into(),
            path: path.into(),
            dndbeyond_campaign_id: None,
            dndbeyond_campaign_name: None,
        }
    }

    /// The values the campaign carries with it when the folder moves.
    pub fn same_metadata(&self, other: &Self) -> bool {
        self.id == other.id
            && self.name == other.name
            && self.dndbeyond_campaign_id == other.dndbeyond_campaign_id
            && self.dndbeyond_campaign_name == other.dndbeyond_campaign_name
    }

    /// Resolve a storage setting relative to the campaign, or use its full path as given.
    pub fn storage_folder(&self, name: &str, kind: StorageFolder) -> Result<PathBuf, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err(match kind {
                StorageFolder::Sessions => "Enter a session folder.",
                StorageFolder::Runs => "Enter a run folder.",
            }
            .into());
        }
        let path = Path::new(name);
        if path.components().any(|part| part == Component::ParentDir) {
            return Err(match kind {
                StorageFolder::Sessions => "Session folders cannot contain “..”.",
                StorageFolder::Runs => "Run folders cannot contain “..”.",
            }
            .into());
        }
        Ok(self.path.join(path))
    }
}
