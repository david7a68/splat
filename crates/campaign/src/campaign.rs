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

#[derive(Clone, Copy)]
pub enum StorageFolder {
    Sessions,
    Runs,
}

impl Campaign {
    pub fn local(id: Uuid, name: impl Into<String>, path: impl Into<PathBuf>) -> Self {
        Self {
            id,
            name: name.into(),
            path: path.into(),
            dndbeyond_campaign_id: None,
            dndbeyond_campaign_name: None,
        }
    }

    pub fn same_metadata(&self, other: &Self) -> bool {
        self.id == other.id
            && self.name == other.name
            && self.dndbeyond_campaign_id == other.dndbeyond_campaign_id
            && self.dndbeyond_campaign_name == other.dndbeyond_campaign_name
    }

    pub fn storage_folder(&self, name: &str, kind: StorageFolder) -> Result<PathBuf, String> {
        let whose = match kind {
            StorageFolder::Sessions => "Session",
            StorageFolder::Runs => "Run",
        };
        let name = name.trim();
        if name.is_empty() {
            return Err(format!("Enter a {} folder.", whose.to_lowercase()));
        }
        let path = Path::new(name);
        if path.components().any(|part| part == Component::ParentDir) {
            return Err(format!("{whose} folders cannot contain “..”."));
        }
        Ok(self.path.join(path))
    }
}
