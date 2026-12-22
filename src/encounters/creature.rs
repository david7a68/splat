//! The creature form beside the roster: a made-up creature, a campaign copy, or an own creature.

use super::*;
use crate::content_workspace::{CopyPlan, CopySource};
use crate::encounter_run::ad_hoc;
use splat_content_ui::file_act::save_entry;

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

#[derive(Clone, Serialize, Deserialize)]
struct Copy {
    relative: String,
    encounter: Uuid,
    to: CopyTo,
    was: EntryRef,
    from: Uuid,
    from_name: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct CreatureDraft {
    /// Empty until the creature has a file.
    pub path: String,
    source: String,
    pub fields: CreatureFields,
    saved: CreatureFields,
    copy: Option<Copy>,
    #[serde(skip)]
    disk: disk::Conflict,
    /// The DM keeps the form although its file is gone: the save writes the file again.
    #[serde(default)]
    gone: bool,
    #[serde(skip)]
    pub error: Option<String>,
    #[serde(skip)]
    pub focus: Option<CreatureField>,
}

const FOLDER: &str = "Creatures";

fn with_body(text: &str, body: &str) -> String {
    let front = text.strip_prefix('\u{feff}').unwrap_or(text);
    let skipped = text.len() - front.len();
    let ends = |rest: &str| rest.is_empty() || rest.starts_with(['\n', '\r']);
    let end = front.strip_prefix("---").and_then(|rest| {
        let mut lines = rest.match_indices("\n---");
        let (at, _) = lines.find(|(at, _)| ends(&rest[at + 4..]))?;
        Some(skipped + 3 + at + 4)
    });
    end.map_or_else(
        || text.to_owned(),
        |end| format!("{}\n\n{}\n", &text[..end], body.trim_end()),
    )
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
    fn made_up() -> Self {
        let id = Uuid::new_v4();
        Self {
            path: String::new(),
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

    fn title(&self) -> &str {
        match self.fields.name.trim() {
            "" => "New creature",
            name => name,
        }
    }

    fn id(&self) -> Option<Uuid> {
        note_id(&self.source)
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
        if now.cr != was.cr && !cr.is_empty() && content::stat_blocks::challenge_xp(cr).is_none() {
            return Err("CR must be a challenge rating, such as 2 or 1/4.".into());
        }
        Ok(stats)
    }

    /// The note with the changed fields, and everything else as it was.
    pub fn text(&self) -> Result<String, String> {
        let stats = self.stats()?;
        let (now, was, new) = (&self.fields, &self.saved, self.is_new());
        let (cr, new_cr) = (now.cr.trim(), now.cr != was.cr);
        let text = if now.body == was.body {
            self.source.clone()
        } else {
            with_body(&self.source, &now.body)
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
            let old = fields.get("cr_text").and_then(Value::as_str);
            let text = match old {
                None if cr.is_empty() => None,
                None => Some(content::stat_blocks::complete_challenge(cr)),
                Some(old) => content::stat_blocks::with_challenge(old, cr),
            };
            match text {
                Some(text) => fields.insert("cr_text".into(), text.into()),
                None => fields.remove("cr_text"),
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
    }

    /// Meet the file as it is after a restart. `None` when it holds the draft already.
    pub(super) fn resume(mut self, snapshot: &Snapshot, _active: &Campaign) -> Option<Self> {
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

impl Encounters {
    pub fn creature_form(&self) -> Option<&CreatureDraft> {
        self.creature.as_ref()
    }

    pub fn creature_mut(&mut self) -> Option<&mut CreatureDraft> {
        self.creature.as_mut()
    }

    pub fn creature_dirty(&self) -> bool {
        self.creature.as_ref().is_some_and(CreatureDraft::dirty)
    }

    /// The row that the copy goes to. `Choose` when that row is gone or changed.
    pub fn copy_target(&self) -> Option<CopyTo> {
        let copy = self.creature.as_ref()?.copy.as_ref()?;
        let draft = self.draft.as_ref();
        let Some(draft) = draft.filter(|draft| draft.id == copy.encounter) else {
            return Some(CopyTo::Choose);
        };
        Some(match &copy.to {
            CopyTo::Row(key)
                if draft.row(key).and_then(|row| row.creature.as_ref()) != Some(&copy.was) =>
            {
                CopyTo::Choose
            }
            to => to.clone(),
        })
    }

    pub fn copy_to_new_row(&mut self) {
        let copy = self.creature.as_mut().and_then(|form| form.copy.as_mut());
        if let (Some(copy), Some(draft)) = (copy, &self.draft) {
            copy.encounter = draft.id;
            copy.to = CopyTo::NewRow;
        }
    }

    pub fn creature_name_warning(&self) -> Option<String> {
        let (form, snapshot) = (self.creature.as_ref()?, self.snapshot.as_ref()?);
        let fold = |name: &str| name.trim().to_lowercase();
        let own = (!form.is_new() && form.copy.is_none()).then(|| fold(&form.saved.name));
        let same = form.copy_of().map(fold) == Some(fold(&form.fields.name));
        splat_content_ui::copy_dialog::name_taken_warning(&form.fields.name, same, |name| {
            own.as_deref() != Some(name) && snapshot.entry_names.contains(name)
        })
    }

    pub fn creature_disk(&self) -> Option<DiskView> {
        let form = self.creature.as_ref()?;
        form.disk.change.as_ref()?;
        let what = ("creature", form.fields.name.as_str());
        form.disk.view(&form.text().unwrap_or_default(), what)
    }

    fn open_creature(&mut self, form: Result<CreatureDraft, String>) {
        match form {
            _ if self.creature_dirty() => self.fail(BLOCKED_BY_CREATURE),
            Ok(form) => {
                self.creature = Some(form);
                self.pane = NarrowPane::Add;
            }
            Err(error) => self.fail(error),
        }
    }

    pub fn new_creature(&mut self) {
        self.open_creature(Ok(CreatureDraft::made_up()));
    }

    /// Open the row's own creature, or a campaign copy of one from a package.
    pub fn make_it_yours(&mut self, key: &str, focus: CreatureField) {
        let form = self.own_creature(key, focus);
        self.open_creature(form);
    }

    fn own_creature(&self, key: &str, focus: CreatureField) -> Result<CreatureDraft, String> {
        let active = self.active.as_ref().ok_or(STILL_READING)?;
        let snapshot = self.snapshot.as_ref().ok_or(STILL_READING)?;
        let draft = self.draft.as_ref().ok_or("No encounter is open.")?;
        let row = draft
            .row(key)
            .ok_or("This row is no longer in the encounter.")?;
        let was = row.creature.as_ref().ok_or("This row has no creature.")?;
        let id = snapshot.catalogue.resolve_ref(was)?;
        let indexed = &snapshot.catalogue.entries[&id];
        let entry = &indexed.entry;
        if indexed.private && indexed.owner == active.id {
            let text = disk::read(&active.path, &entry.path)?;
            let text = text.ok_or_else(|| format!("{} is gone.", entry.path))?;
            return CreatureDraft::of(&entry.path, text, focus);
        }
        let name = matching_name(&format!("{} copy", entry.name), |name| {
            snapshot.entry_names.contains(&name.to_lowercase())
                || active.path.join(format!("{name}.md")).exists()
        });
        let plan = self.copy_plan(id, &name)?;
        let mut form = CreatureDraft::of(&plan.relative, plan.text, focus)?;
        form.copy = Some(Copy {
            relative: plan.relative,
            encounter: draft.id,
            to: CopyTo::Row(key.to_owned()),
            was: was.clone(),
            from: id,
            from_name: entry.name.clone(),
        });
        Ok(form)
    }

    fn copy_plan(&self, id: Uuid, name: &str) -> Result<CopyPlan, String> {
        let active = self.active.as_ref().ok_or(STILL_READING)?;
        let catalogue = &self.snapshot.as_ref().ok_or(STILL_READING)?.catalogue;
        let indexed = catalogue.entries.get(&id);
        let text = catalogue.text_of(id);
        let (indexed, text) = indexed
            .zip(text)
            .ok_or("This creature’s text is not available.")?;
        let source = CopySource {
            entry: indexed.entry.clone(),
            text,
            root: None,
            campaign: None,
        };
        CopyPlan::prepare(&source, &active.path, Some(active.id), name, "", catalogue)
    }

    pub fn save_creature(&mut self) {
        if let Err(error) = self.try_save_creature()
            && let Some(form) = &mut self.creature
        {
            form.error = Some(error);
        }
    }

    fn try_save_creature(&mut self) -> Result<(), String> {
        let (active, _) = self.read_now()?;
        let to = self.copy_target();
        let (Some(form), Some(snapshot)) = (&mut self.creature, &self.snapshot) else {
            return Ok(());
        };
        if to == Some(CopyTo::Choose) {
            return Err("Choose where to put the copy first.".into());
        }
        let (root, id, made_up) = (&active.path, form.id(), form.is_new());
        let name = form.title().to_owned();
        let act;
        if let Some(copy) = form.copy.clone() {
            let text = form.text()?;
            Entry::parse(&copy.relative, &text)?;
            let mut plan = self.copy_plan(copy.from, &name)?;
            plan.relative = copy.relative;
            plan.text = text;
            act = plan.save_act()?.1;
        } else {
            let baseline = (!made_up && !form.gone).then(|| form.source.clone());
            if baseline.is_some() {
                let files = disk::Files::new(root, snapshot)?;
                let what = ("creature", form.fields.name.as_str());
                form.disk
                    .check(&files, &mut form.path, Some(&form.source), what)?;
            }
            let text = form.text()?;
            let path = match made_up {
                true => save::note_path_for(root, FOLDER, &name, &BTreeSet::new())?,
                false => form.path.clone(),
            };
            #[allow(clippy::disallowed_methods, reason = "this form owns the draft")]
            let wrote = save_entry(root, &path, baseline.as_deref(), &text)?.1;
            act = wrote.into_act();
        }
        self.creature = None;
        self.read_after_write();
        self.focus_search = true;
        let Some(id) = id else { return Ok(()) };
        match to {
            Some(CopyTo::Row(key)) => {
                self.edit_row(&key, |row| row.creature = Some(EntryRef::id(id)))
            }
            Some(_) => self.add_new(Table::Roster, id, &name),
            None if made_up => {
                self.add_new(self.add_table_now(), id, &name);
                self.made_creature(id, name, act);
            }
            None => self.acts.changed(format!("creature:{id}")),
        }
        Ok(())
    }

    fn add_table_now(&self) -> Table {
        let roster = if self.group.is_some() {
            Roster::Group
        } else {
            Roster::Encounter
        };
        self.add_table(roster).unwrap_or(Table::Roster)
    }

    fn made_creature(
        &mut self,
        id: Uuid,
        name: String,
        act: crate::file_batch::FileAct<Option<String>, String>,
    ) {
        let words = format!("Made creature “{name}”.");
        let label = format!("Undo make creature {name}");
        self.acts
            .done(format!("creature:{id}"), words, label, move |world| {
                let open = world
                    .creature
                    .as_ref()
                    .is_some_and(|form| form.id() == Some(id));
                if open && world.creature_dirty() {
                    return Err(unsaved(&name));
                }
                let saved = world.draft.as_ref().map(|draft| &draft.saved_form().rows);
                let own = world.group.as_ref().map(|group| &group.saved_form().rows);
                let mut rows = saved.into_iter().chain(own).flatten();
                if rows.any(|row| row.creature.as_ref().is_some_and(|c| c.id == Some(id))) {
                    return Err(format!(
                        "{name} stays. The saved roster uses it. Remove its row and save first."
                    ));
                }
                act.undo()?;
                if open {
                    world.creature = None;
                }
                world.drop_creature(id);
                world.read_after_write();
                Ok(())
            });
    }

    /// Leave the form. What was typed stays with Undo.
    pub fn close_creature(&mut self) {
        self.focus_search = true;
        let Some(form) = self.creature.take().filter(CreatureDraft::dirty) else {
            return;
        };
        let open = |world: &Self| {
            let draft = world.draft.as_ref().map(|draft| draft.id);
            draft.or_else(|| world.group.as_ref().map(|group| group.id))
        };
        let home = open(self);
        let (words, undo) = save::discarded(form.title(), false);
        let object = format!("{CREATURE_DRAFT} {:?}", form.id());
        self.acts.done(object, words, undo, move |world| {
            if world.creature_dirty() {
                return Err(BLOCKED_BY_CREATURE.into());
            }
            if open(world) != home {
                return Err("Open the encounter that it was made for first.".into());
            }
            world.creature = Some(form.clone());
            world.pane = NarrowPane::Add;
            Ok(())
        });
    }

    pub fn keep_creature(&mut self) {
        if let Some(form) = &mut self.creature
            && let Some(change) = form.disk.accept()
        {
            form.path = change.path;
            form.gone = change.text.is_none();
            if let Some(text) = change.text {
                form.source = text;
            }
            form.error = None;
        }
    }
}

pub(super) fn unsaved(name: &str) -> String {
    format!("{name} has changes that are not saved. Save or discard them first.")
}
