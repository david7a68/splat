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
    refused: BTreeMap<String, String>,
}

/// A draft over the file that it started from.
#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Source {
    file: FileId,
    unique_id: Option<Uuid>,
    baseline: String,
    manifest_gone: bool,
    pub(super) words: String,
    /// The words of each field of the form that its table cannot hold.
    #[serde(default)]
    refused: BTreeMap<String, String>,
}

impl Source {
    /// All words of the draft, for the DM to read.
    pub fn all_words(&self) -> String {
        let refused = self.refused.iter();
        let refused = refused.map(|(label, words)| format!("\n\n{label}: {words}"));
        self.words.clone() + &refused.collect::<String>()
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
        })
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

        let key = self.load_key.as_ref();
        if self.loaded.is_none() || key.is_some_and(|key| key.0 != campaigns.active_id()) {
            return;
        }
        let sources = drafts.sources();
        let mut claim = sources
            .iter()
            .find_map(|&slot| drafts.open(&self.draft_editor, Kind::source(slot)));
        let ready = self.pending.is_none() && !self.stale && *key.unwrap() == load_key(campaigns);
        if ready && (claim.is_some() || self.dirty()) {
            self.wanted
                .take_if(|wanted| matches!(wanted, Wanted::Draft(_)));
        } else if ready {
            claim = self.take_back(drafts);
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

    /// Open one of the drafts that wait: the one that the DM chose, or the first one that has its
    /// file. A form that the DM opened meanwhile stays over the first one.
    fn take_back(&mut self, drafts: &mut Drafts) -> Option<Claim> {
        let chosen = match self.wanted.take() {
            Some(Wanted::Draft(source)) => source.read(drafts).map(|_| source.slot),
            other => {
                self.wanted = other;
                None
            }
        };
        let mut slots = drafts.sources();
        slots.sort_by_key(|&slot| Some(slot) != chosen);
        let form = self.form;
        slots.into_iter().find_map(|slot| {
            let (claim, saved) = drafts.claim(&self.draft_editor, Kind::source(slot));
            self.restore_source(saved?)?;
            match chosen == Some(slot) {
                true => self.refocus_draft(),
                false => self.form = form,
            }
            Some(claim)
        })
    }

    /// The Library opens this draft as soon as it has read its notes.
    pub fn resume_source(&mut self, source: WaitingSource) {
        self.wanted = Some(Wanted::Draft(source));
    }

    /// Put a draft back over its file as the file is now. A file that changed meanwhile asks the
    /// DM. Nothing when the place of the file is not known.
    pub(super) fn restore_source(&mut self, source: Source) -> Option<()> {
        let loaded = self.loaded.as_mut()?;
        let (key, path) = source.file;
        let at = loaded.file(key, &path);
        let now = at.map(|at| loaded.notes[at].clone());
        let owner = match &now {
            Some(note) => note.owner.clone(),
            None => loaded
                .owners
                .iter()
                .find(|owner| owner.key() == key)?
                .clone(),
        };
        if !owner.editable() {
            return None;
        }
        let disk = match now {
            Some(Note {
                fault: Some(fault), ..
            }) => Some(DiskChange::Unreadable(fault)),
            Some(note)
                if !note.manifest_gone
                    && *note.text == *source.words
                    && source.refused.is_empty() =>
            {
                return Some(());
            }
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
            _ => Some(DiskChange::in_place(&owner, &path)),
        };
        let at = match at {
            Some(at) if disk.is_none() => at,
            at => {
                let mut original = Note::read(owner.clone(), &path, source.baseline);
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
        if let Some(package) = owner.package_id() {
            self.view.scope = Scope::Package(package);
        }
        self.open = None;
        self.open_entry(at);
        self.source = true;
        self.disk = disk;
        self.start_draft(source.words);
        self.fields.refused = source.refused;
        Some(())
    }
}
