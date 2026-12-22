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
    str::FromStr,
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
    /// Each window's session choice per campaign.
    #[serde(deserialize_with = "places")]
    pub session_places: Places,
    pub column_widths: BTreeMap<String, f32>,
    #[serde(deserialize_with = "or_default")]
    pub touchpad_speed: crate::touchpad::TouchpadSpeed,
    pub party_bar: Option<bool>,
    /// The campaigns where the DM stopped Combat sync.
    pub party_sync_off: BTreeSet<Uuid>,
    /// The last character opened, per campaign.
    pub party_member: BTreeMap<Uuid, String>,
    #[serde(deserialize_with = "notebooks")]
    pub notebooks: BTreeMap<Uuid, Notebook>,
    pub dm_screen: crate::screen::Kept,
    /// Each window's place, by the window's name (`MAIN_WINDOW` for now).
    pub windows: BTreeMap<String, WindowPlace>,
}

type Places = BTreeMap<String, BTreeMap<Uuid, SessionPlace>>;

/// The name of the app's one window for now, in `UiState::windows`.
pub const MAIN_WINDOW: &str = "main";

/// Where a window was and how large (the size to go back to while it is maximized), in logical
/// pixels.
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

fn or_default<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(
    input: D,
) -> Result<T, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(input)?).unwrap_or_default())
}

/// The entries of a map that this build reads.
fn entries<K: FromStr + Ord, V: DeserializeOwned>(map: Value) -> BTreeMap<K, V> {
    let Value::Object(map) = map else {
        return BTreeMap::new();
    };
    map.into_iter()
        .filter_map(|(key, value)| Some((key.parse().ok()?, serde_json::from_value(value).ok()?)))
        .collect()
}

fn notebooks<'de, D: Deserializer<'de>>(input: D) -> Result<BTreeMap<Uuid, Notebook>, D::Error> {
    Value::deserialize(input).map(entries)
}

fn places<'de, D: Deserializer<'de>>(input: D) -> Result<Places, D::Error> {
    let windows = entries::<String, Value>(Value::deserialize(input)?);
    Ok(windows
        .into_iter()
        .map(|(name, places)| (name, entries(places)))
        .collect())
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
            .unwrap_or_default();
        self.saved.clone()
    }

    pub fn with_places(&self, main: &BTreeMap<Uuid, SessionPlace>) -> Places {
        let mut places = self.saved.session_places.clone();
        places.insert(MAIN_WINDOW.to_owned(), main.clone());
        places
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
    fn state_round_trips_and_a_bad_file_means_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("ui-state.json");
        let mut store = Store::at(path.clone());
        assert_eq!(store.load(), UiState::default());
        let state = UiState {
            session_places: Places::new(),
            page: Some("Run".into()),
            open_run: Some(OpenRun {
                campaign: Uuid::new_v4(),
                path: "/tmp/run.json".into(),
                owner: (Uuid::new_v4(), Some(Uuid::new_v4())),
            }),
            column_widths: BTreeMap::from([("navigation".to_owned(), 240.0)]),
            touchpad_speed: crate::touchpad::TouchpadSpeed::Twelve,
            party_bar: Some(false),
            party_sync_off: [Uuid::new_v4()].into(),
            party_member: BTreeMap::from([(Uuid::new_v4(), "1234".to_owned())]),
            notebooks: [(Uuid::new_v4(), crate::sessions::page::Notebook::with_list())].into(),
            dm_screen: {
                let mut kept = crate::screen::Kept {
                    row_height: Some(96),
                    ..Default::default()
                };
                kept.shown.insert(Uuid::from_u128(7), "notes".to_owned());
                // The tab shown in an entry tile, by its ID.
                kept.tabs = BTreeMap::from([(
                    Uuid::from_u128(7),
                    vec![
                        serde_json::from_value(serde_json::json!({
                            "grid": "notes", "tile": "pins", "tab": "goblin"
                        }))
                        .unwrap(),
                    ],
                )]);
                kept
            },
            windows: BTreeMap::from([(
                MAIN_WINDOW.to_owned(),
                WindowPlace {
                    x: 40.0,
                    y: 30.0,
                    width: 1400.0,
                    height: 900.0,
                    state: WindowState::FullScreen,
                },
            )]),
        };
        fs::create_dir_all(&path).unwrap();
        assert!(!store.save(&state));
        assert!(
            !store.save(&state),
            "a failed save does not advance the baseline"
        );
        fs::remove_dir(&path).unwrap();
        assert!(store.save(&state), "retry the same window state");
        assert_eq!(Store::at(path.clone()).load(), state);
        let campaign = Uuid::new_v4();
        let session = Uuid::new_v4();
        let mut file = serde_json::to_value(&state).unwrap();
        let other = Uuid::new_v4();
        file["session_places"] = serde_json::json!({
            MAIN_WINDOW: {campaign.to_string(): {"resume": false}, other.to_string(): {"add_to": null}},
            "second": {campaign.to_string(): {"add_to": session}}
        });
        fs::write(&path, file.to_string()).unwrap();
        let mut store = Store::at(path.clone());
        let read = store.load();
        assert_eq!(read.open_run, state.open_run);
        assert_eq!(
            read.session_places[MAIN_WINDOW],
            BTreeMap::from([(other, SessionPlace::AddTo(None))])
        );
        assert_eq!(
            store.with_places(&BTreeMap::new())["second"][&campaign],
            SessionPlace::AddTo(Some(session))
        );
        // A speed of the wrong type costs only the speed.
        fs::write(&path, r#"{"page":"Party","touchpad_speed":4}"#).unwrap();
        let read = Store::at(path.clone()).load();
        assert_eq!(read.page.as_deref(), Some("Party"));
        assert!(read.windows.is_empty(), "no place kept: the default size");
        assert_eq!(read.touchpad_speed, crate::touchpad::TouchpadSpeed::Four);
        // A state this build does not know reads as Normal and costs nothing else: the page, the
        // open run, the widths and the window's place stay.
        let mut known = serde_json::to_value(&state).unwrap();
        known["windows"][MAIN_WINDOW]["state"] = "fullscreen".into();
        fs::write(&path, known.to_string()).unwrap();
        let read = Store::at(path.clone()).load();
        assert_eq!(
            read,
            UiState {
                windows: BTreeMap::from([(
                    MAIN_WINDOW.to_owned(),
                    WindowPlace {
                        state: WindowState::Normal,
                        ..state.windows[MAIN_WINDOW]
                    },
                )]),
                ..state.clone()
            },
            "an unknown window state costs only itself"
        );
        fs::write(&path, "not json").unwrap();
        assert_eq!(Store::at(path).load(), UiState::default());
    }
}
