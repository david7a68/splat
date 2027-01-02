//! One draft for an encounter or a group: its rows, its note, and the text a save writes.

use super::*;
use crate::file_batch::Print;
use splat::content::{list_formats, loot};
use splat_content_ui::note_editor::history::BodyRevision;
use std::cell::{Cell, OnceCell};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub creature: Option<EntryRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub party_slot: Option<String>,
    pub side: String,
    #[serde(default, skip_serializing_if = "RowCount::is_one")]
    pub count: RowCount,
    pub controller: Value,
    #[serde(default, skip_serializing_if = "Mapping::is_empty")]
    pub initial: Mapping,
    #[serde(default, skip_serializing_if = "Mapping::is_empty")]
    pub overrides: Mapping,
    #[serde(flatten)]
    pub extra: Mapping,
}

fn controller(party: bool) -> Value {
    let role = if party { "player" } else { "gm" };
    Mapping::from_iter([
        ("kind".into(), "manual".into()),
        ("role".into(), role.into()),
    ])
    .into()
}

pub(super) fn actor_key() -> String {
    format!("actor_{}", Uuid::new_v4().simple())
}

fn member_key() -> String {
    format!("member_{}", Uuid::new_v4())
}

/// A repair can leave the ID on a rule. The roster still needs a creature.
pub(super) fn creature_entry<'a>(
    catalogue: &'a Catalogue,
    reference: &EntryRef,
) -> Option<&'a Entry> {
    let id = catalogue.resolve_ref(reference).ok()?;
    let entry = &catalogue.entries.get(&id)?.entry;
    (entry.kind == "creature").then_some(entry)
}

impl Row {
    pub(super) fn slot(id: Uuid, side: &str) -> Self {
        Self {
            key: actor_key(),
            creature: Some(EntryRef::id(id)),
            party_slot: None,
            side: side.into(),
            count: RowCount::ONE,
            controller: controller(row_count::is_party(side)),
            initial: Mapping::new(),
            overrides: Mapping::new(),
            extra: Mapping::new(),
        }
    }

    pub(super) fn set_npc(&mut self, id: Uuid, name: &str) {
        self.overrides.insert("name".into(), name.into());
        self.set_npc_id(id);
    }

    pub(super) fn set_npc_id(&mut self, id: Uuid) {
        self.extra.insert("npc_id".into(), id.to_string().into());
    }

    pub(super) fn npc_id(&self) -> Option<Uuid> {
        content::encounter_group::npc_id(&self.extra)
    }

    pub(super) fn can_repeat(&self, snapshot: &Snapshot) -> bool {
        self.npc_id().is_none()
            && self
                .entry(&snapshot.catalogue)
                .and_then(|entry| snapshot.creature(entry.id))
                .is_some_and(|creature| creature.can_repeat())
    }

    /// A row of a group has no side of its own: it takes the group's.
    pub(super) fn member(id: Uuid) -> Self {
        Self {
            key: member_key(),
            controller: Value::Null,
            ..Self::slot(id, "")
        }
    }

    pub(super) fn copy(&self) -> Self {
        let key = if self.side.is_empty() {
            member_key()
        } else {
            actor_key()
        };
        Self {
            key,
            ..self.clone()
        }
    }

    pub fn side_now<'a>(&'a self, group: &'a str) -> &'a str {
        let changed = self.overrides.get("side").and_then(Value::as_str);
        changed.unwrap_or_else(|| self.base_side(group)).trim()
    }

    /// The side under the row's changes.
    pub fn base_side<'a>(&'a self, group: &'a str) -> &'a str {
        if self.side.is_empty() {
            group
        } else {
            &self.side
        }
    }

    pub fn number(&self) -> u64 {
        self.count.get()
    }

    pub(super) fn change(&mut self, edit: impl FnOnce(&mut Overrides)) {
        if let Ok(mut values) = Overrides::parse(&self.overrides) {
            let before = values.clone();
            edit(&mut values);
            if values != before {
                self.overrides = values.to_mapping();
            }
        }
    }

    /// A named NPC depends on both its World note and the creature supplying its stats.
    pub(super) fn roster_ids(
        &self,
        catalogue: Option<&Catalogue>,
    ) -> impl Iterator<Item = Uuid> + use<> {
        let creature = match catalogue {
            Some(catalogue) => self.id_in(catalogue),
            None => self.creature.as_ref().and_then(|reference| reference.id),
        };
        creature.into_iter().chain(self.npc_id())
    }

    pub(super) fn id_in(&self, catalogue: &Catalogue) -> Option<Uuid> {
        let reference = self.creature.as_ref()?;
        reference
            .id
            .or_else(|| catalogue.resolve_ref(reference).ok())
    }

    pub(super) fn entry<'a>(&self, catalogue: &'a Catalogue) -> Option<&'a Entry> {
        creature_entry(catalogue, self.creature.as_ref()?)
    }

    /// A party binding is never a missing creature, even with a stray creature cell.
    pub(super) fn missing_creature(&self, catalogue: &Catalogue) -> Option<&EntryRef> {
        let reference = self.creature.as_ref()?;
        (self.party_slot.is_none() && self.entry(catalogue).is_none()).then_some(reference)
    }

    fn known_base_name(&self, snapshot: &Snapshot) -> Option<String> {
        if let Some(entry) = self.entry(&snapshot.catalogue) {
            return Some(entry.name.clone());
        }
        let reference = self.creature.as_ref()?;
        snapshot
            .known_names
            .get(&reference.label())
            .cloned()
            .or_else(|| link_name(reference.link.as_deref()?))
    }

    pub(super) const MISSING: &str = "Missing creature";

    pub(super) fn base_name(&self, snapshot: &Snapshot) -> String {
        self.known_base_name(snapshot)
            .unwrap_or_else(|| Self::MISSING.into())
    }

    pub(super) fn known_name(&self, snapshot: &Snapshot) -> Option<String> {
        changed_name(&self.overrides)
            .map(|name| name.trim().to_owned())
            .or_else(|| self.known_base_name(snapshot))
    }

    pub(super) fn name(&self, snapshot: &Snapshot) -> String {
        self.known_name(snapshot)
            .unwrap_or_else(|| Self::MISSING.into())
    }

    /// The row may have a name of its own. Its file still identifies the original choice.
    pub(super) fn file<'a>(&self, snapshot: &'a Snapshot) -> Option<&'a str> {
        self.file_clue(snapshot).map(crate::library::FileClue::full)
    }

    pub(super) fn file_clue<'a>(
        &self,
        snapshot: &'a Snapshot,
    ) -> Option<&'a crate::library::FileClue> {
        snapshot
            .creatures
            .member_file(self.npc_id(), self.id_in(&snapshot.catalogue)?)
    }

    fn plain(&self) -> bool {
        self.overrides.is_empty()
            && self.extra.is_empty()
            && self.initial.is_empty()
            && self.party_slot.is_none()
            && (self.side.is_empty()
                || self.side == "enemies" && self.controller == controller(false))
    }
}

/// The last row, when it can count up `new` instead of a row more. Each way to add a creature asks
/// here. `waits`: whether work on this row is open.
pub(super) fn counts_up<'a>(
    rows: &'a [Row],
    new: &Row,
    catalogue: &Catalogue,
    waits: impl Fn(&str) -> bool,
) -> Option<&'a Row> {
    let (last, id) = (rows.last()?, new.creature.as_ref()?.id?);
    let fits = last.number() + new.number() <= content::encounter_group::MAX_COUNT;
    (fits && new.plain() && last.plain() && last.id_in(catalogue) == Some(id) && !waits(&last.key))
        .then_some(last)
}

pub(super) fn changed_name(overrides: &Mapping) -> Option<&str> {
    overrides
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| !name.trim().is_empty() && name.chars().count() <= overrides::MAX_NAME)
}

pub(super) fn link_name(link: &str) -> Option<String> {
    let name = crate::sessions::plain_links(list_formats::package_label(link).unwrap_or(link))
        .trim()
        .to_owned();
    // Splat writes a mark at the start of a label with a backslash.
    let name = name.strip_prefix('\\').map_or(name.clone(), str::to_owned);
    (!name.is_empty() && Uuid::parse_str(&name).is_err() && !content::resource_key(&name))
        .then_some(name)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub sides: Mapping,
    pub limits: Value,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub combat_sync: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub repeatable: bool,
}

fn yes() -> bool {
    true
}
fn is_true(value: &bool) -> bool {
    *value
}
fn is_false(value: &bool) -> bool {
    !*value
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            sides: list_formats::default_sides(),
            limits: Mapping::from_iter([("rounds".into(), 20.into())]).into(),
            combat_sync: true,
            repeatable: false,
        }
    }
}

impl Doc<Plan> {
    pub(super) fn include_sides(&mut self, group: &Sides) {
        self.now.more.include_sides(&self.now.rows, group);
    }

    /// Even a built-in side can be new to this file. Undo takes back only declarations
    /// that the step added and that no remaining row or hostility rule needs.
    pub(super) fn drop_sides(&mut self, brought: &Mapping) {
        if brought.is_empty() {
            return;
        }
        let sides = &self.now.more.sides;
        let mut unused: HashSet<_> = brought.keys().filter_map(Value::as_str).collect();
        for row in &self.now.rows {
            unused.remove(row.side.trim());
            unused.remove(row.side_now(""));
        }
        let mut kept = Vec::new();
        for (side, data) in sides {
            if brought.get(side) != Some(data) {
                unused.remove(side.as_str().unwrap_or_default());
            }
            if !unused.contains(side.as_str().unwrap_or_default()) {
                kept.push(data);
            }
        }
        while let Some(data) = kept.pop() {
            if let Some(foes) = data.get("hostile_to").and_then(Value::as_sequence) {
                for foe in foes.iter().filter_map(Value::as_str) {
                    if unused.remove(foe)
                        && let Some(rule) = sides.get(foe)
                    {
                        kept.push(rule);
                    }
                }
            }
        }
        self.now
            .more
            .sides
            .retain(|side, _| !unused.contains(side.as_str().unwrap_or_default()));
    }
}

impl Plan {
    pub(super) fn include_sides(&mut self, rows: &[Row], group: &Sides) {
        for row in rows {
            for name in [row.side.as_str(), row.side_now("")] {
                sides::include(&mut self.sides, name, group);
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Team {
    pub side: String,
    #[serde(default, skip_serializing_if = "Sides::is_empty")]
    pub sides: Sides,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encounter: Option<EntryRef>,
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Setup {
    pub roster: Vec<Row>,
    #[serde(flatten)]
    pub plan: Plan,
    #[serde(flatten)]
    pub extra: Mapping,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Member {
    creature: EntryRef,
    #[serde(default)]
    count: RowCount,
    #[serde(default, skip_serializing_if = "Mapping::is_empty")]
    overrides: Mapping,
    #[serde(flatten)]
    extra: Mapping,
}

impl Member {
    pub(super) fn row(self) -> Row {
        Row {
            key: member_key(),
            creature: Some(self.creature),
            party_slot: None,
            side: String::new(),
            count: self.count,
            controller: Value::Null,
            initial: Mapping::new(),
            overrides: self.overrides,
            extra: self.extra,
        }
    }
}

#[derive(Serialize, Deserialize)]
pub(super) struct GroupSetup {
    #[serde(flatten)]
    pub team: Team,
    pub members: Vec<Member>,
    #[serde(flatten)]
    pub extra: Mapping,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Form<M> {
    pub name: String,
    pub rows: Vec<Row>,
    pub more: M,
    pub loot: Vec<String>,
    pub(super) extra: Mapping,
}

pub trait Kind: Clone + PartialEq + Serialize + std::fmt::Debug {
    const WHAT: &'static str;
    const FIELD: &'static str;
    const ROWS: &'static str;
    fn setup(form: &Form<Self>) -> Result<Value, serde_yaml_ng::Error>;
    fn read(entry: &Entry, text: String) -> Result<Doc<Self>, String>;
    fn take_edits(&mut self, saved: &Self, now: &Self);
}

fn take_edit<T: Clone + PartialEq>(file: &mut T, saved: &T, now: &T) {
    if saved != now {
        file.clone_from(now);
    }
}

impl Kind for Plan {
    fn take_edits(&mut self, saved: &Self, now: &Self) {
        take_edit(&mut self.sides, &saved.sides, &now.sides);
        take_edit(&mut self.combat_sync, &saved.combat_sync, &now.combat_sync);
        take_edit(&mut self.repeatable, &saved.repeatable, &now.repeatable);
    }
    const WHAT: &'static str = "encounter";
    const FIELD: &'static str = "splat_encounter";
    const ROWS: &'static str = "roster";
    fn read(entry: &Entry, text: String) -> Result<Doc<Self>, String> {
        let setup = setup_of(entry, Self::FIELD)?;
        let prose = list_formats::prose(entry);
        Ok(Doc::of_plan(entry.id, text, &entry.name, setup, &prose))
    }
    fn setup(form: &Form<Self>) -> Result<Value, serde_yaml_ng::Error> {
        serde_yaml_ng::to_value(Setup {
            roster: form.rows.clone(),
            plan: form.more.clone(),
            extra: form.extra.clone(),
        })
    }
}

impl Kind for Team {
    fn take_edits(&mut self, saved: &Self, now: &Self) {
        take_edit(&mut self.side, &saved.side, &now.side);
        take_edit(&mut self.sides, &saved.sides, &now.sides);
        take_edit(&mut self.encounter, &saved.encounter, &now.encounter);
    }
    const WHAT: &'static str = "group";
    const FIELD: &'static str = "splat_encounter_group";
    const ROWS: &'static str = "members";
    fn read(entry: &Entry, text: String) -> Result<Doc<Self>, String> {
        let setup = setup_of(entry, Self::FIELD)?;
        let notes = list_formats::prose(entry);
        Ok(Doc::of_group(entry.id, text, &entry.name, setup, &notes))
    }
    fn setup(form: &Form<Self>) -> Result<Value, serde_yaml_ng::Error> {
        serde_yaml_ng::to_value(GroupSetup {
            team: form.more.clone(),
            members: form
                .rows
                .iter()
                .filter_map(|row| {
                    Some(Member {
                        creature: row.creature.clone()?,
                        count: row.count,
                        overrides: row.overrides.clone(),
                        extra: row.extra.clone(),
                    })
                })
                .collect(),
            extra: form.extra.clone(),
        })
    }
}

/// The rolled loot of a list, as typed words that hold nothing: they wait in the local draft.
pub const ROLL: &str = "roll";

pub(super) fn unfinished_label(field: &str) -> String {
    if let Some(at) = field
        .strip_prefix("loot line ")
        .and_then(|s| s.parse::<usize>().ok())
    {
        return format!("Loot line {}", at + 1);
    }
    match field {
        "loot" => "Loot, not added".into(),
        "name" => "Display name".into(),
        "effect" => "Other effect".into(),
        "hp" => "Starting HP".into(),
        "temporary_hp" => "Temp HP".into(),
        _ => STATS.iter().find(|s| s.key == field).map_or_else(
            || design::reader::human_label(field),
            |s| s.label.to_owned(),
        ),
    }
}

pub(super) fn is_roll(typed: &str) -> bool {
    typed.rsplit(':').next() == Some(ROLL)
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Doc<M> {
    /// This opening of the note. A reload gets another one, so state on screen does not cross over.
    pub key: Uuid,
    pub id: Uuid,
    pub path: String,
    pub baseline: Option<String>,
    pub source: String,
    now: Form<M>,
    saved: Form<M>,
    #[serde(serialize_with = "words", deserialize_with = "note")]
    pub notes: NoteBody,
    saved_notes: String,
    pub(super) loot_owned: bool,
    loot_before: Option<String>,
    /// What the DM typed that is not a value yet, by `row:field`.
    pub typed: BTreeMap<String, String>,
    /// Field identities travel with this opening and its Undo history.
    #[serde(skip)]
    pub(super) loot_fields: HashMap<String, view::LootFields>,
    #[serde(skip)]
    pub(super) disk: disk::Conflict,
    #[serde(skip)]
    parsed: OnceCell<Result<Entry, String>>,
    /// Whether the notes have a Loot heading, for the notes of that revision.
    #[serde(skip)]
    loot_heading: Cell<Option<(BodyRevision, bool)>>,
}

fn words<S: serde::Serializer>(text: &str, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(text)
}
fn note<'de, D: serde::Deserializer<'de>>(de: D) -> Result<NoteBody, D::Error> {
    String::deserialize(de).map(|words| NoteBody::new(&words))
}

impl<M> std::ops::Deref for Doc<M> {
    type Target = Form<M>;
    fn deref(&self) -> &Form<M> {
        &self.now
    }
}
impl<M> std::ops::DerefMut for Doc<M> {
    fn deref_mut(&mut self) -> &mut Form<M> {
        &mut self.now
    }
}

impl<M: Kind> Doc<M> {
    fn new(id: Uuid, source: String, now: Form<M>, notes: &str) -> Self {
        Self {
            key: Uuid::new_v4(),
            id,
            path: format!("{id}.md"),
            baseline: None,
            source,
            saved: now.clone(),
            now,
            notes: NoteBody::new(notes),
            saved_notes: notes.to_owned(),
            loot_owned: false,
            loot_before: None,
            typed: BTreeMap::new(),
            loot_fields: HashMap::new(),
            disk: Default::default(),
            parsed: Default::default(),
            loot_heading: Default::default(),
        }
    }

    fn from_file(entry: &Entry, text: String) -> Result<Self, String> {
        let mut doc = M::read(entry, text.clone())?;
        doc.path.clone_from(&entry.path);
        doc.baseline = Some(text);
        Ok(doc)
    }

    /// A draft exchange may remove only this opening with these exact inputs.
    pub(super) fn same_draft(&self, other: &Self) -> bool {
        self.key == other.key
            && self.id == other.id
            && self.baseline == other.baseline
            && self.now == other.now
            && self.notes.as_str() == other.notes.as_str()
            && self.typed == other.typed
    }

    pub fn dirty(&self) -> bool {
        self.baseline.is_none() || self.edited(None)
    }

    pub(super) fn edited(&self, synced: Option<&Snapshot>) -> bool {
        self.now != self.saved || self.notes_changed() || self.half_typed(synced).is_some()
    }

    /// A draft keeps all text. The editor and Save see only the fields in use.
    pub(super) fn typed_fields<'a>(
        &'a self,
        synced: Option<&'a Snapshot>,
    ) -> impl Iterator<Item = (&'a str, &'a str)> {
        self.typed.keys().filter_map(move |name| {
            let (key, field) = name.rsplit_once(':')?;
            if matches!(field, "hp" | "temporary_hp")
                && let Some(snapshot) = synced
                && let Some(row) = self.row(key)
            {
                snapshot.starting(row, true)?;
            }
            Some((key, field))
        })
    }

    pub(super) fn half_typed<'a>(
        &'a self,
        synced: Option<&'a Snapshot>,
    ) -> Option<(&'a str, &'a str)> {
        self.typed_fields(synced).find(|(_, field)| *field != ROLL)
    }

    /// What the place of a roll depends on: the file, and the lists that this draft changed.
    /// Then the places: the note's loot list first, then one per row.
    pub(super) fn lists(&mut self) -> (Uuid, Print, Vec<String>, &mut edit::Typed) {
        let mut seen = self.source.clone();
        if self.row_values_changed() || self.loot_changed() {
            seen += &format!("{:?}{:?}", self.now.rows, self.now.loot);
        }
        let mut keys = vec![format!("{}:{ROLL}", self.key)];
        keys.extend(self.now.rows.iter().map(|r| format!("{}:{ROLL}", r.key)));
        let seen = Print::of(seen.as_bytes());
        (self.id, seen, keys, &mut self.typed)
    }

    /// The file as the draft read it.
    pub(super) fn entry(&self) -> Result<&Entry, String> {
        let parse = || Entry::parse(&self.path, &self.source);
        self.parsed
            .get_or_init(parse)
            .as_ref()
            .map_err(Clone::clone)
    }

    pub(super) fn notes_have_loot(&self) -> bool {
        let revision = self.notes.revision();
        let kept = self.loot_heading.get().filter(|(of, _)| *of == revision);
        let (_, found) = kept.unwrap_or_else(|| (revision, loot::has_section(&self.notes)));
        self.loot_heading.set(Some((revision, found)));
        found
    }

    pub fn saved_form(&self) -> &Form<M> {
        &self.saved
    }

    pub fn title(&self) -> &str {
        self.now.name.trim()
    }

    pub fn row(&self, key: &str) -> Option<&Row> {
        self.now.rows.iter().find(|row| row.key == key)
    }

    pub(super) fn owns_input(&self, key: &str) -> bool {
        self.key.to_string() == key || self.row(key).is_some()
    }

    pub(super) fn table(&mut self) -> (&mut Vec<Row>, &mut BTreeMap<String, String>) {
        (&mut self.now.rows, &mut self.typed)
    }

    pub fn typed(&self, row: &str, field: &str) -> Option<&str> {
        self.typed
            .get(&format!("{row}:{field}"))
            .map(String::as_str)
    }

    pub(super) fn text(&self, snapshot: &Snapshot) -> Result<String, String> {
        let mut source = self.source.clone();
        if self.notes_changed() || self.loot_changed() {
            let prose = if !self.loot_owned {
                self.notes.as_str()
            } else if self.loot_changed() {
                &loot::with(&self.notes, &self.now.loot, self.loot_before.as_deref())
            } else {
                &loot::with_original(&self.notes, &list_formats::prose(self.entry()?))
            };
            source = list_formats::with_prose(&source, prose)?;
        }
        // Rewriting an untouched roster would add slots to handwritten rows.
        if self.baseline.is_some() && !self.row_values_changed() && self.now.more == self.saved.more
        {
            if self.now.name != self.saved.name {
                let name = Some(self.now.name.as_str().into());
                return splat::content::formats::patch_model(&source, &[("splat_name", name)]);
            }
            return Ok(source);
        }
        let setup = M::setup(&self.now).map_err(|e| e.to_string())?;
        let text = splat::content::formats::patch_model(
            &source,
            &[
                ("splat_name", Some(self.now.name.as_str().into())),
                (M::FIELD, Some(setup)),
            ],
        )
        .map_err(|why| format!("{}: {why}", self.path))?;
        list_formats::write_resolved(&text, snapshot.catalogue.links())
    }

    fn creatures(entry: &Entry) -> impl Iterator<Item = Option<EntryRef>> {
        entry.fields[M::FIELD][M::ROWS]
            .as_sequence()
            .into_iter()
            .flatten()
            .map(|file| serde_yaml_ng::from_value(file["creature"].clone()).ok())
    }

    pub(super) fn is_saved(&mut self, text: String, snapshot: &Snapshot) {
        self.source.clone_from(&text);
        // Resolving a creature can change its path. Keep the written reference
        // on its row, without replacing editor keys or half-typed fields.
        let parsed = read_entry(&self.path, &text, Some(&snapshot.group_links));
        if let Ok(entry) = &parsed {
            for (row, creature) in self.now.rows.iter_mut().zip(Self::creatures(entry)) {
                row.creature = creature;
            }
        }
        self.parsed = OnceCell::from(parsed);
        self.baseline = Some(text);
        self.saved = self.now.clone();
        self.saved_notes = self.notes.as_str().to_owned();
        self.disk = Default::default();
    }

    /// Meet the file as it is after a restart.
    pub(super) fn resume(&mut self, snapshot: &Snapshot) {
        let Some((path, text)) = snapshot.own_file(self.id) else {
            return;
        };
        if self.baseline.as_ref() == Some(&text) {
            return;
        }
        if self.unfinished(snapshot, false).is_none() && self.text(snapshot).as_ref() == Ok(&text) {
            path.clone_into(&mut self.path);
            self.is_saved(text, snapshot);
        } else if self.baseline.is_none() {
            path.clone_into(&mut self.path);
            self.baseline = Some(self.source.clone());
        }
    }

    pub(super) fn restore_draft(&mut self, files: &disk::Files<'_>) -> Result<(), String> {
        if let Some(baseline) = &self.baseline {
            self.disk
                .observe(files, &mut self.path, baseline, M::WHAT)?;
        }
        Ok(())
    }

    pub(super) fn check_disk(&mut self, files: &disk::Files<'_>) -> Result<(), String> {
        self.disk.check(
            files,
            &mut self.path,
            self.baseline.as_deref(),
            (M::WHAT, &self.now.name),
        )
    }

    /// A readable copy even when the note cannot be written. Keep the uncommitted
    /// inputs separate from the last accepted values, just as the form does.
    fn form_words(&self, snapshot: &Snapshot) -> String {
        let settings =
            splat::content::yaml::words(&self.more).unwrap_or_else(|_| format!("{:?}", self.more));
        let mut copy = format!("Name: {}\nSettings:\n{settings}\n", self.name);
        for (at, row) in self.rows.iter().enumerate() {
            copy += &format!(
                "Row {}: {}\nCount: {}\n",
                at + 1,
                row.base_name(snapshot),
                row.number()
            );
            if !row.side.is_empty() {
                copy += &format!("Side: {}\n", row.side);
            }
            for fields in [&row.initial, &row.overrides, &row.extra] {
                for (key, value) in fields {
                    let Some(key) = key.as_str() else { continue };
                    let label = design::reader::human_label(if key == "side" {
                        "changed_side"
                    } else {
                        key
                    });
                    let words = match value {
                        Value::String(words) => words.clone(),
                        _ => splat::content::yaml::words(value)
                            .unwrap_or_else(|_| format!("{value:?}")),
                    };
                    copy += &format!("{label}: {words}\n");
                }
            }
        }
        for line in &self.loot {
            copy += &format!("Loot: {line}\n");
        }
        copy + &self.unfinished_words() + "\nNotes:\n" + self.notes.as_str()
    }

    fn unfinished_words(&self) -> String {
        let mut copy = String::new();
        for (key, field) in self.typed_fields(None) {
            let Some(words) = self.typed(key, field) else {
                continue;
            };
            let (label, words): (String, String) = match field {
                ROLL => {
                    // The roll itself has no typed words. Its count may have some.
                    let Some(wrong) = serde_json::from_str::<crate::loot_editor::Roll>(words)
                        .ok()
                        .and_then(|roll| roll.wrong)
                    else {
                        continue;
                    };
                    ("Loot rolls".into(), wrong)
                }
                "quantity" => {
                    let count = match crate::loot_editor::quantity(words) {
                        Some(Ok(n)) => n.to_string(),
                        Some(Err(wrong)) => wrong,
                        None => words.to_owned(),
                    };
                    ("Loot quantity".into(), count)
                }
                _ => (unfinished_label(field), words.to_owned()),
            };
            if copy.is_empty() {
                copy.push_str("\nUnfinished fields\n");
            }
            if let Some(at) = edit::index(&self.rows, key) {
                copy += &format!("Row {} · ", at + 1);
            }
            copy += &format!("{label} — {words}\n");
        }
        copy
    }

    pub(super) fn disk_view(
        &self,
        snapshot: &Snapshot,
        fault: impl FnOnce() -> Option<Fault>,
    ) -> Option<DiskView> {
        let mut view = self.disk.view(
            (M::WHAT, &self.now.name),
            || match fault() {
                Some(fault) => Err(fault.words),
                None => self.text(snapshot),
            },
            || self.form_words(snapshot),
        )?;
        if view.differences.is_ok() {
            view.unfinished = self.unfinished_words();
        }
        if view.disk.is_some() && view.differences.is_ok() {
            let changed = [
                (self.now.name != self.saved.name).then_some("name"),
                self.overwrite_takes_rows().then_some(M::ROWS),
                (self.now.more != self.saved.more).then_some("settings"),
                self.notes_changed().then_some("notes"),
                self.loot_changed().then_some("loot"),
            ];
            let changed: Vec<_> = changed.into_iter().flatten().collect();
            view.effect = Some(if changed.is_empty() {
                "Overwrite keeps all parts of this file.".into()
            } else {
                format!(
                    "Overwrite takes the {} from your draft and keeps the rest of the file.",
                    changed.join(", ")
                )
            });
        }
        Some(view)
    }

    fn row_values_changed(&self) -> bool {
        self.now.rows != self.saved.rows
    }

    /// Overwrite takes the rows and their unfinished fields together.
    fn overwrite_takes_rows(&self) -> bool {
        self.row_values_changed()
            || self
                .typed_fields(None)
                .any(|(key, field)| field != ROLL && self.row(key).is_some())
    }

    fn notes_changed(&self) -> bool {
        self.notes.as_str() != self.saved_notes
    }

    fn loot_changed(&self) -> bool {
        self.now.loot != self.saved.loot
    }

    /// A file slot identifies its row across reads. A group member or a slotless
    /// row has only its position. Reuse its editor key only for the same contents.
    fn follow_rows(&mut self, previous: &[Row]) {
        let group = M::WHAT == "group";
        let slots = self
            .source
            .lines()
            .filter_map(|line| list_formats::machine(line, "slot"));
        let slots: HashSet<_> = slots.collect();
        for (at, row) in self.now.rows.iter_mut().enumerate() {
            if !group && (!row.key.starts_with("actor_line_") || slots.contains(&row.key)) {
                continue;
            }
            let old = previous.get(at).filter(|old| !slots.contains(&old.key));
            let new = if group { member_key } else { actor_key };
            row.key = old.map_or_else(new, |old| old.key.clone());
            if old.is_some_and(|old| old != row) {
                row.key = new();
            }
        }
        self.saved.rows.clone_from(&self.now.rows);
    }

    pub(super) fn version(
        &self,
        path: &str,
        text: String,
        links: &content::formats::Readable,
    ) -> Result<Self, String> {
        let entry = read_entry(path, &text, Some(links)).map_err(|why| format!("{path}: {why}"))?;
        if entry.id != self.id || entry.kind != M::FIELD.trim_start_matches("splat_") {
            return Err(format!("{path} holds another note now."));
        }
        Self::from_file(&entry, text)
    }

    /// Read exactly the version on which the next edit will be based. Only the parts
    /// changed in this draft replace the file when the DM confirms Overwrite.
    fn take_source(
        &mut self,
        path: &str,
        text: String,
        links: &content::formats::Readable,
    ) -> Result<(), String> {
        let mut fresh = self.version(path, text, links)?;
        // A list can become prose (also by losing its heading), or the reverse.
        // Refuse before moving any edits out of the draft.
        let lost_list = !self.saved.loot.is_empty()
            && fresh.loot.is_empty()
            && self.saved_notes != fresh.saved_notes;
        let pending = super::edit::half_typed(&self.typed, &self.key.to_string());
        if (self.notes_changed() || self.loot_changed() || pending)
            && self.loot_owned != fresh.loot_owned
            || self.notes_changed() && lost_list
        {
            return Err(format!(
                "{path} changed. Splat cannot safely separate Loot from notes. Copy your draft before using the file."
            ));
        }
        fresh.key = self.key;
        fresh.loot_fields = std::mem::take(&mut self.loot_fields);
        fresh
            .loot_fields
            .values_mut()
            .for_each(view::LootFields::reread);
        if self.overwrite_takes_rows() {
            fresh.now.rows = std::mem::take(&mut self.now.rows);
        } else {
            fresh.follow_rows(&self.now.rows);
            let previous: HashMap<_, _> = self.now.rows.iter().map(|row| (&row.key, row)).collect();
            for row in &fresh.now.rows {
                if let Some(fields) = fresh.loot_fields.get_mut(&row.key) {
                    let before = previous
                        .get(&row.key)
                        .map_or_else(Vec::new, |row| row.loot());
                    fields.replace_lines(&before, &row.loot());
                }
            }
        }
        fresh.now.more.take_edits(&self.saved.more, &self.now.more);
        take_edit(&mut fresh.now.name, &self.saved.name, &self.now.name);
        if self.notes_changed() || self.notes.as_str() == fresh.saved_notes {
            std::mem::swap(&mut fresh.notes, &mut self.notes);
        }
        if self.loot_changed() {
            fresh.now.loot = std::mem::take(&mut self.now.loot);
        } else if let Some(fields) = fresh.loot_fields.get_mut(&self.key.to_string()) {
            fields.replace_lines(&self.now.loot, &fresh.now.loot);
        }
        fresh.typed = std::mem::take(&mut self.typed);
        fresh.disk = std::mem::take(&mut self.disk);
        *self = fresh;
        Ok(())
    }

    pub(super) fn refresh(&mut self, snapshot: &Snapshot) -> Result<(), String> {
        if !self.dirty()
            && self.disk.change.is_none()
            && let Some((path, text)) = snapshot.own_file(self.id)
            && (self.path != path || self.source != text)
        {
            self.take_source(path, text, &snapshot.group_links)?;
        }
        Ok(())
    }

    /// Parse the checked bytes. A second read could bring in a version the DM never saw.
    pub(super) fn take_file(&mut self, files: &disk::Files<'_>) -> Result<Option<Self>, String> {
        let change = self
            .disk
            .confirmed(files, &mut self.path, self.id, M::WHAT)?;
        change
            .text
            .map(|text| self.version(&change.path, text, files.links))
            .transpose()
    }

    pub(super) fn keep_mine(&mut self, files: &disk::Files<'_>) -> Result<(), String> {
        let change = self
            .disk
            .confirmed(files, &mut self.path, self.id, M::WHAT)?;
        if let Some(text) = change.text {
            self.take_source(&change.path, text, files.links)?;
        } else {
            self.path = change.path;
            self.baseline = None;
        }
        self.disk.accept();
        Ok(())
    }

    pub(super) fn change(
        &self,
        campaign: &Campaign,
        text: Option<&str>,
    ) -> Result<crate::file_batch::Change, String> {
        Ok(crate::file_batch::Change::text(
            note_path(&campaign.path, &self.path)?,
            self.baseline.as_deref(),
            text,
        ))
    }
}

fn read_entry(
    path: &str,
    text: &str,
    links: Option<&content::formats::Readable>,
) -> Result<Entry, String> {
    let mut entry = Entry::parse(path, text)?;
    if entry.kind == "encounter_group"
        && let Some(links) = links
    {
        list_formats::resolve(&mut entry, links, "");
    }
    Ok(entry)
}

fn read_note(
    root: &std::path::Path,
    path: &str,
    kind: &str,
    links: Option<&content::formats::Readable>,
) -> Result<(String, Entry), String> {
    let text = fs::read_to_string(note_path(root, path).map_err(|e| format!("{path}: {e}"))?)
        .map_err(|e| splat_content::file_fault::FileFault::read(path, &e).message())?;
    let entry = read_entry(path, &text, links).map_err(|e| format!("{path}: {e}"))?;
    if entry.kind != kind {
        return Err(format!("{path} holds another kind of note."));
    }
    Ok((text, entry))
}

pub(super) fn setup_of<T: serde::de::DeserializeOwned>(
    entry: &Entry,
    field: &str,
) -> Result<T, String> {
    let path = &entry.path;
    let data = entry.fields.get(field).cloned().unwrap_or_default();
    serde_yaml_ng::from_value(data)
        .map_err(|e| format!("{path} needs repair in Library → Made for this campaign: {e}"))
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Encounter {
    #[serde(serialize_with = "parent", deserialize_with = "read_parent")]
    pub doc: Doc<Plan>,
    #[serde(serialize_with = "changed_groups")]
    pub groups: Vec<Doc<Team>>,
    /// Clean cards leave the draft while it is parked. Keep their places, including
    /// those of deleted cards that can still come back with Undo.
    #[serde(default)]
    pub(super) group_order: Vec<Uuid>,
    /// Their files go with the next save.
    pub(super) deleted: Vec<Doc<Team>>,
    #[serde(skip)]
    pub groups_read: bool,
    /// The group that takes the creatures the DM adds.
    pub add_to: Option<Uuid>,
    #[serde(skip)]
    pub group_faults: Vec<String>,
}

// A group or a creature can be the only edit. Read its clean parent from the campaign.
fn parent<S: serde::Serializer>(doc: &Doc<Plan>, s: S) -> Result<S::Ok, S::Error> {
    if doc.dirty() {
        doc.serialize(s)
    } else {
        (doc.id, &doc.path).serialize(s)
    }
}

fn read_parent<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Doc<Plan>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Parent {
        File(Uuid, String),
        Draft(Box<Doc<Plan>>),
    }
    Ok(match Parent::deserialize(d)? {
        Parent::Draft(doc) => *doc,
        Parent::File(id, path) => {
            // A reference has no Markdown. Only a read of its file can open it.
            let mut doc = Doc::of_plan(id, String::new(), &path, Setup::default(), "");
            doc.path = path;
            doc.baseline = Some(String::new());
            doc
        }
    })
}

fn changed_groups<S: serde::Serializer>(groups: &[Doc<Team>], s: S) -> Result<S::Ok, S::Error> {
    s.collect_seq(groups.iter().filter(|g| g.dirty()))
}

impl std::ops::Deref for Encounter {
    type Target = Doc<Plan>;
    fn deref(&self) -> &Doc<Plan> {
        &self.doc
    }
}
impl std::ops::DerefMut for Encounter {
    fn deref_mut(&mut self) -> &mut Doc<Plan> {
        &mut self.doc
    }
}

impl Doc<Plan> {
    fn of_plan(id: Uuid, source: String, name: &str, setup: Setup, prose: &str) -> Self {
        let (notes, lines, owned) = notes_and_loot(prose);
        let form = Form {
            name: name.into(),
            rows: setup.roster,
            more: setup.plan,
            loot: lines,
            extra: setup.extra,
        };
        let mut doc = Doc::new(id, source, form, &notes);
        doc.loot_owned = owned;
        doc.loot_before = loot::heading_after(prose);
        doc
    }
}

impl Encounter {
    pub(super) fn with_doc(doc: Doc<Plan>) -> Self {
        Self {
            groups: Vec::new(),
            group_order: Vec::new(),
            deleted: Vec::new(),
            groups_read: doc.baseline.is_none(),
            doc,
            add_to: None,
            group_faults: Vec::new(),
        }
    }

    pub(super) fn new() -> Self {
        let id = Uuid::new_v4();
        let source = format!(
            "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: encounter\nsplat_name: New encounter\n---\n\n## Roster\n\n| Side | Count | Creature | Name | Changes | Note |\n| --- | --- | --- | --- | --- | --- |\n"
        );
        Self::with_doc(Doc::of_plan(
            id,
            source,
            "New encounter",
            Setup::default(),
            "",
        ))
    }

    /// A new encounter with the party in its roster.
    pub(super) fn for_party(snapshot: &Snapshot) -> Self {
        let mut draft = Self::new();
        let party = snapshot.party();
        let rows = party.map(|creature| Row::slot(creature.id, "party"));
        draft.rows.extend(rows);
        draft.doc.saved.rows.clone_from(&draft.doc.now.rows);
        draft
    }

    pub(super) fn open(root: &std::path::Path, path: &str) -> Result<Self, String> {
        let (text, entry) = read_note(root, path, "encounter", None)?;
        Doc::from_file(&entry, text).map(Self::with_doc)
    }

    pub fn loot_owned(&self) -> bool {
        self.doc.loot_owned
    }

    /// A new encounter where the DM made nothing but the name.
    pub(super) fn only_named(&self) -> bool {
        let party = |row: &Row| row_count::is_party(row.side_now(""));
        self.baseline.is_none()
            && self.groups.is_empty()
            && self.rows.iter().all(party)
            && self.loot.is_empty()
            && self.notes.as_str().trim().is_empty()
            && self.typed.is_empty()
    }

    pub(super) fn dirty(&self, snapshot: Option<&Snapshot>) -> bool {
        self.baseline.is_none() || self.edited(snapshot)
    }

    pub(super) fn edited(&self, snapshot: Option<&Snapshot>) -> bool {
        self.doc.edited(snapshot.filter(|_| self.more.combat_sync))
            || self.groups.iter().any(Doc::dirty)
            || self.deleted.iter().any(|group| group.baseline.is_some())
    }

    pub(super) fn restore_order(&mut self, id: Uuid, prior: &[Uuid]) {
        // A reopened editor can be missing several deleted cards. Restore
        // all their places, even when the DM takes the Undos out of order.
        if !prior.is_empty() && !self.group_order.contains(&id) {
            let known: HashSet<_> = prior.iter().copied().collect();
            self.group_order.retain(|id| !known.contains(id));
            self.group_order.splice(..0, prior.iter().copied());
        }
    }

    pub(super) fn restore_card(&mut self, group: Doc<Team>, prior: &[Uuid]) {
        self.restore_order(group.id, prior);
        self.groups.push(group);
        self.order_groups();
    }

    /// The order of the cards belongs to the editor. Files found since come last.
    pub(super) fn order_groups(&mut self) {
        let places: HashMap<_, _> = self.group_order.iter().copied().zip(0..).collect();
        self.groups
            .sort_by_key(|group| places.get(&group.id).copied().unwrap_or(usize::MAX));
        self.group_order.extend(
            self.groups
                .iter()
                .map(|group| group.id)
                .filter(|id| !places.contains_key(id)),
        );
    }

    pub(super) fn read_groups(
        &mut self,
        root: &std::path::Path,
        snapshot: &Snapshot,
        waiting: &BTreeMap<Uuid, Open>,
        history: &mut BTreeMap<Uuid, Open>,
        acts: &mut Acts<Encounters>,
    ) {
        self.groups_read = true;
        let held: HashSet<_> = self
            .groups
            .iter()
            .chain(&self.deleted)
            .map(|g| g.id)
            .collect();
        let elsewhere: HashSet<_> = waiting.values().flat_map(Open::owned_edits).collect();
        for group in snapshot.groups.of(Some(self.id)).filter(|g| {
            !held.contains(&g.id) && !waiting.contains_key(&g.id) && !elsewhere.contains(&g.id)
        }) {
            match Doc::open_group(root, &group.path, Some(snapshot)) {
                Ok(mut draft) if draft.id == group.id && draft.belongs_to(self.id) => {
                    // Keep the opening and its steps when a group becomes a card.
                    // The words come from the file we just read.
                    if let Some(mut prior) = history.remove(&draft.id)
                        && let Some(card) = prior.group
                    {
                        draft.key = card.key;
                        draft.follow_rows(&card.rows);
                        prior.row_acts.move_owner(card.key, acts);
                    }
                    self.groups.push(draft);
                }
                Ok(_) => self.group_faults.push(format!(
                    "{} changed since the list was read. Reload the list to see its group.",
                    group.path
                )),
                Err(error) => self.group_faults.push(error),
            }
        }
        self.order_groups();
    }

    pub fn target(&self) -> Option<&Doc<Team>> {
        let id = self.add_to?;
        self.groups.iter().find(|group| group.id == id)
    }
}

/// A name for a list or a message, which has no field to show that it is empty.
pub fn shown_name(name: &str) -> &str {
    match name.trim() {
        "" => "Untitled",
        name => name,
    }
}

pub(super) fn notes_and_loot(prose: &str) -> (String, Vec<String>, bool) {
    let rest = loot::without(prose);
    if loot::only_items(prose) && !loot::has_section(&rest) {
        (rest, loot::items(prose), true)
    } else {
        (prose.to_owned(), Vec::new(), false)
    }
}

impl Doc<Team> {
    /// Only notes may differ when resuming a card's live row history.
    pub(super) fn resume_card(&mut self, card: &Self) -> bool {
        if self.baseline != card.baseline
            || self.now != self.saved
            || !self.typed.is_empty()
            || card.dirty()
        {
            return false;
        }
        self.key = card.key;
        self.follow_rows(&card.rows);
        true
    }

    fn of_group(id: Uuid, source: String, name: &str, setup: GroupSetup, notes: &str) -> Self {
        let rows = setup.members.into_iter().map(Member::row).collect();
        let form = Form {
            name: name.into(),
            rows,
            more: setup.team,
            loot: Vec::new(),
            extra: setup.extra,
        };
        Self::new(id, source, form, notes)
    }

    pub(super) fn new_group(name: &str, encounter: Option<Uuid>) -> Self {
        let id = crate::hermetic::new_uuid();
        let source = format!(
            "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: encounter_group\nsplat_name: New group\nsplat_side: enemies\n---\n\n## Members\n\n| Count | Creature | Name | Changes | Note |\n| --- | --- | --- | --- | --- |\n"
        );
        let setup = GroupSetup {
            team: Team {
                side: "enemies".into(),
                sides: Sides::default(),
                encounter: encounter.map(EntryRef::id),
            },
            members: Vec::new(),
            extra: Mapping::new(),
        };
        Self::of_group(id, source, name, setup, "")
    }

    pub(super) fn open_group(
        root: &std::path::Path,
        path: &str,
        snapshot: Option<&Snapshot>,
    ) -> Result<Self, String> {
        let (text, entry) = read_note(
            root,
            path,
            "encounter_group",
            snapshot.map(|s| &s.group_links),
        )?;
        if let Some(snapshot) = snapshot {
            let folder = snapshot.catalogue.campaign_files.as_ref();
            if folder
                .and_then(|folder| folder.note(path))
                .is_some_and(|listed| listed.id != entry.id)
            {
                return Err(format!(
                    "{path} now holds a different group. Reload the list."
                ));
            }
        }
        Self::from_file(&entry, text)
    }

    /// The members the table does not hold, because their line does not parse.
    pub fn unread(&self) -> Vec<list_formats::UnreadGroupMember> {
        match self.entry() {
            Ok(entry) if !entry.flags.is_empty() => {
                list_formats::unread_group_members(&self.source, &entry.flags)
            }
            _ => Vec::new(),
        }
    }

    /// The line of each member in the file, while the table still is as saved.
    pub fn lines(&self) -> Vec<usize> {
        if self.row_values_changed() {
            return Vec::new();
        }
        self.entry().map_or_else(
            |_| Vec::new(),
            |entry| list_formats::group_member_lines(&self.source, &entry.flags),
        )
    }

    pub fn owner(&self) -> Option<Uuid> {
        self.more.encounter.as_ref()?.id
    }

    pub(super) fn belongs_to(&self, encounter: Uuid) -> bool {
        self.owner() == Some(encounter)
    }

    pub(super) fn for_any(&self) -> bool {
        self.more.encounter.is_none()
    }
}
