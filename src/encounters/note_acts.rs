//! The acts on one note's file, each with its Undo (`Encounters::notes`): Delete, Duplicate,
//! Keep in Ready, and the first Save of a creature made up beside the roster. One act for each
//! note: a new act on the note replaces its last one.
use super::*;
use design::results::undo::{self, Undone};
use design::results::{Cause, FailedAct, Fallback, File, Name, Recovery, Refusal, Rows, Step};
use splat_campaign::file_batch::{Action, FileAct};

/// Whose note act it is: the campaign and the note's id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct OfNote {
    pub(super) root: std::path::PathBuf,
    pub(super) id: Removal,
}

design::results::result_scope!(OfNote, root: std::path::Path);

/// An act on one note's file: what it did, and the note as its line names it.
pub(super) struct NoteAct {
    pub(super) of: OfNote,
    pub(super) name: String,
    /// The note's path in the campaign.
    pub(super) path: String,
    pub(super) did: NoteDid,
}

pub(super) enum NoteDid {
    /// Delete took a group's or an encounter's file away.
    Removed { act: FileAct, group: bool },
    /// Duplicate made a new note from `from`, which kept `groups_left` of its groups.
    Copied {
        made: FileAct<Option<String>, String>,
        group: bool,
        from: String,
        groups_left: usize,
    },
    /// Keep in Ready when played, saved on the encounter.
    Ready(FileAct),
    /// A made-up creature's first Save, with the roster row it added.
    Made {
        made: FileAct<Option<String>, String>,
        row: Option<Box<Slot>>,
    },
}

/// `Nothing was put back.`, for `cause`, with `step` first.
pub(super) fn refused(cause: Cause, step: Step) -> Refusal {
    Refusal::new(FailedAct::NothingPutBack, cause, Recovery::First(step))
}

/// A note's name in an answer: `this fight` when it has none.
pub(super) fn name(words: &str) -> Name {
    Name::new(words).unwrap_or(Name::fallback(Fallback::ThisFight))
}

impl NoteAct {
    /// Its footer line, from its own value.
    pub(super) fn outcome(&self) -> design::outcome::KeptOutcome<FooterPress> {
        use design::outcome::{Said, UndoStep, Verb};
        let name = self.name.as_str();
        let (words, verb, object) = match &self.did {
            // V6: a finished change has the success tone. Its name tells two Undos apart.
            NoteDid::Ready(_) => (
                crate::sentence!("Kept “{}” in Ready.", name),
                Verb::Change,
                format!("Ready status for {name}"),
            ),
            NoteDid::Copied {
                group,
                from,
                groups_left,
                ..
            } => {
                let made = crate::sentence!("Made “{}” from “{}”.", name, from);
                let words = match groups_left {
                    0 => made,
                    1 => made.then(crate::sentence!("One group stayed with the original.")),
                    n => made.then(crate::sentence!("{} groups stayed with the original.", n)),
                };
                let noun = if *group { "group" } else { "encounter" };
                (words, Verb::Copy, format!("{noun} {name}"))
            }
            NoteDid::Made { .. } => (
                crate::sentence!("Made creature “{}”.", name),
                Verb::Make,
                format!("creature {name}"),
            ),
            NoteDid::Removed { group, .. } => {
                let noun = if *group { "group" } else { "encounter" };
                (
                    crate::sentence!("Deleted {} “{}”.", noun, name),
                    Verb::Delete,
                    format!("{noun} {name}"),
                )
            }
        };
        Said::new(words)
            .undo(UndoStep::of(verb, object).pressed_as(FooterPress::UndoRemoval))
            .into()
    }

    /// A later write of Splat's to one of its files: the DM's next act on the note.
    pub(super) fn superseded(&self) -> bool {
        match &self.did {
            NoteDid::Removed { act, .. } | NoteDid::Ready(act) => act.superseded(),
            NoteDid::Copied { made, .. } | NoteDid::Made { made, .. } => made.superseded(),
        }
    }

    /// Whether `view` shows its line: the list shows every act, an editor the copy that it
    /// holds, and the encounter editor also each creature made.
    pub(super) fn shows_in(&self, view: RemovalView) -> bool {
        match view {
            RemovalView::List => true,
            RemovalView::Editor(id) | RemovalView::Group(id) => {
                (id == Some(self.of.id) && matches!(self.did, NoteDid::Copied { .. }))
                    || matches!(
                        (view, &self.did),
                        (RemovalView::Editor(_), NoteDid::Made { .. })
                    )
            }
        }
    }
}

impl undo::Act for NoteAct {
    type Object = OfNote;
    type World = Encounters;
    /// The words of a folder sync that failed after the files went back.
    type Done = Option<String>;
    fn object(&self) -> OfNote {
        self.of.clone()
    }
    /// Its files hold what it wrote, and no other note took its id or its path: its Undo would
    /// put a second note with that id, or old words over newer ones. Another campaign's act
    /// stands: the read of that campaign checks it.
    fn stands(&self, page: &Encounters) -> Result<(), Refusal> {
        match &self.did {
            NoteDid::Removed { act, .. } | NoteDid::Ready(act) => undo::files_hold(act, File::Note),
            NoteDid::Copied { made, .. } | NoteDid::Made { made, .. } => {
                undo::files_hold(made, File::Note)
            }
        }?;
        let here = page.active.as_ref().is_some_and(|a| a.path == self.of.root);
        let Some(snapshot) = page.snapshot.as_ref().filter(|_| here) else {
            return Ok(());
        };
        let id = self.of.id.0;
        // A partial list can omit a note. A second claim on its id is positive evidence, even
        // if the original still has exactly the words the act wrote.
        let catalogue = &snapshot.catalogue;
        let elsewhere = catalogue
            .unreadable
            .get(&id)
            .is_some_and(|note| note.duplicate)
            || (catalogue.entries.get(&id)).is_some_and(|entry| entry.entry.path != self.path);
        let template = snapshot.templates.first_with_id(id);
        let taken = match &self.did {
            NoteDid::Removed { .. } => template.is_some() || snapshot.groups.by_id(id).is_some(),
            NoteDid::Ready(_) => {
                elsewhere || template.is_some_and(|row| row.path != self.path || !row.repeatable)
            }
            NoteDid::Copied { .. } | NoteDid::Made { .. } => elsewhere,
        };
        match taken {
            true => Err(refused(
                Cause::Replaced(File::Note),
                Step::Check(File::Note),
            )),
            false => Ok(()),
        }
    }
    /// The note's file back as it was. A copy waits while its editor has changes, and while a
    /// saved run keeps it; a creature waits while its form has changes, and while an encounter
    /// uses it in a row that its Save did not add.
    fn put_back(&self, page: &mut Encounters) -> Result<Option<String>, Refusal> {
        let failed = |words| undo::refused(Cause::NotChanged(File::Note), File::Note, words);
        let unsaved = || refused(Cause::Unsaved(name(&self.name)), Step::SaveOrDiscard);
        let remove = |made: &FileAct<Option<String>, String>| {
            made.undo_with(|_, _| Action::RemoveEncounter(&self.name))
                .map_err(failed)
        };
        match &self.did {
            NoteDid::Removed { act, .. } => act.undo().map_err(failed),
            NoteDid::Ready(act) => {
                use splat_content_ui::file_act::Restore;
                Restore::Ready(act, &self.of.root, &self.path)
                    .put_back(|error| error.note_words(&self.path))
                    .map_err(failed)
            }
            NoteDid::Copied { made, group, .. } => {
                let open = page.draft.as_ref().is_some_and(|d| d.path == self.path)
                    || (page.group_draft.as_ref()).is_some_and(|d| d.path() == self.path);
                if open && page.draft_dirty() {
                    return Err(unsaved());
                }
                // The one test of whether an encounter's file may go (`list::removal_blocked`),
                // as Remove asks it: a saved run of the copy keeps it, or History loses it.
                if !group {
                    let snapshot = page.snapshot.as_ref();
                    let template = snapshot
                        .and_then(|s| s.templates.first_with_id(self.of.id.0))
                        .filter(|template| template.path == self.path);
                    let (Some(snapshot), Some(template)) = (snapshot, template) else {
                        return Err(refused(
                            Cause::Unreadable(File::Note),
                            Step::Check(File::Note),
                        ));
                    };
                    if list::removal_blocked(&snapshot.templates, &page.runs_now(), template)
                        .is_some()
                    {
                        return Err(refused(Cause::KeptByRuns, Step::DeleteRuns));
                    }
                }
                let warning = remove(made)?;
                if open {
                    page.draft = None;
                    page.group_draft = None;
                }
                Ok(warning)
            }
            NoteDid::Made { made, row } => {
                let open = (page.creature.as_ref()).is_some_and(|editor| editor.path == self.path);
                if open && page.creature_dirty() {
                    return Err(unsaved());
                }
                let id = self.of.id.0;
                let names = |slot: &&Slot| slot.creature.as_ref().is_some_and(|c| c.id == Some(id));
                // The rows the DM chose stay: those of the saved roster, and every row but the
                // one the Save added, as it added it.
                if let Some(draft) = &page.draft {
                    let saved = draft.saved_setup.roster.iter().filter(names).count();
                    let rows = draft.setup.roster.iter().filter(names);
                    let chosen = rows.filter(|slot| Some(*slot) != row.as_deref()).count();
                    if let Some(rows) = Rows::new(vec![name(&self.name); saved.max(chosen)]) {
                        let cause = Cause::DependsOn(name(&draft.name));
                        return Err(refused(cause, Step::RemoveRows(rows)));
                    }
                }
                let warning = remove(made)?;
                if open {
                    page.creature = None;
                }
                if let Some(draft) = page.draft.as_mut() {
                    draft.setup.roster.retain(|slot| !names(&slot));
                }
                Ok(warning)
            }
        }
    }
}

impl Encounters {
    pub(super) fn notes(&mut self) -> &mut undo::Undos<NoteAct> {
        &mut self.notes
    }

    /// Keep the act just done on a note, in place of its last one. The DM acted again in the
    /// campaign: a refused Undo's answer there ends.
    pub(super) fn record_note(&mut self, id: Uuid, name: String, path: String, did: NoteDid) {
        if let Some(root) = self.active.as_ref().map(|active| active.path.clone()) {
            undo::answered(self, Self::notes, |act| act.of.root == root);
            let of = OfNote {
                root,
                id: Removal(id),
            };
            self.notes.record(NoteAct {
                of,
                name,
                path,
                did,
            });
        }
    }

    /// The Undo of the note act its line names by its ticket. A removed note's Undo reads the
    /// campaign first: a note with its id, or a file at its path, refuses it.
    pub(super) fn undo_note(
        &mut self,
        ticket: design::results::Ticket,
        active: &Campaign,
        modules: &[Module],
    ) {
        let read = |page: &mut Self, act: &NoteAct| {
            if matches!(act.did, NoteDid::Removed { .. }) {
                page.reload_snapshot(active, modules);
            }
            Ok(())
        };
        if let Undone::Done(_, warning) =
            undo::press(self, Self::notes, &ticket, &active.path, read)
        {
            self.refresh_after_write(active, modules, warning);
        }
    }
}
