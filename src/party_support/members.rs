//! A party member is a campaign creature note with a character sheet. It has one of two sources
//! ([`Source`]): a copy of a D&D Beyond sheet (linked), or a note the DM made on the Party page
//! (by hand). [`source`] is the one test of "is this note a party member, and where is it from".
//! Readers of the party (the party bar, encounter difficulty, Begin combat, the DM screen's party
//! tile) take the member's [`Facts`]; only what needs D&D Beyond (sync, Refresh) matches on the
//! source.
//!
//! **The by-hand form.** A note in the campaign's `Characters` folder, beside the linked copies'
//! `Characters/D&D Beyond` folder, with the same fields a linked copy has where they apply:
//! `splat_character` (`level`, and the class as one `classes` row), `splat_stats` (`armor_class`,
//! `max_hp`, `initiative`, `passive_perception`, `passive_insight`, `passive_investigation`,
//! each `{value: N}`), an empty `splat_creature`, and `splat_party` (`guest`). It has no `splat_external`. Its id follows the
//! rules of any note's id, so a second copy of it (a sync conflict) is two notes with one id.
use crate::content::{Entry, formats};
use crate::design::memo::Revised;
use serde_yaml_ng::{Mapping, Value};
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// The folder of the by-hand notes, in the campaign's folder.
pub const FOLDER: &str = "Characters";

/// Where a party member comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// A copy of a sheet on D&D Beyond, in the campaign that this campaign is linked to.
    Linked { character_id: String },
    /// Made on the Party page. A guest plays today but is not a member of the campaign.
    ByHand { guest: bool },
}

/// Whether this campaign note is a party member of a campaign linked to `linked_campaign` (its
/// D&D Beyond campaign, if it has one), and where the member comes from.
pub fn source(entry: &Entry, linked_campaign: Option<&str>) -> Option<Source> {
    if entry.kind != "creature" {
        return None;
    }
    if let Some(external) = entry.fields.get("splat_external") {
        let text = |key: &str| external.get(key).and_then(Value::as_str);
        return (text("provider") == Some("dndbeyond") && text("campaign_id") == linked_campaign)
            .then(|| Source::Linked {
                character_id: text("character_id").unwrap_or_default().to_owned(),
            });
    }
    if !entry.fields.contains_key("splat_party") || !in_folder(Path::new(&entry.path)) {
        return None;
    }
    // Only a note whose values pass the form's own check: a value the form refuses is never
    // read from a note either.
    let values = Values::of(entry).ok()?;
    Some(Source::ByHand {
        guest: values.guest,
    })
}

/// A note at `path` (its path in the campaign) is directly in the by-hand folder: not in a
/// folder under it (the linked copies' `Characters/D&D Beyond`), nor in a `Characters` folder
/// elsewhere in the campaign (`Retired/Characters`).
fn in_folder(path: &Path) -> bool {
    path.parent() == Some(Path::new(FOLDER))
}

/// Whether a note that Splat cannot read, at `path` in the campaign, was meant as a party
/// member: a linked copy, wherever the DM keeps it, or a by-hand note directly in the
/// `Characters` folder (the party mark elsewhere is not a member). Its level is then not known,
/// and the reason can name its file.
pub fn looks_like_member(path: &Path, text: &str) -> bool {
    text.contains("splat_character")
        && (text.contains("dndbeyond") || (in_folder(path) && text.contains("splat_party")))
}

/// What every reader of the party takes from a member, whatever its source.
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

impl From<&Values> for Facts {
    fn from(values: &Values) -> Self {
        Self {
            name: values.name.clone(),
            level: Some(values.level),
            class: values.class.clone(),
            armor_class: Some(values.armor_class),
            max_hp: Some(values.max_hp),
            initiative: values.initiative,
            perception: values.perception,
            insight: values.insight,
            investigation: values.investigation,
        }
    }
}

/// A by-hand member's values, checked: only [`Form::check`] makes one, so the form and the
/// reader of a note ([`Values::of`]) keep to one rule, and each number is in its limits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Values {
    name: String,
    level: u64,
    /// The class's name; empty for none.
    class: String,
    armor_class: i64,
    max_hp: i64,
    initiative: Option<i64>,
    perception: Option<i64>,
    insight: Option<i64>,
    investigation: Option<i64>,
    guest: bool,
}

impl Values {
    /// The values of a member's note, by the form's own check, or the first that is wrong.
    pub fn of(entry: &Entry) -> Result<Self, String> {
        match entry.fields.get("splat_party") {
            Some(Value::Mapping(party)) => match party.get("guest") {
                None | Some(Value::Bool(_)) => {}
                Some(_) => return Err("Guest must be true or false.".into()),
            },
            _ => return Err("The party mark must hold guest: true or guest: false.".into()),
        }
        Form::of(entry).check()
    }
}

/// The facts of a member's note, when its values pass the check.
pub fn facts(entry: &Entry) -> Option<Facts> {
    Values::of(entry).ok().map(|values| Facts::from(&values))
}

/// A by-hand member as the DM types it on the Party page: each value as typed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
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

/// One value of the form, for a change the DM types.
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

/// The stats the form writes, each with its key in `splat_stats`.
const STATS: [(&str, Field); 6] = [
    ("armor_class", Field::ArmorClass),
    ("max_hp", Field::MaxHp),
    ("initiative", Field::Initiative),
    ("passive_perception", Field::Perception),
    ("passive_insight", Field::Insight),
    ("passive_investigation", Field::Investigation),
];

impl Form {
    /// The form of a member's note, as it is saved: each value as the note writes it, so the
    /// check names a wrong one (a level `three`, hit points `1e9`).
    pub fn of(entry: &Entry) -> Self {
        let raw = |value: Option<&Value>| match value {
            Some(Value::Number(n)) => n.to_string(),
            Some(Value::String(words)) => words.clone(),
            Some(Value::Bool(b)) => b.to_string(),
            _ => String::new(),
        };
        let stat = |key: &str| {
            raw(entry
                .fields
                .get("splat_stats")
                .and_then(|stats| stats.get(key)?.get("value")))
        };
        let sheet = entry.fields.get("splat_character");
        let initiative = stat("initiative");
        Self {
            name: entry.name.clone(),
            level: raw(sheet.and_then(|sheet| sheet.get("level"))),
            class: sheet
                .and_then(|sheet| sheet.get("classes")?.as_sequence())
                .map(|classes| {
                    classes
                        .iter()
                        .filter_map(|class| class.get("name")?.as_str())
                        .collect::<Vec<_>>()
                        .join(" / ")
                })
                .unwrap_or_default(),
            armor_class: stat("armor_class"),
            max_hp: stat("max_hp"),
            // The form shows a sign, as the party bar does.
            initiative: crate::design::parse_signed(&initiative)
                .map_or(initiative, |n| format!("{n:+}")),
            perception: stat("passive_perception"),
            insight: stat("passive_insight"),
            investigation: stat("passive_investigation"),
            guest: entry
                .fields
                .get("splat_party")
                .and_then(|party| party.get("guest"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
        }
    }

    pub fn value(&self, field: Field) -> &str {
        match field {
            Field::Name => &self.name,
            Field::Level => &self.level,
            Field::Class => &self.class,
            Field::ArmorClass => &self.armor_class,
            Field::MaxHp => &self.max_hp,
            Field::Initiative => &self.initiative,
            Field::Perception => &self.perception,
            Field::Insight => &self.insight,
            Field::Investigation => &self.investigation,
        }
    }

    pub fn set(&mut self, field: Field, words: &str) {
        let value = match field {
            Field::Name => &mut self.name,
            Field::Level => &mut self.level,
            Field::Class => &mut self.class,
            Field::ArmorClass => &mut self.armor_class,
            Field::MaxHp => &mut self.max_hp,
            Field::Initiative => &mut self.initiative,
            Field::Perception => &mut self.perception,
            Field::Insight => &mut self.insight,
            Field::Investigation => &mut self.investigation,
        };
        words.clone_into(value);
    }

    /// The form's values, checked, or the first that is wrong, in the form's order. The one
    /// check of a member's values: the form's Save and the reader of a note both use it.
    pub fn check(&self) -> Result<Values, String> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err("Enter a name.".into());
        }
        let level = number(Field::Level, &self.level)?
            .ok_or("Level must be a whole number from 1 to 20.")?;
        let mut stats = [None; 6];
        for (at, (_, field)) in STATS.into_iter().enumerate() {
            stats[at] = number(field, self.value(field))?;
            // Armor class and hit points are what a fight needs; the rest may wait.
            if stats[at].is_none() && matches!(field, Field::ArmorClass | Field::MaxHp) {
                return Err(format!("Enter {}.", field_words(field)));
            }
        }
        let [armor_class, max_hp, initiative, perception, insight, investigation] = stats;
        Ok(Values {
            name: name.to_owned(),
            level: level.unsigned_abs(),
            class: self.class.trim().to_owned(),
            armor_class: armor_class.unwrap_or_default(),
            max_hp: max_hp.unwrap_or_default(),
            initiative,
            perception,
            insight,
            investigation,
            guest: self.guest,
        })
    }

    /// The fields this form writes, or why it cannot.
    fn fields(&self) -> Result<Vec<(&'static str, Value)>, String> {
        let values = self.check()?;
        let mut stats = Mapping::new();
        for (key, value) in [
            ("armor_class", Some(values.armor_class)),
            ("max_hp", Some(values.max_hp)),
            ("initiative", values.initiative),
            ("passive_perception", values.perception),
            ("passive_insight", values.insight),
            ("passive_investigation", values.investigation),
        ] {
            if let Some(value) = value {
                let mut stat = Mapping::new();
                stat.insert("value".into(), value.into());
                stats.insert(key.into(), stat.into());
            }
        }
        let mut classes = Vec::new();
        if !values.class.is_empty() {
            let mut row = Mapping::new();
            row.insert("name".into(), values.class.as_str().into());
            row.insert("level".into(), values.level.into());
            classes.push(Value::Mapping(row));
        }
        let mut party = Mapping::new();
        party.insert("guest".into(), values.guest.into());
        Ok(vec![
            ("splat_name", values.name.as_str().into()),
            ("splat_character", sheet(values.level, classes)),
            ("splat_stats", stats.into()),
            ("splat_party", party.into()),
        ])
    }

    /// Why Save waits, or `None` when the form can save.
    pub fn problem(&self) -> Option<String> {
        self.check().err()
    }
}

/// The limits of a member's number: a value outside them is a slip, in the form and in a note
/// alike, and every reader of the party can count with it (no sum or double overflows).
fn limits(field: Field) -> std::ops::RangeInclusive<i64> {
    match field {
        Field::Level => 1..=20,
        Field::ArmorClass | Field::Perception | Field::Insight | Field::Investigation => 1..=50,
        Field::MaxHp => 1..=9_999,
        Field::Initiative => -20..=20,
        Field::Name | Field::Class => 0..=0,
    }
}

/// The number typed for `field`, `None` when it is empty, or why it is wrong.
fn number(field: Field, typed: &str) -> Result<Option<i64>, String> {
    if typed.trim().is_empty() {
        return Ok(None);
    }
    let range = limits(field);
    crate::design::parse_signed(typed)
        .filter(|n| range.contains(n))
        .map(Some)
        .ok_or_else(|| match field {
            Field::Level => "Level must be a whole number from 1 to 20.".to_owned(),
            Field::Initiative => {
                "Initiative must be a whole number from −20 to +20, such as +2.".to_owned()
            }
            _ => format!(
                "{} must be a whole number from {} to {}.",
                capitalized(field_words(field)),
                range.start(),
                crate::design::grouped_number(range.end().unsigned_abs() as usize),
            ),
        })
}

/// The form's words for a value, in a sentence.
fn field_words(field: Field) -> &'static str {
    match field {
        Field::Name => "a name",
        Field::Level => "a level",
        Field::Class => "a class",
        Field::ArmorClass => "armor class",
        Field::MaxHp => "hit points",
        Field::Initiative => "initiative",
        Field::Perception => "passive Perception",
        Field::Insight => "passive Insight",
        Field::Investigation => "passive Investigation",
    }
}

fn capitalized(words: &str) -> String {
    let mut chars = words.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// The sheet of a by-hand member: the level and class, and the sheet's other parts empty, as a
/// linked copy has them when its sheet holds none.
fn sheet(level: u64, classes: Vec<Value>) -> Value {
    let mut sheet = Mapping::new();
    sheet.insert("level".into(), level.into());
    sheet.insert("species".into(), "".into());
    sheet.insert("classes".into(), Value::Sequence(classes));
    for list in ["checks", "senses"] {
        sheet.insert(list.into(), Value::Sequence(Vec::new()));
    }
    for map in ["defenses", "casting", "attacks", "features", "spells"] {
        sheet.insert(map.into(), Mapping::new().into());
    }
    sheet.into()
}

/// A new member's note: its path in the campaign and its text.
pub fn new_note(form: &Form) -> Result<(String, String), String> {
    let fields = form.fields()?;
    let path = format!("{FOLDER}/{}", file_name(form.name.trim()));
    let mut mapping = Mapping::new();
    mapping.insert("splat_id".into(), Uuid::new_v4().to_string().into());
    mapping.insert("splat_kind".into(), "creature".into());
    // A linked copy with no creature details has this empty too.
    mapping.insert("splat_creature".into(), Mapping::new().into());
    for (key, value) in fields {
        mapping.insert(key.into(), value);
    }
    let text = formats::write(&path, &mapping, "")?;
    Ok((path, text))
}

/// The member's note with the form's values: only the values the form writes change, and the
/// rest of the note (the DM's words) stays as it is.
pub fn edited_note(baseline: &str, form: &Form) -> Result<String, String> {
    let fields = form.fields()?;
    let original = Entry::parse("note.md", baseline)?;
    let mut changes = Vec::new();
    for (key, value) in fields {
        // `splat_character` keeps what the form does not write (a sheet the DM filled in by
        // hand): only its level and classes change.
        let value = match (key, original.fields.get(key)) {
            ("splat_character" | "splat_stats" | "splat_party", Some(Value::Mapping(old))) => {
                let mut merged = old.clone();
                let new = value.as_mapping().cloned().unwrap_or_default();
                if key == "splat_character" {
                    for part in ["level", "classes"] {
                        if let Some(part_value) = new.get(part) {
                            merged.insert(part.into(), part_value.clone());
                        }
                    }
                } else {
                    if key == "splat_stats" {
                        // A passive the DM cleared goes.
                        for (stat, _) in STATS {
                            merged.remove(stat);
                        }
                    }
                    for (part, part_value) in new {
                        merged.insert(part, part_value);
                    }
                }
                Value::Mapping(merged)
            }
            _ => value,
        };
        if original.fields.get(key) != Some(&value) {
            changes.push((key, Some(value)));
        }
    }
    if changes.is_empty() {
        return Ok(baseline.to_owned());
    }
    formats::patch_model(baseline, &changes)
}

/// A file name for a member's name: the characters a file name cannot hold go.
fn file_name(name: &str) -> String {
    let safe: String = name
        .chars()
        .filter(|c| !c.is_control() && !"/\\:*?\"<>|#^[]".contains(*c))
        .collect();
    let safe = safe.trim().trim_matches('.');
    format!("{}.md", if safe.is_empty() { "Character" } else { safe })
}

/// A by-hand member as its note holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub id: Uuid,
    /// Its path in the campaign.
    pub path: String,
    /// The bytes Splat read: a save replaces the file only while it still holds them.
    pub text: String,
    pub facts: Facts,
    pub guest: bool,
}

/// A note in the by-hand folder that is not a member Splat can read. It stops only itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub path: String,
    pub reason: String,
}

/// The by-hand members of the campaign, read from its folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Read {
    pub members: Vec<Member>,
    pub faults: Vec<Fault>,
}

/// Read the by-hand folder of the campaign at `root`. It reads only that folder's notes, so it
/// costs O(party), not O(campaign).
pub fn read(root: &Path) -> Read {
    let folder = root.join(FOLDER);
    let mut read = Read::default();
    let Ok(listing) = std::fs::read_dir(&folder) else {
        return read;
    };
    let mut paths: Vec<PathBuf> = listing
        .filter_map(|item| item.ok().map(|item| item.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "md") && path.is_file())
        .collect();
    paths.sort();
    for path in paths {
        let relative = format!(
            "{FOLDER}/{}",
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text.replace("\r\n", "\n"),
            Err(error) => {
                read.faults.push(Fault {
                    path: relative,
                    reason: format!("Splat cannot read this file: {error}."),
                });
                continue;
            }
        };
        if !text.contains("splat_party") {
            continue;
        }
        match Entry::parse(&relative, &text) {
            Ok(entry) => match (source(&entry, None), Values::of(&entry)) {
                (Some(Source::ByHand { guest }), Ok(values)) => read.members.push(Member {
                    id: entry.id,
                    path: relative,
                    facts: Facts::from(&values),
                    text,
                    guest,
                }),
                // A value the form would refuse: named, as the form names it.
                (_, Err(reason)) if entry.fields.contains_key("splat_character") => {
                    read.faults.push(Fault {
                        path: relative,
                        reason,
                    });
                }
                _ => read.faults.push(Fault {
                    path: relative,
                    reason: "This note has a party mark but no character sheet.".into(),
                }),
            },
            Err(error) => read.faults.push(Fault {
                path: relative,
                reason: format!("Splat cannot read this character: {error}"),
            }),
        }
    }
    // Two notes with one id (a sync conflict): neither is the member until the DM keeps one.
    let mut ids = std::collections::BTreeMap::<Uuid, usize>::new();
    for member in &read.members {
        *ids.entry(member.id).or_default() += 1;
    }
    let (kept, copies): (Vec<_>, Vec<_>) = read
        .members
        .into_iter()
        .partition(|member| ids[&member.id] == 1);
    read.members = kept;
    for copy in copies {
        read.faults.push(Fault {
            reason: format!(
                "Two notes hold {}. Keep one and delete the other.",
                copy.facts.name
            ),
            path: copy.path,
        });
    }
    read.members
        .sort_by_key(|member| (member.facts.name.to_lowercase(), member.id));
    read
}

/// Why another member or a new form waits for the open one.
pub const SAVE_OR_DISCARD: &str = "Save or discard this character first.";

/// The by-hand members of the active campaign, and the open form. The campaign's own: a new
/// campaign reads its folder again and drops the form.
#[derive(Default)]
pub struct ByHand {
    root: Option<(Uuid, PathBuf)>,
    read: Revised<Read>,
    /// The member open on the Party page, if a by-hand one is.
    pub selected: Option<Uuid>,
    /// The form open on the Party page: a new member's, or the selected member's.
    pub form: Option<Draft>,
}

/// The form open on the Party page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    /// The member it edits, with the bytes it was opened from; `None` for a new member.
    pub of: Option<(Uuid, String, String)>,
    pub saved: Form,
    pub form: Form,
    /// Why the last Save did not write. It ends at the next change or Save.
    pub error: Option<String>,
}

impl Draft {
    pub fn dirty(&self) -> bool {
        self.form != self.saved
    }
}

impl ByHand {
    /// Follow the active campaign: its id and folder.
    pub fn sync(&mut self, campaign: Option<(Uuid, PathBuf)>) {
        if campaign != self.root {
            self.root = campaign;
            self.selected = None;
            self.form = None;
            self.reload();
        }
    }

    /// Read the folder again: at a campaign change, after a save, and when the app looks at its
    /// files again (an edit in another app, a sync).
    pub fn reload(&mut self) {
        let read = self
            .root
            .as_ref()
            .map_or_else(Read::default, |(_, root)| read(root));
        self.read.set(read);
        if self
            .selected
            .is_some_and(|id| !self.members().iter().any(|m| m.id == id))
        {
            self.selected = None;
        }
    }

    /// The open form has values that are not saved.
    pub fn dirty(&self) -> bool {
        self.form.as_ref().is_some_and(Draft::dirty)
    }

    pub fn members(&self) -> &[Member] {
        &self.read.members
    }

    pub fn faults(&self) -> &[Fault] {
        &self.read.faults
    }

    /// Advances when the members or the faults change.
    pub fn revision(&self) -> crate::design::memo::Revision {
        self.read.revision()
    }

    pub fn member(&self, id: Uuid) -> Option<&Member> {
        self.members().iter().find(|member| member.id == id)
    }

    /// Whether the open form may give way to another: not while it holds unsaved values. Then
    /// the form says so and stays, so no click loses what the DM typed.
    pub fn may_leave(&mut self) -> bool {
        match &mut self.form {
            Some(draft) if draft.dirty() => {
                draft.error = Some(SAVE_OR_DISCARD.into());
                false
            }
            _ => true,
        }
    }

    /// Open the form for a new member, unless the open form has unsaved values.
    pub fn add(&mut self) {
        if !self.may_leave() {
            return;
        }
        let form = Form {
            level: "1".into(),
            ..Form::default()
        };
        self.form = Some(Draft {
            of: None,
            saved: form.clone(),
            form,
            error: None,
        });
    }

    /// Select a by-hand member, with its form open on what its note holds.
    pub fn select(&mut self, id: Uuid) {
        self.selected = Some(id);
        self.form = self.member(id).and_then(|member| {
            let entry = Entry::parse(&member.path, &member.text).ok()?;
            let form = Form::of(&entry);
            Some(Draft {
                of: Some((id, member.path.clone(), member.text.clone())),
                saved: form.clone(),
                form,
                error: None,
            })
        });
    }

    /// The DM typed `words` in a value of the open form.
    pub fn edit(&mut self, field: Field, words: &str) {
        if let Some(draft) = &mut self.form {
            draft.form.set(field, words);
            draft.error = None;
        }
    }

    /// The DM ticked or cleared Guest.
    pub fn set_guest(&mut self, guest: bool) {
        if let Some(draft) = &mut self.form {
            draft.form.guest = guest;
            draft.error = None;
        }
    }

    /// Put the form back to what the note holds now (read again, so a change from another
    /// program shows); a new member's form closes.
    pub fn discard(&mut self) {
        self.reload();
        match self.form.as_ref().and_then(|draft| draft.of.clone()) {
            Some((id, ..)) => self.select(id),
            None => self.form = None,
        }
    }

    /// Write the open form to its note. A new member's note is made; a member's note is
    /// replaced only while it still holds the bytes the form was opened from, so words that
    /// another program wrote stay. A failed save keeps the form and says why.
    pub fn save(&mut self) {
        let Some((_, root)) = self.root.clone() else {
            return;
        };
        let Some(draft) = &mut self.form else {
            return;
        };
        // The one write: a new note where none is, or a note that still holds `baseline`.
        let planned = match &draft.of {
            None => new_note(&draft.form).map(|(path, text)| (path, None, text)),
            Some((_, path, baseline)) => edited_note(baseline, &draft.form)
                .map(|text| (path.clone(), Some(baseline.clone()), text)),
        };
        let written = planned.and_then(|(path, baseline, text)| {
            if baseline.as_deref() == Some(text.as_str()) {
                return Entry::parse(&path, &text).map(|entry| entry.id);
            }
            #[allow(
                clippy::disallowed_methods,
                reason = "a party member’s note, not a world note"
            )]
            let wrote = crate::library::write_note(&root, &path, baseline.as_deref(), &text);
            wrote.map(|entry| entry.id)
        });
        match written {
            Ok(id) => {
                self.reload();
                self.select(id);
            }
            Err(error) => draft.error = Some(error),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;

    fn form(name: &str, level: &str) -> Form {
        Form {
            name: name.into(),
            level: level.into(),
            class: "Rogue".into(),
            armor_class: "14".into(),
            max_hp: "21".into(),
            initiative: "+3".into(),
            perception: "13".into(),
            insight: "11".into(),
            investigation: String::new(),
            guest: true,
        }
    }

    /// A new member's note reads back as a by-hand member with the form's facts; an edit
    /// changes only what the form writes and keeps the DM's words.
    #[test]
    fn a_member_made_by_hand_reads_back_and_edits_keep_other_words() {
        let (path, text) = new_note(&form("Mira Vey", "3")).unwrap();
        assert_eq!(path, "Characters/Mira Vey.md");
        assert!(
            text.contains("Splat data (edit in Splat)") && !text.contains("D&D Beyond"),
            "a hand-made note is edited in Splat: {text}"
        );
        let entry = Entry::parse(&path, &text).unwrap();
        assert_eq!(
            source(&entry, Some("123")),
            Some(Source::ByHand { guest: true })
        );
        let made = facts(&entry).unwrap();
        assert_eq!(
            (
                made.level,
                made.class.as_str(),
                made.armor_class,
                made.max_hp,
                made.initiative,
                made.perception,
                made.investigation
            ),
            (
                Some(3),
                "Rogue",
                Some(14),
                Some(21),
                Some(3),
                Some(13),
                None
            )
        );
        assert_eq!(Form::of(&entry), form("Mira Vey", "3"));
        // The same note elsewhere in the campaign is not a member: the Party page reads only
        // its folder, and the encounters agree.
        for elsewhere in ["World/Mira Vey.md", "Retired/Characters/Mira Vey.md"] {
            let elsewhere = Entry::parse(elsewhere, &text).unwrap();
            assert_eq!(source(&elsewhere, None), None, "{}", elsewhere.path);
        }

        let with_words = text.replace("# Mira Vey", "# Mira Vey\n\nKeep these words.");
        let with_words = if with_words == text {
            format!("{text}\nKeep these words.\n")
        } else {
            with_words
        };
        let mut changed = form("Mira Vey", "4");
        changed.guest = false;
        changed.perception.clear();
        let after = edited_note(&with_words, &changed).unwrap();
        assert!(after.contains("Keep these words."), "{after}");
        let entry = Entry::parse(&path, &after).unwrap();
        assert_eq!(facts(&entry).unwrap().level, Some(4));
        assert_eq!(facts(&entry).unwrap().perception, None);
        assert_eq!(source(&entry, None), Some(Source::ByHand { guest: false }));
    }

    #[test]
    fn the_form_names_its_first_wrong_value() {
        assert_eq!(form("", "3").problem().as_deref(), Some("Enter a name."));
        assert_eq!(
            form("A", "21").problem().as_deref(),
            Some("Level must be a whole number from 1 to 20.")
        );
        let mut no_ac = form("A", "2");
        no_ac.armor_class.clear();
        assert_eq!(no_ac.problem().as_deref(), Some("Enter armor class."));
        let mut bad = form("A", "2");
        bad.insight = "x".into();
        assert_eq!(
            bad.problem().as_deref(),
            Some("Passive Insight must be a whole number from 1 to 50.")
        );
        let mut huge = form("A", "2");
        huge.max_hp = "99999999999999999999".into();
        assert_eq!(
            huge.problem().as_deref(),
            Some("Hit points must be a whole number from 1 to 9,999.")
        );
        huge.max_hp = "10000".into();
        assert_eq!(
            huge.problem().as_deref(),
            Some("Hit points must be a whole number from 1 to 9,999."),
            "the top limit"
        );
        assert_eq!(form("A", "2").problem(), None);
    }

    /// A note that does not parse, and two copies of one member, each stop only themselves and
    /// are named; the other members stay.
    #[test]
    fn a_wrong_note_stops_only_itself() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join(FOLDER);
        std::fs::create_dir_all(&folder).unwrap();
        let (_, good) = new_note(&form("Ana", "2")).unwrap();
        let (_, copied) = new_note(&form("Bex", "2")).unwrap();
        std::fs::write(folder.join("Ana.md"), &good).unwrap();
        std::fs::write(folder.join("Bex.md"), &copied).unwrap();
        std::fs::write(folder.join("Bex (conflict).md"), &copied).unwrap();
        let broken = good.replace("level: 2", "level: two").replace(
            &Entry::parse("a.md", &good).unwrap().id.to_string(),
            &Uuid::new_v4().to_string(),
        );
        assert_ne!(broken, good, "the fixture breaks the level");
        std::fs::write(folder.join("Cal.md"), broken).unwrap();
        // Readable, with hit points the form refuses: the reader keeps to the form's check.
        let (_, huge) = new_note(&form("Dee", "2")).unwrap();
        let huge = huge.replace("value: 21", "value: 1000000000000");
        assert!(huge.contains("1000000000000"), "the fixture sets the hit points");
        std::fs::write(folder.join("Dee.md"), huge).unwrap();
        std::fs::write(folder.join("Notes.md"), "Not a character.\n").unwrap();
        let read = read(root.path());
        assert_eq!(
            read.members
                .iter()
                .map(|m| m.facts.name.as_str())
                .collect::<Vec<_>>(),
            ["Ana"],
            "only the readable member with one copy"
        );
        let mut faults: Vec<_> = read.faults.iter().map(|f| f.path.as_str()).collect();
        faults.sort();
        assert_eq!(
            faults,
            [
                "Characters/Bex (conflict).md",
                "Characters/Bex.md",
                "Characters/Cal.md",
                "Characters/Dee.md"
            ]
        );
        let dee = read.faults.iter().find(|f| f.path == "Characters/Dee.md");
        assert_eq!(
            dee.map(|f| f.reason.as_str()),
            Some("Hit points must be a whole number from 1 to 9,999."),
            "the reader names the value the form would refuse"
        );
    }

    /// A save replaces the note only while it holds the bytes the form was opened from: an
    /// outside change stays, and the form keeps the DM's values with the reason.
    #[test]
    fn a_save_keeps_an_outside_change() {
        let root = tempfile::tempdir().unwrap();
        let mut party = ByHand::default();
        party.sync(Some((Uuid::new_v4(), root.path().to_path_buf())));
        party.add();
        for (field, words) in [
            (Field::Name, "Ana"),
            (Field::Level, "2"),
            (Field::ArmorClass, "15"),
            (Field::MaxHp, "18"),
        ] {
            party.edit(field, words);
        }
        party.save();
        assert_eq!(party.form.as_ref().and_then(|d| d.error.clone()), None);
        let id = party.members()[0].id;
        assert_eq!(party.selected, Some(id));
        party.edit(Field::Level, "3");
        let file = root.path().join("Characters/Ana.md");
        let outside = format!(
            "{}\nWords from another program.\n",
            std::fs::read_to_string(&file).unwrap()
        );
        std::fs::write(&file, &outside).unwrap();
        party.save();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            outside,
            "the outside words stay"
        );
        let draft = party.form.as_ref().unwrap();
        assert!(draft.error.is_some(), "the save says why");
        assert_eq!(draft.form.level, "3", "the DM’s value stays");
    }
}
