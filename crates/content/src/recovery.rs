//! Local work in progress. A page claims only the entries it can display.
//! An unopened editor leaves its entries alone, including when another page saves.
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::collections::BTreeMap;
use uuid::Uuid;

// A checkpoint visits each editor once, even when several keys share its restore
// order. Generate the traversal and key constants from the same declaration.
macro_rules! editors {
    ($($editor:ident { $($key:ident = $value:literal),* $(,)? })*) => {
        /// A visitor must handle every editor, even one that has no close row.
        ///
        /// ```
        /// use splat_content::recovery::Editor::*;
        /// for editor in splat_content::recovery::Editor::ALL {
        ///     match editor {
        ///         Campaigns | Recording | Library | Copy | Sessions | Timeline | World | Threads |
        ///         Lookup | SlashNpcs | Packages | RunSettings | Encounters | Run | Party | Screen => (),
        ///         Trackers => (),
        ///     }
        /// }
        /// ```
        ///
        /// ```compile_fail
        /// use splat_content::recovery::Editor::*;
        /// for editor in splat_content::recovery::Editor::ALL {
        ///     match editor {
        ///         Campaigns | Recording | Library | Copy | Sessions | Timeline | World | Threads |
        ///         Lookup | SlashNpcs | Packages | RunSettings | Encounters | Run | Party | Screen => (),
        ///         // Missing Trackers.
        ///     }
        /// }
        /// ```
        #[derive(Clone, Copy)]
        pub enum Editor { $($editor),* }

        impl Editor {
            pub const ALL: &[Self] = &[$(Self::$editor),*];
        }

        /// Shared with the close prompt. A trailing slash starts a family of owners.
        pub mod key {
            $($(pub const $key: &str = $value;)*)*
        }
    };
}

editors! {
    Campaigns {
        CAMPAIGN_ADD = "campaign-add",
        CAMPAIGN_DETAILS = "campaign-details/",
    }
    Recording {
        RECORDING = "recording",
    }
    Library {
        LIBRARY_SOURCE = "library-source/",
    }
    Copy {}
    Sessions {
        SESSION_FOLDER = "session-folder",
        SESSION_FORM = "session-form",
        SESSION_NOTE = "session-note",
        SESSION_SCENES = "session-scenes",
        SESSION_TEMPLATE = "session-template",
        TEMPLATE_BODY = "template-body",
    }
    Timeline {
        TIMELINE_FAILED = "timeline-failed",
    }
    World {
        WORLD_NPC = "world-npc",
        WORLD_READER = "world-reader",
        WORLD_REPAIRS = "world-repairs",
        WORLD_TEXT = "world-text",
    }
    Threads {}
    Lookup {
        LOOKUP_NPC = "lookup-npc",
        LOOKUP_READER = "lookup-reader",
    }
    SlashNpcs {}
    Packages {
        PACKAGE_CHOICES = "package-choices",
        PACKAGE_REPAIRS = "package-repairs",
    }
    RunSettings {
        RUN_SETTINGS = "run-settings",
    }
    Encounters {
        ENCOUNTERS = "encounters",
    }
    Run {}
    Party {
        PARTY_CHARACTER = "party/character",
    }
    Screen {}
    Trackers {}
}

#[derive(Default, Serialize, Deserialize)]
pub struct Drafts {
    campaign: Option<Uuid>,
    entries: BTreeMap<String, Entry>,
    #[serde(skip)]
    changed: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(transparent)]
struct Entry {
    value: Value,
    #[serde(skip)]
    state: State,
}

#[derive(Default, PartialEq)]
enum State {
    #[default]
    Pending,
    Open,
    Seen,
    Invalid,
}

impl Drafts {
    pub fn new(campaign: Option<Uuid>) -> Self {
        Self {
            campaign,
            ..Self::default()
        }
    }

    pub fn campaign(&self) -> Option<Uuid> {
        self.campaign
    }

    pub fn keys(&self, prefix: &str) -> Vec<String> {
        self.entries
            .keys()
            .filter(|s| s.starts_with(prefix))
            .cloned()
            .collect()
    }

    /// Save as a new run moves all its drafts, even a rest awaiting a sheet read.
    pub fn move_prefix(&mut self, from: &str, to: &str) {
        for key in self.keys(from) {
            if let Some(entry) = self.entries.remove(&key) {
                self.entries
                    .insert(format!("{to}{}", &key[from.len()..]), entry);
                self.changed = true;
            }
        }
    }

    pub fn open_keys(&self) -> impl Iterator<Item = &str> {
        self.entries
            .iter()
            .filter(|(_, e)| matches!(e.state, State::Open | State::Seen))
            .map(|(k, _)| k.as_str())
    }

    /// The editor was rebuilt before the next pass could see it close.
    pub fn reopen(&mut self, key: &str) {
        if let Some(entry) = self.entries.get_mut(key)
            && matches!(entry.state, State::Open | State::Seen)
        {
            entry.state = State::Pending;
        }
    }

    /// A draft still waiting for its editor can also block another writer.
    pub fn is_pending(&self, key: &str) -> bool {
        self.entries
            .get(key)
            .is_some_and(|entry| entry.state == State::Pending)
    }

    pub fn is_open(&self, key: &str) -> bool {
        self.entries
            .get(key)
            .is_some_and(|entry| matches!(entry.state, State::Open | State::Seen))
    }

    /// The same editor still holds the value it last passed to `keep`. Avoid serializing
    /// a large unchanged selection. An unopened draft still waits for its editor.
    pub fn unchanged(&mut self, key: &str) {
        if let Some(entry) = self.entries.get_mut(key)
            && entry.state == State::Open
        {
            entry.state = State::Seen;
        }
    }

    /// Leave the entry pending until the caller has a place for it and calls `keep`.
    pub fn restore<T: DeserializeOwned>(&mut self, key: &str) -> Option<T> {
        let entry = self.entries.get_mut(key)?;
        if entry.state != State::Pending {
            return None;
        }
        T::deserialize(&entry.value)
            .map_err(|_| entry.state = State::Invalid)
            .ok()
    }

    /// None means the editor has no work left, including after Save or Discard.
    pub fn keep<T: Serialize>(&mut self, key: &str, work: Option<T>) {
        if self
            .entries
            .get(key)
            .is_some_and(|e| e.state == State::Invalid)
        {
            return;
        }
        let Some(work) = work else {
            self.changed |= self.entries.remove(key).is_some();
            return;
        };
        let Ok(value) = serde_json::to_value(work) else {
            self.entries
                .entry(key.into())
                .or_insert(Entry {
                    value: Value::Null,
                    state: State::Invalid,
                })
                .state = State::Invalid;
            return;
        };
        if let Some(entry) = self.entries.get_mut(key) {
            entry.state = State::Seen;
            if entry.value == value {
                return;
            }
            entry.value = value;
        } else {
            self.entries.insert(
                key.to_owned(),
                Entry {
                    value,
                    state: State::Seen,
                },
            );
        }
        self.changed = true;
    }

    /// If an owner went away (e.g. a closed run), offer its work again on return.
    pub fn finish(&mut self) {
        for entry in self.entries.values_mut() {
            entry.state = match entry.state {
                State::Seen => State::Open,
                State::Invalid => State::Invalid,
                _ => State::Pending,
            };
        }
    }

    pub fn restart(&mut self) {
        for entry in self.entries.values_mut() {
            entry.state = State::Pending;
        }
    }

    pub fn changed(&self) -> bool {
        self.changed
    }

    pub fn retry(&mut self) {
        self.changed = true;
    }

    pub fn saved(&mut self) {
        self.changed = false;
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn invalid(&self) -> bool {
        self.entries.values().any(|e| e.state == State::Invalid)
    }
}
