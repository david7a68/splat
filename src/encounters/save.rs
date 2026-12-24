//! The one write path of an encounter, its groups and a group alone.

use super::*;
use crate::content_workspace::CampaignDocument;
use crate::encounter_settings::CombatFolder;
use crate::file_batch::{Change, FileAct};
use splat_content_ui::requests::Ask;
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
            let folder = snapshot.options.group_folder.as_str();
            let folder = CombatFolder::Groups.note_directory(campaign, folder)?;
            self.path = note_path_for(&campaign.path, &folder, &self.name, but)?;
        }
        Ok(())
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
        if Entry::parse(&self.path, &text)?.id != self.id {
            return Err("Another note uses this group’s identity.".into());
        }
        Ok(text)
    }
}

impl Encounter {
    pub(super) fn save(
        &mut self,
        campaign: &Campaign,
        snapshot: &Snapshot,
    ) -> Result<FileAct, String> {
        let root = &campaign.path;
        let files = disk::Files::new(root, snapshot)?;
        self.doc.check_disk(&files)?;
        if self.baseline.is_none() {
            if let Some(path) = files.claiming(self.id).first() {
                return Err(format!("{path} already uses this encounter’s identity."));
            }
            let folder = snapshot.options.encounter_folder.as_str();
            let folder = CombatFolder::Encounters.note_directory(campaign, folder)?;
            self.path = note_path_for(root, &folder, &self.name, &BTreeSet::new())?;
        }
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
        for group in &self.deleted {
            if group.baseline.is_some() {
                changes.push(group.deletion(campaign, &files)?);
            }
        }
        let act = write(campaign, &self.path, changes)?;
        self.is_saved(text, snapshot);
        for group in &mut self.groups {
            if let Some(text) = texts.remove(&group.id) {
                group.is_saved(text, snapshot);
            }
        }
        self.deleted.clear();
        Ok(act)
    }
}

fn write(campaign: &Campaign, path: &str, changes: Vec<Change>) -> Result<FileAct, String> {
    CampaignDocument::load(campaign)?;
    let path = note_path(&campaign.path, path)?;
    let folder = path.parent().ok_or("This note has no folder.")?;
    fs::create_dir_all(folder).map_err(splat_content::file_fault::on_make_folder(folder))?;
    #[cfg(any(test, feature = "test-support"))]
    if let Some(error) = FAIL_NEXT_WRITE.with(std::cell::RefCell::take) {
        return Err(error);
    }
    FileAct::write(changes)
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static FAIL_NEXT_WRITE: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
}

/// The file for the links that say the old name of an encounter after it got a new one, or why a link
/// in a plan stays. `None`: each link still leads to it, or none has a sure place to go and no plan
/// has one. The list, its Undo and the editor all ask here.
fn old_links(
    plans: &PlannedIn,
    campaign: &Campaign,
    catalogue: &Catalogue,
    (id, path): (Uuid, &str),
    old: &str,
    new: &str,
) -> Option<Result<String, String>> {
    let file = path.trim_end_matches(".md");
    let stem = file.rsplit('/').next().unwrap_or(file);
    let old = old.trim();
    if old.is_empty() || links::same_name(old, new.trim()) || links::same_name(old, stem) {
        return None;
    }
    let why = if crate::lookup::another_has_name(catalogue, campaign, id, old) {
        "More than one note has this name."
    } else if path.contains(['#', '|', '[', ']']) {
        "A link cannot lead to a file with # | [ ] in its path."
    } else {
        return Some(Ok(file.to_owned()));
    };
    plans.says(old).then(|| {
        Err(format!(
            "A session plan links “{old}” by its name. {why} Write the path of the file in that link."
        ))
    })
}

impl Encounters {
    /// Read the campaign again before a write. Nothing changes when the files are as shown.
    pub(super) fn read_now(&mut self) -> Result<(Campaign, Arc<Catalogue>), String> {
        let campaign = self.active.clone().ok_or("Open a campaign first.")?;
        let modules = self.modules.clone();
        let basis = Basis::begin(&campaign, &modules);
        let (document, catalogue) = Catalogue::load_with_document(&modules, &campaign)?;
        let same = self.snapshot.as_ref().is_some_and(|snapshot| {
            snapshot.catalogue.revision() == catalogue.revision()
                && snapshot.campaign_text == document.text
        });
        if !same {
            let snapshot = Snapshot::of(&campaign, document, Arc::clone(&catalogue))?;
            self.reading = Default::default();
            self.install(snapshot, basis);
        } else if self.reading.busy() {
            // The read on its way would show the files from before this write.
            self.reading.want();
        }
        Ok((campaign, catalogue))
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
        match old_links(&self.plans, campaign, catalogue, file, old, new) {
            Some(Err(why)) => Err(format!("Nothing was renamed. {why}")),
            links => Ok(links.map(|links| Ask::EncounterRenamed(old.to_owned(), links))),
        }
    }

    /// The campaign again after a write of its files.
    pub(super) fn read_after_write(&mut self) {
        self.asks.push(Ask::CampaignWritten);
        if let Err(error) = self.read_now() {
            self.fail(error);
        }
    }

    /// Save the open editor.
    pub fn save(&mut self) -> bool {
        let saved = if self.open.group.is_some() {
            self.try_save_group()
        } else {
            self.try_save_draft()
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
            if self.open.in_plan {
                self.leave();
            }
        }
        done
    }

    fn try_save_draft(&mut self) -> Result<(), Option<String>> {
        let (campaign, _) = self.read_now()?;
        let (Some(snapshot), Some(draft)) = (&mut self.snapshot, &mut self.open.draft) else {
            return Err(Some(STILL_READING.into()));
        };
        if draft.fault(snapshot).is_some() {
            return Err(None);
        }
        let was = draft.baseline.is_some().then(|| draft.saved_form());
        let was = was.map(|form| form.name.clone());
        draft.save(&campaign, snapshot)?;
        if let Some(was) = was
            && let Some(links) = old_links(
                &self.plans,
                &campaign,
                &snapshot.catalogue,
                (draft.id, &draft.path),
                &was,
                draft.title(),
            )
        {
            self.asks.push(Ask::EncounterRenamed(was, links));
        }
        // Save fixed the file print. Move rolls with a group leaving this editor.
        let own = draft.id;
        draft.groups.retain_mut(|group| {
            if group.belongs_to(own) {
                return true;
            }
            open::keep_list(&mut self.rolls, group.lists());
            false
        });
        if draft.target().is_none() {
            draft.add_to = None;
        }
        let entry = draft.entry()?;
        let row = snapshot.template(entry, Some(&draft.source));
        let notes = snapshot.notes_at(&row.path);
        self.note_words.put(&row.path, row.seen, notes);
        snapshot.templates.put(row);
        snapshot.revision = Revised::new(()).revision();
        if let Some(run) = &mut self.run
            && run.follow_prep(entry.id, &splat::content::list_formats::prose(entry))
        {
            run.autosave();
        }
        if std::mem::take(&mut self.open.plan_on_save)
            && let Some(session) = self.open.from_session
        {
            self.asks
                .push(Ask::PlanLink(session, file_link(&draft.path, &draft.name)));
        }
        Ok(())
    }

    fn try_save_group(&mut self) -> Result<(), Option<String>> {
        let (campaign, _) = self.read_now()?;
        let (Some(snapshot), Some(group)) = (&self.snapshot, &mut self.open.group) else {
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
        write(
            &campaign,
            &group.path,
            vec![group.change(&campaign, Some(&text))?],
        )?;
        group.is_saved(text, snapshot);
        // Only the next campaign read puts the saved group on the list.
        self.reading.want();
        let (id, name) = (group.id, group.title().to_owned());
        if new
            && self.open.in_plan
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
        Ok(())
    }

    /// The conflict of the open draft, or of one of its groups, with its two choices.
    pub fn disk_views(&self) -> Vec<(Uuid, DiskView)> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let own = self.open.draft.iter();
        let own = own.filter_map(|draft| Some((draft.id, draft.disk_view(snapshot)?)));
        let groups = self.all_groups();
        own.chain(groups.filter_map(|group| Some((group.id, group.disk_view(snapshot)?))))
            .map(|(id, mut view)| {
                view.error = self
                    .save_error()
                    .filter(|why| !view.facts.iter().any(|fact| fact == why))
                    .map(str::to_owned);
                (id, view)
            })
            .collect()
    }

    /// Keep the draft over the file, or take the file and leave the draft to Undo.
    pub fn disk_choice(&mut self, id: Uuid, keep: bool) {
        self.open.saved = None;
        if !keep {
            if self.open.id() == Some(id) {
                self.discard();
            } else if let Err(error) = self.take_disk_group(id) {
                self.fail(error);
            }
            return;
        }
        self.keep_rolls(Some(id));
        match self.keep_mine(id) {
            Ok(true) => {
                self.save();
            }
            Ok(false) => {}
            Err(why) => self.open.saved = Some(Err(why)),
        }
        self.take_rolls();
    }

    fn keep_mine(&mut self, id: Uuid) -> Result<bool, String> {
        let (campaign, _) = self.read_now()?;
        let snapshot = self.snapshot.as_ref().ok_or(STILL_READING)?;
        let files = disk::Files::new(&campaign.path, snapshot)?;
        let links = &snapshot.group_links;
        if let Some(draft) = self.open.draft.as_mut().filter(|draft| draft.id == id) {
            return draft.keep_mine(&files, links);
        }
        let group = self.open.all_groups_mut().find(|group| group.id == id);
        group.map_or(Ok(false), |group| group.keep_mine(&files, links))
    }

    /// Read one group of the open encounter again. The other edits stay.
    fn take_disk_group(&mut self, id: Uuid) -> Result<(), String> {
        let draft = self.open.draft.as_mut();
        let groups = draft.map(|draft| &mut draft.groups);
        let found = groups.and_then(|all| Some((all.iter().position(|g| g.id == id)?, all)));
        let (Some((at, groups)), Some(active)) = (found, &self.active) else {
            return Ok(());
        };
        let gone = groups[at].disk.file_gone();
        let again = (!gone)
            .then(|| Doc::open_group(&active.path, &groups[at].path, self.snapshot.as_ref()))
            .transpose()?;
        let seen = |group: &Doc<Team>| {
            (
                group.path.clone(),
                crate::file_batch::Print::of(group.source.as_bytes()),
            )
        };
        let read = again.as_ref().map(seen);
        let old = groups.splice(at..=at, again).next();
        let name = old.as_ref().map_or("", |old| &old.name);
        let (words, undo) = discarded(name, gone);
        let old = std::cell::Cell::new(old);
        let object = format!("group:{id}");
        self.row_done(Table::Roster, &object, words, undo, move |world| {
            let groups = &mut world.open.draft.as_mut()?.groups;
            let now = groups.iter().position(|group| group.id == id);
            let same = now.map(|at| seen(&groups[at])) == read;
            if !same || now.is_some_and(|at| groups[at].dirty()) {
                return None;
            }
            let at = now.unwrap_or(groups.len());
            groups.splice(at..at + usize::from(now.is_some()), old.take());
            Some(())
        });
        Ok(())
    }
}

/// The words of a discarded draft and the label of its Undo.
pub(super) fn discarded(name: &str, gone: bool) -> (String, String) {
    if gone {
        return (
            format!("Removed “{name}” and discarded its draft."),
            format!("Undo remove {name}"),
        );
    }
    let words = design::discarded_draft(name);
    (words, format!("Undo discard of {name}"))
}
