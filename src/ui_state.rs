//! Where the app was when it closed: the page, the open run, and the participants
//! with sync on. This is convenience state, so a bad file is ignored, never fatal.
//! It lives beside the settings file. Test builds name a temporary file or none.
use crate::sessions::page::play::{Resume, SessionPlace};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use uuid::Uuid;

/// Held for the whole app lifetime. The OS releases it after a crash too.
pub struct InstanceLock(std::fs::File);

impl InstanceLock {
    #[allow(
        clippy::disallowed_methods,
        reason = "the instance lock is in the user config folder, outside every campaign; it holds no bytes"
    )]
    pub fn acquire(path: &Path) -> Result<Self, String> {
        let parent = path.parent().ok_or("Invalid lock location.")?;
        fs::create_dir_all(parent).map_err(splat_content::file_fault::on_make_folder(parent))?;
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .map_err(splat_content::file_fault::on_write(path))?;
        file.try_lock().map_err(|_| {
            "Splat is already open. Use the open window before starting another.".to_owned()
        })?;
        Ok(Self(file))
    }
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OpenRun {
    pub campaign: Uuid,
    pub path: PathBuf,
    /// The open run's ID and its destination (including an explicit No session).
    #[serde(default, deserialize_with = "or_none")]
    pub owner: Option<(Uuid, Option<Uuid>)>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UiState {
    #[serde(default)]
    pub page: Option<String>,
    #[serde(default)]
    pub open_run: Option<OpenRun>,
    /// A window has one session choice per campaign.
    #[serde(default, deserialize_with = "session_places")]
    pub session_places: Places,
    /// Older builds used one field for both Play and Add to.
    #[serde(
        default,
        skip_serializing,
        rename = "playing",
        deserialize_with = "or_none"
    )]
    pub old_playing: Option<(Uuid, Option<Uuid>)>,
    /// The widths the DM dragged columns to, by column.
    #[serde(default)]
    pub column_widths: BTreeMap<String, f32>,
    /// How far a touchpad scroll moves content on this computer.
    #[serde(default)]
    pub touchpad_speed: crate::touchpad::TouchpadSpeed,
    /// The DM showed or hid the party bar on the Session page.
    #[serde(default)]
    pub party_bar: Option<bool>,
    /// The local campaigns where the DM stopped Combat sync on the Party page.
    #[serde(default)]
    pub party_sync_off: std::collections::BTreeSet<Uuid>,
    /// Last character opened from the roster, Session bar or DM screen, per campaign.
    #[serde(default)]
    pub party_member: BTreeMap<Uuid, String>,
    /// A single list preference used to apply to every campaign.
    #[serde(default, skip_serializing, rename = "session_list_open")]
    pub old_session_list_open: bool,
    #[serde(default, deserialize_with = "notebooks")]
    pub notebooks: BTreeMap<Uuid, crate::sessions::page::Notebook>,
    /// The DM screen's row height on this computer and the grid shown in each campaign.
    #[serde(default)]
    pub dm_screen: crate::screen::Kept,
    /// Each window's size and place, by the window's name (`MAIN_WINDOW` for now). A file
    /// without it opens the window at its default size, centred.
    #[serde(default)]
    pub windows: BTreeMap<String, WindowPlace>,
}

impl UiState {
    /// The old list switch had no campaign ID. Assign it once to the campaign
    /// that opens on upgrade, leaving every other campaign on its own defaults.
    pub fn restore_notebooks(&mut self, active: Option<Uuid>) {
        if std::mem::take(&mut self.old_session_list_open)
            && let Some(id) = active
        {
            self.notebooks
                .entry(id)
                .or_insert_with(crate::sessions::page::Notebook::with_list);
        }
    }
}

fn notebooks<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> Result<BTreeMap<Uuid, crate::sessions::page::Notebook>, D::Error> {
    let mut saved = BTreeMap::new();
    if let serde_json::Value::Object(campaigns) = serde_json::Value::deserialize(input)? {
        for (id, book) in campaigns {
            if let (Ok(id), Ok(book)) = (id.parse(), serde_json::from_value(book)) {
                saved.insert(id, book);
            }
        }
    }
    Ok(saved)
}

type Places = BTreeMap<String, BTreeMap<Uuid, SessionPlace>>;

/// A malformed choice costs only that campaign its place.
fn session_places<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Places, D::Error> {
    let mut places = Places::new();
    if let serde_json::Value::Object(windows) = serde_json::Value::deserialize(input)? {
        for (name, campaigns) in windows {
            if let serde_json::Value::Object(campaigns) = campaigns {
                places.insert(
                    name,
                    campaigns
                        .into_iter()
                        .filter_map(|(id, place)| {
                            Some((id.parse().ok()?, serde_json::from_value(place).ok()?))
                        })
                        .collect(),
                );
            }
        }
    }
    Ok(places)
}

/// The name of the app's one window for now, in `UiState::windows`.
pub const MAIN_WINDOW: &str = "main";

/// Where a window was and how large, in the screen's logical pixels: its size as a window (its
/// size to go back to while maximized or full screen), and how it was shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "SavedPlace")]
pub struct WindowPlace {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub state: WindowState,
}

/// How a window is shown: one of the three, never two at once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowState {
    #[default]
    Normal,
    Maximized,
    FullScreen,
}

/// A window's place as a file holds it. A file saved before `state` holds `maximized` in its
/// place: read once into `state` (true is `Maximized`), and the next save writes `state` only.
#[derive(Deserialize)]
struct SavedPlace {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    #[serde(default, deserialize_with = "or_none")]
    state: Option<WindowState>,
    #[serde(default, deserialize_with = "or_none")]
    maximized: Option<bool>,
}

/// A field whose value is not one this build reads (a state from another build, a wrong type)
/// reads as absent: it costs only itself, never the rest of the file.
fn or_none<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).ok())
}

impl From<SavedPlace> for WindowPlace {
    fn from(saved: SavedPlace) -> Self {
        let state = saved.state.unwrap_or(if saved.maximized == Some(true) {
            WindowState::Maximized
        } else {
            WindowState::Normal
        });
        Self {
            x: saved.x,
            y: saved.y,
            width: saved.width,
            height: saved.height,
            state,
        }
    }
}

#[derive(Default)]
pub struct Store {
    path: Option<PathBuf>,
    saved: UiState,
}

impl Store {
    #[cfg(not(test))]
    pub fn user() -> Self {
        let path = directories::ProjectDirs::from("", "", "splat")
            .map(|dirs| dirs.config_dir().join("ui-state.json"));
        Self {
            path,
            saved: UiState::default(),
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
            saved: UiState::default(),
        }
    }

    /// Recovery lives on this computer, outside the campaign and its sync folder.
    pub fn draft_path(&self, campaign: Option<Uuid>) -> Option<PathBuf> {
        Some(self.path.as_ref()?.with_file_name(match campaign {
            Some(id) => format!("drafts-{id}.json"),
            None => "drafts.json".into(),
        }))
    }

    pub fn load(&mut self) -> UiState {
        self.saved = self
            .path
            .as_deref()
            .and_then(|path| fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let mut state = self.saved.clone();
        // The old ID could mean Play. Offer it without taking over new events.
        // Keep the unconverted value in self.saved so the first save always converts it.
        if let Some((campaign, session)) = state.old_playing.take() {
            state
                .session_places
                .entry(MAIN_WINDOW.to_owned())
                .or_default()
                .entry(campaign)
                .or_insert_with(|| match session {
                    None => SessionPlace::AddTo(None),
                    Some(session) => SessionPlace::Resume(Resume {
                        session,
                        label: format!("Session {session}"),
                        section: None,
                    }),
                });
        }
        state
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

    /// Only a successful write advances the baseline. The window retries the latest state.
    pub fn save(&mut self, state: &UiState) -> bool {
        if &self.saved == state {
            return true;
        }
        if let Some(path) = &self.path
            && write(path, state).is_err()
        {
            return false;
        }
        self.saved = state.clone();
        true
    }
}

#[allow(
    clippy::disallowed_methods,
    reason = "the UI state is beside the settings file in the user config folder, outside every campaign"
)]
fn write(path: &Path, state: &UiState) -> Result<(), String> {
    let parent = path.parent().ok_or("No parent folder")?;
    fs::create_dir_all(parent).map_err(splat_content::file_fault::on_make_folder(parent))?;
    let bytes = serde_json::to_vec_pretty(state).map_err(|e| e.to_string())?;
    let saving = splat_content::file_fault::on_write(path);
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(&saving)?;
    temp.write_all(&bytes).map_err(&saving)?;
    temp.persist(path).map_err(|e| saving(e.error))?;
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
            old_playing: None,
            session_places: Places::new(),
            page: Some("Run".into()),
            open_run: Some(OpenRun {
                campaign: Uuid::new_v4(),
                path: "/tmp/run.json".into(),
                owner: Some((Uuid::new_v4(), Some(Uuid::new_v4()))),
            }),
            column_widths: BTreeMap::from([("navigation".to_owned(), 240.0)]),
            touchpad_speed: crate::touchpad::TouchpadSpeed::Twelve,
            party_bar: Some(false),
            party_sync_off: [Uuid::new_v4()].into(),
            party_member: BTreeMap::from([(Uuid::new_v4(), "1234".to_owned())]),
            old_session_list_open: false,
            notebooks: [(Uuid::new_v4(), crate::sessions::page::Notebook::with_list())].into(),
            dm_screen: {
                let mut kept = crate::screen::Kept::showing(
                    Uuid::from_u128(7),
                    &crate::screen::GridId("notes".to_owned()),
                );
                kept.keep_row_height(crate::screen::RowHeight::new(96));
                // The tab shown in an entry tile, by its pin's reference.
                kept.tabs = BTreeMap::from([(
                    Uuid::from_u128(7),
                    vec![
                        serde_json::from_value(serde_json::json!({
                            "grid": "notes", "tile": "pins", "pin": "srd:creature/goblin"
                        }))
                        .unwrap(),
                    ],
                )]);
                kept
            },
            windows: BTreeMap::new(),
        };
        let state = UiState {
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
            ..state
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
        // An old Add to and an old explicit Play looked alike. Keep the rest of the
        // file, preserve No session and never silently resume an ID.
        let campaign = Uuid::new_v4();
        let session = Uuid::new_v4();
        for old in [Some(session), None] {
            let mut file = serde_json::to_value(&state).unwrap();
            file.as_object_mut().unwrap().remove("session_places");
            file["playing"] = serde_json::json!([campaign, old]);
            fs::write(&path, file.to_string()).unwrap();
            let mut store = Store::at(path.clone());
            let read = store.load();
            match (&read.session_places[MAIN_WINDOW][&campaign], old) {
                (SessionPlace::Resume(offer), Some(id)) => assert_eq!(offer.session, id),
                (SessionPlace::AddTo(None), None) => {}
                _ => panic!("an old choice could start play without a decision"),
            }
            assert_eq!(
                UiState {
                    session_places: Places::new(),
                    ..read.clone()
                },
                state
            );
            store.save(&read);
            let saved: serde_json::Value =
                serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            assert!(saved.get("playing").is_none(), "convert on the first save");
            assert_eq!(Store::at(path.clone()).load(), read);
        }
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
        fs::write(&path, r#"{"session_list_open":true}"#).unwrap();
        let mut store = Store::at(path.clone());
        let mut read = store.load();
        read.restore_notebooks(Some(campaign));
        assert_eq!(
            read.notebooks,
            BTreeMap::from([(campaign, crate::sessions::page::Notebook::with_list())])
        );
        assert!(store.save(&read));
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert!(
            saved.get("session_list_open").is_none(),
            "save the campaign preference once"
        );
        let mut next = store.load();
        next.restore_notebooks(Some(other));
        assert_eq!(next, read, "the other campaign keeps its own panel");
        // A file from before columns could be dragged still opens.
        fs::write(&path, r#"{"page":"Party"}"#).unwrap();
        assert_eq!(
            Store::at(path.clone()).load().page.as_deref(),
            Some("Party")
        );
        // A speed of the wrong type costs only the speed.
        fs::write(&path, r#"{"page":"Party","touchpad_speed":4}"#).unwrap();
        let read = Store::at(path.clone()).load();
        assert_eq!(read.page.as_deref(), Some("Party"));
        assert!(read.windows.is_empty(), "no place kept: the default size");
        assert_eq!(read.touchpad_speed, crate::touchpad::TouchpadSpeed::Four);
        // A place saved with `maximized` (before `state`) reads as Maximized, once: the next save
        // writes `state`.
        fs::write(
            &path,
            r#"{"windows":{"main":{"x":1,"y":2,"width":1000,"height":800,"maximized":true}}}"#,
        )
        .unwrap();
        let read = Store::at(path.clone()).load();
        assert_eq!(read.windows[MAIN_WINDOW].state, WindowState::Maximized);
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
        fs::write(
            &path,
            r#"{"windows":{"main":{"x":1,"y":2,"width":1000,"height":800,"maximized":true}}}"#,
        )
        .unwrap();
        let read = Store::at(path.clone()).load();
        Store::at(path.clone()).save(&read);
        let text = fs::read_to_string(&path).unwrap();
        let saved: serde_json::Value = serde_json::from_str(&text).unwrap();
        let place = &saved["windows"][MAIN_WINDOW];
        assert!(
            place["state"] == "maximized" && place.get("maximized").is_none(),
            "the place is saved in its new form: {text}"
        );
        fs::write(&path, "not json").unwrap();
        assert_eq!(Store::at(path).load(), UiState::default());
    }

    #[test]
    fn test_builds_have_no_user_state_file() {
        assert!(Store::user().path.is_none());
    }
}
