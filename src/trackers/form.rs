//! Tracker definitions live in the rule note. Only values and rolls belong in the ledger.
#[path = "form/note.rs"]
mod note;

use super::{
    Amount, Definition, Does, RuleSource, Rules, Start, reminder, validate_day_mark,
    validate_definition,
};
use crate::{Splat, design, hermetic, library};
use note::{Members, Piece};
use serde::{Deserialize, Serialize};
use serde_yaml_ng::Value;
use splat_campaign::file_batch;
use splat_content::{
    content::{Entry, map as mapping},
    recovery::{Checkpoint, Drafts, Editor, key},
};
use uuid::Uuid;

const CHANGED: &str = "The house rules changed. Check the note before you try again.";
#[derive(Clone, Copy)]
pub struct Field(usize, pub &'static str);

pub const NAME: Field = Field(0, "Name");
pub const START: Field = Field(1, "Start");
pub const GOAL: Field = Field(2, "Goal");
pub const BUTTONS: [(Field, Field); 2] = [
    (Field(3, "Button 1"), Field(4, "Change 1")),
    (Field(5, "Button 2"), Field(6, "Change 2")),
];
pub const AT: Field = Field(7, "Remind me at");
pub const MESSAGE: Field = Field(8, "Message");

#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Fields([Option<String>; 9]);

impl Fields {
    fn set(&mut self, field: Field, value: impl Into<String>) {
        self.0[field.0] = Some(value.into());
    }

    pub fn get(&self, field: Field) -> Option<&str> {
        self.0[field.0].as_deref()
    }
}

#[derive(Default)]
pub struct Forms {
    pub drafts: Vec<Form>,
    pub open: Option<usize>,
    pub error: Option<(String, Option<Uuid>)>,
    pub acts: design::Acts<Splat>,
    editor: Editor,
    checkpoint: Checkpoint<u64>,
    revision: u64,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Form {
    pub key: String,
    pub original: Option<(Uuid, String)>,
    pub fields: Fields,
    initial: Fields,
}

impl Forms {
    pub fn blocked(&self) -> Option<&str> {
        match &self.error {
            Some((why, Some(_))) => Some(why),
            _ => None,
        }
    }

    pub fn release(&mut self) {
        *self = Self {
            acts: std::mem::take(&mut self.acts),
            ..Self::default()
        };
    }

    pub fn recover(&mut self, drafts: &mut Drafts) {
        let (claim, saved) = drafts.claim::<Vec<Form>>(&self.editor, key::TRACKER_FORMS);
        if let Some(saved) = saved {
            self.drafts.extend(saved);
        }
        let dirty = || self.drafts.iter().filter(|form| form.dirty());
        self.checkpoint
            .capture(claim, drafts, dirty().next().map(|_| self.revision), || {
                dirty().collect::<Vec<_>>()
            });
    }

    fn draft(&self, note: Uuid, key: &str) -> Option<usize> {
        self.drafts.iter().position(|form| {
            form.key == key && form.original.as_ref().is_some_and(|(id, _)| *id == note)
        })
    }

    fn require_no_draft(&self, note: Uuid, key: &str) -> Result<(), String> {
        if self.draft(note, key).is_some() {
            return Err("Finish or discard the tracker draft first.".into());
        }
        Ok(())
    }

    pub fn begin(&mut self, form: Form) {
        self.drafts.push(form);
        self.resume(self.drafts.len() - 1);
    }

    pub fn resume(&mut self, at: usize) {
        self.error = None;
        self.open = Some(at);
    }

    pub fn type_in(&mut self, field: Field, words: &str) {
        if let Some(form) = self.open.and_then(|at| self.drafts.get_mut(at)) {
            self.error.take_if(|(_, note)| note.is_none());
            self.revision += 1;
            form.fields.set(field, words);
        }
    }

    pub fn close(&mut self, saved: bool) {
        if let Some(at) = self.open.take()
            && (saved || !self.drafts[at].dirty())
        {
            self.drafts.remove(at);
            self.revision += 1;
        }
        self.error = None;
    }

    pub fn discard(&mut self) {
        let Some(at) = self.open else { return };
        let form = self.drafts[at].clone();
        let title = form.title().to_owned();
        self.close(true);
        self.acts
            .discarded(format!("draft-{}", form.owner()), title, move |app| {
                if let Some((note, _)) = form.original {
                    app.offer_tracker_note(format!("draft-{}", form.owner()), note);
                    check_owner(&app.checked_rules()?, note, &form.key)?;
                }
                let forms = &mut app.tracker_forms;
                if forms
                    .drafts
                    .iter()
                    .any(|other| other.owner() == form.owner())
                {
                    return Err("There is a newer draft.".into());
                }
                forms.drafts.push(form.clone());
                forms.revision += 1;
                Ok(())
            });
    }
}

impl Form {
    pub fn owner(&self) -> String {
        self.original
            .as_ref()
            .map_or_else(|| self.key.clone(), |(id, _)| format!("{id}/{}", self.key))
    }

    pub fn new() -> Self {
        let mut fields = Fields::default();
        fields.set(NAME, "");
        fields.set(START, "0");
        fields.set(GOAL, "");
        fields.set(AT, "");
        fields.set(MESSAGE, "");
        for ((label, amount), n) in BUTTONS.into_iter().zip([1, -1]) {
            fields.set(label, "");
            fields.set(amount, design::signed(n));
        }
        Self {
            key: format!("tracker_{}", hermetic::new_uuid().simple()),
            original: None,
            initial: fields.clone(),
            fields,
        }
    }

    fn edit(key: &str, note: Uuid, piece: &Piece, def: &Definition) -> Self {
        let mut fields = Fields::default();
        fields.set(NAME, &def.name);
        fields.set(GOAL, def.goal.map(|n| n.to_string()).unwrap_or_default());
        if let Start::Value(start) = def.start {
            fields.set(START, start.to_string());
        }
        let simple = |q: &super::Quick| match q.does {
            Does::Add {
                add: Amount::Number(n),
                table: None,
            } => Some(design::signed(n)),
            _ => None,
        };
        if def.quick.len() <= BUTTONS.len() && def.quick.iter().all(|q| simple(q).is_some()) {
            for (at, (label, amount)) in BUTTONS.into_iter().enumerate() {
                let q = def.quick.get(at);
                let number = q.and_then(simple).unwrap_or_default();
                let name = q
                    .filter(|q| q.label != number)
                    .map_or("", |q| q.label.as_str());
                fields.set(label, name);
                fields.set(amount, number);
            }
        }
        // Count marks in the note. Two at one value give one notice but still need both texts.
        let marks = piece.value.get("marks").and_then(Value::as_sequence);
        if marks.is_none_or(|marks| marks.len() <= 1)
            && def
                .marks
                .iter()
                .all(|m| m.changes.is_empty() && m.tables.is_empty() && !m.say.contains('\n'))
        {
            let mark = def.marks.first();
            fields.set(AT, mark.map(|m| m.at.to_string()).unwrap_or_default());
            fields.set(
                MESSAGE,
                mark.filter(|m| m.say != reminder(&def.name, m.at))
                    .map_or("", |m| m.say.as_str()),
            );
        }
        Self {
            key: key.into(),
            original: Some((note, piece.raw.clone())),
            initial: fields.clone(),
            fields,
        }
    }

    pub fn dirty(&self) -> bool {
        self.fields != self.initial
    }

    pub fn name(&self) -> &str {
        self.fields.get(NAME).unwrap_or_default().trim()
    }

    pub fn saved_name(&self) -> Option<&str> {
        self.original.as_ref()?;
        self.initial.get(NAME)
    }

    pub fn title(&self) -> &str {
        match self.name() {
            "" => self.saved_name().unwrap_or("New tracker"),
            name => name,
        }
    }

    fn changes(&self) -> Result<Vec<(&'static str, Option<Value>)>, String> {
        let text = |key| self.fields.get(key).unwrap_or_default().trim();
        let changed =
            |field| self.original.is_none() || self.fields.get(field) != self.initial.get(field);
        let number = |key: Field| {
            design::parse_signed(text(key))
                .ok_or_else(|| format!("Enter a whole number for {}.", key.1))
        };
        let name = self.name();
        if name.is_empty() {
            return Err("Give the tracker a name.".into());
        }
        let mut changes = Vec::new();
        if changed(NAME) {
            changes.push(("name", Some(Value::from(name))));
        }
        if changed(START) {
            changes.push(("start", Some(number(START)?.into())));
        }
        if changed(GOAL) {
            let goal = (!text(GOAL).is_empty()).then(|| number(GOAL)).transpose()?;
            changes.push(("goal", goal.map(Value::from)));
        }
        if BUTTONS.iter().any(|&(a, b)| changed(a) || changed(b)) {
            let mut quick = Vec::new();
            for (label, amount) in BUTTONS {
                if text(label).is_empty() && text(amount).is_empty() {
                    continue;
                }
                let n = number(amount)?;
                let label = if text(label).is_empty() {
                    design::signed(n)
                } else {
                    text(label).to_owned()
                };
                quick.push(mapping([("label", label.into()), ("add", n.into())]));
            }
            changes.push((
                "quick",
                (!quick.is_empty()).then_some(Value::Sequence(quick)),
            ));
        }
        if changed(AT)
            || changed(MESSAGE)
            || (changed(NAME) && !text(AT).is_empty() && text(MESSAGE).is_empty())
        {
            let mut marks = None;
            if !text(AT).is_empty() || !text(MESSAGE).is_empty() {
                let at = number(AT)?;
                let say = if text(MESSAGE).is_empty() {
                    reminder(name, at)
                } else {
                    text(MESSAGE).to_owned()
                };
                let mark = mapping([("at", at.into()), ("say", say.into())]);
                marks = Some(Value::Sequence(vec![mark]));
            }
            changes.push(("marks", marks));
        }
        Ok(changes)
    }
}

fn check_owner(rules: &Rules, note: Uuid, key: &str) -> Result<(), String> {
    if rules
        .trackers
        .iter()
        .any(|t| t.key == key && t.note == note && t.def.is_ok())
    {
        Ok(())
    } else {
        Err(CHANGED.into())
    }
}

fn check_removal(mut rules: Rules, key: &str) -> Result<(), String> {
    rules.trackers.retain(|t| t.key != key);
    for tracker in &rules.trackers {
        if let Ok(def) = &tracker.def
            && validate_definition(def, &rules).is_err()
        {
            return Err(format!(
                "“{}” uses this tracker. Change that rule first.",
                def.name
            ));
        }
    }
    for day in &rules.day_marks {
        if let Ok(def) = &day.def
            && validate_day_mark(def, &rules).is_err()
        {
            return Err(format!(
                "“{}” uses this tracker. Change that rule first.",
                def.title()
            ));
        }
    }
    Ok(())
}

impl Splat {
    fn members(&self, note: Uuid, key: &str) -> Result<Members, String> {
        let index = self.lookup.index().ok_or(CHANGED)?;
        let (entry, private) = index.note(note).ok_or(CHANGED)?;
        if !private {
            return Err(
                "This tracker belongs to a package. Copy the rule into the campaign first.".into(),
            );
        }
        let path = entry.path.clone();
        if index.files_with_id(note).len() != 1 {
            return Err(format!(
                "There is another copy of {path}. Keep one copy first."
            ));
        }
        if self.world_note_unsaved(note) || self.library.has_draft_at(&path) {
            return Err(format!(
                "Save or discard the other changes to {path} first."
            ));
        }
        let campaign = self.campaigns.active_campaign().ok_or(CHANGED)?;
        let file = library::note_path(&campaign.path, &path)?;
        let text =
            std::fs::read_to_string(&file).map_err(splat_content::file_fault::on_read(&file))?;
        let entry = Entry::parse(&path, &text).map_err(|why| format!("{path}: {why}"))?;
        if entry.id != note || !super::is_house_rule_note(&entry) {
            return Err(format!("{} changed. {CHANGED}", path));
        }
        Members::read(campaign, text, entry, key).map_err(|why| format!("{path}: {why}"))
    }

    fn checked_rules(&self) -> Result<Rules, String> {
        let rules = self.trackers.rules_now();
        if let Some(why) = rules.unreadable {
            return Err(why);
        }
        if !rules.same_definitions(&self.trackers.rules) {
            return Err(CHANGED.into());
        }
        Ok(rules)
    }

    fn tracker_notes<'a>(&'a self, key: &'a str) -> impl Iterator<Item = Members> + 'a {
        let rules = &self.trackers.rules;
        let mut seen = std::collections::HashSet::new();
        rules
            .trackers
            .iter()
            .map(|t| t.note)
            .chain(rules.empty_notes.iter().map(|(id, _)| *id))
            .chain(rules.day_marks.iter().map(|d| d.note))
            .filter(move |id| seen.insert(*id))
            .filter_map(move |id| self.members(id, key).ok())
    }

    /// On opening or resuming a form, and when the notes were read again. Save checks the file.
    pub(crate) fn tracker_comment(&self) -> Option<(String, Option<Uuid>)> {
        let forms = &self.tracker_forms;
        let form = forms.drafts.get(forms.open?)?;
        let members = match &form.original {
            Some((note, _)) => self.members(*note, &form.key).ok()?,
            None => self
                .tracker_notes(&form.key)
                .find(|note| note.accepts(&form.key))?,
        };
        Some((members.editable().err()?, Some(members.entry.id)))
    }

    pub(crate) fn edit_tracker(
        &mut self,
        note: Uuid,
        key: &str,
        delete: bool,
    ) -> Result<(), String> {
        if delete {
            self.tracker_forms.require_no_draft(note, key)?;
        } else if let Some(at) = self.tracker_forms.draft(note, key) {
            self.tracker_forms.resume(at);
            return Ok(());
        }
        let rules = self.checked_rules()?;
        let def = rules.def(key).ok_or(CHANGED)?;
        let members = self.members(note, key)?;
        let piece = members.piece.as_ref().ok_or(CHANGED)?;
        if delete {
            let name = def.name.clone();
            check_removal(rules, key)?;
            let old = piece.clone();
            members.write(key, None)?;
            let result = format!("Deleted “{name}”.");
            self.tracker_change(note, key, Some(old), None, None, result);
        } else {
            self.tracker_forms.begin(Form::edit(key, note, piece, def));
        }
        Ok(())
    }

    pub(crate) fn save_tracker(&mut self) -> Result<String, String> {
        let form = &self.tracker_forms.drafts[self.tracker_forms.open.ok_or(CHANGED)?];
        let key = form.key.clone();
        let rules = self.checked_rules()?;
        let changes = form.changes()?;
        if changes.is_empty() {
            self.tracker_forms.close(true);
            return Ok(key);
        }
        let validate = |value: &Value| {
            let def: Definition =
                serde_yaml_ng::from_value(value.clone()).map_err(|why| why.to_string())?;
            validate_definition(&def, &rules)
        };
        let (note, before, after, made) = if let Some((id, original)) = &form.original {
            check_owner(&rules, *id, &key)?;
            let members = self.members(*id, &key)?;
            let Some(before) = members.piece.as_ref().filter(|p| &p.raw == original) else {
                return Err(format!(
                    "{} changed. Your draft is still here.",
                    members.entry.path
                ));
            };
            let after = before
                .edit(&key, &changes)
                .map_err(|why| format!("{}: {why}", members.entry.path))?;
            validate(&after.value)?;
            members.write(&key, Some(&after))?;
            (*id, members.piece, after, None)
        } else {
            let value = new_value(changes);
            validate(&value)?;
            let destination = self
                .tracker_notes(&key)
                .find_map(|members| Some((members.entry.id, members.insert(&key, &value)?)));
            if let Some((id, after)) = destination {
                (id, None, after?, None)
            } else {
                let after = Piece::new(&key, value.clone(), ">   ")?;
                let data = mapping([("trackers", mapping([(&key, value)]))]);
                let campaign = self.campaigns.active_campaign().ok_or(CHANGED)?;
                if let Some(reason) = self.encounters.make_house_rule_blocked() {
                    return Err(reason.into());
                }
                let made = splat_encounters_ui::encounter_settings::make_house_rule_note(
                    &campaign,
                    Some(data),
                )?;
                (made.entry.id, None, after, Some(made.act))
            }
        };
        let word = if before.is_some() {
            "Updated"
        } else {
            "Created"
        };
        let message = format!("{word} “{}”.", form.name());
        self.tracker_forms.close(true);
        self.tracker_change(note, &key, before, Some(after), made, message);
        Ok(key)
    }

    fn tracker_change(
        &mut self,
        note: Uuid,
        key: &str,
        before: Option<Piece>,
        after: Option<Piece>,
        mut made: Option<file_batch::FileAct>,
        message: String,
    ) {
        let key = key.to_owned();
        let undo = match (&before, &after) {
            (None, _) => "Undo new tracker",
            (_, None) => "Undo delete tracker",
            _ => "Undo edit tracker",
        };
        let object = format!("{note}/{key}");
        let written = after.as_ref().map(|piece| piece.raw.as_str().into());
        let (mut from, mut to) = (after, before);
        let acts = &mut self.tracker_forms.acts;
        acts.swap(object.clone(), message, undo, move |app| {
            app.offer_tracker_note(object.clone(), note);
            app.tracker_forms.require_no_draft(note, &key)?;
            app.tracker_swap(note, &key, (&from, &to), &mut made)?;
            std::mem::swap(&mut from, &mut to);
            app.tracker_changed();
            Ok(())
        });
        if let Some(text) = written {
            acts.keep_redo(design::acts::RedoWords::Retry(text));
        }
        self.tracker_changed();
    }

    /// Undo and Redo put the exact words of one side in the place of the other. The note that Splat
    /// made for the tracker goes and comes back with it.
    fn tracker_swap(
        &mut self,
        note: Uuid,
        key: &str,
        (from, to): (&Option<Piece>, &Option<Piece>),
        made: &mut Option<file_batch::FileAct>,
    ) -> Result<(), String> {
        let used = |rules: &Rules| {
            rules.trackers.iter().any(|t| t.key == key)
                || rules.day_marks.iter().any(|d| d.key == key)
        };
        const USED: &str = "Another rule now uses that tracker’s key.";
        // The Undo took the whole note away, so there are no members to read.
        let away = |made: &&mut file_batch::FileAct| made.files().iter().any(|f| f.after.is_none());
        if let Some(made) = made.as_mut().filter(away) {
            let campaign = self.campaigns.active_campaign().ok_or(CHANGED)?;
            let mut files = made.files().iter();
            if !files.all(|file| file.path.starts_with(&campaign.path)) {
                return Err(CHANGED.into());
            }
            if used(&self.checked_rules()?) {
                return Err(USED.into());
            }
            return made.swap();
        }
        let members = self.members(note, key)?;
        members.editable()?;
        if members.piece.as_ref().map(|p| &p.raw) != from.as_ref().map(|p| &p.raw) {
            return Err(format!(
                "{} changed. The tracker stayed as it is.",
                members.entry.path
            ));
        }
        let rules = self.checked_rules()?;
        let mut trackers = rules.trackers.iter();
        if to.is_none() && trackers.any(|t| t.note == note && t.key == key) {
            check_removal(rules, key)?;
        } else if from.is_none()
            && (super::history::in_play(&rules, note)
                || rules.empty_notes.iter().any(|(id, _)| *id == note))
            && used(&rules)
        {
            return Err(USED.into());
        }
        match made {
            Some(made)
                if made.files().iter().any(|file| file.path == members.file())
                    && made.verify().is_ok() =>
            {
                made.swap()
            }
            _ => members.write(key, to.as_ref()),
        }
    }

    fn offer_tracker_note(&mut self, result: String, note: Uuid) {
        let index = self.lookup.index();
        let acts = &mut self.tracker_forms.acts;
        acts.withdraw(&result, "Open note");
        if index.is_some_and(|index| index.note(note).is_some()) {
            acts.offer_on(result, "Open note", move |app: &mut Self| {
                app.lookup.open_id(note)
            });
        }
    }

    fn tracker_changed(&mut self) {
        self.read_files_again();
        self.encounters.reload();
    }
}

fn new_value(changes: Vec<(&str, Option<Value>)>) -> Value {
    Value::Mapping(
        changes
            .into_iter()
            .filter_map(|(k, v)| Some((k.into(), v?)))
            .collect(),
    )
}
