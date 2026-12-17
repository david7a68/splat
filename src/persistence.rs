use serde::{Deserialize, Serialize};
use std::{collections::HashSet, fs, path::PathBuf};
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
    pub campaigns: Vec<Campaign>,
    #[serde(default)]
    pub modules: Vec<Module>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unregistered_modules: Vec<Module>,
}

impl Default for UserData {
    fn default() -> Self {
        Self {
            version: 3,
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
        if self.version != 3 {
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
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct LegacyProject {
        id: Uuid,
        name: String,
        path: PathBuf,
        #[serde(default)]
        dndbeyond_campaign_ids: Vec<String>,
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Legacy {
        version: u32,
        #[serde(default)]
        active_project_id: Option<Uuid>,
        #[serde(default)]
        active_project_ids: Vec<Uuid>,
        projects: Vec<LegacyProject>,
    }
    let value: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|_| "The settings file is invalid. It has not been changed.".to_owned())?;
    if matches!(value.get("version").and_then(|v| v.as_u64()), Some(1 | 2)) {
        let legacy: Legacy = serde_json::from_value(value)
            .map_err(|_| "The old settings file is invalid. It has not been changed.".to_owned())?;
        let mut campaigns = Vec::new();
        for project in legacy.projects {
            if project.dndbeyond_campaign_ids.len() > 1 {
                return Err("Old settings contain multiple D&D Beyond links for one campaign. Keep one ID per entry in settings.json, then reload. The file has not been changed.".into());
            }
            campaigns.push(Campaign {
                id: project.id,
                name: project.name,
                path: project.path,
                dndbeyond_campaign_id: project.dndbeyond_campaign_ids.into_iter().next(),
                dndbeyond_campaign_name: None,
            });
        }
        Ok(UserData {
            version: 3,
            active_campaign_id: if legacy.version == 1 {
                legacy.active_project_id
            } else {
                legacy.active_project_ids.first().copied()
            },
            campaigns,
            modules: Vec::new(),
            unregistered_modules: Vec::new(),
        })
    } else {
        serde_json::from_value(value)
            .map_err(|_| "The settings file is invalid. It has not been changed.".to_owned())
    }
}

pub struct Store {
    pub path: PathBuf,
    // A load error blocks writes. Saving also detects changes made by another instance.
    baseline: Option<Vec<u8>>,
    loaded: bool,
    /// The last completed settings write, including Undo. A refusal leaves it alone.
    pub(crate) warning: Option<(String, Vec<PathBuf>)>,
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
            warning: None,
        }
    }

    fn read(&self) -> Result<Option<Vec<u8>>, String> {
        match fs::read(&self.path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err("Could not read settings. Check the file and its permissions.".into()),
        }
    }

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
    pub(crate) fn put_back(&mut self, written: &[u8], before: &[u8]) -> Result<UserData, String> {
        if !self.loaded || self.baseline.as_deref() != Some(written) {
            return Err("Settings changed since then. Reload them first.".into());
        }
        if self.read()?.as_deref() != Some(written) {
            return Err("Settings changed outside this window. Reload them before saving.".into());
        }
        let data = decode(before)?;
        data.validate()?;
        let change = crate::file_batch::Change {
            path: self.path.clone(),
            before: Some(written.to_vec()),
            after: Some(before.to_vec()),
        };
        self.write(&[change])?;
        self.baseline = Some(before.to_vec());
        Ok(data)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn save(&mut self, data: &UserData) -> Result<(), String> {
        self.save_with(data, Vec::new())
    }

    fn write(&mut self, changes: &[crate::file_batch::Change]) -> Result<(), String> {
        self.warning = crate::file_batch::apply(changes).done()?.map(|words| {
            let folders = changes
                .iter()
                .filter_map(|change| change.path.parent().map(PathBuf::from))
                .collect();
            (words, folders)
        });
        Ok(())
    }

    /// The rename succeeded. Retry only the missing directory sync, never the action
    /// that wrote the files. An outside edit is still a reason to reload.
    pub(crate) fn retry_save(&mut self, data: &UserData) {
        let checked = self.check_save(data);
        if let Some((words, folders)) = &mut self.warning {
            if let Err(error) = checked.and_then(|()| {
                folders.iter().try_for_each(|folder| {
                    crate::file_batch::sync_folder(folder)
                        .map_err(|error| crate::file_batch::unsynced_words(folder, &error))
                })
            }) {
                *words = error;
            } else {
                self.warning = None;
            }
        }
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
        self.write(&changes)?;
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
    fn legacy_versions_preserve_ids_paths_and_unique_links_without_rewriting() {
        let dir = tempfile::tempdir().unwrap();
        for version in [1, 2] {
            let id = Uuid::new_v4();
            let mut old = serde_json::json!({"version":version,"projects":[{"id":id,"name":"Old","path":dir.path(),"dndbeyond_campaign_ids":["12"]}]});
            if version == 1 {
                old["active_project_id"] = serde_json::json!(id);
            } else {
                old["active_project_ids"] = serde_json::json!([id]);
            }
            let path = dir.path().join("settings.json");
            let bytes = serde_json::to_vec(&old).unwrap();
            fs::write(&path, &bytes).unwrap();
            let mut store = Store::at(path.clone());
            let data = store.load().unwrap();
            assert_eq!(data.version, 3);
            assert_eq!(data.active_campaign_id, Some(id));
            assert_eq!(data.campaigns[0].id, id);
            assert_eq!(data.campaigns[0].path, dir.path());
            assert_eq!(
                data.campaigns[0].dndbeyond_campaign_id.as_deref(),
                Some("12")
            );
            assert_eq!(fs::read(&path).unwrap(), bytes);
            store.save(&data).unwrap();
            let saved: serde_json::Value =
                serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            assert!(saved.get("projects").is_none());
            assert_eq!(Store::at(path).load().unwrap(), data);
        }
    }

    #[test]
    fn ambiguous_legacy_links_block_writes_and_preserve_file() {
        let dir = tempfile::tempdir().unwrap();
        for duplicate in [false, true] {
            let mut entries = vec![
                serde_json::json!({"id":Uuid::new_v4(),"name":"One","path":dir.path(),"dndbeyond_campaign_ids":if duplicate { vec!["12"] } else { vec!["12","34"] }}),
            ];
            if duplicate {
                entries.push(serde_json::json!({"id":Uuid::new_v4(),"name":"Two","path":dir.path(),"dndbeyond_campaign_ids":["12"]}));
            }
            let bytes = serde_json::to_vec(
                &serde_json::json!({"version":2,"active_project_ids":[],"projects":entries}),
            )
            .unwrap();
            let path = dir.path().join("settings.json");
            fs::write(&path, &bytes).unwrap();
            let mut store = Store::at(path.clone());
            assert!(store.load().is_err());
            assert!(store.save(&UserData::default()).is_err());
            assert_eq!(fs::read(path).unwrap(), bytes);
        }
    }

    #[test]
    fn invalid_and_future_settings_are_preserved() {
        let dir = tempfile::tempdir().unwrap();
        for content in [
            "broken",
            r#"{"version":4,"active_campaign_id":null,"campaigns":[]}"#,
            r#"{"version":3,"active_campaign_id":null,"campaigns":[],"future":true}"#,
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
        assert_eq!(store.load().unwrap(), data);
        data.modules.clear();
        store.save(&data).unwrap();
        let loaded = store.load().unwrap();
        assert_eq!(loaded.campaigns, vec![campaign.clone()]);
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

        let path = dir.path().join("retry.json");
        let mut store = Store::at(path.clone());
        store.load().unwrap();
        crate::file_batch::fail_folder_sync(true);
        store.save(&UserData::default()).unwrap();
        crate::file_batch::fail_folder_sync(false);
        fs::write(&path, "external edit").unwrap();
        store.retry_save(&UserData::default());
        assert!(
            store
                .warning
                .as_ref()
                .is_some_and(|(words, _)| words.contains("changed outside")),
            "retry must report an outside edit"
        );
        assert!(store.save(&UserData::default()).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "external edit");
    }
}
