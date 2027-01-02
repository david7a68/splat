//! The creature form beside the roster: a made-up creature, a campaign copy, or an own creature.

use super::*;
use crate::content_workspace::{CopyPlan, CopySource};
use crate::encounter_run::ad_hoc;
use crate::file_batch::FileAct;
use splat::content::challenge::Rating;
use splat_content_ui::file_act::save_entry;
use std::rc::{Rc, Weak};

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CreatureFields {
    pub name: String,
    pub hp: String,
    pub armor_class: String,
    pub initiative: String,
    pub cr: String,
    pub body: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CreatureField {
    Name,
    Hp,
    ArmorClass,
    Initiative,
    Cr,
    Body,
}

/// Where the copy goes when it is saved.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CopyTo {
    Row(String),
    NewRow,
    Choose,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Copy {
    to: CopyTo,
    was: EntryRef,
    from: Uuid,
    from_name: String,
    /// The text of the creature that the DM copied. None: the DM knows that it is gone.
    from_text: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct CreatureDraft {
    /// Empty until the creature has a file.
    pub path: String,
    source: String,
    /// The source keeps its identity for the lifetime of this draft.
    #[serde(skip)]
    identity: OnceLock<Option<Uuid>>,
    pub fields: CreatureFields,
    saved: CreatureFields,
    copy: Option<Copy>,
    #[serde(skip)]
    pub(super) disk: disk::Conflict,
    /// The DM keeps the form although its file is gone: the save writes the file again.
    gone: bool,
    #[serde(skip)]
    pub error: Option<String>,
    #[serde(skip)]
    pub focus: Option<CreatureField>,
}

const FOLDER: &str = "Creatures";

enum SaveCreature {
    Check,
    Confirm,
}

fn with_body(text: &str, body: &str) -> String {
    let Some((front, _)) = splat_content::split_note(text) else {
        return text.to_owned();
    };
    format!("{}\n\n{}\n", front.trim_end(), body.trim_end())
}

fn initiative_of(typed: &str) -> Result<i64, String> {
    let typed = typed.trim();
    let bonus = typed.strip_prefix('+').unwrap_or(typed);
    if bonus.is_empty() {
        return Ok(0);
    }
    let bonus = bonus
        .parse()
        .ok()
        .filter(|bonus| (-20..=40).contains(bonus));
    bonus.ok_or_else(|| "Initiative must be a whole number from -20 to +40, such as +2.".into())
}

impl CreatureDraft {
    fn on_disk(&self) -> bool {
        !self.is_new() && !self.gone && self.copy.is_none()
    }

    pub(super) fn check_disk(&mut self, files: &disk::Files<'_>) -> Result<(), String> {
        let what = ("creature", self.fields.name.as_str());
        let seen = self.on_disk().then_some(self.source.as_str());
        self.disk.check(files, &mut self.path, seen, what)
    }

    fn confirmed(&mut self, files: &disk::Files<'_>) -> Result<disk::Change, String> {
        let id = self.id().ok_or("Open the original creature first.")?;
        self.disk.confirmed(files, &mut self.path, id, "creature")
    }

    fn made_up() -> Self {
        let id = Uuid::new_v4();
        Self {
            path: String::new(),
            identity: OnceLock::new(),
            source: format!(
                "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: creature\nsplat_name: New creature\n---\n"
            ),
            fields: CreatureFields::default(),
            saved: CreatureFields::default(),
            copy: None,
            disk: Default::default(),
            gone: false,
            error: None,
            focus: Some(CreatureField::Name),
        }
    }

    fn of(path: &str, source: String, focus: CreatureField) -> Result<Self, String> {
        let entry = Entry::parse(path, &source)?;
        let stat = |name| entry.stat(name).map_or_else(String::new, |n| n.to_string());
        let initiative = entry.stat("initiative");
        let cr = crate::library::presentation::challenge_text(&entry);
        let fields = CreatureFields {
            hp: stat("max_hp"),
            armor_class: stat("armor_class"),
            initiative: initiative.map_or_else(String::new, |bonus| format!("{bonus:+}")),
            cr: cr
                .and_then(|text| text.split_whitespace().next())
                .unwrap_or_default()
                .to_owned(),
            body: entry.body.trim().to_owned(),
            name: entry.name.clone(),
        };
        Ok(Self {
            path: path.to_owned(),
            source,
            saved: fields.clone(),
            fields,
            focus: Some(focus),
            ..Self::made_up()
        })
    }

    pub fn dirty(&self) -> bool {
        self.copy.is_some() || self.fields != self.saved
    }

    pub fn is_new(&self) -> bool {
        self.path.is_empty()
    }

    pub fn copy_of(&self) -> Option<&str> {
        self.copy.as_ref().map(|copy| copy.from_name.as_str())
    }

    /// Keep the destination visible after an edit clears the refusal, or after a restart.
    pub fn alternate_path(&self) -> Option<&str> {
        self.copy.as_ref()?;
        (self.path.strip_suffix(".md") != Some(self.saved.name.as_str()))
            .then_some(self.path.as_str())
    }

    fn title(&self) -> &str {
        match self.fields.name.trim() {
            "" => "New creature",
            name => name,
        }
    }

    pub(super) fn id(&self) -> Option<Uuid> {
        *self.identity.get_or_init(|| note_id(&self.source))
    }

    /// The fields and a discard belong to this draft, even if its path changes.
    pub fn object(&self) -> String {
        format!("{CREATURE_DRAFT} {:?}", self.id())
    }

    /// The changed stats, when the fields can be saved.
    pub fn stats(&self) -> Result<Vec<(&'static str, i64)>, String> {
        let (now, was) = (&self.fields, &self.saved);
        if now.name.trim().is_empty() {
            return Err("Enter a name.".into());
        }
        let new = self.is_new();
        let number = |value: Option<i64>, missing: &str| value.ok_or_else(|| missing.to_owned());
        let mut stats = Vec::new();
        if new || now.hp != was.hp {
            let hp = ad_hoc::hit_points(&now.hp)?;
            stats.push(("max_hp", number(hp, "Enter the hit points.")?));
        }
        if new || now.armor_class != was.armor_class {
            let ac = ad_hoc::armor_class(&now.armor_class)?;
            stats.push(("armor_class", number(ac, "Enter the armor class.")?));
        }
        if new || now.initiative != was.initiative {
            stats.push(("initiative", initiative_of(&now.initiative)?));
        }
        let cr = now.cr.trim();
        if now.cr != was.cr && !cr.is_empty() && Rating::new(cr).is_none() {
            return Err("CR takes only a challenge rating, such as 2 or 1/4.".into());
        }
        Ok(stats)
    }

    /// The note with the changed fields, and everything else as it was.
    pub fn text(&self) -> Result<String, String> {
        self.text_on(&self.source)
    }

    /// Compare and write the same version. A field the DM did not touch comes
    /// from the reviewed file, even when that file moved.
    fn proposed(&self) -> Result<String, String> {
        let file = self
            .disk
            .change
            .as_ref()
            .and_then(|change| change.text.as_deref());
        self.text_on(file.unwrap_or(&self.source))
    }

    fn text_on(&self, source: &str) -> Result<String, String> {
        let stats = self.stats()?;
        let (now, was, new) = (&self.fields, &self.saved, self.is_new());
        let (cr, new_cr) = (now.cr.trim(), now.cr != was.cr);
        let text = if now.body == was.body {
            source.to_owned()
        } else {
            with_body(source, &now.body)
        };
        let entry = Entry::parse(if new { "new.md" } else { &self.path }, &text)?;
        let block = |field: &str| {
            let kept = entry.fields.get(field).and_then(Value::as_mapping);
            kept.cloned().unwrap_or_default()
        };
        let mut changes = Vec::new();
        if !stats.is_empty() {
            let mut fields = block("splat_stats");
            for (key, value) in stats {
                let value = Mapping::from_iter([("value".into(), value.into())]);
                fields.insert(key.into(), value.into());
            }
            changes.push(("splat_stats", Some(fields.into())));
        }
        if new || now.name != was.name {
            changes.push(("splat_name", Some(now.name.trim().into())));
        }
        if new_cr || new {
            let mut fields = block("splat_creature");
            match cr.is_empty() {
                true => fields.remove("cr_text"),
                false => fields.insert("cr_text".into(), cr.into()),
            };
            changes.push(("splat_creature", Some(fields.into())));
        }
        if changes.is_empty() {
            return Ok(text);
        }
        if new {
            // Here the changes are the whole note: stats, name and creature.
            changes.rotate_left(1);
            let owned = ["splat_id", "splat_kind"].map(|key| (key, entry.fields.get(key).cloned()));
            let all = owned.into_iter().chain(changes);
            let fields = all.filter_map(|(key, value)| Some((key.into(), value?)));
            return content::formats::write("new.md", &fields.collect(), now.body.as_str());
        }
        content::formats::patch_model(&text, &changes)
            .map_err(|why| format!("{}: {why}", self.path))
    }

    /// Meet the file as it is after a restart. `None` when it holds the draft already.
    pub(super) fn resume(mut self, snapshot: &Snapshot) -> Option<Self> {
        if let Some((path, text)) = self.id().and_then(|id| snapshot.own_file(id)) {
            if self.text().as_ref() == Ok(&text) {
                return None;
            }
            if self.is_new() || self.copy.is_some() {
                self.path = path.into();
                self.copy = None;
            }
        }
        Some(self)
    }
}

impl Open {
    /// The next Save puts the copy in this row, so the row cannot take one more.
    pub(super) fn copying_row(&self) -> Option<&str> {
        match &self.creature.as_ref()?.copy.as_ref()?.to {
            CopyTo::Row(key) => Some(key),
            _ => None,
        }
    }
}

/// The step owns these references for exactly as long as it can restore the roster.
pub(super) struct HeldRoster {
    ids: Vec<Uuid>,
    action: String,
    redo: Option<design::ResultOrder>,
}

impl HeldRoster {
    fn reason(&self) -> String {
        format!(
            "“{}” can restore a removed row that uses this creature.",
            self.action
        )
    }
}

impl Encounters {
    pub(super) fn creature_ids<'a>(&self, rows: impl Iterator<Item = &'a Row>) -> Vec<Uuid> {
        let catalogue = self
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.catalogue.as_ref());
        rows.flat_map(|row| row.roster_ids(catalogue)).collect()
    }

    pub(super) fn hold_roster(
        &mut self,
        ids: Vec<Uuid>,
        action: String,
        redo: Option<design::ResultOrder>,
    ) -> Rc<HeldRoster> {
        let held = Rc::new(HeldRoster { ids, action, redo });
        self.held_rosters.retain(|item| item.strong_count() > 0);
        self.held_rosters.push(Rc::downgrade(&held));
        held
    }

    /// Hold dependencies only while this step has the missing roster. A refusal
    /// leaves both the roster and the next direction where they were.
    pub(super) fn roster_swap(
        &mut self,
        object: String,
        words: String,
        label: String,
        ids: Vec<Uuid>,
        mut exchange: impl FnMut(&mut Self, bool) -> Result<(), String> + 'static,
    ) {
        let mut held = Some(self.hold_roster(ids.clone(), label.clone(), None));
        self.acts.swap(
            object,
            words,
            label.clone(),
            design::acts::Redo::NoWords,
            move |world| {
                let restoring = held.is_some();
                exchange(world, restoring)?;
                held = (!restoring).then(|| world.hold_roster(ids.clone(), label.clone(), None));
                Ok(())
            },
        );
    }

    fn restorable_rosters(&self) -> impl Iterator<Item = Rc<HeldRoster>> {
        // A new edit ends Redo even before the keyboard prunes expired steps.
        // Gather the live steps once, only if a held roster needs Redo.
        let pending = std::cell::LazyCell::new(move || {
            let rows = self
                .editors_and_history()
                .flat_map(|open| open.row_acts.pending_redos());
            self.acts
                .pending_redos()
                .chain(rows)
                .map(|act| act.id)
                .collect::<HashSet<_>>()
        });
        self.held_rosters
            .iter()
            .filter_map(Weak::upgrade)
            .filter(move |held| held.redo.is_none_or(|step| pending.contains(&step)))
    }

    fn needed_for_undo(&self, id: Uuid) -> Option<String> {
        self.restorable_rosters()
            .find(|held| held.ids.contains(&id))
            .map(|held| held.reason())
    }

    /// Refresh the shared World readers' guard before this file action.
    pub fn protect_rosters(&self) {
        self.world_texts
            .set_rosters(self.protected_rosters(&Default::default()));
    }

    pub fn draft_uses_creature(&self, id: Uuid) -> Option<String> {
        self.draft_uses_except(&[id], &Default::default())
    }

    pub fn draft_uses_except(&self, ids: &[Uuid], restored: &HashSet<&Path>) -> Option<String> {
        let protected = self.protected_rosters(restored);
        ids.iter()
            .find_map(|id| protected.get(id).map(ToString::to_string))
    }

    /// Each ID and the first roster or history step that needs it at this press.
    /// A file restored in the same step still counts if it has unsaved changes.
    fn protected_rosters(&self, restored: &HashSet<&Path>) -> HashMap<Uuid, Rc<str>> {
        let restored = |path: &str| {
            !restored.is_empty()
                && self
                    .active
                    .as_ref()
                    .is_some_and(|campaign| restored.contains(campaign.path.join(path).as_path()))
        };
        let mut protected = HashMap::new();
        for open in self.editors() {
            let encounter = open
                .draft
                .iter()
                .map(|d| &d.doc)
                .filter(|doc| !restored(&doc.path) || doc.dirty())
                .map(|doc| (&doc.name, &doc.rows));
            let groups = open
                .groups()
                .filter(|g| !restored(&g.path) || g.dirty())
                .chain(open.draft.iter().flat_map(|d| &d.deleted))
                .map(|g| (&g.name, &g.rows));
            for (name, rows) in encounter.chain(groups) {
                let name = shown_name(name);
                let place = if open.id() == self.open.id() {
                    "open"
                } else {
                    "parked"
                };
                let why: Rc<str> = format!(
                    "The {place} roster uses this creature in “{name}”. Undo the addition or remove the creature from the roster first."
                ).into();
                for id in rows.iter().flat_map(|row| row.roster_ids(None)) {
                    protected.entry(id).or_insert_with(|| why.clone());
                }
            }
        }
        for held in self.restorable_rosters() {
            let why: Rc<str> = held.reason().into();
            for &id in &held.ids {
                protected.entry(id).or_insert_with(|| why.clone());
            }
        }
        protected
    }

    pub fn creature_form(&self) -> Option<&CreatureDraft> {
        self.open.creature.as_ref()
    }

    pub fn creature_mut(&mut self) -> Option<&mut CreatureDraft> {
        self.open.creature.as_mut()
    }

    pub fn creature_dirty(&self) -> bool {
        self.open
            .creature
            .as_ref()
            .is_some_and(CreatureDraft::dirty)
    }

    /// The row that the copy goes to. `Choose` when that row is gone or changed.
    pub fn copy_target(&self) -> Option<CopyTo> {
        let copy = self.open.creature.as_ref()?.copy.as_ref()?;
        let was = |key: &String| self.row(key).and_then(|row| row.creature.as_ref());
        Some(match &copy.to {
            CopyTo::Row(key) if was(key) != Some(&copy.was) => CopyTo::Choose,
            to => to.clone(),
        })
    }

    pub fn copy_to_new_row(&mut self) {
        let form = self.open.creature.as_mut();
        if let Some(copy) = form.and_then(|form| form.copy.as_mut()) {
            copy.to = CopyTo::NewRow;
        }
    }

    pub fn creature_name_warning(&self) -> Option<String> {
        let (form, snapshot) = (self.open.creature.as_ref()?, self.snapshot.as_ref()?);
        let fold = |name: &str| name.trim().to_lowercase();
        let own = (!form.is_new() && form.copy.is_none()).then(|| fold(&form.saved.name));
        if own == Some(fold(&form.fields.name)) {
            return None;
        }
        snapshot.copy_names.warning(
            &form.fields.name,
            form.copy.as_ref().map(|copy| copy.from),
            &form.path,
        )
    }

    pub fn creature_disk(&self) -> Option<DiskView> {
        let form = self.open.creature.as_ref()?;
        let what = ("creature", form.fields.name.as_str());
        let mut view = form.disk.view(what, || form.proposed(), || {
            let CreatureFields { name, hp, armor_class, initiative, cr, body } = &form.fields;
            format!(
                "Name: {name}\nHit points: {hp}\nArmor class: {armor_class}\nInitiative: {initiative}\nCR: {cr}\n\nMarkdown:\n{body}"
            )
        })?;
        if let Some((path, _)) = &view.disk
            && view.differences.is_ok()
        {
            let (now, was) = (&form.fields, &form.saved);
            let fields = [
                (now.name != was.name, "Name"),
                (now.hp != was.hp, "Hit points"),
                (now.armor_class != was.armor_class, "Armor class"),
                (now.initiative != was.initiative, "Initiative"),
                (now.cr != was.cr, "CR, XP and proficiency bonus"),
                (now.body != was.body, "Markdown text including its tables"),
            ];
            let edited: Vec<_> = fields
                .into_iter()
                .filter_map(|(changed, label)| changed.then_some(label))
                .collect();
            view.facts
                .push(format!("Replace {} in {path}.", edited.join(", ")));
        }
        Some(view.with_error(form.error.as_deref()))
    }

    fn open_creature(&mut self, form: CreatureDraft) {
        if self.creature_dirty() {
            return self.fail(BLOCKED_BY_CREATURE);
        }
        self.open.creature = Some(form);
        self.pane = NarrowPane::Add;
    }

    pub fn new_creature(&mut self) {
        self.open_creature(CreatureDraft::made_up());
    }

    pub(super) fn read_creature(&mut self, id: Uuid, focus: CreatureField) -> Result<(), String> {
        let active = self.active.as_ref().ok_or(STILL_READING)?;
        let snapshot = self.snapshot.as_ref().ok_or(STILL_READING)?;
        let path = &snapshot.catalogue.entries[&id].entry.path;
        let text = disk::read(&active.path, path)?.ok_or_else(|| format!("{path} is gone."))?;
        let form = CreatureDraft::of(path, text, focus)?;
        if form.id() != Some(id) {
            return Err(format!("{path} holds another creature now."));
        }
        self.open_creature(form);
        Ok(())
    }

    /// Open the row's own creature, or a campaign copy of one from a package.
    pub fn make_it_yours(&mut self, key: &str, focus: CreatureField) {
        if let Err(why) = self.own_creature(key, focus) {
            self.fail(why);
        }
    }

    fn own_creature(&mut self, key: &str, focus: CreatureField) -> Result<(), String> {
        let active = self.active.as_ref().ok_or(STILL_READING)?;
        let snapshot = self.snapshot.as_ref().ok_or(STILL_READING)?;
        let draft = self.open.draft.as_ref().ok_or("No encounter is open.")?;
        let row = draft
            .row(key)
            .ok_or("This row is no longer in the encounter.")?;
        let was = row.creature.as_ref().ok_or("This row has no creature.")?;
        let id = snapshot.catalogue.resolve_ref(was)?;
        let indexed = &snapshot.catalogue.entries[&id];
        let entry = &indexed.entry;
        if indexed.private && indexed.owner == active.id {
            return self.visit(id, open::Destination::Creature(focus), None);
        }
        let name = matching_name(&format!("{} copy", entry.name), |name| {
            snapshot.entry_names.contains(&name.to_lowercase())
                || active.path.join(format!("{name}.md")).exists()
        });
        let text = snapshot.text_of(id);
        let source = CopySource {
            entry: entry.clone(),
            text: text.ok_or("This creature’s text is not available.")?,
            root: None,
            campaign: None,
        };
        let catalogue = &snapshot.catalogue;
        let plan = CopyPlan::prepare(&source, &active.path, Some(active.id), &name, catalogue)?;
        let mut form = CreatureDraft::of(&plan.relative, plan.text, focus)?;
        form.copy = Some(Copy {
            to: CopyTo::Row(key.to_owned()),
            was: was.clone(),
            from: id,
            from_name: entry.name.clone(),
            from_text: Some(source.text),
        });
        self.open_creature(form);
        Ok(())
    }

    pub fn save_creature(&mut self) {
        self.write_creature(SaveCreature::Check);
    }

    pub fn keep_creature(&mut self) {
        self.write_creature(SaveCreature::Confirm);
    }

    fn write_creature(&mut self, save: SaveCreature) {
        if let Err(error) = self.try_save_creature(save)
            && let Some(form) = &mut self.open.creature
        {
            form.error = Some(error);
        }
    }

    fn try_save_creature(&mut self, save: SaveCreature) -> Result<(), String> {
        let active = self.read_now()?;
        let to = self.copy_target();
        let (Some(form), Some(snapshot)) = (&mut self.open.creature, &self.snapshot) else {
            return Ok(());
        };
        if to == Some(CopyTo::Choose) {
            return Err("Choose where to put the copy first.".into());
        }
        if let Some(copy) = &mut form.copy
            && let now = snapshot.text_of(copy.from)
            && now != copy.from_text
        {
            let what = now.as_ref().map_or("is gone", |_| "changed");
            copy.from_text = now;
            return Err(format!(
                "{} {what} since you copied it. Save again to keep your copy as it is, or discard it.",
                copy.from_name
            ));
        }
        let (root, id, made_up) = (&active.path, form.id(), form.is_new());
        let name = form.title().to_owned();
        let files = disk::Files::new(root, snapshot)?;
        let baseline = match save {
            SaveCreature::Confirm => form.confirmed(&files)?.text,
            SaveCreature::Check if form.on_disk() => {
                form.check_disk(&files)?;
                Some(form.source.clone())
            }
            SaveCreature::Check if form.copy.is_some() => {
                if let Some(path) = id.and_then(|id| files.claiming(id).first()) {
                    return Err(format!("{path} already uses this creature’s identity."));
                }
                if note_path(root, &form.path)?.exists() {
                    let stem = CopyPlan::free_stem(root, &form.saved.name)?;
                    let taken = std::mem::replace(&mut form.path, format!("{stem}.md"));
                    return Err(format!(
                        "{taken} already exists. Save again to use {}.",
                        form.path
                    ));
                }
                None
            }
            SaveCreature::Check => None,
        };
        let text = form.proposed()?;
        let path = match made_up {
            true => save::note_path_for(root, FOLDER, &name, &BTreeSet::new())?,
            false => form.path.clone(),
        };
        snapshot.check_destination(&path)?;
        #[allow(clippy::disallowed_methods, reason = "this form owns the draft")]
        let act = save_entry(root, &path, baseline.as_deref(), &text)?
            .1
            .into_act();
        self.open.creature = None;
        self.read_after_write();
        self.ask_search();
        let Some(id) = id else { return Ok(()) };
        match to {
            Some(CopyTo::Row(key)) => {
                self.edit_row(&key, |row| row.creature = Some(EntryRef::id(id)))
            }
            Some(_) => {
                self.add_new(Table::Roster, id, &name, 1);
            }
            None if made_up => self.made_creature(id, name, act),
            None => self.acts.changed(format!("creature:{id}")),
        }
        Ok(())
    }

    fn made_creature(&mut self, id: Uuid, name: String, act: FileAct<Option<String>, String>) {
        let words = format!("Created “{name}”.");
        let label = format!("Undo make creature {name}");
        let added = self
            .adding()
            .and_then(|table| self.add_new(table, id, &name, 1));
        self.acts
            .done(format!("creature:{id}"), words, label, move |world| {
                let form = world.open.creature.as_ref();
                let open = form.is_some_and(|form| form.id() == Some(id));
                if open && world.creature_dirty() {
                    return Err(unsaved(&name));
                }
                world.read_for_undo(&act)?;
                let untouched = added.as_ref().and_then(|row| row.find(world));
                let files = world.snapshot.as_ref();
                if world.waiting.values().any(|open| open.uses(id, None))
                    || world.open.uses(id, untouched.as_ref())
                    || files.is_some_and(|s| s.file_uses(id))
                {
                    return Err(format!(
                        "{name} stays. An encounter or a group uses it. Remove its row and save first."
                    ));
                }
                if let Some(why) = world.needed_for_undo(id) {
                    return Err(format!("{name} stays. {why}"));
                }
                act.undo()?;
                if open {
                    world.open.creature = None;
                }
                if let Some(row) = untouched {
                    row.remove(world);
                }
                world.read_after_write();
                Ok(())
            });
    }

    /// Leave the form. What was typed stays with Undo.
    pub fn close_creature(&mut self) {
        self.ask_search();
        let Some(form) = self.open.creature.take().filter(CreatureDraft::dirty) else {
            return;
        };
        let (words, undo) = save::discarded(form.title(), false);
        let owner = self.open.id();
        let object = form.object();
        let expected = form.clone();
        let mut held = Some(form);
        self.acts.end(&object);
        self.acts.swap(
            object,
            words,
            undo,
            design::acts::Redo::NoWords,
            move |world| {
                if world.open.id() != owner {
                    return Err("Open the encounter that it was made for first.".into());
                }
                let (open, files) = world.review_files()?;
                if let Some(form) = &mut held {
                    if open.creature.as_ref().is_some_and(CreatureDraft::dirty) {
                        return Err(BLOCKED_BY_CREATURE.into());
                    }
                    if form.on_disk() {
                        form.disk
                            .observe(&files, &mut form.path, &form.source, "creature")?;
                    }
                    open.creature = held.take();
                    world.pane = NarrowPane::Add;
                } else {
                    let form = open
                        .creature
                        .as_ref()
                        .ok_or("Open the original creature first.")?;
                    if form.source != expected.source
                        || form.fields != expected.fields
                        || form.copy != expected.copy
                        || form.gone != expected.gone
                    {
                        return Err(BLOCKED_BY_CREATURE.into());
                    }
                    let mut check = expected.clone();
                    if check.disk.change.is_some() {
                        check.confirmed(&files)?;
                    } else {
                        check.check_disk(&files)?;
                    }
                    held = open.creature.take();
                    world.ask_search();
                }
                Ok(())
            },
        );
    }

    pub fn take_disk_creature(&mut self) {
        let check = self.review_files().and_then(|(open, files)| {
            let form = open
                .creature
                .as_mut()
                .ok_or("Open the original creature first.")?;
            form.confirmed(&files)
        });
        if let Err(why) = check {
            if let Some(form) = &mut self.open.creature {
                form.error = Some(why);
            }
        } else {
            self.close_creature();
        }
    }
}

pub(super) fn unsaved(name: &str) -> String {
    format!("{name} has changes that are not saved. Save or discard them first.")
}
