//! The identity and location of a local campaign.
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Campaign {
    pub id: Uuid,
    pub name: String,
    pub path: PathBuf,
    #[serde(default)]
    pub dndbeyond_campaign_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
