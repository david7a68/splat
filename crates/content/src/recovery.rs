//! Unsaved work in progress: a map from a key to a JSON value. An editor claims the entries it can
//! show. An entry with no open editor waits, and no other save touches it.
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::DeserializeOwned};
use serde_json::Value;
use std::{
    borrow::Cow,
    collections::BTreeMap,
    sync::{
        Arc, LazyLock, Weak,
        atomic::{AtomicU64, Ordering},
    },
};
use uuid::Uuid;

/// The names of the entries in a saved draft file.
pub mod key {
    pub const CANVAS: &str = "canvas";
    pub const ENCOUNTERS: &str = "encounters";
    pub const ENCOUNTER_CHOICES: &str = "encounter-choices";
    pub const ENCOUNTER_LOOT_ROLLS: &str = "encounter-loot-rolls";
    pub const ENTRY_NAMES: &str = "entry-names";
    pub const LIBRARY_COPY: &str = "library-copy";
    pub const LIBRARY_FORMS: &str = "library-forms";
    /// The start of each Library source's key.
    pub const LIBRARY_SOURCE: &str = "library-source/";
    pub const LOOKUP_NPC: &str = "lookup-npc";
    pub const LOOKUP_READER: &str = "lookup-reader";
    pub const LOOT: &str = "loot";
    pub const PACKAGE_CHOICES: &str = "package-choices";
    pub const PACKAGE_REPAIRS: &str = "package-repairs";
    pub const PACKAGE_REVIEW: &str = "package-review";
    pub const PARTY_CHARACTER: &str = "party/character";
    pub const PARTY_SHEET_EDITS: &str = "party/sheet-edits";
    pub const RECORDING: &str = "recording";
    pub const RUN_SETTINGS: &str = "run-settings";
    pub const SCREEN_SETTINGS: &str = "screen-settings";
    pub const SESSION_FORM: &str = "session-form";
    pub const SESSION_NOTE: &str = "session-note";
    pub const SESSION_SCENES: &str = "session-scenes";
    pub const SLASH_NPCS: &str = "slash-npcs";
    pub const TEMPLATE_BODY: &str = "template-body";
    pub const TIMELINE_FAILED: &str = "timeline-failed";
    pub const TRACKER_CHOICES: &str = "tracker-choices";
    pub const WORLD_ANSWER: &str = "world-answer";
    pub const WORLD_ANSWERS_KEPT: &str = "world-answers-kept";
    pub const WORLD_NPC: &str = "world-npc";
    pub const WORLD_READER: &str = "world-reader";
    pub const WORLD_REPAIRS: &str = "world-repairs";
    pub const WORLD_TEXT: &str = "world-text";
    pub const WORLD_THREADS: &str = "world-threads";

    pub fn source(slot: usize) -> String {
        format!("{LIBRARY_SOURCE}{slot}")
    }

    /// `field`: `note`, `effect`, `arrival` or `outcome`.
    pub fn run(owner: &str, field: &str) -> String {
        format!("{owner}/{field}")
    }

    pub fn rest(owner: &str, character: u64) -> String {
        format!("{owner}/rest/{character}")
    }
}

/// The pages' name for `key`.
pub use key as Kind;

type Key = Cow<'static, str>;

/// Lives with an editor. When it drops, its entries wait for the next editor.
#[derive(Default)]
pub struct Editor(Arc<()>);

/// Every draft of one campaign, or of the app.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Drafts {
    campaign: Option<Uuid>,
    entries: BTreeMap<String, Entry>,
    #[serde(skip)]
    changed: bool,
}

type Words = LazyLock<Value, Box<dyn FnOnce() -> Value + Send>>;

#[derive(Clone)]
struct Entry {
    /// Made when it is first read: a large draft is encoded on the writer's thread.
    value: Arc<Words>,
    /// The editor that shows this work. A dead one leaves it waiting.
    owner: Weak<()>,
    /// The editor claimed it since the last `finish`.
    seen: bool,
    /// No editor could read it. It stays in the file as it is.
    invalid: bool,
    /// Another write or another editor gives a new number.
    revision: u64,
}

impl Entry {
    fn new(value: impl FnOnce() -> Value + Send + 'static, owner: Weak<()>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            value: Arc::new(LazyLock::new(Box::new(value))),
            owner,
            seen: true,
            invalid: false,
            revision: NEXT.fetch_add(1, Ordering::Relaxed),
        }
    }

    fn open(&self) -> bool {
        self.owner.strong_count() > 0
    }
}

impl Serialize for Entry {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.value.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Entry {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Ok(Self::new(move || value, Weak::new()))
    }
}

fn encode(work: impl Serialize) -> Value {
    serde_json::to_value(work).unwrap_or_default()
}

/// The right to write one version of one entry.
pub struct Claim {
    key: Key,
    editor: Weak<()>,
    /// The entry's revision, 0 when there is no entry. `None`: another editor has it, or no
    /// editor can read it.
    revision: Option<u64>,
}

impl Claim {
    pub fn can_write(&self, drafts: &Drafts) -> bool {
        self.editor.strong_count() > 0 && self.revision == Some(drafts.revision(&self.key))
    }

    pub fn is_open(&self, drafts: &Drafts) -> bool {
        drafts.is_open(&self.key)
    }

    pub fn unchanged(self, drafts: &mut Drafts) {
        if self.can_write(drafts)
            && let Some(entry) = drafts.entries.get_mut(self.key.as_ref())
        {
            entry.owner = self.editor;
            entry.seen = true;
        }
    }

    pub fn update(self, drafts: &mut Drafts, work: impl Serialize) {
        if !self.can_write(drafts) {
            return;
        }
        let value = encode(work);
        let old = drafts.entries.get(self.key.as_ref());
        if old.is_some_and(|old| **old.value == value) {
            self.unchanged(drafts);
        } else {
            drafts.insert(self.key, Entry::new(move || value, self.editor));
        }
    }

    /// `update` for a large draft: the writer encodes it.
    pub fn defer<T: Serialize>(
        self,
        drafts: &mut Drafts,
        work: impl FnOnce() -> T + Send + 'static,
    ) {
        if self.can_write(drafts) {
            drafts.insert(self.key, Entry::new(|| encode(work()), self.editor));
        }
    }

    pub fn changes<T: Serialize>(self, drafts: &mut Drafts, dirty: bool, work: impl FnOnce() -> T) {
        if dirty {
            self.update(drafts, work());
        } else {
            self.resolved(drafts);
        }
    }

    /// The work is saved, or the DM discarded it.
    pub fn resolved(self, drafts: &mut Drafts) {
        if self.can_write(drafts) {
            drafts.changed |= drafts.entries.remove(self.key.as_ref()).is_some();
        }
    }
}

/// What one editor last wrote, so that an idle frame encodes nothing.
pub struct Checkpoint<K>(Option<(K, u64)>);

impl<K> Default for Checkpoint<K> {
    fn default() -> Self {
        Self(None)
    }
}

impl<K: PartialEq> Checkpoint<K> {
    /// `inputs`: what `work` is made from. `None`: there is no work to keep.
    pub fn capture<T: Serialize>(
        &mut self,
        claim: Claim,
        drafts: &mut Drafts,
        inputs: Option<K>,
        work: impl FnOnce() -> T,
    ) {
        let Some(inputs) = inputs else {
            self.0 = None;
            return claim.resolved(drafts);
        };
        let now = (inputs, drafts.revision(&claim.key));
        if self.0.as_ref() == Some(&now) {
            claim.unchanged(drafts);
        } else if claim.can_write(drafts) {
            let key = claim.key.clone();
            claim.update(drafts, work());
            self.0 = Some((now.0, drafts.revision(&key)));
        }
    }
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

    fn revision(&self, key: &str) -> u64 {
        self.entries.get(key).map_or(0, |entry| entry.revision)
    }

    fn insert(&mut self, key: Key, entry: Entry) {
        self.entries.insert(key.into_owned(), entry);
        self.changed = true;
    }

    /// Whether the entry's list or map has more than one row.
    pub fn multiple_owners(&self, key: &str) -> bool {
        let rows = |entry: &Entry| match &**entry.value {
            Value::Array(rows) => rows.len(),
            Value::Object(rows) => rows.len(),
            _ => 0,
        };
        self.entries.get(key).map_or(0, rows) > 1
    }

    pub fn keys(&self, prefix: &str) -> Vec<String> {
        let keys = self.entries.keys().filter(|key| key.starts_with(prefix));
        keys.cloned().collect()
    }

    /// A run saved as a new run takes its drafts with it.
    pub fn move_run(&mut self, previous: Uuid, next: Uuid) {
        let from = format!("run/{previous}/");
        for key in self.keys(&from) {
            if let Some(entry) = self.entries.remove(&key) {
                self.insert(format!("run/{next}/{}", &key[from.len()..]).into(), entry);
            }
        }
    }

    pub fn open_keys(&self) -> impl Iterator<Item = &str> {
        let open = self.entries.iter().filter(|(_, entry)| entry.open());
        open.map(|(key, _)| key.as_str())
    }

    /// The entry waits for an editor.
    pub fn is_pending(&self, key: &str) -> bool {
        let waits = |entry: &Entry| !entry.open() && !entry.invalid;
        self.entries.get(key).is_some_and(waits)
    }

    pub fn is_open(&self, key: &str) -> bool {
        self.entries.get(key).is_some_and(Entry::open)
    }

    pub fn sources(&self) -> Vec<usize> {
        let slot = |key: &String| key.strip_prefix(key::LIBRARY_SOURCE)?.parse().ok();
        self.entries.keys().filter_map(slot).collect()
    }

    /// Read a waiting Library source without a claim.
    pub fn pending_source<'a, T: Deserialize<'a>>(&'a self, slot: usize) -> Option<T> {
        let key = key::source(slot);
        let entry = self.entries.get(&key).filter(|_| self.is_pending(&key))?;
        T::deserialize(&**entry.value).ok()
    }

    /// Undo of a discard: the source waits again, in a free slot.
    pub fn restore_source(&mut self, source: impl Serialize) {
        let (slot, value) = (self.free_source(), encode(source));
        self.insert(
            key::source(slot).into(),
            Entry::new(move || value, Weak::new()),
        );
    }

    pub fn free_source(&self) -> usize {
        let taken = |slot: &usize| self.entries.contains_key(&key::source(*slot));
        (0..).find(|slot| !taken(slot)).unwrap()
    }

    /// The claim of an entry that `editor` has open.
    pub fn open(&self, editor: &Editor, key: impl Into<Key>) -> Option<Claim> {
        let (key, editor) = (key.into(), Arc::downgrade(&editor.0));
        let entry = self.entries.get(key.as_ref())?;
        (entry.open() && entry.owner.ptr_eq(&editor)).then(|| Claim {
            revision: Some(entry.revision),
            key,
            editor,
        })
    }

    /// Claim an entry, with its work when it waits. The work stays waiting until the editor
    /// writes with the claim.
    pub fn claim<T: DeserializeOwned>(
        &mut self,
        editor: &Editor,
        key: impl Into<Key>,
    ) -> (Claim, Option<T>) {
        let (key, editor) = (key.into(), Arc::downgrade(&editor.0));
        let mut work = None;
        let revision = match self.entries.get_mut(key.as_ref()) {
            None => Some(0),
            Some(entry) if entry.invalid => None,
            Some(entry) if entry.open() => entry.owner.ptr_eq(&editor).then_some(entry.revision),
            Some(entry) => {
                work = T::deserialize(&**entry.value).ok();
                entry.invalid = work.is_none();
                work.is_some().then_some(entry.revision)
            }
        };
        let claim = Claim {
            key,
            editor,
            revision,
        };
        (claim, work)
    }

    /// The end of one round of claims. An entry its editor did not claim waits again.
    pub fn finish(&mut self) {
        for entry in self.entries.values_mut() {
            if !std::mem::take(&mut entry.seen) {
                entry.owner = Weak::new();
            }
        }
    }

    pub fn restart(&mut self) {
        for entry in self.entries.values_mut() {
            (entry.owner, entry.invalid) = (Weak::new(), false);
        }
    }

    /// Encode the file as it is now, on any thread.
    pub fn writer(&self) -> impl FnOnce() -> serde_json::Result<Vec<u8>> + Send + use<> {
        let file = self.clone();
        move || serde_json::to_vec(&file)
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
        self.entries.values().any(|entry| entry.invalid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_editor_writes_an_entry_and_parked_work_comes_back() {
        let mut drafts = Drafts::default();
        let (editor, other) = (Editor::default(), Editor::default());
        let note = |drafts: &mut Drafts, editor: &Editor| drafts.claim::<String>(editor, "note");
        let saved = |drafts: &Drafts| {
            let file: Value = serde_json::from_slice(&drafts.writer()().unwrap()).unwrap();
            file["entries"]["note"].clone()
        };
        note(&mut drafts, &editor).0.update(&mut drafts, "before");
        let first = note(&mut drafts, &editor).0;
        note(&mut drafts, &editor).0.update(&mut drafts, "edited");
        first.resolved(&mut drafts);
        assert_eq!(saved(&drafts), "edited", "a late save of older words");
        note(&mut drafts, &other).0.update(&mut drafts, "another");
        assert_eq!(saved(&drafts), "edited", "another editor");

        drafts.finish();
        drafts.finish();
        let (claim, words) = note(&mut drafts, &other);
        assert_eq!(words.as_deref(), Some("edited"), "the parked work");
        claim.unchanged(&mut drafts);
        let (stale, again) = note(&mut drafts, &other);
        assert_eq!(again, None, "offered once");
        drop(other);
        stale.update(&mut drafts, "after the editor closed");
        let (claim, words) = drafts.claim::<u64>(&editor, "note");
        assert!(words.is_none() && drafts.invalid());
        claim.resolved(&mut drafts);
        assert_eq!(saved(&drafts), "edited", "unreadable work stays");

        drafts.restart();
        note(&mut drafts, &editor).0.resolved(&mut drafts);
        let mut cache = Checkpoint::default();
        let mut capture = |drafts: &mut Drafts| {
            let claim = note(drafts, &editor).0;
            cache.capture(claim, drafts, Some(1), || "same words");
        };
        capture(&mut drafts);
        drafts.restart();
        note(&mut drafts, &Editor::default())
            .0
            .update(&mut drafts, "other words");
        capture(&mut drafts);
        assert_eq!(saved(&drafts), "same words", "another editor wrote it");
    }
}
