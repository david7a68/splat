//! Where the app was when it closed. This is convenience state beside the settings file, so a bad
//! value costs only itself and a bad file is ignored.
use crate::sessions::page::{Notebook, play::SessionPlace};
use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use serde_json::Value;
use splat_content::file_fault;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};
use uuid::Uuid;

/// Held for the whole app lifetime. The OS releases it, also after a crash.
pub struct InstanceLock(#[allow(dead_code, reason = "the open file is the lock")] fs::File);

impl InstanceLock {
    #[allow(
        clippy::disallowed_methods,
        reason = "the instance lock is in the user config folder, outside every campaign; it holds no bytes"
    )]
    pub fn acquire(path: &Path) -> Result<Self, String> {
        let parent = path.parent().ok_or("Invalid lock location.")?;
        fs::create_dir_all(parent).map_err(file_fault::on_make_folder(parent))?;
        let mut options = fs::OpenOptions::new();
        let options = options.read(true).write(true).create(true).truncate(false);
        let file = options.open(path).map_err(file_fault::on_write(path))?;
        file.try_lock()
            .map_err(|_| "Splat is already open. Use the open window before starting another.")?;
        Ok(Self(file))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OpenRun {
    pub campaign: Uuid,
    pub path: PathBuf,
    /// The open run's ID and its destination (including an explicit No session).
    pub owner: (Uuid, Option<Uuid>),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiState {
    pub page: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub open_run: Option<OpenRun>,
    /// The session choice of each campaign.
    #[serde(deserialize_with = "entries")]
    pub session_places: BTreeMap<Uuid, SessionPlace>,
    /// The sessions of each campaign whose play ended.
    #[serde(deserialize_with = "entries")]
    pub ended_sessions: BTreeMap<Uuid, Arc<BTreeSet<Uuid>>>,
    /// Where the DM was in each campaign.
    #[serde(deserialize_with = "entries")]
    pub last_places: BTreeMap<Uuid, crate::places::Item>,
    pub column_widths: BTreeMap<String, f32>,
    #[serde(deserialize_with = "or_default")]
    pub touchpad_speed: crate::touchpad::TouchpadSpeed,
    #[serde(deserialize_with = "or_default")]
    pub text_size: crate::text_size::TextSize,
    pub less_motion: bool,
    pub party_bar: Option<bool>,
    pub party_sync_off: BTreeSet<Uuid>,
    pub party_member: BTreeMap<Uuid, String>,
    /// The HP that the DM set on the Party page.
    #[serde(deserialize_with = "or_default")]
    pub party_hp: splat_party::party::OwnValues,
    #[serde(deserialize_with = "entries")]
    pub notebooks: BTreeMap<Uuid, Notebook>,
    /// The open World note of each campaign, and the list around it.
    #[serde(deserialize_with = "entries")]
    pub world_places: BTreeMap<Uuid, crate::world::page::Left>,
    pub dm_screen: crate::screen::Kept,
    /// The entries that Lookup showed last in each campaign.
    #[serde(deserialize_with = "entries")]
    pub lookup_recent: crate::lookup::KeptRecent,
    #[serde(deserialize_with = "or_default")]
    pub window: Option<WindowPlace>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WindowPlace {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    #[serde(default, deserialize_with = "or_default")]
    pub state: WindowState,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowState {
    #[default]
    Normal,
    Maximized,
    FullScreen,
}

/// World had a layout `Directory`: all notes, or the notes of one place, with their details. A file
/// of that time opens the same notes in the one list. The next save writes the new form.
fn one_world_list(mut file: Value) -> Value {
    let places = file.get_mut("world_places").and_then(Value::as_object_mut);
    for left in places.into_iter().flat_map(|places| places.values_mut()) {
        let directory = left.pointer_mut("/layout/Directory").map(Value::take);
        if let Some(scope) = directory {
            left["layout"] = match scope {
                Value::Null => "Places".into(),
                scope => serde_json::json!({ "Within": scope }),
            };
            left["details"] = true.into();
        }
    }
    file
}

fn or_default<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(
    input: D,
) -> Result<T, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(input)?).unwrap_or_default())
}

fn entries<'de, D: Deserializer<'de>, V: DeserializeOwned>(
    input: D,
) -> Result<BTreeMap<Uuid, V>, D::Error> {
    let Value::Object(map) = Value::deserialize(input)? else {
        return Ok(BTreeMap::new());
    };
    let read =
        |(key, value): (String, _)| Some((key.parse().ok()?, serde_json::from_value(value).ok()?));
    Ok(map.into_iter().filter_map(read).collect())
}

#[derive(Default)]
pub struct Store {
    path: Option<PathBuf>,
    saved: UiState,
}

impl Store {
    #[cfg(not(test))]
    pub fn user() -> Self {
        let dirs = directories::ProjectDirs::from("", "", "splat");
        Self {
            path: dirs.map(|dirs| dirs.config_dir().join("ui-state.json")),
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub fn user() -> Self {
        Self::default()
    }

    #[cfg(test)]
    pub fn at(path: PathBuf) -> Self {
        Self {
            path: Some(path),
            ..Self::default()
        }
    }

    /// Recovery lives on this computer, outside the campaign and its sync folder.
    pub fn draft_path(&self, campaign: Option<Uuid>) -> Option<PathBuf> {
        let name = campaign.map_or("drafts.json".into(), |id| format!("drafts-{id}.json"));
        Some(self.path.as_ref()?.with_file_name(name))
    }

    pub fn load(&mut self) -> UiState {
        let bytes = self.path.as_deref().and_then(|path| fs::read(path).ok());
        self.saved = bytes
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .and_then(|file| serde_json::from_value(one_world_list(file)).ok())
            .unwrap_or_default();
        self.saved.clone()
    }

    #[cfg(test)]
    pub(crate) fn saved_width(&self, key: &str) -> Option<f32> {
        self.saved.column_widths.get(key).copied()
    }

    /// False when the write failed: the window tries the latest state again.
    pub fn save(&mut self, state: &UiState) -> bool {
        if &self.saved == state {
            return true;
        }
        let written = self
            .path
            .as_deref()
            .is_none_or(|path| write(path, state).is_ok());
        if written {
            self.saved = state.clone();
        }
        written
    }
}

#[allow(
    clippy::disallowed_methods,
    reason = "the UI state is beside the settings file in the user config folder, outside every campaign"
)]
fn write(path: &Path, state: &UiState) -> std::io::Result<()> {
    let parent = path.parent().ok_or(std::io::ErrorKind::NotFound)?;
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(&serde_json::to_vec_pretty(state)?)?;
    temp.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;

    #[test]
    fn integrity_d24_a_second_instance_lock_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("instance.lock");
        let first = InstanceLock::acquire(&path).unwrap();
        assert!(InstanceLock::acquire(&path).is_err());
        drop(first);
        assert!(InstanceLock::acquire(&path).is_ok());
    }

    #[test]
    fn state_round_trips_and_a_bad_value_costs_only_itself() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("ui-state.json");
        let mut store = Store::at(path.clone());
        assert_eq!(store.load(), UiState::default());
        let (campaign, session, other) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let state = UiState {
            page: Some("Run".into()),
            open_run: Some(OpenRun {
                campaign,
                path: "/tmp/run.json".into(),
                owner: (Uuid::new_v4(), Some(Uuid::new_v4())),
            }),
            column_widths: BTreeMap::from([("navigation".to_owned(), 240.0)]),
            touchpad_speed: crate::touchpad::TouchpadSpeed::Twelve,
            text_size: crate::text_size::TextSize::Largest,
            less_motion: true,
            party_bar: Some(false),
            party_sync_off: [Uuid::new_v4()].into(),
            party_member: BTreeMap::from([(Uuid::new_v4(), "1234".to_owned())]),
            notebooks: [(Uuid::new_v4(), crate::sessions::page::Notebook::with_list())].into(),
            dm_screen: crate::screen::Kept {
                row_height: Some(96),
                shown: [(Uuid::from_u128(7), "notes".to_owned())].into(),
                ..Default::default()
            },
            lookup_recent: {
                use crate::lookup::Kept::{Entry, Event, Session};
                let entry = Entry(session, "NPCs/Rook Ambry.md".to_owned());
                let recent = vec![entry, Session(session), Event("e1".to_owned())];
                [(campaign, recent)].into()
            },
            ended_sessions: [(campaign, Arc::new([session].into()))].into(),
            window: Some(WindowPlace {
                x: 40.0,
                y: 30.0,
                width: 1400.0,
                height: 900.0,
                state: WindowState::FullScreen,
            }),
            ..Default::default()
        };
        fs::create_dir_all(&path).unwrap();
        assert!(!store.save(&state) && !store.save(&state));
        fs::remove_dir(&path).unwrap();
        assert!(store.save(&state), "a failed save is tried again");
        assert_eq!(Store::at(path.clone()).load(), state);

        let read = |change: fn(&mut serde_json::Value)| {
            let mut file = serde_json::to_value(&state).unwrap();
            change(&mut file);
            fs::write(&path, file.to_string()).unwrap();
            Store::at(path.clone()).load()
        };
        let mut expected = state.clone();
        expected.touchpad_speed = crate::touchpad::TouchpadSpeed::Four;
        assert_eq!(read(|file| file["touchpad_speed"] = 4.into()), expected);
        let mut expected = state.clone();
        expected.window.as_mut().unwrap().state = WindowState::Normal;
        let unknown = |file: &mut serde_json::Value| {
            file["window"]["state"] = "fullscreen".into();
        };
        assert_eq!(read(unknown), expected);

        // A choice in a form that Splat does not write now is left out, and the others stay.
        let resume = SessionPlace {
            resume: crate::sessions::page::play::Resume {
                session,
                label: "Ferry".into(),
                section: None,
            },
        };
        let mut file = serde_json::to_value(&state).unwrap();
        file["session_places"] = serde_json::json!({
            campaign.to_string(): {"resume": false},
            other.to_string(): {"resume": {"session": session, "label": "Ferry", "section": null}},
            session.to_string(): {"add_to": session},
        });
        fs::write(&path, file.to_string()).unwrap();
        let places = Store::at(path.clone()).load().session_places;
        assert_eq!(places, BTreeMap::from([(other, resume)]));

        // A file of the time of three lists opens the same notes in the one list.
        use crate::world::page::{Layout, Scope, WorldPage};
        let (place, nested) = (Uuid::from_u128(9), true);
        for (scope, layout) in [
            (Value::Null, Layout::Places),
            (
                serde_json::json!({"place": place, "nested": nested}),
                Layout::Within(Scope { place, nested }),
            ),
        ] {
            file["world_places"] = serde_json::json!({
                campaign.to_string(): {"note": session, "layout": {"Directory": scope}},
            });
            fs::write(&path, file.to_string()).unwrap();
            let mut page = WorldPage::default();
            page.restore(Store::at(path.clone()).load().world_places);
            page.follow_campaign(campaign);
            let shown = (page.selected(), page.at.layout, page.details());
            assert_eq!(shown, (Some(session), layout, true));
        }
        fs::write(&path, "not json").unwrap();
        assert_eq!(Store::at(path).load(), UiState::default());
    }
}
