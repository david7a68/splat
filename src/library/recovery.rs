//! The unsaved words that stay through a close or a crash.
use super::*;
use serde::{Deserialize, Serialize};
use splat_content::recovery::{Claim, Drafts, Kind};
use std::collections::BTreeMap;

/// The state that the last checkpoint wrote.
#[derive(PartialEq)]
pub(super) struct Stamp {
    file: FileId,
    baseline: SharedText,
    draft: Revision,
    refused: Revision,
}

/// A draft over the file that it started from.
#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Source {
    pub(super) file: FileId,
    /// A bare UUID means one file across all sources. A local ID names only this file's source.
    unique_id: Option<entry::MoveId>,
    baseline: String,
    manifest_gone: bool,
    pub(super) words: String,
    /// The words of each field of the form that its table cannot hold.
    refused: BTreeMap<String, String>,
    /// The DM was in it at the end. The next start opens it again.
    open: bool,
}

fn all_words(words: &str, refused: &BTreeMap<String, String>) -> String {
    let refused = refused
        .iter()
        .map(|(label, words)| format!("\n\n{label}: {words}"));
    words.to_owned() + &refused.collect::<String>()
}

impl Source {
    fn observe(&mut self, scan: &mut entry::DraftScan<'_>) -> bool {
        let before = self.unique_id;
        self.unique_id = before.and_then(|id| id.checked(scan, self.file.0));
        self.unique_id != before
    }

    /// All words of the draft, for the DM to read.
    pub fn all_words(&self) -> String {
        all_words(&self.words, &self.refused)
    }

    /// Follow a missing entry by ID first. The old path can belong to a
    /// different campaign even when the draft moved to a valid new one.
    fn compare(&self, owner: &Owner, note: Option<&Note>) -> entry::Disk {
        if note.is_none() && self.unique_id.is_some() {
            return Ok(Some(DiskChange::Looking(entry::Then::Ask)));
        }
        let file = match note {
            Some(note) => note.checked_file()?,
            None => owner.checked_file(&self.file.1)?,
        };
        Ok(match note {
            Some(Note {
                fault: Some(fault), ..
            }) => Some(DiskChange::Unreadable(fault.clone())),
            Some(note) if !note.manifest_gone() && *note.text == *self.words => None,
            Some(note)
                if note.manifest_gone() == self.manifest_gone && *note.text == *self.baseline =>
            {
                None
            }
            Some(note) if !note.manifest_gone() => Some(DiskChange::Changed((&*note.text).into())),
            _ => Some(DiskChange::in_place(file)),
        })
    }

    /// The file says all that the draft says.
    fn is_saved(&self, note: &Note) -> bool {
        self.refused.is_empty() && !note.manifest_gone() && *note.text == *self.words
    }
}

/// The place of a draft in the file of drafts.
#[derive(Default)]
pub(super) struct Slot {
    editor: Editor,
    number: Option<usize>,
}

impl Slot {
    /// The draft there, while its editor has it.
    fn kept(&self, drafts: &Drafts) -> Option<Claim> {
        drafts.open(&self.editor, Kind::source(self.number?))
    }

    /// A free place. One that waits with the same words is this draft, after its editor lost it.
    fn find(&mut self, drafts: &mut Drafts, source: &Source) -> Claim {
        let number = pending_sources(drafts)
            .find_map(|(slot, waiting)| (waiting == *source).then_some(slot));
        let number = number.unwrap_or_else(|| drafts.free_source());
        self.number = Some(number);
        let (claim, _) = drafts.claim::<Source>(&self.editor, Kind::source(number));
        claim
    }
}

/// A draft that the DM left for another entry. It waits here until the DM opens its entry again.
pub(super) struct Left {
    source: Source,
    name: String,
    place: String,
    slot: Slot,
    written: bool,
}

impl Left {
    /// A later deletion cannot turn a known copy into this draft's destination.
    fn observe(&mut self, scan: &mut entry::DraftScan<'_>) {
        if self.source.observe(scan) {
            self.written = false;
        }
    }

    /// The next load has the owner of the file, or only this copy has the words.
    pub fn stays(&self, campaigns: &Campaigns) -> bool {
        !self.written || source_root(self.source.file.0, campaigns).is_some()
    }

    fn write(&mut self, drafts: &mut Drafts) {
        match self.slot.kept(drafts) {
            Some(claim) if self.written => claim.unchanged(drafts),
            claim => {
                let claim = claim.unwrap_or_else(|| self.slot.find(drafts, &self.source));
                claim.update(drafts, &self.source);
            }
        }
        self.written = true;
    }
}

/// A draft that waits for its package.
#[derive(Clone)]
pub struct WaitingSource {
    slot: usize,
    campaign: Option<Uuid>,
    file: FileId,
    id: Option<Uuid>,
}

fn source_root(owner: OwnerKey, campaigns: &Campaigns) -> Option<&Path> {
    match owner {
        OwnerKey::Package(id) => Some(&campaigns.registered_module(id)?.path),
        OwnerKey::Campaign(id) if Some(id) == campaigns.active_id() => {
            Some(&campaigns.campaign(id)?.path)
        }
        _ => None,
    }
}

fn pending_sources(drafts: &Drafts) -> impl Iterator<Item = (usize, Source)> + '_ {
    drafts
        .sources()
        .into_iter()
        .filter_map(|slot| Some((slot, drafts.pending_source(slot)?)))
}

impl WaitingSource {
    pub fn key(&self) -> String {
        format!("{:?}:{:?}:{:?}", self.campaign, self.file, self.id)
    }

    pub fn registered(&self, campaigns: &Campaigns) -> bool {
        source_root(self.file.0, campaigns).is_some()
    }

    pub fn label(&self, campaigns: &Campaigns) -> String {
        let (owner, path) = &self.file;
        let package = match *owner {
            OwnerKey::Package(id) => campaigns
                .labeled_packages()
                .find(|(module, _)| module.id == id)
                .map(|(_, label)| label)
                .or_else(|| Some(campaigns.unregistered_module(id)?.name.clone()))
                .unwrap_or_else(|| id.to_string()),
            OwnerKey::Campaign(_) => "Campaign".to_owned(),
            OwnerKey::Builtin => "Built-in".to_owned(),
        };
        format!("{package} · {path}")
    }

    pub fn read(&self, drafts: &Drafts) -> Option<Source> {
        let source: Source = drafts.pending_source(self.slot)?;
        let same = drafts.campaign() == self.campaign
            && source.file == self.file
            && source.unique_id.and_then(entry::MoveId::unique) == self.id;
        same.then_some(source)
    }

    /// Drop the draft, if it still is the one that the DM saw.
    pub fn discard(&self, drafts: &mut Drafts, seen: &Source) -> bool {
        if self.read(drafts).as_ref() != Some(seen) {
            return false;
        }
        let editor = Editor::default();
        let (claim, _) = drafts.claim::<Source>(&editor, Kind::source(self.slot));
        claim.resolved(drafts);
        true
    }

    /// No other draft is for this entry.
    pub fn vacant(&self, drafts: &Drafts, library: &Library) -> bool {
        let open = library.open_note().filter(|_| library.dirty());
        let same_id = |id: Option<Uuid>| self.id.is_some() && self.id == id;
        drafts.campaign() == self.campaign
            && !library.has_draft(&self.file)
            && !open.is_some_and(|note| same_id(note.entry.as_ref().map(|entry| entry.id)))
            && !Library::waiting_sources(drafts)
                .any(|other| other.file == self.file || same_id(other.id))
    }
}

impl Library {
    /// A search for one draft can see a copy of another, even when the
    /// editor keeps the old list on screen.
    pub(super) fn observe_drafts(&mut self, loaded: &Loaded) {
        let mut scan = entry::DraftScan::new(loaded);
        for left in self.left_drafts.values_mut() {
            left.observe(&mut scan);
        }
        for source in self.discarded_drafts.iter().filter_map(Weak::upgrade) {
            source.borrow_mut().observe(&mut scan);
        }
        self.observe_draft_files(&mut scan);
    }

    pub fn waiting_sources(drafts: &Drafts) -> impl Iterator<Item = WaitingSource> + '_ {
        pending_sources(drafts).map(|(slot, saved)| WaitingSource {
            slot,
            campaign: drafts.campaign(),
            file: saved.file,
            id: saved.unique_id.and_then(entry::MoveId::unique),
        })
    }

    pub fn release_forms(&mut self) {
        self.form = Form::Closed;
        self.package = Packages::default();
        self.new_entry = NewEntry::default();
    }

    /// The open draft, with the file that it started from.
    pub(super) fn unsaved_source(&self) -> Option<Source> {
        let note = self.open_note().filter(|_| self.dirty())?;
        Some(Source {
            file: note.file(),
            unique_id: self.move_id(),
            baseline: note.text.to_string(),
            manifest_gone: note.manifest_gone(),
            words: self.draft.as_str().to_owned(),
            refused: (*self.fields.refused).clone(),
            open: true,
        })
    }

    /// A field discard or correction belongs to the entry even while another entry is open.
    /// Compare only the part that the step changes. Keep the other fields and the draft's slot.
    pub(super) fn remember_edit(
        &mut self,
        object: String,
        result: String,
        label: String,
        mut change: impl FnMut(&mut String, &mut BTreeMap<String, String>) -> bool + 'static,
    ) {
        let Some(note) = self.open_note() else { return };
        let (file, baseline) = (note.file(), note.text.clone());
        let changed = format!("The draft of {} changed. Check {}.", note.name(), note.path);
        let redo = design::acts::Redo::NoWords;
        self.acts
            .swap(object, result, label, redo, move |desk: &mut World| {
                let (library, _) = desk.library();
                let here = library.open_note().is_some_and(|note| note.file() == file);
                if here {
                    if library.open_note().is_none_or(|note| note.text != baseline) {
                        return Err(changed.clone());
                    }
                    let mut text = library.draft.as_str().to_owned();
                    let mut refused = (*library.fields.refused).clone();
                    if !change(&mut text, &mut refused) {
                        return Err(changed.clone());
                    }
                    if library.draft.as_str() != text {
                        library.draft.replace(text);
                    }
                    library.fields.refused.set(refused);
                    return Ok(());
                }
                if let Some(left) = library.left_drafts.get_mut(&file) {
                    let source = &mut left.source;
                    if source.baseline != baseline.as_str()
                        || !change(&mut source.words, &mut source.refused)
                    {
                        return Err(changed.clone());
                    }
                    left.written = false;
                    if source.words == source.baseline
                        && source.refused.is_empty()
                        && let Some(ended) = library.left_drafts.remove(&file)
                    {
                        library.ended_drafts.push(ended.slot);
                    }
                    return Ok(());
                }
                // Discarding the last unfinished field can leave a clean entry with no draft.
                let at = library
                    .file_at(file.0, &file.1)
                    .ok_or_else(|| changed.clone())?;
                let note = library.note(at).ok_or_else(|| changed.clone())?;
                let mut source = Source {
                    file: file.clone(),
                    unique_id: library
                        .catalogue_origin(at)
                        .and_then(entry::NextEdit::move_id),
                    baseline: baseline.to_string(),
                    manifest_gone: note.manifest_gone(),
                    words: note.text.to_string(),
                    refused: BTreeMap::new(),
                    open: false,
                };
                if note.text != baseline || !change(&mut source.words, &mut source.refused) {
                    return Err(changed.clone());
                }
                let left = Left {
                    source,
                    name: note.name().to_owned(),
                    place: owner_words(&note.owner),
                    slot: Slot::default(),
                    written: false,
                };
                library.left_drafts.insert(file.clone(), left);
                Ok(())
            });
    }

    /// The open draft waits for its entry, so that another entry can open. False when the DM must
    /// first choose what to do with its changed file.
    pub fn leave_draft(&mut self) -> bool {
        if !self.dirty() {
            return true;
        }
        let source = self.unsaved_source().filter(|source| {
            let other = self.left_drafts.contains_key(&source.file);
            self.disk.is_none() && !other
        });
        let (Some(source), Some((name, place))) = (source, self.draft_place()) else {
            return false;
        };
        let left = Left {
            source: Source {
                open: false,
                ..source
            },
            name,
            place,
            slot: std::mem::take(&mut self.draft_slot),
            written: false,
        };
        self.left_drafts.insert(left.source.file.clone(), left);
        self.checkpoint = None;
        self.focus = None;
        self.close_entry();
        true
    }

    /// When the requested work cannot open in Lookup, show what keeps the Library here.
    pub(super) fn leave_draft_or_refuse(&mut self) -> bool {
        if self.leave_draft() {
            return true;
        }
        self.refocus_draft();
        self.acts.refuse(CHANGED_FILE_FIRST);
        false
    }

    /// The open draft has this place now. The draft that had the place before is saved or discarded.
    fn use_slot(&mut self, slot: Slot) {
        self.ended_drafts
            .push(std::mem::replace(&mut self.draft_slot, slot));
        self.checkpoint = None;
    }

    /// Go on with the draft that the DM left in the entry that opens now.
    pub(super) fn resume_draft(&mut self, at: usize) {
        let Some(file) = self.note(at).map(Note::file) else {
            return;
        };
        let Some(mut left) = self.left_drafts.remove(&file) else {
            return;
        };
        let Some((at, disk)) = self.over_file(&mut left.source) else {
            self.left_drafts.insert(file, left);
            return;
        };
        self.use_slot(left.slot);
        self.take_words(at, disk, left.source);
    }

    /// Open the entry of a draft that the DM left, also when its file is gone.
    pub fn open_left(&mut self, file: &FileId) {
        if !self.left_drafts.contains_key(file) || !self.leave_draft_or_refuse() {
            return;
        }
        let Some(left) = self.left_drafts.remove(file) else {
            return;
        };
        match self.restore_source(left.source.clone()) {
            Some(()) => {
                self.use_slot(left.slot);
                self.focus = Some(Focus::Kept);
            }
            None => drop(self.left_drafts.insert(file.clone(), left)),
        }
    }

    /// The drafts that wait: the file, the name and the place of each entry.
    pub fn left_drafts(&self) -> impl Iterator<Item = (&FileId, &str, &str)> {
        let rows = self.left_drafts.iter();
        rows.map(|(file, left)| (file, &*left.name, &*left.place))
    }

    /// The name of the entry in this file, when it has words that are not in the file.
    pub fn draft_of(&self, file: &FileId) -> Option<&str> {
        let open = self.open_note().filter(|note| {
            let (owner, path) = file;
            note.path == *path && note.owner.key() == *owner && self.dirty()
        });
        let left = self.left_drafts.get(file).map(|left| &*left.name);
        open.map(Note::name).or(left)
    }

    pub(super) fn has_draft(&self, file: &FileId) -> bool {
        self.draft_of(file).is_some()
    }

    /// This note of the campaign has words that are not in its file.
    pub fn has_draft_at(&self, path: &str) -> bool {
        let file = |id| (OwnerKey::Campaign(id), path.to_owned());
        self.campaign.is_some_and(|id| self.has_draft(&file(id)))
    }

    /// The note that has this place on disk.
    pub(super) fn file_id(&self, path: &Path) -> Option<FileId> {
        self.loaded.as_ref()?.owners.iter().find_map(|owner| {
            let inside = path.strip_prefix(owner.root()?).ok()?;
            let parts: Option<Vec<_>> = inside.iter().map(|part| part.to_str()).collect();
            Some((owner.key(), parts?.join("/")))
        })
    }

    /// The comparison and its copy include even the fields that cannot go in the file.
    pub fn draft_for_review(&mut self) -> Arc<str> {
        let refused = &self.fields.refused;
        if refused.is_empty() {
            return self.draft.shared();
        }
        let key = (self.draft.revision(), refused.revision());
        self.fields
            .comparison
            .get_or(key, || all_words(&self.draft, refused).into())
            .clone()
    }

    /// The files and words of the open draft and drafts left with their entries.
    pub fn draft_words(&self) -> impl Iterator<Item = (PathBuf, String)> {
        let open = self.open_file().filter(|_| self.dirty());
        let open = open.map(|file| (file, all_words(self.draft_text(), &self.fields.refused)));
        let left = self.left_drafts.values().filter_map(|left| {
            let (owner, path) = &left.source.file;
            let owners = &self.loaded.as_ref()?.owners;
            let owner = owners.iter().find(|known| known.key() == *owner)?;
            Some((owner.root()?.join(path), left.source.all_words()))
        });
        open.into_iter().chain(left)
    }

    /// A file action must also check drafts before the Library has read their entries.
    pub fn protected_words(
        &self,
        campaigns: &Campaigns,
        drafts: Option<&Drafts>,
    ) -> impl Iterator<Item = (PathBuf, String)> {
        let current = drafts.filter(|drafts| drafts.campaign() == campaigns.active_id());
        let waiting = current.into_iter().flat_map(pending_sources);
        self.draft_words()
            .chain(waiting.filter_map(move |(_, source)| {
                let root = source_root(source.file.0, campaigns)?;
                Some((root.join(&source.file.1), source.all_words()))
            }))
    }

    /// Take back the unsaved words after a start, and write down those of now.
    pub fn recover(&mut self, drafts: &mut Drafts, campaigns: &Campaigns) {
        let (forms, saved) = drafts.claim(&self.forms_editor, Kind::LIBRARY_FORMS);
        if let Some((form, entry, package)) = saved {
            (self.form, self.new_entry, self.package) = (form, entry, package);
            self.package.copy_campaign = drafts.campaign();
        }
        if self.new_entry.changed() && self.new_entry.destination.is_none() {
            self.new_entry.destination = self.new_owner(campaigns).map(|owner| owner.key());
        }
        let dirty = self.entry_draft() || self.package_draft();
        forms.changes(drafts, dirty, || {
            (self.form, &self.new_entry, &self.package)
        });

        for ended in std::mem::take(&mut self.ended_drafts) {
            if let Some(claim) = ended.kept(drafts) {
                claim.resolved(drafts);
            }
        }
        for left in self.left_drafts.values_mut() {
            left.write(drafts);
        }

        let Some(key) = self.load_key.as_ref() else {
            return;
        };
        if self.loaded.is_none() || key.campaign() != campaigns.active_id() {
            return;
        }
        if self.pending.is_none() && !self.stale && key.matches(campaigns) {
            self.take_waiting(drafts);
        }
        let claim = self.draft_slot.kept(drafts);
        let (Some(note), true) = (self.open_note(), self.dirty()) else {
            if let Some(claim) = claim {
                claim.resolved(drafts);
            }
            self.checkpoint = None;
            return;
        };
        let stamp = Stamp {
            file: note.file(),
            baseline: note.text.clone(),
            draft: self.draft.revision(),
            refused: self.fields.refused.revision(),
        };
        if self.checkpoint.as_ref() == Some(&stamp)
            && let Some(claim) = claim
        {
            return claim.unchanged(drafts);
        }
        if let Some(source) = self.unsaved_source() {
            let claim = claim.unwrap_or_else(|| self.draft_slot.find(drafts, &source));
            claim.update(drafts, source);
        }
        self.checkpoint = Some(stamp);
    }

    /// The draft that the DM chose before the Library had read its notes.
    fn chosen_draft(&mut self, drafts: &Drafts) -> Option<usize> {
        let draft = |wanted: &mut Wanted| matches!(wanted, Wanted::Draft(_));
        match self.wanted.take_if(draft)? {
            Wanted::Draft(source) => source.read(drafts).map(|_| source.slot),
            _ => None,
        }
    }

    /// The Library opens this draft as soon as it has read its notes.
    pub fn resume_source(&mut self, source: WaitingSource) {
        self.wanted = Some(Wanted::Draft(source));
    }

    /// Take the drafts that wait in the file. The one that the DM chose opens, else the one that was
    /// open at the end. Each other one waits for its entry.
    fn take_waiting(&mut self, drafts: &mut Drafts) {
        let chosen = self.chosen_draft(drafts);
        // The DM asked for an entry meanwhile.
        let asked =
            self.wanted.is_some() || self.open.is_some() && self.opened_by != OpenedBy::Preview;
        let form = self.form;
        let mut numbers = drafts.sources();
        numbers.sort_by_key(|&number| Some(number) != chosen);
        for number in numbers {
            let slot = Slot {
                number: Some(number),
                ..Slot::default()
            };
            let (waiting, saved) = drafts.claim::<Source>(&slot.editor, Kind::source(number));
            // One entry has one draft here. Another one stays in the menu of the drafts.
            let saved = saved.filter(|saved| !self.has_draft(&saved.file));
            let Some((saved, owner)) = saved.and_then(|saved| {
                let owner = self.source_owner(&saved)?;
                Some((saved, owner))
            }) else {
                continue;
            };
            let opens = chosen.map_or(saved.open && !asked, |chosen| chosen == number);
            if opens && !self.dirty() && self.draft_slot.kept(drafts).is_none() {
                if self.restore_source(saved).is_some() {
                    waiting.unchanged(drafts);
                    self.use_slot(slot);
                }
                // A form that the DM opened meanwhile stays over a draft that nobody asked for.
                match chosen {
                    Some(_) => self.refocus_draft(),
                    None => self.form = form,
                }
                continue;
            }
            let note = self.file_at(saved.file.0, &saved.file.1);
            let note = note.and_then(|at| self.note(at));
            if note.is_some_and(|note| saved.is_saved(note) && note.checked_file().is_ok()) {
                waiting.resolved(drafts);
                continue;
            }
            let name = note.map_or_else(|| saved.file.1.clone(), |note| note.name().to_owned());
            waiting.unchanged(drafts);
            let mut left = Left {
                name,
                place: owner_words(&owner),
                source: Source {
                    open: false,
                    ..saved
                },
                slot,
                written: true,
            };
            if let Some(loaded) = &self.loaded {
                left.observe(&mut entry::DraftScan::new(loaded));
            }
            self.left_drafts.insert(left.source.file.clone(), left);
        }
        // The entry can be open already, with the words of its file.
        if let Some(at) = self.open.filter(|_| !self.dirty()) {
            self.resume_draft(at);
        }
    }

    /// Who has the file of a draft, if the DM can write there.
    fn source_owner(&self, source: &Source) -> Option<Owner> {
        let mut owners = self.loaded.as_ref()?.owners.iter();
        let owner = owners.find(|owner| owner.key() == source.file.0)?;
        owner.editable().then(|| owner.clone())
    }

    /// Put a draft back over its file as the file is now. A file that changed meanwhile asks the
    /// DM. Nothing when the place of the file is not known.
    pub(super) fn restore_source(&mut self, mut source: Source) -> Option<()> {
        if self.has_draft(&source.file) || !self.leave_draft() {
            return None;
        }
        let owner = self.source_owner(&source)?;
        let (at, disk) = self.over_file(&mut source)?;
        if matches!(disk, Ok(None)) && self.note(at).is_some_and(|note| source.is_saved(note)) {
            return Some(());
        }
        if let Some(package) = owner.package_id() {
            self.view.scope = Scope::Package(package);
        }
        self.close_entry();
        self.open_entry(at);
        self.take_words(at, disk, source);
        Some(())
    }

    /// The open entry shows its draft in the editor.
    fn take_words(&mut self, at: usize, disk: entry::Disk, source: Source) {
        self.open = Some(at);
        self.source = true;
        self.parsed.take();
        self.start_draft(source.words);
        self.draft_origin = entry::DraftOrigin::Checked(source.unique_id);
        self.set_disk(disk);
        self.fields.refused.set(source.refused);
    }

    /// The entry of a draft, with the text that the draft started from, and what happened to its
    /// file since then.
    fn over_file(&mut self, source: &mut Source) -> Option<(usize, entry::Disk)> {
        let owner = self.source_owner(source)?;
        // While one draft stays open, the old list can show two successive
        // names of a moved file. Only a current list can establish a copy.
        if let Ok(loaded) = self.current_catalogue(LOADING) {
            source.observe(&mut entry::DraftScan::new(loaded));
        }
        let loaded = self.loaded.as_mut()?;
        let (key, path) = &source.file;
        let at = loaded.file(*key, path);
        let disk = source.compare(&owner, at.map(|at| &loaded.notes[at]));
        self.stale |= matches!(disk, Ok(Some(DiskChange::Looking(_))));
        let at = match at {
            Some(at) if matches!(disk, Ok(None)) => at,
            at => {
                let mut original = Note::read(owner, path, source.baseline.clone());
                if source.manifest_gone {
                    original.manifest_path = ManifestPath::Missing;
                }
                match at {
                    Some(at) => {
                        loaded.set(at, original);
                        at
                    }
                    None => loaded.push(original),
                }
            }
        };
        Some((at, disk))
    }
}
