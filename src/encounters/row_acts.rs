//! The DM's acts on a draft's rows, each with its Undo (`Encounters::rows`): the encounter's
//! roster rows, a group's members, and the encounter's groups. One act for each row: a new act
//! on the row replaces its last one. Nothing is on disk until Save, which ends them.
use super::results_key::KeyWatch;
use super::*;
use design::outcome::{KeptOutcome, Notice, Said, UndoStep, Verb};
use design::results::undo::{self, Beside, How, ItemAct, Undos};
use design::results::{FailedAct, Limit, Refusal};
use splat_campaign::pieces::Item;

impl Item for Slot {
    fn id(&self) -> &str {
        &self.key
    }
}

/// Whose row act it is: the campaign, the draft's content (`results_key`), and the row, member
/// or group by its id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct OfRow {
    root: std::path::PathBuf,
    pub(super) draft: Uuid,
    row: String,
}

design::results::result_scope!(OfRow, root: std::path::Path);

#[cfg(test)]
impl OfRow {
    pub(super) fn new(root: &std::path::Path, draft: Uuid, row: &str) -> Self {
        let (root, row) = (root.to_owned(), row.to_owned());
        Self { root, draft, row }
    }
}

/// An act on a draft's row, as the draft hands it to the page (`Encounters::record_rows`).
#[derive(Clone)]
pub(super) enum RowDid {
    /// Rows of the roster (an Add can make several), with the sides a removal puts back.
    Roster {
        items: Vec<ItemAct<Slot>>,
        sides: Mapping,
        said: Says,
    },
    /// A member of a group draft.
    Member {
        item: Box<ItemAct<groups::MemberDraft>>,
        said: Says,
    },
    /// One of the encounter's groups.
    Group {
        key: Uuid,
        name: String,
        did: GroupDid,
    },
}

/// What a row act says, with the row's name.
#[derive(Clone)]
pub(super) enum Says {
    /// `Added “Wolf”.`, the party, or a group's rows to the roster.
    Added(Addition),
    /// Add gave the last row one more: its count now.
    Increased(String, u64),
    /// `Use` gave the rows a creature that was found: the words, and the replaced creature.
    Replaced {
        words: String,
        name: String,
    },
    Moved(String),
    Removed(String),
}

#[derive(Clone)]
pub(super) enum GroupDid {
    /// For later copied a run's group: its Undo holds while the copy is untouched.
    Copied(std::sync::Weak<()>),
    /// A group deleted here or lost from disk, at its place.
    Removed {
        index: usize,
        group: Box<GroupDraft>,
    },
    /// A move that Save writes. Its Undo gives the group its owner back.
    Moved {
        watch: KeyWatch,
        from: Option<EntryRef>,
        destination: String,
    },
}

/// The DM's last act on one row of a draft.
pub(super) struct RowAct {
    pub(super) of: OfRow,
    /// Its draft's key: the act ends when no copy of its draft is left.
    pub(super) watch: KeyWatch,
    did: RowDid,
}

impl RowDid {
    /// The roster's rows, as an act with no sides to put back.
    pub(super) fn roster(said: Says, items: Vec<ItemAct<Slot>>) -> Self {
        let sides = Mapping::new();
        Self::Roster { items, sides, said }
    }

    pub(super) fn member(item: ItemAct<groups::MemberDraft>, said: Says) -> Self {
        let item = Box::new(item);
        Self::Member { item, said }
    }

    /// The row it acted on: a batch by its first row.
    fn row(&self) -> String {
        match self {
            Self::Roster { items, .. } => items[0].after.key.clone(),
            Self::Member { item, .. } => item.after.id().to_owned(),
            Self::Group { key, .. } => key.to_string(),
        }
    }

    /// A removal's row and the place it goes back to.
    fn removed(&self) -> Option<(&str, &Beside)> {
        fn removal<T: Item>(item: &ItemAct<T>) -> Option<(&str, &Beside)> {
            let How::Remove(place) = &item.how else {
                return None;
            };
            Some((item.after.id(), place))
        }
        match self {
            Self::Roster { items, .. } => removal(&items[0]),
            Self::Member { item, .. } => removal(item),
            Self::Group { .. } => None,
        }
    }

    fn put_at(&mut self, place: Beside) {
        match self {
            Self::Roster { items, .. } => items[0].how = How::Remove(place),
            Self::Member { item, .. } => item.how = How::Remove(place),
            Self::Group { .. } => {}
        }
    }

    /// Whether the encounter's rows are as a roster act left them.
    pub(super) fn holds(&self, draft: &Draft) -> bool {
        let Self::Roster { items, .. } = self else {
            return true;
        };
        items.iter().all(|item| item.stands(&draft.setup.roster))
    }
}

/// A row's id, in the rows as the DM saw them (`as_seen`).
#[derive(Clone, PartialEq)]
struct Seen(String);

impl Item for Seen {
    fn id(&self) -> &str {
        &self.0
    }
}

/// The place of a row just removed from `rows`, among the rows as the DM saw them: each row whose
/// removal still has its Undo is back in its place, the newest first. So two removals undone in
/// either order keep their order. A neighbour that is in neither stays as the act saw it.
fn as_seen<'a>(
    rows: &[String],
    (id, place): (&'a str, &'a Beside),
    older: impl Iterator<Item = (&'a str, &'a Beside)>,
) -> Beside {
    let mut seen: Vec<_> = rows.iter().cloned().map(Seen).collect();
    for (id, place) in std::iter::once((id, place)).chain(older) {
        let after = Seen(id.to_owned());
        let how = How::Remove(place.clone());
        ItemAct { after, how }.put_back(&mut seen);
    }
    let at = undo::Items::at(&seen, id).unwrap_or_default();
    let seen = Beside::at(&seen, at);
    Beside {
        follows: seen.follows.or_else(|| place.follows.clone()),
        precedes: seen.precedes.or_else(|| place.precedes.clone()),
    }
}

impl RowAct {
    /// Its row's id and name, when two acts could read alike: their Undos then name the place.
    fn told_apart(&self) -> Option<(&str, &str)> {
        let (RowDid::Roster { said, .. } | RowDid::Member { said, .. }) = &self.did else {
            return None;
        };
        let (Says::Added(Addition::Named(name) | Addition::Group(name))
        | Says::Increased(name, _)
        | Says::Moved(name)) = said
        else {
            return None;
        };
        Some((&self.of.row, name))
    }

    /// Its footer line, from its own value. A member's names its group.
    pub(super) fn outcome(&self, place: Option<String>, group: &str) -> KeptOutcome<FooterPress> {
        let (said, to) = match &self.did {
            RowDid::Roster { said, .. } => (said, String::new()),
            RowDid::Member { said, .. } => match group.trim() {
                "" => (said, String::new()),
                group => (said, format!(" to {group}")),
            },
            RowDid::Group { name, did, .. } => return group_outcome(name, did),
        };
        let (words, step) = match said {
            Says::Added(Addition::Named(name)) => (
                crate::sentence!("Added “{}”{}.", name, to),
                row_step(Verb::Add, name, place),
            ),
            Says::Added(Addition::Party) => (
                crate::sentence!("Added the party."),
                row_step(Verb::Add, "party", place),
            ),
            Says::Added(Addition::Group(name)) => (
                match &place {
                    Some(rows) => crate::sentence!("Added “{}” to the roster ({}).", name, rows),
                    None => crate::sentence!("Added “{}” to the roster.", name),
                },
                row_step(Verb::Add, &format!("{name} to the roster"), place),
            ),
            Says::Increased(name, count) => (
                crate::sentence!("Added “{}”{}. Count is now {}.", name, to, count),
                row_step(Verb::Add, name, place),
            ),
            Says::Replaced { words, name } => (
                outcome_words(words),
                UndoStep::of(Verb::Replace, name.clone()),
            ),
            Says::Moved(name) => (
                crate::sentence!("Moved “{}”.", name),
                row_step(Verb::Move, name, place),
            ),
            // Nothing is on disk until Save.
            Says::Removed(name) => (
                crate::sentence!("Removed “{}”.", name),
                UndoStep::of(Verb::Remove, name.clone()),
            ),
        };
        Said::new(words)
            .undo(step.pressed_as(FooterPress::UndoRow))
            .into()
    }
}

/// A group act's line. FF7: a group removed with its draft after its file was gone says what was
/// lost. FB7: nothing is on disk until Save, so a removed or moved group is a notice.
fn group_outcome(name: &str, did: &GroupDid) -> KeptOutcome<FooterPress> {
    let notice = |words: &str, step: UndoStep| {
        KeptOutcome::Notice(
            Notice::new(outcome_words(words)),
            step.pressed_as(FooterPress::UndoRow),
        )
    };
    match did {
        GroupDid::Copied(_) => Said::new(crate::sentence!("Copied “{}” for later.", name))
            .undo(UndoStep::of(Verb::Copy, name).pressed_as(FooterPress::UndoRow))
            .into(),
        GroupDid::Moved { destination, .. } => {
            let (subject, object) = match name.trim() {
                "" => ("This group", "group"),
                name => (name, name),
            };
            let words = format!("{subject} moves to {destination} when you save.");
            notice(&words, UndoStep::of(Verb::Move, object))
        }
        GroupDid::Removed { group, .. } if group.file_gone() => notice(
            &disk::removed_with_draft(&group.name()),
            UndoStep::of(Verb::Remove, group.name()),
        ),
        GroupDid::Removed { .. } => notice(
            "Save to delete the group file.",
            UndoStep::of(Verb::Delete, "group"),
        ),
    }
}

impl undo::Act for RowAct {
    type Object = OfRow;
    type World = Encounters;
    type Done = ();
    fn object(&self) -> OfRow {
        self.of.clone()
    }
    /// Is the row as the act left it? While its draft is not open (a discarded draft that Undo
    /// discard brings back, a removed group) the act waits, hidden, until its draft is back or
    /// gone (`end_dead_rows`).
    fn stands(&self, page: &Encounters) -> Result<(), Refusal> {
        let key = self.of.draft;
        let stands = match &self.did {
            RowDid::Roster { .. } => page
                .draft
                .as_ref()
                .filter(|draft| draft.results_key.id() == key)
                .is_none_or(|draft| self.did.holds(draft)),
            RowDid::Member { item, .. } => page
                .group_drafts()
                .find(|group| group.results_key() == key)
                .is_none_or(|group| item.stands(group.members())),
            RowDid::Group { did, .. } => match did {
                GroupDid::Copied(untouched) => untouched.strong_count() > 0,
                GroupDid::Moved { watch, .. } => watch.alive(),
                GroupDid::Removed { .. } => true,
            },
        };
        stands.then_some(()).ok_or_else(|| self.refusal())
    }
    fn put_back(&self, page: &mut Encounters) -> Result<(), Refusal> {
        let key = self.of.draft;
        if let RowDid::Member { item, .. } = &self.did {
            let group = page
                .group_drafts_mut()
                .find(|group| group.results_key() == key);
            group.ok_or_else(|| self.refusal())?.put_back(item);
        } else {
            let draft = page
                .draft
                .as_mut()
                .filter(|draft| draft.results_key.id() == key);
            draft.ok_or_else(|| self.refusal())?.put_back(&self.did);
        }
        Ok(())
    }
}

impl RowAct {
    /// `Nothing was put back. That row changed since.`: its Undo would lose the newer words.
    fn refusal(&self) -> Refusal {
        let limit = match self.did {
            RowDid::Group { .. } => Limit::GroupChanged,
            _ => Limit::RowChanged,
        };
        Refusal::at_limit(FailedAct::NothingPutBack, limit)
    }
}

impl Draft {
    /// Undo one of this draft's acts, from the data its store holds with its ticket: its rows or
    /// its group come back, and its other edits stay. It runs only while the act stands.
    pub(super) fn put_back(&mut self, did: &RowDid) {
        match did {
            RowDid::Roster { items, sides, .. } => {
                // Undo of the Add that introduced a side may have removed it.
                for (key, value) in sides {
                    let side = self.setup.sides.entry(key.clone());
                    side.or_insert_with(|| value.clone());
                }
                for item in items {
                    item.put_back(&mut self.setup.roster);
                }
                let added: Vec<_> = items
                    .iter()
                    .filter(|item| matches!(item.how, How::Add))
                    .map(|item| &item.after)
                    .collect();
                if !added.is_empty() {
                    self.drop_added_sides(&added);
                }
            }
            RowDid::Group { key, did, .. } => match did {
                GroupDid::Copied(_) => {
                    if let Some(at) = self.groups.iter().position(|g| g.results_key() == *key) {
                        let group = self.groups.remove(at);
                        self.add_to.take_if(|path| path.as_str() == group.path());
                        self.focus_group
                            .take_if(|path| path.as_str() == group.path());
                    }
                }
                GroupDid::Removed { index, group } => self.undo_removed_group(*index, group),
                GroupDid::Moved { from, .. } => {
                    if let Some(group) = self.groups.iter_mut().find(|g| g.results_key() == *key) {
                        group.set_owner(from.clone());
                    }
                }
            },
            RowDid::Member { .. } => {}
        }
    }

    /// A side that the Undo of an Add leaves unused goes with it, unless the DM named it.
    fn drop_added_sides(&mut self, rows: &[&Slot]) {
        self.added_sides.retain(|key, value| {
            if self.setup.sides.get(key) != Some(value) {
                return false;
            }
            let uses = |row: &Slot| key.as_str().is_some_and(|side| row.uses_side(side));
            if self.setup.roster.iter().any(uses)
                || (!rows.iter().any(|row| uses(row)) && key.as_str().is_some_and(sides::custom))
            {
                return true;
            }
            self.setup.sides.remove(key);
            false
        });
    }
}

impl Encounters {
    pub(super) fn rows(&mut self) -> &mut Undos<RowAct> {
        &mut self.rows
    }

    /// Every group draft that is open: the group editor's and the encounter's own.
    fn group_drafts(&self) -> impl Iterator<Item = &GroupDraft> {
        let owned = self.draft.iter().flat_map(|draft| &draft.groups);
        self.group_draft.iter().chain(owned)
    }

    fn group_drafts_mut(&mut self) -> impl Iterator<Item = &mut GroupDraft> {
        let owned = self.draft.iter_mut().flat_map(|draft| &mut draft.groups);
        self.group_draft.iter_mut().chain(owned)
    }

    /// Move each open draft's new acts into the store, with their data (the order is issued now,
    /// in the frame of the act), then end those that no longer stand. A Save ends its draft's
    /// acts from before it. A frame with no act and no Save reads no row. A discarded draft's
    /// acts stay in the store, hidden (its `results_key` is not the clean draft's), and show
    /// again with Undo discard (review of PR 339).
    pub(super) fn record_rows(&mut self) {
        let Some(root) = self.active.as_ref().map(|active| active.path.clone()) else {
            return;
        };
        let mut drafts = Vec::new();
        if let Some(draft) = self.draft.as_mut() {
            let (saved, new) = (
                std::mem::take(&mut draft.results_ended),
                draft.take_new_results(),
            );
            if saved || !new.is_empty() {
                let rows = draft.setup.roster.iter().map(|row| row.id().to_owned());
                let (key, watch) = (draft.results_key.id(), draft.results_key.watch());
                drafts.push((key, watch, saved, new, rows.collect::<Vec<_>>()));
            }
        }
        let owned = self.draft.iter_mut().flat_map(|draft| &mut draft.groups);
        for group in self.group_draft.iter_mut().chain(owned) {
            let (saved, new) = (
                std::mem::take(&mut group.results_ended),
                group.take_member_new(),
            );
            if saved || !new.is_empty() {
                let rows = group
                    .members()
                    .iter()
                    .map(|row| row.id().to_owned())
                    .collect();
                let (key, watch) = (group.results_key(), group.results_watch());
                drafts.push((key, watch, saved, new, rows));
            }
        }
        if drafts.is_empty() {
            return;
        }
        for (draft, watch, saved, new, ids) in drafts {
            if saved {
                self.rows.end_where(|act| act.of.draft == draft);
            }
            if !new.is_empty() {
                undo::answered(self, Self::rows, |act| act.of.draft == draft);
            }
            for mut did in new {
                let older = self.rows.newest_first(&root).map(|shown| shown.value());
                let older = older.filter(|act| act.of.draft == draft);
                let older = older.filter_map(|act| act.did.removed());
                if let Some(place) = did.removed().map(|at| as_seen(&ids, at, older)) {
                    did.put_at(place);
                }
                let (root, row, watch) = (root.clone(), did.row(), watch.clone());
                self.rows.record(RowAct {
                    of: OfRow { root, draft, row },
                    watch,
                    did,
                });
            }
        }
        self.drafts_changed();
    }

    /// The acts of the drafts in `drafts` (each draft's key, with its group's name for a
    /// member's words) as footer lines. Two that read alike name their rows' places: `rows` holds
    /// each row's id, place and group.
    pub(super) fn row_lines<'f, 'd>(
        &self,
        messages: &mut design::outcome::Messages<'f, FooterPress>,
        frame: &'f design::outcome::PaneFrame,
        root: &std::path::Path,
        drafts: &std::collections::HashMap<Uuid, String>,
        rows: Vec<(&'d str, usize, Option<&'d GroupDraft>)>,
    ) {
        let acts: Vec<_> = self
            .rows
            .newest_first(root)
            .filter(|shown| drafts.contains_key(&shown.value().of.draft))
            .collect();
        let told = acts.iter().filter_map(|shown| shown.value().told_apart());
        let mut places = row_places(told, rows.iter().copied());
        for shown in acts {
            messages.kept(shown.outcome(frame, |act| {
                let mut place = places.remove(act.of.row.as_str());
                if place.is_some()
                    && let RowDid::Roster { items, .. } = &act.did
                    && items.len() > 1
                {
                    let ours = |id: &&str| items.iter().any(|item| item.after.key == *id);
                    let at: Vec<_> = rows
                        .iter()
                        .filter(|(id, ..)| ours(id))
                        .map(|(_, at, _)| (at + 1).to_string())
                        .collect();
                    place = Some(format!("rows {}", at.join(", ")));
                }
                act.outcome(place, &drafts[&act.of.draft])
            }));
        }
    }

    /// The member acts of these group drafts as footer lines. With two groups, a member's place
    /// names its group.
    pub(super) fn member_lines<'f, 'd>(
        &self,
        messages: &mut design::outcome::Messages<'f, FooterPress>,
        frame: &'f design::outcome::PaneFrame,
        root: &std::path::Path,
        groups: impl Iterator<Item = &'d GroupDraft>,
    ) {
        let groups: Vec<_> = groups.collect();
        let named = groups.len() > 1;
        let rows = groups
            .iter()
            .flat_map(|&group| {
                let members = group.members().iter().enumerate();
                members.map(move |(at, member)| (member.id(), at, named.then_some(group)))
            })
            .collect();
        let drafts = groups
            .iter()
            .map(|group| (group.results_key(), group.name()))
            .collect();
        self.row_lines(messages, frame, root, &drafts, rows);
    }

    /// The Undo of the row act a footer press names by its ticket. A refusal stays on its line.
    pub(super) fn undo_row(&mut self, ticket: design::results::Ticket) {
        if let Some(root) = self.active.as_ref().map(|active| active.path.clone()) {
            undo::press(self, Self::rows, &ticket, root.as_path(), |_, _| Ok(()));
        }
        // An open form is keyed by place; the place may now hold another row or member.
        self.expanded = None;
    }

    /// The acts whose draft no longer exists end: each watches its draft's key (`results_key`),
    /// which every copy of the draft shares (the open draft, a discard that Undo discard
    /// restores, a group that a removed group's Undo holds). Then those that no longer stand
    /// end. It runs only after a key was dropped or a group changed (`poll`).
    pub(super) fn end_dead_rows(&mut self) {
        self.rows.end_where(|act| !act.watch.alive());
        self.drafts_changed();
    }

    /// A draft changed (an act on it, an edit of its fields, a group's revision): each row act
    /// and each discard that no longer stands ends.
    pub(super) fn drafts_changed(&mut self) {
        undo::changed(self, Self::rows);
        undo::changed(self, Self::discards);
    }
}
