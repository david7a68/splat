use std::{
    collections::HashSet,
    fs,
    path::{Component, Path, PathBuf},
    time::SystemTime,
};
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

/// A campaign's files can live in a separate Session folder. A draft or job
/// keeps the root it opened, even if the campaign changes its folder setting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CampaignFiles {
    pub id: Uuid,
    pub root: PathBuf,
}

/// A draft can wait for a read. A refusal needs the DM's attention.
#[derive(Debug)]
pub enum NoteAccessError {
    Read(String),
    Refused(String),
}

impl NoteAccessError {
    pub fn words(self) -> String {
        match self {
            Self::Read(why) | Self::Refused(why) => why,
        }
    }
}

impl CampaignFiles {
    fn relative<'a>(&self, file: &'a Path) -> Result<&'a Path, String> {
        file.strip_prefix(&self.root)
            .map_err(|_| format!("{} is outside the current folder.", file.display()))
    }

    pub fn check_note(&self, path: &Path) -> Result<(), String> {
        self.note_access(path).map_err(NoteAccessError::words)
    }

    pub fn note_access(&self, path: &Path) -> Result<(), NoteAccessError> {
        let relative = self.relative(path).map_err(NoteAccessError::Refused)?;
        // A failed folder read or a claim on the root names the folder or its manifest.
        let for_note = |why| format!("{}: {why}", relative.display());
        let parents = relative.ancestors().skip(1);
        let claims = crate::content::campaign_ancestors(&self.root, self.id, parents)
            .map_err(|why| NoteAccessError::Read(for_note(why)))?;
        claims
            .check_destination("")
            .map_err(|why| NoteAccessError::Refused(for_note(why)))?;
        claims
            .check_destination(relative)
            .map_err(NoteAccessError::Refused)
    }

    pub fn note_written(&self, path: &Path) {
        if let Ok(relative) = self.relative(path) {
            crate::content::campaign_note_written(&self.root, self.id, &relative.to_string_lossy());
        }
    }

    /// Check every path against a fresh read before changing any file.
    pub fn check_files<'a>(&self, paths: impl IntoIterator<Item = &'a Path>) -> Result<(), String> {
        let files = paths
            .into_iter()
            .map(|path| self.relative(path))
            .collect::<Result<Vec<_>, _>>()?;
        crate::content::check_campaign_files(&self.root, self.id, files.into_iter())
    }
}

/// One read of a tree or list of notes. Without a watch, checking a folder
/// lists every sibling in it. Visit the common parents only once per read.
/// Writes still use the campaign's own fresh checks.
pub struct CampaignFolders {
    campaign: Option<CampaignFiles>,
    seen: HashSet<PathBuf>,
}

impl CampaignFolders {
    pub fn new(campaign: Option<CampaignFiles>) -> Self {
        Self {
            campaign,
            seen: HashSet::new(),
        }
    }

    pub fn owns_folder(&mut self, folder: &Path) -> bool {
        self.check_folder(folder).is_ok()
    }

    pub fn check_folder(&mut self, folder: &Path) -> Result<(), String> {
        self.check(folder, false)
    }

    /// Poll a set of sibling folders, checking their parent on every pass.
    pub fn owned_children(
        &mut self,
        parent: &Path,
        empty: &mut crate::content::FoldersWithoutNotes,
        now: SystemTime,
    ) -> impl Iterator<Item = fs::DirEntry> {
        let previous = std::mem::take(empty);
        let entries = fs::read_dir(parent)
            .ok()
            .filter(|_| self.owns_folder(parent));
        let children = entries.into_iter().flatten().flatten();
        children.filter(move |entry| {
            let Some(owner) = &self.campaign else {
                return true;
            };
            empty.owns_child(&previous, &owner.root, owner.id, entry.path(), now)
        })
    }

    pub fn check_note(&mut self, note: &Path) -> Result<(), String> {
        self.check(note, true)
    }

    fn check(&mut self, path: &Path, file: bool) -> Result<(), String> {
        let Some(campaign) = &self.campaign else {
            return Ok(());
        };
        let relative = campaign.relative(path)?;
        let folders = relative
            .ancestors()
            .skip(usize::from(file))
            .take_while(|dir| self.seen.insert(dir.to_path_buf()));
        crate::content::campaign_ancestors(&campaign.root, campaign.id, folders)?
            .check_destination(relative)
    }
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

    pub fn files(&self) -> CampaignFiles {
        self.files_in(&self.path)
    }

    /// Only a separately selected folder sets a new boundary. Inside the campaign,
    /// any ancestor up to the campaign itself can still claim a note.
    pub fn files_in(&self, folder: &Path) -> CampaignFiles {
        let root = if folder.starts_with(&self.path) {
            &self.path
        } else {
            folder
        };
        CampaignFiles {
            root: root.to_owned(),
            id: self.id,
        }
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
