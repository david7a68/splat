//! The Library's kept results (M-L0.4a, ruling M14): one mark store and the data it marks.
//!
//! Each kept result (an Undo of a write, a discarded draft, a notice that stays) has its data
//! here and its mark in one [`design::Results`] store. The store gives the result its footer
//! order when its act is done, and its ticket in a typed footer (PR 4b). The data and the mark
//! change together: the fields are private to this module, so a writer can only `set` a result
//! (data and mark in one call) or `take` it (data out, mark ended). No writer can store data
//! without its mark, and no mark outlives its data.
//!
//! Separations keep their own tickets and data together in Results.
//! Folder repairs have one result per owner and root. Copies, creations, deletions and
//! discarded drafts have a result per file. For other kinds a new act
//! of that kind replaces the older result, whose order (and ticket) ends with it. Copies are
//! several per file, each owned by the file it linked and the path it copied. Made and deleted
//! entries are one per file (`keyed!`): a new act on that file replaces its result, and an act on
//! another file leaves it. The mark store spans campaigns. The reader checks the scope of each
//! separation. See `KeptMark::ENDS` and `forget_changed_undos`.
#![warn(deprecated)] // Its parent allows old message functions; this file does not.
use super::{DependencyUndo, FileId, IdentityUndo, LetGo, Loaded, Note, Scope, SelectionUndo};
use crate::content_workspace::{ContentEdits, ManifestWrite, RepairKey, ResultScope};
use crate::design::{
    self,
    outcome::{KeptLine, KeptOutcome, PaneFrame, Sentence},
    results::{Ends, FileEvent, FooterIndex, Kept, Position, Ticket, result_scope},
};
use crate::persistence::Module;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// Which kept result a mark is.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum KeptKind {
    ScopeNotice,
    Unregistered,
    PackageUse,
    Manifest,
    Identities,
    Discarded,
    NewDraft,
    PackageDraft,
    Removed,
    Heading,
    Vital,
    Copy,
    /// A new entry, a copy or a choice for the campaign, with its Undo (`MadeResult`).
    Made,
    /// A campaign entry that Delete entry took away, with its Undo (`DeletedEntry`).
    Deleted,
}

#[derive(Clone, PartialEq, Eq, Debug, Hash)]
pub(super) enum KeptOwner {
    Slot(KeptKind),
    Discarded(FileId),
    Copy(PathBuf, String, String),
    Made(PathBuf),
    Deleted(PathBuf),
    Repair(RepairKey),
}

impl KeptOwner {
    fn kind(&self) -> KeptKind {
        match self {
            Self::Slot(kind) => *kind,
            Self::Discarded(_) => KeptKind::Discarded,
            Self::Copy(..) => KeptKind::Copy,
            Self::Made(_) => KeptKind::Made,
            Self::Deleted(_) => KeptKind::Deleted,
            Self::Repair(_) => KeptKind::Identities,
        }
    }

    fn copy(undo: &DependencyUndo) -> Self {
        Self::Copy(
            undo.root.clone(),
            undo.path.clone(),
            undo.copied_path.clone(),
        )
    }
}

result_scope!(KeptOwner, ());

/// A kept result's mark: its owner, for its footer order (and its ticket in a typed footer).
pub(super) struct KeptMark(KeptOwner);

impl Kept for KeptMark {
    type Owner = KeptOwner;
    // Its data was taken or replaced (`take_*`, a newer `set_*`): the mark goes with it.
    // A reload keeps the mark; the kind's own check takes the data (`forget_changed_undos`).
    // Its press is its Undo (a scope notice has none and is never pressed).
    const ENDS: Ends = Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> KeptOwner {
        self.0.clone()
    }
}

/// A heading fix: its file, the draft before and the draft the fix wrote.
pub(super) type HeadingFix = (FileId, String, crate::design::memo::Revised<String>);
/// A stat fix: its file, the draft before, the draft the fix wrote and its result's words.
pub(super) type StatFix = (
    FileId,
    String,
    crate::design::memo::Revised<String>,
    Sentence,
);
/// Keep the saved version too. A refresh can arrive while the catalogue is loading.
struct DiscardedDraft {
    root: Option<PathBuf>,
    saved: splat::content::SharedText,
    words: String,
}
/// Why the scope widened: the entry it shows, by name, and the scope it widened to. The notice
/// stands while the list keeps that scope and has no query (M-L0.4b).
pub(super) type ScopeWidened = (String, Scope);

/// What Create entry, Create copy or Choose for this campaign made, its result's words, its Undo
/// step and the campaign it was made in (it shows there). One per file it made (`Made::file`).
pub(super) struct MadeResult {
    pub made: crate::content_workspace::Made,
    pub words: Sentence,
    pub step: crate::design::outcome::UndoStep,
}

/// A file Delete entry took away: its path, the exact bytes it held, its result's words, the
/// entry's name, the campaign that owned it (it shows there) and its file in the Library (Undo
/// opens it again). Its Undo puts the bytes back while no file has taken the path. One per path.
pub(super) type DeletedEntry = (
    PathBuf,
    splat_campaign::file_batch::FileAct,
    Sentence,
    String,
    crate::content_workspace::EntryScope,
    FileId,
);

pub(super) struct FolderRepair {
    pub key: RepairKey,
    pub edits: ContentEdits,
    pub words: Sentence,
}

fn repair_key(repair: &FolderRepair) -> KeptOwner {
    KeptOwner::Repair(repair.key.clone())
}

fn made_key(result: &MadeResult) -> KeptOwner {
    KeptOwner::Made(
        result
            .made
            .file()
            .unwrap_or(std::path::Path::new(""))
            .to_owned(),
    )
}

fn deleted_key(deleted: &DeletedEntry) -> KeptOwner {
    KeptOwner::Deleted(deleted.0.clone())
}

#[derive(Clone, Copy)]
pub(super) enum FileRow {
    Made(usize),
    Deleted(usize),
    Repair(usize),
}

type FileIndex = FooterIndex<(ResultScope, bool, Option<PathBuf>), Vec<(Position, FileRow)>>;
type Copies = HashMap<(PathBuf, String), Vec<(Position, usize)>>;

/// The Library's kept results, behind the one boundary that changes data and mark together.
#[derive(Default)]
pub(super) struct LibraryKept {
    marks: design::Results<KeptOwner, KeptMark>,
    slots: FooterIndex<(), HashMap<KeptOwner, Position>>,
    files: FileIndex,
    linked: FooterIndex<(), Copies>,
    pub(super) names: splat_content_ui::file_act::SeparationIndex<ResultScope>,
    pub(super) link_edits: design::Results<super::LinkOwner, super::LinkResult>,
    scope_notice: Option<ScopeWidened>,
    unregistered: Option<(Module, String)>,
    package_use: Option<SelectionUndo>,
    manifest: Option<ManifestWrite>,
    identities: Vec<FolderRepair>,
    pub(super) separations: design::Results<
        splat_content_ui::file_act::SeparationOwner<()>,
        splat_content_ui::file_act::Separation<(), IdentityUndo>,
    >,
    discarded: HashMap<FileId, DiscardedDraft>,
    new_draft: Option<(Option<Uuid>, super::NewEntry)>,
    package_draft: Option<(Option<Uuid>, super::NewPackage)>,
    removed: Option<LetGo>,
    heading: Option<HeadingFix>,
    vital: Option<StatFix>,
    made: Vec<MadeResult>,
    deleted: Vec<DeletedEntry>,
    copies: Vec<DependencyUndo>,
}

/// For each one-result kind: its read, its `set` (data and mark in one call: the newest order)
/// and its `take` (data out, mark ended).
macro_rules! slot {
    ($($kind:ident: $field:ident: $ty:ty $(, $arg:ident => $act:expr)? => $get:ident, $set:ident, $take:ident;)*) => {$(
        pub(super) fn $get(&self) -> Option<&$ty> {
            self.$field.as_ref()
        }

        pub(super) fn $set(&mut self, value: $ty) {
            $(
                let $arg = &value;
                self.files_changed(&FileEvent::written($act));
            )?
            self.$field = Some(value);
            self.marks.record(KeptMark(KeptOwner::Slot(KeptKind::$kind)));
        }

        pub(super) fn $take(&mut self) -> Option<$ty> {
            let value = self.$field.take();
            if value.is_some() {
                self.marks.owner_changed(&KeptOwner::Slot(KeptKind::$kind));
            }
            value
        }
    )*};
}

/// For each kind with one result per key: its list, its `set` (a result on the same key
/// replaces the older one, with its mark), its `take` (data out, mark ended), its
/// place by ticket.
macro_rules! keyed {
    ($($field:ident: $ty:ty, $key:ident, $arg:ident => $act:expr; $all:ident, $set:ident, $take:ident, $at:ident;)*) => {$(
        pub(super) fn $all(&self) -> &[$ty] {
            &self.$field
        }

        pub(super) fn $set(&mut self, value: $ty) {
            let $arg = &value;
            self.files_changed(&FileEvent::written($act));
            let owner = $key(&value);
            self.$field.retain(|old| $key(old) != owner);
            // `record` ends the older mark of the same owner.
            self.marks.record(KeptMark(owner));
            self.$field.push(value);
        }

        pub(super) fn $take(&mut self, at: usize) -> $ty {
            let value = self.$field.remove(at);
            self.marks.owner_changed(&$key(&value));
            value
        }

        /// The place of the result `ticket` names, while it stands.
        pub(super) fn $at(&self, ticket: &Ticket) -> Option<usize> {
            let owner = self.marks.get_by(ticket)?.value().0.clone();
            self.$field
                .iter()
                .position(|value| $key(value) == owner)
        }
    )*};
}

impl LibraryKept {
    keyed! {
        identities: FolderRepair, repair_key, v => v.edits.act(); identities, set_identities, take_identities, identities_at;
        made: MadeResult, made_key, v => v.made.act(); made, set_made, take_made, made_at;
        deleted: DeletedEntry, deleted_key, v => &v.1; deleted, set_deleted, take_deleted, deleted_at;
    }

    slot! {
        ScopeNotice: scope_notice: ScopeWidened => scope_notice, set_scope_notice, take_scope_notice;
        Unregistered: unregistered: (Module, String) => removal, set_removal, take_unregistered;
        PackageUse: package_use: SelectionUndo => package_use, set_package_use, take_package_use;
        Manifest: manifest: ManifestWrite, v => v.act() => manifest, set_manifest, take_manifest;
        NewDraft: new_draft: (Option<Uuid>, super::NewEntry) => new_draft, set_new_draft, take_new_draft;
        PackageDraft: package_draft: (Option<Uuid>, super::NewPackage) => package_draft, set_package_draft, take_package_draft;
        Removed: removed: LetGo => removed, set_removed, take_removed;
        Heading: heading: HeadingFix => heading, set_heading, take_heading;
        Vital: vital: StatFix => vital, set_vital, take_vital;
    }

    pub(super) fn unregistered(&self) -> Option<&Module> {
        self.removal().map(|(module, _)| module)
    }

    #[cfg(test)]
    pub(super) fn set_unregistered(&mut self, module: Module) {
        let label = module.name.clone();
        self.set_removal((module, label));
    }

    pub(super) fn set_discarded(&mut self, note: &Note, words: String) {
        let file = Loaded::file_key(note);
        self.discarded.insert(
            file.clone(),
            DiscardedDraft {
                root: note.owner.root().map(Path::to_owned),
                saved: (*note.text).clone(),
                words,
            },
        );
        self.marks.record(KeptMark(KeptOwner::Discarded(file)));
    }

    pub(super) fn discarded(&self, note: &Note) -> Option<&str> {
        let draft = self.discarded.get(&Loaded::file_key(note))?;
        (draft.root.as_deref() == note.owner.root()).then_some(draft.words.as_str())
    }

    pub(super) fn take_discarded(&mut self, file: FileId) -> Option<String> {
        let draft = self.discarded.remove(&file)?;
        self.marks.owner_changed(&KeptOwner::Discarded(file));
        Some(draft.words)
    }

    pub(super) fn undo_discard(&mut self, ticket: &Ticket, note: &Note) -> Option<String> {
        let file = Loaded::file_key(note);
        if self.marks.get_by(ticket)?.value().0 != KeptOwner::Discarded(file.clone()) {
            return None;
        }
        self.discarded(note)?;
        self.take_discarded(file)
    }

    /// A removed file has one paired draft. Ending it leaves other files' drafts intact.
    pub(super) fn end_removed(&mut self) {
        if let Some(removed) = self.take_removed() {
            self.take_discarded(Loaded::file_key(&removed.note));
        }
    }

    /// End only the results whose files changed. An unreadable file proves no change.
    pub(super) fn refresh_discards(&mut self, folder: Option<&Path>) {
        let removed = self.removed().map(|gone| Loaded::file_key(&gone.note));
        let before = self.discarded.len();
        self.discarded.retain(|file, draft| {
            let Some(root) = draft.root.as_deref() else {
                return true;
            };
            if folder.is_some_and(|folder| folder != root) {
                return true;
            }
            let expected = (removed.as_ref() != Some(file)).then_some(draft.saved.as_str());
            super::read_disk(root, &file.1).map_or(true, |text| text.as_deref() == expected)
        });
        if self.discarded.len() != before {
            if removed.is_some_and(|file| !self.discarded.contains_key(&file)) {
                self.take_removed();
            }
            self.marks.end_unreachable(|mark| match &mark.0 {
                KeptOwner::Discarded(file) => self.discarded.contains_key(file),
                _ => true,
            });
        }
    }

    pub(super) fn set_identity(&mut self, note: Uuid, undo: IdentityUndo) {
        self.files_changed(&FileEvent::written(undo.write.act()));
        self.separations
            .record(splat_content_ui::file_act::Separation::new((), note, undo));
    }

    /// The open campaign, as the app gives it each frame: Remove's record keeps the first one it
    /// sees (its `used` flag and catalogue are that campaign's). At a switch to another, Remove's
    /// Undo ends with the draft it keeps. The one change of a kept payload in place: no caller
    /// gets a mutable payload, so none can swap one result's data under another's mark.
    pub(super) fn note_removed_campaign(&mut self, campaign: Option<Uuid>) {
        let Some(gone) = self.removed.as_mut() else {
            return;
        };
        if *gone.campaign.get_or_insert(campaign) != campaign {
            self.end_removed();
        }
    }

    /// End the affected results before recording the new one.
    pub(super) fn files_changed(&mut self, event: &FileEvent<'_>) {
        let reload = matches!(event, FileEvent::Reload);
        if reload {
            self.refresh_discards(None);
            if self.manifest().is_some_and(ManifestWrite::path_changed) {
                self.take_manifest();
            }
            self.separations.end_unreachable(|result| {
                let undo = &result.data;
                !super::note_path_changed(&undo.key.root, &undo.previous.path)
            });
        }
        self.marks.end_if(
            &KeptOwner::Slot(KeptKind::Manifest),
            &mut self.manifest,
            |write| event.ends(write.act()),
        );
        self.separations.files_changed(event, |value| value.act());
        self.link_edits
            .disk_changed(|result| result.edits.check(event));

        // A folder can disappear all at once. Remove all affected marks in one pass.
        let mut ended = std::collections::HashSet::new();
        self.identities.retain(|repair| {
            if (reload && repair.edits.paths_changed()) || event.ends(repair.edits.act()) {
                ended.insert(repair_key(repair));
                return false;
            }
            true
        });
        self.made.retain(|value| {
            if (reload && value.made.paths_changed()) || event.ends(value.made.act()) {
                ended.insert(made_key(value));
                return false;
            }
            true
        });
        self.deleted.retain(|value| {
            if event.ends(&value.1) {
                ended.insert(deleted_key(value));
                return false;
            }
            true
        });
        self.copies.retain(|copy| {
            let moved = reload
                && [&copy.copied_path, &copy.path]
                    .into_iter()
                    .any(|path| super::note_path_changed(&copy.root, path));
            if moved || event.ends(copy.made.act()) {
                ended.insert(KeptOwner::copy(copy));
                return false;
            }
            true
        });
        if !ended.is_empty() {
            self.marks.end_unreachable(|mark| !ended.contains(&mark.0));
        }
    }

    /// The copies, oldest first.
    pub(super) fn copies(&self) -> &[DependencyUndo] {
        &self.copies
    }

    /// A new copy, the newest result: its own mark.
    pub(super) fn push_copy(&mut self, undo: DependencyUndo) {
        self.files_changed(&FileEvent::written(undo.made.act()));
        self.marks.record(KeptMark(KeptOwner::copy(&undo)));
        self.copies.push(undo);
    }

    /// The copy at `at` leaves (its Undo worked), with its mark.
    pub(super) fn remove_copy(&mut self, at: usize) -> DependencyUndo {
        let undo = self.copies.remove(at);
        self.marks.owner_changed(&KeptOwner::copy(&undo));
        undo
    }

    /// The kind of the result `ticket` names, while that result stands: a press on its line acts
    /// on it, in the frame of the press. A result replaced (a newer act of its kind) or ended
    /// since its line was drawn has another order, or none: `None`, and nothing is done.
    pub(super) fn kind_by(&self, ticket: &Ticket) -> Option<KeptKind> {
        self.marks
            .get_by(ticket)
            .map(|shown| shown.value().0.kind())
    }

    /// The typed footer line of the one-result kind `kind`, made by `make` from its data (with
    /// the order its act issued, and its ticket), or `None` when it has no mark or `make` none.
    /// `make` runs only when it has one.
    pub(super) fn outcome<'f, A>(
        &self,
        frame: &'f PaneFrame,
        kind: KeptKind,
        make: impl FnOnce() -> Option<KeptOutcome<A>>,
    ) -> Option<KeptLine<'f, A>> {
        self.outcome_for(frame, &KeptOwner::Slot(kind), make)
    }

    pub(super) fn outcome_for<'f, A>(
        &self,
        frame: &'f PaneFrame,
        owner: &KeptOwner,
        make: impl FnOnce() -> Option<KeptOutcome<A>>,
    ) -> Option<KeptLine<'f, A>> {
        let slots = self.slots.get(self.marks.revision(), (), || {
            self.marks
                .positions(&())
                .filter_map(|(at, shown)| match &shown.value().0 {
                    owner @ (KeptOwner::Slot(_) | KeptOwner::Discarded(_)) => {
                        Some((owner.clone(), at))
                    }
                    _ => None,
                })
                .collect()
        });
        let shown = self.marks.at_position(*slots.get(owner)?)?;
        let outcome = make()?;
        Some(shown.outcome(frame, |_| outcome))
    }

    /// Join marks and payloads once. Walking the marks last keeps all kinds
    /// in ticket order, even when the page changes campaign or opens a modal.
    pub(super) fn file_lines<'f, A>(
        &self,
        frame: &'f PaneFrame,
        campaigns: &super::Campaigns,
        scope: &ResultScope,
        identities: bool,
        dialog: Option<&Path>,
        mut make: impl FnMut(FileRow) -> KeptOutcome<A>,
    ) -> Vec<KeptLine<'f, A>> {
        let key = (scope.clone(), identities, dialog.map(Path::to_owned));
        let rows = self.files.get(self.marks.revision(), key, || {
            let mut entries = HashMap::new();
            for (at, result) in self.made.iter().enumerate() {
                if result.made.scope().current_in(scope)
                    && dialog.is_none_or(|path| result.made.file() != Some(path))
                {
                    entries.insert(made_key(result), FileRow::Made(at));
                }
            }
            for (at, deleted) in self.deleted.iter().enumerate() {
                if deleted.4.current_in(scope) {
                    entries.insert(deleted_key(deleted), FileRow::Deleted(at));
                }
            }
            if identities {
                for (at, repair) in self.identities.iter().enumerate() {
                    if repair.key.current_in(campaigns, scope) {
                        entries.insert(repair_key(repair), FileRow::Repair(at));
                    }
                }
            }
            self.marks
                .positions(&())
                .filter_map(|(at, shown)| Some((at, *entries.get(&shown.value().0)?)))
                .collect()
        });
        frame
            .visible(&rows)
            .iter()
            .filter_map(|&(at, row)| {
                Some(self.marks.at_position(at)?.outcome(frame, |_| make(row)))
            })
            .collect()
    }

    pub(super) fn copy_lines<'f, A>(
        &self,
        frame: &'f PaneFrame,
        root: &Path,
        path: &str,
        mut make: impl FnMut(&DependencyUndo) -> KeptOutcome<A>,
    ) -> Vec<KeptLine<'f, A>> {
        let linked = self.linked.get(self.marks.revision(), (), || {
            let mut linked = Copies::new();
            let copies: HashMap<_, _> = self
                .copies
                .iter()
                .enumerate()
                .map(|(at, copy)| (KeptOwner::copy(copy), at))
                .collect();
            for (at, shown) in self.marks.positions(&()) {
                if let Some(&i) = copies.get(&shown.value().0) {
                    let copy = &self.copies[i];
                    linked
                        .entry((copy.root.clone(), copy.path.clone()))
                        .or_default()
                        .push((at, i));
                }
            }
            linked
        });
        let Some(rows) = linked.get(&(root.to_owned(), path.to_owned())) else {
            return Vec::new();
        };
        frame
            .visible(rows)
            .iter()
            .filter_map(|&(at, i)| {
                Some(
                    self.marks
                        .at_position(at)?
                        .outcome(frame, |_| make(&self.copies[i])),
                )
            })
            .collect()
    }

    /// The place in `copies` of the copy `ticket` names, while it stands.
    pub(super) fn copy_at(&self, ticket: &Ticket) -> Option<usize> {
        let owner = self.marks.get_by(ticket)?.value().0.clone();
        self.copies
            .iter()
            .position(|undo| KeptOwner::copy(undo) == owner)
    }

    /// The ticket of the result of `kind`, for the tests of a press by ticket.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn ticket_of(&self, kind: KeptKind) -> Option<Ticket> {
        self.marks
            .newest_first(&())
            .find(|shown| shown.value().0.kind() == kind)
            .map(|shown| shown.ticket_for_caller_test())
    }

    /// The ticket of one copy's result, for the tests of a press by ticket.
    #[cfg(test)]
    pub(super) fn copy_ticket_for_test(&self, undo: &DependencyUndo) -> Option<Ticket> {
        self.marks
            .get(&KeptOwner::copy(undo))
            .map(|shown| shown.ticket_for_caller_test())
    }

    /// The order each mark's act issued, newest first, for the tests of the footer order.
    #[cfg(test)]
    pub(super) fn kinds_newest_first(&self) -> Vec<KeptKind> {
        self.marks
            .newest_first(&())
            .map(|shown| shown.value().0.kind())
            .collect()
    }

    /// The order the mark of `kind` holds, for the tests of `set` and replacement.
    #[cfg(test)]
    pub(super) fn order_of(&self, kind: KeptKind) -> Option<design::ResultOrder> {
        self.marks
            .newest_first(&())
            .find(|shown| shown.value().0.kind() == kind)
            .map(|shown| shown.order_for_caller_test())
    }

    /// How many marks the store holds, for the tests that no mark outlives its data.
    #[cfg(feature = "test-support")]
    pub(super) fn marks(&self) -> usize {
        self.marks.newest_first(&()).count() + self.separations.newest_first(&()).count()
    }
}

#[test]
fn folded_file_results_only_build_the_newest() {
    use crate::design::{
        outcome::{UndoStep, Verb},
        results::projection_work,
    };
    use splat_campaign::file_batch::{Action, Change, FileAct};
    let folder = tempfile::tempdir().unwrap();
    let campaigns = super::Campaigns::default();
    let mut library = super::Library::default();
    let draw = |library: &super::Library, open| {
        let frame = PaneFrame::footer(open);
        let before = projection_work();
        let lines = library.empty_reader_footer(&frame, &campaigns);
        let after = projection_work();
        (
            after.looked - before.looked,
            after.outcomes - before.outcomes,
            frame.folded(),
            lines,
        )
    };
    for i in 1..=1000 {
        let name = format!("Note {i}");
        let path = folder.path().join(format!("{name}.md"));
        let act = FileAct::write_with(
            vec![Change {
                path,
                before: None,
                after: name.clone(),
            }],
            |_| Action::Write,
        )
        .unwrap();
        library.kept.set_made(MadeResult {
            made: crate::content_workspace::Made::new(act, folder.path(), &campaigns),
            words: crate::sentence!("Made {}.", name),
            step: UndoStep::of(Verb::Add, name),
        });
        if i == 1 || i == 1000 {
            let (cold, built, _, _) = draw(&library, false);
            let (idle, again, hidden, lines) = draw(&library, false);
            let (_, expanded, _, all) = draw(&library, true);
            let (_, closed, _, _) = draw(&library, false);
            assert!(
                cold <= 2 * i && idle == 0,
                "mark visits at {i}: {cold}, {idle}"
            );
            assert_eq!(
                (built, again, expanded, closed),
                (1, 1, i, 1),
                "outcomes before sorting"
            );
            assert_eq!(
                (
                    hidden,
                    lines.len(),
                    all.len(),
                    lines[0].ticket_order(),
                    all.last().unwrap().words.as_str()
                ),
                (i - 1, 1, i, all[0].ticket_order(), "Made Note 1."),
                "the folded count and open ticket order"
            );
        }
    }
}
