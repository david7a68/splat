//! The open entry: its draft, its file on disk, and the acts on it.
use super::*;
use crate::content_workspace::{
    CampaignDocument, Catalogue, ContentEdits, CopyPlan, CopySource, DuplicateCopy, ManifestWrite,
    note_id, repair_problem,
};
use crate::link_rename::{LinkEdits, Linking, Renames, by_name};
use splat_campaign::file_batch::{Action, FileAct, Print};

pub const OPEN_NEEDS_ONE_FILE: &str =
    "Another file has this entry’s id. Make one of them a separate entry first.";
const CHOICES_CHANGED: &str =
    "Campaign choices changed. Keep them and edit the package choices in Campaign.";
const LINKS_NOT_CHANGED: &str = "No links were changed. This entry changed on disk since it was renamed. Reload from disk, then rename it again.";
const SEVERAL_FILES: &str = "Several files have this entry’s ID. Choose one in Library.";

/// What happened to the file under the draft.
#[derive(Clone, PartialEq)]
pub enum DiskChange {
    Missing,
    Unreadable(FileFault),
    Changed(Arc<str>),
    Moved {
        owner: Owner,
        path: String,
        text: Arc<str>,
    },
}

impl DiskChange {
    fn at_path(text: Option<String>) -> Self {
        text.map_or(Self::Missing, |text| Self::Changed(text.into()))
    }

    /// The buttons: the one that keeps the draft, and the one that loses it.
    pub fn choices(&self) -> (String, &'static str) {
        let keep = match self {
            Self::Unreadable(_) => "Try again".to_owned(),
            Self::Moved { path, .. } => format!("Save my draft to {path}"),
            Self::Changed(_) => design::OVERWRITE_DRAFT.to_owned(),
            Self::Missing => "Save my draft again".to_owned(),
        };
        let lose = match self {
            Self::Missing => "Close entry and lose draft",
            _ => design::RELOAD_DRAFT,
        };
        (keep, lose)
    }

    pub fn text(&self) -> Option<&Arc<str>> {
        match self {
            Self::Moved { text, .. } | Self::Changed(text) => Some(text),
            Self::Missing | Self::Unreadable(_) => None,
        }
    }
}

/// The draft as the reader reads it.
pub struct Parsed {
    pub revision: Revision,
    pub entry: Result<Entry, String>,
    pub reading: Option<content::Reading>,
    /// A creature whose Actions have no words yet.
    pub empty_actions: bool,
}

impl Parsed {
    fn new(path: &str, text: &str, revision: Revision) -> Self {
        let entry = Entry::parse(path, text);
        let read = entry.as_ref().ok();
        let creature = read.filter(|entry| entry.kind == "creature");
        Self {
            revision,
            reading: read.and_then(|entry| entry.reading().ok().flatten()),
            empty_actions: creature
                .is_some_and(|entry| entry.body.trim_end().ends_with("## Actions")),
            entry,
        }
    }
}

/// What a package's manifest needs, when it cannot be read.
pub struct ManifestRepair {
    module: Module,
    pub path: String,
    pub exists: bool,
}

/// The first line of a note's words, after its properties and its title.
fn body_start(text: &str) -> usize {
    let rule = |line: &str| line.trim_end_matches(['\r', '\n']) == "---";
    let mut at = text.len() - text.trim_start_matches('\u{feff}').len();
    let mut lines = text[at..].split_inclusive('\n');
    let Some(first) = lines.next().filter(|line| rule(line)) else {
        return 0;
    };
    at += first.len();
    let mut closed = false;
    for line in lines.by_ref() {
        at += line.len();
        closed = rule(line);
        if closed {
            break;
        }
    }
    if !closed {
        return 0;
    }
    let mut title = false;
    for line in lines {
        if !line.trim().is_empty() && (title || !line.starts_with("# ")) {
            break;
        }
        title |= line.starts_with("# ");
        at += line.len();
    }
    at
}

fn chosen_count(count: index::PackageCount, whole: bool) -> String {
    if whole {
        return "Whole package, including future additions".into();
    }
    let chosen = design::outcome::chosen_count(count.chosen, count.total, "entries");
    match count.needed {
        0 => chosen,
        needed => {
            let needed = design::count(needed, "entry", "entries");
            format!("{chosen} · {needed} required")
        }
    }
}

fn deleted_words(name: &str, users: &EntryUsers) -> String {
    let mut words = format!("Deleted “{name}”.");
    for (names, before, after) in [
        (&users.requires, "", " now needs a missing entry."),
        (&users.links, "Links to it in ", " now lead nowhere."),
        (&users.copies, "Copies of it stay: ", "."),
        (
            &users.unread,
            "Splat could not read ",
            ", so it may use this entry too.",
        ),
    ] {
        if !names.is_empty() {
            words.push_str(&format!(" {before}{}{after}", name_list(names)));
        }
    }
    words
}

/// The results of an act on a file, and of an act on its draft only.
pub(super) fn file_object(path: &Path) -> String {
    path.display().to_string()
}

fn draft_object(path: &Path) -> String {
    format!("draft {}", path.display())
}

impl Library {
    pub fn parsed(&self) -> Option<Arc<Parsed>> {
        let note = self.open_note()?;
        let revision = self.draft.revision();
        let mut kept = self.parsed.borrow_mut();
        if kept.as_ref().is_none_or(|(seen, _)| *seen != revision) {
            let parsed = Parsed::new(&note.path, &self.draft, revision);
            *kept = Some((revision, Arc::new(parsed)));
        }
        kept.as_ref().map(|(_, parsed)| Arc::clone(parsed))
    }

    fn refusal(&self) -> Option<String> {
        let parsed = self.parsed()?;
        self.loaded
            .as_ref()?
            .draft_refusal(self.open?, &parsed.entry)
    }

    /// Why the draft cannot be saved.
    fn wrong(&self) -> Option<String> {
        let refusal = self.refusal()?;
        let (problem, _) = repair_problem(&self.open_note()?.path, &self.draft);
        Some(problem.unwrap_or(refusal))
    }

    pub fn save_state(&self) -> design::Save<'_> {
        let changed = self.dirty();
        let failed = self.failed.as_ref();
        design::Save {
            changed,
            wrong: self.wrong().filter(|_| changed).map(Into::into),
            waits: None,
            conflict: self.disk.is_some(),
            failed: failed.is_some_and(|(at, ..)| *at == self.draft.revision()),
            saved: self.just_saved && !changed,
        }
    }

    /// Why the last Save of this draft failed.
    pub fn failure(&self) -> Option<&str> {
        let (at, why, _) = self.failed.as_ref()?;
        (*at == self.draft.revision()).then_some(why)
    }

    fn read_only(&self) -> bool {
        self.failed
            .as_ref()
            .is_some_and(|(at, _, locked)| *locked && *at == self.draft.revision())
    }

    pub fn editable(&self) -> bool {
        self.open_note().is_some_and(|note| note.owner.editable())
    }

    pub fn can_save_and_close(&self) -> bool {
        self.save_state().can_save()
    }

    pub fn save_for_close(&mut self) -> bool {
        self.save();
        !self.dirty()
    }

    // Edits.

    pub fn set_source(&mut self, source: bool) {
        let Some(note) = self.open_note().filter(|note| note.fault.is_none()) else {
            return;
        };
        if self.source == source {
            return;
        }
        let broken = note.error.is_some();
        self.use_reader();
        self.dismiss_links();
        self.acts.changed("scope");
        self.source = source;
        let line = self.problem_line().filter(|_| broken);
        self.focus = source.then(|| line.map_or(Focus::Body, Focus::Line));
    }

    /// Go on with the draft that waits.
    pub fn refocus_draft(&mut self) {
        if self.dirty() {
            self.form = Form::Closed;
            self.set_source(true);
            self.focus = Some(Focus::Kept);
        }
    }

    pub fn edit_line(&mut self, line: usize) {
        if self.disk.is_none() && self.editable() {
            self.set_source(true);
            self.focus = Some(Focus::Line(line));
        }
    }

    /// Where the caret goes, if it does not stay.
    pub fn caret(&self, focus: Focus) -> Option<usize> {
        let text = self.draft.as_str();
        match focus {
            Focus::Kept => None,
            Focus::Body => Some(body_start(text)),
            Focus::Line(line) => {
                let before = text.split_inclusive('\n').take(line.saturating_sub(1));
                Some(before.map(str::len).sum())
            }
            Focus::ArmorClass => {
                let cell = "| Armor Class | ";
                let at = text.find(cell).map(|at| at + cell.len());
                Some(at.unwrap_or_else(|| body_start(text)))
            }
        }
    }

    pub fn edit_draft(&mut self, words: &str) {
        if self.draft.as_str() != words {
            self.draft.replace(words);
            if let Some(file) = self.open_file() {
                self.acts.changed(draft_object(&file));
            }
        }
    }

    /// An Undo that puts a draft back over its file as it is now.
    fn undo_loss(&mut self, words: String, label: String) {
        let (Some(source), Some(file)) = (self.unsaved_source(), self.open_file()) else {
            return;
        };
        self.did(draft_object(&file), words, label, move |library, _| {
            library
                .restore_source(source.clone())
                .ok_or_else(|| "Splat cannot find where this entry was.".into())
        });
    }

    pub fn discard(&mut self) {
        let Some(note) = self.open_note().filter(|_| self.dirty()) else {
            return;
        };
        let (name, text) = (note.name().to_owned(), note.text.to_string());
        self.undo_loss(
            design::outcome::discarded_draft(&name).to_string(),
            format!("Undo discard of {name}"),
        );
        self.draft.replace(text);
    }

    // The file on disk.

    /// The one other file with the entry's id in these folders.
    fn moved_file(
        &self,
        note: &Note,
        owners: &[&Owner],
    ) -> Result<Option<(Owner, String, String)>, String> {
        let id = match &note.owner {
            Owner::Package(module) if note.manifest_gone => Some(module.id),
            _ => note_id(&note.text),
        };
        let mut found = None;
        for owner in owners {
            let (Some(root), Some(id)) = (owner.root(), id) else {
                continue;
            };
            let (entries, errors) = content::read_directory(root)?;
            let entries = entries.into_iter().map(|entry| entry.path.clone());
            for path in entries.chain(errors.into_iter().map(|error| error.path)) {
                if **owner == note.owner && path == note.path {
                    continue;
                }
                let text = read_disk(root, &path).map_err(|fault| fault.message())?;
                let Some(text) = text.filter(|text| note_id(text) == Some(id)) else {
                    continue;
                };
                if found.replace(((*owner).clone(), path, text)).is_some() {
                    return Err(SEVERAL_FILES.into());
                }
            }
        }
        Ok(found)
    }

    /// Files in `root` changed outside: look at the file of the open draft.
    pub fn refresh_destination(&mut self, root: &Path) {
        self.stale = true;
        let Some(note) = self
            .open_note()
            .filter(|note| self.dirty() && note.owner.root() == Some(root))
        else {
            return;
        };
        let baseline = (!note.manifest_gone).then_some(note.text.as_str());
        let single = self
            .open
            .zip(self.loaded.as_ref())
            .is_some_and(|(at, loaded)| loaded.duplicates(at).is_empty());
        self.disk = match read_disk(root, &note.path) {
            Err(fault) => Some(DiskChange::Unreadable(fault)),
            Ok(text) if text.as_deref() == baseline => None,
            Ok(None) if single => match self.moved_file(note, &[&note.owner]) {
                Ok(Some((owner, path, text))) => Some(DiskChange::Moved {
                    owner,
                    path,
                    text: text.into(),
                }),
                _ => Some(DiskChange::Missing),
            },
            Ok(text) => Some(DiskChange::at_path(text)),
        };
    }

    pub fn disk_words(&self) -> Option<String> {
        let (at, note) = (self.open?, self.open_note()?);
        Some(match self.disk.as_ref()? {
            DiskChange::Unreadable(fault) => format!(
                "{} Your draft is safe here until you choose. {}",
                fault.headline_naming("this file"),
                fault.recovery_with_try_again()
            ),
            DiskChange::Moved { path, .. } => {
                format!("This entry moved on disk. Saving your draft replaces the text in {path}.")
            }
            DiskChange::Changed(_) => {
                let name = note.entry.as_ref().map_or("", |entry| entry.name.trim());
                let name = if name.is_empty() { "This entry" } else { name };
                format!("{name} changed on disk. Your draft is safe until you choose.")
            }
            DiskChange::Missing => {
                let words =
                    "This entry’s file was deleted on disk. Your draft is safe until you choose.";
                match self.loaded.as_ref()?.users_of(at).requires {
                    names if names.is_empty() => words.into(),
                    names => format!("{words} {} needs this entry.", name_list(&names)),
                }
            }
        })
    }

    /// Keep the draft: write it over the file as the DM saw it.
    pub fn keep_draft(&mut self) {
        let (Some(change), Some(at)) = (self.disk.take(), self.open) else {
            return;
        };
        let Some(note) = self.note(at) else { return };
        let (owner, path) = (note.owner.clone(), note.path.clone());
        let gone = change == DiskChange::Missing;
        match change {
            DiskChange::Unreadable(_) => {
                if let Some(root) = owner.root() {
                    self.refresh_destination(root);
                }
                return;
            }
            DiskChange::Missing => {}
            DiskChange::Changed(text) => self.rebase(at, Note::read(owner, &path, text)),
            DiskChange::Moved { owner, path, text } => {
                self.stale = true;
                self.rebase(at, Note::read(owner, &path, text));
            }
        }
        self.write(gone);
    }

    /// Take the disk version, or close the entry when its file is gone.
    pub fn lose_draft(&mut self) {
        let (Some(change), Some(at)) = (self.disk.clone(), self.open) else {
            return;
        };
        let (Some(note), Some(loaded)) = (self.note(at).cloned(), &self.loaded) else {
            return;
        };
        let name = note.name().to_owned();
        let (words, label) = match &change {
            DiskChange::Missing => {
                let mut words = format!("Closed “{name}” and discarded its draft.");
                let users = loaded.users_of(at).requires;
                if !users.is_empty() {
                    words.push_str(&format!(
                        " {} now needs a missing entry.",
                        name_list(&users)
                    ));
                }
                (words, format!("Undo close {name}"))
            }
            _ => (
                design::outcome::discarded_draft(&name).to_string(),
                format!("Undo discard of {name}"),
            ),
        };
        self.undo_loss(words, label);
        self.disk = None;
        self.stale = true;
        let note = match change {
            DiskChange::Missing => {
                self.open = None;
                self.source = false;
                self.draft.clear();
                return;
            }
            DiskChange::Unreadable(fault) => Note {
                entry: None,
                error: Some(fault.cause().to_owned()),
                fault: Some(fault),
                text: SharedText::default(),
                ..note
            },
            DiskChange::Changed(text) => Note::read(note.owner, &note.path, text),
            DiskChange::Moved { owner, path, text } => Note::read(owner, &path, text),
        };
        self.source &= note.fault.is_none();
        self.draft.replace(note.text.to_string());
        self.rebase(at, note);
    }

    /// The draft goes on over this version of the file.
    pub(super) fn rebase(&mut self, at: usize, note: Note) {
        self.parsed.take();
        if let Some(loaded) = &mut self.loaded {
            self.stale |= !loaded.set(at, note);
        }
    }

    // Save.

    pub fn save(&mut self) {
        if self.form == Form::Closed && self.editable() && self.save_state().can_save() {
            self.write(false);
        }
    }

    fn write(&mut self, gone: bool) {
        let (Some(at), Some(loaded)) = (self.open, &self.loaded) else {
            return;
        };
        let note = &loaded.notes[at];
        let Some(root) = note.owner.root().map(Path::to_owned) else {
            return;
        };
        let mut gone = gone || note.manifest_gone;
        let absent = gone || note_path(&root, &note.path).is_ok_and(|path| !path.exists());
        if absent && loaded.duplicates(at).is_empty() {
            let mut owners = vec![&note.owner];
            owners.extend(loaded.owners.iter().filter(|owner| **owner != note.owner));
            match self.moved_file(note, &owners) {
                Err(why) => return self.acts.refuse(why),
                Ok(Some((owner, path, text))) if text == *note.text => {
                    let moved = Note {
                        owner,
                        path,
                        ..note.clone()
                    };
                    self.rebase(at, moved);
                    self.stale = true;
                    gone = false;
                }
                Ok(Some((owner, path, text))) => {
                    self.disk = Some(DiskChange::Moved {
                        owner,
                        path,
                        text: text.into(),
                    });
                    return self.acts.refuse(NOTE_CHANGED.as_str());
                }
                Ok(None) => {}
            }
        }
        if self.refusal().is_some() {
            return;
        }
        let Some(note) = self.note(at).cloned() else {
            return;
        };
        let root = note.owner.root().map_or(root, Path::to_owned);
        let baseline = (!gone).then_some(note.text.as_str());
        #[allow(clippy::disallowed_methods, reason = "the Library owns this draft")]
        let written =
            splat_content_ui::file_act::save_entry(&root, &note.path, baseline, &self.draft);
        match written {
            Ok((entry, _)) => self.saved(at, &root, &note, entry),
            Err(why) => match read_disk(&root, &note.path) {
                Err(fault) => self.disk = Some(DiskChange::Unreadable(fault)),
                Ok(text) if text.as_deref() != baseline => {
                    self.disk = Some(DiskChange::at_path(text));
                }
                Ok(_) => {
                    let locked = note_path(&root, &note.path)
                        .is_ok_and(|path| ReadOnly::of(&root, &path).is_some());
                    self.failed = Some((self.draft.revision(), why, locked));
                }
            },
        }
    }

    fn saved(&mut self, at: usize, root: &Path, old: &Note, entry: Entry) {
        let path = root.join(&old.path);
        self.acts.changed(file_object(&path));
        self.acts.changed(draft_object(&path));
        self.acts.changed(format!("links {}", path.display()));
        let renamed = old
            .entry
            .as_ref()
            .filter(|before| before.name != entry.name)
            .map(|before| (before.name.clone(), entry.name.clone()));
        let (id, package) = (old.owner.package_id(), entry.kind == "package");
        let text = self.draft.as_str().to_owned();
        self.rebase(at, Note::from_entry(entry, text, old.owner.clone()));
        // A load that began before this write does not have it.
        self.stale |= self.pending.is_some();
        if package && let (Some(id), Some(note)) = (id, self.note(at)) {
            let name = note.name().to_owned();
            if let Some(loaded) = &mut self.loaded {
                loaded.rename_package(id, &name);
            }
            self.renamed = Some((id, name));
        } else if let Some((old, new)) = renamed {
            self.offer_link_update(&path, old, new);
        }
        self.just_saved = true;
        self.failed = None;
        self.missing_link = None;
        self.opened_by = OpenedBy::Link;
        self.content_changed.folders.insert(root.to_owned());
        let file = Changed::file(old.owner.key(), &old.path);
        self.content_changed.lookup.add(file);
    }

    // Links to a renamed entry.

    fn offer_link_update(&mut self, path: &Path, old: String, new: String) {
        let (Some(loaded), Some(at)) = (&self.loaded, self.open) else {
            return;
        };
        if !loaded.can_rename_links(at, &old, &new) {
            return;
        }
        let count = {
            let linking = loaded.linking(&old).into_iter();
            let files = linking.map(|note| (note.path.as_str(), note.text.as_str()));
            let link = &by_name(&old, &new);
            LinkEdits::count(
                files,
                Renames {
                    link,
                    markdown: None,
                },
            )
        };
        if count == 0 {
            return;
        }
        let file = loaded.notes[at].file();
        self.acts.say(
            format!("links {}", path.display()),
            format!("Change links from “{old}” to “{new}”."),
        );
        let label = format!("Update {}", design::count(count, "link", "links"));
        let (path, saved) = (path.to_owned(), self.draft.as_str().to_owned());
        self.acts.offer(label, move |desk: &mut World| {
            let (library, _) = desk.library();
            if let Err(why) = library.update_links(&path, &file, &saved, &old, &new) {
                library.acts.refuse(why);
            }
        });
    }

    fn update_links(
        &mut self,
        path: &Path,
        (owner, relative): &FileId,
        saved: &str,
        old: &str,
        new: &str,
    ) -> Result<(), String> {
        if let Some(why) = self.page_locked() {
            return Err(why.into());
        }
        let loaded = self
            .loaded
            .as_ref()
            .filter(|_| !self.stale && self.pending.is_none());
        let loaded = loaded.ok_or("Wait for the Library to load.")?;
        let at = loaded.file(*owner, relative);
        let unchanged = || std::fs::read_to_string(path).is_ok_and(|text| text == saved);
        if !at.is_some_and(|at| loaded.can_rename_links(at, old, new)) || !unchanged() {
            return Err(LINKS_NOT_CHANGED.into());
        }
        let files = loaded.linking(old).into_iter().filter_map(|note| {
            Some(Linking {
                root: note.owner.root()?.to_owned(),
                path: note.path.clone(),
                text: note.text.to_string(),
            })
        });
        let files: Vec<_> = files.collect();
        let roots: Vec<_> = files.iter().map(|file| file.root.clone()).collect();
        let link = &by_name(old, new);
        let edits = LinkEdits::plan(
            files,
            Vec::new(),
            Renames {
                link,
                markdown: None,
            },
        )
        .write(|| Ok(()))?;
        let details = edits.report.words();
        if edits.files() == 0 {
            return Err(details);
        }
        roots.iter().for_each(|root| self.wrote(root.clone()));
        let words = format!("Links now say “{new}”. {details}");
        self.did(
            format!("links {}", path.display()),
            words.trim_end().to_owned(),
            "Undo link update".into(),
            move |library, _| {
                let undone = edits.undo().map_err(|report| report.words())?;
                roots.iter().for_each(|root| library.wrote(root.clone()));
                match undone.1.words() {
                    details if details.is_empty() => {}
                    details => library.acts.say("links left", details),
                }
                Ok(())
            },
        );
        Ok(())
    }

    // Corrections.

    /// The heading that differs from the entry's name.
    pub fn heading_fix(&self) -> Option<(String, String)> {
        let parsed = self
            .parsed()
            .filter(|_| self.editable() && self.disk.is_none())?;
        let entry = parsed.entry.as_ref().ok()?;
        let (old, _) = presentation::heading_fix(&self.draft, entry)?;
        Some((old, entry.name.clone()))
    }

    pub fn fix_heading(&mut self) {
        let Some((parsed, file)) = self.parsed().zip(self.open_file()) else {
            return;
        };
        let (Ok(entry), Some(_)) = (&parsed.entry, self.heading_fix()) else {
            return;
        };
        let Some((_, after)) = presentation::heading_fix(&self.draft, entry) else {
            return;
        };
        let (id, before) = (
            self.open_note().map(Note::file),
            self.draft.as_str().to_owned(),
        );
        self.draft.replace(after.clone());
        self.write(false);
        if self.dirty() {
            return;
        }
        self.did(
            file_object(&file),
            format!("The first heading now says {}.", entry.name),
            "Undo heading change".into(),
            move |library, _| {
                let at = id
                    .as_ref()
                    .and_then(|(owner, path)| library.file_at(*owner, path));
                let at = at.filter(|&at| library.note(at).is_some_and(|note| *note.text == *after));
                let at = at.ok_or(NOTE_CHANGED.as_str())?;
                library.show(at, OpenedBy::Dm);
                library.draft.replace(before.clone());
                library.write(false);
                match library.dirty() {
                    false => Ok(()),
                    true => Err(library.failure().unwrap_or(CHANGED_FILE_FIRST).to_owned()),
                }
            },
        );
    }

    /// The numbers that the stat block and the text give differently.
    pub fn vitals(&self) -> Vec<(&'static str, &'static str, i64, String)> {
        let parsed = self.parsed().filter(|_| self.editing());
        let checks =
            parsed.and_then(|parsed| Some(creature::vital_checks(parsed.entry.as_ref().ok()?)));
        let checks = checks.into_iter().flatten();
        checks
            .map(|(key, label, value, words)| (key, label, value, words.to_string()))
            .collect()
    }

    pub fn use_vital(&mut self, key: &'static str, label: &str, value: i64) {
        let Some((parsed, file)) = self.parsed().zip(self.open_file()) else {
            return;
        };
        let Ok(entry) = &parsed.entry else { return };
        let after = match creature::use_vital(&self.draft, entry, key, value) {
            Ok(after) => after,
            Err(why) => return self.acts.refuse(why),
        };
        let (id, before) = (
            self.open_note().map(Note::file),
            self.draft.as_str().to_owned(),
        );
        self.draft.replace(after.clone());
        self.acts.done(
            draft_object(&file),
            format!("The stat block now says {label} {value}."),
            "Undo stat change",
            move |desk: &mut World| {
                let (library, _) = desk.library();
                if library.open_note().map(Note::file) != id || library.draft_text() != after {
                    return Err("The draft changed. Nothing was undone.".into());
                }
                library.draft.replace(before.clone());
                Ok(())
            },
        );
    }

    /// The editor shows: the DM can correct the draft.
    pub fn editing(&self) -> bool {
        self.editable() && self.disk.is_none() && (self.source || self.dirty())
    }

    pub fn manifest_repair(&self) -> Option<ManifestRepair> {
        let note = self
            .open_note()
            .filter(|note| note.is_manifest() && note.error.is_some())?;
        let Owner::Package(module) = &note.owner else {
            return None;
        };
        let deleted = note.error.as_deref() == Some(crate::content_workspace::DELETED_MANIFEST);
        Some(ManifestRepair {
            module: module.clone(),
            path: note.path.clone(),
            exists: !deleted && module.path.join(&note.path).exists(),
        })
    }

    pub fn write_manifest(&mut self) {
        let Some(repair) = self
            .manifest_repair()
            .filter(|_| self.page_locked().is_none())
        else {
            return;
        };
        match ManifestWrite::write_as(&repair.module, &repair.path, repair.exists) {
            Err(why) => self.acts.refuse(why),
            Ok(write) => {
                let root = repair.module.path;
                self.wrote(root.clone());
                self.did(
                    file_object(&root.join(&write.path)),
                    write.message(),
                    format!("Undo write {}", write.path),
                    move |library, _| {
                        write.undo()?;
                        library.wrote(root.clone());
                        Ok(())
                    },
                );
            }
        }
    }

    fn problem_line(&self) -> Option<usize> {
        let note = self.open_note()?;
        repair_problem(&note.path, &self.draft)
            .1
            .or(self.missing_link_line())
    }

    /// Why the entry cannot be read, in the draft or else in its file.
    pub fn problem(&self) -> Option<String> {
        let note = self.open_note().filter(|note| note.fault.is_none())?;
        let (problem, _) = repair_problem(&note.path, &self.draft);
        let Some(error) = &note.error else {
            let refusal = self.refusal().filter(|_| self.dirty())?;
            return Some(problem.unwrap_or(refusal));
        };
        if self.manifest_repair().is_some_and(|repair| !repair.exists) {
            return Some(error.clone());
        }
        let parses = repair_problem(&note.path, &note.text).0.is_none();
        problem
            .or_else(|| self.refusal())
            .or_else(|| parses.then(|| error.clone()))
    }

    /// The row with the link that the DM came to repair.
    fn missing_link_line(&self) -> Option<usize> {
        let (path, target, _) = self.missing_link.as_ref()?;
        let parsed = self
            .parsed()
            .filter(|_| self.open_file().as_ref() == Some(path))?;
        content::list_formats::row_linking(parsed.entry.as_ref().ok()?, target)
    }

    /// The lines of the draft with a link that leads nowhere.
    pub fn broken_lines(&mut self, index: &ContentIndex) -> Vec<(usize, String)> {
        let Some(parsed) = self.parsed().filter(|_| self.editing()) else {
            return Vec::new();
        };
        let Ok(entry) = &parsed.entry else {
            return Vec::new();
        };
        let mut lines = Vec::new();
        let missing = self.missing_link_line();
        if let (Some(line), Some((.., words))) = (missing, &self.missing_link) {
            lines.push((line, format!("Line {line}: {words} Replace the link on this line with another creature, or remove its row.")));
        }
        if entry.kind != "package" {
            let key = (self.draft.revision(), index.generation());
            if self.broken_lines.as_ref().is_none_or(|(at, _)| *at != key) {
                let found = broken_lines(&self.draft, entry, index);
                self.broken_lines = Some((key, found));
            }
            let found = self.broken_lines.iter().flat_map(|(_, lines)| lines);
            lines.extend(
                found
                    .filter(|line| Some(**line) != missing)
                    .map(|line| (*line, format!("Line {line}: This link names no entry."))),
            );
        }
        lines
    }

    // The words over the entry.

    pub fn title(&self) -> String {
        let Some(note) = self.open_note() else {
            return String::new();
        };
        let parsed = self.parsed();
        let reading = parsed.as_ref().and_then(|parsed| parsed.reading.as_ref());
        match reading {
            Some(reading) => reading.title.clone(),
            None if note.entry.is_none() && !note.manifest_gone => {
                let name = Path::new(&note.path).file_name();
                name.map_or_else(
                    || note.name().into(),
                    |name| name.to_string_lossy().into_owned(),
                )
            }
            None => note.name().to_owned(),
        }
    }

    pub fn kind_line(&self) -> String {
        let (Some(at), Some(loaded)) = (self.open, &self.loaded) else {
            return String::new();
        };
        let note = &loaded.notes[at];
        let one = |section: Section| section.label().trim_end_matches('s').to_owned();
        if note.error.is_some() {
            return match note.unreadable_kind() {
                Section::Unreadable | Section::Other => String::new(),
                Section::PackageDetails => "Package".into(),
                kind => one(kind),
            };
        }
        let scope = match &note.owner {
            Owner::Builtin => None,
            Owner::Package(module) => Some(Scope::Package(module.id)),
            Owner::Campaign(_) => Some(Scope::Campaign),
        };
        let parsed = self.parsed();
        let entry = parsed
            .as_ref()
            .and_then(|parsed| parsed.entry.as_ref().ok());
        let level = entry
            .filter(|_| {
                parsed
                    .as_ref()
                    .is_some_and(|parsed| parsed.reading.is_some())
            })
            .and_then(presentation::class_level);
        let line = match level {
            Some(level) if note.owner == Owner::Builtin => {
                return format!("Class feature · {level} · {BUILTIN_NAME}");
            }
            Some(level) => format!("Class feature · {level}"),
            None => {
                let spell = entry.and_then(|entry| spell_kind(entry.fields.get("splat_spell")?));
                rule_kind(
                    &loaded.subtitle(at, scope),
                    spell,
                    note.owner == Owner::Builtin,
                )
            }
        };
        match line.is_empty() {
            true => one(note.section()),
            false => line,
        }
    }

    /// The entry's source and its state: an icon, the words and a colour.
    pub fn status(&self, campaigns: &Campaigns) -> (&'static str, String, design::Color) {
        use design::{Tone, icons};
        let colors = design::colors();
        let (Some(at), Some(loaded)) = (self.open, &self.loaded) else {
            return (icons::EDIT, String::new(), colors.document.clean);
        };
        let note = &loaded.notes[at];
        let (name, package) = match &note.owner {
            Owner::Builtin => {
                let words = "Built-in · Read only".to_owned();
                return (icons::READ_ONLY, words, colors.document.read_only);
            }
            Owner::Package(module) => (module.name.as_str(), Some(module.id)),
            Owner::Campaign(_) => ("Campaign", None),
        };
        let tone = |tone: Tone, words: String| {
            let (icon, color) = tone.parts_in(colors.result);
            (icon, words, color)
        };
        let unreadable = matches!(self.disk, Some(DiskChange::Unreadable(_)));
        let about = note
            .entry
            .as_ref()
            .is_some_and(|entry| entry.kind == "package");
        if note.manifest_gone && !unreadable && !about {
            return tone(Tone::Warning, format!("{name} · Manifest deleted"));
        }
        if unreadable || note.error.is_some() {
            let mut words = format!("{name} · Cannot be read");
            if self.dirty() && !unreadable {
                words.push_str(" on disk");
                if self.problem().is_none() && self.failure().is_none() && self.disk.is_none() {
                    words.push_str(" · Correction ready");
                }
            }
            return tone(Tone::Error, words);
        }
        if self.read_only() {
            let words = format!("{name} · Read only");
            return (icons::READ_ONLY, words, colors.document.read_only);
        }
        let known = campaigns.active_id().is_some() && loaded.chosen.is_some();
        let state = match package {
            None => "Editable".to_owned(),
            Some(_) if about && self.dirty() => "Package draft".into(),
            Some(_) if campaigns.active_id().is_none() => "No campaign open".into(),
            Some(_) if !known => "Campaign choices unknown".into(),
            Some(id) if about => {
                let count = loaded.index().package_count(id).unwrap_or_default();
                chosen_count(count, loaded.whole.contains(&id))
            }
            Some(_) if loaded.chose(at) => "Chosen for this campaign".into(),
            Some(_) if loaded.in_scope(at, Scope::Uses) => "Required by this campaign".into(),
            Some(_) => "Not chosen".into(),
        };
        let words = match about && !self.dirty() {
            true => state,
            false => format!("{name} · {state}"),
        };
        (icons::EDIT, words, colors.document.clean)
    }

    pub fn obsidian(&self) -> bool {
        let note = self.open_note().filter(|note| note.fault.is_none());
        note.is_some_and(|note| match (&note.owner, note.owner.root()) {
            (Owner::Campaign(_), _) => true,
            (_, Some(root)) => root.ancestors().any(|up| up.join(".obsidian").is_dir()),
            _ => false,
        })
    }

    // The ways to end a double.

    pub fn repairs(&mut self) -> Arc<Vec<Repair>> {
        let (Some(at), Some(loaded)) = (self.open, &self.loaded) else {
            return Arc::default();
        };
        let revision = loaded.index().revision();
        if self
            .repairs
            .as_ref()
            .is_none_or(|(kept, seen, _)| (*kept, *seen) != (at, revision))
        {
            self.repairs = Some((at, revision, Arc::new(loaded.repairs(at))));
        }
        self.repairs
            .as_ref()
            .map_or_else(Arc::default, |(.., repairs)| Arc::clone(repairs))
    }

    pub fn separate(&mut self, copies: &[(DuplicateCopy, String)], campaigns: &Campaigns) {
        if let Err(why) = self.separate_copies(copies, campaigns) {
            self.acts.refuse(why);
        }
    }

    fn separate_copies(
        &mut self,
        copies: &[(DuplicateCopy, String)],
        campaigns: &Campaigns,
    ) -> Result<(), String> {
        if let Some(why) = self.page_locked() {
            return Err(why.into());
        }
        for (copy, _) in copies {
            if !copy.key().current(campaigns) {
                return Err(copy.changed());
            }
        }
        let edits = ContentEdits::new_identities(copies)?;
        let Some((first, _)) = copies.first() else {
            return Ok(());
        };
        let key = first.key().clone();
        let file = Path::new(first.path()).file_name().unwrap_or_default();
        let folder = key.root.file_name().unwrap_or_default().to_string_lossy();
        let (object, words) = match copies.len() {
            1 => (
                first.root().join(first.path()),
                format!("{} is now a separate entry.", file.to_string_lossy()),
            ),
            count => (
                key.root.clone(),
                format!("{count} files in {folder}/ are now separate entries."),
            ),
        };
        self.wrote(key.root.clone());
        let label = "Undo separate entries".to_owned();
        self.did(
            file_object(&object),
            words,
            label,
            move |library, campaigns| {
                if !key.current(campaigns) {
                    return Err("The folder’s registration changed. Nothing was undone.".into());
                }
                edits.undo()?;
                library.wrote(key.root.clone());
                Ok(())
            },
        );
        Ok(())
    }

    // Other acts on the entry.

    /// The entry with its saved text, to copy elsewhere.
    pub fn copy_open(&mut self) {
        let Some(note) = self.open_note() else { return };
        self.copy = note.entry.clone().map(|entry| CopySource {
            entry,
            text: note.text.to_string(),
            root: note.owner.root().map(Path::to_owned),
            campaign: match &note.owner {
                Owner::Campaign(campaign) => Some(campaign.clone()),
                _ => None,
            },
        });
    }

    pub fn make_npc_note(&mut self) {
        let Some(note) = self.open_note() else { return };
        if let (Owner::Campaign(campaign), Some(entry)) = (&note.owner, &note.entry) {
            let campaign = campaign.clone();
            match crate::world::make_npc_note(&campaign, entry) {
                Ok(made) => {
                    self.wrote(campaign.path.clone());
                    self.open_world_npc = Some((campaign, made));
                }
                Err(why) => self.acts.refuse(why),
            }
        }
    }

    /// The button that chooses the entry or its package for the campaign.
    pub fn choose_label(&self, campaigns: &Campaigns) -> Option<&'static str> {
        let (at, loaded) = (self.open?, self.loaded.as_ref()?);
        let note = &loaded.notes[at];
        let package = note.owner.package_id()?;
        campaigns.active_id()?;
        loaded.chosen.as_ref()?;
        if note.entry.as_ref()?.kind == "package" {
            return (self.about_open() && !self.dirty() && !loaded.whole.contains(&package))
                .then_some("Use whole package now");
        }
        (!loaded.in_scope(at, Scope::Uses)).then_some("Choose for this campaign")
    }

    pub fn choose_open(&mut self, campaigns: &Campaigns) {
        let (Some(note), Some(campaign)) = (self.open_note(), campaigns.active_campaign()) else {
            return;
        };
        let (Some(package), Some(entry)) = (note.owner.package_id(), &note.entry) else {
            return;
        };
        let object = format!("choice {}", campaign.id);
        let label = "Undo package choice".to_owned();
        if entry.kind != "package" {
            let words = format!("{} is now chosen for this campaign.", entry.name);
            return match campaigns.choose_in_campaign(campaign.id, package, Some(entry.id)) {
                Ok(choice) => {
                    self.wrote(campaign.path);
                    self.made(object, Made::choice(choice), words, label);
                }
                Err(why) => self.acts.refuse(why),
            };
        }
        let choice = match campaigns.choose_whole_package(campaign.id, package) {
            Ok(choice) => choice,
            Err(why) => return self.acts.refuse(why),
        };
        self.wrote(campaign.path.clone());
        let words = "Every entry in this package is now chosen for this campaign.".to_owned();
        self.did(object, words, label, move |library, campaigns| {
            campaigns.original_campaign(campaign.id, &campaign.path)?;
            campaigns.check_choice()?;
            let mut document = CampaignDocument::load(&campaign)?;
            if document.selections != choice.after {
                return Err(CHOICES_CHANGED.into());
            }
            document.selections.clone_from(&choice.before);
            document.save()?;
            library.wrote(campaign.path.clone());
            Ok(())
        });
    }

    /// The entries of the campaign that this package's entry links to: another campaign that
    /// uses the package does not have them.
    pub fn campaign_links(&self, index: &ContentIndex) -> Vec<(Uuid, String, String)> {
        let open = self
            .open_note()
            .filter(|_| !self.source && self.disk.is_none());
        let Some((Owner::Package(package), Some(entry))) =
            open.map(|note| (&note.owner, &note.entry))
        else {
            return Vec::new();
        };
        let found = index.campaign_dependencies(entry).into_iter();
        found
            .map(|at| {
                let (linked, package) = (&index.items[at].entry, &package.name);
                let words = format!(
                    "{} links to {}, which is in this campaign only. Another campaign that uses {package} will not find it.",
                    entry.name, linked.name
                );
                (linked.id, words, format!("Copy {} to {package}", linked.name))
            })
            .collect()
    }

    pub fn copy_linked(&mut self, id: Uuid, campaigns: &Campaigns) {
        if let Err(why) = self.copy_linked_entry(id, campaigns) {
            self.acts.refuse(why);
        }
    }

    fn copy_linked_entry(&mut self, id: Uuid, campaigns: &Campaigns) -> Result<(), String> {
        if let Some(why) = self.page_locked() {
            return Err(why.into());
        }
        let (Some(note), Some(loaded)) = (self.open_note(), &self.loaded) else {
            return Ok(());
        };
        let Owner::Package(package) = &note.owner else {
            return Ok(());
        };
        let package = package.clone();
        let linked = loaded
            .entries_with_id(id)
            .first()
            .map(|&at| &loaded.notes[at]);
        let linked = linked.ok_or("The linked entry cannot be read.")?;
        let entry = linked
            .entry
            .clone()
            .ok_or("The linked entry cannot be read.")?;
        let source = CopySource {
            entry,
            text: linked.text.to_string(),
            root: linked.owner.root().map(Path::to_owned),
            campaign: None,
        };
        let name = source.entry.name.clone();
        let catalogue = Catalogue::load(campaigns.modules(), campaigns.active_campaign().as_ref())?;
        let plan = CopyPlan::prepare(&source, &package.path, None, &name, "", &catalogue)?;
        let made = plan.save_linked(&source.entry, &note.path, &note.text)?;
        let path = note.path.clone();
        self.wrote(package.path.clone());
        self.did(
            file_object(&package.path.join(&path)),
            format!("{name} copied to {} and linked.", package.name),
            format!("Undo copy {name}"),
            move |library, _| {
                note_path(&package.path, &plan.relative)?;
                made.undo_linked(&package.path, &path)?;
                library.wrote(package.path.clone());
                Ok(())
            },
        );
        Ok(())
    }

    /// Move the open entry of the campaign out of its folder.
    pub fn delete_entry(&mut self) {
        let (Some(at), Some(loaded)) = (self.open.filter(|_| !self.dirty()), &self.loaded) else {
            return;
        };
        let note = &loaded.notes[at];
        let (Owner::Campaign(campaign), Some(file)) = (&note.owner, entry_file(note)) else {
            return;
        };
        let root = campaign.path.clone();
        let path = match note_path(&root, &note.path) {
            Ok(path) => path,
            Err(why) => return self.acts.refuse(why),
        };
        if let Some(locked) = ReadOnly::of(&root, &path) {
            return self.acts.refuse(locked.delete_reason());
        }
        let (name, id) = (note.name().to_owned(), campaign.id);
        let words = deleted_words(&name, &loaded.users_of(at));
        let act = match FileAct::delete_seen(&path, &Print::of(note.text.as_bytes()), Action::Write)
        {
            Ok(act) => act,
            Err(why) => return self.acts.refuse(why),
        };
        self.wrote(root.clone());
        let label = format!("Undo delete {name}");
        self.did(
            file_object(&path),
            words,
            label,
            move |library, campaigns| {
                campaigns.original_campaign(id, &root)?;
                act.undo_with(|_, _| Action::RestoreEntry)?;
                library.wrote(root.clone());
                library.read_file(file.clone(), Some(id));
                Ok(())
            },
        );
    }
}

fn broken_lines(draft: &str, entry: &Entry, index: &ContentIndex) -> Vec<usize> {
    let from = crate::lookup::NoteFile::of(entry);
    let (mut front, mut fence) = (false, false);
    let mut lines = Vec::new();
    for (at, line) in draft.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed == "---" && (at == 0 || front) {
            front = at == 0;
        } else if front {
        } else if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fence = !fence;
        } else if !fence && !presentation::hidden_provenance_line(line) {
            let links = crate::world::links_in(line);
            if links.iter().any(|link| index.link_is_missing(link, &from)) {
                lines.push(at + 1);
            }
        }
    }
    lines
}
