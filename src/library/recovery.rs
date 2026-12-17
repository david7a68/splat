//! Local edits retain the file they started from. Loading the Library can take
//! several frames. Until it completes, the on-disk draft is the only copy.
use super::*;
use serde::{Deserialize, Serialize};
use splat_content::recovery::{Drafts, Kind};

#[derive(PartialEq)]
pub(super) struct SourceStamp {
    file: FileId,
    unique_id: Option<Uuid>,
    baseline: design::memo::Revision,
    draft: design::text_draft::DraftKey,
}

#[derive(Serialize, Deserialize)]
struct Source {
    file: FileId,
    unique_id: Option<Uuid>,
    baseline: String,
    manifest_gone: bool,
    words: String,
}

impl Library {
    /// The incoming campaign must start with its own forms, even when it has
    /// never had a draft. The outgoing one was checkpointed before switching.
    pub fn release_forms(&mut self) {
        self.form = Form::Closed;
        self.package = Packages::default();
        self.new_entry = NewEntry::default();
    }

    pub fn recover(&mut self, drafts: &mut Drafts, campaigns: &Campaigns) {
        let (forms, forms_work) = drafts.claim(&self.draft_editor, Kind::LIBRARY_FORMS);
        if let Some((form, entry, package)) = forms_work {
            self.form = form;
            self.new_entry = entry;
            self.package = package;
        }
        if self.new_entry.changed() && self.new_entry.destination.is_none() {
            self.new_entry.destination = self.new_place_now(campaigns).map(|owner| owner.key());
        }
        forms.changes(drafts, self.form_dirty(), || {
            (self.form, &self.new_entry, &self.package)
        });

        // The active campaign can change before the next Library frame loads
        // its catalogue. Never attach a recovered note to the previous one.
        if self.loaded.is_none()
            || self.pending.is_some()
            || self
                .load_key
                .as_ref()
                .is_some_and(|key| key.0 != campaigns.active_id())
        {
            return;
        }
        // One source editor, but more than one draft can be waiting. A package
        // that is no longer registered must not prevent recovery in the others.
        let sources = drafts.sources();
        let claim = sources
            .iter()
            .find_map(|&slot| drafts.open(&self.draft_editor, Kind::source(slot)))
            .or_else(|| {
                if self.dirty()
                    || self
                        .load_key
                        .as_ref()
                        .is_some_and(|key| *key != load_key(campaigns))
                {
                    return None;
                }
                sources.iter().find_map(|&slot| {
                    let (claim, saved) =
                        drafts.claim::<Source>(&self.draft_editor, Kind::source(slot));
                    self.restore_source(saved?)?;
                    Some(claim)
                })
            });
        let Some(at) = self.unsaved_entry() else {
            if let Some(claim) = claim {
                claim.resolved(drafts);
            }
            self.checkpoint = None;
            return;
        };
        let loaded = self.loaded.as_ref().unwrap();
        let note = &loaded.notes[at];
        let stamp = SourceStamp {
            file: Loaded::file_key(note),
            unique_id: note
                .entry
                .as_ref()
                .map(|e| e.id)
                .filter(|&id| loaded.only_entry(id) == Some(at)),
            baseline: note.text.revision(),
            draft: self.draft.key(),
        };
        if self.checkpoint.as_ref() == Some(&stamp)
            && let Some(claim) = claim
        {
            claim.unchanged(drafts);
            return;
        }
        let claim = claim.unwrap_or_else(|| {
            let slot = drafts.free_source();
            drafts
                .claim::<Source>(&self.draft_editor, Kind::source(slot))
                .0
        });
        claim.update(
            drafts,
            Source {
                file: stamp.file.clone(),
                unique_id: stamp.unique_id,
                baseline: note.text.to_string(),
                manifest_gone: note.manifest_gone,
                words: self.draft.as_str().to_owned(),
            },
        );
        self.checkpoint = Some(stamp);
    }

    fn restore_source(&mut self, source: Source) -> Option<()> {
        let loaded = self.loaded.as_mut()?;
        let (key, mut path) = source.file;
        let at = loaded.file(key, &path).or_else(|| {
            let moved = loaded.only_entry(source.unique_id?)?;
            if loaded.notes[moved].owner.key() != key
                && !loaded.owners.iter().any(|owner| owner.key() == key)
            {
                return None;
            }
            path.clone_from(&loaded.notes[moved].path);
            Some(moved)
        });
        let current = at.map(|i| &loaded.notes[i]);
        let owner = current
            .map(|note| &note.owner)
            .or_else(|| loaded.owners.iter().find(|owner| owner.key() == key))?;
        if !owner.editable() {
            return None;
        }
        // A crash between Save and clearing the local file needs no recovery.
        if current.is_some_and(|note| {
            note.fault.is_none() && !note.manifest_gone && note.text.as_str() == source.words
        }) {
            return Some(());
        }
        // Reuse the editor's normal outside-change decision, including for
        // unreadable or missing files. A second restart sees the same baseline.
        let change = match current {
            Some(Note {
                fault: Some(fault), ..
            }) => Some(DiskChange::Unreadable(fault.clone())),
            Some(note)
                if note.manifest_gone == source.manifest_gone
                    && note.text.as_str() == source.baseline =>
            {
                None
            }
            Some(note) if !note.manifest_gone => {
                Some(DiskChange::Changed(note.text.as_str().into()))
            }
            _ => Some(DiskChange::Missing),
        };
        let at = if change.is_some() {
            let parsed = Entry::parse(&path, &source.baseline);
            let original = Note {
                entry: parsed.as_ref().ok().cloned(),
                error: parsed.err(),
                owner: owner.clone(),
                path,
                text: design::memo::Revised::new(source.baseline.into()),
                fault: None,
                manifest_gone: source.manifest_gone,
            };
            loaded
                .apply(match at {
                    Some(at) => NoteChange::Edit(at, original),
                    None => NoteChange::Add(original),
                })
                .note()?
        } else {
            at?
        };
        if let OwnerKey::Package(id) = loaded.notes[at].owner.key() {
            self.scope = Scope::Package(id);
        }
        self.open_entry(at);
        self.source = true;
        self.disk_change = change;
        self.edit_draft(&source.words);
        Some(())
    }
}
