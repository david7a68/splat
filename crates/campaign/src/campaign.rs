use std::path::{Component, Path, PathBuf};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq)]
pub struct Campaign {
    pub id: Uuid,
    pub name: String,
    /// The names from before, as its own file keeps them. Notes still have them.
    pub old_names: Vec<String>,
    pub path: PathBuf,
    pub dndbeyond_campaign_id: Option<String>,
    pub dndbeyond_campaign_name: Option<String>,
}

#[derive(Clone, Copy)]
pub enum StorageFolder {
    Sessions,
    Runs,
}

/// The old names of a campaign that has the name `to` now in place of `from`.
pub fn old_names_after(mut old: Vec<String>, from: &str, to: &str) -> Vec<String> {
    if from != to {
        old.retain(|name| name != to && name != from);
        old.push(from.to_owned());
    }
    old
}

impl Campaign {
    pub fn local(id: Uuid, name: impl Into<String>, path: impl Into<PathBuf>) -> Self {
        Self {
            id,
            name: name.into(),
            old_names: Vec::new(),
            path: path.into(),
            dndbeyond_campaign_id: None,
            dndbeyond_campaign_name: None,
        }
    }

    /// What its notes belong to. The name and the link can change under an open note.
    pub fn place(&self) -> (Uuid, &Path) {
        (self.id, &self.path)
    }

    /// The notes of this campaign, even if another campaign was put in its folder.
    pub fn read_folder(&self) -> Result<std::sync::Arc<crate::content::Folder>, String> {
        crate::content::read_campaign(&self.path, Some(self.id))
    }

    /// Check every path of an action against one fresh read before changing any file.
    pub fn check_files<'a>(&self, paths: impl IntoIterator<Item = &'a Path>) -> Result<(), String> {
        let files = paths
            .into_iter()
            .filter_map(|path| path.strip_prefix(&self.path).ok());
        crate::content::check_campaign_files(&self.path, self.id, files)
    }

    pub fn same_metadata(&self, other: &Self) -> bool {
        let path = self.path.clone();
        *self
            == Self {
                path,
                ..other.clone()
            }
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
