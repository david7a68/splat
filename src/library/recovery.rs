//! The unsaved words that stay through a close or a crash.
use super::*;
use serde::{Deserialize, Serialize};
use splat_content::recovery::{Drafts, Kind};
use std::collections::BTreeMap;

/// The state that the last checkpoint wrote.
#[derive(PartialEq)]
pub(super) struct Stamp {
    file: FileId,
    baseline: SharedText,
    draft: Revision,
    refused: BTreeMap<String, String>,
}

/// A draft over the file that it started from.
#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Source {
    pub(super) file: FileId,
    unique_id: Option<Uuid>,
    baseline: String,
    manifest_gone: bool,
    pub(super) words: String,
    /// The words of each field of the form that its table cannot hold.
    #[serde(default)]
    refused: BTreeMap<String, String>,
    /// The DM was in it at the end. The next start opens it again.
    #[serde(default = "yes")]
    open: bool,
}

impl Source {
    /// All words of the draft, for the DM to read.
    pub fn all_words(&self) -> String {
        let refused = self.refused.iter();
        let refused = refused.map(|(label, words)| format!("\n\n{label}: {words}"));
        self.words.clone() + &refused.collect::<String>()
    }

    /// The file says all that the draft says.
    fn is_saved(&self, note: &Note) -> bool {
        self.refused.is_empty() && !note.manifest_gone && *note.text == *self.words
    }
}

fn yes() -> bool {
    true
}

/// A draft that the DM left for another entry. It waits here until the DM opens its entry again.
pub(super) struct Left {
    source: Source,
    name: String,
    place: String,
    /// Keeps the draft’s place in the file of drafts.
    editor: Editor,
    written: bool,
}

impl Left {
    fn is_for(&self, note: &Note) -> bool {
        let (owner, path) = &self.source.file;
        *owner == note.owner.key() && *path == note.path
    }

    pub fn stays(&self, mut owners: impl Iterator<Item = OwnerKey>) -> bool {
        !self.written || owners.any(|owner| owner == self.source.file.0)
    }

    /// The draft in the file, also after its editor lost it.
    fn claim(&self, drafts: &mut Drafts) -> (splat_content::recovery::Claim, bool) {
        let slots = drafts.sources();
        let mut open = slots.iter().map(|&slot| Kind::source(slot));
        if let Some(claim) = open.find_map(|slot| drafts.open(&self.editor, slot)) {
            return (claim, true);
        }
        let same = |slot: &usize| {
            let source: Option<Source> = drafts.pending_source(*slot);
            source.is_some_and(|source| source.file == self.source.file)
        };
        let slot = slots.into_iter().find(same);
        let slot = slot.unwrap_or_else(|| drafts.free_source());
        let (claim, _) = drafts.claim::<Source>(&self.editor, Kind::source(slot));
        (claim, false)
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

impl WaitingSource {
    pub fn key(&self) -> String {
        format!("{:?}:{:?}:{:?}", self.campaign, self.file, self.id)
    }

    pub fn registered(&self, campaigns: &Campaigns) -> bool {
        match self.file.0 {
            OwnerKey::Package(id) => campaigns.registered_module(id).is_some(),
            OwnerKey::Campaign(id) => campaigns.active_id() == Some(id),
            OwnerKey::Builtin => false,
        }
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
            && source.unique_id == self.id;
        same.then_some(source)
    }

    /// Drop the draft, if it still is the one that the DM saw.
    pub fn discard(&self, drafts: &mut Drafts, seen: &Source) -> bool {
        if self.read(drafts).as_ref() != Some(seen) {
            return false;
        }
        let editor = Editor::default();
        let (claim, _) = drafts.claim::<Source>(&editor, Kind::source(self.slot));
        let ours = claim.can_write(drafts);
        if ours {
            claim.resolved(drafts);
        }
        ours
    }

    /// No other draft is for this entry.
    pub fn vacant(&self, drafts: &Drafts, library: &Library) -> bool {
        let open = library.open_note().filter(|_| library.dirty());
        let same_id = |id: Option<Uuid>| self.id.is_some() && self.id == id;
        drafts.campaign() == self.campaign
            && !library
                .left_drafts
                .iter()
                .any(|left| left.source.file == self.file)
            && !open.is_some_and(|note| {
                note.file() == self.file || same_id(note.entry.as_ref().map(|entry| entry.id))
            })
            && !Library::waiting_sources(drafts)
                .any(|other| other.file == self.file || same_id(other.id))
    }
}

impl Library {
    pub fn waiting_sources(drafts: &Drafts) -> impl Iterator<Item = WaitingSource> + '_ {
        drafts.sources().into_iter().filter_map(|slot| {
            let saved: Source = drafts.pending_source(slot)?;
            Some(WaitingSource {
                slot,
                campaign: drafts.campaign(),
                file: saved.file,
                id: saved.unique_id,
            })
        })
    }

    pub fn release_forms(&mut self) {
        self.form = Form::Closed;
        self.package = Packages::default();
        self.new_entry = NewEntry::default();
    }

    /// The open draft, with the file that it started from.
    pub(super) fn unsaved_source(&self) -> Option<Source> {
        let (at, note) = (self.open?, self.open_note().filter(|_| self.dirty())?);
        let loaded = self.loaded.as_ref()?;
        let id = note.entry.as_ref().map(|entry| entry.id);
        // A file that moved is listed beside the place that the draft knows.
        let one = matches!(
            self.disk,
            Some(DiskChange::Moved { .. } | DiskChange::Looking(_))
        );
        Some(Source {
            file: note.file(),
            unique_id: id.filter(|&id| one || loaded.only_entry(id) == Some(at)),
            baseline: note.text.to_string(),
            manifest_gone: note.manifest_gone,
            words: self.draft.as_str().to_owned(),
            refused: self.fields.refused.clone(),
            open: true,
        })
    }

    /// The open draft waits for its entry, so that another entry can open. False when the DM must
    /// first choose what to do with its changed file.
    pub fn leave_draft(&mut self) -> bool {
        if !self.dirty() {
            return true;
        }
        let source = self.unsaved_source().filter(|_| self.disk.is_none());
        let (Some(source), Some((name, place))) = (source, self.draft_place()) else {
            return false;
        };
        self.left_drafts.push(Left {
            source: Source {
                open: false,
                ..source
            },
            name,
            place,
            editor: std::mem::take(&mut self.draft_editor),
            written: false,
        });
        self.checkpoint = None;
        self.focus = None;
        self.close_entry();
        true
    }

    /// Go on with the draft that the DM left in the entry that opens now.
    pub(super) fn resume_draft(&mut self, at: usize) {
        let place = self
            .note(at)
            .and_then(|note| self.left_drafts.iter().position(|left| left.is_for(note)));
        let Some(place) = place else { return };
        let left = self.left_drafts.remove(place);
        let Some((at, disk)) = self.over_file(&left.source) else {
            return self.left_drafts.insert(place, left);
        };
        self.draft_editor = left.editor;
        self.checkpoint = None;
        self.take_words(at, disk, left.source);
    }

    /// Open the entry of a draft that the DM left, also when its file is gone.
    pub fn open_left(&mut self, file: &FileId) {
        let place = |left: &Left| left.source.file == *file;
        let Some(place) = self.left_drafts.iter().position(place) else {
            return;
        };
        if !self.leave_draft() {
            return;
        }
        let left = self.left_drafts.remove(place);
        self.draft_editor = left.editor;
        self.checkpoint = None;
        if self.restore_source(left.source.clone()).is_none() {
            let editor = std::mem::take(&mut self.draft_editor);
            self.left_drafts.push(Left { editor, ..left });
        }
    }

    /// The drafts that wait: the file, the name and the place of each entry.
    pub fn left_drafts(&self) -> impl Iterator<Item = (&FileId, &str, &str)> {
        let rows = self.left_drafts.iter();
        rows.map(|left| (&left.source.file, &*left.name, &*left.place))
    }

    pub(super) fn left_in(&self, note: &Note) -> bool {
        self.left_drafts.iter().any(|left| left.is_for(note))
    }

    pub fn has_draft_at(&self, path: &str) -> bool {
        let open = self.open_note().filter(|_| self.dirty());
        let mut left = self.left_drafts.iter();
        open.is_some_and(|note| note.path == path) || left.any(|left| left.source.file.1 == path)
    }

    pub(super) fn has_draft(&self, file: &FileId) -> bool {
        let open = self.open_note().filter(|_| self.dirty());
        let left = |left: &Left| left.source.file == *file;
        open.is_some_and(|note| note.file() == *file) || self.left_drafts.iter().any(left)
    }

    /// The file and the words of each unsaved draft.
    pub fn draft_words(&self) -> impl Iterator<Item = (PathBuf, &str)> {
        let open = self.open_file().filter(|_| self.dirty());
        let open = open.map(|file| (file, self.draft.as_str()));
        let left = self.left_drafts.iter().filter_map(|left| {
            let (owner, path) = &left.source.file;
            let owners = &self.loaded.as_ref()?.owners;
            let owner = owners.iter().find(|known| known.key() == *owner)?;
            Some((owner.root()?.join(path), &*left.source.words))
        });
        open.into_iter().chain(left)
    }

    /// Take back the unsaved words after a start, and write down those of now.
    pub fn recover(&mut self, drafts: &mut Drafts, campaigns: &Campaigns) {
        let (forms, saved) = drafts.claim(&self.draft_editor, Kind::LIBRARY_FORMS);
        if let Some((form, entry, package)) = saved {
            (self.form, self.new_entry, self.package) = (form, entry, package);
        }
        if self.new_entry.changed() && self.new_entry.destination.is_none() {
            self.new_entry.destination = self.new_owner(campaigns).map(|owner| owner.key());
        }
        let dirty = self.entry_draft() || self.package_draft();
        forms.changes(drafts, dirty, || {
            (self.form, &self.new_entry, &self.package)
        });

        for left in &mut self.left_drafts {
            let (claim, ours) = left.claim(drafts);
            match ours && left.written {
                true => claim.unchanged(drafts),
                false => claim.update(drafts, &left.source),
            }
            left.written = true;
        }

        let key = self.load_key.as_ref();
        if self.loaded.is_none() || key.is_some_and(|key| key.0 != campaigns.active_id()) {
            return;
        }
        let sources = drafts.sources();
        let mut claim = sources
            .iter()
            .find_map(|&slot| drafts.open(&self.draft_editor, Kind::source(slot)));
        let ready = self.pending.is_none() && !self.stale && *key.unwrap() == load_key(campaigns);
        for &slot in sources.iter().filter(|_| ready) {
            let (waiting, saved) = drafts.claim::<Source>(&self.draft_editor, Kind::source(slot));
            // One entry has one draft here. Another one stays in the menu of the drafts.
            let saved = saved.filter(|saved| !self.has_draft(&saved.file));
            let Some((saved, owner)) = saved.and_then(|saved| {
                let owner = self.source_owner(&saved)?;
                Some((saved, owner))
            }) else {
                continue;
            };
            if saved.open && claim.is_none() && !self.dirty() {
                claim = self.restore_source(saved).map(|()| waiting);
                continue;
            }
            let note = self.file_at(saved.file.0, &saved.file.1);
            let note = note.and_then(|at| self.note(at));
            if note.is_some_and(|note| saved.is_saved(note)) {
                waiting.resolved(drafts);
                continue;
            }
            let name = note.map_or_else(|| saved.file.1.clone(), |note| note.name().to_owned());
            let editor = Editor::default();
            let (waiting, _) = drafts.claim::<Source>(&editor, Kind::source(slot));
            waiting.unchanged(drafts);
            self.left_drafts.push(Left {
                name,
                place: owner_words(&owner),
                source: Source {
                    open: false,
                    ..saved
                },
                editor,
                written: true,
            });
        }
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
            refused: self.fields.refused.clone(),
        };
        if self.checkpoint.as_ref() == Some(&stamp)
            && let Some(claim) = claim
        {
            return claim.unchanged(drafts);
        }
        let claim = claim.unwrap_or_else(|| {
            let slot = drafts.free_source();
            drafts
                .claim::<Source>(&self.draft_editor, Kind::source(slot))
                .0
        });
        if let Some(source) = self.unsaved_source() {
            claim.update(drafts, source);
        }
        self.checkpoint = Some(stamp);
    }

    /// Who has the file of a draft, if the DM can write there.
    fn source_owner(&self, source: &Source) -> Option<Owner> {
        let mut owners = self.loaded.as_ref()?.owners.iter();
        let owner = owners.find(|owner| owner.key() == source.file.0)?;
        owner.editable().then(|| owner.clone())
    }

    /// Put a draft back over its file as the file is now. A file that changed meanwhile asks the
    /// DM. Nothing when the place of the file is not known.
    pub(super) fn restore_source(&mut self, source: Source) -> Option<()> {
        if self.has_draft(&source.file) || !self.leave_draft() {
            return None;
        }
        let owner = self.source_owner(&source)?;
        let (at, disk) = self.over_file(&source)?;
        if disk.is_none() && self.note(at).is_some_and(|note| source.is_saved(note)) {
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
    fn take_words(&mut self, at: usize, disk: Option<DiskChange>, source: Source) {
        self.open = Some(at);
        self.source = true;
        self.disk = disk;
        self.parsed.take();
        self.start_draft(source.words);
        self.fields.refused = source.refused;
    }

    /// The entry of a draft, with the text that the draft started from, and what happened to its
    /// file since then.
    fn over_file(&mut self, source: &Source) -> Option<(usize, Option<DiskChange>)> {
        let owner = self.source_owner(source)?;
        let loaded = self.loaded.as_mut()?;
        let (key, path) = &source.file;
        let at = loaded.file(*key, path);
        let disk = match at.map(|at| loaded.notes[at].clone()) {
            Some(Note {
                fault: Some(fault), ..
            }) => Some(DiskChange::Unreadable(fault)),
            Some(note) if !note.manifest_gone && *note.text == *source.words => None,
            Some(note)
                if note.manifest_gone == source.manifest_gone && *note.text == *source.baseline =>
            {
                None
            }
            Some(note) if !note.manifest_gone => Some(DiskChange::Changed((&*note.text).into())),
            None if source.unique_id.is_some() => {
                self.stale = true;
                Some(DiskChange::Looking(entry::Then::Ask))
            }
            _ => Some(DiskChange::in_place(&owner, path)),
        };
        let at = match at {
            Some(at) if disk.is_none() => at,
            at => {
                let mut original = Note::read(owner, path, source.baseline.clone());
                original.manifest_gone = source.manifest_gone;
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
