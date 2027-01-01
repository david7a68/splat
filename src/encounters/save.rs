//! The one write path of an encounter, its groups and a group alone.

use super::*;
use crate::encounter_run::PlanPlace;
use crate::encounter_settings::CombatFolder;
use crate::file_batch::{Change, DeletedNote, FileAct, NoteDeletion, Print, holds};
use splat_content_ui::requests::{Ask, EncounterRenamed};
use splat_session_records::encounters::{PlannedIn, file_link};

const SEVERAL: &str = "Choose another name for this file.";

/// A free path in `folder` for a note of this name.
pub(super) fn note_path_for(
    root: &Path,
    folder: &str,
    name: &str,
    but: &BTreeSet<String>,
) -> Result<String, String> {
    let stem = note_stem(name)?;
    let numbered = (2..10_000).map(|number| format!("{folder}/{stem} {number}.md"));
    std::iter::once(format!("{folder}/{stem}.md"))
        .chain(numbered)
        .find(|path| !but.contains(path) && !root.join(path).exists())
        .ok_or_else(|| SEVERAL.into())
}

pub(super) fn note_stem(name: &str) -> Result<String, String> {
    let kept = |c: char| !c.is_control() && !"<>:\"/\\|?*#[]^".contains(c);
    let stem: String = name
        .trim()
        .chars()
        .map(|c| if kept(c) { c } else { '-' })
        .collect();
    let stem = stem.trim_matches([' ', '.']);
    if stem.is_empty() {
        return Err("Enter a file name.".into());
    }
    Ok(stem.to_owned())
}

impl Doc<Team> {
    /// The path this group is written to, once its file is as the draft read it.
    fn settle_path(
        &mut self,
        campaign: &Campaign,
        snapshot: &Snapshot,
        files: &disk::Files<'_>,
        but: &BTreeSet<String>,
    ) -> Result<(), String> {
        self.check_disk(files)?;
        if self.baseline.is_none() {
            if let Some(path) = files.claiming(self.id).first() {
                return Err(format!("{path} already uses this group’s identity."));
            }
            let folder = snapshot.note_directory(campaign, CombatFolder::Groups)?;
            self.path = note_path_for(&campaign.path, &folder, &self.name, but)?;
        }
        snapshot.check_destination(&self.path)
    }

    fn deletion(&self, campaign: &Campaign, files: &disk::Files<'_>) -> Result<Change, String> {
        let others = files.claiming(self.id).iter();
        if let Some(other) = others.map(String::as_str).find(|path| *path != self.path) {
            let name = &self.name;
            return Err(format!(
                "{other} uses the identity of {name}. Reload before deleting it."
            ));
        }
        self.change(campaign, None)
    }

    fn written(&self, snapshot: &Snapshot) -> Result<String, String> {
        let text = self.text(snapshot)?;
        Entry::parse(&self.path, &text)?;
        Ok(text)
    }
}

/// One save attempt. A question never enters the draft or its backup.
pub struct PendingSave {
    editor: Uuid,
    plans: Vec<NoteDeletion>,
    pub(super) start: Option<(bool, Option<PlanPlace>)>,
}

impl PendingSave {
    pub fn question(&self) -> Option<&NoteDeletion> {
        self.plans.iter().find(|plan| plan.needs_confirmation())
    }

    pub fn confirm(&mut self, plan: &NoteDeletion) {
        if let Some(next) = self.plans.iter_mut().find(|note| note.needs_confirmation()) {
            *next = plan.clone();
        }
    }

    pub fn planned(&self) -> Option<Uuid> {
        Some(self.start.as_ref()?.1.as_ref()?.session)
    }
}

enum Outcome {
    Confirm(Vec<NoteDeletion>),
    Saved(FileAct, Vec<(Doc<Team>, DeletedNote)>),
}

impl Encounter {
    /// A list command starts from a file, with no editor removals.
    pub(super) fn save(
        &mut self,
        campaign: &Campaign,
        snapshot: &Snapshot,
    ) -> Result<FileAct, String> {
        match self.save_with_groups(campaign, snapshot, Some(Vec::new()))? {
            Outcome::Saved(act, _) => Ok(act),
            Outcome::Confirm(_) => unreachable!("a list command supplies an empty deletion plan"),
        }
    }

    fn save_with_groups(
        &mut self,
        campaign: &Campaign,
        snapshot: &Snapshot,
        approved: Option<Vec<NoteDeletion>>,
    ) -> Result<Outcome, String> {
        let root = &campaign.path;
        let files = disk::Files::new(root, snapshot)?;
        self.doc.check_disk(&files)?;
        if self.baseline.is_none() {
            if let Some(path) = files.claiming(self.id).first() {
                return Err(format!("{path} already uses this encounter’s identity."));
            }
            let folder = snapshot.note_directory(campaign, CombatFolder::Encounters)?;
            self.path = note_path_for(root, &folder, &self.name, &BTreeSet::new())?;
        }
        snapshot.check_destination(&self.path)?;
        let text = self.text(snapshot)?;
        Entry::parse(&self.path, &text)?;
        let mut taken = BTreeSet::from([self.path.clone()]);
        let mut names = BTreeSet::from([links::fold(self.title())]);
        let mut changes = Vec::new();
        if self.baseline.as_ref() != Some(&text) {
            changes.push(self.change(campaign, Some(&text))?);
        }
        let mut texts = HashMap::new();
        for group in &mut self.groups {
            if group.for_any() && !names.insert(links::fold(group.title())) {
                return Err(format!(
                    "Group {}: a group for any encounter needs a name of its own. Choose another name.",
                    group.title()
                ));
            }
            if group.dirty() {
                group.settle_path(campaign, snapshot, &files, &taken)?;
                taken.insert(group.path.clone());
                let text = group.written(snapshot)?;
                changes.push(group.change(campaign, Some(&text))?);
                texts.insert(group.id, text);
            }
        }
        let mut notes = Vec::new();
        for group in self.deleted.iter().filter(|g| g.baseline.is_some()) {
            snapshot.check_destination(&group.path)?;
            notes.push(group.deletion(campaign, &files)?);
        }
        let plans = match approved {
            Some(plans) => plans,
            None => {
                let mut plans = Vec::new();
                for note in &notes {
                    let bytes = note.before.as_deref().expect("a saved group");
                    holds(&note.path, Some(bytes)).map_err(|why| why.words(&note.path))?;
                    plans.push(NoteDeletion::new(&note.path, Print::of(bytes)));
                }
                if plans.iter().any(NoteDeletion::needs_confirmation) {
                    return Ok(Outcome::Confirm(plans));
                }
                plans
            }
        };
        let (act, removed) = write(changes, notes, &plans)?;
        self.is_saved(text, snapshot);
        for group in &mut self.groups {
            if let Some(text) = texts.remove(&group.id) {
                group.is_saved(text, snapshot);
            }
        }
        let groups = self.deleted.drain(..).filter(|g| g.baseline.is_some());
        Ok(Outcome::Saved(act, groups.zip(removed).collect()))
    }
}

fn write(
    changes: Vec<Change>,
    notes: Vec<Change>,
    plans: &[NoteDeletion],
) -> Result<(FileAct, Vec<DeletedNote>), String> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(error) = FAIL_NEXT_WRITE.with(std::cell::RefCell::take) {
        return Err(error);
    }
    NoteDeletion::delete_batch(changes, notes, plans)
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static FAIL_NEXT_WRITE: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
}

impl Snapshot {
    pub(super) fn note_directory(
        &self,
        campaign: &Campaign,
        kind: CombatFolder,
    ) -> Result<String, String> {
        let words = kind.value(&self.options).as_str();
        kind.note_directory(campaign, &self.campaign_path, words)
    }

    fn put_group_name(&mut self, group: &Doc<Team>, was: Option<&str>) {
        let shared = group.for_any().then(|| group.title());
        self.group_names.saved(group.id, was, shared);
    }

    pub(super) fn check_destination(&self, path: impl AsRef<Path>) -> Result<(), String> {
        let folder = self
            .catalogue
            .campaign_files
            .as_ref()
            .ok_or(STILL_READING)?;
        folder.other_campaigns.check_destination(path)
    }

    /// The saved encounter as a row, before the campaign is read again.
    pub(super) fn put_saved(
        &mut self,
        saved: &Encounter,
        words: &mut NoteWords,
    ) -> Result<(), String> {
        let row = self.template(saved.entry()?, Some(&saved.source));
        words.put(&row.path, row.seen, self.notes_at(&row.path));
        let was = self
            .templates
            .first_with_id(row.id)
            .map(|old| old.name.as_str());
        self.encounter_names.saved(row.id, was, Some(&row.name));
        self.templates.put(row);
        self.revision = Revised::new(()).revision();
        Ok(())
    }
}

/// What the app does with the links that say the old name of an encounter after it got a new one. They
/// stay when each still leads to it, or when none has a sure place to go and no plan has one. `None`:
/// the name is the same. The list, its Undo and the editor all ask here.
fn renamed(
    plans: &PlannedIn,
    campaign: &Campaign,
    catalogue: &Catalogue,
    (id, path): (Uuid, &str),
    old: &str,
    new: &str,
) -> Option<Ask> {
    let file = path.trim_end_matches(".md");
    let stem = file.rsplit('/').next().unwrap_or(file);
    let old = old.trim();
    if old.is_empty() || links::same_name(old, new.trim()) {
        return None;
    }
    let ask = |moves| {
        let (file, old) = (file.to_owned(), old.to_owned());
        Some(Ask::EncounterRenamed(EncounterRenamed {
            id,
            file,
            old,
            moves,
        }))
    };
    if links::same_name(old, stem) {
        return ask(Ok(false));
    }
    let why = if crate::lookup::another_has_name(catalogue, campaign, id, old) {
        "More than one note has this name."
    } else if path.contains(['#', '|', '[', ']']) {
        "A link cannot lead to a file with # | [ ] in its path."
    } else {
        return ask(Ok(true));
    };
    ask(match plans.says(old) {
        true => Err(format!(
            "A session plan links “{old}” by its name. {why} Write the path of the file in that link."
        )),
        false => Ok(false),
    })
}

impl Encounters {
    /// Read the campaign again before a write. Nothing changes when the files are as shown.
    pub(super) fn read_now(&mut self) -> Result<Campaign, String> {
        let campaign = self.active.clone().ok_or("Open a campaign first.")?;
        let basis = Basis::begin(&campaign, &self.modules);
        let read = crate::content_workspace::CampaignRead::new(&self.modules, &campaign)?;
        if !self.snapshot.as_mut().is_some_and(|s| s.keep_roster(&read)) {
            let (document, catalogue) = read.build()?;
            let same = self.snapshot.as_ref().is_some_and(|snapshot| {
                snapshot.catalogue.revision() == catalogue.revision()
                    && snapshot.campaign_path == document.path
                    && snapshot.campaign_text == document.text
            });
            if !same {
                let snapshot = Snapshot::of(&campaign, document, catalogue)?;
                self.install(snapshot, basis);
                return Ok(campaign);
            }
        }
        // An unchanged roster also proves that the campaign is readable again.
        let pending = self.reading.busy();
        self.end_read();
        if pending {
            // The read on its way would show the files from before this write.
            self.reading.want();
        }
        Ok(campaign)
    }

    /// The group files of an encounter can change hands independently of the encounter.
    pub(super) fn read_for_undo<B, A>(&mut self, act: &FileAct<B, A>) -> Result<Campaign, String> {
        let campaign = self.read_now()?;
        let snapshot = self.snapshot.as_ref().ok_or(STILL_READING)?;
        for file in act.files() {
            let path = file
                .path
                .strip_prefix(&campaign.path)
                .map_err(|_| format!("{} is outside this campaign.", file.path.display()))?;
            snapshot.check_destination(path)?;
        }
        Ok(campaign)
    }

    /// What the app does with the links after this new name, or why the name must stay.
    pub(super) fn links_to_move(
        &self,
        campaign: &Campaign,
        file: (Uuid, &str),
        old: &str,
        new: &str,
    ) -> Result<Option<Ask>, String> {
        let catalogue = &self.snapshot.as_ref().ok_or(STILL_READING)?.catalogue;
        match renamed(&self.plans, campaign, catalogue, file, old, new) {
            Some(Ask::EncounterRenamed(EncounterRenamed {
                moves: Err(why), ..
            })) => Err(format!("Nothing was renamed. {why}")),
            ask => Ok(ask),
        }
    }

    /// The campaign again after a write of its files.
    pub(super) fn read_after_write(&mut self) {
        self.asks.push(Ask::CampaignWritten);
        if let Err(error) = self.read_now() {
            self.fail(error);
        }
    }

    pub fn take_group_save(&mut self) -> Option<PendingSave> {
        self.pending_save.take()
    }

    /// The dialog holds the plans for this attempt alone. Re-enter the normal
    /// save or start path to check the editor, the run and every file again.
    pub fn finish_group_save(&mut self, pending: PendingSave) {
        if self
            .open
            .draft
            .as_ref()
            .is_none_or(|draft| draft.key != pending.editor)
        {
            return;
        }
        if let Some(plan) = pending.question() {
            self.keep_group(plan.path());
        } else if let Some((another, place)) = pending.start {
            if let Some(active) = self.active.clone() {
                self.start_from(another, &active, place, Some(pending.plans));
            }
        } else {
            self.save_with(Some(pending.plans));
        }
    }

    /// Save the open editor.
    pub fn save(&mut self) -> bool {
        self.save_with(None)
    }

    pub(super) fn save_with(&mut self, approved: Option<Vec<NoteDeletion>>) -> bool {
        self.pending_save = None;
        let reader = self.reader_rows();
        let saved = if self.open.group.is_some() {
            self.try_save_group()
        } else {
            self.try_save_draft(approved)
        };
        let done = saved.is_ok();
        self.open.saved = match saved {
            Ok(()) => Some(Ok(())),
            // The save row shows a fault of the draft already.
            Err(error) => error.map(Err),
        };
        if done {
            self.asks.push(Ask::CampaignWritten);
            self.open.row_acts.saved();
            self.check_reader_rows(reader);
        }
        done
    }

    fn try_save_draft(
        &mut self,
        approved: Option<Vec<NoteDeletion>>,
    ) -> Result<(), Option<String>> {
        let campaign = self.read_now()?;
        let (Some(snapshot), Some(draft)) = (&mut self.snapshot, &mut self.open.draft) else {
            return Err(Some(STILL_READING.into()));
        };
        if draft.fault(snapshot).is_some() {
            return Err(None);
        }
        let was = draft.baseline.is_some().then(|| draft.saved_form());
        let was = was.map(|form| form.name.clone());
        let new = was.is_none();
        let (act, removed) = match draft.save_with_groups(&campaign, snapshot, approved)? {
            Outcome::Saved(act, removed) => (act, removed),
            Outcome::Confirm(plans) => {
                self.pending_save = Some(PendingSave {
                    editor: draft.key,
                    plans,
                    start: None,
                });
                return Err(None);
            }
        };
        self.asks.extend(was.and_then(|was| {
            renamed(
                &self.plans,
                &campaign,
                &snapshot.catalogue,
                (draft.id, &draft.path),
                &was,
                draft.title(),
            )
        }));
        // Save fixed the file print. Move rolls with a group leaving this editor.
        let own = draft.id;
        // The first save of an encounter already holds the whole batch. On
        // later saves each new group owns only the file that it introduced.
        let mut creations = Vec::new();
        if !new {
            let made: HashMap<_, _> = act
                .files()
                .iter()
                .filter(|file| file.before.is_none())
                .map(|file| (&file.path, file))
                .collect();
            for group in &draft.groups {
                if let Some(file) = made.get(&campaign.path.join(&group.path)) {
                    creations.push((group.clone(), FileAct::completed(vec![(**file).clone()])));
                }
            }
        }
        draft.groups.retain_mut(|group| {
            if group.belongs_to(own) {
                return true;
            }
            // This group used to belong to the encounter. Its name may now be shared.
            snapshot.put_group_name(group, None);
            open::keep_list(&mut self.rolls, group.lists());
            false
        });
        if draft.target().is_none() {
            draft.add_to = None;
        }
        snapshot.put_saved(draft, &mut self.note_words)?;
        let entry = draft.entry()?;
        if let Some(run) = &mut self.run
            && run.follow_prep(entry.id, &splat::content::list_formats::prose(entry))
        {
            run.autosave();
        }
        let made = new.then(|| (draft.id, draft.title().to_owned(), draft.path.clone()));
        if std::mem::take(&mut self.open.plan_on_save)
            && let Some(session) = self.open.from_session
        {
            self.asks
                .push(Ask::PlanLink(session, file_link(&draft.path, &draft.name)));
        }
        let order =
            (!removed.is_empty()).then(|| Arc::<[Uuid]>::from(draft.group_order.as_slice()));
        if let Some((id, name, path)) = made {
            self.created(id, name, path, act);
        }
        for (group, act) in creations {
            self.created_group(group, act);
        }
        if let Some(order) = order {
            for (group, note) in removed {
                self.deleted_group(own, group, note, order.clone());
            }
            self.reading.want();
        }
        Ok(())
    }

    fn try_save_group(&mut self) -> Result<(), Option<String>> {
        let campaign = self.read_now()?;
        let (Some(snapshot), Some(group)) = (&mut self.snapshot, &mut self.open.group) else {
            return Err(Some(STILL_READING.into()));
        };
        if group.fault(snapshot, None).is_some() {
            return Err(None);
        }
        let files = disk::Files::new(&campaign.path, snapshot)?;
        group.settle_path(&campaign, snapshot, &files, &BTreeSet::new())?;
        let text = group.written(snapshot)?;
        let old = group.baseline.is_some().then(|| group.saved_form());
        let was = old.filter(|old| old.more.encounter.is_none());
        let was = was.map(|old| old.name.trim().to_owned());
        let new = group.baseline.is_none();
        let (act, _) = write(vec![group.change(&campaign, Some(&text))?], Vec::new(), &[])?;
        group.is_saved(text, snapshot);
        // Only the next campaign read puts the saved group on the list.
        self.reading.want();
        let (id, name) = (group.id, group.title().to_owned());
        snapshot.put_group_name(group, was.as_deref());
        if std::mem::take(&mut self.open.plan_on_save)
            && group.for_any()
            && let Some(session) = self.open.from_session
        {
            self.asks
                .push(Ask::PlanLink(session, file_link(&group.path, &name)));
        } else if group.for_any()
            && let Some(old) = was.filter(|old| *old != name)
            && !snapshot.encounter_names.taken(&old, id)
            && !snapshot.group_names.taken(&old, id)
        {
            self.asks.push(Ask::GroupRenamed(old, name));
        }
        if new {
            let made = group.clone();
            self.created_group(made, act);
        }
        Ok(())
    }

    /// The conflict of the open draft, or of one of its groups, with its two choices.
    pub fn disk_views(&self) -> Vec<(Uuid, DiskView)> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let own = self.open.draft.iter().filter_map(|draft| {
            let view = draft.disk_view(snapshot, || draft.own_fault(snapshot).err())?;
            Some((draft.id, view))
        });
        let saving = self.open.draft.as_ref().map(|draft| draft.id);
        let groups = self.all_groups().filter_map(|group| {
            let view = group.disk_view(snapshot, || group.fault(snapshot, saving))?;
            Some((group.id, view))
        });
        own.chain(groups)
            .map(|(id, mut view)| {
                if view.differences.is_ok()
                    && let Some(draft) = &self.open.draft
                {
                    for group in draft.deleted.iter().filter(|g| g.baseline.is_some()) {
                        view.facts.push(format!(
                            "Saving also deletes the group file {}.",
                            group.path
                        ));
                    }
                }
                (id, view.with_error(self.save_error()))
            })
            .collect()
    }

    /// Return to the form without accepting any change. Save must check the old baseline again.
    pub fn edit_conflict(&mut self, id: Option<Uuid>) {
        self.open.saved = None;
        let Some(id) = id else {
            if let Some(form) = &mut self.open.creature {
                form.disk.change = None;
                form.error = None;
            }
            return;
        };
        if let Some(draft) = self.open.draft.as_mut().filter(|draft| draft.id == id) {
            draft.disk.change = None;
        } else if let Some(group) = self.open.all_groups_mut().find(|group| group.id == id) {
            group.disk.change = None;
        }
    }

    /// Keep the draft over the file, or take the file and leave the draft to Undo.
    pub fn disk_choice(&mut self, id: Uuid, keep: bool) {
        self.open.saved = None;
        if !keep {
            if let Err(why) = self.take_disk_note(id) {
                self.open.saved = Some(Err(why));
            }
            return;
        }
        self.keep_rolls(Some(id));
        match self.keep_mine(id) {
            Ok(()) => {
                self.save();
            }
            Err(why) => self.open.saved = Some(Err(why)),
        }
        self.take_rolls();
    }

    fn keep_mine(&mut self, id: Uuid) -> Result<(), String> {
        let (open, files) = self.review_files()?;
        if let Some(draft) = open.draft.as_mut().filter(|draft| draft.id == id) {
            return draft.keep_mine(&files);
        }
        let group = open.all_groups_mut().find(|group| group.id == id);
        group
            .ok_or("Open the original note first.")?
            .keep_mine(&files)
    }
}

/// The words of a discarded draft and the label of its Undo.
pub(super) fn discarded(name: &str, gone: bool) -> (String, String) {
    let name = shown_name(name);
    if gone {
        return (
            format!("Removed “{name}” and discarded its draft."),
            format!("Undo remove {name}"),
        );
    }
    let words = design::discarded_draft(name);
    (words, format!("Undo discard of {name}"))
}
