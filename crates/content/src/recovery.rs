//! Local work in progress. A page claims only the entries it can display.
//! An unopened editor leaves its entries alone, including when another page saves.
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    borrow::Cow,
    collections::BTreeMap,
    sync::{Arc, Weak},
};
use uuid::Uuid;

/// Shared by the editors and the close prompt. A trailing slash starts a family of owners.
pub mod key {
    pub const CAMPAIGN_ADD: &str = "campaign-add";
    pub const CAMPAIGN_DETAILS: &str = "campaign-details/";
    pub const ENCOUNTERS: &str = "encounters";
    pub const JOURNEY_LENGTHS: &str = "journey-lengths";
    pub const LIBRARY_COPY: &str = "library-copy";
    pub const LIBRARY_FORMS: &str = "library-forms";
    pub const LIBRARY_SOURCE: &str = "library-source/";
    pub const LOOKUP_NPC: &str = "lookup-npc";
    pub const LOOKUP_READER: &str = "lookup-reader";
    pub const PACKAGE_CHOICES: &str = "package-choices";
    pub const PACKAGE_REPAIRS: &str = "package-repairs";
    pub const PARTY_CHARACTER: &str = "party/character";
    pub const RECORDING: &str = "recording";
    pub const RUN_SETTINGS: &str = "run-settings";
    pub const SCREEN_SETTINGS: &str = "screen-settings";
    pub const ENTRY_NAMES: &str = "entry-names";
    pub const SLASH_NPCS: &str = "slash-npcs";
    pub const TRACKER_CHOICES: &str = "tracker-choices";
    pub const WORLD_THREADS: &str = "world-threads";
    pub const SESSION_FOLDER: &str = "session-folder";
    pub const SESSION_FORM: &str = "session-form";
    pub const SESSION_NOTE: &str = "session-note";
    pub const SESSION_SCENES: &str = "session-scenes";
    pub const SESSION_TEMPLATE: &str = "session-template";
    pub const TEMPLATE_BODY: &str = "template-body";
    pub const TIMELINE_FAILED: &str = "timeline-failed";
    pub const WORLD_NPC: &str = "world-npc";
    pub const WORLD_READER: &str = "world-reader";
    pub const WORLD_REPAIRS: &str = "world-repairs";
    pub const WORLD_TEXT: &str = "world-text";
}

/// Serialized keys are an implementation detail of recovery. Only the dynamic
/// families can carry an object id.
pub struct Kind(Cow<'static, str>);

impl Kind {
    pub const CAMPAIGN_ADD: Self = Self(Cow::Borrowed(key::CAMPAIGN_ADD));
    pub const ENCOUNTERS: Self = Self(Cow::Borrowed(key::ENCOUNTERS));
    pub const LOOKUP_NPC: Self = Self(Cow::Borrowed(key::LOOKUP_NPC));
    pub const LOOKUP_READER: Self = Self(Cow::Borrowed(key::LOOKUP_READER));
    pub const PACKAGE_CHOICES: Self = Self(Cow::Borrowed(key::PACKAGE_CHOICES));
    pub const PACKAGE_REPAIRS: Self = Self(Cow::Borrowed(key::PACKAGE_REPAIRS));
    pub const PARTY_CHARACTER: Self = Self(Cow::Borrowed(key::PARTY_CHARACTER));
    pub const RECORDING: Self = Self(Cow::Borrowed(key::RECORDING));
    pub const RUN_SETTINGS: Self = Self(Cow::Borrowed(key::RUN_SETTINGS));
    pub const SESSION_FOLDER: Self = Self(Cow::Borrowed(key::SESSION_FOLDER));
    pub const SESSION_FORM: Self = Self(Cow::Borrowed(key::SESSION_FORM));
    pub const SESSION_NOTE: Self = Self(Cow::Borrowed(key::SESSION_NOTE));
    pub const SESSION_SCENES: Self = Self(Cow::Borrowed(key::SESSION_SCENES));
    pub const SESSION_TEMPLATE: Self = Self(Cow::Borrowed(key::SESSION_TEMPLATE));
    pub const TEMPLATE_BODY: Self = Self(Cow::Borrowed(key::TEMPLATE_BODY));
    pub const TIMELINE_FAILED: Self = Self(Cow::Borrowed(key::TIMELINE_FAILED));
    pub const WORLD_NPC: Self = Self(Cow::Borrowed(key::WORLD_NPC));
    pub const WORLD_READER: Self = Self(Cow::Borrowed(key::WORLD_READER));
    pub const WORLD_REPAIRS: Self = Self(Cow::Borrowed(key::WORLD_REPAIRS));
    pub const WORLD_TEXT: Self = Self(Cow::Borrowed(key::WORLD_TEXT));
    pub const CAMPAIGN_IMPORT: Self = Self(Cow::Borrowed("campaign-import"));
    pub const ENCOUNTER_CHOICES: Self = Self(Cow::Borrowed("encounter-choices"));
    pub const ENCOUNTER_LOOT_ROLLS: Self = Self(Cow::Borrowed("encounter-loot-rolls"));
    pub const JOURNEY_LENGTHS: Self = Self(Cow::Borrowed(key::JOURNEY_LENGTHS));
    pub const LIBRARY_COPY: Self = Self(Cow::Borrowed(key::LIBRARY_COPY));
    pub const LIBRARY_FORMS: Self = Self(Cow::Borrowed(key::LIBRARY_FORMS));
    pub const LOOT: Self = Self(Cow::Borrowed("loot"));
    pub const PACKAGE_REVIEW: Self = Self(Cow::Borrowed("package-review"));
    pub const PARTY_SHEET_EDITS: Self = Self(Cow::Borrowed("party/sheet-edits"));
    pub const SCREEN_SETTINGS: Self = Self(Cow::Borrowed(key::SCREEN_SETTINGS));
    pub const CANVAS: Self = Self(Cow::Borrowed("canvas"));
    pub const ENTRY_NAMES: Self = Self(Cow::Borrowed(key::ENTRY_NAMES));
    pub const SLASH_NPCS: Self = Self(Cow::Borrowed(key::SLASH_NPCS));
    pub const TRACKER_CHOICES: Self = Self(Cow::Borrowed(key::TRACKER_CHOICES));
    pub const WORLD_ANSWER: Self = Self(Cow::Borrowed("world-answer"));
    pub const WORLD_ANSWERS_KEPT: Self = Self(Cow::Borrowed("world-answers-kept"));
    pub const WORLD_NEW: Self = Self(Cow::Borrowed("world-new"));
    pub const WORLD_NEW_KEPT: Self = Self(Cow::Borrowed("world-new-kept"));
    pub const WORLD_NEW_PLACE: Self = Self(Cow::Borrowed("world-new-place"));
    pub const WORLD_RENAMES: Self = Self(Cow::Borrowed("world-renames"));
    pub const WORLD_THREADS: Self = Self(Cow::Borrowed(key::WORLD_THREADS));

    pub fn details(id: Uuid) -> Self {
        Self(format!("{}{id}", key::CAMPAIGN_DETAILS).into())
    }

    pub fn source(slot: usize) -> Self {
        Self(format!("{}{slot}", key::LIBRARY_SOURCE).into())
    }

    pub fn run(owner: &str, field: RunField) -> Self {
        Self(format!("{owner}/{}", field.name()).into())
    }

    pub fn rest(owner: &str, character: u64) -> Self {
        Self(format!("{owner}/rest/{character}").into())
    }
}

pub enum RunField {
    Note,
    Initiative,
    InlineTotal,
    CorrectTotal,
    Tag,
    Effect,
    Arrival,
    Outcome,
}

impl RunField {
    fn name(&self) -> &'static str {
        match self {
            Self::Note => "note",
            Self::Initiative => "initiative",
            Self::InlineTotal => "inline-total",
            Self::CorrectTotal => "correct-total",
            Self::Tag => "tag",
            Self::Effect => "effect",
            Self::Arrival => "arrival",
            Self::Outcome => "outcome",
        }
    }
}

/// Lives with the editor, never with the window's draft file. Dropping it
/// immediately parks its entries, even between consecutive checkpoints.
#[derive(Default)]
pub struct Editor(Arc<()>);

#[derive(Default, Serialize, Deserialize)]
pub struct Drafts {
    campaign: Option<Uuid>,
    entries: BTreeMap<String, Entry>,
    #[serde(skip)]
    changed: bool,
    #[cfg(any(test, feature = "test-support"))]
    #[serde(skip)]
    encodings: BTreeMap<String, usize>,
    /// Each pass can issue short-lived claims, including for new entries.
    #[serde(skip)]
    pass: Arc<()>,
}

#[derive(Serialize, Deserialize)]
#[serde(transparent)]
struct Entry {
    value: Arc<Stored>,
    #[serde(skip)]
    state: State,
    /// Close decisions can outlive a pass but never an edit or a new owner.
    #[serde(skip)]
    revision: Arc<()>,
}

/// Every draft file write takes cheap references to immutable revisions. A large
/// editor can defer conversion to JSON until the writer needs its bytes.
#[derive(Deserialize)]
#[serde(from = "Value")]
enum Stored {
    Ready(Value),
    Deferred {
        encode: Box<dyn Fn() -> serde_json::Result<Box<serde_json::value::RawValue>> + Send + Sync>,
        bytes: std::sync::OnceLock<Box<serde_json::value::RawValue>>,
    },
}

impl From<Value> for Stored {
    fn from(value: Value) -> Self {
        Self::Ready(value)
    }
}

impl Stored {
    fn raw(&self) -> serde_json::Result<&serde_json::value::RawValue> {
        let Self::Deferred { encode, bytes } = self else {
            unreachable!()
        };
        if let Some(raw) = bytes.get() {
            return Ok(raw);
        }
        let encoded = encode()?;
        Ok(bytes.get_or_init(|| encoded))
    }

    fn restore<'a, T: Deserialize<'a>>(&'a self) -> serde_json::Result<T> {
        match self {
            Self::Ready(value) => T::deserialize(value),
            Self::Deferred { .. } => serde_json::from_str(self.raw()?.get()),
        }
    }
}

impl Serialize for Stored {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Ready(value) => value.serialize(serializer),
            Self::Deferred { .. } => self
                .raw()
                .map_err(serde::ser::Error::custom)?
                .serialize(serializer),
        }
    }
}

#[derive(Default)]
enum State {
    #[default]
    Pending,
    Open(Weak<()>),
    Seen(Weak<()>),
    Invalid,
}

impl State {
    fn owner(&self) -> Option<&Weak<()>> {
        match self {
            Self::Open(owner) | Self::Seen(owner) if owner.strong_count() > 0 => Some(owner),
            _ => None,
        }
    }
}

/// A claim is for one version of one entry. A failed restore or an editor
/// still using the entry leaves the caller without write access.
pub struct Claim {
    kind: Kind,
    editor: Weak<()>,
    pass: Weak<()>,
    access: Access,
}

enum Access {
    Vacant,
    Held(Weak<()>),
    Blocked,
}

impl Claim {
    /// Check both claims before moving work between entries. A failed restore
    /// or a second editor can prevent a write on just one side.
    pub fn can_write(&self, drafts: &Drafts) -> bool {
        let entry = drafts.entries.get(self.kind.0.as_ref());
        self.pass.ptr_eq(&Arc::downgrade(&drafts.pass))
            && self.editor.strong_count() > 0
            && match (&self.access, entry) {
                (Access::Vacant, None) => true,
                (Access::Held(revision), Some(entry)) => {
                    revision.ptr_eq(&Arc::downgrade(&entry.revision))
                }
                _ => false,
            }
    }

    pub fn is_open(&self, drafts: &Drafts) -> bool {
        drafts.is_open(&self.kind.0)
    }

    pub fn unchanged(self, drafts: &mut Drafts) {
        if self.can_write(drafts)
            && let Some(entry) = drafts.entries.get_mut(self.kind.0.as_ref())
        {
            entry.state = State::Seen(self.editor);
        }
    }

    pub fn update(self, drafts: &mut Drafts, work: impl Serialize) {
        if !self.can_write(drafts) {
            return;
        }
        let key = self.kind.0;
        #[cfg(any(test, feature = "test-support"))]
        {
            *drafts.encodings.entry(key.to_string()).or_default() += 1;
        }
        let Ok(value) = serde_json::to_value(work) else {
            let entry = drafts
                .entries
                .entry(key.into_owned())
                .or_insert_with(|| Entry {
                    value: Arc::new(Stored::Ready(Value::Null)),
                    state: State::Invalid,
                    revision: Arc::default(),
                });
            entry.state = State::Invalid;
            entry.revision = Arc::default();
            return;
        };
        if let Some(entry) = drafts.entries.get_mut(key.as_ref())
            && matches!(&*entry.value, Stored::Ready(old) if old == &value)
        {
            entry.state = State::Seen(self.editor);
            return;
        }
        Self::install(drafts, key, self.editor, Stored::Ready(value));
    }

    /// The editor tracks its own revisions and calls unchanged between edits.
    pub fn defer<T: Serialize>(
        self,
        drafts: &mut Drafts,
        freeze: impl Fn() -> T + Send + Sync + 'static,
    ) {
        if self.can_write(drafts) {
            Self::install(
                drafts,
                self.kind.0,
                self.editor,
                Stored::Deferred {
                    encode: Box::new(move || serde_json::value::to_raw_value(&freeze())),
                    bytes: Default::default(),
                },
            );
        }
    }

    fn install(drafts: &mut Drafts, key: Cow<'static, str>, editor: Weak<()>, value: Stored) {
        drafts.entries.insert(
            key.into_owned(),
            Entry {
                value: Arc::new(value),
                state: State::Seen(editor),
                revision: Arc::default(),
            },
        );
        drafts.changed = true;
    }

    /// Compare with the editor's saved or initial value. An absent editor
    /// must drop its claim instead, leaving the work available on return.
    pub fn changes<T: Serialize>(self, drafts: &mut Drafts, dirty: bool, work: impl FnOnce() -> T) {
        if dirty {
            self.update(drafts, work());
        } else {
            self.resolved(drafts);
        }
    }

    /// The editor matched its saved value or the DM explicitly discarded
    /// this work. The claim still has to match the entry that was reviewed.
    pub fn resolved(self, drafts: &mut Drafts) {
        if self.can_write(drafts) {
            drafts.changed |= drafts.entries.remove(self.kind.0.as_ref()).is_some();
        }
    }
}

/// The last inputs captured by one editor, valid only for the exact entry
/// they produced. A restart, replacement or new owner needs a new capture.
pub struct Checkpoint<K>(Option<(K, Weak<()>)>);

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
        key: Option<K>,
        work: impl FnOnce() -> T,
    ) {
        let Some(key) = key else {
            self.0 = None;
            claim.resolved(drafts);
            return;
        };
        if !claim.can_write(drafts) {
            return;
        }
        if let Some((previous, revision)) = &self.0
            && let Access::Held(current) = &claim.access
            && current.ptr_eq(revision)
            && key == *previous
        {
            claim.unchanged(drafts);
            return;
        }
        let kind = claim.kind.0.clone();
        claim.update(drafts, work());
        self.0 = drafts
            .entries
            .get(kind.as_ref())
            .map(|entry| (key, Arc::downgrade(&entry.revision)));
    }
}

/// Only failed direct writes can be discarded by the close prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backup {
    Session,
    Template,
    Timeline,
    World,
}

impl Backup {
    fn kind(self) -> Kind {
        match self {
            Self::Session => Kind::SESSION_NOTE,
            Self::Template => Kind::TEMPLATE_BODY,
            Self::Timeline => Kind::TIMELINE_FAILED,
            Self::World => Kind::WORLD_TEXT,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Discard {
    backup: Backup,
    revision: Weak<()>,
}

impl PartialEq for Discard {
    fn eq(&self, other: &Self) -> bool {
        self.backup == other.backup && self.revision.ptr_eq(&other.revision)
    }
}

impl Eq for Discard {}

impl Drafts {
    pub fn review(&self, backup: Backup) -> Option<Discard> {
        let entry = self.entries.get(backup.kind().0.as_ref())?;
        entry.state.owner()?;
        Some(Discard {
            backup,
            revision: Arc::downgrade(&entry.revision),
        })
    }

    pub fn discard(&mut self, reviewed: &Discard) {
        if self.review(reviewed.backup).as_ref() == Some(reviewed) {
            self.entries.remove(reviewed.backup.kind().0.as_ref());
            self.changed = true;
        }
    }

    pub fn new(campaign: Option<Uuid>) -> Self {
        Self {
            campaign,
            ..Self::default()
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn encodings(&self, kind: Kind) -> usize {
        self.encodings
            .get(kind.0.as_ref())
            .copied()
            .unwrap_or_default()
    }

    pub fn campaign(&self) -> Option<Uuid> {
        self.campaign
    }

    /// For a kind that stores its drafts as a list or a map, count owners
    /// at the write, without decoding their words again.
    pub fn multiple_owners(&self, key: &str) -> bool {
        self.entries
            .get(key)
            .is_some_and(|entry| match &*entry.value {
                Stored::Ready(Value::Array(rows)) => rows.len() > 1,
                Stored::Ready(Value::Object(rows)) => rows.len() > 1,
                // Deferred package choices belong to one form.
                _ => false,
            })
    }

    pub fn keys(&self, prefix: &str) -> Vec<String> {
        self.entries
            .keys()
            .filter(|s| s.starts_with(prefix))
            .cloned()
            .collect()
    }

    /// Save as a new run moves all its drafts, even a rest awaiting a sheet read.
    pub fn move_run(&mut self, previous: Uuid, next: Uuid) {
        let from = format!("run/{previous}/");
        let to = format!("run/{next}/");
        for key in self.keys(&from) {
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
            .filter(|(_, e)| e.state.owner().is_some())
            .map(|(k, _)| k.as_str())
    }

    pub fn is_pending(&self, key: &str) -> bool {
        self.entries.get(key).is_some_and(|entry| {
            entry.state.owner().is_none() && !matches!(entry.state, State::Invalid)
        })
    }

    pub fn is_open(&self, key: &str) -> bool {
        self.entries
            .get(key)
            .is_some_and(|entry| entry.state.owner().is_some())
    }

    pub fn campaign_details(&self) -> impl Iterator<Item = Uuid> + '_ {
        self.entries
            .keys()
            .filter_map(|name| Uuid::parse_str(name.strip_prefix(key::CAMPAIGN_DETAILS)?).ok())
    }

    pub fn sources(&self) -> Vec<usize> {
        self.entries
            .keys()
            .filter_map(|name| name.strip_prefix(key::LIBRARY_SOURCE)?.parse().ok())
            .collect()
    }

    /// Reading a waiting edit for the rail never claims it for an editor.
    pub fn pending_source<'a, T: Deserialize<'a>>(&'a self, slot: usize) -> Option<T> {
        let key = Kind::source(slot);
        if !self.is_pending(&key.0) {
            return None;
        }
        self.entries.get(key.0.as_ref())?.value.restore().ok()
    }

    /// Undo puts the exact edit back in the waiting list. Never displace an
    /// open editor or reuse its claim, even if the old slot has been filled.
    pub fn restore_source(&mut self, source: impl Serialize) -> bool {
        let Ok(value) = serde_json::to_value(source) else {
            return false;
        };
        let slot = self.free_source();
        self.entries.insert(
            Kind::source(slot).0.into_owned(),
            Entry {
                value: Arc::new(Stored::Ready(value)),
                state: State::Pending,
                revision: Arc::default(),
            },
        );
        self.changed = true;
        true
    }

    pub fn free_source(&self) -> usize {
        (0..)
            .find(|&slot| !self.entries.contains_key(Kind::source(slot).0.as_ref()))
            .unwrap()
    }

    pub fn open(&self, editor: &Editor, kind: Kind) -> Option<Claim> {
        let entry = self.entries.get(kind.0.as_ref())?;
        let editor = Arc::downgrade(&editor.0);
        entry.state.owner()?.ptr_eq(&editor).then(|| Claim {
            kind,
            editor,
            pass: Arc::downgrade(&self.pass),
            access: Access::Held(Arc::downgrade(&entry.revision)),
        })
    }

    /// Read pending work without marking it open. Only an editor that actually
    /// installed it acknowledges the claim. A failed or deferred read parks it.
    pub fn claim<T: DeserializeOwned>(
        &mut self,
        editor: &Editor,
        kind: Kind,
    ) -> (Claim, Option<T>) {
        let editor = Arc::downgrade(&editor.0);
        let mut restored = None;
        let access = match self.entries.get_mut(kind.0.as_ref()) {
            None => Access::Vacant,
            Some(entry) if matches!(entry.state, State::Invalid) => Access::Blocked,
            Some(entry)
                if entry
                    .state
                    .owner()
                    .is_some_and(|owner| !owner.ptr_eq(&editor)) =>
            {
                Access::Blocked
            }
            Some(entry) if entry.state.owner().is_some() => {
                Access::Held(Arc::downgrade(&entry.revision))
            }
            Some(entry) => {
                entry.revision = Arc::default();
                match entry.value.restore::<T>() {
                    Ok(value) => {
                        restored = Some(value);
                        Access::Held(Arc::downgrade(&entry.revision))
                    }
                    Err(_) => {
                        entry.state = State::Invalid;
                        Access::Blocked
                    }
                }
            }
        };
        (
            Claim {
                kind,
                editor,
                pass: Arc::downgrade(&self.pass),
                access,
            },
            restored,
        )
    }

    /// If an owner went away (e.g. a closed run), offer its work again on return.
    pub fn finish(&mut self) {
        self.pass = Arc::default();
        for entry in self.entries.values_mut() {
            match &entry.state {
                State::Seen(owner) => entry.state = State::Open(owner.clone()),
                State::Open(_) => entry.state = State::Pending,
                State::Invalid | State::Pending => {}
            }
        }
    }

    pub fn restart(&mut self) {
        self.pass = Arc::default();
        for entry in self.entries.values_mut() {
            entry.state = State::Pending;
        }
    }

    /// Capture only the file fields. Claims and pass tokens stay with the editor.
    pub fn writer(&self) -> impl FnOnce() -> serde_json::Result<Vec<u8>> + Send + use<> {
        #[derive(Serialize)]
        struct File {
            campaign: Option<Uuid>,
            entries: BTreeMap<String, Arc<Stored>>,
        }
        let snapshot = File {
            campaign: self.campaign,
            entries: self
                .entries
                .iter()
                .map(|(k, v)| (k.clone(), v.value.clone()))
                .collect(),
        };
        move || serde_json::to_vec(&snapshot)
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
        self.entries
            .values()
            .any(|e| matches!(e.state, State::Invalid))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_current_editor_can_change_a_checkpoint() {
        let mut drafts = Drafts::default();
        let editor = Editor::default();
        let other = Editor::default();
        let note = |drafts: &mut Drafts, editor: &Editor| {
            drafts.claim::<String>(editor, Kind::SESSION_NOTE).0
        };
        let saved = |drafts: &Drafts| {
            serde_json::to_value(drafts).unwrap()["entries"]["session-note"].clone()
        };

        note(&mut drafts, &editor).update(&mut drafts, "before");
        let first = note(&mut drafts, &editor);
        let review = drafts.review(Backup::Session).unwrap();
        note(&mut drafts, &editor).update(&mut drafts, "edited");
        first.resolved(&mut drafts);
        assert_eq!(saved(&drafts), "edited", "late save from this editor");
        drafts.discard(&review);
        assert_eq!(saved(&drafts), "edited", "old close decision");
        note(&mut drafts, &other).update(&mut drafts, "another form");
        assert_eq!(saved(&drafts), "edited", "other editor");

        let old = note(&mut drafts, &editor);
        drafts.finish();
        drafts.finish();
        old.resolved(&mut drafts);
        let (returned, words) = drafts.claim::<String>(&other, Kind::SESSION_NOTE);
        assert_eq!(
            words.as_deref(),
            Some("edited"),
            "the absent editor parked its work"
        );
        returned.unchanged(&mut drafts);
        let (_, repeated) = drafts.claim::<String>(&other, Kind::SESSION_NOTE);
        assert_eq!(repeated, None, "offered only once");
        let stale = note(&mut drafts, &other);
        drop(other);
        stale.update(&mut drafts, "after drop");
        let (back, words) = drafts.claim::<String>(&editor, Kind::SESSION_NOTE);
        assert_eq!(
            words.as_deref(),
            Some("edited"),
            "a dropped editor cannot write"
        );
        back.unchanged(&mut drafts);
        let current = drafts.review(Backup::Session).unwrap();
        drafts.discard(&current);
        assert!(drafts.is_empty(), "the current decision can discard");

        let mut cache = Checkpoint::default();
        cache.capture(
            note(&mut drafts, &editor),
            &mut drafts,
            Some(1),
            || "same words",
        );
        drafts.restart();
        let replacement = Editor::default();
        note(&mut drafts, &replacement).update(&mut drafts, "another editor");
        drop(replacement);
        cache.capture(
            note(&mut drafts, &editor),
            &mut drafts,
            Some(1),
            || "same words",
        );
        assert_eq!(
            saved(&drafts),
            "same words",
            "another owner invalidates the cached entry"
        );
    }
}
