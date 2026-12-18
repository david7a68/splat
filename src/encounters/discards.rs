//! A discarded draft, kept whole for its Undo (`Encounters::discards`): the encounter's, a
//! group's, the creature form's. The draft owns it: it ends when that draft has changes again
//! (its Undo would lose them), and the creature form's when another form opens. Another draft's
//! discard or edit leaves it; while that draft has changes, its Undo waits.
use super::note_acts::{name, refused};
use super::*;
use design::results::undo;
use design::results::{Cause, Refusal, Step};
use std::cell::RefCell;

/// What a Discard set aside.
pub(super) enum Discarded {
    Encounter(Box<Draft>),
    Group(Box<GroupDraft>),
    Creature(Box<CreatureEditor>),
}

/// The editor a discard goes back to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Encounter,
    Group,
    Creature,
}

/// Whose discard it is: the campaign and the draft (the creature form has one, `Uuid::nil`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct OfDiscard {
    root: std::path::PathBuf,
    pub(super) kind: Kind,
    id: Uuid,
}

design::results::result_scope!(OfDiscard, root: std::path::Path);

/// A draft's discard. Its Undo takes the draft out (`put_back` has the act by reference).
pub(super) struct DiscardAct {
    pub(super) of: OfDiscard,
    did: RefCell<Option<Discarded>>,
}

impl undo::Act for DiscardAct {
    type Object = OfDiscard;
    type World = Encounters;
    type Done = ();
    fn object(&self) -> OfDiscard {
        self.of.clone()
    }
    /// Its draft, open again clean after the discard, has no changes.
    fn stands(&self, page: &Encounters) -> Result<(), Refusal> {
        let id = self.of.id;
        let changed = match self.of.kind {
            Kind::Encounter => page
                .draft
                .as_ref()
                .filter(|draft| draft.id == id)
                .map(|draft| (draft.dirty(), draft.name.clone())),
            Kind::Group => page
                .group_draft
                .as_ref()
                .filter(|group| group.id() == id)
                .map(|group| (group.dirty(), group.name())),
            Kind::Creature => None,
        };
        match changed {
            Some((true, words)) => Err(refused(Cause::Unsaved(name(&words)), Step::SaveOrDiscard)),
            _ => Ok(()),
        }
    }
    fn waits(&self, page: &Encounters) -> Option<design::outcome::Sentence> {
        let free = page.discard_slot_free(self.of.kind);
        (!self.ready(page, free)).then(|| crate::sentence!("Save or discard the open draft first."))
    }
    fn put_back(&self, page: &mut Encounters) -> Result<(), Refusal> {
        match self.did.take() {
            Some(Discarded::Encounter(draft)) => (page.draft, page.message) = (Some(*draft), None),
            Some(Discarded::Group(group)) => {
                (page.group_draft, page.message) = (Some(*group), None)
            }
            Some(Discarded::Creature(form)) => {
                (page.creature, page.editor_pane) = (Some(*form), EditorPane::Add)
            }
            None => {}
        }
        page.error = None;
        Ok(())
    }
}

impl DiscardAct {
    /// Whether a press can bring it back now: its editor's slot is `free`
    /// (`Encounters::discard_slot_free`), and a creature form goes back beside its encounter.
    fn ready(&self, page: &Encounters, free: bool) -> bool {
        let did = self.did.borrow();
        let Some(Discarded::Creature(form)) = did.as_ref() else {
            return free;
        };
        free && (page.draft.as_ref())
            .is_some_and(|draft| form.copy.as_ref().is_none_or(|copy| copy.belongs_to(draft)))
    }

    /// Its footer line, the same in the editors and the Session plan, pressed as `press`. When
    /// the file has gone, it names both the removal and the discarded draft that Undo restores.
    pub(super) fn outcome<A>(&self, press: A) -> design::outcome::KeptOutcome<A> {
        use design::outcome::{KeptOutcome, Notice, UndoStep, Verb};
        let (name, gone) = match self.did.borrow().as_ref() {
            Some(Discarded::Encounter(draft)) => (draft.name.clone(), draft.recovery.file_gone()),
            Some(Discarded::Group(group)) => (group.name(), group.file_gone()),
            Some(Discarded::Creature(form)) => (form.shown_name(), false),
            None => (String::new(), false),
        };
        let (words, verb) = match gone {
            true => (
                crate::sentence!("Removed “{}” and discarded its draft.", name),
                Verb::Remove,
            ),
            false => (design::outcome::discarded_draft(&name), Verb::Discard),
        };
        KeptOutcome::Notice(
            Notice::new(words),
            UndoStep::of(verb, name).pressed_as(press),
        )
    }
}

impl Encounters {
    pub(super) fn discards(&mut self) -> &mut undo::Undos<DiscardAct> {
        &mut self.discards
    }

    /// Keep what a Discard set aside, as its draft's last act.
    pub(super) fn keep_discard(&mut self, did: Discarded) {
        let Some(root) = self.active.as_ref().map(|active| active.path.clone()) else {
            return;
        };
        let (kind, id) = match &did {
            Discarded::Encounter(draft) => (Kind::Encounter, draft.id),
            Discarded::Group(group) => (Kind::Group, group.id()),
            Discarded::Creature(_) => (Kind::Creature, Uuid::nil()),
        };
        let of = OfDiscard { root, kind, id };
        let did = RefCell::new(Some(did));
        self.discards.record(DiscardAct { of, did });
    }

    /// Whether the editor of `kind` can take a discard back now: the other kind's editor is
    /// closed (the Session plan shows its group's), and the draft open in it has no changes.
    fn discard_slot_free(&self, kind: Kind) -> bool {
        match kind {
            Kind::Encounter => {
                self.group_draft.is_none() && !self.draft.as_ref().is_some_and(Draft::dirty)
            }
            Kind::Group => {
                (self.draft.is_none() || self.group_in_plan)
                    && !self.group_draft.as_ref().is_some_and(GroupDraft::dirty)
            }
            Kind::Creature => true,
        }
    }

    /// The discards a press can bring back now, newest first, as footer lines: the list shows
    /// the encounters' and the groups', an editor also the creature form's.
    pub(super) fn discard_lines<'f>(
        &self,
        messages: &mut design::outcome::Messages<'f, FooterPress>,
        frame: &'f design::outcome::PaneFrame,
        root: &std::path::Path,
        page: bool,
    ) {
        let [encounter, group] =
            [Kind::Encounter, Kind::Group].map(|kind| self.discard_slot_free(kind));
        for shown in self.discards.newest_first(root) {
            let free = match shown.value().of.kind {
                Kind::Encounter => encounter,
                Kind::Group => group,
                Kind::Creature => !page,
            };
            if shown.value().ready(self, free) {
                messages.kept(shown.outcome(frame, |act| act.outcome(FooterPress::UndoDiscard)));
            }
        }
    }

    /// The Undo of the discard a footer press names by its ticket.
    pub(super) fn undo_discard(&mut self, ticket: &design::results::Ticket) {
        if let Some(root) = self.active.as_ref().map(|active| active.path.clone()) {
            undo::press(self, Self::discards, ticket, root.as_path(), |_, _| Ok(()));
        }
    }

    /// A test's press of the newest discard's Undo.
    #[cfg(test)]
    pub(super) fn undo_newest_discard(&mut self) {
        let root = &self.active.as_ref().unwrap().path;
        let shown = self.discards.newest_first(root).next().expect("a discard");
        let ticket = shown.ticket_for_caller_test();
        self.undo_discard(&ticket);
    }

    /// The newest group discard, which the Session plan's footer shows while its group editor
    /// is closed: an encounter draft left open does not hide it there.
    fn plan_discard(&self) -> Option<design::results::Shown<'_, DiscardAct>> {
        if !self.group_in_plan || self.group_draft.is_some() {
            return None;
        }
        let root = &self.active.as_ref()?.path;
        let mut discards = self.discards.newest_first(root);
        discards.find(|shown| shown.value().of.kind == Kind::Group)
    }

    /// A new group started in the plan was discarded there, and can come back.
    pub fn group_discarded_in_plan(&self) -> bool {
        self.plan_discard().is_some()
    }

    /// The discard the plan shows, as the line of this page's store: its words, Undo and
    /// ticket, so the Session plan's footer orders it by the order issued at the discard and its
    /// press reaches only that act (`undo_group_discard_in_plan`). Its id is `()`: the plan
    /// maps it to its own press.
    pub fn group_discard_line<'f>(
        &self,
        frame: &'f design::outcome::PaneFrame,
    ) -> Option<design::outcome::KeptLine<'f, ()>> {
        let shown = self.plan_discard()?;
        Some(shown.outcome(frame, |act| act.outcome(())))
    }

    /// The plan footer's `Undo discard` of the line `group_discard_line` made, by its ticket: a
    /// discard replaced or ended since is gone, and nothing changes.
    pub fn undo_group_discard_in_plan(&mut self, ticket: design::results::Ticket) {
        if self.group_discarded_in_plan() {
            self.undo_discard(&ticket);
        }
    }
}
