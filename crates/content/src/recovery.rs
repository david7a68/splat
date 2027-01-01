//! Unsaved work in progress: a map from a key to a JSON value. An editor claims the entries it can
//! show. An entry with no open editor waits, and no other save touches it.
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::DeserializeOwned};
use serde_json::Value;
use std::{
    borrow::Cow,
    collections::BTreeMap,
    sync::{
        Arc, Weak,
        atomic::{AtomicU64, Ordering},
    },
};
use uuid::Uuid;

pub mod key {
    macro_rules! keys {
        ($($name:ident = $key:literal;)*) => {
            $(pub const $name: &str = $key;)*
            const ALL: &[&str] = &[$($key),*];
        };
    }

    keys! {
        ENCOUNTERS = "encounters";
        ENCOUNTER_ROLLS = "encounter-rolls";
        ENTRY_NAMES = "entry-names";
        LIBRARY_COPY = "library-copy";
        LIBRARY_FORMS = "library-forms";
        LIBRARY_SOURCE = "library-source/";
        LOOKUP_NPC = "lookup-npc";
        LOOKUP_READER = "lookup-reader";
        PACKAGE_REVIEW = "package-review";
        PARTY_CHARACTER = "party/character";
        PARTY_HELD = "party/held";
        PARTY_SHEET_EDITS = "party/sheet-edits";
        RECORDING = "recording";
        RUN_SETTINGS = "run-settings";
        SCREEN_SETTINGS = "screen-settings";
        SESSION_FORM = "session-form";
        SESSION_NOTE = "session-note";
        SESSION_SCENES = "session-scenes";
        SLASH_NPCS = "slash-npcs";
        TEMPLATE_BODY = "template-body";
        TIMELINE_FAILED = "timeline-failed";
        TRACKER_CHOICES = "tracker-choices";
        TRACKER_FORMS = "tracker-forms";
        CANVAS_TEXT = "canvas-text";
        WORLD_ANSWER = "world-answer";
        WORLD_FORM = "world-form";
        WORLD_NPC = "world-npc";
        WORLD_READER = "world-reader";
        WORLD_REPAIRS = "world-repairs";
        WORLD_TEXT = "world-text";
        WORLD_THREADS = "world-threads";
    }

    /// A form of this version asks for `key`. Another key is from another version of Splat.
    pub(super) fn known(key: &str) -> bool {
        let mut parts = key.rsplit('/');
        let (last, group) = (parts.next().unwrap_or_default(), parts.next());
        let field = matches!(last, "amount" | "note" | "effect" | "arrival" | "outcome");
        let slot = last.parse::<u64>().is_ok();
        ALL.contains(&key)
            || field && key.starts_with("run/")
            || slot && (group == Some("rest") || key.starts_with(LIBRARY_SOURCE))
    }

    /// The name of the form, for the DM.
    pub fn words(key: &str) -> String {
        let named = |part: &&str| {
            part.parse::<u64>().is_err()
                && super::Uuid::try_parse(part.trim_end_matches('+')).is_err()
        };
        let form: Vec<_> = key.split('/').filter(named).collect();
        form.join(" ").replace('-', " ").replace("npc", "NPC")
    }

    pub fn source(slot: usize) -> String {
        format!("{LIBRARY_SOURCE}{slot}")
    }

    pub fn run(owner: &str, field: &str) -> String {
        let key = format!("{owner}/{field}");
        debug_assert!(known(&key), "{key}");
        key
    }

    pub fn rest(owner: &str, character: u64) -> String {
        format!("{owner}/rest/{character}")
    }
}

pub use key as Kind;

type Key = Cow<'static, str>;

/// Lives with an editor. When it drops, its entries wait for the next editor.
#[derive(Default)]
pub struct Editor(Arc<()>);

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Drafts {
    campaign: Option<Uuid>,
    entries: BTreeMap<String, Entry>,
    /// Work that its editor could not read. It stays in the file for the DM.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    unread: BTreeMap<String, Value>,
    /// The forms whose work this session put in `unread`.
    #[serde(skip)]
    unread_forms: Vec<String>,
    #[serde(skip)]
    changed: bool,
}

/// The work, or the last copy of it that could be encoded, with the fault of the newer one.
type Encoded = (Option<Value>, Option<String>);

#[derive(Clone)]
struct Entry {
    value: Arc<Encoded>,
    /// The editor that shows this work. A dead one leaves it waiting.
    owner: Weak<()>,
    seen: bool,
    revision: u64,
}

impl Entry {
    fn new(value: Encoded, owner: Weak<()>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            value: Arc::new(value),
            owner,
            seen: true,
            revision: NEXT.fetch_add(1, Ordering::Relaxed),
        }
    }

    fn value(&self) -> Option<&Value> {
        self.value.0.as_ref()
    }

    fn open(&self) -> bool {
        self.owner.strong_count() > 0
    }
}

impl Serialize for Entry {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.value().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Entry {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Ok(Self::new((Some(value), None), Weak::new()))
    }
}

pub struct Claim {
    key: Key,
    editor: Weak<()>,
    /// The entry's revision, 0 when there is no entry. `None`: another editor has it.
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
        let value = serde_json::to_value(work);
        let old = drafts.entries.get(self.key.as_ref());
        if old.is_some_and(|old| old.value.1.is_none() && old.value() == value.as_ref().ok()) {
            self.unchanged(drafts);
        } else {
            drafts.write(self.key, value, self.editor);
        }
    }

    pub fn changes<T: Serialize>(self, drafts: &mut Drafts, dirty: bool, work: impl FnOnce() -> T) {
        if dirty {
            self.update(drafts, work());
        } else {
            self.resolved(drafts);
        }
    }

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

    fn write(&mut self, key: Key, work: serde_json::Result<Value>, owner: Weak<()>) {
        let words = match work {
            Ok(value) => (Some(value), None),
            Err(error) => {
                let last = self.entries.get(key.as_ref()).and_then(Entry::value);
                (last.cloned(), Some(error.to_string()))
            }
        };
        self.insert(key, Entry::new(words, owner));
    }

    pub fn keys(&self, prefix: &str) -> Vec<String> {
        let keys = self.entries.keys().filter(|key| key.starts_with(prefix));
        keys.cloned().collect()
    }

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

    pub fn is_pending(&self, key: &str) -> bool {
        self.entries.get(key).is_some_and(|entry| !entry.open())
    }

    pub fn is_open(&self, key: &str) -> bool {
        self.entries.get(key).is_some_and(Entry::open)
    }

    pub fn sources(&self) -> Vec<usize> {
        let slot = |key: &String| key.strip_prefix(key::LIBRARY_SOURCE)?.parse().ok();
        self.entries.keys().filter_map(slot).collect()
    }

    pub fn pending_source<'a, T: Deserialize<'a>>(&'a self, slot: usize) -> Option<T> {
        let key = key::source(slot);
        self.pending(&key)
    }

    /// Read a waiting draft without taking it away from its editor.
    pub fn pending<'a, T: Deserialize<'a>>(&'a self, key: &str) -> Option<T> {
        let entry = self.entries.get(key).filter(|entry| !entry.open())?;
        T::deserialize(entry.value()?).ok()
    }

    pub fn restore_source(&mut self, source: impl Serialize) {
        let (key, value) = (
            key::source(self.free_source()),
            serde_json::to_value(source),
        );
        self.write(key.into(), value, Weak::new());
    }

    pub fn free_source(&self) -> usize {
        let taken = |slot: &usize| self.entries.contains_key(&key::source(*slot));
        (0..).find(|slot| !taken(slot)).unwrap()
    }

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
        let revision = match self.entries.get(key.as_ref()) {
            None => Some(0),
            Some(entry) if entry.open() => entry.owner.ptr_eq(&editor).then_some(entry.revision),
            Some(entry) => {
                let revision = entry.revision;
                let value = entry.value().cloned();
                work = value.as_ref().and_then(|value| T::deserialize(value).ok());
                match value.filter(|_| work.is_none()) {
                    Some(value) => {
                        self.set_aside(&key, value);
                        Some(0)
                    }
                    None => Some(revision),
                }
            }
        };
        let claim = Claim {
            key,
            editor,
            revision,
        };
        (claim, work)
    }

    /// Keep the work that no form of this version can show, and name it to the DM.
    pub fn set_aside_unknown(&mut self) {
        for key in self.keys("").iter().filter(|key| !key::known(key)) {
            match self.entries[key].value().cloned() {
                Some(value) => self.set_aside(key, value),
                None => drop(self.entries.remove(key)),
            }
        }
    }

    fn set_aside(&mut self, key: &str, value: Value) {
        let mut spare = key.to_owned();
        while self.unread.contains_key(&spare) {
            spare.push('+');
        }
        self.unread.insert(spare, value);
        self.entries.remove(key);
        self.changed = true;
        self.unread_forms.push(key::words(key));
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
            entry.owner = Weak::new();
        }
    }

    /// Makes the file's bytes, with the fault of an entry that they hold an older copy of or not
    /// at all.
    pub fn writer(
        &self,
    ) -> impl FnOnce() -> (serde_json::Result<Vec<u8>>, Option<String>) + Send + use<> {
        let mut file = self.clone();
        move || {
            let fault = file
                .entries
                .values()
                .find_map(|entry| entry.value.1.clone());
            file.entries.retain(|_, entry| entry.value().is_some());
            (serde_json::to_vec(&file), fault)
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

    /// A form we cannot open still has words that must survive a close.
    pub fn needs_copy(&self) -> bool {
        !self.is_empty() || !self.unread.is_empty()
    }

    pub fn unread_forms(&self) -> &[String] {
        &self.unread_forms
    }
}

/// A draft that one version of a draft file has and the next one has not, or has with other work.
pub struct Replaced {
    pub key: String,
    pub before: Value,
    pub after: Option<Value>,
}

/// What a write of a draft file takes away, for the history. Nothing for a file with no drafts.
pub fn replaced(before: &[u8], after: Option<&[u8]>) -> Option<Vec<Replaced>> {
    #[derive(Deserialize)]
    struct Entries {
        entries: BTreeMap<String, Value>,
    }
    let read = |bytes| serde_json::from_slice::<Entries>(bytes).ok();
    let old = read(before)?.entries;
    let mut new = after.and_then(read).map(|file| file.entries);
    let changed = old.into_iter().filter_map(|(key, before)| {
        let after = new.as_mut().and_then(|new| new.remove(&key));
        (after.as_ref() != Some(&before)).then_some(Replaced { key, before, after })
    });
    Some(changed.collect())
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
            let file: Value = serde_json::from_slice(&drafts.writer()().0.unwrap()).unwrap();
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
        // Work in an older form moves aside each time, and stays in the file.
        for (at, form) in ["note", "note+"].into_iter().enumerate() {
            let (claim, words) = drafts.claim::<u64>(&editor, "note");
            assert!(words.is_none() && drafts.unread_forms().len() == at + 1);
            claim.update(&mut drafts, 7);
            let file = drafts.writer()().0.unwrap();
            let mut reopened: Drafts = serde_json::from_slice(&file).unwrap();
            assert_eq!(reopened.claim::<u64>(&editor, "note").1, Some(7));
            assert_eq!(reopened.unread[form], "edited");
            let claim = drafts.claim::<u64>(&editor, "note").0;
            claim.update(&mut drafts, "edited");
            drafts.restart();
        }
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

        // Work that JSON cannot hold leaves the last copy, and stops no other entry.
        let bad = || std::collections::BTreeMap::from([((), "new words")]);
        for _ in 0..2 {
            for key in ["note", "map"] {
                let claim = drafts.claim::<String>(&editor, key).0;
                claim.update(&mut drafts, bad());
            }
            let (file, fault) = drafts.writer()();
            let file: Value = serde_json::from_slice(&file.unwrap()).unwrap();
            assert_eq!(file["entries"], serde_json::json!({"note": "same words"}));
            assert!(fault.is_some() && drafts.changed());
        }
        note(&mut drafts, &editor)
            .0
            .update(&mut drafts, "same words");
        drafts
            .claim::<String>(&editor, "map")
            .0
            .update(&mut drafts, 1);
        assert!(drafts.writer()().1.is_none(), "the next good copy");
    }
}
