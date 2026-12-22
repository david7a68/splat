//! Party members: copies of D&D Beyond sheets, and notes that the DM makes by hand.
//!
//! A by-hand note is directly in `Characters`. It has the fields of a linked copy where they
//! apply, `splat_party` (`guest`), and no `splat_external`.
use crate::content::{Entry, formats};
use crate::design::memo::{Changed, Revised, Revision};
use crate::design::{Acts, Save};
use serde_yaml_ng::{Mapping, Value};
use splat_campaign::file_batch::{Action, Print, Written, remove_seen, write};
use splat_content::recovery;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use uuid::Uuid;
#[path = "yaml_edit.rs"]
mod yaml_edit;

pub const FOLDER: &str = "Characters";
/// Why another member or a new form waits for the open one.
pub const SAVE_OR_DISCARD: &str = "Save or discard this character first.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// A sheet of the D&D Beyond campaign that this campaign is linked to.
    Linked { character_id: String },
    /// A guest plays today but is not a member of the campaign.
    ByHand { guest: bool },
}

/// Whether this campaign note is a party member, and where it comes from.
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
    let linked = text("provider") == Some("dndbeyond") && text("campaign_id") == linked_campaign;
    linked.then(|| Source::Linked {
        character_id: text("character_id").unwrap_or_default().to_owned(),
    })
}

/// Not `Characters/D&D Beyond`, nor a `Characters` folder elsewhere in the campaign.
fn in_folder(path: &Path) -> bool {
    path.parent() == Some(Path::new(FOLDER))
}

/// Whether a note that Splat cannot read was meant as a party member.
pub fn looks_like_member(path: &Path, text: &str) -> bool {
    text.contains("splat_character")
        && (text.contains("dndbeyond") || (in_folder(path) && text.contains("splat_party")))
}

/// What every reader of the party takes from a member.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub name: String,
    pub level: Option<u64>,
    /// The classes' names, `/` between them.
    pub class: String,
    pub armor_class: Option<i64>,
    pub max_hp: Option<i64>,
    pub initiative: Option<i64>,
    pub perception: Option<i64>,
    pub insight: Option<i64>,
    pub investigation: Option<i64>,
}

/// A by-hand member's facts, or the first value that the form would refuse.
fn read_entry(entry: &Entry) -> Result<Facts, String> {
    let party = entry.fields.get("splat_party").and_then(Value::as_mapping);
    let party = party.ok_or("The party mark must hold guest: true or guest: false.")?;
    if party.get("guest").is_some_and(|guest| !guest.is_bool()) {
        return Err("Guest must be true or false.".into());
    }
    Form::of(entry).check().map_err(|(_, words)| words)
}

/// A by-hand member as the DM types it.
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

/// The numbers of `splat_stats`.
const STATS: [(&str, Field); 6] = [
    ("armor_class", Field::ArmorClass),
    ("max_hp", Field::MaxHp),
    ("initiative", Field::Initiative),
    ("passive_perception", Field::Perception),
    ("passive_insight", Field::Insight),
    ("passive_investigation", Field::Investigation),
];

impl Field {
    pub const ALL: [Self; 9] = [
        Self::Name,
        Self::Level,
        Self::Class,
        Self::ArmorClass,
        Self::MaxHp,
        Self::Initiative,
        Self::Perception,
        Self::Insight,
        Self::Investigation,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Level => "Level",
            Self::Class => "Class",
            Self::ArmorClass => "Armor class",
            Self::MaxHp => "Maximum HP",
            Self::Initiative => "Initiative modifier",
            Self::Perception => "Passive perception",
            Self::Insight => "Passive insight",
            Self::Investigation => "Passive investigation",
        }
    }

    /// A number outside its limits is a slip, in the form and in a note.
    fn limits(self) -> std::ops::RangeInclusive<i64> {
        match self {
            Self::Level => 1..=20,
            Self::MaxHp => 1..=9_999,
            Self::Initiative => -20..=20,
            _ => 1..=50,
        }
    }
}

impl Form {
    /// Each value as the note writes it, so the check can name a wrong one.
    pub fn of(entry: &Entry) -> Self {
        let raw = |value: Option<&Value>| match value {
            Some(Value::Number(n)) => n.to_string(),
            Some(Value::String(words)) => words.clone(),
            Some(Value::Bool(b)) => b.to_string(),
            _ => String::new(),
        };
        let stat = |key| {
            let value = splat_content::content::stat_blocks::stat_value(&entry.fields, key);
            raw(value)
        };
        let sheet = entry.fields.get("splat_character");
        let classes = classes(entry);
        let classes = classes
            .iter()
            .filter_map(|class| class.get("name")?.as_str());
        let initiative = stat("initiative");
        let party = entry.fields.get("splat_party");
        Self {
            name: entry.name.clone(),
            level: raw(sheet.and_then(|sheet| sheet.get("level"))),
            class: classes.collect::<Vec<_>>().join(" / "),
            armor_class: stat("armor_class"),
            max_hp: stat("max_hp"),
            initiative: crate::design::parse_signed(&initiative)
                .map_or(initiative, |n| format!("{n:+}")),
            perception: stat("passive_perception"),
            insight: stat("passive_insight"),
            investigation: stat("passive_investigation"),
            guest: party.is_some_and(|party| party["guest"] == true),
        }
    }

    fn slot(&mut self, field: Field) -> &mut String {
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
        self.clone().slot(field).clone()
    }

    /// The facts, or the first field that is wrong and why.
    pub fn check(&self) -> Result<Facts, (Field, String)> {
        let enter = |field: Field| {
            let label = field.label();
            let words = format!("Enter {}{}.", label[..1].to_lowercase(), &label[1..]);
            (field, words)
        };
        if self.name.trim().is_empty() {
            return Err((Field::Name, "Enter a name.".into()));
        }
        let number = |field: Field| {
            let typed = self.value(field);
            if typed.trim().is_empty() && field != Field::Level {
                return Ok(None);
            }
            let limits = field.limits();
            let number = crate::design::parse_signed(&typed).filter(|n| limits.contains(n));
            number.map(Some).ok_or_else(|| {
                let low = match *limits.start() {
                    low if low < 0 => crate::design::signed(low),
                    low => low.to_string(),
                };
                let high = crate::design::grouped_number(limits.end().unsigned_abs() as usize);
                let label = field.label();
                let words = format!("{label} must be a whole number from {low} to {high}.");
                (field, words)
            })
        };
        let required = |field| number(field)?.map(Some).ok_or_else(|| enter(field));
        Ok(Facts {
            name: self.name.trim().to_owned(),
            level: number(Field::Level)?.map(i64::unsigned_abs),
            class: self.class.trim().to_owned(),
            armor_class: required(Field::ArmorClass)?,
            max_hp: required(Field::MaxHp)?,
            initiative: number(Field::Initiative)?,
            perception: number(Field::Perception)?,
            insight: number(Field::Insight)?,
            investigation: number(Field::Investigation)?,
        })
    }
}

fn map<const N: usize>(fields: [(&str, Value); N]) -> Value {
    let fields = fields.into_iter().map(|(key, value)| (key.into(), value));
    Value::Mapping(fields.collect())
}

impl Facts {
    fn stat(&self, field: Field) -> Option<i64> {
        match field {
            Field::ArmorClass => self.armor_class,
            Field::MaxHp => self.max_hp,
            Field::Initiative => self.initiative,
            Field::Perception => self.perception,
            Field::Insight => self.insight,
            _ => self.investigation,
        }
    }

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

/// A new member's note: its path in the campaign and its text.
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
    let stats = STATS.into_iter().filter_map(|(key, field)| {
        let value = facts.stat(field)?;
        Some((key.into(), map([("value", value.into())])))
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
    let Value::Mapping(note) = note else {
        unreachable!("a map of fields")
    };
    let text = formats::write(&path, &note, "")?;
    Ok((path, text))
}

fn character_path(name: &str) -> String {
    let allowed = |c: &char| !c.is_control() && !"/\\:*?\"<>|#^[]".contains(*c);
    let safe: String = name.chars().filter(allowed).collect();
    let safe = match safe.trim().trim_matches('.') {
        "" => "Character",
        safe => safe,
    };
    format!("{FOLDER}/{safe}.md")
}

fn classes(entry: &Entry) -> &[Value] {
    let sheet = entry.fields.get("splat_character");
    let classes = sheet.and_then(|sheet| sheet.get("classes")?.as_sequence());
    classes.map_or(&[], Vec::as_slice)
}

/// Why the form shows a member's class and level but cannot change them.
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
        changes.push((vec!["splat_name"], Some(facts.name.as_str().into())));
    }
    if (changed(Field::Class) || changed(Field::Level))
        && let Some(reason) = locked(&original)
    {
        return Err(reason);
    }
    let one_class = classes(&original).len() == 1;
    if changed(Field::Level) {
        changes.push((vec!["splat_character", "level"], Some(facts.level())));
        if one_class {
            let path = vec!["splat_character", "classes", "0", "level"];
            changes.push((path, Some(facts.level())));
        }
    }
    if changed(Field::Class) {
        changes.push(if one_class && !facts.class.is_empty() {
            let path = vec!["splat_character", "classes", "0", "name"];
            (path, Some(facts.class.as_str().into()))
        } else {
            (vec!["splat_character", "classes"], Some(facts.classes()))
        });
    }
    for (key, field) in STATS.into_iter().filter(|(_, field)| changed(*field)) {
        changes.push(match facts.stat(field) {
            Some(n) => (vec!["splat_stats", key, "value"], Some(n.into())),
            None => (vec!["splat_stats", key], None),
        });
    }
    if saved.guest != form.guest {
        changes.push((vec!["splat_party", "guest"], Some(form.guest.into())));
    }
    if changes.is_empty() {
        return Ok(baseline.to_owned());
    }
    yaml_edit::patch(&text, &original, &changes)
}

/// A by-hand member as its note holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub id: Uuid,
    pub form: Form,
    /// Its path in the campaign.
    pub path: String,
    /// The file's own bytes: a save replaces the file only while it holds them.
    pub text: String,
    pub facts: Facts,
    pub guest: bool,
    pub portrait: Option<PathBuf>,
    locked: Option<String>,
}

/// A note in the by-hand folder that Splat cannot use. It stops only itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub path: String,
    pub reason: String,
    /// The member that this second copy holds.
    copy_of: Option<Uuid>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Read {
    members: Vec<Member>,
    faults: Vec<Fault>,
}

fn read_member(path: &str, text: String) -> Result<Member, String> {
    let entry = Entry::read(path, &text).map_err(|error| {
        // Name the value as the form would, when the note has its fields.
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
        guest: form.guest,
        locked: locked(&entry),
        form,
        text,
        portrait: None,
    })
}

/// Read the notes directly in the by-hand folder.
fn read(root: &Path) -> Read {
    let mut read = Read::default();
    let listing = std::fs::read_dir(root.join(FOLDER)).into_iter().flatten();
    let mut paths: Vec<PathBuf> = listing
        .filter_map(|item| Some(item.ok()?.path()))
        .filter(|path| splat::content::is_note_file(path) && path.is_file())
        .collect();
    paths.sort();
    let mut fault = |path, reason, copy_of| {
        read.faults.push(Fault {
            path,
            reason,
            copy_of,
        });
    };
    let mut copies = BTreeMap::<Uuid, Vec<Member>>::new();
    for path in paths {
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        let relative = format!("{FOLDER}/{file}");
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
            fault(copy.path, two_notes(&copy.facts.name), Some(id));
        }
    }
    let by_name = |member: &Member| (member.facts.name.to_lowercase(), member.id);
    read.members.sort_by_key(by_name);
    read
}

pub fn two_notes(name: &str) -> String {
    format!("Two notes hold {name}. Keep one and delete the other.")
}

/// The form open on the Party page.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Draft {
    /// The member's id, path and bytes when the form opened. `None` for a new member.
    pub of: Option<(Uuid, String, String)>,
    pub saved: Form,
    pub form: Form,
    pub locked: Option<String>,
    /// Why the last Save did not write.
    #[serde(skip)]
    pub error: Option<String>,
    #[serde(skip)]
    written: bool,
}

impl Draft {
    pub fn id(&self) -> Option<Uuid> {
        self.of.as_ref().map(|(id, ..)| *id)
    }

    pub fn dirty(&self) -> bool {
        self.form != self.saved
    }

    /// The object of the form's results.
    pub fn key(&self) -> String {
        self.id()
            .map_or_else(|| "new".to_owned(), |id| id.to_string())
    }
}

/// The by-hand members of the active campaign, and the open form.
#[derive(Default)]
pub struct ByHand {
    draft_editor: recovery::Editor,
    root: Option<(Uuid, PathBuf)>,
    read: Revised<Read>,
    pub selected: Option<Uuid>,
    /// A new member's form, or the selected member's.
    pub form: Option<Draft>,
    pub acts: Acts<ByHand>,
    /// The image index and the members that the portraits were found for.
    portraits_for: Option<(Option<u64>, Revision)>,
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
                .filter(|m| Some(&m.facts) == facts.as_ref() && m.guest == draft.form.guest);
            if let Some(id) = written.map(|member| member.id) {
                self.select(id);
            } else {
                self.selected = draft.id();
                self.form = Some(draft);
            }
        }
        checkpoint.changes(drafts, self.dirty(), || &self.form);
    }

    pub fn sync(&mut self, campaign: Option<(Uuid, PathBuf)>) {
        if campaign != self.root {
            self.root = campaign;
            self.selected = None;
            self.form = None;
            self.acts.clear();
            self.reload();
        }
    }

    /// Read the folder again. A clean form follows its note, and an unsaved form stays.
    pub fn reload(&mut self) {
        let root = self.root.as_ref();
        let mut read = root.map_or_else(Read::default, |(_, root)| read(root));
        for member in &mut read.members {
            let old = self.member(member.id).filter(|old| old.text == member.text);
            member.portrait = old.and_then(|old| old.portrait.clone());
        }
        self.read.set(read);
        if let Some(draft) = self.form.as_ref().filter(|draft| !draft.dirty()) {
            if self.changed_on_disk(draft)
                && let Some(id) = draft.id()
            {
                self.select(id);
            }
        } else if self.form.is_none() {
            self.selected = self.selected.filter(|id| self.member(*id).is_some());
        }
    }

    pub fn dirty(&self) -> bool {
        self.form.as_ref().is_some_and(Draft::dirty)
    }

    /// Whether the open form holds unsaved values of member `id`.
    pub fn dirty_for(&self, id: Uuid) -> bool {
        self.dirty() && self.form.as_ref().and_then(Draft::id) == Some(id)
    }

    pub fn members(&self) -> &[Member] {
        &self.read.members
    }

    pub fn faults(&self) -> &[Fault] {
        &self.read.faults
    }

    pub fn revision(&self) -> Revision {
        self.read.revision()
    }

    pub fn member(&self, id: Uuid) -> Option<&Member> {
        self.members().iter().find(|member| member.id == id)
    }

    fn changed_on_disk(&self, draft: &Draft) -> bool {
        draft.of.as_ref().is_some_and(|(id, path, text)| {
            let now = self.member(*id);
            now.is_none_or(|now| now.path != *path || now.text != *text)
        })
    }

    /// The open form's save row.
    pub fn save_state(&self) -> Option<Save<'static>> {
        let draft = self.form.as_ref()?;
        Some(Save {
            changed: draft.dirty(),
            wrong: draft.form.check().err().map(|(_, words)| words.into()),
            conflict: self.changed_on_disk(draft),
            failed: draft.error.is_some(),
            saved: draft.written,
            ..Save::default()
        })
    }

    /// Whether the open form may give way to another. An unsaved form stays and says so.
    pub fn may_leave(&mut self) -> bool {
        let leave = !self.dirty();
        if !leave {
            self.acts.refuse(SAVE_OR_DISCARD);
        }
        leave
    }

    /// Open the form for a new member.
    pub fn add(&mut self) {
        if self.may_leave() {
            let form = Form {
                level: "1".into(),
                ..Form::default()
            };
            self.form = Some(Draft {
                of: None,
                saved: form.clone(),
                form,
                error: None,
                written: false,
                locked: None,
            });
        }
    }

    pub fn select(&mut self, id: Uuid) {
        self.form = self.member(id).map(|member| Draft {
            of: Some((id, member.path.clone(), member.text.clone())),
            saved: member.form.clone(),
            form: member.form.clone(),
            error: None,
            written: false,
            locked: member.locked.clone(),
        });
        self.selected = self.form.as_ref().map(|_| id);
    }

    pub fn edit(&mut self, field: Field, words: &str) {
        if let Some(draft) = &mut self.form {
            words.clone_into(draft.form.slot(field));
            draft.error = None;
        }
    }

    pub fn set_guest(&mut self, guest: bool) {
        if let Some(draft) = &mut self.form {
            draft.form.guest = guest;
            draft.error = None;
        }
    }

    /// Put the form back to what the note holds now. Undo brings the typed values back.
    pub fn discard(&mut self) {
        let Some(draft) = self.form.take() else {
            return;
        };
        self.reload();
        match draft.id() {
            Some(id) => self.select(id),
            None => self.add(),
        }
        if draft.dirty() {
            let undo = format!("Undo discard {}", draft.saved.name);
            let words = "Discarded the draft.";
            self.acts
                .done(draft.key(), words, undo.trim_end(), move |hand| {
                    if hand.dirty() {
                        return Err(SAVE_OR_DISCARD.into());
                    }
                    hand.selected = draft.id();
                    hand.form = Some(draft.clone());
                    Ok(())
                });
        }
    }

    /// The note changed under the form: put the DM's edits on what the note holds now.
    pub fn keep_edits(&mut self) {
        self.reload();
        let Some(mut old) = self.form.take() else {
            return;
        };
        let Some(id) = old.id().filter(|id| self.member(*id).is_some()) else {
            // The note is gone: Save makes it again.
            old.of = old.of.filter(|(id, ..)| self.copies(*id));
            self.form = Some(old);
            return;
        };
        self.select(id);
        if let Some(draft) = &mut self.form {
            for field in Field::ALL {
                if old.form.value(field) != old.saved.value(field) {
                    *draft.form.slot(field) = old.form.value(field);
                }
            }
            if old.form.guest != old.saved.guest {
                draft.form.guest = old.form.guest;
            }
        }
    }

    /// Close the form for the list.
    pub fn leave(&mut self) {
        if self.may_leave() {
            self.form = None;
            self.selected = None;
        }
    }

    /// Close a new member's form that holds nothing typed.
    pub fn cancel(&mut self) {
        if self.may_leave() {
            self.form = None;
            if let Some(id) = self.selected {
                self.select(id);
            }
        }
    }

    /// Find each portrait when the image index or the members changed.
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

    /// Whether two notes hold this member, so that neither is in the party.
    pub fn copies(&self, id: Uuid) -> bool {
        self.faults().iter().any(|fault| fault.copy_of == Some(id))
    }

    /// Delete the member's note while it holds what Splat read. Undo writes the same bytes.
    pub fn delete(&mut self, id: Uuid) {
        let (Some((_, root)), Some(member)) = (self.root.clone(), self.member(id).cloned()) else {
            return;
        };
        self.reload();
        let path = root.join(&member.path);
        let name = member.facts.name;
        if self.dirty_for(id) {
            return self.acts.refuse(SAVE_OR_DISCARD);
        }
        if self.copies(id) {
            return self.acts.refuse(two_notes(&name));
        }
        let bytes = match remove_seen(&path, &Print::of(member.text.as_bytes())) {
            Written::Done(bytes) => bytes.into_undo(),
            refused => return self.acts.refuse(refused.words(&path).unwrap_or_default()),
        };
        if self.form.as_ref().and_then(Draft::id) == Some(id) {
            self.form = None;
        }
        self.selected = self.selected.filter(|selected| *selected != id);
        self.reload();
        let words = format!("Deleted “{name}”.");
        let undo = format!("Undo delete {name}");
        self.acts.done(id, words, undo, move |hand| {
            hand.reload();
            if hand.member(id).is_some() || hand.copies(id) {
                return Err(format!("Another note now holds {name}."));
            }
            let written = write(&path, None, &bytes);
            hand.reload();
            match written {
                Written::Refused(why) => Err(why.explain(&path, Action::RestoreTrash)),
                written => written.words(&path).map_or(Ok(()), Err),
            }
        });
    }

    /// Write the open form to its note. A refused save keeps the form and says why.
    pub fn save(&mut self) {
        self.reload();
        let Some((_, root)) = self.root.clone() else {
            return;
        };
        if !self.save_state().is_some_and(|save| save.can_save()) {
            return;
        }
        let Some(draft) = &mut self.form else { return };
        let planned = match &draft.of {
            None => new_note(&draft.form).map(|(path, text)| (path, None, text)),
            Some((_, path, old)) => edited_note(old, &draft.saved, &draft.form)
                .map(|text| (path.clone(), Some(old.as_str()), text)),
        };
        #[allow(
            clippy::disallowed_methods,
            reason = "the party form owns this member draft"
        )]
        let written = planned.and_then(|(path, old, text)| {
            splat_content_ui::file_act::save_entry(&root, &path, old, &text)
        });
        match written {
            Ok((entry, _)) => {
                self.acts.changed(draft.key());
                self.acts.changed(entry.id);
                self.reload();
                self.select(entry.id);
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
