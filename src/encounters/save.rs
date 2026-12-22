//! The one write path of an encounter, its groups and a group alone.

use super::*;
use crate::content_workspace::CampaignDocument;
use crate::encounter_settings::CombatFolder;
use crate::file_batch::{Change, FileAct};
use splat_content_ui::requests::Ask;
use splat_session_records::encounters::file_link;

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
        if let Some(other) = others.copied().find(|path| *path != self.path) {
            let name = &self.name;
            return Err(format!(
                "{other} uses the identity of {name}. Reload before deleting it."
            ));
        }
        if disk::read(&campaign.path, &self.path)? != self.baseline {
            let name = &self.name;
            return Err(format!(
                "{name} changed on disk. Reload before deleting it."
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
        let mut texts = Vec::new();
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
                texts.push((group.id, text));
            }
        }
        for (_, group) in &self.deleted {
            if group.baseline.is_some() {
                changes.push(group.deletion(campaign, &files)?);
            }
        }
        let act = write(campaign, &self.path, changes)?;
        self.is_saved(text);
        for (id, text) in texts {
            if let Some(group) = self.groups.iter_mut().find(|group| group.id == id) {
                group.is_saved(text);
            }
        }
        self.deleted.clear();
        let own = self.id;
        self.groups.retain(|group| group.belongs_to(own));
        if self.target().is_none() {
            self.add_to = None;
        }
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

impl Encounters {
    /// Read the campaign again before a write. Nothing changes when the files are as shown.
    pub(super) fn read_now(&mut self) -> Result<(Campaign, Arc<Catalogue>), String> {
        let campaign = self.active.clone().ok_or("Open a campaign first.")?;
        let modules = self.modules.clone();
        let basis = Basis::begin(&campaign, &modules);
        let document = CampaignDocument::load_with_modules(&campaign, &modules)?;
        let catalogue = Catalogue::load(&modules, Some(&campaign))?;
        let same = self.snapshot.as_ref().is_some_and(|snapshot| {
            snapshot.catalogue.revision() == catalogue.revision()
                && snapshot.campaign_text == document.text
        });
        if !same {
            let snapshot = Snapshot::of(&campaign, document, Arc::clone(&catalogue))?;
            self.reading = Default::default();
            self.install(snapshot, basis);
        }
        Ok((campaign, catalogue))
    }

    /// The campaign again after a write of its files.
    pub(super) fn read_after_write(&mut self) {
        self.asks.push(Ask::CampaignWritten);
        if let Err(error) = self.read_now() {
            self.fail(error);
        }
    }

    pub fn save_draft(&mut self) -> bool {
        let saved = self.try_save_draft();
        self.end_save(saved)
    }

    pub fn save_group(&mut self) -> bool {
        let saved = self.try_save_group();
        self.end_save(saved)
    }

    /// `None` for a fault that the save row shows already.
    fn end_save(&mut self, saved: Result<&'static str, Option<String>>) -> bool {
        self.save_failed = None;
        match saved {
            Ok(words) => {
                self.asks.push(Ask::CampaignWritten);
                self.row_acts.clear();
                self.acts.say(SAVED, words);
                true
            }
            Err(error) => {
                self.save_failed = error;
                false
            }
        }
    }

    fn try_save_draft(&mut self) -> Result<&'static str, Option<String>> {
        let (campaign, _) = self.read_now()?;
        let (Some(snapshot), Some(draft)) = (&mut self.snapshot, &mut self.draft) else {
            return Err(Some(STILL_READING.into()));
        };
        if draft.fault(snapshot).is_some() {
            return Err(None);
        }
        draft.save(&campaign, snapshot)?;
        let entry = Entry::parse(&draft.path, &draft.source)?;
        let row = snapshot.template(&entry, Some(&draft.source));
        snapshot.templates.put(row);
        snapshot.revision = Revised::new(()).revision();
        if let Some(run) = &mut self.run
            && run.follow_prep(entry.id, &splat::content::list_formats::prose(&entry))
        {
            run.autosave();
        }
        if std::mem::take(&mut self.plan_on_save) {
            self.asks
                .push(Ask::PlanLink(file_link(&draft.path, &draft.name)));
        }
        Ok("Encounter saved.")
    }

    fn try_save_group(&mut self) -> Result<&'static str, Option<String>> {
        let (campaign, _) = self.read_now()?;
        let (Some(snapshot), Some(group)) = (&self.snapshot, &mut self.group) else {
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
        group.is_saved(text);
        let (id, name) = (group.id, group.title().to_owned());
        if new && self.group_in_plan && group.for_any() {
            self.asks.push(Ask::PlanLink(file_link(&group.path, &name)));
        } else if group.for_any()
            && let Some(old) = was.filter(|old| *old != name)
            && !snapshot.encounter_names.taken(&old, id)
            && !snapshot.group_names.taken(&old, id)
        {
            self.asks.push(Ask::GroupRenamed(old, name));
        }
        if self.group_in_plan {
            self.group = None;
            self.group_in_plan = false;
        }
        Ok("Group saved.")
    }

    /// The conflict of the open draft, or of one of its groups, with its two choices.
    pub fn disk_views(&self) -> Vec<(Uuid, DiskView)> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let own = self.draft.iter();
        let own = own.filter_map(|draft| Some((draft.id, draft.disk_view(snapshot)?)));
        let groups = self.all_groups();
        own.chain(groups.filter_map(|group| Some((group.id, group.disk_view(snapshot)?))))
            .collect()
    }

    /// Keep the draft over the file, or take the file and leave the draft to Undo.
    pub fn disk_choice(&mut self, id: Uuid, keep: bool) {
        self.save_failed = None;
        if !keep {
            if self.group.is_some() {
                self.discard_group();
            } else if self.draft.as_ref().is_some_and(|draft| draft.id == id) {
                self.discard_draft();
            } else if let Err(error) = self.take_disk_group(id) {
                self.fail(error);
            }
            return;
        }
        let own = self.draft.as_mut().filter(|draft| draft.id == id);
        let kept = match own {
            Some(draft) => draft.keep_mine(),
            None => self.group_mut(id).is_some_and(Doc::keep_mine),
        };
        if kept && self.group.is_some() {
            self.save_group();
        } else if kept {
            self.save_draft();
        }
    }

    /// Read one group of the open encounter again. The other edits stay.
    fn take_disk_group(&mut self, id: Uuid) -> Result<(), String> {
        let (Some(draft), Some(active)) = (&mut self.draft, &self.active) else {
            return Ok(());
        };
        let Some(at) = draft.groups.iter().position(|group| group.id == id) else {
            return Ok(());
        };
        let gone = draft.groups[at].disk.file_gone();
        let again = if gone {
            None
        } else {
            let path = &draft.groups[at].path;
            Some(Doc::open_group(&active.path, path, self.snapshot.as_ref())?)
        };
        let read = again.clone();
        let group = draft.groups.splice(at..=at, again).next();
        let Some(group) = group else { return Ok(()) };
        draft.add_to.take_if(|to| gone && *to == id);
        let (words, undo) = discarded(&group.name, gone);
        self.row_acts
            .done(format!("group:{id}"), words, undo, move |world| {
                let groups = &mut world.draft.as_mut().ok_or(edit::CHANGED)?.groups;
                let now = groups.iter().position(|group| group.id == id);
                let unchanged = match (now, &read) {
                    (Some(now), Some(read)) => {
                        !groups[now].dirty() && groups[now].source == read.source
                    }
                    (now, read) => now.is_none() && read.is_none(),
                };
                if !unchanged {
                    return Err(edit::CHANGED.into());
                }
                let at = at.min(groups.len());
                groups.splice(at..at + usize::from(now.is_some()), [group.clone()]);
                Ok(())
            });
        Ok(())
    }

    pub fn discard_draft(&mut self) {
        let Some(draft) = self.draft.take() else {
            return;
        };
        let session = self.from_session.take();
        let plan = std::mem::take(&mut self.plan_on_save);
        self.close_creature();
        self.save_failed = None;
        let gone = draft.disk.file_gone();
        if draft.baseline.is_some() && !gone {
            self.from_session = session;
            let root = self.active.as_ref().map(|active| active.path.clone());
            let read = root.map(|root| Encounter::open(&root, &draft.path));
            match read {
                Some(Ok(again)) => self.draft = Some(again),
                Some(Err(error)) => self.fail(error),
                None => {}
            }
        }
        let (words, undo) = discarded(&draft.name, gone);
        self.row_acts.clear();
        let object = format!("{ENCOUNTER_DRAFT} {}", draft.id);
        self.acts.done(object, words, undo, move |world| {
            if world.draft_dirty() {
                return Err(BLOCKED_BY_DRAFT.into());
            }
            world.show(Some(draft.clone()), None);
            world.from_session = session;
            world.plan_on_save = plan;
            Ok(())
        });
    }

    pub fn discard_group(&mut self) {
        let Some(group) = self.group.take() else {
            return;
        };
        self.save_failed = None;
        let in_plan = self.group_in_plan;
        let gone = group.disk.file_gone();
        if let Some(active) = &self.active
            && group.baseline.is_some()
            && !gone
        {
            match Doc::open_group(&active.path, &group.path, self.snapshot.as_ref()) {
                Ok(again) => self.group = Some(again),
                Err(error) => self.fail(error),
            }
        }
        let (words, undo) = discarded(&group.name, gone);
        self.row_acts.clear();
        let object = format!("{GROUP_DRAFT} {}", group.id);
        self.acts.done(object, words, undo, move |world| {
            if world.draft_dirty() {
                return Err(BLOCKED_BY_DRAFT.into());
            }
            world.show(None, Some(group.clone()));
            world.group_in_plan = in_plan;
            Ok(())
        });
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
    let words = design::outcome::discarded_draft(name);
    (words.as_str().to_owned(), format!("Undo discard of {name}"))
}
