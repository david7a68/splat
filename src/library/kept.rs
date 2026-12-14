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
//! Folder repairs have one result per root. Copies, creations and deletions have a result per file. For other kinds a new act
//! of that kind replaces the older result, whose order (and ticket) ends with it. Copies are
//! several per file, each owned by the file it linked and the path it copied. Made and deleted
//! entries are one per file (`keyed!`): a new act on that file replaces its result, and an act on
//! another file leaves it. The mark store spans campaigns. The reader checks the scope of each
//! separation. See `KeptMark::ENDS` and `forget_changed_undos`.
#![warn(deprecated)] // Its parent allows old message functions; this file does not.
use super::{DependencyUndo, FileId, IdentityUndo, LetGo, OwnerKey, Scope, SelectionUndo};
use crate::content_workspace::{ContentEdits, ManifestWrite};
use crate::design::{
    self,
    outcome::{KeptLine, KeptOutcome, PaneFrame, Sentence},
    results::{Ends, FileEvent, Kept, Ticket, result_scope},
};
use crate::persistence::Module;
use std::path::PathBuf;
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
    Removed,
    Heading,
    Vital,
    Copy,
    /// A new entry, a copy or a choice for the campaign, with its Undo (`MadeResult`).
    Made,
    /// A campaign entry that Delete entry took away, with its Undo (`DeletedEntry`).
    Deleted,
}

/// Whose a mark is: its kind, for a copy the file it linked (its package root and path) and the
/// path it copied, and for a made or deleted entry its file; the paths are absolute and complete.
#[derive(Clone, PartialEq, Eq, Debug, Hash)]
pub(super) struct KeptOwner {
    kind: KeptKind,
    copy: Option<(PathBuf, String, String)>,
    file: Option<PathBuf>,
}

impl KeptOwner {
    fn of(kind: KeptKind) -> Self {
        Self {
            kind,
            copy: None,
            file: None,
        }
    }

    fn file(kind: KeptKind, file: &std::path::Path) -> Self {
        Self {
            kind,
            copy: None,
            file: Some(file.to_path_buf()),
        }
    }

    fn copy(undo: &DependencyUndo) -> Self {
        Self {
            kind: KeptKind::Copy,
            copy: Some((
                undo.root.clone(),
                undo.path.clone(),
                undo.copied_path.clone(),
            )),
            file: None,
        }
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
/// A discarded draft: its file (owner and path) and the words Discard dropped.
pub(super) type DiscardedDraft = (OwnerKey, String, String);
/// Why the scope widened: the entry it shows, by name, and the scope it widened to. The notice
/// stands while the list keeps that scope and has no query (M-L0.4b).
pub(super) type ScopeWidened = (String, Scope);

/// What Create entry, Create copy or Choose for this campaign made, its result's words, its Undo
/// step and the campaign it was made in (it shows there). One per file it made (`Made::file`).
pub(super) struct MadeResult {
    pub made: crate::content_workspace::Made,
    pub words: Sentence,
    pub step: crate::design::outcome::UndoStep,
    /// The destination of Create entry, for the same path check on open and Undo.
    pub created: Option<(PathBuf, String)>,
}

impl MadeResult {
    pub fn check_path(&self) -> Result<(), String> {
        if let Some((root, path)) = &self.created {
            super::note_path(root, path)?;
        }
        Ok(())
    }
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
    pub owner: OwnerKey,
    pub root: PathBuf,
    pub edits: ContentEdits,
    pub words: Sentence,
}

impl FolderRepair {
    pub fn current(&self, campaigns: &super::Campaigns) -> bool {
        match self.owner {
            OwnerKey::Campaign(id) => campaigns.original_campaign(id, &self.root).is_ok(),
            OwnerKey::Package(id) => campaigns
                .modules()
                .iter()
                .any(|m| m.id == id && m.path == self.root),
            OwnerKey::Builtin => false,
        }
    }
}

fn repair_root(repair: &FolderRepair) -> &std::path::Path {
    &repair.root
}

/// The file a made result is about: its owner in the store.
fn made_file(result: &MadeResult) -> &std::path::Path {
    result.made.file().unwrap_or(std::path::Path::new(""))
}

/// The file a deleted result is about.
fn deleted_file(deleted: &DeletedEntry) -> &std::path::Path {
    &deleted.0
}

/// The Library's kept results, behind the one boundary that changes data and mark together.
#[derive(Default)]
pub(super) struct LibraryKept {
    marks: design::Results<KeptOwner, KeptMark>,
    scope_notice: Option<ScopeWidened>,
    unregistered: Option<Module>,
    package_use: Option<SelectionUndo>,
    manifest: Option<ManifestWrite>,
    identities: Vec<FolderRepair>,
    pub(super) separations: design::Results<
        splat_content_ui::file_act::SeparationOwner<()>,
        splat_content_ui::file_act::Separation<(), IdentityUndo>,
    >,
    discarded: Option<DiscardedDraft>,
    new_draft: Option<(Option<Uuid>, super::NewEntry)>,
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
                self.sweep_files(&FileEvent::written($act));
            )?
            self.$field = Some(value);
            self.marks.record(KeptMark(KeptOwner::of(KeptKind::$kind)));
        }

        pub(super) fn $take(&mut self) -> Option<$ty> {
            let value = self.$field.take();
            if value.is_some() {
                self.marks.owner_changed(&KeptOwner::of(KeptKind::$kind));
            }
            value
        }
    )*};
}

/// For each kind with one result per file: its list, its `set` (a result on the same file
/// replaces the older one, with its mark), its `take` (data out, mark ended), its
/// place by ticket and its footer line.
macro_rules! keyed {
    ($($kind:ident: $field:ident: $ty:ty, $key:ident, $arg:ident => $act:expr; $all:ident, $set:ident, $take:ident, $at:ident, $line:ident;)*) => {$(
        pub(super) fn $all(&self) -> &[$ty] {
            &self.$field
        }

        pub(super) fn $set(&mut self, value: $ty) {
            let $arg = &value;
            self.sweep_files(&FileEvent::written($act));
            let owner = KeptOwner::file(KeptKind::$kind, $key(&value));
            self.$field
                .retain(|old| KeptOwner::file(KeptKind::$kind, $key(old)) != owner);
            // `record` ends the older mark of the same owner.
            self.marks.record(KeptMark(owner));
            self.$field.push(value);
        }

        pub(super) fn $take(&mut self, at: usize) -> $ty {
            let value = self.$field.remove(at);
            self.marks
                .owner_changed(&KeptOwner::file(KeptKind::$kind, $key(&value)));
            value
        }

        /// The place of the result `ticket` names, while it stands.
        pub(super) fn $at(&self, ticket: &Ticket) -> Option<usize> {
            let owner = self.marks.get_by(ticket)?.value().0.clone();
            self.$field
                .iter()
                .position(|value| KeptOwner::file(KeptKind::$kind, $key(value)) == owner)
        }

        /// The typed footer line of `value`, made by `make`, or `None` when it has no mark.
        pub(super) fn $line<'f, A>(
            &self,
            frame: &'f PaneFrame,
            value: &$ty,
            make: impl FnOnce() -> KeptOutcome<A>,
        ) -> Option<KeptLine<'f, A>> {
            let shown = self
                .marks
                .get(&KeptOwner::file(KeptKind::$kind, $key(value)))?;
            Some(shown.outcome(frame, |_| make()))
        }
    )*};
}

impl LibraryKept {
    keyed! {
        Identities: identities: FolderRepair, repair_root, v => v.edits.act(); identities, set_identities, take_identities, identities_at, identities_line;
        Made: made: MadeResult, made_file, v => v.made.act(); made, set_made, take_made, made_at, made_line;
        Deleted: deleted: DeletedEntry, deleted_file, v => &v.1; deleted, set_deleted, take_deleted, deleted_at, deleted_line;
    }

    slot! {
        ScopeNotice: scope_notice: ScopeWidened => scope_notice, set_scope_notice, take_scope_notice;
        Unregistered: unregistered: Module => unregistered, set_unregistered, take_unregistered;
        PackageUse: package_use: SelectionUndo => package_use, set_package_use, take_package_use;
        Manifest: manifest: ManifestWrite, v => v.act() => manifest, set_manifest, take_manifest;
        NewDraft: new_draft: (Option<Uuid>, super::NewEntry) => new_draft, set_new_draft, take_new_draft;
        Discarded: discarded: DiscardedDraft => discarded, set_discarded, take_discarded;
        Removed: removed: LetGo => removed, set_removed, take_removed;
        Heading: heading: HeadingFix => heading, set_heading, take_heading;
        Vital: vital: StatFix => vital, set_vital, take_vital;
    }

    pub(super) fn set_identity(&mut self, note: Uuid, undo: IdentityUndo) {
        self.sweep_files(&FileEvent::written(undo.write.act()));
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
            let _ = self.take_removed();
            let _ = self.take_discarded();
        }
    }

    /// End the affected results before recording the new one.
    pub(super) fn sweep_files(&mut self, event: &FileEvent<'_>) {
        let reload = matches!(event, FileEvent::Reload);
        if reload {
            if self.manifest().is_some_and(ManifestWrite::path_changed) {
                self.take_manifest();
            }
            self.separations.end_unreachable(|result| {
                let undo = &result.data;
                !super::note_path_changed(&undo.root, &undo.previous.path)
            });
        }
        self.marks.sweep_slot(
            event,
            &KeptOwner::of(KeptKind::Manifest),
            &mut self.manifest,
            ManifestWrite::act,
        );
        self.marks.sweep_marked(
            event,
            &mut self.identities,
            |repair| KeptOwner::file(KeptKind::Identities, &repair.root),
            |repair| (!(reload && repair.edits.paths_changed())).then_some(repair.edits.act()),
        );
        self.separations.sweep_files(event);
        self.marks.sweep_marked(
            event,
            &mut self.made,
            |value| KeptOwner::file(KeptKind::Made, made_file(value)),
            |value| {
                if reload
                    && value
                        .created
                        .as_ref()
                        .is_some_and(|(root, path)| super::note_path_changed(root, path))
                {
                    return None;
                }
                Some(value.made.act())
            },
        );
        self.marks.sweep_marked(
            event,
            &mut self.deleted,
            |value| KeptOwner::file(KeptKind::Deleted, deleted_file(value)),
            |value| Some(&value.1),
        );
        self.marks
            .sweep_marked(event, &mut self.copies, KeptOwner::copy, |copy| {
                if reload
                    && [&copy.copied_path, &copy.path]
                        .into_iter()
                        .any(|path| super::note_path_changed(&copy.root, path))
                {
                    return None;
                }
                Some(copy.made.act())
            });
    }

    /// The copies, oldest first.
    pub(super) fn copies(&self) -> &[DependencyUndo] {
        &self.copies
    }

    /// A new copy, the newest result: its own mark.
    pub(super) fn push_copy(&mut self, undo: DependencyUndo) {
        self.sweep_files(&FileEvent::written(undo.made.act()));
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
        self.marks.get_by(ticket).map(|shown| shown.value().0.kind)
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
        let shown = self.marks.get(&KeptOwner::of(kind))?;
        let outcome = make()?;
        Some(shown.outcome(frame, |_| outcome))
    }

    /// The typed footer line of one copy, made by `make`, or `None` when it has no mark.
    pub(super) fn copy_outcome<'f, A>(
        &self,
        frame: &'f PaneFrame,
        undo: &DependencyUndo,
        make: impl FnOnce() -> KeptOutcome<A>,
    ) -> Option<KeptLine<'f, A>> {
        let shown = self.marks.get(&KeptOwner::copy(undo))?;
        Some(shown.outcome(frame, |_| make()))
    }

    pub(super) fn made_for(&self, ticket: &Ticket, path: &std::path::Path) -> bool {
        self.marks.get_by(ticket).is_some_and(|shown| {
            let owner = &shown.value().0;
            owner.kind == KeptKind::Made && owner.file.as_deref() == Some(path)
        })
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
            .find(|shown| shown.value().0.kind == kind)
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
            .map(|shown| shown.value().0.kind)
            .collect()
    }

    /// The order the mark of `kind` holds, for the tests of `set` and replacement.
    #[cfg(test)]
    pub(super) fn order_of(&self, kind: KeptKind) -> Option<design::ResultOrder> {
        self.marks
            .newest_first(&())
            .find(|shown| shown.value().0.kind == kind)
            .map(|shown| shown.order_for_caller_test())
    }

    /// How many marks the store holds, for the tests that no mark outlives its data.
    #[cfg(feature = "test-support")]
    pub(super) fn marks(&self) -> usize {
        self.marks.newest_first(&()).count() + self.separations.newest_first(&()).count()
    }
}
