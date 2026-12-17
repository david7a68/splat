//! The two World row commands that change a note's file. The row supplies the
//! campaign, id, path and exact revision. A check on a worker supplies a plan,
//! never permission to write. The window checks the drafts again on its return.
use super::{
    FileRename, FooterAct, NoteOwner, Reader, ReaderFault, ReaderResult, RenamePlan, Slot, batch,
    creation::{Checked, Refusal, Target},
    edit, note_id, note_path, renamed_path,
};
use crate::{
    design::{
        Results,
        outcome::{
            Choice, Done, FaultMessage, MessageChoice, Messages, Notice, PaneFrame, Said, UndoStep,
            Verb,
        },
        results::{self, Position, Ticket},
    },
    lookup::{ContentIndex, Item},
    persistence::Campaign,
    state_context::StateContext,
};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, mpsc},
};
use uuid::Uuid;

#[derive(Clone)]
pub struct Note {
    campaign: Uuid,
    root: PathBuf,
    pub id: Uuid,
    pub name: String,
    pub path: String,
    seen: u64,
}

impl Note {
    /// Made when the menu opens, never by resolving its row number at the press.
    pub fn of(index: &ContentIndex, id: Uuid) -> Option<Self> {
        let campaign = index.campaign.as_ref()?;
        let item = &index.items[index.position(id)?];
        if !edit::editable_text(item, index) || !item.is_campaign_file() {
            return None;
        }
        Some(Self {
            campaign: campaign.id,
            root: campaign.path.clone(),
            id,
            name: item.entry.name.clone(),
            path: item.entry.path.clone(),
            seen: item.source_text()?,
        })
    }

    fn current<'a>(&self, index: &'a ContentIndex) -> Result<&'a Item, String> {
        let at = index.at_file(self.id, &self.path);
        at.map(|at| index.items[at].as_ref())
            .filter(|item| {
                index
                    .campaign
                    .as_ref()
                    .is_some_and(|campaign| self.belongs(campaign))
                    && edit::editable_text(item, index)
                    && item.entry.name == self.name
                    && item.source_text() == Some(self.seen)
            })
            .ok_or_else(|| self.changed())
    }

    fn belongs(&self, campaign: &Campaign) -> bool {
        self.campaign == campaign.id && self.root == campaign.path
    }

    fn changed(&self) -> String {
        format!(
            "{} changed or moved. Check the note and try again.",
            self.path
        )
    }

    fn writable(&self) -> Result<PathBuf, String> {
        writable(&self.root, &self.path)
    }

    fn owner(&self) -> Owner {
        Owner {
            campaign: self.campaign,
            note: self.id,
        }
    }
}

pub(super) fn writable(root: &std::path::Path, relative: &str) -> Result<PathBuf, String> {
    let path = note_path(root, relative)?;
    if crate::library::ReadOnly::of(root, &path).is_some()
        || path.parent().is_some_and(|folder| {
            std::fs::metadata(folder).is_ok_and(|m| m.permissions().readonly())
        })
    {
        return Err(format!(
            "{relative} or its folder is read only. Make it writable and try again."
        ));
    }
    Ok(path)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Owner {
    campaign: Uuid,
    note: Uuid,
}

results::result_scope!(Owner, campaign: Uuid);

struct Deleted {
    note: Note,
    act: batch::FileAct,
    target: Target,
}

impl results::Kept for Deleted {
    type Owner = Owner;
    const ENDS: results::Ends = results::Ends::UNDO_WHILE_FILES_MATCH;
    fn owner(&self) -> Owner {
        self.note.owner()
    }
}

/// Only one result is drawn, even after deleting a large group of notes.
#[derive(Default)]
struct History {
    deleted: Results<Owner, Deleted>,
    positions: Vec<Position>,
    at: usize,
    generation: Option<u64>,
}

impl History {
    fn changed(&mut self, campaign: Uuid) {
        self.positions = self
            .deleted
            .positions(&campaign)
            .map(|(at, _)| at)
            .collect();
        self.at = self.at.min(self.positions.len().saturating_sub(1));
    }

    fn refresh(&mut self, index: &ContentIndex, campaign: &Campaign) {
        if self.generation.replace(index.generation()) == Some(index.generation()) {
            return;
        }
        self.deleted.disk_changed(|deleted| {
            let note = &deleted.note;
            !note.belongs(campaign)
                || (index.position(note.id).is_none()
                    && index.campaign_file(note.campaign, &note.path).is_none())
        });
        self.changed(campaign.id);
    }
}

#[derive(Clone)]
pub struct Rename {
    pub note: Note,
    pub words: String,
}

struct DiscardedName(Rename);

impl results::Kept for DiscardedName {
    type Owner = Owner;
    const ENDS: results::Ends = results::Ends::UNDO_WHILE_FILES_MATCH;
    fn owner(&self) -> Owner {
        self.0.note.owner()
    }
}

impl Rename {
    pub fn changed(&self) -> bool {
        self.words != self.note.name
    }

    pub fn path(&self, index: &ContentIndex) -> Result<String, String> {
        let item = self.note.current(index)?;
        if super::renamed_file(item, index).is_some() {
            return Err("Match the file name and the note name in the reader first.".into());
        }
        let name = self.words.trim();
        if name.is_empty() || name == self.note.name {
            return Err("Type a new name.".into());
        }
        let to = renamed_path(&self.note.path, name)
            .filter(|_| !name.chars().any(char::is_control))
            .ok_or_else(|| "Choose a name that can be a new file name.".to_owned())?;
        if let Some(reason) = super::entry_path_problem(index, &to) {
            return Err(reason);
        }
        Ok(to)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OldName {
    Drop,
    KeepAlias,
}

enum Action {
    Rename(Rename, OldName),
    Delete(Note),
    Restore(Note, Ticket, Target),
}

impl Action {
    fn note(&self) -> &Note {
        match self {
            Self::Rename(form, _) => &form.note,
            Self::Delete(note) | Self::Restore(note, ..) => note,
        }
    }
}

enum Plan {
    Rename(RenamePlan, Target),
    Delete(String, Checked),
    Restore(Checked),
}

impl Plan {
    fn check(action: &Action, index: Arc<ContentIndex>) -> Result<Self, Refusal> {
        let note = action.note();
        let campaign = index
            .campaign
            .as_ref()
            .filter(|campaign| note.belongs(campaign))
            .ok_or_else(|| note.changed())?;
        note.writable()?;
        if let Action::Restore(_, _, target) = action {
            return Ok(Self::Restore(target.clone().check_restore(campaign)?));
        }
        let fresh = index.checked()?;
        let item = note.current(&fresh)?;
        let target = Target::of(&item.entry, &fresh);
        let plan = match action {
            Action::Rename(form, old_name) => {
                let to = form.path(&fresh)?;
                let folder = fresh
                    .timeline_folder
                    .clone()
                    .unwrap_or_else(|| campaign.path.join(crate::session_notes::DEFAULT_FOLDER));
                target.check_place(&folder, Some(&note.name))?;
                let plan = FileRename::plan_name(campaign, item, &to, &fresh, *old_name)?;
                if crate::lookup::text_hash(plan.seen()) != note.seen {
                    return Err(note.changed().into());
                }
                Self::Rename(plan, target)
            }
            Action::Delete(_) => {
                let text = fresh
                    .read_as_seen(&note.path)?
                    .filter(|text| crate::lookup::text_hash(text) == note.seen)
                    .ok_or_else(|| note.changed())?;
                Self::Delete(
                    text,
                    Checked::removing(target, campaign, Some(&fresh), None, None)?,
                )
            }
            Action::Restore(..) => unreachable!(),
        };
        if matches!(plan, Self::Rename(..)) && fresh.notes_moved() {
            return Err(note.changed().into());
        }
        Ok(plan)
    }
}

#[derive(Default)]
enum State {
    #[default]
    Idle,
    Editing(Rename, super::texts::Texts),
    Checking {
        note: Uuid,
        rename: Option<Rename>,
        answer: mpsc::Receiver<(Action, Result<Plan, Refusal>)>,
    },
}

#[derive(Default)]
pub struct Files {
    state: State,
    history: HashMap<Uuid, History>,
    error: Option<(Uuid, Refusal)>,
    discarded: Results<Owner, DiscardedName>,
}

pub enum Change {
    Deleted(Uuid),
    Renamed { from: Uuid, to: Uuid },
    Restored(Uuid, String),
}

impl Files {
    pub fn end_superseded(&mut self) {
        for (&campaign, history) in &mut self.history {
            let revision = history.deleted.revision();
            history
                .deleted
                .disk_changed(|deleted| !deleted.act.superseded());
            if history.deleted.revision() != revision {
                history.changed(campaign);
            }
        }
    }

    pub fn switch(&mut self) {
        self.state = State::Idle;
        self.error = None;
    }

    pub fn checking(&self) -> bool {
        matches!(&self.state, State::Checking { .. })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn wait(&mut self) {
        if let State::Checking { answer, .. } = &mut self.state {
            crate::state_context::wait_for_answer(answer);
        }
    }

    pub fn rename(&mut self, note: Note, texts: &super::texts::Texts) {
        if !matches!(self.state, State::Idle) {
            return;
        }
        self.error = None;
        let words = texts
            .rename_draft(note.campaign, note.id)
            .unwrap_or_else(|| note.name.clone());
        self.state = State::Editing(Rename { note, words }, texts.clone());
    }

    pub fn form(&self) -> Option<&Rename> {
        match &self.state {
            State::Editing(form, _) => Some(form),
            State::Checking { rename, .. } => rename.as_ref(),
            _ => None,
        }
    }

    pub fn type_name(&mut self, words: &str) {
        let State::Editing(form, texts) = &mut self.state else {
            return;
        };
        self.discarded.owner_changed(&form.note.owner());
        words.clone_into(&mut form.words);
        texts.set_rename(
            form.note.campaign,
            form.note.id,
            form.changed().then(|| form.words.clone()),
        );
        self.error = None;
    }

    pub fn close(&mut self, discard: bool) {
        if let State::Editing(form, texts) = &self.state {
            if discard && form.changed() {
                self.discarded.record(DiscardedName(form.clone()));
                texts.set_rename(form.note.campaign, form.note.id, None);
            }
            self.error = None;
            self.state = State::Idle;
        }
    }

    pub fn submit(&mut self, index: Arc<ContentIndex>, ctx: &StateContext) {
        self.submit_rename(index, ctx, OldName::Drop);
    }

    pub fn submit_rename(
        &mut self,
        index: Arc<ContentIndex>,
        ctx: &StateContext,
        old_name: OldName,
    ) {
        if self.checking() || self.form().is_none_or(|form| form.path(&index).is_err()) {
            return;
        }
        if let State::Editing(form, _) = std::mem::take(&mut self.state) {
            self.start(Action::Rename(form, old_name), index, ctx);
        }
    }

    pub fn delete(&mut self, note: Note, index: Arc<ContentIndex>, ctx: &StateContext) {
        self.start(Action::Delete(note), index, ctx);
    }

    fn start(&mut self, action: Action, index: Arc<ContentIndex>, ctx: &StateContext) {
        if !matches!(self.state, State::Idle) {
            return;
        }
        let note = action.note().id;
        self.error = None;
        self.state = State::Checking {
            note,
            rename: match &action {
                Action::Rename(form, _) => Some(form.clone()),
                _ => None,
            },
            answer: ctx.background(move || {
                let plan = Plan::check(&action, index);
                (action, plan)
            }),
        };
    }

    pub fn show_links(&mut self, campaign: Uuid, offset: usize) {
        if let Some((id, fault)) = &mut self.error
            && *id == campaign
            && let Some(links) = &fault.links
            && links
                .get(..offset)
                .is_some_and(|prefix| prefix.is_empty() || prefix.ends_with('\n'))
        {
            fault.offset = offset;
        }
    }

    pub fn error(&self, campaign: Uuid) -> Option<&str> {
        self.error
            .as_ref()
            .filter(|(id, _)| *id == campaign)
            .map(|(_, fault)| fault.reason.as_str())
    }

    pub fn undo_name(
        &mut self,
        ticket: Ticket,
        index: &ContentIndex,
        texts: &super::texts::Texts,
    ) -> Option<Uuid> {
        if !matches!(self.state, State::Idle) {
            return None;
        }
        let (DiscardedName(form), ()) = self
            .discarded
            .undo_by(ticket, |DiscardedName(form)| {
                form.note.current(index)?;
                texts.guard_rename(form.note.campaign, form.note.id)
            })
            .ok()?;
        let id = form.note.id;
        texts.set_rename(form.note.campaign, id, Some(form.words.clone()));
        self.error = None;
        self.state = State::Editing(form, texts.clone());
        Some(id)
    }

    pub fn has_result(&self, campaign: Uuid) -> bool {
        self.history
            .get(&campaign)
            .is_some_and(|history| !history.positions.is_empty())
            || self.error(campaign).is_some()
            || !matches!(self.state, State::Idle)
    }

    pub fn press(
        &mut self,
        act: FooterAct,
        ticket: Ticket,
        index: Arc<ContentIndex>,
        ctx: &StateContext,
    ) {
        let Some(campaign) = index.campaign.as_ref() else {
            return;
        };
        let Some(history) = self.history.get_mut(&campaign.id) else {
            return;
        };
        let Some(entry) = history.deleted.get_by(&ticket) else {
            return;
        };
        match act {
            FooterAct::DeletedPage(previous) => {
                let at = history
                    .at
                    .saturating_add_signed(if previous { 1 } else { -1 });
                if at < history.positions.len() {
                    history.at = at;
                }
            }
            FooterAct::UndoDelete if entry.value().note.belongs(campaign) => {
                let note = entry.value().note.clone();
                let target = entry.value().target.clone();
                self.start(Action::Restore(note, ticket, target), index, ctx);
            }
            _ => {}
        }
    }

    pub fn messages<'f>(
        &mut self,
        frame: &'f PaneFrame,
        messages: &mut Messages<'f, FooterAct>,
        index: &ContentIndex,
        campaign: &Campaign,
        open: Option<Uuid>,
    ) {
        if let Some(id) = open {
            let owner = Owner {
                campaign: campaign.id,
                note: id,
            };
            if let Some(shown) = self.discarded.get(&owner) {
                if shown.value().0.note.current(index).is_ok() {
                    messages.kept(shown.outcome(frame, |DiscardedName(form)| {
                        Said::new(crate::sentence!(
                            "Discarded the new name for “{}”.",
                            form.note.name
                        ))
                        .undo(
                            UndoStep::of(Verb::Discard, format!("name for “{}”", form.note.name))
                                .pressed_as(FooterAct::UndoNameDraft),
                        )
                        .into()
                    }));
                } else {
                    self.discarded.owner_changed(&owner);
                }
            }
        }
        if let Some(history) = self.history.get_mut(&campaign.id) {
            history.refresh(index, campaign);
            if let Some(position) = history.positions.get(history.at)
                && let Some(shown) = history.deleted.at_position(*position)
                && shown.value().note.belongs(campaign)
            {
                messages.kept(shown.outcome(frame, |deleted| {
                    let mut done = Done::named(Verb::Delete, &deleted.note.name)
                        .more(crate::sentence!("Splat removed {}.", deleted.note.path))
                        .undo(FooterAct::UndoDelete);
                    if history.at + 1 < history.positions.len() {
                        done = done.choice(Choice::new(
                            MessageChoice::Choice("Older"),
                            FooterAct::DeletedPage(true),
                        ));
                    }
                    if history.at > 0 {
                        done = done.choice(Choice::new(
                            MessageChoice::Choice("Newer"),
                            FooterAct::DeletedPage(false),
                        ));
                    }
                    done.into()
                }));
            }
        }
        if self.form().is_some() {
            return;
        }
        if self.checking() {
            messages.outcome(Notice::new(crate::sentence!("Checking notes for links.")));
        }
        if let Some((id, fault)) = &self.error
            && *id == campaign.id
        {
            let mut message = FaultMessage::new(&ReaderFault::Action(fault.reason.clone()));
            if let Some(links) = &fault.links {
                // Keep long lists out of the footer. A byte cursor reaches the
                // next paths without scanning the earlier pages again.
                let mut next = fault.offset;
                for path in links[fault.offset..].lines().take(3) {
                    next += path.len() + 1;
                    if let Some(at) = index.at_path(path) {
                        let item = &index.items[at];
                        if item.entry.path == path && index.position(item.entry.id) == Some(at) {
                            message = message.choice(Choice::named(
                                crate::choice!("Open {}", path),
                                FooterAct::OpenLinkingFile(item.entry.id),
                            ));
                        }
                    }
                }
                if next < links.len() || fault.offset > 0 {
                    message = message.choice(Choice::new(
                        MessageChoice::Choice("More files"),
                        FooterAct::MoreLinkingFiles(if next < links.len() { next } else { 0 }),
                    ));
                }
                if links.contains('\n') {
                    message = message.choice(Choice::new(
                        MessageChoice::Choice("Copy file list"),
                        FooterAct::CopyLinkingFiles(links.clone()),
                    ));
                }
            }
            messages.outcome(message);
        }
    }

    pub fn poll(
        &mut self,
        active: Option<&Campaign>,
        world: &mut Reader,
        lookup: &mut Reader,
        index: Option<&ContentIndex>,
        other_draft: impl FnOnce(&Target) -> bool,
    ) -> Option<Change> {
        let State::Checking {
            answer,
            note,
            rename,
        } = &self.state
        else {
            return None;
        };
        let id = *note;
        let answer = match answer.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return None,
            answer => answer,
        };
        let rename = rename.clone();
        self.state = State::Idle;
        let campaign = active?;
        if let Some(form) = rename.filter(|form| form.note.belongs(campaign)) {
            self.state = State::Editing(form, world.held.texts.clone());
        }
        let Ok((action, plan)) = answer else {
            self.error = Some((
                campaign.id,
                "The file check stopped. Try again.".to_owned().into(),
            ));
            return None;
        };
        let note = action.note().clone();
        if !note.belongs(campaign) || note.id != id {
            return None;
        }
        let plan = match plan {
            Ok(plan) => plan,
            Err(fault) => {
                self.error = Some((campaign.id, fault));
                return None;
            }
        };
        let applied = (|| -> Result<Change, String> {
            note.writable()?;
            let readers = [&*world, &*lookup];
            let target = match &plan {
                Plan::Rename(_, target) => target,
                Plan::Delete(_, checked) | Plan::Restore(checked) => &checked.target,
            };
            if world.held.renames.busy() {
                return Err(super::rename_file::BUSY.to_owned());
            }
            if matches!(action, Action::Delete(_)) {
                world.held.texts.guard_rename(campaign.id, note.id)?;
            }
            if super::creation::protected(target, campaign.id, readers, index, other_draft) {
                return Err(format!(
                    "{} stays because you have unsaved changes. Save or discard them first.",
                    note.path
                ));
            }
            match (action, plan) {
                (Action::Delete(note), Plan::Delete(text, mut checked)) => {
                    checked.unchanged(&campaign.path)?;
                    let path = note.writable()?;
                    let act = batch::FileAct::write(vec![batch::Change {
                        path,
                        before: Some(text.into_bytes()),
                        after: None,
                    }])?;
                    world
                        .held
                        .texts
                        .file_written(&act.files()[0].path, act.warning());
                    let id = note.id;
                    let history = self.history.entry(campaign.id).or_default();
                    history.deleted.record(Deleted {
                        note,
                        act,
                        target: checked.target,
                    });
                    history.at = 0;
                    history.generation = index.map(ContentIndex::generation);
                    history.changed(campaign.id);
                    Ok(Change::Deleted(id))
                }
                (Action::Restore(note, ticket, _), Plan::Restore(mut checked)) => {
                    checked.unchanged(&campaign.path)?;
                    let history = self
                        .history
                        .get_mut(&campaign.id)
                        .ok_or_else(|| note.changed())?;
                    let path = note.writable()?;
                    let result = history
                        .deleted
                        .undo_by(ticket, |deleted| deleted.act.undo());
                    history.changed(campaign.id);
                    match result {
                        Ok((_, warning)) => {
                            world.held.texts.file_written(&path, warning.as_deref());
                            Ok(Change::Restored(note.id, note.path))
                        }
                        Err(results::ByTicket::Failed(reason)) => Err(reason),
                        Err(results::ByTicket::Gone) => Err(note.changed()),
                    }
                }
                (Action::Rename(form, _), Plan::Rename(plan, _)) => {
                    let note = form.note;
                    if world
                        .held
                        .texts
                        .writing_files(campaign.id, plan.edits.paths())
                    {
                        return Err(
                            "Save or discard the unsaved text in the linked notes first.".into(),
                        );
                    }
                    let new_id = if note.id == note_id(&note.path) {
                        note_id(&plan.to)
                    } else {
                        note.id
                    };
                    let item = index
                        .and_then(|index| note.current(index).ok())
                        .ok_or_else(|| note.changed())?;
                    let mut owner = NoteOwner::of(item, campaign)
                        .ok_or_else(|| note.changed())?
                        .moved_to(&plan.to);
                    owner.id = new_id;
                    let rename = FileRename::write(&world.held.texts, campaign, plan)?;
                    world.keep(Some(owner), |owner| ReaderResult::FileRename(owner, rename));
                    world.held.texts.set_rename(campaign.id, note.id, None);
                    Ok(Change::Renamed {
                        from: note.id,
                        to: new_id,
                    })
                }
                _ => unreachable!("the worker returns the plan of the action it received"),
            }
        })();
        match applied {
            Ok(change) => {
                self.state = State::Idle;
                self.discarded.owner_changed(&note.owner());
                if !matches!(change, Change::Restored(..))
                    && let Some(owner) = index
                        .and_then(|index| note.current(index).ok())
                        .and_then(|item| NoteOwner::of(item, campaign))
                {
                    world.end(Slot::Note(owner.clone()));
                    lookup.end(Slot::Note(owner));
                }
                Some(change)
            }
            Err(reason) => {
                self.error = Some((campaign.id, reason.into()));
                None
            }
        }
    }
}

impl FileRename {
    /// As for a repaired file name, with the note's own link edits, stored
    /// name and matching title in one guarded write and one exact Undo.
    fn plan_name(
        campaign: &Campaign,
        item: &Item,
        to: &str,
        index: &ContentIndex,
        old_name: OldName,
    ) -> Result<RenamePlan, String> {
        let mut plan = Self::plan_move(campaign, (&item.entry.path, to), index, true)?;
        let name = super::path_and_stem(to).1;
        let mut after = plan
            .edits
            .take_after(&campaign.path, to)
            .unwrap_or_else(|| plan.seen.clone());
        // Only the title hidden by the body editor belongs to the name. A
        // matching heading later in prose belongs to the DM.
        let body = crate::session_notes::split_note(&after)
            .map_or_else(|| after.trim_start_matches('\u{feff}'), |(_, body)| body)
            .trim_start_matches(['\r', '\n']);
        let first = body.lines().next().unwrap_or_default().trim_end();
        if first
            .strip_prefix("# ")
            .is_some_and(|title| title.trim().eq_ignore_ascii_case(&item.entry.name))
        {
            let start = after.len() - body.len();
            after.replace_range(start..start + first.len(), &format!("# {name}"));
        }
        if !item.is_note() {
            after = super::patch_fields(&after, &[("splat_name", Some(name.to_owned().into()))])?;
            let changed = super::Entry::parse(to, &after)?;
            if changed.id != item.entry.id || changed.name != name {
                return Err(format!(
                    "Splat could not change the name in {}.",
                    item.entry.path
                ));
            }
        }
        if old_name == OldName::KeepAlias {
            after = super::fields::keep_alias(&after, &item.entry.name)?;
        }
        plan.retitled = Some(after);
        Ok(plan)
    }
}

/// Both directions use the same no-replace move. If the title write fails,
/// put the original file back only while it still holds our exact bytes.
pub(super) fn move_retitled(
    root: &std::path::Path,
    from: &str,
    to: &str,
    before: &str,
    after: &str,
) -> Result<Option<String>, String> {
    writable(root, from)?;
    super::move_note(root, from, to, before, || {})?;
    if before == after {
        return Ok(None);
    }
    crate::link_rename::write(root, to, before, after)
        .map(|write| write.act().warning().map(str::to_owned))
        .map_err(
            |reason| match super::move_note(root, to, from, before, || {}) {
                Ok(()) => format!("{from} kept its name. {reason}"),
                Err(why) => format!("Check {from} and {to}. {reason} {why}"),
            },
        )
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "outside edits in the test campaign"
    )]
    use super::*;
    use crate::world::{WorldType, create_made};
    use std::fs;

    struct Case {
        _dir: tempfile::TempDir,
        campaign: Campaign,
        index: Arc<ContentIndex>,
        note: Note,
        bytes: String,
        files: Files,
        notes: crate::world::texts::WorldNotes,
        world: Reader,
        lookup: Reader,
    }

    impl Case {
        fn new(kind: &WorldType) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let campaign = Campaign::local(Uuid::new_v4(), "Sample", dir.path());
            let name = if *kind == WorldType::LOCATION {
                "Élan"
            } else {
                "Rok"
            };
            let made = create_made(&campaign, name, kind, "Keep this.").unwrap();
            let bytes = format!(
                "\u{feff}{}\r\nSee [[{}#Door|me]].\r\n",
                made.text().replace('\n', "\r\n"),
                name.to_lowercase()
            );
            fs::write(campaign.path.join(made.relative), &bytes).unwrap();
            let index = Arc::new(ContentIndex::load(&[], Some(&campaign)).unwrap());
            let note = Note::of(&index, made.id).unwrap();
            let notes = crate::world::texts::WorldNotes::default();
            let world = notes.reader();
            let lookup = notes.reader();
            Self {
                _dir: dir,
                campaign,
                index,
                note,
                bytes,
                files: Files::default(),
                notes,
                world,
                lookup,
            }
        }

        fn path(&self) -> PathBuf {
            self.campaign.path.join(&self.note.path)
        }

        fn finish(&mut self) -> Option<Change> {
            assert!(self.files.checking(), "the command starts a file check");
            self.files.wait();
            self.files.poll(
                Some(&self.campaign),
                &mut self.world,
                &mut self.lookup,
                Some(&self.index),
                |_| false,
            )
        }

        fn start_delete(&mut self) {
            self.files
                .delete(self.note.clone(), self.index.clone(), &StateContext::new());
            self.files.wait();
        }

        fn start_undo(&mut self) {
            let ticket = self.files.history[&self.campaign.id]
                .deleted
                .get(&self.note.owner())
                .unwrap()
                .ticket_for_caller_test();
            self.files.press(
                FooterAct::UndoDelete,
                ticket,
                self.index.clone(),
                &StateContext::new(),
            );
            self.files.wait();
        }

        fn kept(&mut self, reason: &str) {
            assert!(self.finish().is_none());
            let words = self.files.error(self.campaign.id).unwrap();
            assert!(words.contains(reason), "{words} does not name {reason}");
            assert_eq!(fs::read_to_string(self.path()).unwrap(), self.bytes);
        }
    }

    #[test]
    fn deleting_and_restoring_recheck_the_disk_and_both_readers() {
        let mut case = Case::new(&WorldType::NPC);
        let other = case.campaign.path.join("Other.md");
        fs::write(&other, "[[Rok]]").unwrap();
        case.start_delete();
        case.kept("Other.md");
        let paths = case.campaign.path.join("Paths.md");
        fs::write(&paths, "[[Rok]] and [[Rok#Door]]").unwrap();
        case.start_delete();
        case.kept("2 files");
        assert_eq!(
            case.files.error.as_ref().unwrap().1.links.as_deref(),
            Some("Other.md\nPaths.md")
        );
        fs::write(&paths, "No link").unwrap();
        fs::write(&other, "A separate note.").unwrap();
        case.start_delete();
        fs::write(&other, "A new link to [[Rok]].").unwrap();
        case.kept("changed");
        fs::write(&other, "A separate note.").unwrap();
        case.start_delete();
        case.lookup
            .open_log(case.campaign.id, case.note.id, "Rok", "Unsent");
        case.kept("unsaved");
        assert!(case.lookup.unsaved(case.note.id));
        case.lookup = case.notes.reader();
        case.lookup
            .texts()
            .set_rename(case.campaign.id, case.note.id, Some("New name".into()));
        case.start_delete();
        case.kept("unsaved name");
        case.notes
            .texts()
            .set_rename(case.campaign.id, case.note.id, None);
        case.start_delete();
        let mut permissions = fs::metadata(case.path()).unwrap().permissions();
        let original = permissions.clone();
        permissions.set_readonly(true);
        fs::set_permissions(case.path(), permissions).unwrap();
        case.kept("read only");
        fs::set_permissions(case.path(), original).unwrap();
        case.start_delete();
        assert!(matches!(case.finish(), Some(Change::Deleted(_))));
        assert!(!case.path().exists());
        // A link can resolve to a sibling, but the removed path is still free.
        let sibling = case.path().with_file_name("Rok.md.md");
        fs::write(&sibling, "A different note").unwrap();
        #[cfg(target_os = "linux")]
        fs::write(case.path().with_file_name("rok.md"), "Another note").unwrap();
        case.index = Arc::new(ContentIndex::load(&[], Some(&case.campaign)).unwrap());
        assert!(case.index.at_path(&case.note.path).is_some());
        let history = case.files.history.get_mut(&case.campaign.id).unwrap();
        history.refresh(&case.index, &case.campaign);
        assert_eq!(history.positions.len(), 1, "a sibling cannot end Undo");
        fs::write(&other, &case.bytes).unwrap();
        case.start_undo();
        assert!(case.finish().is_none());
        assert!(!case.path().exists());
        assert!(
            case.files
                .error(case.campaign.id)
                .unwrap()
                .contains("Other.md")
        );
        fs::write(&other, "B changed.").unwrap();
        case.start_undo();
        fs::write(case.path(), "Different words").unwrap();
        assert!(case.finish().is_none());
        assert_eq!(fs::read_to_string(case.path()).unwrap(), "Different words");
        fs::remove_file(case.path()).unwrap();
        case.start_undo();
        assert!(matches!(case.finish(), Some(Change::Restored(..))));
        assert_eq!(fs::read_to_string(case.path()).unwrap(), case.bytes);
        assert_eq!(fs::read_to_string(other).unwrap(), "B changed.");
        assert_eq!(fs::read_to_string(sibling).unwrap(), "A different note");
    }

    #[test]
    fn rename_updates_only_matching_cards_and_guards_each_board_through_undo() {
        let case = Case::new(&WorldType::NPC);
        let folder = case.campaign.path.join("Canvases");
        fs::create_dir(&folder).unwrap();
        let from = &case.note.path;
        let to = from.replace("Rok.md", "Rook.md");
        let board = |file: &str| {
            format!(
                r#"{{"nodes":[
                {{"type":"file","id":"a","x":10,"y":11,"width":220,"height":200,"file":"{file}","splatNoteId":"{}"}},
                {{"type":"file","id":"b","x":30,"y":42,"width":260,"height":210,"file":"{file}"}},
                {{"type":"file","id":"c","x":5,"y":77,"width":240,"height":230,"file":"{from}","splatNoteId":"00000000-0000-0000-0000-000000000099"}}
              ],"edges":[{{"id":"q","fromNode":"a","toNode":"b","label":"{from}"}}],"extra":1.00}}"#,
                case.note.id
            )
        };
        let original = board(from);
        let changed = board(&to);
        let river = folder.join("River.canvas");
        let quay = folder.join("Quay.canvas");
        let pier = folder.join("Pier.canvas");
        let other = folder.join("Other.canvas");
        for path in [&river, &quay, &pier] {
            fs::write(path, &original).unwrap();
        }
        fs::write(&other, "{}").unwrap();
        let plan = FileRename::plan(&case.campaign, (from, &to), &case.index).unwrap();
        fs::write(&pier, r#"{"nodes":[]}"#).unwrap();
        let rename = FileRename::write(case.world.texts(), &case.campaign, plan).unwrap();
        assert_eq!(fs::read_to_string(&river).unwrap(), changed);
        assert_eq!(fs::read_to_string(&quay).unwrap(), changed);
        assert_eq!(fs::read_to_string(&pier).unwrap(), r#"{"nodes":[]}"#);
        assert!(rename.message().contains("Pier.canvas"));
        fs::write(&other, r#"{"title":"Leave me alone"}"#).unwrap();
        fs::write(&quay, r#"{"title":"From sync"}"#).unwrap();
        let warning = rename
            .undo(case.world.texts(), &case.campaign)
            .unwrap()
            .unwrap();
        assert!(warning.contains("Quay.canvas"), "{warning}");
        assert_eq!(fs::read_to_string(&river).unwrap(), original);
        assert_eq!(
            fs::read_to_string(&quay).unwrap(),
            r#"{"title":"From sync"}"#
        );
        assert_eq!(
            fs::read_to_string(&other).unwrap(),
            r#"{"title":"Leave me alone"}"#
        );
        assert_eq!(fs::read_to_string(case.path()).unwrap(), case.bytes);
    }

    #[test]
    fn rename_keeps_the_draft_links_and_raw_bytes_for_plain_and_typed_notes() {
        use crate::world::texts::Place;
        for kind in [WorldType::NONE, WorldType::NPC, WorldType::LOCATION] {
            let mut case = Case::new(&kind);
            case.files.rename(case.note.clone(), case.world.texts());
            case.files.type_name("../Outside");
            assert!(case.files.form().unwrap().path(&case.index).is_err());
            let mut drafts = splat_content::recovery::Drafts::new(Some(case.campaign.id));
            case.notes.texts().recover(&mut drafts, &case.campaign);
            drafts.restart();
            case.files = Files::default();
            case.notes = Default::default();
            case.world = case.notes.reader();
            case.lookup = case.notes.reader();
            case.notes.texts().recover(&mut drafts, &case.campaign);
            assert!(case.files.form().is_none() && !case.files.checking());
            case.files.rename(case.note.clone(), case.world.texts());
            assert_eq!(case.files.form().unwrap().words, "../Outside");
            case.files.type_name("Rook");
            let new = case.path().with_file_name("Rook.md");
            let link = case.campaign.path.join("Paths.md");
            if kind == WorldType::LOCATION {
                let timeline = case.campaign.path.join("Sessions/Timeline.md");
                fs::create_dir_all(timeline.parent().unwrap()).unwrap();
                fs::write(
                    &timeline,
                    "---\ntimeline_version: 2\n---\n- Travel: **Road** ^road\n  - Place: élan\n",
                )
                .unwrap();
                case.files.submit(case.index.clone(), &StateContext::new());
                case.kept("Timeline.md");
                fs::remove_file(&timeline).unwrap();
                case.files.rename(case.note.clone(), case.world.texts());
                fs::write(&link, format!(
                    "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_name: Paths\nsplat_type: npc\nsplat_home: élan\n---\n",
                    Uuid::new_v4()
                )).unwrap();
                case.files.submit(case.index.clone(), &StateContext::new());
                case.kept("Paths.md");
                case.files.rename(case.note.clone(), case.world.texts());
            }
            let before = if kind == WorldType::LOCATION {
                "---\r\nsplat_schema: 2\r\nsplat_id: 00000000-0000-0000-0000-000000000005\r\nsplat_kind: world\r\nsplat_name: Paths\r\nsplat_type: storyline\r\nsplat_category: élan\r\nsplat_relevant_locations: ['[[élan|the town]]']\r\nsplat_relationships: ['Threatens [[élan]]']\r\n---\r\nMeet [[élan#Door|the scout]].\r\n"
            } else {
                "Meet [[Rok#Door|the scout]].\r\n"
            };
            fs::write(&link, before).unwrap();
            fs::write(case.campaign.path.join("Other.md"), "Unrelated").unwrap();
            case.files.submit(case.index.clone(), &StateContext::new());
            assert_eq!(
                case.files.form().unwrap().words,
                "Rook",
                "Rename stays open while checking"
            );
            case.files.wait();
            fs::write(&new, "From sync").unwrap();
            case.kept("already exists");
            assert_eq!(
                case.files.form().unwrap().words,
                "Rook",
                "Rename stays open on refusal"
            );
            assert_eq!(fs::read_to_string(&new).unwrap(), "From sync");
            assert_eq!(fs::read_to_string(&link).unwrap(), before);
            fs::remove_file(&new).unwrap();
            case.files.rename(case.note.clone(), case.world.texts());
            case.files
                .submit_rename(case.index.clone(), &StateContext::new(), OldName::KeepAlias);
            splat_campaign::file_batch::fail_folder_sync(true);
            let Some(Change::Renamed { from, to }) = case.finish() else {
                panic!("{:?}", case.files.error(case.campaign.id));
            };
            splat_campaign::file_batch::fail_folder_sync(false);
            assert_eq!(from == to, !kind.is_none());
            assert!(!case.path().exists());
            let after = fs::read_to_string(&new).unwrap();
            assert!(after.contains("# Rook\r\n"), "{after}");
            assert!(after.contains("[[Rook#Door|me]]"), "{after}");
            let expected = before
                .replace("[[élan", "[[Rook")
                .replace("[[Rok", "[[Rook");
            assert_eq!(fs::read_to_string(&link).unwrap(), expected);
            let index = ContentIndex::load(&[], Some(&case.campaign)).unwrap();
            let item = &index.items[index.position(to).unwrap()];
            assert_eq!(item.entry.name, "Rook");
            assert_eq!(
                crate::world::aliases(&item.entry),
                [case.note.name.as_str()]
            );
            let owner = NoteOwner::of(item, &case.campaign).unwrap();
            let ticket = case
                .world
                .held
                .results
                .get(&Slot::Note(owner.clone()))
                .unwrap()
                .ticket_for_caller_test();
            let (_, effect) = case.world.footer_press(
                crate::design::outcome::Press {
                    id: FooterAct::CopyKeptLinks,
                    ticket: Some(ticket),
                },
                Some(to),
                &case.campaign,
                None,
            );
            let written = match effect {
                Some(crate::world::model::Effect::Copy(words)) => words,
                _ => String::new(),
            };
            let texts = case.world.texts().clone();
            let type_in = |path: &str| {
                let item = &index.items[index.at_path(path).unwrap()];
                texts.view(&case.campaign, item, Place::Lookup).unwrap();
                texts.edited(case.campaign.id, item.entry.id, Place::Lookup, "Unsent");
                item.entry.id
            };
            let b = type_in("Other.md");
            let renamed = Note::of(&index, to).unwrap();
            case.files.rename(renamed.clone(), &texts);
            case.files.type_name("Pending name");
            case.files.close(false);
            let ticket = case
                .world
                .held
                .results
                .get(&Slot::Note(owner.clone()))
                .unwrap()
                .ticket_for_caller_test();
            assert!(
                case.world
                    .undo_result(ticket, Some(to), &case.campaign)
                    .is_none()
            );
            assert!(new.exists() && !case.path().exists());
            if kind.is_none() {
                assert!(
                    crate::world::make_entry(&texts, &case.campaign, item, &WorldType::NPC)
                        .is_err()
                );
            }
            case.files.rename(renamed, &texts);
            assert_eq!(case.files.form().unwrap().words, "Pending name");
            case.files.close(true);
            texts.set_rename(case.campaign.id, b, Some("Another pending name".into()));
            let linked = type_in("Paths.md");
            let ticket = case
                .world
                .held
                .results
                .get(&Slot::Note(owner.clone()))
                .unwrap()
                .ticket_for_caller_test();
            assert!(
                case.world
                    .undo_result(ticket, Some(to), &case.campaign)
                    .is_none()
            );
            assert!(new.exists() && !case.path().exists());
            assert!(texts.discard(case.campaign.id, linked).is_some());
            let ticket = case
                .world
                .held
                .results
                .get(&Slot::Note(owner))
                .unwrap()
                .ticket_for_caller_test();
            splat_campaign::file_batch::fail_folder_sync(true);
            case.world
                .undo_result(ticket, Some(to), &case.campaign)
                .unwrap();
            splat_campaign::file_batch::fail_folder_sync(false);
            let undone = case.world.error.as_deref().unwrap_or_default();
            assert!(
                [(&written[..], "Rook.md"), (undone, case.note.path.as_str())]
                    .into_iter()
                    .all(|(words, title)| words.contains(title)
                        && words.contains("Paths.md")
                        && words.matches("Saved, but").count() == 2),
                "World names both the title and the linking file on write and Undo: {written} / {undone}"
            );
            assert_eq!(texts.words(case.campaign.id, b).as_deref(), Some("Unsent"));
            assert_eq!(
                texts.rename_draft(case.campaign.id, b).as_deref(),
                Some("Another pending name")
            );
            assert!(!new.exists());
            assert_eq!(fs::read_to_string(case.path()).unwrap(), case.bytes);
            assert_eq!(fs::read_to_string(link).unwrap(), before);
        }
    }
}
