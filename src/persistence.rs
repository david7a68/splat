use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::PathBuf,
};
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Module {
    pub id: Uuid,
    pub name: String,
    pub path: PathBuf,
}

pub use splat_campaign::campaign::Campaign;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct UserData {
    pub version: u32,
    pub active_campaign_id: Option<Uuid>,
    #[serde(with = "registrations")]
    pub campaigns: Vec<Campaign>,
    pub modules: Vec<Module>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unregistered_modules: Vec<Module>,
}

/// A computer registers a folder and the identity it expects there. Until the
/// manifest is read, the folder label identifies it for repair and it has no link.
mod registrations {
    use super::*;

    #[derive(Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Registration {
        id: Uuid,
        path: PathBuf,
    }

    pub(super) fn serialize<S: serde::Serializer>(
        campaigns: &[Campaign],
        out: S,
    ) -> Result<S::Ok, S::Error> {
        out.collect_seq(campaigns.iter().map(|c| Registration {
            id: c.id,
            path: c.path.clone(),
        }))
    }

    pub(super) fn deserialize<'de, D: serde::Deserializer<'de>>(
        input: D,
    ) -> Result<Vec<Campaign>, D::Error> {
        Ok(Vec::<Registration>::deserialize(input)?
            .into_iter()
            .map(|Registration { id, path }| registration(id, path))
            .collect())
    }
}

pub(crate) fn registration(id: Uuid, path: PathBuf) -> Campaign {
    let label = path
        .file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned();
    Campaign::local(id, label, path)
}

impl Default for UserData {
    fn default() -> Self {
        Self {
            version: 4,
            active_campaign_id: None,
            campaigns: Vec::new(),
            modules: Vec::new(),
            unregistered_modules: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FolderKind {
    Campaign,
    Package,
}

/// Resolve links in existing ancestors even when the final folders do not exist yet.
fn resolve_folder(path: &std::path::Path) -> Result<PathBuf, String> {
    let mut folder = path;
    let mut tail = Vec::new();
    let mut resolved = loop {
        match folder.canonicalize() {
            Ok(existing) => break existing,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let name = folder
                    .file_name()
                    .ok_or("Choose an existing parent folder.")?;
                tail.push(name);
                folder = folder.parent().ok_or("Choose an existing parent folder.")?;
            }
            Err(error) => return Err(splat_content::file_fault::on_read(folder)(error)),
        }
    };
    resolved.extend(tail.into_iter().rev());
    Ok(resolved)
}

impl UserData {
    pub(crate) fn by_id(&self) -> HashMap<Uuid, &Campaign> {
        self.campaigns.iter().map(|c| (c.id, c)).collect()
    }

    /// Name and link changes belong to the manifest alone. A save of either
    /// leaves even the hand formatting of the local settings file alone.
    pub(crate) fn same_settings(&self, other: &Self) -> bool {
        self.active_campaign_id == other.active_campaign_id
            && self.modules == other.modules
            && self.unregistered_modules == other.unregistered_modules
            && self
                .campaigns
                .iter()
                .map(|c| (c.id, &c.path))
                .eq(other.campaigns.iter().map(|c| (c.id, &c.path)))
    }

    /// Creation, registration and reading settings compare the same roots. Sort
    /// by path components so the first descendant immediately follows its parent.
    pub(crate) fn check_folders(
        &self,
        candidate: Option<(&std::path::Path, FolderKind)>,
    ) -> Result<(), String> {
        use FolderKind::{Campaign, Package};
        let registered = |path: &PathBuf| resolve_folder(path).unwrap_or_else(|_| path.clone());
        let mut roots: Vec<_> = self
            .campaigns
            .iter()
            .map(|c| (registered(&c.path), Campaign))
            .chain(self.modules.iter().map(|m| (registered(&m.path), Package)))
            .collect();
        if let Some((path, kind)) = candidate {
            roots.push((resolve_folder(path)?, kind));
        }
        roots.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        for pair in roots.windows(2) {
            if pair[1].0.starts_with(&pair[0].0) {
                return Err(if pair[0].1 == Campaign && pair[1].1 == Campaign {
                    "Keep each campaign in a separate folder, outside other campaign folders."
                } else {
                    "Keep package folders separate from campaign folders and other packages."
                }
                .into());
            }
        }
        Ok(())
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.version != 4 {
            return Err(
                "This settings version is not supported. The file has not been changed.".into(),
            );
        }
        let mut module_ids = HashSet::new();
        let mut module_paths = HashSet::new();
        for module in &self.modules {
            if module.id.is_nil()
                || !module_ids.insert(module.id)
                || !module_paths.insert(&module.path)
                || module.name.trim().is_empty()
                || !module.path.is_absolute()
            {
                return Err("Each package needs a unique UUID, folder, and a name.".into());
            }
        }
        let mut ids = HashSet::new();
        let mut remote_ids = HashSet::new();
        for campaign in &self.campaigns {
            if campaign.id.is_nil()
                || !ids.insert(campaign.id)
                || campaign.name.trim().is_empty()
                || !campaign.path.is_absolute()
            {
                return Err(
                    "Each campaign needs a unique UUID, a name, and an absolute folder path."
                        .into(),
                );
            }
            if let Some(id) = &campaign.dndbeyond_campaign_id {
                let numeric = id
                    .parse::<u64>()
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or("D&D Beyond campaign IDs must be positive numbers.")?;
                if !remote_ids.insert(numeric) {
                    return Err("A D&D Beyond campaign can only be linked to one local campaign. Remove the duplicate link before saving.".into());
                }
            }
        }
        self.check_folders(None)?;
        if self.active_campaign_id.is_some_and(|id| !ids.contains(&id)) {
            return Err("The selected campaign is not in the campaign list.".into());
        }
        Ok(())
    }
}

fn decode(bytes: &[u8]) -> Result<UserData, String> {
    serde_json::from_slice(bytes)
        .map_err(|_| "The settings file is invalid. It has not been changed.".to_owned())
}

pub struct Store {
    pub path: PathBuf,
    // A load error blocks writes. Saving also detects changes made by another instance.
    baseline: Option<Vec<u8>>,
    loaded: bool,
}

impl Store {
    #[cfg(not(any(test, feature = "test-support")))]
    pub fn user() -> Result<Self, String> {
        let dirs = directories::ProjectDirs::from("", "", "splat")
            .ok_or("Could not find your user settings directory.")?;
        Ok(Self::at(dirs.config_dir().join("settings.json")))
    }

    // Test builds must name a temporary file. They cannot open the user's settings.
    #[cfg(any(test, feature = "test-support"))]
    pub fn user() -> Result<Self, String> {
        Err("Test builds have no user settings.".into())
    }

    pub fn at(path: PathBuf) -> Self {
        Self {
            path,
            baseline: None,
            loaded: false,
        }
    }

    fn read(&self) -> Result<Option<Vec<u8>>, String> {
        match fs::read(&self.path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err("Could not read settings. Check the file and its permissions.".into()),
        }
    }

    /// Read local registrations only. Campaigns reads their names and links from the manifests.
    pub fn load(&mut self) -> Result<UserData, String> {
        self.loaded = false;
        let bytes = self.read()?;
        let data: UserData = match &bytes {
            Some(bytes) => decode(bytes)?,
            None => UserData::default(),
        };
        data.validate()?;
        self.baseline = bytes;
        self.loaded = true;
        Ok(data)
    }

    pub(crate) fn check_save(&self, data: &UserData) -> Result<(), String> {
        if !self.loaded {
            return Err("Reload a valid settings file before saving changes.".into());
        }
        data.validate()?;
        if self.read()? != self.baseline {
            return Err("Settings changed outside this window. Reload them before saving.".into());
        }
        Ok(())
    }

    /// The settings file's bytes as Splat last read or wrote them (`None`: there was no file).
    pub(crate) fn baseline(&self) -> Option<&[u8]> {
        self.baseline.as_deref()
    }

    /// Undo of Splat's own last write: while the file still holds `written`, the bytes that
    /// write made, it gets `before` back byte for byte (hand formatting stays). Other bytes in
    /// the file are an outside change: they stay, and the Undo refuses with that reason.
    pub(crate) fn put_back(&mut self, written: &[u8], before: &[u8]) -> Result<(), String> {
        if !self.loaded || self.baseline.as_deref() != Some(written) {
            return Err("Settings changed since then. Reload them first.".into());
        }
        if self.read()?.as_deref() != Some(written) {
            return Err("Settings changed outside this window. Reload them before saving.".into());
        }
        let change = crate::file_batch::Change {
            path: self.path.clone(),
            before: Some(written.to_vec()),
            after: Some(before.to_vec()),
        };
        crate::file_batch::apply(&[change]).done()?;
        self.baseline = Some(before.to_vec());
        Ok(())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn save(&mut self, data: &UserData) -> Result<(), String> {
        self.save_with(data, Vec::new())
    }

    pub(crate) fn save_with(
        &mut self,
        data: &UserData,
        mut changes: Vec<crate::file_batch::Change>,
    ) -> Result<(), String> {
        self.check_save(data)?;
        let parent = self.path.parent().ok_or("Invalid settings directory.")?;
        fs::create_dir_all(parent).map_err(|_| "Could not create the settings directory.")?;
        let mut bytes =
            serde_json::to_vec_pretty(data).map_err(|_| "Could not encode settings.")?;
        bytes.push(b'\n');
        changes.push(crate::file_batch::Change {
            path: self.path.clone(),
            before: self.baseline.clone(),
            after: Some(bytes.clone()),
        });
        crate::file_batch::apply(&changes).done()?;
        self.baseline = Some(bytes);
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;

    fn campaign(id: Uuid, path: PathBuf, remote: Option<&str>) -> Campaign {
        Campaign {
            id,
            name: "Campaign".into(),
            path,
            dndbeyond_campaign_id: remote.map(str::to_owned),
            dndbeyond_campaign_name: None,
        }
    }

    #[test]
    fn invalid_and_future_settings_are_preserved() {
        let dir = tempfile::tempdir().unwrap();
        for content in [
            "broken",
            r#"{"version":5,"active_campaign_id":null,"campaigns":[],"modules":[]}"#,
            r#"{"version":4,"active_campaign_id":null,"campaigns":[],"modules":[],"future":true}"#,
        ] {
            let path = dir.path().join("settings.json");
            fs::write(&path, content).unwrap();
            let mut store = Store::at(path.clone());
            assert!(store.load().is_err());
            assert!(store.save(&UserData::default()).is_err());
            assert_eq!(fs::read_to_string(path).unwrap(), content);
        }
    }

    #[test]
    fn rejects_duplicate_remote_links_including_numeric_aliases() {
        let dir = tempfile::tempdir().unwrap();
        let mut data = UserData {
            campaigns: vec![
                campaign(Uuid::new_v4(), dir.path().join("one"), Some("12")),
                campaign(Uuid::new_v4(), dir.path().join("two"), Some("012")),
            ],
            ..Default::default()
        };
        assert!(data.validate().is_err());
        data.campaigns[1].dndbeyond_campaign_id = Some("34".into());
        assert!(data.validate().is_ok());
        data.active_campaign_id = Some(Uuid::new_v4());
        assert!(data.validate().is_err());
    }

    #[test]
    fn module_registration_round_trips_without_changing_campaigns() {
        let temp = tempfile::tempdir().unwrap();
        let mut store = Store::at(temp.path().join("settings.json"));
        let mut data = store.load().unwrap();
        let campaign = campaign(Uuid::new_v4(), temp.path().join("campaign"), Some("12"));
        data.active_campaign_id = Some(campaign.id);
        data.campaigns.push(campaign.clone());
        data.modules.push(Module {
            id: Uuid::new_v4(),
            name: "Homebrew".into(),
            path: temp.path().join("module"),
        });
        store.save(&data).unwrap();
        let saved: serde_json::Value = serde_json::from_slice(store.baseline().unwrap()).unwrap();
        assert_eq!(
            saved["campaigns"][0],
            serde_json::json!({"id": campaign.id, "path": campaign.path})
        );
        let registration = Campaign::local(campaign.id, "campaign", campaign.path.clone());
        let loaded = store.load().unwrap();
        assert_eq!(loaded.modules, data.modules);
        assert_eq!(loaded.campaigns, std::slice::from_ref(&registration));
        data.modules.clear();
        store.save(&data).unwrap();
        let loaded = store.load().unwrap();
        assert_eq!(loaded.campaigns, [registration]);
        assert_eq!(loaded.active_campaign_id, Some(campaign.id));
    }

    #[test]
    fn external_edits_are_preserved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut store = Store::at(path.clone());
        assert!(store.load().unwrap().campaigns.is_empty());
        fs::write(&path, "external edit").unwrap();
        assert!(store.save(&UserData::default()).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "external edit");
    }
}
