//! Party members: copies of D&D Beyond sheets, and notes that the DM makes by hand.
//!
//! A by-hand note is directly in `Characters`. It has the fields of a linked copy where they
//! apply, `splat_party` (`guest`), and no `splat_external`.
use crate::content::{self, Entry, formats};
use crate::design::memo::{Changed, Revised, Revision};
use crate::design::{Acts, Save};
use serde_yaml_ng::{Mapping, Value};
use splat_campaign::file_batch::{NoteDeletion, Print, Refusal, holds, write};
use splat_content::combat::exhaustion_says_more;
use splat_content::content::overrides::{condition_names, one_condition};
use splat_content::recovery;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use uuid::Uuid;
#[path = "yaml_edit.rs"]
mod yaml_edit;

pub const FOLDER: &str = "Characters";
pub const SAVE_OR_DISCARD: &str = "Save or discard this character first.";
const NEW_DRAFT: &str = "new";
const KEEP_OR_LOAD: &str = "Choose Keep my edits or Load the file first.";
const KEEP_OR_DISCARD: &str = "Choose Keep my edits or Discard my edits first.";
const FIX_OR_DISCARD: &str = "Fix the file or choose Discard my edits first.";
const NAME_TAKEN: &str = "Another note in Characters has this name. Change the name to save.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Linked { character_id: String },
    ByHand { guest: bool },
}

pub fn source(entry: &Entry, linked_campaign: Option<&str>) -> Option<Source> {
    if entry.kind != "creature" {
        return None;
    }
    let Some(external) = entry.fields.get("splat_external") else {
        let member = in_folder(Path::new(&entry.path)) && read_entry(entry).is_ok();
        return member.then(|| Source::ByHand {
            guest: Form::of(entry).guest,
        });
    };
    let text = |key: &str| external.get(key).and_then(Value::as_str);
    let linked = text("provider") == Some("dndbeyond")
        && linked_campaign.is_some_and(|id| text("campaign_id") == Some(id));
    linked.then(|| Source::Linked {
        character_id: text("character_id").unwrap_or_default().to_owned(),
    })
}

fn in_folder(path: &Path) -> bool {
    path.parent() == Some(Path::new(FOLDER))
}

pub fn looks_like_member(path: &Path, text: &str) -> bool {
    text.contains("splat_character")
        && (text.contains("dndbeyond") || (in_folder(path) && text.contains("splat_party")))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub name: String,
    pub level: Option<u64>,
    pub class: String,
    pub armor_class: Option<i64>,
    pub max_hp: Option<i64>,
    pub initiative: Option<i64>,
    pub perception: Option<i64>,
    pub insight: Option<i64>,
    pub investigation: Option<i64>,
    pub conditions: Vec<String>,
}

fn read_entry(entry: &Entry) -> Result<Facts, String> {
    let party = entry.fields.get("splat_party").and_then(Value::as_mapping);
    let party = party.ok_or("The party mark must hold guest: true or guest: false.")?;
    if party.get("guest").is_some_and(|guest| !guest.is_bool()) {
        return Err("Guest must be true or false.".into());
    }
    Form::of(entry).check().map_err(|(_, words)| words)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Form {
    pub name: String,
    pub level: String,
    pub class: String,
    pub armor_class: String,
    pub max_hp: String,
    pub initiative: String,
    pub perception: String,
    pub insight: String,
    pub investigation: String,
    pub guest: bool,
    /// Their names, in the order of the note. A fight starts with them.
    pub conditions: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Name,
    Level,
    Class,
    ArmorClass,
    MaxHp,
    Initiative,
    Perception,
    Insight,
    Investigation,
}

/// Each field's label, its key in `splat_stats` and its limits. A number outside its limits is a
/// slip, in the form and in a note.
type Row = (Field, &'static str, &'static str, RangeInclusive<i64>);
const FIELDS: [Row; 9] = [
    (Field::Name, "Name", "", 0..=0),
    (Field::Level, "Level", "", 1..=20),
    (Field::Class, "Class", "", 0..=0),
    (Field::ArmorClass, "Armor class", "armor_class", 1..=50),
    (Field::MaxHp, "Maximum HP", "max_hp", 1..=9_999),
    (
        Field::Initiative,
        "Initiative modifier",
        "initiative",
        -20..=20,
    ),
    (
        Field::Perception,
        "Passive perception",
        "passive_perception",
        1..=50,
    ),
    (Field::Insight, "Passive insight", "passive_insight", 1..=50),
    (
        Field::Investigation,
        "Passive investigation",
        "passive_investigation",
        1..=50,
    ),
];

impl Field {
    pub fn label(self) -> &'static str {
        FIELDS[self as usize].1
    }
}

impl Form {
    pub fn of(entry: &Entry) -> Self {
        let raw = |value: Option<&Value>| match value {
            Some(Value::Number(n)) => n.to_string(),
            Some(Value::String(words)) => words.clone(),
            Some(Value::Bool(b)) => b.to_string(),
            _ => String::new(),
        };
        let sheet = entry.fields.get("splat_character");
        let names = classes(entry).iter();
        let names = names.filter_map(|class| class.get("name")?.as_str());
        let party = entry.fields.get("splat_party");
        let mut form = Self {
            name: entry.name.clone(),
            level: raw(sheet.and_then(|sheet| sheet.get("level"))),
            class: names.collect::<Vec<_>>().join(" / "),
            guest: party.is_some_and(|party| party["guest"] == true),
            conditions: conditions(entry).map_or_else(Vec::new, condition_names),
            ..Self::default()
        };
        for (field, _, key, _) in FIELDS.iter().filter(|row| !row.2.is_empty()) {
            use splat_content::content::stat_blocks::stat_value;
            *form.words(*field) = raw(stat_value(&entry.fields, key));
        }
        if let Some(n) = crate::design::parse_signed(&form.initiative) {
            form.initiative = format!("{n:+}");
        }
        form
    }

    fn words(&mut self, field: Field) -> &mut String {
        match field {
            Field::Name => &mut self.name,
            Field::Level => &mut self.level,
            Field::Class => &mut self.class,
            Field::ArmorClass => &mut self.armor_class,
            Field::MaxHp => &mut self.max_hp,
            Field::Initiative => &mut self.initiative,
            Field::Perception => &mut self.perception,
            Field::Insight => &mut self.insight,
            Field::Investigation => &mut self.investigation,
        }
    }

    pub fn value(&self, field: Field) -> String {
        self.clone().words(field).clone()
    }

    fn number(&self, field: Field) -> Result<Option<i64>, (Field, String)> {
        let typed = self.value(field);
        let (_, label, _, limits) = &FIELDS[field as usize];
        if typed.trim().is_empty() {
            return match field {
                Field::ArmorClass | Field::MaxHp | Field::Level => {
                    Err((field, self.still_needed()))
                }
                _ => Ok(None),
            };
        }
        let number = crate::design::parse_signed(&typed).filter(|n| limits.contains(n));
        number.map(Some).ok_or_else(|| {
            let low = crate::design::whole(*limits.start());
            let high = crate::design::grouped_number(limits.end().unsigned_abs() as usize);
            let words = format!("{label} must be a whole number from {low} to {high}.");
            (field, words)
        })
    }

    /// Every value that is missing, so that one Save names them all.
    fn still_needed(&self) -> String {
        let needed = [Field::Name, Field::Level, Field::ArmorClass, Field::MaxHp];
        let missing = needed
            .into_iter()
            .filter(|field| self.value(*field).trim().is_empty());
        let names = missing.map(|field| in_a_sentence(field.label()));
        format!("Still needed: {}.", names.collect::<Vec<_>>().join(", "))
    }

    fn misses_a_value(&self) -> bool {
        let empty = |(field, _): (Field, String)| self.value(field).trim().is_empty();
        self.check().is_err_and(empty)
    }

    pub fn check(&self) -> Result<Facts, (Field, String)> {
        if self.name.trim().is_empty() {
            return Err((Field::Name, self.still_needed()));
        }
        Ok(Facts {
            name: self.name.trim().to_owned(),
            level: self.number(Field::Level)?.map(i64::unsigned_abs),
            class: self.class.trim().to_owned(),
            armor_class: self.number(Field::ArmorClass)?,
            max_hp: self.number(Field::MaxHp)?,
            initiative: self.number(Field::Initiative)?,
            perception: self.number(Field::Perception)?,
            insight: self.number(Field::Insight)?,
            investigation: self.number(Field::Investigation)?,
            conditions: self.conditions.clone(),
        })
    }
}

fn in_a_sentence(label: &str) -> String {
    format!("{}{}", label[..1].to_lowercase(), &label[1..])
}

fn map<const N: usize>(fields: [(&str, Value); N]) -> Value {
    let fields = fields.into_iter().map(|(key, value)| (key.into(), value));
    Value::Mapping(fields.collect())
}

impl Facts {
    fn level(&self) -> Value {
        self.level.unwrap_or(1).into()
    }

    fn classes(&self) -> Value {
        if self.class.is_empty() {
            return Value::Sequence(Vec::new());
        }
        let name = self.class.as_str().into();
        Value::Sequence(vec![map([("name", name), ("level", self.level())])])
    }
}

pub fn new_note(form: &Form) -> Result<(String, String), String> {
    let facts = form.check().map_err(|(_, words)| words)?;
    let empty = || map([]);
    let list = || Value::Sequence(Vec::new());
    let sheet = map([
        ("level", facts.level()),
        ("species", "".into()),
        ("classes", facts.classes()),
        ("checks", list()),
        ("senses", list()),
        ("defenses", empty()),
        ("casting", empty()),
        ("attacks", empty()),
        ("features", empty()),
        ("spells", empty()),
    ]);
    let stats = FIELDS.iter().filter(|row| !row.2.is_empty());
    let stats = stats.filter_map(|(field, _, key, ..)| {
        let value = form.number(*field).ok()??;
        Some(((*key).into(), map([("value", value.into())])))
    });
    let note = map([
        ("splat_id", Uuid::new_v4().to_string().into()),
        ("splat_kind", "creature".into()),
        ("splat_creature", empty()),
        ("splat_name", facts.name.as_str().into()),
        ("splat_character", sheet),
        ("splat_stats", Value::Mapping(stats.collect())),
        ("splat_party", map([("guest", form.guest.into())])),
    ]);
    let path = character_path(&facts.name);
    let Value::Mapping(mut note) = note else {
        unreachable!("a map of fields")
    };
    if !facts.conditions.is_empty() {
        let initial = map([("conditions", facts.conditions.into())]);
        note.insert("splat_initial".into(), initial);
    }
    let text = formats::write(&path, &note, "")?;
    Ok((path, text))
}

fn character_path(name: &str) -> String {
    let file = splat_character::character::character_filename(name);
    format!("{FOLDER}/{file}")
}

fn classes(entry: &Entry) -> &[Value] {
    let sheet = entry.fields.get("splat_character");
    let classes = sheet.and_then(|sheet| sheet.get("classes")?.as_sequence());
    classes.map_or(&[], Vec::as_slice)
}

fn conditions(entry: &Entry) -> Option<&Value> {
    entry.fields.get("splat_initial")?.get("conditions")
}

fn locked(entry: &Entry) -> Option<String> {
    let count = classes(entry).len();
    (count > 1).then(|| {
        let name = &entry.name;
        format!("{name} has {count} classes. Edit them in the note.")
    })
}

/// The member's note with the values that the DM changed from `saved` to `form`. Every other
/// byte stays, or the reason comes back.
fn edited_note(baseline: &str, saved: &Form, form: &Form) -> Result<String, String> {
    let text = splat_content::normalise_line_endings(baseline.trim_start_matches('\u{feff}'));
    let facts = form.check().map_err(|(_, words)| words)?;
    let original = Entry::parse("note.md", &text)?;
    let changed = |field| saved.value(field).trim() != form.value(field).trim();
    let mut changes: Vec<yaml_edit::Change> = Vec::new();
    if changed(Field::Name) {
        let name = Some(facts.name.as_str().into());
        changes.push((Field::Name.label(), vec!["splat_name"], name));
    }
    if (changed(Field::Class) || changed(Field::Level))
        && let Some(reason) = locked(&original)
    {
        return Err(reason);
    }
    // What the form removes whole has only the keys that the form shows.
    let removes = |field: Field, held: &[Value], shown: &[&str]| {
        let mut keys = held
            .iter()
            .filter_map(Value::as_mapping)
            .flat_map(Mapping::keys);
        let more = keys.any(|key| !shown.iter().any(|shown| key == *shown));
        let (what, name) = (in_a_sentence(field.label()), &original.name);
        (!more)
            .then_some(())
            .ok_or_else(|| format!("The {what} of {name} has more details. Remove it in the note."))
    };
    if changed(Field::Class) && facts.class.is_empty() {
        removes(Field::Class, classes(&original), &["name", "level"])?;
    }
    let one_class = classes(&original).len() == 1;
    if changed(Field::Level) {
        let level = Field::Level.label();
        let path = vec!["splat_character", "level"];
        changes.push((level, path, Some(facts.level())));
        if one_class {
            let path = vec!["splat_character", "classes", "0", "level"];
            changes.push((level, path, Some(facts.level())));
        }
    }
    if changed(Field::Class) {
        let (path, class) = if one_class && !facts.class.is_empty() {
            let path = vec!["splat_character", "classes", "0", "name"];
            (path, facts.class.as_str().into())
        } else {
            (vec!["splat_character", "classes"], facts.classes())
        };
        changes.push((Field::Class.label(), path, Some(class)));
    }
    let stats = original.fields.get("splat_stats");
    for (field, label, key, ..) in &FIELDS {
        if !key.is_empty() && changed(*field) {
            changes.push(match form.number(*field).ok().flatten() {
                Some(n) => (*label, vec!["splat_stats", key, "value"], Some(n.into())),
                None => {
                    let held = stats.and_then(|stats| stats.get(key));
                    removes(*field, held.map_or(&[], std::slice::from_ref), &["value"])?;
                    (*label, vec!["splat_stats", key], None)
                }
            });
        }
    }
    if saved.guest != form.guest {
        let path = vec!["splat_party", "guest"];
        changes.push(("Guest mark", path, Some(form.guest.into())));
    }
    if saved.conditions != form.conditions {
        let list = conditions(&original).filter(|list| !list.is_null());
        let rows = list.map(Value::as_sequence);
        let names =
            |rows: Option<&Vec<Value>>| rows.is_some_and(|r| r.iter().all(Value::is_string));
        if !rows.is_none_or(names) {
            let name = &original.name;
            return Err(format!(
                "The conditions of {name} are not a list of names. Edit them in the note."
            ));
        }
        let gone = |row: &String| !form.conditions.contains(row);
        let rows = list.map_or_else(Vec::new, condition_names);
        if rows
            .iter()
            .any(|row| gone(row) && exhaustion_says_more(row))
        {
            let name = &original.name;
            return Err(format!(
                "The conditions of {name} have more details. Change them in the note."
            ));
        }
        let names = facts.conditions.clone().into();
        let path = vec!["splat_initial", "conditions"];
        changes.push(("Conditions", path, Some(names)));
    }
    if changes.is_empty() {
        return Ok(baseline.to_owned());
    }
    yaml_edit::patch(&text, &original, &changes)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub id: Uuid,
    pub form: Form,
    pub path: String,
    /// The file's own bytes: a save replaces the file only while it holds them.
    pub text: String,
    pub facts: Facts,
    pub portrait: Option<PathBuf>,
    locked: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub path: String,
    pub reason: String,
    copy_of: Option<Uuid>,
}

impl Fault {
    pub fn is_folder(&self) -> bool {
        self.path == FOLDER
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Read {
    members: Vec<Member>,
    faults: Vec<Fault>,
}

fn read_member(path: &str, text: String) -> Result<Member, String> {
    let entry = Entry::read(path, &text).map_err(|error| {
        let known = error.known.as_deref();
        let known = known.filter(|entry| entry.fields.contains_key("splat_character"));
        let reason = known.and_then(|entry| read_entry(entry).err());
        reason.unwrap_or_else(|| format!("Splat cannot read this character: {}", error.message))
    })?;
    if entry.kind != "creature"
        || entry.fields.contains_key("splat_external")
        || !entry.fields.contains_key("splat_character")
    {
        return Err("This note has a party mark but no character sheet.".into());
    }
    let form = Form::of(&entry);
    Ok(Member {
        id: entry.id,
        path: path.to_owned(),
        facts: read_entry(&entry)?,
        locked: locked(&entry),
        form,
        text,
        portrait: None,
    })
}

fn read(root: &Path, owner: Uuid) -> Read {
    let mut read = Read::default();
    let mut fault = |path, reason, copy_of| {
        read.faults.push(Fault {
            path,
            reason,
            copy_of,
        });
    };
    // A sync can leave a known campaign file empty or change the root.
    let owners = content::campaign_ancestors(root, owner, Path::new(FOLDER).ancestors());
    let owners = match owners.and_then(|owners| {
        owners.check_destination(FOLDER)?;
        Ok(owners)
    }) {
        Ok(owners) => owners,
        Err(reason) => {
            fault(FOLDER.into(), reason, None);
            return read;
        }
    };
    let listing = std::fs::read_dir(root.join(FOLDER)).into_iter().flatten();
    let mut paths: Vec<PathBuf> = listing
        .filter_map(|item| Some(item.ok()?.path()))
        .filter(|path| content::is_note_file(path) && path.is_file())
        .collect();
    paths.sort();
    let mut copies = BTreeMap::<Uuid, Vec<Member>>::new();
    for path in paths {
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        let relative = format!("{FOLDER}/{file}");
        if owners.contains(&relative) {
            continue;
        }
        match std::fs::read_to_string(&path) {
            Ok(text) if !text.contains("splat_party") => {}
            Ok(text) => match read_member(&relative, text) {
                Ok(member) => copies.entry(member.id).or_default().push(member),
                Err(reason) => fault(relative, reason, None),
            },
            Err(error) => {
                let words = splat_content::file_fault::FileFault::read(&relative, &error);
                fault(relative, words.headline_naming("this file"), None);
            }
        }
    }
    // A sync conflict can leave two notes with one id. Neither is the member.
    for (id, mut copies) in copies {
        if copies.len() == 1 {
            read.members.append(&mut copies);
            continue;
        }
        for copy in copies {
            let name = &copy.facts.name;
            let words = format!("Two notes hold {name}. Keep one and delete the other.");
            fault(copy.path, words, Some(id));
        }
    }
    let by_name = |member: &Member| (member.facts.name.to_lowercase(), member.id);
    read.members.sort_by_key(by_name);
    read
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Draft {
    pub of: Option<(Uuid, String, String)>,
    /// The DM chose to save the character again after its note went away.
    gone: bool,
    pub saved: Form,
    pub form: Form,
    pub locked: Option<String>,
    #[serde(skip)]
    pub error: Option<String>,
    #[serde(skip)]
    written: bool,
    /// The DM asked to save it while a value was missing.
    #[serde(skip)]
    tried: bool,
}

impl Draft {
    fn of_new() -> Self {
        let form = Form {
            level: "1".into(),
            ..Form::default()
        };
        Self {
            saved: form.clone(),
            form,
            ..Self::default()
        }
    }

    pub fn id(&self) -> Option<Uuid> {
        self.of.as_ref().map(|(id, ..)| *id)
    }

    pub fn dirty(&self) -> bool {
        self.form != self.saved
    }

    /// The name in the form, as typed.
    fn typed_name(&self) -> &str {
        match self.form.name.trim() {
            "" => NEW_CHARACTER,
            name => name,
        }
    }

    /// The name of the saved member, or of the new character so far.
    pub fn title(&self) -> &str {
        match self.of {
            Some(_) => &self.saved.name,
            None => self.typed_name(),
        }
    }

    pub fn key(&self) -> String {
        self.id()
            .map_or_else(|| NEW_DRAFT.to_owned(), |id| id.to_string())
    }
}

/// The note of a draft now, next to the note as the draft read it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OnDisk<'a> {
    Same,
    Changed(&'a Form),
    Gone,
    Unreadable(&'a str),
}

pub const NEW_CHARACTER: &str = "New character";

#[derive(Default)]
pub struct ByHand {
    draft_editor: recovery::Editor,
    /// A new character put aside with Escape. The open member can have edits of its own.
    held: Option<Draft>,
    root: Option<(Uuid, PathBuf)>,
    read: Revised<Read>,
    pub form: Option<Draft>,
    /// The member whose form a new character replaced. Cancel opens it again.
    back: Option<Uuid>,
    /// The member that the form of a new character saved, while that form stays.
    made: Option<Uuid>,
    /// The member whose form the DM changed, saved or got back, until the party writes the choice.
    pub(crate) chosen: Option<Uuid>,
    pub acts: Acts<ByHand>,
    portraits_for: Option<(Option<u64>, Revision)>,
    /// The notes that came, went or changed since the last [`ByHand::take_changed`].
    changed: BTreeSet<String>,
}

impl ByHand {
    /// Keep the unsaved form through a close. A Save can reach the disk just before the last
    /// checkpoint: that note opens clean.
    pub(crate) fn recover(&mut self, drafts: &mut recovery::Drafts) {
        if self.root.as_ref().map(|(id, _)| *id) != drafts.campaign() || self.root.is_none() {
            return;
        }
        let kind = recovery::Kind::PARTY_CHARACTER;
        let (checkpoint, saved) = drafts.claim::<Draft>(&self.draft_editor, kind);
        if let Some(draft) = saved.filter(|_| !self.dirty()) {
            let facts = draft.form.check().ok();
            let is_note = |member: &&Member| match (draft.id(), &facts) {
                (_, None) => false,
                (Some(id), Some(_)) => member.id == id,
                (None, Some(facts)) => member.path == character_path(&facts.name),
            };
            let written = (self.members().iter().find(is_note))
                .filter(|m| Some(&m.facts) == facts.as_ref() && m.form.guest == draft.form.guest);
            if let Some(id) = written.map(|member| member.id) {
                self.open(id);
            } else {
                self.form = Some(draft);
            }
        }
        checkpoint.changes(drafts, self.dirty(), || &self.form);
        let (checkpoint, held) =
            drafts.claim::<Draft>(&self.draft_editor, recovery::Kind::PARTY_HELD);
        if self.held.is_none() {
            self.held = held;
        }
        checkpoint.changes(drafts, self.held.is_some(), || &self.held);
    }

    pub fn sync(&mut self, campaign: Option<(Uuid, PathBuf)>) {
        if campaign != self.root {
            self.acts.campaign(campaign.as_ref().map(|(id, _)| *id));
            self.root = campaign;
            self.held = None;
            self.back = None;
            self.made = None;
            self.form = None;
            self.reload();
            self.changed.clear();
        }
        let open = self.form.as_ref().map(Draft::key);
        self.acts.open(open.unwrap_or_default());
    }

    pub fn reload(&mut self) {
        let root = self.root.as_ref();
        let mut read = root.map_or_else(Read::default, |(owner, root)| read(root, *owner));
        for member in &mut read.members {
            let old = self.member(member.id).filter(|old| old.text == member.text);
            member.portrait = old.and_then(|old| old.portrait.clone());
        }
        let notes = |read: &Read| -> BTreeSet<_> {
            let notes = read.members.iter();
            notes.map(|m| (m.path.clone(), m.text.clone())).collect()
        };
        let changed = &notes(&self.read) ^ &notes(&read);
        self.changed
            .extend(changed.into_iter().map(|(path, _)| path));
        self.read.set(read);
        self.refresh_reminders();
        if let Some(draft) = self.form.as_ref().filter(|draft| !draft.dirty())
            && self.on_disk(draft) != OnDisk::Same
            && let Some(id) = draft.id()
        {
            self.open(id);
        }
    }

    /// For the other readers of the campaign's notes.
    pub fn take_changed(&mut self) -> BTreeSet<String> {
        std::mem::take(&mut self.changed)
    }

    pub fn dirty(&self) -> bool {
        self.form.as_ref().is_some_and(Draft::dirty)
    }

    /// The note of the unsaved form: its ID, its file and its text as the form read it.
    pub fn unsaved_note(&self) -> Option<&(Uuid, String, String)> {
        let draft = self.form.as_ref().filter(|draft| draft.dirty())?;
        draft.of.as_ref()
    }

    /// The name in the open form, as typed.
    pub fn shown_name(&self) -> &str {
        self.form.as_ref().map_or(NEW_CHARACTER, Draft::typed_name)
    }

    pub fn dirty_for(&self, id: Uuid) -> bool {
        self.dirty() && self.form.as_ref().and_then(Draft::id) == Some(id)
    }

    fn before_leaving(&self) -> Option<&'static str> {
        let draft = self.form.as_ref().filter(|draft| draft.dirty())?;
        Some(match self.on_disk(draft) {
            OnDisk::Same => SAVE_OR_DISCARD,
            OnDisk::Changed(_) => KEEP_OR_LOAD,
            OnDisk::Gone => KEEP_OR_DISCARD,
            OnDisk::Unreadable(_) => FIX_OR_DISCARD,
        })
    }

    pub fn delete_blocker(&self, id: Uuid) -> Option<&'static str> {
        self.form.as_ref().filter(|draft| draft.id() == Some(id))?;
        self.before_leaving()
    }

    fn restore_blocker(key: &str, open: Option<&'static str>, held: bool) -> Option<&'static str> {
        open.or((key == NEW_DRAFT && held).then_some(SAVE_OR_DISCARD))
    }

    fn refresh_reminders(&mut self) {
        let now = self.before_leaving();
        // The warning on the form replaces the earlier reminder to save.
        if now != Some(SAVE_OR_DISCARD) && self.acts.refusal() == Some(SAVE_OR_DISCARD) {
            self.acts.take_refusal();
        }
        // A refused Undo keeps its button. Only the reason changes until this draft is safe.
        let held = self.held.is_some();
        self.acts.recheck_refusals(
            &[
                SAVE_OR_DISCARD,
                KEEP_OR_LOAD,
                KEEP_OR_DISCARD,
                FIX_OR_DISCARD,
            ],
            |key| Self::restore_blocker(key, now, held),
        );
    }

    pub fn members(&self) -> &[Member] {
        &self.read.members
    }

    pub fn faults(&self) -> &[Fault] {
        &self.read.faults
    }

    fn folder_problem(&self) -> Option<&str> {
        self.faults()
            .iter()
            .find(|fault| fault.is_folder())
            .map(|fault| fault.reason.as_str())
    }

    pub fn revision(&self) -> Revision {
        self.read.revision()
    }

    pub fn member(&self, id: Uuid) -> Option<&Member> {
        self.members().iter().find(|member| member.id == id)
    }

    pub fn on_disk(&self, draft: &Draft) -> OnDisk<'_> {
        let Some((id, path, text)) = &draft.of else {
            return OnDisk::Same;
        };
        if let Some(reason) = self.folder_problem() {
            return OnDisk::Unreadable(reason);
        }
        if let Some(now) = self.member(*id) {
            let same = !draft.gone && now.path == *path && now.text == *text;
            return if same {
                OnDisk::Same
            } else {
                OnDisk::Changed(&now.form)
            };
        }
        let mut faults = self.faults().iter();
        let fault = faults.find(|fault| fault.copy_of == Some(*id) || fault.path == *path);
        match fault {
            Some(fault) => OnDisk::Unreadable(&fault.reason),
            None if draft.gone => OnDisk::Same,
            None => OnDisk::Gone,
        }
    }

    pub fn save_state(&self) -> Option<Save<'static>> {
        let draft = self.form.as_ref()?;
        Some(Save {
            changed: draft.dirty(),
            wrong: draft.form.check().err().map(|(_, words)| words.into()),
            waits: self.folder_problem().map(|why| why.to_owned().into()),
            conflict: self.on_disk(draft) != OnDisk::Same,
            failed: draft.error.is_some(),
            saved: draft.written,
            ..Save::default()
        })
    }

    /// The words of the save bar. A form that the DM still fills in names a missing value only after
    /// a Save that needs it.
    pub fn bar_state(&self) -> Option<Save<'static>> {
        let (draft, save) = (self.form.as_ref()?, self.save_state()?);
        let quiet = !draft.tried && draft.form.misses_a_value();
        let wrong = save.wrong.filter(|_| !quiet);
        Some(Save { wrong, ..save })
    }

    pub fn may_leave(&mut self) -> bool {
        let blocked = self.before_leaving();
        if blocked == Some(SAVE_OR_DISCARD) {
            self.acts.refuse(SAVE_OR_DISCARD);
        }
        blocked.is_none()
    }

    pub fn held_name(&self) -> Option<&str> {
        Some(&self.held.as_ref()?.form.name)
    }

    pub fn add(&mut self) {
        if self.may_leave() && self.form.as_ref().is_none_or(|form| form.of.is_some()) {
            self.back = self.form.take().and_then(|form| form.id());
            self.made = None;
            self.form = Some(self.held.take().unwrap_or_else(Draft::of_new));
        }
    }

    /// The form opened for a new character. The first save makes no other form of it.
    pub fn opened_new(&self) -> bool {
        let form = self.form.as_ref();
        form.is_some_and(|form| form.id().is_none_or(|id| self.made == Some(id)))
    }

    pub fn open(&mut self, id: Uuid) {
        self.made = self.made.filter(|made| *made == id);
        self.form = self.member(id).map(|member| Draft {
            of: Some((id, member.path.clone(), member.text.clone())),
            saved: member.form.clone(),
            form: member.form.clone(),
            locked: member.locked.clone(),
            ..Draft::default()
        });
    }

    pub fn edit(&mut self, field: Field, words: &str) {
        self.change(|form| words.clone_into(form.words(field)));
    }

    pub fn set_guest(&mut self, guest: bool) {
        self.change(|form| form.guest = guest);
    }

    pub fn set_condition(&mut self, name: &str, on: bool) {
        let Some(draft) = &self.form else {
            return;
        };
        let saved = draft.saved.conditions.clone();
        self.change(|form| {
            form.conditions.retain(|held| !one_condition(held, name));
            form.conditions.extend(on.then(|| name.to_owned()));
            // Off and on again is no change: the names of the note keep its order.
            let place = |held: &String| saved.iter().position(|name| name == held);
            form.conditions
                .sort_by_key(|held| place(held).unwrap_or(saved.len()));
        });
    }

    fn change(&mut self, change: impl FnOnce(&mut Form)) {
        if let Some(draft) = &mut self.form {
            change(&mut draft.form);
            draft.error = None;
            self.chosen = draft.id();
            self.acts.changed(draft.key());
            if !draft.dirty() {
                self.refresh_reminders();
            }
        }
    }

    pub fn discard(&mut self) {
        let Some(draft) = self.form.take() else {
            return;
        };
        self.reload();
        let name = draft.title();
        let undo = if let Some(id) = draft.id() {
            self.open(id);
            format!("Undo discard {name}")
        } else {
            self.return_to_member();
            format!("Undo discard of {name}")
        };
        if draft.dirty() {
            let words = crate::design::discarded_draft(name);
            self.acts.done(draft.key(), words, undo, move |hand| {
                let blocked =
                    Self::restore_blocker(&draft.key(), hand.before_leaving(), hand.held.is_some());
                if let Some(why) = blocked {
                    return Err(why.into());
                }
                if draft.id().is_none() {
                    hand.back = hand.form.as_ref().and_then(Draft::id);
                    hand.made = None;
                }
                hand.form = Some(draft.clone());
                hand.chosen = draft.id();
                Ok(())
            });
        }
    }

    /// The DM saw the note as it is in `read`. Save meets a change after that.
    pub fn keep_edits(&mut self) {
        let of = self.form.as_ref().and_then(|draft| draft.of.as_ref());
        if let Some(now) = of.and_then(|(id, ..)| self.member(*id))
            && let Some((_, root)) = &self.root
            && let Err(why) = splat_campaign::history::keep_first(&root.join(&now.path))
        {
            self.acts.refuse(why);
            return;
        }
        let Some(mut old) = self.form.take() else {
            return;
        };
        let on_disk = self.on_disk(&old);
        if let (OnDisk::Changed(_), Some(id)) = (on_disk, old.id()) {
            self.open(id);
        } else {
            old.gone |= on_disk == OnDisk::Gone;
            self.form = Some(old);
            self.refresh_reminders();
            return;
        }
        if let Some(draft) = &mut self.form {
            for (field, ..) in &FIELDS {
                let mine = old.form.value(*field);
                if mine != old.saved.value(*field) {
                    *draft.form.words(*field) = mine;
                }
            }
            if old.form.guest != old.saved.guest {
                draft.form.guest = old.form.guest;
            }
            if old.form.conditions != old.saved.conditions {
                draft.form.conditions = old.form.conditions;
            }
        }
        self.refresh_reminders();
    }

    /// False when the form of a saved member keeps unsaved values. A new character waits aside.
    pub fn leave(&mut self) -> bool {
        self.set_aside();
        let leave = self.may_leave();
        if leave {
            (self.form, self.made) = (None, None);
        }
        leave
    }

    pub fn cancel(&mut self) {
        if self.set_aside() {
            self.return_to_member();
        }
    }

    /// `New character` opens the form again with its words.
    fn set_aside(&mut self) -> bool {
        let new = self.form.take_if(|draft| draft.id().is_none());
        let aside = new.is_some();
        if aside {
            self.held = new.filter(Draft::dirty);
            self.refresh_reminders();
        }
        aside
    }

    fn return_to_member(&mut self) {
        if let Some(id) = self.back.take() {
            self.open(id);
        }
    }

    pub fn find_portraits(&mut self, index: Option<u64>, find: impl Fn(&str) -> Option<PathBuf>) {
        if self.portraits_for != Some((index, self.read.revision())) {
            self.read.revise(|read| {
                let mut changed = false;
                for member in &mut read.members {
                    let portrait = find(&member.text);
                    changed |= portrait != member.portrait;
                    member.portrait = portrait;
                }
                Changed::from(changed)
            });
            self.portraits_for = Some((index, self.read.revision()));
        }
    }

    // Delete and its Undo use the campaign's current folder, even after a move.
    fn deletion_path(&mut self, relative: &str) -> Result<PathBuf, String> {
        self.reload();
        if let Some(reason) = self.folder_problem() {
            return Err(reason.into());
        }
        let (owner, root) = self.root.as_ref().ok_or("Open the campaign first.")?;
        content::check_campaign_files(root, *owner, std::iter::once(Path::new(relative)))?;
        Ok(root.join(relative))
    }

    /// The member as the DM saw it, while its file holds those words and no form needs it.
    fn removable(&mut self, id: Uuid) -> Option<(Member, PathBuf)> {
        let member = self.member(id)?.clone();
        let path = match self.deletion_path(&member.path) {
            Ok(path) => path,
            Err(reason) => {
                self.acts.refuse(reason);
                return None;
            }
        };
        if self.form.as_ref().and_then(Draft::id) == Some(id) && !self.may_leave() {
            return None;
        }
        if self.member(id).is_none() {
            let name = member.facts.name;
            let words = format!("The note of {name} changed. Check it before you delete it.");
            self.acts.refuse(words);
            return None;
        }
        if let Err(why) = holds(&path, Some(member.text.as_bytes())) {
            self.acts.refuse(why.words(&path));
            return None;
        }
        Some((member, path))
    }

    pub fn deletion(&mut self, id: Uuid) -> Option<NoteDeletion> {
        let (member, path) = self.removable(id)?;
        Some(NoteDeletion::new(&path, Print::of(member.text.as_bytes())))
    }

    pub fn delete(&mut self, id: Uuid, plan: &NoteDeletion) {
        let Some((member, path)) = self.removable(id) else {
            return;
        };
        let deleted = match plan.delete(&path, &Print::of(member.text.as_bytes())) {
            Ok(deleted) => deleted,
            Err(why) => return self.acts.refuse(why),
        };
        let (relative, name) = (member.path, member.facts.name);
        if self.form.as_ref().and_then(Draft::id) == Some(id) {
            self.form = None;
        }
        self.reload();
        let words = format!("Deleted “{name}”.");
        let undo = format!("Undo delete {name}");
        self.acts.done(id, words, undo, move |hand| {
            let path = hand.deletion_path(&relative)?;
            if hand.member(id).is_some() {
                return Err(format!("Another note now holds {name}."));
            }
            let written = deleted.undo_by(|bytes| write(&path, None, bytes));
            hand.reload();
            written.map_err(|why| why.words(&path))
        });
    }

    pub fn save(&mut self) {
        self.reload();
        let Some((owner, root)) = self.root.clone() else {
            return;
        };
        if !self.save_state().is_some_and(|save| save.can_save()) {
            if let Some(draft) = &mut self.form {
                draft.tried = true;
            }
            return;
        }
        let Some(draft) = &mut self.form else { return };
        let planned = match &draft.of {
            None => new_note(&draft.form).map(|(path, text)| (path, None, text)),
            Some((_, path, old)) => edited_note(old, &draft.saved, &draft.form)
                .map(|text| (path.clone(), (!draft.gone).then_some(old.as_str()), text)),
        };
        #[allow(
            clippy::disallowed_methods,
            reason = "the party form owns this member draft"
        )]
        let written = planned.and_then(|(path, old, text)| {
            content::check_campaign_note(&root, owner, &path)?;
            let written = splat_content_ui::file_act::save_entry(&root, &path, old, &text);
            match written {
                Err(why)
                    if draft.of.is_none() && why == Refusal::Exists.words(Path::new(&path)) =>
                {
                    Err(NAME_TAKEN.into())
                }
                other => other,
            }
        });
        match written {
            Ok((entry, _)) => {
                content::campaign_note_written(&root, owner, &entry.path);
                self.reload();
                if self.opened_new() {
                    self.made = Some(entry.id);
                }
                self.open(entry.id);
                self.refresh_reminders();
                self.chosen = Some(entry.id);
                if let Some(draft) = &mut self.form {
                    draft.written = true;
                }
            }
            Err(error) => {
                draft.error = Some(error);
                self.reload();
            }
        }
    }
}

#[cfg(test)]
#[path = "members_tests.rs"]
mod tests;
