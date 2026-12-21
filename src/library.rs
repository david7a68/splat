//! The Library page and its authoring state.
use crate::state_context::StateContext;
#[path = "library/kept.rs"]
mod kept;
#[path = "library/model.rs"]
pub mod model;
#[path = "library/recovery.rs"]
mod recovery;
use crate::{
    campaigns::Campaigns,
    content_workspace::CampaignDocument,
    design::{
        self, Tone, colors, icons,
        outcome::{
            Choice, FaultMessage, FaultStatus, KeptOutcome, MessageChoice, Messages, Notice, Offer,
            PaneFrame, Press, Said, Sentence, UndoStep, Verb,
        },
        results::{ByTicket, Ticket},
    },
    persistence::{Campaign, Module},
    world::file_fault::FileFault,
};
use kept::{KeptKind, LibraryKept};
use presentation::Section;
pub use recovery::WaitingSource;
use splat::content::{self, Entry, creature_filter::Filter};
pub use splat_content_ui::library::*;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc,
};
use uuid::Uuid;

#[derive(Default)]
pub struct ContentChanges {
    pub folders: std::collections::BTreeSet<PathBuf>,
    pub lookup: crate::lookup::Changed,
}

impl ContentChanges {
    fn reload(&mut self, folder: Option<PathBuf>) {
        self.folders.extend(folder);
        self.lookup = crate::lookup::Changed::Everything;
    }

    fn saved(&mut self, root: PathBuf, note: &Note) {
        self.folders.insert(root);
        self.lookup
            .add(crate::lookup::Changed::file(note.owner.key(), &note.path));
    }
}

struct SelectionUndo {
    campaign: Campaign,
    before: Vec<crate::content_workspace::PackageSelection>,
    after: Vec<crate::content_workspace::PackageSelection>,
}

struct DependencyUndo {
    root: PathBuf,
    path: String,
    made: crate::content_workspace::Made,
    copied_path: String,
    name: String,
    package: String,
}

struct IdentityUndo {
    key: crate::content_workspace::RepairKey,
    previous: Entry,
    write: splat_content_ui::file_act::WriteUndo,
}

impl splat_content_ui::file_act::Separated for IdentityUndo {
    fn write(&self) -> &splat_campaign::file_batch::FileAct<String, String> {
        self.write.act()
    }
}

pub type ParsedDraft = design::memo::Revised<std::sync::Arc<Parsed>>;

#[derive(Default)]
struct DraftParse(Option<(String, design::text_draft::DraftKey, ParsedDraft)>);

impl DraftParse {
    fn read(&mut self, path: &str, draft: &design::text_draft::TextDraft) -> ParsedDraft {
        let key = draft.key();
        if let Some((parsed_path, seen, parsed)) = &self.0
            && parsed_path == path
            && *seen == key
        {
            return parsed.clone();
        }
        let parsed =
            design::memo::Revised::new(std::sync::Arc::new(Parsed::new(Entry::parse(path, draft))));
        self.0 = Some((path.to_owned(), key, parsed.clone()));
        parsed
    }
}

pub struct Parsed {
    entry: Result<Entry, String>,
    pub reading: Option<splat::content::Reading>,
    pub empty_actions: bool,
}

impl Parsed {
    pub fn new(entry: Result<Entry, String>) -> Self {
        let reading = entry
            .as_ref()
            .ok()
            .and_then(|entry| entry.reading().ok().flatten());
        let empty_actions = entry.as_ref().is_ok_and(|entry| {
            entry.kind == "creature" && entry.body.trim_end().ends_with("## Actions")
        });
        Self {
            entry,
            reading,
            empty_actions,
        }
    }
}

impl std::ops::Deref for Parsed {
    type Target = Result<Entry, String>;
    fn deref(&self) -> &Self::Target {
        &self.entry
    }
}

struct RepairLink {
    path: PathBuf,
    target: splat::content::Reference,
    words: String,
    found: design::memo::Memo<design::memo::Revision, Option<usize>>,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static CLOSE_CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static REPAIR_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
thread_local! {
    static ROW_SEARCHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn repair_row(entry: &Entry, target: &splat::content::Reference) -> Option<usize> {
    #[cfg(any(test, feature = "test-support"))]
    REPAIR_LOOKUPS.with(|count| count.set(count.get() + 1));
    splat::content::list_formats::row_linking(entry, target)
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static BROKEN_LINE_SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn broken_link_warnings(
    draft: &str,
    entry: &Entry,
    index: &crate::lookup::ContentIndex,
    skip: Option<usize>,
) -> Vec<(usize, Sentence)> {
    #[cfg(any(test, feature = "test-support"))]
    BROKEN_LINE_SCANS.with(|count| count.set(count.get() + 1));
    let mut lines = Vec::new();
    let mut front = false;
    let mut fence = false;
    let from = crate::lookup::NoteFile::of(entry);
    for (at, line) in draft.lines().enumerate() {
        let trimmed = line.trim();
        if at == 0 && trimmed == "---" {
            front = true;
            continue;
        }
        if front {
            front = trimmed != "---";
            continue;
        }
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fence = !fence;
            continue;
        }
        if fence || presentation::hidden_provenance_line(line) {
            continue;
        }
        for target in crate::world::links_in(line) {
            if index.link_is_missing(&target, &from) && skip != Some(at + 1) {
                lines.push((
                    at + 1,
                    crate::sentence!("Line {}: This link names no entry.", at + 1),
                ));
            }
        }
    }
    lines
}

type BrokenLines = (
    design::memo::Revision,
    u64,
    Option<usize>,
    Vec<(usize, Sentence)>,
);

struct LinkCheck {
    ticket: Ticket,
    revision: design::memo::Revision,
    answer: mpsc::Receiver<Option<crate::link_rename::PlannedEdits>>,
}

#[derive(Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize)]
enum Form {
    #[default]
    Closed,
    Entry,
    Packages,
}

#[derive(Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct NewEntry {
    name: String,
    kind: String,
    folder: String,
    #[serde(default)]
    folder_changed: bool,
    destination: Option<OwnerKey>,
    not_used: bool,
}

impl NewEntry {
    fn label(&self) -> &str {
        match self.name.trim() {
            "" => "New entry",
            name => name,
        }
    }

    fn changed(&self) -> bool {
        !self.name.is_empty() || (!self.folder.is_empty() && self.custom_folder())
    }

    fn custom_folder(&self) -> bool {
        self.folder_changed || (!self.kind.is_empty() && self.folder != kind_folder(&self.kind))
    }
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Packages {
    path: String,
    #[serde(flatten)]
    creation: NewPackage,
    copy: Option<Module>,
    copy_name: String,
    naming: bool,
    copy_not_used: bool,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct NewPackage {
    name: String,
    folder: Option<PathBuf>,
    folder_changed: bool,
    not_used: bool,
}

impl NewPackage {
    fn changed(&self) -> bool {
        !self.name.is_empty() || self.folder_changed || self.not_used
    }
}

enum PendingEntry {
    Read {
        campaign: Option<Uuid>,
        file: crate::lookup::EntryFile,
        find: Option<(
            splat::content::SharedText,
            crate::lookup::panel_view::ReaderMatch,
        )>,
    },
    Edit(Uuid),
}

#[derive(Default)]
pub struct Library {
    draft_editor: splat_content::recovery::Editor,
    link_check: Option<LinkCheck>,
    draft_parse: DraftParse,
    list_move: Option<model::ListMove>,
    selected_row: Option<(usize, Option<usize>)>,
    list_hidden: bool,
    kept: LibraryKept,
    save_failure: Option<SaveFailure>,
    registrations: design::Results<RegistrationOwner, Registration>,
    rosters: design::Results<RegistrationOwner, RostersUse>,
    renamed_links: design::Results<LinkOwner, LinkOffer>,
    disk_change: Option<DiskChange>,
    just_saved: bool,
    scope: Scope,
    load_key: Option<LoadKey>,
    stale: bool,
    matches_scope: Option<Scope>,
    unregister_review: design::removal::Removal<Module, model::UnregisterReason>,
    pub content_changed: ContentChanges,
    pub renamed: Option<(Uuid, String)>,
    pub wants_settings: bool,
    loaded: Option<Loaded>,
    pending: Option<mpsc::Receiver<Result<Loaded, String>>>,
    open_note: Option<model::OpenNote>,
    draft: crate::design::text_draft::TextDraft,
    checkpoint: Option<recovery::SourceStamp>,
    same_saved: crate::design::text_draft::KeptCompare,
    same_heading: crate::design::text_draft::KeptCompare,
    same_vital: crate::design::text_draft::KeptCompare,
    search: String,
    search_context: Option<StateContext>,
    body_search: index::BodySearch,
    matches: Option<(ListQuery, std::sync::Arc<index::Found>)>,
    filter: Filter,
    all_filter: Filter,
    search_filter: Filter,
    list_place: Option<design::list_place::ListPlace>,
    restore_list: Option<design::list_place::ListPlace>,
    section: Section,
    unreadable_kind: Option<Section>,
    error: Option<PageError>,
    package_choice_failure: Option<(Uuid, Uuid, PageError)>,
    form: Form,
    package: Packages,
    pub open_world_npc: Option<(Campaign, crate::world::MadeNote)>,
    pub open_elsewhere: Option<model::OpenElsewhere>,
    pending_entry: Option<PendingEntry>,
    lookup_match: Option<(FileId, crate::lookup::panel_view::ReaderMatch)>,
    pending_repair: Option<PathBuf>,
    repair_link: Option<RepairLink>,
    broken_lines: Option<BrokenLines>,
    new_entry: NewEntry,
    focus_new_name: bool,
    focus_hp: bool,
    focus_body: bool,
    focus_repair: bool,
    focus_line: Option<usize>,
    focus_markdown: bool,
    new_error: Option<PageError>,
    package_focus: Option<model::PackageFocus>,
    source: bool,
    reselect: Option<(FileId, model::OpenedBy)>,
    open_after_load: Option<FileId>,
    pub copy: Option<crate::content_workspace::CopySource>,
    pub copy_to_package: Option<Uuid>,
    peek: Option<Peek>,
    link_choices: Option<std::sync::Arc<model::LinkChoices>>,
    #[cfg(any(test, feature = "test-support"))]
    reconciles: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Peek {
    File(crate::lookup::EntryFile),
    Link(Uuid),
}

impl Peek {
    pub fn id(&self) -> Uuid {
        match self {
            Self::File(file) => file.id,
            Self::Link(id) => *id,
        }
    }
}

pub const EDITOR_MAX_WIDTH: f32 = 720.0;

fn obsidian_for(root: &Path, owner: &Owner) -> bool {
    matches!(owner, Owner::Campaign(_))
        || root
            .ancestors()
            .any(|parent| parent.join(".obsidian").is_dir())
}

#[derive(Clone, PartialEq)]
enum DiskChange {
    Missing,
    Unreadable(FileFault),
    Changed(std::sync::Arc<str>),
    Moved {
        path: String,
        text: std::sync::Arc<str>,
    },
}

impl DiskChange {
    fn at_path(text: Option<String>) -> Self {
        text.map_or(Self::Missing, |text| Self::Changed(text.into()))
    }

    fn fault(&self) -> Option<&FileFault> {
        match self {
            Self::Unreadable(fault) => Some(fault),
            _ => None,
        }
    }

    fn moved_to(&self) -> Option<&str> {
        match self {
            Self::Moved { path, .. } => Some(path),
            _ => None,
        }
    }
}

fn moved_note(root: &Path, id: Uuid, old: &str) -> Result<Option<(String, String)>, PageError> {
    let (entries, errors) = content::read_directory(root)?;
    let mut found = None;
    for path in entries
        .into_iter()
        .map(|e| e.path.clone())
        .chain(errors.into_iter().map(|e| e.path))
    {
        if path == old {
            continue;
        }
        let text = fs::read_to_string(note_path(root, &path)?)
            .map_err(|e| FileFault::read(&path, &e).message())?;
        if crate::content_workspace::note_id(&text) == Some(id) {
            if found.is_some() {
                return Err(PageError::Own(SEVERAL_FILES_KEEP_ONE.clone()));
            }
            found = Some((path, text));
        }
    }
    Ok(found)
}
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    owner: OwnerKey,
    path: String,
    scope: Scope,
    section: Section,
    unreadable_kind: Option<Section>,
    filter: Filter,
    all_filter: Filter,
    search_filter: Filter,
    preview: bool,
    search: String,
    list: Option<design::list_place::ListPlace>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ListQuery {
    scope: Scope,
    section: Section,
    unreadable_kind: Option<Section>,
    words: String,
    filter: Filter,
}

impl std::hash::Hash for ListQuery {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        let Self {
            scope,
            section,
            unreadable_kind,
            words,
            filter,
        } = self;
        let Filter { chosen, challenge } = filter;
        (scope, section, unreadable_kind, words, chosen).hash(state);
        (challenge.0.map(f64::to_bits), challenge.1.map(f64::to_bits)).hash(state);
    }
}
impl Place {
    fn find(&self, loaded: &Loaded) -> Option<usize> {
        loaded.file(self.owner, &self.path)
    }

    pub fn preview(&self) -> bool {
        self.preview
    }

    pub fn is(&self, other: &Self) -> bool {
        self.owner == other.owner && self.path == other.path
    }
}

fn deleted_words(name: &str, users: &EntryUsers) -> Sentence {
    let mut words = crate::sentence!("Deleted “{}”.", name);
    if !users.requires.is_empty() {
        words = words.then(crate::sentence!(
            "{} now needs a missing entry.",
            name_list(&users.requires)
        ));
    }
    if !users.links.is_empty() {
        words = words.then(crate::sentence!(
            "Links to it in {} now lead nowhere.",
            name_list(&users.links)
        ));
    }
    if !users.copies.is_empty() {
        words = words.then(crate::sentence!(
            "Copies of it stay: {}.",
            name_list(&users.copies)
        ));
    }
    if !users.unread.is_empty() {
        words = words.then(crate::sentence!(
            "Splat could not read {}, so it may use this entry too.",
            name_list(&users.unread)
        ));
    }
    words
}

impl Library {
    #[allow(
        clippy::disallowed_methods,
        reason = "a manifest write’s words start with the file’s path from disk (ruling M17)"
    )]
    fn outcome_of(
        &self,
        kind: KeptKind,
        results: &ReaderResults,
    ) -> Option<KeptOutcome<LibraryPress>> {
        let undo = |step: UndoStep| step.pressed_as(LibraryPress::Undo);
        Some(match kind {
            KeptKind::Unregistered => {
                let (module, label) = self.kept.removal()?;
                Said::new(crate::sentence!(
                    "Unregistered “{}”. Its files stay in {}.",
                    label,
                    module.path.display()
                ))
                .undo(undo(UndoStep::of(Verb::Unregister, label.as_str())))
                .into()
            }
            KeptKind::PackageUse => Said::new(PACKAGE_USE_RESULT)
                .undo(undo(PACKAGE_CHOICE_UNDO))
                .into(),
            KeptKind::Manifest => {
                let write = self.kept.manifest()?;
                let step = UndoStep::of(Verb::Write, write.path().to_string());
                Said::new(
                    Sentence::outside(write.message())
                        .unwrap_or(crate::sentence!("The manifest was written again.")),
                )
                .undo(results.draft_lock(step, LibraryPress::Undo))
                .into()
            }
            KeptKind::NewDraft | KeptKind::PackageDraft => {
                let name = if kind == KeptKind::NewDraft {
                    self.kept.new_draft()?.1.label()
                } else {
                    "New package"
                };
                KeptOutcome::Notice(
                    Notice::new(crate::design::outcome::discarded_draft(name)),
                    undo(UndoStep::of(Verb::Discard, name)),
                )
            }
            KeptKind::Removed => {
                let LetGo { note, .. } = self.kept.removed()?;
                let names = self
                    .loaded
                    .as_ref()
                    .map(|loaded| loaded.dependents(note))
                    .unwrap_or_default();
                let words = if names.is_empty() {
                    crate::sentence!("Closed “{}” and discarded its draft.", note.name())
                } else {
                    crate::sentence!(
                        "Closed “{}” and discarded its draft. {} now needs a missing entry.",
                        note.name(),
                        name_list(&names)
                    )
                };
                KeptOutcome::Notice(
                    Notice::new(words),
                    undo(UndoStep::of(Verb::Close, note.name())),
                )
            }
            KeptKind::ScopeNotice
            | KeptKind::Discarded
            | KeptKind::Heading
            | KeptKind::Vital
            | KeptKind::Copy
            | KeptKind::Made
            | KeptKind::Identities
            | KeptKind::Deleted => return None,
        })
    }

    fn page_lock(&self) -> Option<Sentence> {
        self.draft_lock().or(self
            .pending
            .is_some()
            .then(|| crate::sentence!("Wait for the Library to load.")))
    }

    fn draft_lock(&self) -> Option<Sentence> {
        if self.disk_change.is_some() {
            Some(CHANGED_FILE_FIRST.clone())
        } else if self.dirty() {
            Some(match self.draft_blocks() {
                design::DraftBlocks::EntryInCampaign => DRAFT_BLOCKS_IN_CAMPAIGN.clone(),
                design::DraftBlocks::EntryInPackage => DRAFT_BLOCKS_IN_PACKAGE.clone(),
            })
        } else {
            None
        }
    }

    fn page_messages<'f>(
        &self,
        frame: &'f PaneFrame,
        messages: &mut Messages<'f, LibraryPress>,
        results: &ReaderResults,
        campaigns: &Campaigns,
        dialog: Option<&Path>,
    ) {
        if !self.dirty()
            && let Some(line) = self.kept.outcome(frame, KeptKind::Removed, || {
                self.outcome_of(KeptKind::Removed, results)
            })
        {
            messages.kept(line);
        }
        if let Some((name, _)) = self.kept.scope_notice() {
            messages.outcome(Notice::new(scope_notice_words(name)));
        }
        let open = self.open_link_owner();
        if let Some(shown) = open
            .as_ref()
            .and_then(|owner| self.renamed_links.get(owner))
        {
            let offer = shown.value();
            let count = self.link_rename_count(&offer.old, &offer.new);
            if count > 0 {
                messages.kept(shown.outcome(frame, |offer| {
                    let mut update = Choice::named(
                        crate::choice!("Update {}", design::count(count, "link", "links")),
                        LibraryPress::UpdateLinks,
                    );
                    if self.link_check.is_some() {
                        update = update.blocked(crate::sentence!(
                            "Splat is checking the files before it updates links."
                        ));
                    } else if let Some(reason) = self.draft_lock() {
                        update = update.blocked(reason);
                    }
                    Offer::new(
                        crate::sentence!("Change links from “{}” to “{}”.", offer.old, offer.new),
                        update,
                    )
                    .into()
                }));
            }
        }
        if let Some(shown) = open
            .as_ref()
            .and_then(|owner| self.kept.link_edits.get(owner))
        {
            messages.kept(shown.outcome(frame, |result| {
                Said::new(crate::sentence!("Links now say “{}”.", result.new))
                    .undo(LINK_UPDATE_UNDO.pressed_as(LibraryPress::UndoLinks))
                    .into()
            }));
        }
        let registration = self.shown_registration(campaigns);
        if let Some(owner) = &registration
            && let Some(shown) = self.registrations.get(owner)
        {
            let use_copy = (campaigns.active_campaign().is_some()
                && self.rosters.get(owner).is_none())
            .then(|| {
                let choice = Choice::new(MessageChoice::Choice(USE_COPY), LibraryPress::UseCopy);
                match self.draft_lock() {
                    Some(reason) => choice.blocked(reason),
                    None => choice,
                }
            });
            messages.kept(shown.outcome(frame, |registered| {
                let undo = PACKAGE_REGISTRATION_UNDO.pressed_as(LibraryPress::UndoRegistration);
                let undo = match registered.lock() {
                    Some(reason) => undo.blocked(reason),
                    None => undo,
                };
                let said = Said::new(registered.words()).undo(undo);
                match use_copy {
                    Some(choice) => said.choice(choice),
                    None => said,
                }
                .into()
            }));
        }
        if let Some(shown) = registration.and_then(|owner| self.rosters.get(&owner)) {
            messages.kept(shown.outcome(frame, |source| {
                let undo = SOURCE_CHANGE_UNDO.pressed_as(LibraryPress::UndoRosters);
                let undo = if source.blocked {
                    undo.blocked(crate::content_workspace::UNDO_ENDED_REASON)
                } else {
                    undo
                };
                Said::new(USE_COPY_RESULT).undo(undo).into()
            }));
        }
        let scope = crate::content_workspace::ResultScope::new(campaigns);
        for line in self.kept.file_lines(
            frame,
            campaigns,
            &scope,
            results.identities,
            dialog.filter(|_| results.locked.is_none()),
            |row| {
                let (words, step) = match row {
                    kept::FileRow::Made(at) => {
                        let result = &self.kept.made()[at];
                        (&result.words, result.step.clone())
                    }
                    kept::FileRow::Deleted(at) => {
                        let (_, _, words, name, ..) = &self.kept.deleted()[at];
                        (words, UndoStep::of(Verb::Delete, name.as_str()))
                    }
                    kept::FileRow::Repair(at) => (
                        &self.kept.identities()[at].words,
                        UndoStep::of(Verb::Separate, "entries"),
                    ),
                };
                Said::new(words.clone())
                    .undo(results.draft_lock(step, LibraryPress::Undo))
                    .into()
            },
        ) {
            messages.kept(line);
        }
        let lock = self.separation_lock();
        for (shown, file, step) in splat_content_ui::file_act::named_separations(
            frame,
            &self.kept.names,
            scope.clone(),
            &self.kept.separations,
            &(),
            |undo| {
                undo.key
                    .current_in(campaigns, &scope)
                    .then_some(undo.key.root.as_path())
            },
            Some("entry"),
        ) {
            messages.kept(shown.outcome(frame, |result| {
                Said::new(crate::sentence!("{} is now a separate entry.", file))
                    .undo(result.undo_step(step.pressed_as(LibraryPress::Undo), lock.as_ref()))
                    .into()
            }));
        }
        for (kind, shows) in [
            (
                KeptKind::NewDraft,
                self.kept
                    .new_draft()
                    .is_some_and(|(campaign, _)| *campaign == campaigns.active_id())
                    && !self.entry_draft(),
            ),
            (KeptKind::PackageDraft, self.can_restore_package(campaigns)),
            (KeptKind::Unregistered, true),
            (KeptKind::PackageUse, results.package_use),
            (KeptKind::Manifest, results.manifest),
        ] {
            if shows
                && let Some(line) = self
                    .kept
                    .outcome(frame, kind, || self.outcome_of(kind, results))
            {
                messages.kept(line);
            }
        }
    }

    fn fix_stat(
        (kept, draft, error): DraftParts<'_>,
        file: FileId,
        entry: &Entry,
        (key, label, value): (&'static str, &str, i64),
    ) {
        match creature::use_vital(draft, entry, key, value) {
            Ok(after) => {
                let before = draft.replace(after.clone());
                kept.set_vital((
                    file,
                    before,
                    crate::design::memo::Revised::new(after),
                    crate::sentence!("The stat block now says {} {}.", label, value),
                ));
            }
            Err(failure) => *error = Some(failure.into()),
        }
    }

    fn stat_result_for(&self, file: &FileId) -> Option<&Sentence> {
        let (at, _, after, result) = self.kept.vital()?;
        (at == file
            && self
                .draft
                .same_as(after.revision(), after, &self.same_vital))
        .then_some(result)
    }

    fn heading_undo_applies(&self, file: &FileId) -> bool {
        self.kept.heading().is_some_and(|(at, _, after)| {
            at == file
                && self
                    .draft
                    .same_as(after.revision(), after, &self.same_heading)
        })
    }

    fn fix_heading(
        draft: &mut crate::design::text_draft::TextDraft,
        kept: &mut LibraryKept,
        file: FileId,
        entry: &Entry,
    ) -> bool {
        let Some((_, after)) = presentation::heading_fix(draft, entry) else {
            return false;
        };
        let before = draft.replace(after.as_str());
        kept.set_heading((file, before, crate::design::memo::Revised::new(after)));
        true
    }

    fn open_link_owner(&self) -> Option<LinkOwner> {
        let note = self.open_note()?;
        Some(LinkOwner {
            id: note.entry.as_ref()?.id,
            root: note.owner.root()?.to_owned(),
        })
    }

    pub fn refocus_draft(&mut self) {
        if self.dirty() {
            self.form = Form::Closed;
            self.set_source(true);
            self.focus_markdown = true;
        }
    }
    fn register_copy(&mut self, campaigns: &mut Campaigns) -> Result<(), String> {
        let source = self
            .package
            .copy
            .clone()
            .ok_or("Choose the copied folder first.")?;
        let campaign = campaigns.active_campaign();
        let campaign_document = if !self.package.copy_not_used {
            campaign
                .as_ref()
                .map(|owner| {
                    let active = campaigns.choice_campaign(owner.id)?;
                    CampaignDocument::load(&active)
                })
                .transpose()?
        } else {
            None
        };
        let copy = crate::content_workspace::PackageCopy::register(
            campaigns,
            &source.path,
            &self.package.copy_name,
        )?;
        let mut written = None;
        let mut choices = Vec::new();
        if let Some(mut document) = campaign_document {
            let before = document.text.clone();
            document
                .selections
                .push(crate::content_workspace::PackageSelection::all(
                    Some(copy.module.name.clone()),
                    copy.module.id,
                ));
            document.save().map_err(|error| {
                let unregister = campaigns.unregister_module(&copy.module);
                copy.roll_back(format!(
                    "Could not use the copy: {error}. {}",
                    unregister.err().unwrap_or_default()
                ))
            })?;
            choices = copy_choices(&document, copy.module.id, &package_manifests(campaigns));
            written = Some((document.path, before, document.text));
        }
        let scope = campaign.as_ref().map(|campaign| campaign.id);
        let older: Vec<RegistrationOwner> = self
            .registrations
            .newest_first(&scope)
            .filter(|shown| shown.value().copy.module.path == copy.module.path)
            .map(|shown| design::results::Kept::owner(shown.value()))
            .collect();
        for owner in &older {
            self.registrations.owner_changed(owner);
            self.rosters.owner_changed(owner);
        }
        self.error = None;
        self.registrations.record(Registration {
            copy,
            campaign,
            written,
            choices,
            clause: true,
            blocked: false,
            used_by: None,
        });
        self.finish_package_registration();
        self.stale = true;
        self.scope = Scope::All;
        self.content_changed.reload(Some(source.path.clone()));
        Ok(())
    }

    fn undo_registration_by(
        &mut self,
        ticket: Ticket,
        campaigns: &mut Campaigns,
    ) -> Result<(), String> {
        let rosters = &self.rosters;
        let (registered, (owner, manifests)) = match self
            .registrations
            .undo(&ticket, &campaigns.active_id())
            .apply(|registered| {
                let owner = design::results::Kept::owner(registered);
                let manifests = package_manifests(campaigns);
                Self::registration_in_use(&owner, campaigns, &manifests)?;
                Self::registration_undo(registered, rosters, &owner, &manifests, campaigns)?;
                Ok((owner, manifests))
            }) {
            Ok(done) => done,
            Err(ByTicket::Gone) => return Ok(()),
            Err(ByTicket::Failed(error)) => return Err(error),
        };
        self.error = None;
        self.registration_undone(&owner, &registered, &manifests);
        Ok(())
    }

    fn registration_in_use(
        owner: &RegistrationOwner,
        campaigns: &Campaigns,
        manifests: &[Entry],
    ) -> Result<(), String> {
        match used_elsewhere(owner.package, owner.campaign, campaigns.all(), manifests) {
            Some(name) => Err(used_reason(&name).as_str().to_owned()),
            None => Ok(()),
        }
    }

    fn registration_undo(
        registered: &Registration,
        rosters: &design::Results<RegistrationOwner, RostersUse>,
        owner: &RegistrationOwner,
        manifests: &[Entry],
        campaigns: &mut Campaigns,
    ) -> Result<(), String> {
        let mut extra: Vec<_> = registered
            .campaign_undo(manifests, campaigns)?
            .into_iter()
            .collect();
        if let Some(source) = rosters.get(owner) {
            extra.extend(source.value().edits.inverse_files()?);
        }
        let edits = registered.copy.undo_with(extra)?;
        if let Err(error) = campaigns.unregister_module(&registered.copy.module) {
            return Err(match edits.undo() {
                Ok(()) => error,
                Err(restore) => format!("{error}. Could not restore the copy: {restore}"),
            });
        }
        Ok(())
    }

    fn registration_undone(
        &mut self,
        owner: &RegistrationOwner,
        registered: &Registration,
        manifests: &[Entry],
    ) {
        self.rosters.owner_changed(owner);
        let package = registered.copy.module.id;
        if self.kept.package_use().is_some_and(|undo| {
            registered
                .campaign
                .as_ref()
                .is_some_and(|c| c.id == undo.campaign.id && c.path == undo.campaign.path)
                && undo
                    .after
                    .iter()
                    .any(|selection| chosen_package(&selection.package, manifests) == Some(package))
        }) {
            let _ = self.kept.take_package_use();
        }
        self.content_changed
            .reload(Some(registered.copy.module.path.clone()));
        self.stale = true;
    }

    fn shown_registration(&self, campaigns: &Campaigns) -> Option<RegistrationOwner> {
        let scope = campaigns.active_id();
        self.registrations
            .newest_first(&scope)
            .find(|shown| shown.value().check_campaign(campaigns).is_ok())
            .map(|shown| design::results::Kept::owner(shown.value()))
    }

    fn reconcile_registrations(&mut self, campaigns: &Campaigns) {
        #[cfg(any(test, feature = "test-support"))]
        {
            self.reconciles += 1;
        }
        if self
            .kept
            .unregistered()
            .is_some_and(|module| !Self::still_unregistered(campaigns, module))
        {
            let _ = self.kept.take_unregistered();
        }
        self.registrations
            .disk_changed(|registration| registration.still_registered(campaigns));
        let registrations = &self.registrations;
        self.rosters
            .disk_changed(|source| registrations.get(&source.owner).is_some());
        self.rosters.reconcile(&());
        if self.registrations.is_empty() {
            return;
        }
        let scopes: Vec<Option<Uuid>> = std::iter::once(None)
            .chain(campaigns.all().iter().map(|campaign| Some(campaign.id)))
            .collect();
        let check = RegistrationCheck {
            sources: scopes
                .iter()
                .flat_map(|scope| self.rosters.newest_first(scope))
                .map(|shown| (shown.value().owner, shown.value().blocked))
                .collect(),
            manifests: package_manifests(campaigns),
            campaigns: campaigns.all().to_vec(),
        };
        self.registrations.reconcile(&check);
    }

    pub fn end_superseded(&mut self) {
        self.kept
            .files_changed(&design::results::FileEvent::Superseded);
        let mut blocked = std::collections::HashSet::new();
        self.rosters.disk_changed(|source| {
            source.blocked |= source.edits.act().superseded();
            if source.blocked {
                blocked.insert(source.owner);
            }
            true
        });
        self.registrations.disk_changed(|registration| {
            use design::results::Kept;
            registration.blocked |=
                registration.copy.superseded() || blocked.contains(&registration.owner());
            true
        });
    }

    fn forget_changed_undos(&mut self) {
        use crate::content_workspace::CampaignDocument;
        self.kept.files_changed(&design::results::FileEvent::Reload);
        if self.kept.package_use().is_some_and(|undo| {
            CampaignDocument::load(&undo.campaign)
                .is_ok_and(|document| document.selections != undo.after)
        }) {
            let _ = self.kept.take_package_use();
        }
    }

    fn entry_choice(
        usage: crate::content_workspace::EntryUse,
    ) -> Result<Option<crate::content_workspace::ChoiceWrite>, PageError> {
        use crate::content_workspace::EntryUse;
        match usage {
            EntryUse::Active(_, choice) => Ok(choice),
            EntryUse::Elsewhere => Ok(None),
            EntryUse::ChoiceFailed(_, cause) => Err(PageError::because(&ENTRY_NOT_CHOSEN, cause)),
        }
    }

    fn write_manifest(&mut self, module: Module, path: &str, exists: bool) {
        match crate::content_workspace::ManifestWrite::write_as(&module, path, exists) {
            Ok(write) => {
                self.error = None;
                self.kept.set_manifest(write);
                self.stale = true;
                self.content_changed.reload(Some(module.path));
            }
            Err(error) => self.error = Some(error.into()),
        }
    }

    fn choose_all(&mut self, module: &Module, campaigns: &Campaigns) {
        let Some(campaign) = campaigns.active_campaign() else {
            return;
        };
        match campaigns.choose_whole_package(campaign.id, module.id) {
            Ok(choice) => {
                self.error = None;
                self.kept.set_package_use(SelectionUndo {
                    campaign: campaign.clone(),
                    before: choice.before,
                    after: choice.after,
                });
                self.stale = true;
                self.reconcile_registrations(campaigns);
                self.content_changed.reload(Some(campaign.path));
            }
            Err(error) => self.error = Some(error.into()),
        }
    }

    fn check_copy(&self, copy: &DuplicateEntry, campaigns: &Campaigns) -> Result<usize, String> {
        if let Some(reason) = self.draft_lock() {
            return Err(reason.as_str().to_owned());
        }
        copy.checked(self.loaded.as_ref(), campaigns)
    }

    fn separate_entries(
        &mut self,
        copies: &[DuplicateEntry],
        campaigns: &Campaigns,
    ) -> Result<(), String> {
        for copy in copies {
            self.check_copy(copy, campaigns)?;
        }
        let (edits, key) = crate::content_workspace::ContentEdits::new_identities(copies)?;
        let root = key.root.clone();
        let folder = root.file_name().unwrap_or_default().to_string_lossy();
        self.error = None;
        self.kept.set_identities(kept::FolderRepair {
            key,
            edits,
            words: crate::sentence!(
                "{} in {}/ are now separate entries.",
                design::count(copies.len(), "file", "files"),
                folder
            ),
        });
        self.stale = true;
        self.content_changed.reload(Some(root));
        Ok(())
    }

    fn discard_draft((kept, draft, error): DraftParts<'_>, note: &Note) {
        let words = draft.replace(note.text.as_str());
        kept.set_discarded(note, words);
        *error = None;
    }

    fn copy_dependency(
        kept: &mut LibraryKept,
        error: &mut Option<PageError>,
        note: &Note,
        source: &Note,
        campaigns: &Campaigns,
    ) -> Result<Option<PathBuf>, String> {
        let Owner::Package(package) = &note.owner else {
            return Ok(None);
        };
        let source = crate::content_workspace::CopySource {
            entry: source
                .entry
                .clone()
                .ok_or("The linked entry cannot be read.")?,
            text: source.text.to_string(),
            root: source.owner.root().map(Path::to_path_buf),
            campaign: None,
        };
        let catalogue = crate::content_workspace::Catalogue::load(
            campaigns.modules(),
            campaigns.active_campaign().as_ref(),
        )?;
        let plan = crate::content_workspace::CopyPlan::prepare(
            &source,
            &package.path,
            None,
            &source.entry.name,
            "",
            &catalogue,
        )?;
        let made = plan.save_linked(&source.entry, &note.path, &note.text)?;
        *error = None;
        kept.push_copy(DependencyUndo {
            root: package.path.clone(),
            path: note.path.clone(),
            made,
            copied_path: plan.relative.clone(),
            name: source.entry.name.clone(),
            package: package.name.clone(),
        });
        Ok(Some(package.path.clone()))
    }

    fn give_new_identity(
        &mut self,
        copy: &DuplicateEntry,
        campaigns: &Campaigns,
    ) -> Result<(), String> {
        let index = self.check_copy(copy, campaigns)?;
        let note = &self.loaded.as_ref().unwrap().notes[index];
        let root = copy.target().root().to_owned();
        let id = crate::hermetic::new_uuid();
        let (previous, after) = copy.target().separate(&note.text, id)?;
        #[allow(
            clippy::disallowed_methods,
            reason = "separate one Library entry with the bytes the reader holds"
        )]
        let (updated, write) =
            splat_content_ui::file_act::replace_entry(&root, &note.path, &note.text, &after)
                .map_err(|error| format!("{}: {error}", note.path))?;
        self.kept.set_identity(
            id,
            IdentityUndo {
                key: copy.target().key().clone(),
                previous,
                write,
            },
        );
        self.open_entry(index);
        self.error = None;
        self.loaded.as_mut().unwrap().edit(index, |note| {
            note.entry = Some(updated);
            note.text = crate::design::memo::Revised::new(after.clone().into());
        });
        let _ = self.draft.replace(after);
        self.stale = true;
        self.content_changed.reload(Some(root));
        Ok(())
    }

    fn undo_new_identity(&mut self, ticket: Ticket, campaigns: &Campaigns) -> Result<(), String> {
        use splat_content_ui::file_act::Restore;
        let lock = self.separation_lock();
        let (result, ()) = match self.kept.separations.undo(&ticket, &()).apply(|result| {
            let undo = &result.data;
            if !undo.key.current(campaigns) {
                return Err(None);
            }
            if let Some(reason) = result.undo_lock(lock.as_ref()) {
                return Err(Some(reason.as_str().to_owned()));
            }
            Restore::Entry(&undo.write, &undo.key.root, &undo.previous.path)
                .put_back(|error| Some(error.note_words(&undo.previous.path)))
        }) {
            Ok(done) => done,
            Err(ByTicket::Failed(Some(error))) => return Err(error),
            Err(ByTicket::Gone | ByTicket::Failed(None)) => return Ok(()),
        };
        let undo = result.data;
        self.stale = true;
        self.content_changed.reload(Some(undo.key.root.clone()));
        let selected = self.selected();
        if let Some(loaded) = &mut self.loaded
            && let Some(index) = loaded.file(undo.key.owner, &undo.previous.path)
            && loaded.notes[index].owner.root() == Some(undo.key.root.as_path())
        {
            loaded.edit(index, |note| {
                note.text =
                    crate::design::memo::Revised::new(undo.write.replaced().to_owned().into());
                note.entry = Some(undo.previous);
            });
            if selected == Some(index) {
                let _ = self.draft.replace(undo.write.replaced());
            }
        }
        self.error = None;
        Ok(())
    }

    pub fn report_error(&mut self, error: String) {
        self.error = Some(error.into());
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn busy(&self) -> bool {
        self.pending.is_some() || self.link_check.is_some() || self.body_search.busy()
    }

    fn reload_note_from_disk(&mut self, index: usize) {
        let Some(change) = self.disk_change.take() else {
            return;
        };
        let Some(loaded) = &self.loaded else { return };
        let Some(mut note) = loaded.notes.get(index).cloned() else {
            return;
        };
        let used = loaded.in_scope(&note, Scope::Uses);
        let chosen = loaded.chose(&note);
        if let Some(path) = change.moved_to() {
            note.path = path.to_owned();
        }
        let words = match &change {
            DiskChange::Unreadable(_) => "",
            DiskChange::Changed(text) | DiskChange::Moved { text, .. } => text,
            DiskChange::Missing => note.text.as_str(),
        };
        let draft = self.draft.replace(words);
        let change = match change {
            DiskChange::Unreadable(fault) => {
                note.entry = None;
                note.error = Some(fault.cause().to_owned());
                note.fault = Some(fault);
                note.text = crate::design::memo::Revised::default();
                self.kept.set_discarded(&note, draft);
                self.stale = true;
                if let Some(loaded) = &mut self.loaded {
                    loaded.apply(NoteChange::Edit(index, note));
                }
                self.matches = None;
                return;
            }
            DiskChange::Changed(text) | DiskChange::Moved { text, .. } => {
                self.stale = true;
                match Entry::parse(&note.path, &text) {
                    Ok(entry) => {
                        note.entry = Some(entry);
                        note.error = None;
                    }
                    Err(error) => {
                        note.entry = None;
                        note.error = Some(error);
                    }
                }
                note.text = crate::design::memo::Revised::new(text.into());
                self.kept.set_discarded(&note, draft);
                NoteChange::Edit(index, note)
            }
            DiskChange::Missing => {
                self.kept.end_removed();
                self.kept.set_discarded(&note, draft);
                self.kept.set_removed(LetGo {
                    note,
                    used,
                    chosen,
                    campaign: None,
                });
                self.set_open(None);
                NoteChange::Remove(index)
            }
        };
        if let Some(loaded) = &mut self.loaded {
            let applied = loaded.apply(change);
            self.follow(&applied);
        }
        self.matches = None;
    }

    fn open_entry(&mut self, index: usize) {
        if self.dirty() {
            return;
        }
        let Some(loaded) = &self.loaded else { return };
        let Some(note) = loaded.notes.get(index) else {
            return;
        };
        self.kept.end_removed();
        if !note.is_manifest() && !loaded.in_scope(note, self.scope) {
            self.scope = Scope::All;
            self.kept
                .set_scope_notice((note.name().to_owned(), Scope::All));
        }
        self.disk_change = None;
        self.section = if note.is_manifest() {
            Section::All
        } else {
            note.section()
        };
        self.unreadable_kind =
            (self.section == Section::Unreadable).then(|| note.unreadable_kind());
        self.search.clear();
        self.select(index);
        self.followed_entry();
        self.list_move = Some(model::ListMove::Reveal);
        self.matches = None;
    }

    pub fn note_unsaved(&self, at: NoteAt) -> bool {
        self.unsaved_selection()
            .is_some_and(|(loaded, i)| loaded.at(at) == Some(i))
    }

    fn unsaved_selection(&self) -> Option<(&Loaded, usize)> {
        let (loaded, i) = model::selection(self.loaded.as_ref(), self.open_note)?;
        (!self.saved_is_draft(&loaded.notes[i])).then_some((loaded, i))
    }

    pub fn unsaved_entry(&self) -> Option<usize> {
        self.unsaved_selection().map(|(_, i)| i)
    }

    pub fn draft_place(&self) -> Option<(String, String)> {
        let (loaded, i) = self.unsaved_selection()?;
        let note = &loaded.notes[i];
        Some((
            note.name().to_owned(),
            match &note.owner {
                Owner::Package(module) => format!("the {} package", module.name),
                Owner::Campaign(campaign) => format!("the {} campaign", campaign.name),
                Owner::Builtin => "the built-in package".to_owned(),
            },
        ))
    }
    fn saved_is_draft(&self, note: &Note) -> bool {
        self.draft
            .same_as(note.text.revision(), &note.text, &self.same_saved)
    }

    pub fn dirty(&self) -> bool {
        self.unsaved_entry().is_some()
    }
    pub fn form_open(&self) -> bool {
        self.form != Form::Closed || self.unregister_open()
    }
    pub fn entry_draft(&self) -> bool {
        self.new_entry.changed()
    }

    pub fn package_draft(&self) -> bool {
        !self.package.path.is_empty() || self.package.creation.changed()
    }

    fn form_dirty(&self) -> bool {
        self.entry_draft() || self.package_draft()
    }

    pub fn campaign_draft(&self) -> bool {
        self.dirty() || self.form_dirty()
    }
    pub fn note_campaign(&mut self, campaign: Option<Uuid>) {
        self.kept.note_removed_campaign(campaign);
        if self
            .kept
            .new_draft()
            .is_some_and(|(owner, _)| *owner != campaign)
        {
            let _ = self.kept.take_new_draft();
        }
        if self
            .kept
            .package_draft()
            .is_some_and(|(owner, _)| *owner != campaign)
        {
            let _ = self.kept.take_package_draft();
        }
        if matches!(self.pending_entry, Some(PendingEntry::Read { campaign: asked, .. }) if asked != campaign)
        {
            self.pending_entry = None;
        }
    }

    fn end_remove_on_selection(&mut self) {
        if self.kept.removed().is_some()
            && self.open_note.is_some_and(model::OpenNote::by_dm)
            && self.selected().is_some()
        {
            self.kept.end_removed();
        }
    }

    pub fn read_from_lookup(
        &mut self,
        file: Option<crate::lookup::EntryFile>,
        entry: &Entry,
        campaign: Option<Uuid>,
        find: Option<crate::lookup::panel_view::ReaderMatch>,
    ) {
        let Some(file) = file.filter(|file| file.id == entry.id && file.path == entry.path) else {
            self.cancel_lookup();
            self.error = Some(PageError::Own(crate::sentence!(
                "{} changed in Lookup. Open it again.",
                entry.path
            )));
            return;
        };
        self.read_file(file, campaign);
        if let Some(PendingEntry::Read { find: pending, .. }) = &mut self.pending_entry {
            *pending = find.map(|found| (entry.body.clone(), found));
        }
    }

    pub fn take_lookup_match(
        &mut self,
        file: &FileId,
    ) -> Option<crate::lookup::panel_view::ReaderMatch> {
        let (owner, found) = self.lookup_match.take()?;
        (&owner == file).then_some(found)
    }

    pub fn read_file(&mut self, file: crate::lookup::EntryFile, campaign: Option<Uuid>) {
        if self.pending_repair.take().is_some() {
            self.repair_link = None;
        }
        self.pending_entry = Some(PendingEntry::Read {
            campaign,
            file,
            find: None,
        });
    }

    pub fn cancel_lookup(&mut self) {
        if matches!(self.pending_entry, Some(PendingEntry::Read { .. })) {
            self.pending_entry = None;
        }
    }

    pub fn edit_copy(&mut self, id: Uuid) {
        self.pending_entry = Some(PendingEntry::Edit(id));
    }

    fn open_pending(&mut self, campaign: Option<Uuid>) {
        let Some(loaded) = &self.loaded else { return };
        let Some(request) = self.pending_entry.take() else {
            return;
        };
        match request {
            PendingEntry::Read {
                campaign: asked,
                file,
                find,
            } => {
                if asked != campaign || self.dirty() {
                    return;
                }
                let owner = match file.folder {
                    crate::lookup::Folder::Builtin => Some(OwnerKey::Builtin),
                    crate::lookup::Folder::Package(id) => Some(OwnerKey::Package(id)),
                    crate::lookup::Folder::Campaign => campaign.map(OwnerKey::Campaign),
                };
                if let Some(at) = owner.and_then(|owner| loaded.file(owner, &file.path))
                    && loaded.notes[at]
                        .entry
                        .as_ref()
                        .is_some_and(|entry| entry.id == file.id)
                {
                    self.lookup_match = find.and_then(|(body, found)| {
                        let note = &loaded.notes[at];
                        (note.entry.as_ref()?.body == body).then(|| (Loaded::file_key(note), found))
                    });
                    if !loaded.notes[at].is_manifest()
                        && !self.empty_scope()
                        && (!self.search.trim().is_empty() || !self.filter().is_empty())
                    {
                        self.kept.end_removed();
                        self.disk_change = None;
                        self.select(at);
                        self.followed_entry();
                        self.list_move = Some(model::ListMove::Reveal);
                    } else {
                        self.open_entry(at);
                    }
                } else {
                    self.error = Some(PageError::Own(crate::sentence!(
                        "Library cannot find this entry in {}. Reload and try again.",
                        file.path
                    )));
                }
            }
            PendingEntry::Edit(id) => {
                if !self.dirty()
                    && let Some(at) = loaded.only_entry(id)
                {
                    self.open_entry(at);
                    self.source = true;
                    self.focus_body = true;
                } else if self.dirty() {
                    self.error = Some(PageError::Own(crate::sentence!(
                        "Save or discard your changes before editing the note."
                    )));
                } else {
                    self.error = Some(PageError::Own(crate::sentence!(
                        "Library cannot find the note. Reload and check its file."
                    )));
                }
            }
        }
    }

    fn end_repair_on_owner_change(&mut self) {
        if self.pending.is_some() || self.stale || self.pending_repair.is_some() {
            return;
        }
        let here = self
            .open_note()
            .and_then(|note| Some(note.owner.root()?.join(&note.path)));
        if self
            .repair_link
            .as_ref()
            .is_some_and(|link| here.as_ref() != Some(&link.path))
        {
            self.repair_link = None;
        }
    }

    pub fn repair_file_link(
        &mut self,
        path: PathBuf,
        link: Option<(splat::content::Reference, String)>,
    ) {
        self.repair_link = link.map(|(target, words)| RepairLink {
            path: path.clone(),
            target,
            words,
            found: design::memo::Memo::new(),
        });
        self.cancel_lookup();
        self.pending_repair = Some(path);
        self.stale = true;
    }
    pub fn can_save_and_close(&self) -> bool {
        #[cfg(any(test, feature = "test-support"))]
        CLOSE_CHECKS.set(CLOSE_CHECKS.get() + 1);
        let Some((loaded, i)) = model::selection(self.loaded.as_ref(), self.open_note) else {
            return false;
        };
        let note = &loaded.notes[i];
        !self.saved_is_draft(note)
            && self.disk_change.is_none()
            && loaded
                .draft_refusal(i, &Entry::parse(&note.path, &self.draft))
                .is_none()
    }
    pub fn save_for_close(&mut self) -> bool {
        if !self.can_save_and_close() {
            return false;
        }
        self.save_selected(false);
        !self.dirty()
    }

    pub fn refresh_destination(&mut self, root: &Path, _ctx: &StateContext, campaigns: &Campaigns) {
        self.reconcile_registrations(campaigns);
        if let Some((loaded, i)) = model::selection(self.loaded.as_ref(), self.open_note)
            && loaded.notes[i].owner.root() == Some(root)
            && !self.saved_is_draft(&loaded.notes[i])
        {
            let note = &loaded.notes[i];
            match read_disk(root, &note.path) {
                Err(fault) => {
                    self.disk_change = Some(DiskChange::Unreadable(fault));
                }
                Ok(text) if text.as_deref() != Some(&note.text) => {
                    let moved = (text.is_none() && loaded.duplicates(i).is_empty())
                        .then(|| {
                            crate::content_workspace::note_id(&note.text)
                                .and_then(|id| moved_note(root, id, &note.path).ok().flatten())
                        })
                        .flatten();
                    self.disk_change = Some(match moved {
                        Some((path, text)) => DiskChange::Moved {
                            path,
                            text: text.into(),
                        },
                        None => DiskChange::at_path(text),
                    });
                }
                Ok(_) => {
                    if matches!(self.disk_change, Some(DiskChange::Unreadable(_))) {
                        self.disk_change = None;
                    }
                }
            }
        }
        self.kept.refresh_discards(Some(root));
        self.stale = true;
    }
    fn open_file_id(&self) -> Option<FileId> {
        self.open_note().map(Loaded::file_key)
    }
    fn invalidate(&mut self) {
        self.matches = None;
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn wait_for_load(&mut self) {
        fn wait<T>(rx: &mut mpsc::Receiver<T>) {
            let (tx, ready) = mpsc::channel();
            match rx.recv_timeout(std::time::Duration::from_secs(60)) {
                Ok(result) => {
                    let _ = tx.send(result);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    panic!("the Library load gave no answer in 60 s")
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {}
            }
            *rx = ready;
        }
        self.body_search.wait();
        if let Some(check) = &mut self.link_check {
            wait(&mut check.answer);
        }
        if let Some(load) = &mut self.pending {
            wait(load);
        }
    }

    pub fn reload(&mut self, ctx: &StateContext, campaigns: &Campaigns) {
        self.cancel_link_check();
        self.remember_selection();
        self.body_search = Default::default();
        self.invalidate();
        self.set_open(None);
        self.error = None;
        let previous = self.loaded.take();
        self.start_load(ctx, campaigns, previous);
    }

    fn start_load(&mut self, ctx: &StateContext, campaigns: &Campaigns, previous: Option<Loaded>) {
        self.load_key = Some(load_key(campaigns));
        let modules = campaigns.modules().to_vec();
        let campaign = campaigns.active_campaign();
        self.stale = false;
        let index = ctx.get(splat_content_ui::requests::LINK_INDEX);
        self.pending = Some(ctx.background(move || {
            drop(previous);
            let loaded = load_all(&modules, campaign.as_ref())?;
            loaded.issue_rows(index.as_ref());
            Ok(loaded)
        }));
    }

    fn accept_load(&mut self, loaded: Loaded, campaigns: &mut Campaigns) {
        for module in campaigns.modules().to_vec() {
            if let Some(name) = loaded.package_name(module.id)
                && name != module.name
            {
                let _ = campaigns.rename_module(module.id, name.to_owned());
            }
        }
        let reselected = self
            .reselect
            .as_ref()
            .and_then(|((owner, path), _)| loaded.file(*owner, path));
        if let Some(i) = reselected {
            let _ = self.draft.replace(loaded.notes[i].text.as_str());
            self.list_move = Some(model::ListMove::Reveal);
        }
        self.focus_repair = reselected.is_some_and(|i| loaded.notes[i].error.is_some());
        self.forget_changed_undos();
        self.reconcile_registrations(campaigns);
        self.renamed_links
            .disk_changed(|offer| loaded.offer_holds(offer));
        self.loaded = Some(loaded);
        self.reopen(reselected);
        if self.section == Section::Unreadable
            && let Some(at) = reselected
            && let Some(entry) = self
                .loaded
                .as_ref()
                .and_then(|l| l.notes[at].entry.as_ref())
        {
            self.section = Section::for_entry(entry);
            self.unreadable_kind = None;
            self.followed_entry();
        }
        self.invalidate();
        if let Some((campaign, package, error)) = self.package_choice_failure.take()
            && campaigns.active_id() == Some(campaign)
            && campaigns
                .modules()
                .iter()
                .any(|module| module.id == package)
        {
            self.error = Some(error);
        }
    }

    fn package_lock(&self) -> Option<PackageReason> {
        if self.disk_change.is_some() {
            Some(PackageReason::ChangedFile)
        } else if self.dirty() {
            let campaign = self
                .open_note()
                .is_some_and(|note| matches!(note.owner, Owner::Campaign(_)));
            Some(if campaign {
                PackageReason::CampaignDraft
            } else {
                PackageReason::Draft
            })
        } else {
            self.pending.is_some().then_some(PackageReason::Loading)
        }
    }

    fn draft_reason(&self) -> Option<&'static str> {
        if self.disk_change.is_some() {
            Some(CHANGED_FILE_FIRST.as_str())
        } else if self.dirty() {
            Some(self.draft_blocks().long())
        } else {
            None
        }
    }

    fn draft_blocks(&self) -> design::DraftBlocks {
        let campaign = self
            .open_note()
            .is_some_and(|note| matches!(note.owner, Owner::Campaign(_)));
        if campaign {
            design::DraftBlocks::EntryInCampaign
        } else {
            design::DraftBlocks::EntryInPackage
        }
    }
    pub fn begin(&mut self, ctx: &StateContext, campaigns: &mut Campaigns) {
        self.search_context = Some(ctx.clone());
        if self.form != Form::Entry {
            self.new_error = None;
        }
        self.end_repair_on_owner_change();
        self.end_remove_on_selection();
        let searching = !self.search.trim().is_empty();
        if self
            .kept
            .scope_notice()
            .is_some_and(|(_, widened)| *widened != self.scope || searching)
        {
            let _ = self.kept.take_scope_notice();
        }
        let key = load_key(campaigns);
        if self.load_key.is_none() && self.loaded.is_some() {
            self.load_key = Some(key.clone());
        }
        let changed = self.load_key.as_ref().is_some_and(|known| *known != key);
        if self.link_check.is_some() {
            if changed || self.stale || self.draft_lock().is_some() {
                self.cancel_link_check();
            } else {
                self.finish_link_check(ctx, campaigns);
            }
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {}
                answer if changed || self.stale => {
                    self.start_load(ctx, campaigns, answer.ok().and_then(Result::ok));
                }
                answer => {
                    self.pending = None;
                    match answer {
                        Ok(Ok(loaded)) => self.accept_load(loaded, campaigns),
                        Ok(Err(error)) => self.error = Some(error.into()),
                        Err(_) => self.error = Some(PageError::Own(LOADING_STOPPED.clone())),
                    }
                }
            }
        } else if (self.loaded.is_none() && self.error.is_none())
            || ((changed || self.stale) && !self.dirty())
        {
            let warning = self.error.take().filter(|e| {
                self.load_key.as_ref().is_some_and(|known| known.0 == key.0)
                    && matches!(e, PageError::SkippedLinks(_))
            });
            self.reload(ctx, campaigns);
            self.error = warning;
        }
        if self.pending.is_none() && !self.stale && !changed {
            self.open_pending(campaigns.active_id());
        }
        if self.pending.is_none()
            && !self.stale
            && !self.dirty()
            && let Some(path) = self.pending_repair.take()
            && let Some(loaded) = self.loaded.as_ref()
            && let Some((index, note)) = loaded.notes.iter().enumerate().find(|(_, note)| {
                note.owner
                    .root()
                    .is_some_and(|root| root.join(&note.path) == path)
            })
        {
            self.search.clear();
            if let Owner::Package(package) = &note.owner
                && note.is_manifest()
            {
                self.scope = Scope::Package(package.id);
                self.section = Section::All;
                self.unreadable_kind = None;
            } else {
                self.scope = Scope::All;
                self.section = Section::Unreadable;
                self.unreadable_kind = Some(note.unreadable_kind());
            }
            self.open_entry(index);
            self.source = true;
            self.focus_repair = true;
        }
    }

    fn form_messages<'f>(
        &self,
        frame: &'f PaneFrame,
        campaigns: &Campaigns,
    ) -> Messages<'f, LibraryPress> {
        let mut messages = Messages::new();
        let results = ReaderResults {
            locked: self.undo_lock(),
            ..Default::default()
        };
        self.page_messages(frame, &mut messages, &results, campaigns, None);
        page_faults(
            &mut messages,
            &[
                self.new_error.as_ref().filter(|_| self.form == Form::Entry),
                self.error.as_ref(),
            ],
        );
        messages
    }

    fn link_rename_count(&self, old: &str, new: &str) -> usize {
        self.loaded
            .as_ref()
            .map_or(0, |loaded| loaded.rename_link_count(old, new))
    }

    pub fn cancel_link_check(&mut self) {
        self.link_check = None;
    }

    fn open_offer(&self, ticket: &Ticket) -> Option<&LinkOffer> {
        let offer = self.renamed_links.get_by(ticket)?.value();
        (self.open_link_owner()? == design::results::Kept::owner(offer)).then_some(offer)
    }

    fn check_links(&mut self, ticket: Ticket, ctx: &StateContext) {
        if self.link_check.is_some() || self.stale || self.draft_lock().is_some() {
            return;
        }
        let (Some(loaded), Some(offer)) = (&self.loaded, self.open_offer(&ticket)) else {
            return;
        };
        if !loaded.offer_holds(offer) {
            self.renamed_links.use_press_by(ticket);
            self.error = Some(PageError::Own(LINKS_NOT_CHANGED.clone()));
            return;
        }
        self.link_check = Some(LinkCheck {
            revision: loaded.index().revision(),
            answer: loaded.check_links(offer.clone(), ctx),
            ticket,
        });
    }

    fn finish_link_check(&mut self, ctx: &StateContext, campaigns: &Campaigns) {
        let Some(check) = self.link_check.take() else {
            return;
        };
        if self.open_offer(&check.ticket).is_none()
            || self
                .loaded
                .as_ref()
                .is_none_or(|l| l.index().revision() != check.revision)
        {
            return;
        }
        let plan = match check.answer.try_recv() {
            Err(mpsc::TryRecvError::Empty) => {
                self.link_check = Some(check);
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.error = Some(PageError::Own(LOADING_STOPPED.clone()));
                return;
            }
            Ok(plan) => plan,
        };
        let Some(offer) = self.renamed_links.use_press_by(check.ticket) else {
            return;
        };
        let Some(plan) = plan else {
            self.error = Some(PageError::Own(LINKS_NOT_CHANGED.clone()));
            return;
        };
        let written = plan.write(|| {
            offer
                .source_unchanged()
                .then_some(())
                .ok_or_else(|| LINKS_NOT_CHANGED.as_str().to_owned())
        });
        match written {
            Ok(edits) => {
                let details = edits.report.words();
                if edits.files() == 0 {
                    self.error = (!details.is_empty()).then(|| details.into());
                    return;
                }
                self.kept
                    .files_changed(&design::results::FileEvent::Written(
                        edits.written_paths().collect(),
                    ));
                self.reload(ctx, campaigns);
                self.error = (!details.is_empty()).then_some(PageError::SkippedLinks(details));
                self.kept.link_edits.record(LinkResult {
                    owner: offer.owner,
                    source: offer.source,
                    edits,
                    old: offer.old,
                    new: offer.new,
                });
                self.content_changed
                    .reload(campaigns.active_campaign().map(|campaign| campaign.path));
            }
            Err(error) => self.error = Some(error.into()),
        }
    }

    fn can_restore_module(module: &Module) -> Result<(), PageError> {
        let found = local_module(&module.path).map_err(PageError::from)?;
        if found.id != module.id {
            return Err(PageError::Own(FOLDER_HOLDS_ANOTHER_PACKAGE.clone()));
        }
        Ok(())
    }

    fn still_unregistered(campaigns: &Campaigns, module: &Module) -> bool {
        campaigns.registered_module(module.id).is_none()
            && campaigns.unregistered_module(module.id) == Some(module)
    }

    fn undo_unregister(&mut self, campaigns: &mut Campaigns) {
        let Some(module) = self.kept.unregistered().cloned() else {
            return;
        };
        if !Self::still_unregistered(campaigns, &module) {
            let _ = self.kept.take_unregistered();
            self.error = Some(
                "The package registration changed. Nothing was undone."
                    .to_owned()
                    .into(),
            );
            return;
        }
        let result = Self::can_restore_module(&module)
            .and_then(|()| campaigns.register_module(module).map_err(PageError::from));
        match result {
            Ok(()) => {
                let _ = self.kept.take_unregistered();
                self.stale = true;
            }
            Err(error) => self.error = Some(error),
        }
    }

    fn use_copy(&mut self, owner: RegistrationOwner, campaigns: &Campaigns) {
        if let Some(registered) = self.registrations.get(&owner)
            && registered.value().check_campaign(campaigns).is_ok()
            && let Some(campaign) = campaigns.active_campaign()
            && self.rosters.get(&owner).is_none()
        {
            match registered.value().copy.use_in_rosters(&campaign) {
                Ok(edits) => {
                    self.error = None;
                    self.rosters.record(RostersUse {
                        owner,
                        edits,
                        blocked: false,
                    });
                    self.content_changed.reload(Some(campaign.path));
                    self.stale = true;
                    self.reconcile_registrations(campaigns);
                }
                Err(error) => self.error = Some(error.into()),
            }
        }
    }

    fn apply_footer_press(
        &mut self,
        Press { id, ticket }: Press<LibraryPress>,
        campaigns: &mut Campaigns,
    ) {
        let Some(ticket) = ticket else {
            return;
        };
        match id {
            LibraryPress::Undo => match self.kept.kind_by(&ticket) {
                Some(KeptKind::Unregistered) => self.undo_unregister(campaigns),
                Some(KeptKind::PackageUse) => self.undo_package_use(campaigns),
                Some(KeptKind::Manifest) => self.undo_manifest(),
                Some(KeptKind::Made) => {
                    if let Some(at) = self.kept.made_at(&ticket) {
                        self.undo_made(at, campaigns);
                    }
                }
                Some(KeptKind::Deleted) => {
                    if let Some(at) = self.kept.deleted_at(&ticket) {
                        self.undo_delete(at, campaigns);
                    }
                }
                None => {
                    if let Err(error) = self.undo_new_identity(ticket, campaigns) {
                        self.error = Some(error.into());
                    }
                }
                _ => {}
            },
            LibraryPress::UndoLinks => {
                let Some(owner) = self.open_link_owner() else {
                    return;
                };
                match self
                    .kept
                    .link_edits
                    .undo(&ticket, &owner.root)
                    .apply(|result| result.edits.undo())
                {
                    Ok((result, (restored, report))) => {
                        self.kept
                            .files_changed(&design::results::FileEvent::Written(
                                restored.iter().map(PathBuf::as_path).collect(),
                            ));
                        let details = report.words();
                        self.error =
                            (!details.is_empty()).then_some(PageError::SkippedLinks(details));
                        self.links_undone(result, campaigns)
                    }
                    Err(ByTicket::Failed(report)) => self.error = Some(report.words().into()),
                    Err(ByTicket::Gone) => {}
                }
            }
            LibraryPress::UndoRegistration => {
                if let Err(error) = self.undo_registration_by(ticket, campaigns) {
                    self.error = Some(error.into());
                }
            }
            LibraryPress::UseCopy => {
                if let Some(owner) = self
                    .registrations
                    .get_by(&ticket)
                    .map(|shown| design::results::Kept::owner(shown.value()))
                {
                    self.use_copy(owner, campaigns);
                }
            }
            LibraryPress::UndoRosters => {
                let registrations = &self.registrations;
                match self
                    .rosters
                    .undo(&ticket, &campaigns.active_id())
                    .apply(|source| {
                        let registration = registrations
                            .get(&source.owner)
                            .ok_or("The package registration changed.")?;
                        registration.value().check_campaign(campaigns)?;
                        source.edits.undo()
                    }) {
                    Ok((_, ())) => {
                        self.error = None;
                        self.rosters_undone(campaigns);
                    }
                    Err(ByTicket::Failed(error)) => self.error = Some(error.into()),
                    Err(ByTicket::Gone) => {}
                }
            }
            LibraryPress::UndoFight
            | LibraryPress::UpdateLinks
            | LibraryPress::FixHeading
            | LibraryPress::UseVital(..)
            | LibraryPress::Repair
            | LibraryPress::EditLine(_, _)
            | LibraryPress::SeparateEntry(_)
            | LibraryPress::SeparateEntries(_)
            | LibraryPress::CopyDependency(_) => {}
        }
    }

    fn links_undone(&mut self, result: LinkResult, campaigns: &Campaigns) {
        let LinkResult {
            owner,
            source,
            old,
            new,
            ..
        } = result;
        self.renamed_links.record(LinkOffer {
            owner,
            source,
            old,
            new,
        });
        self.stale = true;
        self.content_changed
            .reload(campaigns.active_campaign().map(|campaign| campaign.path));
    }

    fn rosters_undone(&mut self, campaigns: &Campaigns) {
        self.content_changed
            .reload(campaigns.active_campaign().map(|campaign| campaign.path));
        self.stale = true;
        self.reconcile_registrations(campaigns);
    }

    pub fn show_campaign_entries(&mut self) {
        self.scope = Scope::Campaign;
        self.search.clear();
        self.section = Section::All;
    }

    fn unregister(&mut self, module: Module, campaigns: &mut Campaigns) {
        let label = model::registered_label(&module, campaigns);
        match campaigns.unregister_module(&module) {
            Ok(()) => {
                self.kept.set_removal((module, label));
                self.scope = Scope::default();
                self.stale = true;
            }
            Err(e) => self.error = Some(e.into()),
        }
    }

    pub fn place(&self) -> Option<Place> {
        let current = self.open_note()?;
        Some(Place {
            owner: current.owner.key(),
            path: current.path.clone(),
            scope: self.scope,
            section: self.section,
            unreadable_kind: self.unreadable_kind,
            filter: self.filter.clone(),
            all_filter: self.all_filter.clone(),
            search_filter: self.search_filter.clone(),
            preview: !self.open_note?.by_dm(),
            search: self.search.clone(),
            list: self.list_place.clone(),
        })
    }

    pub fn set_list_place(&mut self, place: Option<design::list_place::ListPlace>) {
        if self.list_place != place {
            if self.list_place.is_some() {
                self.cancel_restore();
            }
            self.list_place = place;
        }
    }

    fn cancel_restore(&mut self) {
        if self.list_move == Some(model::ListMove::Restore) {
            self.list_move = None;
        }
        self.restore_list = None;
    }

    pub fn take_restore_list(&mut self) -> Option<design::list_place::ListPlace> {
        if self.list_move == Some(model::ListMove::Restore) {
            return None;
        }
        self.restore_list.take()
    }

    pub fn list_query(&self) -> Option<&ListQuery> {
        self.matches.as_ref().map(|(query, _)| query)
    }

    pub fn place_name(&self, place: &Place) -> Option<&str> {
        let loaded = self.loaded.as_ref()?;
        Some(loaded.notes.get(place.find(loaded)?)?.name())
    }

    pub fn place_source(&self, place: &Place) -> Option<String> {
        let loaded = self.loaded.as_ref()?;
        let note = loaded.notes.get(place.find(loaded)?)?;
        let source = note.owner.source();
        Some(match place.path.rsplit_once('/') {
            Some((folder, _)) => format!("{source} · {folder}"),
            None => source.to_owned(),
        })
    }

    pub fn has_place(&self, place: &Place) -> bool {
        self.loaded
            .as_ref()
            .is_none_or(|loaded| place.find(loaded).is_some())
    }

    pub fn settled(&self) -> bool {
        let Some(loaded) = &self.loaded else {
            return false;
        };
        self.pending.is_none()
            && self.list_move != Some(model::ListMove::Restore)
            && (!self.body_search.busy()
                || self
                    .selected_row
                    .is_some_and(|(at, row)| row.is_some() && self.selected() == Some(at))
                || self
                    .selected()
                    .is_none_or(|at| loaded.notes[at].is_manifest()))
    }

    pub fn shows(&self, place: &Place) -> bool {
        self.settled()
            && self.scope == place.scope
            && self.section == place.section
            && self.unreadable_kind == place.unreadable_kind
            && self.filter == place.filter
            && self.all_filter == place.all_filter
            && self.search_filter == place.search_filter
            && self
                .open_note
                .is_some_and(|open| open.by_dm() != place.preview)
            && self.search == place.search
            && self.list_place == place.list
            && self.loaded.as_ref().is_some_and(|loaded| {
                self.selected()
                    .and_then(|at| loaded.notes.get(at))
                    .is_some_and(|note| note.owner.key() == place.owner && note.path == place.path)
            })
    }

    pub fn open_place(&mut self, target: &Place) -> bool {
        let Some(index) = self.loaded.as_ref().and_then(|loaded| target.find(loaded)) else {
            return false;
        };
        if self.dirty() {
            if self.selected() != Some(index) {
                self.peek_file(index);
            }
            return false;
        }
        self.select(index);
        self.followed_entry();
        self.list_move = Some(model::ListMove::Restore);
        self.list_place = None;
        self.restore_list = target.list.clone();
        self.disk_change = None;
        let _ = self.kept.take_scope_notice();
        self.scope = target.scope;
        self.section = target.section;
        self.unreadable_kind = target.unreadable_kind;
        self.filter.clone_from(&target.filter);
        self.all_filter.clone_from(&target.all_filter);
        self.search_filter.clone_from(&target.search_filter);
        self.search.clone_from(&target.search);
        self.matches = None;
        true
    }

    fn save_selected(&mut self, file_gone: bool) {
        let Some((loaded, i)) = model::selection(self.loaded.as_mut(), self.open_note) else {
            return;
        };
        let note = &loaded.notes[i];
        let Some(root) = note.owner.root() else {
            return;
        };
        let mut file_gone = file_gone;
        if loaded.duplicates(i).is_empty()
            && (file_gone || note_path(root, &note.path).is_ok_and(|path| !path.exists()))
        {
            let moved = crate::content_workspace::note_id(&note.text)
                .map(|id| {
                    let mut owners = vec![note.owner.clone()];
                    for owner in &loaded.owners {
                        if !owners.contains(owner) {
                            owners.push(owner.clone());
                        }
                    }
                    for other in &loaded.notes {
                        if other.owner.root().is_some() && !owners.contains(&other.owner) {
                            owners.push(other.owner.clone());
                        }
                    }
                    let mut found = None;
                    for owner in owners {
                        let old = if owner == note.owner {
                            note.path.as_str()
                        } else {
                            ""
                        };
                        if let Some(root) = owner.root()
                            && let Some((path, text)) = moved_note(root, id, old)?
                        {
                            if found.is_some() {
                                return Err(PageError::Own(SEVERAL_FILES_CHOOSE_ONE.clone()));
                            }
                            found = Some((owner, path, text));
                        }
                    }
                    Ok(found)
                })
                .transpose();
            match moved {
                Ok(Some(Some((owner, path, text)))) => {
                    let (same, moved_to) = (loaded.notes[i].text.as_str() == text, path.clone());
                    if loaded.move_note(i, owner, path) == Moved::LoadAgain {
                        self.stale = true;
                    }
                    if !same {
                        self.disk_change = Some(DiskChange::Moved {
                            path: moved_to,
                            text: text.into(),
                        });
                        self.error = Some(PageError::Own(NOTE_CHANGED.clone()));
                        return;
                    }
                    file_gone = false;
                }
                Err(error) => {
                    self.error = Some(error);
                    return;
                }
                _ => {}
            }
        }
        let note = &loaded.notes[i];
        if note.manifest_gone
            && let Owner::Package(module) = &note.owner
        {
            let root = &module.path;
            match moved_note(root, module.id, &note.path) {
                Ok(Some((path, _))) => {
                    self.error = Some(PageError::Own(crate::sentence!(
                        "Not saved. This package’s manifest is now in {}. Reload from disk to open it there.",
                        path
                    )));
                    return;
                }
                Err(error) => {
                    self.error = Some(error);
                    return;
                }
                Ok(None) => {}
            }
            match read_disk(root, &note.path) {
                Ok(None) => file_gone = true,
                Ok(Some(text)) => {
                    self.disk_change = Some(DiskChange::Changed(text.into()));
                    return;
                }
                Err(fault) => {
                    self.disk_change = Some(DiskChange::Unreadable(fault));
                    return;
                }
            }
        }
        let Some(root) = note.owner.root().map(Path::to_path_buf) else {
            return;
        };
        let parsed = self.draft_parse.read(&note.path, &self.draft);
        let refused = loaded.draft_refusal(i, &parsed);
        #[allow(
            clippy::disallowed_methods,
            reason = "the Library editor owns this entry draft"
        )]
        let result = match &refused {
            Some(error) => Err(error.clone()),
            None => {
                let baseline = (!file_gone).then_some(note.text.as_str());
                splat_content_ui::file_act::save_entry(&root, &note.path, baseline, &self.draft)
            }
        };
        match result {
            Ok((entry, wrote)) => {
                self.kept
                    .files_changed(&design::results::FileEvent::written(wrote.act()));
                let owner = LinkOwner {
                    id: entry.id,
                    root: root.clone(),
                };
                self.kept.link_edits.owner_changed(&owner);
                self.renamed_links.owner_changed(&owner);
                if let Some(old) = &loaded.notes[i].entry
                    && old.name != entry.name
                    && entry.kind != "package"
                    && loaded.can_rename_links(i, &old.name, &entry.name)
                {
                    self.renamed_links.record(LinkOffer {
                        owner: entry.id,
                        source: OfferSource {
                            root: root.clone(),
                            path: loaded.notes[i].path.clone(),
                            text: self.draft.as_str().to_owned(),
                        },
                        old: old.name.clone(),
                        new: entry.name.clone(),
                    });
                }
                if entry.kind == "package"
                    && let Owner::Package(module) = &loaded.notes[i].owner
                {
                    self.renamed = Some((module.id, entry.name.clone()));
                    let id = module.id;
                    loaded.rename_package(id, &entry.name);
                }
                self.stale |= loaded.notes[i]
                    .entry
                    .as_ref()
                    .is_none_or(|old| old.id != entry.id);
                let text = self.draft.as_str().to_owned();
                loaded.edit(i, |note| {
                    note.entry = Some(entry);
                    note.text = crate::design::memo::Revised::new(text.into());
                    note.error = None;
                    note.manifest_gone = false;
                });
                self.matches = None;
                self.just_saved = true;
                self.save_failure = None;
                self.content_changed.saved(root, &loaded.notes[i]);
                self.followed_entry();
                self.error = None;
                self.repair_link = None;
            }
            Err(e) => match read_disk(&root, &note.path) {
                Err(fault) => {
                    self.disk_change = Some(DiskChange::Unreadable(fault));
                }
                Ok(text) if e == NOTE_CHANGED.as_str() => {
                    self.disk_change = Some(DiskChange::at_path(text));
                }
                Ok(_) if refused.is_none() => {
                    self.save_failure = Some(SaveFailure {
                        owner: note.owner.key(),
                        path: note.path.clone(),
                        revision: self.draft.key(),
                        reason: e,
                        read_only: note_path(&root, &note.path)
                            .ok()
                            .and_then(|path| ReadOnly::of(&root, &path)),
                    });
                }
                Ok(_) => {}
            },
        }
    }

    fn undo_package_use(&mut self, campaigns: &Campaigns) {
        enum NotUndone {
            Changed,
            Failed(String),
        }
        let Some(undo) = self.kept.package_use() else {
            return;
        };
        let result = campaigns
            .check_choice_undo(undo.campaign.id, &undo.campaign.path)
            .and_then(|()| CampaignDocument::load(&undo.campaign))
            .map_err(NotUndone::Failed)
            .and_then(|mut document| {
                if document.selections != undo.after {
                    return Err(NotUndone::Changed);
                }
                document.selections = undo.before.clone();
                document.save().map_err(NotUndone::Failed)
            });
        match result {
            Ok(()) => {
                self.error = None;
                let path = undo.campaign.path.clone();
                let _ = self.kept.take_package_use();
                self.stale = true;
                self.content_changed.reload(Some(path));
            }
            Err(NotUndone::Changed) => {
                let _ = self.kept.take_package_use();
                self.error = Some(PageError::Own(CHOICES_CHANGED.clone()));
            }
            Err(NotUndone::Failed(error)) => self.error = Some(error.into()),
        }
    }

    fn file_undo_ready(&mut self) -> bool {
        if let Some(reason) = self.undo_lock() {
            self.error = Some(PageError::Own(reason.clone()));
            return false;
        }
        true
    }

    fn undo_made(&mut self, at: usize, campaigns: &Campaigns) {
        use crate::content_workspace::MadeRefusal;
        if !self.kept.made()[at].made.belongs_to(campaigns) || !self.file_undo_ready() {
            return;
        }
        let made = &self.kept.made()[at].made;
        let folder = made.folder();
        match made.undo(campaigns) {
            Ok(()) => {
                let _ = self.kept.take_made(at);
                self.stale = true;
                self.content_changed.reload(folder);
                self.error = None;
            }
            Err(MadeRefusal::Changed(reason)) => {
                let _ = self.kept.take_made(at);
                self.error = Some(reason.into());
            }
            Err(MadeRefusal::Retry(reason)) => self.error = Some(reason.into()),
        }
    }

    fn delete_entry(&mut self) {
        use splat_campaign::file_batch::{FileAct, Print};
        let Some((loaded, i)) = model::selection(self.loaded.as_ref(), self.open_note) else {
            return;
        };
        let note = &loaded.notes[i];
        if !self.saved_is_draft(note) {
            return;
        }
        let Owner::Campaign(campaign) = &note.owner else {
            return;
        };
        let root = &campaign.path;
        let Ok(path) = note_path(root, &note.path) else {
            return;
        };
        if let Some(read_only) = ReadOnly::of(root, &path) {
            self.error = Some(read_only.delete_reason().to_owned().into());
            return;
        }
        let name = note.name().to_owned();
        let words = deleted_words(&name, &loaded.users_of(i));
        let campaign_path = campaign.path.clone();
        let scope =
            crate::content_workspace::EntryScope::Campaign(campaign.id, campaign_path.clone());
        let file = Loaded::file_key(note);
        match FileAct::delete_seen(
            &path,
            &Print::of(note.text.as_bytes()),
            splat_campaign::file_batch::Action::Write,
        ) {
            Ok(act) => {
                self.error = None;
                self.kept.set_deleted((path, act, words, name, scope, file));
                self.stale = true;
                self.content_changed.reload(Some(campaign_path));
            }
            Err(words) => self.error = Some(words.into()),
        }
    }

    fn undo_delete(&mut self, at: usize, campaigns: &Campaigns) {
        if !self.kept.deleted()[at].4.current(campaigns) || !self.file_undo_ready() {
            return;
        }
        let (path, act, _, _, _, file) = &self.kept.deleted()[at];
        let (path, file) = (path.clone(), file.clone());
        let mut taken = false;
        let result = act.undo_with(|_, refusal| {
            taken = refusal.changed();
            splat_campaign::file_batch::Action::RestoreEntry
        });
        self.error = match result {
            Ok(()) => {
                let _ = self.kept.take_deleted(at);
                self.open_after_load = Some(file);
                self.stale = true;
                self.content_changed
                    .reload(path.parent().map(Path::to_path_buf));
                None
            }
            Err(words) => {
                if taken {
                    let _ = self.kept.take_deleted(at);
                }
                Some(words.into())
            }
        };
    }

    pub fn copy_made(
        &mut self,
        made: crate::content_workspace::Made,
        name: String,
        destination: String,
    ) {
        self.error = None;
        self.kept.set_made(kept::MadeResult {
            made,
            words: crate::sentence!("Copied “{}” to {}.", name, destination),
            step: UndoStep::of(Verb::Copy, name).tell_apart(format!("to {destination}")),
        });
    }

    fn choose_entry(&mut self, module: &Module, entry: &Entry, campaigns: &Campaigns) {
        let Some(campaign) = campaigns.active_campaign() else {
            return;
        };
        let result = campaigns.choose_in_campaign(campaign.id, module.id, Some(entry.id));
        match result {
            Ok(choice) => {
                let made = crate::content_workspace::Made::choice(choice);
                self.error = None;
                self.kept.set_made(kept::MadeResult {
                    made,
                    words: crate::sentence!("{} is now chosen for this campaign.", entry.name),
                    step: PACKAGE_CHOICE_UNDO,
                });
                self.stale = true;
                self.reconcile_registrations(campaigns);
                self.content_changed.reload(Some(campaign.path));
            }
            Err(error) => self.error = Some(error.into()),
        }
    }

    fn undo_manifest(&mut self) {
        if !self.file_undo_ready() {
            return;
        }
        let Some(write) = self.kept.manifest() else {
            return;
        };
        match write.undo() {
            Ok(root) => {
                self.error = None;
                self.content_changed.reload(Some(root));
                let _ = self.kept.take_manifest();
                self.stale = true;
            }
            Err(error) => self.error = Some(error.into()),
        }
    }
}

#[cfg(feature = "test-support")]
#[path = "library/workflow_tests.rs"]
mod workflow_tests;
#[cfg(feature = "test-support")]
pub use workflow_tests::iter14_e_changed_files_end_every_undo_result;

#[cfg(test)]
#[path = "library/filter_tests.rs"]
mod filter_tests;

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;
    use crate::content_workspace::Catalogue;

    fn package() -> (tempfile::TempDir, Module) {
        let temp = tempfile::tempdir().unwrap();
        let module = create_module(&temp.path().join("package"), "Test", "test").unwrap();
        (temp, module)
    }

    fn loaded_page(loaded: Loaded) -> Library {
        Library {
            loaded: Some(loaded),
            ..Default::default()
        }
    }

    fn with_draft(loaded: Loaded, path: &str, words: String) -> Library {
        let at = loaded
            .notes
            .iter()
            .position(|note| note.path == path)
            .unwrap();
        let mut library = loaded_page(loaded);
        library.draft = words.into();
        library.set_open(Some(at));
        library
    }

    impl Library {
        fn catalogue(&self) -> &Loaded {
            self.loaded.as_ref().unwrap()
        }
    }

    #[test]
    fn users_of_names_each_kind_of_use_and_follows_an_edit() {
        let target = Uuid::from_u128(7);
        let note = |name: &str, fields: &str, body: &str| {
            let path = format!("{name}.md");
            let text = splat::content::formats::fixture(
                &path,
                &format!(
                    "splat_id: {}\nsplat_kind: item\nsplat_name: {name}\nsplat_item: {{category: gear}}\n{fields}",
                    if name == "Fireball" {
                        target
                    } else {
                        Uuid::new_v4()
                    }
                ),
                body,
            )
            .expect("a fixture note");
            Note::from_entry(
                Entry::parse(&path, &text).expect("it parses"),
                text,
                Owner::Builtin,
            )
        };
        let mut loaded = Loaded::fixture(vec![
            note("Fireball", "", "The spell.\n"),
            note("Needs", &format!("splat_requires:\n  - id: {target}\n"), ""),
            note("Links", "", "Cast [[Fireball]] here.\n"),
            note("Copy", &format!("splat_origin: {{id: {target}}}\n"), ""),
            note("Other", "", "Nothing here.\n"),
            Note {
                path: "Broken.md".into(),
                text: crate::design::memo::Revised::default(),
                entry: None,
                error: Some("Invalid YAML".into()),
                fault: None,
                manifest_gone: false,
                owner: Owner::Builtin,
            },
        ]);
        let users = loaded.users_of(0);
        assert_eq!(users.requires, ["Needs"], "a note that needs it is named");
        assert_eq!(users.links, ["Links"], "a note that links to it is named");
        assert_eq!(users.copies, ["Copy"], "a copy of it is named");
        assert_eq!(
            users.unread,
            ["Broken.md"],
            "a note that does not parse is named"
        );
        let _ = loaded.apply(NoteChange::Edit(2, note("Links", "", "No link now.\n")));
        let _ = loaded.apply(NoteChange::Edit(
            4,
            note("Other", "", "See [[fireball]].\n"),
        ));
        assert_eq!(
            loaded.users_of(0).links,
            ["Other"],
            "the index follows an edit"
        );
        let _ = loaded.apply(NoteChange::Remove(5));
        assert!(
            loaded.users_of(0).unread.is_empty(),
            "a removed note leaves the index"
        );
        let event = |participants: &str| {
            let text = format!(
                "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_name: Carnival\nsplat_type: event\nsplat_category: Fireball\nsplat_participants: [{participants}]\n---\n",
                Uuid::from_u128(8)
            );
            Note::from_entry(
                Entry::parse("Carnival.md", &text).unwrap(),
                text,
                Owner::Builtin,
            )
        };
        let _ = loaded.apply(NoteChange::Edit(4, event("Fireball")));
        assert_eq!(loaded.users_of(0).links, ["Carnival"]);
        let _ = loaded.apply(NoteChange::Edit(4, event("")));
        assert!(
            loaded.users_of(0).links.is_empty(),
            "A category is not a link"
        );
    }

    #[test]
    fn duplicate_checks_keep_id_key_matches_and_refresh_after_edits() {
        for (kind, word) in [("rule", "Rule"), ("effect", "Effect")] {
            let text = note_text("Watch Orders", kind, None);
            assert!(!text.contains(&format!("## {word}\n")), "{text}");
            assert!(text.contains("\n# Watch Orders\n\nDescribe "), "{text}");
            assert!(
                text[model::body_start(&text)..].starts_with("Describe "),
                "the caret starts at the entry's words: {text}"
            );
            let crlf = text.replace('\n', "\r\n");
            for other in [
                crlf.clone(),
                format!("\u{feff}{text}"),
                format!("\u{feff}{crlf}"),
            ] {
                assert!(
                    other[model::body_start(&other)..].starts_with("Describe "),
                    "the caret starts at the entry's words: {other:?}"
                );
            }
        }
        assert_eq!(model::body_start("---\nsplat_id: x\n---"), 19);
        let base = Entry::parse("Rule.md", &note_text("Rule", "rule", None)).unwrap();
        let mut loaded = Loaded::default();
        for (id, key) in [
            (1, Some("test:a")),
            (2, Some("test:a")),
            (1, Some("test:b")),
            (3, Some("test:b")),
            (1, Some("test:a")),
            (4, None),
            (5, None),
        ] {
            let mut entry = base.clone();
            entry.id = Uuid::from_u128(id);
            entry.key = key.map(str::to_owned);
            let path = format!("{}.md", loaded.notes.len());
            loaded.notes.fixture_mut().push(Note {
                path,
                text: crate::design::memo::Revised::default(),
                entry: Some(entry),
                error: None,
                fault: None,
                manifest_gone: false,
                owner: Owner::Builtin,
            });
        }
        loaded.notes.fixture_mut().push(Note {
            path: "Broken.md".into(),
            text: crate::design::memo::Revised::default(),
            entry: None,
            error: Some("Invalid YAML".into()),
            fault: None,
            manifest_gone: false,
            owner: Owner::Builtin,
        });
        let check = |loaded: &Loaded| {
            let mut ids = std::collections::HashSet::new();
            for (at, note) in loaded.notes.iter().enumerate() {
                let expected: Vec<_> = loaded
                    .notes
                    .iter()
                    .enumerate()
                    .filter_map(|(other, candidate)| {
                        let target = note.entry.as_ref()?;
                        let candidate = candidate.entry.as_ref()?;
                        (at != other
                            && (target.id == candidate.id
                                || (target.key.is_some() && target.key == candidate.key)))
                            .then_some(other)
                    })
                    .collect();
                assert_eq!(loaded.duplicates(at), expected);
                if !expected.is_empty() {
                    ids.insert(note.entry.as_ref().unwrap().id);
                }
            }
            assert_eq!(loaded.duplicate_ids(), &ids);
        };
        check(&loaded);
        for (at, note) in loaded.notes.fixture_mut().iter_mut().enumerate() {
            if let Some(entry) = &mut note.entry {
                entry.id = Uuid::from_u128(at as u128 + 10);
                entry.key = None;
            }
        }
        loaded.fixture_changed();
        check(&loaded);
    }

    #[test]
    fn i20_c1_stat_flags_reach_list_subtitles_and_header_count() {
        let dir = tempfile::tempdir().unwrap();
        let module = create_module(&dir.path().join("book"), "Book", "book").unwrap();
        for (name, kind, table) in [
            (
                "Wolf",
                "creature",
                "## Stat block\n\n| Stat | Value |\n| --- | --- |\n| Hit Points | about twenty |\n",
            ),
            (
                "Spark",
                "spell",
                "## Spell\n\n| Field | Value |\n| --- | --- |\n| Level | many |\n",
            ),
            (
                "Bear",
                "creature",
                "## Stat block\n\n| Stat | Value |\n| --- | --- |\n| Armor Class | thick fur |\n| Hit Points | about forty |\n",
            ),
        ] {
            fs::write(module.path.join(format!("{name}.md")), format!(
                "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: {kind}\nsplat_name: {name}\n---\n\n{table}", Uuid::new_v4()
            )).unwrap();
        }
        let mut loaded = load(Some(&module)).unwrap();
        loaded.refresh_diagnostics();
        for name in ["Wolf", "Spark"] {
            let at = loaded
                .notes
                .iter()
                .position(|note| note.name() == name)
                .unwrap();
            assert!(loaded.subtitles()[at].contains("1 value not read"));
        }
        let bear = loaded
            .notes
            .iter()
            .position(|note| note.name() == "Bear")
            .unwrap();
        assert!(
            loaded.subtitles()[bear].contains("2 values not read"),
            "{}",
            loaded.subtitles()[bear]
        );
        let library = loaded_page(loaded);
        assert_eq!(
            issues_word(&library, None),
            Some("3 files need fixing".to_owned())
        );
        let diagnostics = &library.catalogue().diagnostic_texts();
        assert!(diagnostics.iter().any(|s| s.starts_with("Wolf.md: Line ")
            && s.contains(": Hit Points “about twenty” was not read")));
        assert!(
            diagnostics
                .iter()
                .any(|s| s.starts_with("Spark.md: Line ")
                    && s.contains(": Level “many” was not read"))
        );
    }

    #[test]
    fn broken_links_count_in_the_header_once() {
        let dir = tempfile::tempdir().unwrap();
        let module = create_module(&dir.path().join("book"), "Book", "book").unwrap();
        let note = |name: &str, kind: &str, body: &str| {
            fs::write(
                module.path.join(format!("{name}.md")),
                format!(
                    "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: {kind}\nsplat_name: {name}\n---\n\n{body}",
                    Uuid::new_v4()
                ),
            )
            .unwrap();
        };
        note("Linker", "rule", "See [[Gone Page]].\n");
        note("Fine", "rule", "See [[Linker]].\n");
        note(
            "Both",
            "creature",
            "## Stat block\n\n| Stat | Value |\n| --- | --- |\n| Hit Points | about twenty |\n\n[[Gone Too]]\n",
        );
        fs::write(
            module.path.join("Unreadable.md"),
            "---\nsplat_kind: [\n---\n",
        )
        .unwrap();
        let mut loaded = load(Some(&module)).unwrap();
        loaded.refresh_diagnostics();
        let index = std::sync::Arc::new(
            crate::lookup::ContentIndex::load(std::slice::from_ref(&module), None).unwrap(),
        );
        let mut campaigns = Campaigns::at(dir.path().join("settings.json"));
        campaigns.register_module(module.clone()).unwrap();
        let ctx = StateContext::new();
        ctx.set(splat_content_ui::requests::LINK_INDEX, index.clone());
        let mut page = Library::default();
        let walks = content::work::folders_walked();
        let made = ISSUE_ROWS_MADE.get();
        let subtitled = SUBTITLED.get();
        page.refresh_destination(&module.path, &ctx, &campaigns);
        page.begin(&ctx, &mut campaigns);
        page.wait_for_load();
        page.begin(&ctx, &mut campaigns);
        assert_eq!(
            issues_word(&page, Some(&index)).as_deref(),
            Some("3 files need fixing")
        );
        page.list_view(&campaigns, Some(&index), false, 1200.0)
            .unwrap();
        page.entry_row(0, Some(&index)).unwrap();
        page.begin(&ctx, &mut campaigns);
        assert_eq!(
            (
                page.loading(),
                content::work::folders_walked() - walks,
                ISSUE_ROWS_MADE.get() - made,
                SUBTITLED.get() - subtitled
            ),
            (false, 0, 0, 0),
            "no second load, folder walk, header build or subtitle pass on the first frames"
        );
        page.reload(&ctx, &campaigns);
        page.wait_for_load();
        page.refresh_destination(&module.path, &ctx, &campaigns);
        page.begin(&ctx, &mut campaigns);
        assert!(
            page.loading() && !page.loaded(),
            "a change during a load replaces its result immediately"
        );
        page.wait_for_load();
        page.begin(&ctx, &mut campaigns);
        assert!(page.loaded() && !page.loading());
        let names = |loaded: &Loaded, notes: Vec<(usize, usize)>| -> Vec<String> {
            notes
                .into_iter()
                .map(|(at, _)| loaded.notes[at].name().to_owned())
                .collect()
        };
        assert_eq!(
            names(&loaded, loaded.broken_link_notes(&index)),
            ["Both", "Linker"]
        );
        let fine = loaded
            .notes
            .iter()
            .position(|n| n.name() == "Fine")
            .unwrap();
        loaded.notes.fixture_mut()[fine]
            .entry
            .as_mut()
            .unwrap()
            .body = "See [[Nowhere]] and [[Nor Here]].\n".into();
        assert_eq!(loaded.broken_link_notes(&index).len(), 2);
        loaded.fixture_changed();
        assert_eq!(
            names(&loaded, loaded.broken_link_notes(&index)),
            ["Both", "Fine", "Linker"]
        );
        assert_eq!(
            loaded
                .broken_link_notes(&index)
                .iter()
                .map(|&(_, count)| count)
                .collect::<Vec<_>>(),
            [1, 2, 1]
        );
        loaded.notes.fixture_mut()[fine]
            .entry
            .as_mut()
            .unwrap()
            .body = "See [[Linker]].\n".into();
        let other = std::sync::Arc::new(
            crate::lookup::ContentIndex::load(std::slice::from_ref(&module), None).unwrap(),
        );
        assert_eq!(loaded.broken_link_notes(&other).len(), 2);

        let mut library = loaded_page(loaded);
        assert_eq!(
            issues_word(&library, Some(&other)),
            Some("3 files need fixing".to_owned())
        );
        let made = || crate::library::ISSUE_ROWS_MADE.get();
        let before = made();
        let frame = || {
            library
                .header(&Campaigns::default(), Some(&other), true)
                .issues
                .expect("the header has issues")
        };
        let (first, second) = (frame(), frame());
        assert!(
            made() == before
                && std::sync::Arc::strong_count(&first.links) > 2
                && std::sync::Arc::strong_count(&second.lines) > 2,
            "a quiet frame makes no issue row ({} made)",
            made() - before
        );
        let (link, _) = first.links.iter().next().unwrap();
        drop((first, second));
        let edited = library.catalogue().notes.len() - 1;
        library.loaded.as_mut().unwrap().edit(edited, |_| {});
        library.open_broken(link, Some(&other));
        assert_eq!(
            library.selected(),
            None,
            "a press on old rows opens nothing"
        );
        let (link, _) = library
            .header(&Campaigns::default(), Some(&other), true)
            .issues
            .expect("the header has issues")
            .links
            .iter()
            .next()
            .unwrap();
        library.open_broken(link, Some(&other));
        assert!(
            library.selected().is_some(),
            "a press on the rows now opens its note"
        );
    }

    fn issues_word(
        library: &Library,
        index: Option<&std::sync::Arc<crate::lookup::ContentIndex>>,
    ) -> Option<String> {
        library
            .header(&Campaigns::default(), index, true)
            .issues
            .map(|issues| issues.word)
    }

    #[test]
    fn iter13_e_files_to_fix_count_by_owner_and_path() {
        let dir = tempfile::tempdir().unwrap();
        let ashen = create_module(&dir.path().join("ashen"), "Ashen Marches", "ashen").unwrap();
        let ember = create_module(&dir.path().join("ember"), "Ember Coast", "ember").unwrap();
        let write = |module: &Module, path: &str, kind: &str, extra: &str, body: &str| {
            let full = module.path.join(path);
            fs::create_dir_all(full.parent().unwrap()).unwrap();
            fs::write(
                full,
                format!(
                    "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: {kind}\nsplat_name: Watch\n{extra}---\n\n{body}",
                    Uuid::new_v4()
                ),
            )
            .unwrap();
        };
        write(&ashen, "Rules/Watch.md", "rule", "", "See [[Gone Page]].\n");
        let item = splat::content::formats::fixture("Rules/Watch.md", &format!("splat_id: {}\nsplat_kind: item\nsplat_key: ember:items/watch\n\
                 splat_name: Watch\nsplat_item: {{category: gear}}\nsplat_requires:\n  - key: nowhere:items/gone\n", Uuid::new_v4()), "\nSee [[Gone Page]].\n")
        .expect("schema-2 fixture");
        fs::create_dir_all(ember.path.join("Rules")).unwrap();
        fs::write(ember.path.join("Rules/Watch.md"), item).unwrap();
        write(
            &ashen,
            "Both.md",
            "creature",
            "",
            "## Stat block\n\n| Stat | Value |\n| --- | --- |\n| Hit Points | about twenty |\n\n[[Gone Too]]\n",
        );
        let modules = [ashen.clone(), ember.clone()];
        let loaded = load_all(&modules, None).unwrap();
        let index = std::sync::Arc::new(crate::lookup::ContentIndex::load(&modules, None).unwrap());
        let broken = loaded.broken_link_notes(&index);
        let watch = |module: &Module| {
            loaded
                .notes
                .iter()
                .find(|n| n.owner.is_package(module.id) && n.path == "Rules/Watch.md")
                .unwrap()
        };
        let both = loaded.notes.iter().find(|n| n.path == "Both.md").unwrap();
        let mut broken_files: Vec<_> = broken
            .iter()
            .map(|&(at, _)| loaded.file_label(&loaded.notes[at]))
            .collect();
        broken_files.sort();
        assert_eq!(
            broken_files,
            [
                "Ashen Marches · Rules/Watch.md",
                "Both.md",
                "Ember Coast · Rules/Watch.md"
            ]
        );
        let unresolved: Vec<_> = loaded
            .diagnostics()
            .filter(|d| d.text.contains("nowhere:items/gone"))
            .collect();
        assert_eq!(unresolved.len(), 1, "{:?}", loaded.diagnostic_texts());
        assert_eq!(
            unresolved[0].file,
            (OwnerKey::Package(ember.id), "Rules/Watch.md".to_owned())
        );
        assert!(
            unresolved[0]
                .text
                .starts_with("Ember Coast · Rules/Watch.md: "),
            "{}",
            unresolved[0].text
        );
        assert!(loaded.has_problem(watch(&ember)));
        assert!(!loaded.has_problem(watch(&ashen)));
        assert!(loaded.has_problem(both));
        assert!(
            loaded
                .diagnostic_texts()
                .iter()
                .any(|text| text.starts_with("Both.md: Line") && text.contains(": Hit Points"))
        );
        assert_eq!(loaded.files_to_fix(&broken, None), 3);
        assert!(!loaded.link_faults_only.contains(&Loaded::file_key(both)));
        assert!(
            !loaded
                .link_faults_only
                .contains(&Loaded::file_key(watch(&ember)))
        );
        assert!(
            !loaded.unreadable_counted,
            "warnings only: the count stays amber"
        );

        let library = loaded_page(loaded);
        assert_eq!(
            issues_word(&library, Some(&index)),
            Some("3 files need fixing".to_owned())
        );

        let copy =
            create_module(&dir.path().join("ashen-copy"), "Ashen Marches", "ashcopy").unwrap();
        write(&copy, "Rules/Watch.md", "rule", "", "See [[Gone Page]].\n");
        let modules = [ashen.clone(), ember.clone(), copy.clone()];
        let loaded = load_all(&modules, None).unwrap();
        let index = std::sync::Arc::new(crate::lookup::ContentIndex::load(&modules, None).unwrap());
        let broken = loaded.broken_link_notes(&index);
        let mut broken_files: Vec<_> = broken
            .iter()
            .map(|&(at, _)| loaded.file_label(&loaded.notes[at]))
            .collect();
        broken_files.sort();
        assert_eq!(
            broken_files,
            [
                "Ashen Marches · ashen-copy/Rules/Watch.md",
                "Ashen Marches · ashen/Rules/Watch.md",
                "Both.md",
                "Ember Coast · Rules/Watch.md"
            ]
        );
        assert_eq!(loaded.files_to_fix(&broken, None), 4);

        let gone = [
            create_module(&dir.path().join("lost-one"), "Lost Book", "lostone").unwrap(),
            create_module(&dir.path().join("lost-two"), "Lost Book", "losttwo").unwrap(),
        ];
        for module in &gone {
            fs::remove_dir_all(&module.path).unwrap();
        }
        let loaded = load_all(&gone, None).unwrap();
        assert_eq!(
            loaded.files_to_fix(&[], None),
            2,
            "{:?}",
            loaded.diagnostic_texts()
        );
        let texts = loaded.diagnostic_texts();
        assert!(
            texts
                .iter()
                .any(|text| text.starts_with("Lost Book · lost-one/: ")),
            "{texts:?}"
        );
        assert!(
            texts
                .iter()
                .any(|text| text.starts_with("Lost Book · lost-two/: ")),
            "{texts:?}"
        );
    }

    #[test]
    fn iter13_e_about_row_warns_for_a_counted_manifest_problem() {
        let dir = tempfile::tempdir().unwrap();
        let module = create_module(&dir.path().join("ember"), "Emberfall", "ember").unwrap();
        let manifest_path = module.path.join("Package.md");
        let clean = fs::read_to_string(&manifest_path).unwrap();
        let about = |loaded: &Loaded| {
            let manifest = loaded.notes.iter().find(|n| n.is_manifest()).unwrap();
            manifest.about_label(loaded.has_problem(manifest))
        };
        let loaded = load_all(std::slice::from_ref(&module), None).unwrap();
        assert_eq!(loaded.diagnostic_texts(), Vec::<&str>::new());
        assert_eq!(about(&loaded), "About Emberfall");
        let heading = clean
            .lines()
            .find(|line| line.starts_with("# "))
            .expect("the manifest has a first heading");
        fs::write(&manifest_path, clean.replacen(heading, "# Ember Notes", 1)).unwrap();
        let loaded = load_all(std::slice::from_ref(&module), None).unwrap();
        let manifest = loaded.notes.iter().find(|n| n.is_manifest()).unwrap();
        assert!(manifest.error.is_none());
        assert_eq!(loaded.files_to_fix(&[], None), 1);
        assert_eq!(about(&loaded), format!("{} About Emberfall", icons::WARN));
    }

    fn navigation_library() -> Library {
        let notes = ["First", "Second", "Destination"]
            .into_iter()
            .map(|name| {
                let text = note_text(name, "rule", None);
                Note {
                    path: if name == "Destination" {
                        "Destination.md".into()
                    } else {
                        "Rule.md".into()
                    },
                    entry: Some(Entry::parse("Rule.md", &text).unwrap()),
                    text: crate::design::memo::Revised::new(text.into()),
                    error: None,
                    fault: None,
                    manifest_gone: false,
                    owner: Owner::Package(Module {
                        id: Uuid::new_v4(),
                        name: name.into(),
                        path: name.into(),
                    }),
                }
            })
            .collect();
        loaded_page(Loaded::fixture(notes))
    }

    #[test]
    fn a_followed_link_opens_its_entry_by_id_after_a_reload() {
        let notes = |names: &[&str]| -> Vec<Note> {
            names
                .iter()
                .map(|name| {
                    let text = note_text(name, "rule", None);
                    let path = format!("{name}.md");
                    Note::from_entry(Entry::parse(&path, &text).unwrap(), text, Owner::Builtin)
                })
                .collect()
        };
        let mut drawn = notes(&["Alpha", "Beta", "Gamma"]);
        let id = |note: &Note| note.entry.as_ref().unwrap().id;
        let path = |note: &Note| note.entry.as_ref().unwrap().path.clone();
        let (alpha, gamma) = (id(&drawn[0]), id(&drawn[2]));
        let (alpha_path, gamma_path) = (path(&drawn[0]), path(&drawn[2]));
        assert_ne!(alpha, gamma);
        drawn.remove(0);
        let mut library = loaded_page(Loaded::fixture(drawn));
        library.open_link_to(gamma, &gamma_path, None);
        assert_eq!(
            library.open_name(),
            Some("Gamma"),
            "the entry the link named"
        );
        library.open_link_to(alpha, &alpha_path, None);
        assert_eq!(
            library.open_name(),
            Some("Gamma"),
            "a gone entry opens nothing"
        );
        let mut copy = notes(&["Gamma copy"]).remove(0);
        if let Some(entry) = copy.entry.as_mut() {
            entry.id = gamma;
        }
        let copy_path = path(&copy);
        let mut loaded = library.loaded.take().unwrap();
        loaded.notes.fixture_mut().insert(0, copy);
        loaded.fixture_changed();
        library.loaded = Some(loaded);
        library.set_open(None);
        library.open_link_to(gamma, &gamma_path, None);
        assert_eq!(
            library.open_name(),
            Some("Gamma"),
            "the file the link was drawn for"
        );
        library.open_link_to(gamma, &copy_path, None);
        assert_eq!(
            library.open_name(),
            Some("Gamma copy"),
            "the copy by its own file"
        );
        library.open_link_to(gamma, "Renamed.md", None);
        assert_eq!(
            library.open_name(),
            Some("Gamma copy"),
            "a file that is no longer the entry's opens nothing"
        );
        let package = |name: &str| {
            Owner::Package(Module {
                id: Uuid::new_v4(),
                name: name.into(),
                path: name.into(),
            })
        };
        let copies: Vec<Note> = ["Watch One", "Watch Two"]
            .into_iter()
            .map(|name| {
                let mut note = notes(&[name]).remove(0);
                note.path = "Spells/Watch.md".into();
                if let Some(entry) = note.entry.as_mut() {
                    entry.id = gamma;
                    entry.path = "Spells/Watch.md".into();
                }
                note.owner = package(name);
                note
            })
            .collect();
        let second = format!("{:?}", copies[1].owner.key());
        library.loaded = Some(Loaded::fixture(copies));
        library.set_open(None);
        library.open_link_to(gamma, "Spells/Watch.md", Some(&second));
        assert_eq!(
            library.open_name(),
            Some("Watch Two"),
            "the copy in the package the link was drawn from"
        );
        library.draft.push_str("\nChanged.");
        library.peek = None;
        library.open_link(0);
        assert_eq!(
            library.peek,
            model::entry_file(&library.catalogue().notes[0]).map(Peek::File),
            "Lookup receives the selected file, including its owner"
        );
    }

    #[test]
    fn iter2_d_copied_folder_blocks_add_until_the_path_changes() {
        let folder = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let mut library = Library {
            package: Packages {
                path: folder.path().display().to_string(),
                copy: Some(Module {
                    id: Uuid::new_v4(),
                    name: "Copied package".into(),
                    path: folder.path().canonicalize().unwrap(),
                }),
                ..Default::default()
            },
            loaded: Some(Loaded::default()),
            ..Default::default()
        };
        let campaigns = Campaigns::default();
        let form = library.package_form_view(&campaigns);
        assert!(form.add_blocked.is_some() && form.copy.is_some());
        library.toggle_package_form();
        library.open_copy_name();
        library.set_copy_name("East Marches");
        library.set_package_name("High Forest");
        let mut drafts = splat_content::recovery::Drafts::default();
        library.recover(&mut drafts, &campaigns);
        drafts.restart();
        library = Library::default();
        library.recover(&mut drafts, &campaigns);
        let form = library.package_form_view(&campaigns);
        assert_eq!(form.name, "High Forest");
        let copy = form.copy.expect("the copied folder survives restart");
        assert!(library.form == Form::Packages && copy.naming);
        assert_eq!(copy.name, "East Marches");
        library.set_package_path(&other.path().display().to_string());
        let form = library.package_form_view(&campaigns);
        assert_eq!(form.add_blocked, None);
        assert!(form.copy.is_none() && library.package.copy.is_none());
        assert_eq!(form.browse_blocked, None);
        let (_loading, rx) = mpsc::channel();
        library.pending = Some(rx);
        let form = library.package_form_view(&campaigns);
        assert_eq!(
            form.browse_blocked.as_deref(),
            Some("Browse waits for the reason below.")
        );
        assert_eq!(
            form.add_blocked.as_deref(),
            Some("Wait for the Library to load."),
            "the reason it points to"
        );
        library.pending = None;
        assert_eq!(library.package_form_view(&campaigns).browse_blocked, None);
    }

    #[test]
    fn iter2_d_about_selects_its_own_navigation_row() {
        let mut library = navigation_library();
        let owner = library.catalogue().notes[0].owner.clone();
        let package = owner.package_id().unwrap();
        let text = note_text("First", "package", Some("first"));
        library.loaded.as_mut().unwrap().notes.fixture_mut()[0] =
            Note::from_entry(Entry::parse("Package.md", &text).unwrap(), text, owner);
        library.loaded.as_mut().unwrap().notes.fixture_mut()[1].owner =
            library.catalogue().notes[0].owner.clone();
        library.loaded.as_mut().unwrap().fixture_changed();
        library.scope = Scope::Package(package);
        let campaigns = Campaigns::default();
        let marks = |library: &mut Library| {
            let list = library
                .list_view(&campaigns, None, false, 1920.0)
                .expect("loaded");
            let (index, label, about) = list.about.expect("the About row");
            assert_eq!(label, "About First");
            let all = list
                .groups
                .iter()
                .flat_map(|group| &group.rows)
                .find(|row| row.section == Section::All)
                .expect("the All kinds row");
            (index, about, all.selected)
        };
        let (about, ..) = marks(&mut library);
        library.open_about(about);
        assert_eq!(marks(&mut library), (about, true, false));
        library.choose_section(Section::All, None);
        assert_eq!(marks(&mut library), (about, false, true));

        let row = library.entry_row(0, None).expect("a row").note;
        library.set_open(None);
        let notes = library.catalogue().notes.to_vec();
        library.loaded = Some(Loaded::fixture(notes));
        library.open_about(about);
        library.press_entry(row);
        assert_eq!(
            library.selected(),
            None,
            "a press drawn before a load opens nothing"
        );
    }

    #[test]
    fn link_updates_stop_when_a_name_or_filename_is_ambiguous() {
        let mut library = navigation_library();
        let loaded = library.loaded.as_mut().unwrap();
        assert!(loaded.can_rename_links(0, "First", "New name"));
        assert!(!loaded.can_rename_links(0, "First", "Second"));
        loaded.edit(1, |note| note.path = "Elsewhere/FIRST.md".into());
        assert!(!loaded.can_rename_links(0, "First", "New name"));
        loaded.edit(1, |note| {
            note.path = "Second.md".into();
            note.entry.as_mut().unwrap().name = "First".into();
        });
        assert!(!loaded.can_rename_links(0, "First", "New name"));

        loaded.edit(1, |note| {
            note.text = design::memo::Revised::new("Watch [[Other]] and [[Watchtower]]".into());
        });
        let scans = || RENAME_LINK_SCANS.get();
        let start = scans();
        let parsed = || crate::link_rename::PARSED.get();
        let baseline = parsed();
        let before = loaded.rename_link_count("Watch", "Ward");
        assert_eq!(parsed(), baseline, "no link means no rename parse");
        assert_eq!(scans(), start + 1);
        assert_eq!(loaded.rename_link_count("Watch", "Ward"), before);
        assert_eq!(scans(), start + 1, "an unchanged frame reads no note");
        let linker = loaded
            .notes
            .iter()
            .position(|note| note.owner.root().is_some())
            .expect("fixture: a note in a folder");
        loaded.edit(linker, |note| {
            note.text.revise(|text| {
                *text = format!("{text}\nSee [[Watch]].\n").into();
                crate::design::memo::Changed::Yes
            });
        });
        assert_eq!(loaded.rename_link_count("Watch", "Ward"), before + 1);
        assert_eq!(scans(), start + 2, "an edited note is counted again");
        assert_eq!(parsed() - baseline, 1, "only the changed linker was parsed");
        let last = loaded.notes.len() - 1;
        loaded.edit(last, |note| {
            note.entry = None;
            note.text = design::memo::Revised::new("---\nref: '[[wATCH#Gate|Door]]'\n---\n".into());
        });
        assert_eq!(loaded.rename_link_count("Watch", "Ward"), 2);
        loaded.apply(NoteChange::Remove(linker));
        assert_eq!(loaded.rename_link_count("Watch", "Ward"), 1);
        loaded.edit(linker, |note| note.owner = Owner::Builtin);
        assert_eq!(loaded.rename_link_count("Watch", "Ward"), 0);
    }

    #[test]
    fn link_check_keeps_changed_files_and_rejects_a_stale_offer() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_owned();
        let module = Module {
            id: Uuid::new_v4(),
            name: "Book".into(),
            path: root.clone(),
        };
        let note = |name: &str, body: &str| {
            let path = format!("{name}.md");
            let text = format!("{}\n{body}\n", note_text(name, "rule", None));
            fs::write(root.join(&path), &text).unwrap();
            Note::from_entry(
                Entry::parse(&path, &text).unwrap(),
                text,
                Owner::Package(module.clone()),
            )
        };
        let source = note("Ward", "");
        let target = note("Pier", "[[Watch]]");
        let other = note("Road", "[[Watch]]");
        let offer = LinkOffer {
            owner: source.entry.as_ref().unwrap().id,
            old: "Watch".into(),
            new: "Ward".into(),
            source: OfferSource {
                root: root.clone(),
                path: source.path.clone(),
                text: source.text.to_string(),
            },
        };
        let owner = LinkOwner {
            id: offer.owner,
            root: root.clone(),
        };
        let mut loaded = Loaded::fixture(vec![source, target, other, note("Book", "No link.")]);
        loaded.owners.push(Owner::Package(module.clone()));
        loaded.owners.push(Owner::Package(Module {
            id: Uuid::new_v4(),
            name: "Missing".into(),
            path: root.join("missing"),
        }));
        let mut library = loaded_page(loaded);
        let ctx = StateContext::new();
        let mut campaigns = Campaigns::at(root.join("settings.json"));
        campaigns.register_module(module.clone()).unwrap();
        library.open_entry(0);
        let press = |library: &mut Library, campaigns: &mut Campaigns| {
            let ticket = library.renamed_links.record_ticketed(offer.clone());
            let parsed = crate::link_rename::PARSED.get();
            library.press_footer(
                Press {
                    id: LibraryPress::UpdateLinks,
                    ticket: Some(ticket),
                },
                &ctx,
                campaigns,
            );
            library.wait_for_load();
            assert_eq!(
                crate::link_rename::PARSED.get(),
                parsed,
                "the press parses no note"
            );
            assert!(
                fs::read_to_string(root.join("Pier.md"))
                    .unwrap()
                    .contains("[[Watch]]"),
                "the worker writes nothing"
            );
        };
        press(&mut library, &mut campaigns);
        library.cancel_link_check();
        library.begin(&ctx, &mut campaigns);
        assert!(library.renamed_links.get(&owner).is_some());
        assert!(library.kept.link_edits.is_empty());

        press(&mut library, &mut campaigns);
        library.open_entry(1);
        library.begin(&ctx, &mut campaigns);
        assert!(library.error.is_none());
        assert!(
            library.renamed_links.get(&owner).is_some(),
            "another reader cannot use the offer"
        );
        library.open_entry(0);

        press(&mut library, &mut campaigns);
        library
            .loaded
            .as_mut()
            .unwrap()
            .edit(3, |note| note.path = "Moved.md".into());
        library.begin(&ctx, &mut campaigns);
        assert!(
            library.renamed_links.get(&owner).is_some(),
            "a catalogue change cancels the check"
        );

        press(&mut library, &mut campaigns);
        library.renamed_links.record(offer.clone());
        library.begin(&ctx, &mut campaigns);
        assert!(
            library.kept.link_edits.is_empty(),
            "a replaced offer cannot write"
        );

        let duplicate = note("Watch", "");
        press(&mut library, &mut campaigns);
        library.begin(&ctx, &mut campaigns);
        assert!(
            library.error.take().is_some(),
            "a new file took the old name"
        );
        fs::remove_file(root.join(duplicate.path)).unwrap();
        press(&mut library, &mut campaigns);
        fs::write(root.join("Ward.md"), "Outside change").unwrap();
        library.begin(&ctx, &mut campaigns);
        assert!(
            library.error.take().is_some(),
            "the source changed after the check"
        );
        fs::write(root.join("Ward.md"), &offer.source.text).unwrap();
        let targets = ["Pier.md", "Road.md"];
        let link_result = || {
            let files = targets.map(|path| {
                let text = fs::read_to_string(root.join(path)).unwrap();
                (root.clone(), path.into(), text.clone(), text)
            });
            LinkResult {
                owner: Uuid::new_v4(),
                source: offer.source.clone(),
                edits: crate::link_rename::LinkEdits::fixture(files.into()),
                old: "Ash".into(),
                new: "Oak".into(),
            }
        };
        let prior = |page: &mut Library, campaigns: &Campaigns| {
            for path in targets {
                let text = fs::read_to_string(root.join(path)).unwrap();
                let (_, wrote) =
                    splat_content_ui::file_act::save_entry(&root, path, Some(&text), &text)
                        .unwrap();
                let made = crate::content_workspace::Made::new(wrote.into_act(), &root, campaigns);
                page.copy_made(made, path.into(), "Book".into());
            }
            page.kept.link_edits.record_ticketed(link_result())
        };
        let remaining = |page: &Library, ticket: &Ticket| {
            let links = &page.kept.link_edits.get_by(ticket).unwrap().value().edits;
            targets.map(|path| {
                (
                    page.kept
                        .made()
                        .iter()
                        .any(|made| made.made.file() == Some(root.join(path).as_path())),
                    links.wrote(&root, path).is_some(),
                )
            })
        };
        let earlier = prior(&mut library, &campaigns);
        let road = fs::read(root.join("Road.md")).unwrap();
        press(&mut library, &mut campaigns);
        fs::write(root.join("Road.md"), "Outside words").unwrap();
        library.finish_link_check(&ctx, &campaigns);
        assert_eq!(
            remaining(&library, &earlier),
            [(false, false), (true, true)],
            "Before reload only the written file leaves earlier results"
        );
        library.wait_for_load();
        library.begin(&ctx, &mut campaigns);
        assert_eq!(library.open_link_owner().as_ref(), Some(&owner));
        assert!(
            fs::read_to_string(root.join("Pier.md"))
                .unwrap()
                .contains("[[Ward]]")
        );
        assert_eq!(
            fs::read_to_string(root.join("Road.md")).unwrap(),
            "Outside words"
        );
        assert!(
            library
                .error
                .as_ref()
                .is_some_and(|e| e.words().contains("Road.md")),
            "a skipped file stays named through the reload"
        );
        let result = library
            .kept
            .link_edits
            .get(&owner)
            .expect("the renamed entry owns the result");
        assert_eq!(result.value().edits.files(), 1);
        let ticket = result.ticket_for_caller_test();
        let edited = std::mem::take(&mut library.content_changed).lookup;
        library.press_footer(
            Press {
                id: LibraryPress::UndoLinks,
                ticket: Some(ticket),
            },
            &ctx,
            &mut campaigns,
        );
        use crate::lookup::Changed::Everything;
        assert_eq!(
            (edited, std::mem::take(&mut library.content_changed).lookup),
            (Everything, Everything),
            "a package link edit and its Undo refresh Lookup even without a campaign"
        );

        fs::write(root.join("Road.md"), road).unwrap();
        let earlier = prior(&mut library, &campaigns);
        let ticket = library.kept.link_edits.record_ticketed(link_result());
        fs::write(root.join("Road.md"), "New outside words").unwrap();
        let pressed = library
            .kept
            .link_edits
            .get_by(&ticket)
            .unwrap()
            .ticket_for_caller_test();
        library.press_footer(
            Press {
                id: LibraryPress::UndoLinks,
                ticket: Some(pressed),
            },
            &ctx,
            &mut campaigns,
        );
        assert_eq!(
            (
                remaining(&library, &earlier),
                library.kept.link_edits.get_by(&ticket).is_none()
            ),
            ([(false, false), (true, true)], true),
            "Only restored paths end earlier results and a partial Undo is spent"
        );
        library.begin(&ctx, &mut campaigns);
        library.wait_for_load();
        library.begin(&ctx, &mut campaigns);
        assert!(
            library
                .error
                .as_ref()
                .is_some_and(|e| e.words().contains("Kept Road.md")),
            "Undo names the skipped file through the reload"
        );
    }

    #[test]
    fn saving_a_note_moved_to_another_owner_does_not_create_a_second_file() {
        let temp = tempfile::tempdir().unwrap();
        let first = create_module(&temp.path().join("first"), "First", "first").unwrap();
        let second = create_module(&temp.path().join("second"), "Second", "second").unwrap();
        let text = note_text("Wolf", "creature", None);
        fs::write(first.path.join("Wolf.md"), &text).unwrap();
        let loaded = load_all(&[first.clone(), second.clone()], None).unwrap();
        let mut library = with_draft(loaded, "Wolf.md", format!("{text}\nMy draft.\n"));
        fs::rename(first.path.join("Wolf.md"), second.path.join("Moved.md")).unwrap();
        library.save_selected(false);
        assert!(library.error.is_none(), "{:?}", library.error);
        assert!(!first.path.join("Wolf.md").exists());
        assert_eq!(
            fs::read_to_string(second.path.join("Moved.md")).unwrap(),
            library.draft.as_str()
        );
        assert!(library.stale, "a move to another owner loads again");

        fs::remove_file(second.path.join("Moved.md")).unwrap();
        let bear = note_text("Bear", "creature", None);
        for (to, load_again) in [("Free.md", false), ("Bear.md", true)] {
            fs::write(first.path.join("Wolf.md"), &text).unwrap();
            fs::write(first.path.join("Bear.md"), &bear).unwrap();
            let loaded = load_all(&[first.clone(), second.clone()], None).unwrap();
            let mut library = with_draft(loaded, "Wolf.md", format!("{text}\nMy draft.\n"));
            fs::rename(first.path.join("Wolf.md"), first.path.join(to)).unwrap();
            library.save_selected(false);
            assert!(library.error.is_none(), "{to}: {:?}", library.error);
            assert_eq!(library.stale, load_again, "{to}");
            let open = library.selected().expect("the note stays open");
            assert_eq!(library.catalogue().notes[open].path, to);
            for file in ["Wolf.md", "Free.md", "Bear.md"] {
                let _ = fs::remove_file(first.path.join(file));
            }
        }
    }

    #[test]
    fn saving_a_moved_and_edited_note_opens_comparison_before_writing() {
        let (_temp, module) = package();
        let text = note_text("Wolf", "creature", None);
        fs::write(module.path.join("Wolf.md"), &text).unwrap();
        let loaded = load(Some(&module)).unwrap();
        let mut library = with_draft(loaded, "Wolf.md", format!("{text}\nMy draft.\n"));
        fs::rename(module.path.join("Wolf.md"), module.path.join("Moved.md")).unwrap();
        let outside = format!("{text}\nOutside edit.\n");
        fs::write(module.path.join("Moved.md"), &outside).unwrap();
        library.save_selected(false);
        assert!(library.disk_change.is_some());
        assert_eq!(
            fs::read_to_string(module.path.join("Moved.md")).unwrap(),
            outside
        );
        assert!(library.draft.contains("My draft."));
    }

    #[test]
    fn repairing_a_created_package_replaces_its_actual_manifest() {
        let (_temp, module) = package();
        let (entries, _) = content::read_directory(&module.path).unwrap();
        let path = module.path.join(&entries[0].path);
        let valid = fs::read_to_string(&path).unwrap();
        fs::write(
            &path,
            valid.replace("splat_namespace: test", "splat_namespace: ["),
        )
        .unwrap();
        let repair = crate::content_workspace::ManifestWrite::write(&module).unwrap();
        assert!(repair.replaced());
        assert_eq!(content::read_directory(&module.path).unwrap().0.len(), 1);
        repair.undo().unwrap();
        let mut page = Library::default();
        page.write_manifest(module.clone(), &entries[0].path, true);
        page.undo_manifest();
        assert!(
            page.kept.manifest().is_none()
                && fs::read_to_string(&path)
                    .unwrap()
                    .contains("splat_namespace: ["),
            "Undo restores the broken manifest and spends its ticket"
        );
        fs::write(&path, valid).unwrap();
        assert_eq!(local_module(&module.path).unwrap().id, module.id);
    }

    #[test]
    fn folder_suggestions_read_once_per_open_menu() {
        let temp = tempfile::tempdir().unwrap();
        let module = create_module(&temp.path().join("book"), "Book", "book").unwrap();
        for folder in ["Creatures/Undead", "Spells", ".hidden"] {
            fs::create_dir_all(module.path.join(folder)).unwrap();
        }
        let other = create_module(&temp.path().join("other"), "Other", "other").unwrap();
        let mut campaigns = Campaigns::at(temp.path().join("settings.json"));
        campaigns.register_module(module.clone()).unwrap();
        campaigns.register_module(other.clone()).unwrap();
        let mut library = Library {
            loaded: Some(Loaded::default()),
            scope: Scope::Package(module.id),
            ..Default::default()
        };
        library.open_new_entry();
        library.set_new_kind("spell");
        assert!(!library.entry_draft(), "a default folder is not a draft");
        let reads = || FOLDER_READS.get();
        let before = reads();
        let (root, folders) = library.new_folder_choices_if(&campaigns, None).unwrap();
        assert_eq!(root, module.path);
        assert_eq!(folders, ["Creatures", "Creatures/Undead", "Spells"]);
        let one_read = reads() - before;
        assert!(one_read > 0);
        for _ in 0..3 {
            assert!(
                library
                    .new_folder_choices_if(&campaigns, Some((&root, "spell")))
                    .is_none()
            );
        }
        assert_eq!(
            reads() - before,
            one_read,
            "an open menu's redraw reads nothing"
        );
        fs::create_dir(module.path.join("Items")).unwrap();
        let (_, folders) = library.new_folder_choices_if(&campaigns, None).unwrap();
        assert!(folders.contains(&"Items".to_owned()));
        library.set_new_folder("Spells");
        library.set_new_kind("rule");
        assert!(library.entry_draft());
        assert_eq!(
            library.new_entry.folder, "Spells",
            "a typed folder survives a kind change"
        );
        let at = reads();
        let (_, folders) = library
            .new_folder_choices_if(&campaigns, Some((&root, "spell")))
            .expect("another kind reads again");
        assert!(!folders.contains(&"Spells/".to_owned()) && reads() > at);
        library.scope = Scope::Package(other.id);
        let at = reads();
        let (other_root, folders) = library
            .new_folder_choices_if(&campaigns, Some((&root, "rule")))
            .expect("another root reads again");
        assert_eq!(other_root, other.path);
        assert!(!folders.contains(&"Items".to_owned()) && reads() > at);
        library.close_new_entry();
        library.ask_unregister(&other, &mut campaigns);
        assert!(
            !library.unregister_open(),
            "an unused package needs no confirmation"
        );
        assert!(
            campaigns
                .modules()
                .iter()
                .all(|module| module.id != other.id)
        );
        assert!(other.path.exists(), "the folder stays on disk");
        library.undo_unregister(&mut campaigns);
        assert!(
            campaigns
                .modules()
                .iter()
                .any(|module| module.id == other.id)
        );

        fs::rename(&other.path, temp.path().join("moved")).unwrap();
        library.ask_unregister(&other, &mut campaigns);
        let review = library
            .unregister_view()
            .expect("warn when Undo cannot restore the package");
        assert!(
            review
                .reason
                .contains("Undo needs the original package folder")
        );
        library.keep_package(review.question);
        assert!(campaigns.modules().contains(&other));

        let mut moved = other.clone();
        moved.path = temp.path().join("moved");
        campaigns
            .restore_module(moved.clone(), Some(&other))
            .unwrap();
        library.ask_unregister(&other, &mut campaigns);
        assert!(
            campaigns.modules().contains(&moved) && !library.unregister_open(),
            "a stale row cannot target a replacement"
        );

        library.ask_unregister(&moved, &mut campaigns);
        assert_eq!(library.kept.unregistered(), Some(&moved));
        fs::create_dir(&other.path).unwrap();
        fs::copy(moved.path.join("Package.md"), other.path.join("Package.md")).unwrap();
        campaigns.register_module(other.clone()).unwrap();
        library.undo_unregister(&mut campaigns);
        assert!(
            campaigns.registered_module(other.id) == Some(&other)
                && library.kept.unregistered().is_none(),
            "a stale Undo must leave the newer package registered and end its own result"
        );
    }

    #[test]
    fn a_gone_manifest_draft_is_created_only_on_a_free_path() {
        let (_temp, module) = package();
        let manifest = module.path.join("Package.md");
        let valid = fs::read_to_string(&manifest).unwrap();
        fs::remove_file(&manifest).unwrap();
        let loaded = load(Some(&module)).unwrap();
        let at = loaded
            .notes
            .iter()
            .position(|note| note.manifest_gone)
            .expect("the gone manifest is kept as a note");
        let mut library = loaded_page(loaded);
        library.open_entry(at);
        let _ = library.draft.replace(valid.clone());
        fs::write(&manifest, "").unwrap();
        library.save_selected(false);
        assert_eq!(
            fs::read_to_string(&manifest).unwrap(),
            "",
            "never written over"
        );
        assert!(library.disk_change.is_some(), "the comparison opens");
        assert_eq!(library.draft.as_str(), valid, "the draft stays");
        fs::remove_file(&manifest).unwrap();
        library.disk_change = None;
        fs::write(module.path.join("Marches.md"), &valid).unwrap();
        library.save_selected(false);
        assert!(!manifest.exists(), "no second manifest");
        assert!(
            library
                .error
                .as_ref()
                .map(PageError::words)
                .is_some_and(|error| error.contains("Marches.md")),
            "the refusal names where the manifest is: {:?}",
            library.error
        );
        fs::remove_file(module.path.join("Marches.md")).unwrap();
        library.error = None;
        library.save_selected(false);
        assert_eq!(fs::read_to_string(&manifest).unwrap(), valid);
        assert!(library.just_saved);
    }

    #[test]
    fn copying_without_a_destination_is_blocked() {
        use splat_content_ui::copy_dialog::{CopyDialog, CopyDrafts};
        let campaigns = Campaigns::default();
        let places = Places::of(&campaigns);
        assert_eq!(
            places.copy().as_ref().map(|reason| reason.as_str()),
            Some("Add a campaign or a package to copy entries into.")
        );
        assert_eq!(
            places.create().as_ref().map(|reason| reason.as_str()),
            Some("Add a campaign or a package to create entries.")
        );
        let mut package = places;
        package.packages = true;
        assert_eq!((package.copy(), package.create()), (None, None));
        let mut closed = places;
        closed.campaigns = true;
        assert_eq!(closed.copy(), None);
        assert_eq!(
            closed.create().as_ref().map(|reason| reason.as_str()),
            Some("Open a campaign or add a package to create entries.")
        );

        let ctx = StateContext::new();
        let text = note_text("Watch", "rule", None);
        let source = crate::content_workspace::CopySource {
            entry: Entry::parse("Watch.md", &text).unwrap(),
            text,
            root: None,
            campaign: None,
        };
        let mut dialog = CopyDialog::new(source, &campaigns, &ctx);
        let destination = Uuid::new_v4();
        dialog.prefer_package(destination);
        dialog.set_name("East gate");
        dialog.set_folder("Guards");
        dialog.toggle_used();
        let mut drafts = splat_content::recovery::Drafts::default();
        let mut forms = CopyDrafts::default();
        forms.pause(&dialog);
        drop(dialog);
        let mut open = None;
        forms.recover(&mut open, &mut drafts, &campaigns, &ctx);
        assert!(
            open.is_none() && !drafts.is_empty(),
            "Escape parks the work without reopening it"
        );
        for _ in 0..2 {
            drafts.finish();
            forms.recover(&mut open, &mut drafts, &campaigns, &ctx);
        }
        assert_eq!(
            drafts.encodings(splat_content::recovery::Kind::LIBRARY_COPY),
            1,
            "idle paused sources"
        );
        drafts.restart();
        CopyDrafts::default().recover(&mut open, &mut drafts, &campaigns, &ctx);
        let dialog = open.unwrap();
        assert_eq!(dialog.source_name(), "Watch");
        assert_eq!(dialog.name(), "East gate");
        assert_eq!(dialog.folder(), "Guards");
        assert_eq!(dialog.destination(), Some((false, destination)));
        assert!(!dialog.used() && dialog.plan().is_none() && dialog.completed().is_none());
        drop(dialog);
        let mut rebuilt = None;
        let mut forms = CopyDrafts::default();
        forms.recover(&mut rebuilt, &mut drafts, &campaigns, &ctx);
        rebuilt.as_mut().unwrap().set_name("West gate");
        for _ in 0..3 {
            forms.recover(&mut rebuilt, &mut drafts, &campaigns, &ctx);
            drafts.finish();
        }
        assert_eq!(
            drafts.encodings(splat_content::recovery::Kind::LIBRARY_COPY),
            2,
            "one capture after renaming the restored copy"
        );
        let mut rebuilt = rebuilt.expect("dropping an editor parks the copy");
        forms.discard(&mut rebuilt);
        forms.recover(&mut Some(rebuilt), &mut drafts, &campaigns, &ctx);
        assert!(drafts.is_empty());

        let mut library = loaded_page(load(None).unwrap());
        library.edit_copy(Uuid::new_v4());
        library.open_pending(None);
        assert!(
            library.pending_entry.is_none() && library.error.is_some(),
            "missing copy ended with a reason"
        );
    }

    #[test]
    fn duplicate_package_id_save_keeps_both_files() {
        let (temp, module) = package();
        let text = note_text("Wolf", "creature", None);
        fs::write(module.path.join("Wolf.md"), &text).unwrap();
        let copy = format!("{text}\nVariant on disk.\n");
        fs::write(module.path.join("Wolf copy.md"), &copy).unwrap();
        let loaded = load(Some(&module)).unwrap();
        let mut library = with_draft(loaded, "Wolf.md", format!("{text}\nEdited original.\n"));
        library.save_selected(false);
        assert!(library.error.is_none());
        assert_eq!(
            fs::read_to_string(module.path.join("Wolf.md")).unwrap(),
            library.draft.as_str()
        );
        assert_eq!(
            fs::read_to_string(module.path.join("Wolf copy.md")).unwrap(),
            copy
        );
        let id = crate::content_workspace::note_id(&text).unwrap();
        let catalogue = Catalogue::load(std::slice::from_ref(&module), None).unwrap();
        assert!(!catalogue.entries.contains_key(&id));
        let closure = catalogue.closure(
            &[crate::content_workspace::PackageSelection::all(
                Some(module.name.clone()),
                module.id,
            )],
            Uuid::new_v4(),
        );
        assert!(!closure.direct.contains(&id));
        assert!(closure.errors.iter().any(|error| {
            error.contains("These two files claim to be the same entry: Wolf copy.md and Wolf.md.")
        }));
        assert!(
            catalogue.unreadable[&id]
                .word
                .contains("These two files claim to be the same entry: Wolf copy.md and Wolf.md.")
        );
        let copy_index = library
            .catalogue()
            .notes
            .iter()
            .position(|n| n.path == "Wolf copy.md")
            .unwrap();
        let mut campaigns = Campaigns::at(temp.path().join("settings.json"));
        let shown = library.catalogue().duplicate_entry(copy_index).unwrap();
        let press = |library: &mut Library, campaigns: &mut Campaigns| {
            library.press_footer(
                Press {
                    id: LibraryPress::SeparateEntry(shown.clone()),
                    ticket: None,
                },
                &StateContext::new(),
                campaigns,
            );
            library.error.take().map(|error| error.words().to_owned())
        };
        assert!(
            press(&mut library, &mut campaigns).is_some_and(|error| error.contains("Wolf copy.md"))
                && library.kept.separations.is_empty(),
            "duplicate-library-scope: a removed registration ends this choice"
        );
        campaigns.register_module(module.clone()).unwrap();
        let _ = library.draft.replace("Unsent words in Wolf.");
        assert!(
            press(&mut library, &mut campaigns).is_some()
                && library.kept.separations.is_empty()
                && library.draft.as_str() == "Unsent words in Wolf.",
            "duplicate-library-draft: a newly dirty reader blocks an old press"
        );
        library.set_open(Some(copy_index));
        let _ = library.draft.replace(format!("{copy}\nEdited copy.\n"));
        library.save_selected(false);
        assert!(!library.dirty(), "A saved entry moves its baseline");
        let original = fs::read_to_string(module.path.join("Wolf.md")).unwrap();
        let saved_copy = library.draft.as_str().to_owned();
        assert!(
            press(&mut library, &mut campaigns).is_some_and(|error| error.contains("Wolf copy.md"))
                && library.kept.separations.is_empty()
                && fs::read_to_string(module.path.join("Wolf copy.md")).unwrap() == saved_copy,
            "duplicate-library-revision: a save changed the displayed copy in place"
        );
        let shown = library.catalogue().duplicate_entry(copy_index).unwrap();
        library.give_new_identity(&shown, &campaigns).unwrap();
        assert_ne!(crate::content_workspace::note_id(&library.draft), Some(id));
        let repaired = Entry::parse("Wolf copy.md", &library.draft).unwrap();
        assert_eq!(repaired.name, "Wolf copy");
        assert!(repaired.body.contains("# Wolf copy\n"));
        assert_eq!(
            fs::read_to_string(module.path.join("Wolf.md")).unwrap(),
            original
        );
        assert!(
            Catalogue::load(std::slice::from_ref(&module), None)
                .unwrap()
                .entries
                .contains_key(&id)
        );
        let ticket = |page: &Library| {
            page.kept
                .separations
                .newest_first(&())
                .next()
                .unwrap()
                .ticket_for_caller_test()
        };
        library
            .undo_new_identity(ticket(&library), &Campaigns::default())
            .unwrap();
        assert!(
            fs::read_to_string(module.path.join("Wolf copy.md")).unwrap() == library.draft.as_str()
                && library.draft.as_str() != saved_copy,
            "A delayed Undo cannot reach an unregistered package"
        );
        library
            .undo_new_identity(ticket(&library), &campaigns)
            .unwrap();
        assert_eq!(
            fs::read_to_string(module.path.join("Wolf copy.md")).unwrap(),
            saved_copy
        );
        assert_eq!(library.catalogue().duplicates(copy_index).len(), 1);
        let shown = library.catalogue().duplicate_entry(copy_index).unwrap();
        library.give_new_identity(&shown, &campaigns).unwrap();
        fs::write(module.path.join("Wolf copy.md"), "A later disk edit.").unwrap();
        let ticket = library
            .kept
            .separations
            .newest_first(&())
            .next()
            .unwrap()
            .ticket_for_caller_test();
        assert!(library.undo_new_identity(ticket, &campaigns).is_err());
        assert_eq!(
            fs::read_to_string(module.path.join("Wolf copy.md")).unwrap(),
            "A later disk edit."
        );
        assert_eq!(
            fs::read_to_string(module.path.join("Wolf.md")).unwrap(),
            original
        );
        fs::write(module.path.join("Wolf copy.md"), "---\nsplat_id: [\n---\n").unwrap();
        let broken = load(Some(&module)).unwrap();
        let index = broken
            .notes
            .iter()
            .position(|note| note.path == "Wolf copy.md")
            .unwrap();
        library.loaded = Some(broken);
        library.set_open(Some(index));
        assert_eq!(
            library.catalogue().duplicate_entry(index).unwrap_err(),
            "Repair this entry first."
        );
    }

    #[test]
    fn manifest_only_hand_repair_keeps_original_and_both_library_files() {
        let temp = tempfile::tempdir().unwrap();
        let original =
            create_module(&temp.path().join("original"), "Original", "original").unwrap();
        let copy = create_module(&temp.path().join("copy"), "Copy", "copy").unwrap();
        let manifest = fs::read_to_string(original.path.join("Package.md")).unwrap();
        let hand_edit = crate::content_workspace::patch_fields(
            &manifest,
            &[("splat_id", Some(copy.id.to_string().into()))],
        )
        .unwrap();
        fs::write(copy.path.join("Package.md"), hand_edit).unwrap();
        let text = note_text("Wolf", "creature", None);
        fs::write(original.path.join("Wolf.md"), &text).unwrap();
        fs::write(copy.path.join("Wolf.md"), &text).unwrap();
        let id = crate::content_workspace::note_id(&text).unwrap();
        let modules = [original.clone(), copy];
        let catalogue = Catalogue::load(&modules, None).unwrap();
        assert_eq!(catalogue.entries[&id].owner, original.id);
        assert!(
            catalogue
                .errors
                .iter()
                .any(|e| e.contains("These two files claim to be the same entry:"))
        );
        let loaded = load_all(&modules, None).unwrap();
        let wolves: Vec<_> = loaded
            .notes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.name() == "Wolf" && n.owner.root().is_some())
            .collect();
        assert_eq!(wolves.len(), 2);
        let wolf_files: Vec<FileId> = wolves.iter().map(|(_, n)| Loaded::file_key(n)).collect();
        let named = loaded
            .diagnostics()
            .filter(|d| wolf_files.contains(&d.file))
            .map(|d| &d.file)
            .collect::<std::collections::HashSet<_>>()
            .len();
        assert!(named < 2, "fixture: the check names one Wolf file only");
        let counted: std::collections::HashSet<&FileId> = loaded
            .diagnostics()
            .map(|d| &d.file)
            .chain(&wolf_files)
            .collect();
        assert_eq!(
            loaded.files_to_fix(&[], None),
            counted.len(),
            "iter-24-L-AC1"
        );
        for (at, _) in wolves {
            assert_eq!(loaded.duplicates(at).len(), 1);
            assert!(loaded.build_subtitles()[at].contains("Same entry in two files"));
        }
    }

    #[test]
    fn duplicate_repair_keeps_key_named_original_after_atomic_save() {
        let temp = tempfile::tempdir().unwrap();
        let original = temp.path().join("Wolf.md");
        let copy = temp.path().join("Wolf copy.md");
        let text = note_text("Wolf", "creature", None).replace(
            "splat_kind: creature",
            "splat_key: test:creatures/wolf\nsplat_kind: creature",
        );
        fs::write(&original, &text).unwrap();
        fs::write(&copy, &text).unwrap();
        crate::test_support::write_note_fixture(
            temp.path(),
            "Wolf.md",
            Some(&text),
            &format!("{text}\nEdit original.\n"),
        )
        .unwrap();
        assert_eq!(
            crate::content_workspace::duplicate_repair_path([original, copy.clone()]),
            Some(copy)
        );
    }

    #[test]
    fn deleted_duplicate_is_not_treated_as_a_move_to_the_other_file() {
        let (_temp, module) = package();
        let text = note_text("Wolf", "creature", None);
        fs::write(module.path.join("Wolf.md"), &text).unwrap();
        fs::write(module.path.join("Wolf copy.md"), &text).unwrap();
        let loaded = load(Some(&module)).unwrap();
        let mut library = with_draft(loaded, "Wolf.md", format!("{text}\nMy draft.\n"));
        fs::remove_file(module.path.join("Wolf.md")).unwrap();
        library.refresh_destination(&module.path, &StateContext::new(), &Campaigns::default());
        assert!(library.disk_change.as_ref().unwrap().moved_to().is_none());
        library.save_selected(false);
        assert!(!module.path.join("Wolf.md").exists());
        assert_eq!(
            fs::read_to_string(module.path.join("Wolf copy.md")).unwrap(),
            text
        );
        library.save_selected(true);
        assert_eq!(
            fs::read_to_string(module.path.join("Wolf.md")).unwrap(),
            library.draft.as_str()
        );
        assert_eq!(
            fs::read_to_string(module.path.join("Wolf copy.md")).unwrap(),
            text
        );
    }

    #[test]
    fn moved_draft_save_does_not_duplicate_its_id() {
        let (_temp, module) = package();
        let text = note_text("Moved rule", "rule", None);
        fs::write(module.path.join("Rule.md"), &text).unwrap();
        let loaded = load(Some(&module)).unwrap();
        let mut library = with_draft(loaded, "Rule.md", format!("{text}\nMy draft.\n"));
        let campaigns = Campaigns::default();
        let mut drafts = splat_content::recovery::Drafts::default();
        library.recover(&mut drafts, &campaigns);
        fs::create_dir(module.path.join("Moved")).unwrap();
        fs::rename(
            module.path.join("Rule.md"),
            module.path.join("Moved/Rule.md"),
        )
        .unwrap();
        drafts.restart();
        let mut recovered = loaded_page(load(Some(&module)).unwrap());
        recovered.recover(&mut drafts, &campaigns);
        assert_eq!(recovered.open_file_id().unwrap().1, "Moved/Rule.md");
        assert_eq!(recovered.draft_text(), library.draft_text());
        library.refresh_destination(&module.path, &StateContext::new(), &Campaigns::default());
        library.save_selected(true);
        assert!(
            !module.path.join("Rule.md").exists(),
            "must not recreate the old path"
        );
        assert!(
            fs::read_to_string(module.path.join("Moved/Rule.md"))
                .unwrap()
                .contains("My draft.")
        );
        drafts.restart();
        recovered = loaded_page(load(Some(&module)).unwrap());
        recovered.recover(&mut drafts, &campaigns);
        assert!(!recovered.dirty() && drafts.is_empty());
    }

    #[test]
    fn repaired_package_note_reloads_campaign_uses() {
        let temp = tempfile::tempdir().unwrap();
        let module = create_module(&temp.path().join("package"), "Test package", "test").unwrap();
        let campaign = Campaign::local(
            Uuid::new_v4(),
            "Test campaign",
            temp.path().join("campaign"),
        );
        fs::create_dir_all(&campaign.path).unwrap();
        CampaignDocument::new(&campaign).unwrap().save().unwrap();
        let text = note_text("Test rule", "rule", None);
        let id = Entry::parse("Rule.md", &text).unwrap().id;
        fs::write(module.path.join("Rule.md"), &text).unwrap();
        crate::content_workspace::use_in_campaign(&campaign, module.id, &module.name, Some(id))
            .unwrap();
        let walks = content::work::folders_walked();
        assert!(
            load_all(std::slice::from_ref(&module), Some(&campaign))
                .unwrap()
                .uses
                .unwrap()
                .contains(&id)
        );
        assert_eq!(
            content::work::folders_walked() - walks,
            2,
            "read the package and campaign once each"
        );
        fs::write(
            module.path.join("Rule.md"),
            text.replace("splat_kind: rule", "splat_kind: ["),
        )
        .unwrap();
        let loaded = load_all(std::slice::from_ref(&module), Some(&campaign)).unwrap();
        assert!(!loaded.uses.as_ref().unwrap().contains(&id));
        let selected = loaded
            .notes
            .iter()
            .position(|n| n.path == "Rule.md" && n.owner.is_package(module.id))
            .unwrap();
        let mut library = Library {
            loaded: Some(loaded),
            draft: (text.clone()).into(),
            ..Default::default()
        };
        library.set_open(Some(selected));
        library.save_selected(false);
        assert!(library.error.is_none(), "{:?}", library.error);
        assert!(library.stale, "the next frame must rebuild campaign uses");
        let loaded = load_all(std::slice::from_ref(&module), Some(&campaign)).unwrap();
        assert!(
            loaded.uses.as_ref().unwrap().contains(&id),
            "the repaired note is Chosen for this campaign"
        );
        let mut campaigns = Campaigns::at(temp.path().join("settings.json"));
        let mut library = sd1_select(loaded, OwnerKey::Package(module.id), "Rule.md");
        let status = |library: &mut Library, campaigns: &Campaigns| {
            let (view, _) = library
                .reader_view(&PaneFrame::new(), None, campaigns, None, "")
                .unwrap();
            view.file_line.status.1
        };
        assert_eq!(
            status(&mut library, &campaigns),
            "Test package · No campaign open"
        );
        campaigns.open_for_test(&campaign);
        assert_eq!(
            status(&mut library, &campaigns),
            "Test package · Chosen for this campaign"
        );
        library
            .loaded
            .as_mut()
            .unwrap()
            .chosen
            .as_mut()
            .unwrap()
            .remove(&id);
        assert_eq!(
            status(&mut library, &campaigns),
            "Test package · Required by this campaign"
        );
        library.loaded.as_mut().unwrap().chosen = None;
        assert_eq!(
            status(&mut library, &campaigns),
            "Test package · Campaign choices unknown"
        );
    }

    #[test]
    fn scope_picker_fits_whole_words_and_reuses_unchanged_choices() {
        let temp = tempfile::tempdir().unwrap();
        let mut campaigns = Campaigns::at(temp.path().join("settings.json"));
        let package = |folder: &str, name: &str| Module {
            id: Uuid::new_v4(),
            name: name.into(),
            path: temp.path().join(folder),
        };
        let first = package("first", "First package");
        let second = package("second", "Ashen Marches");
        campaigns.register_module(first.clone()).unwrap();
        campaigns.register_module(second.clone()).unwrap();
        let mut library = Library {
            scope: Scope::Package(second.id),
            ..Default::default()
        };
        let chosen = |library: &Library, campaigns: &Campaigns| {
            let (choices, chosen, _) = library.scope_choices(campaigns);
            choices
                .into_iter()
                .find(|(key, _)| *key == chosen)
                .unwrap()
                .1
        };
        assert_eq!(chosen(&library, &campaigns), "Ashen Marches");
        campaigns
            .rename_module(second.id, "Renamed package".into())
            .unwrap();
        assert_eq!(chosen(&library, &campaigns), "Renamed package");
        campaigns.open_for_test(&sd1_campaign(temp.path()));
        let (choices, _, group) = library.scope_choices(&campaigns);
        assert_eq!(
            choices
                .iter()
                .map(|(_, words)| words.as_str())
                .collect::<Vec<_>>(),
            [
                "Available here",
                "All sources",
                BUILTIN_NAME,
                "First package",
                "Renamed package",
                "Campaign only"
            ]
        );
        assert_eq!(group, 2);
        library.scope = Scope::Campaign;
        assert_eq!(chosen(&library, &campaigns), "Campaign only");
        library.scope = Scope::Package(second.id);
        let renamed = campaigns.registered_module(second.id).unwrap().clone();
        campaigns.unregister_module(&renamed).unwrap();
        assert_eq!(
            chosen(&library, &campaigns),
            "Available here",
            "missing selection"
        );
    }

    #[test]
    fn creature_template_uses_fields_on_every_read_surface() {
        let text = note_text("Copper Drake", "creature", None);
        assert!(
            !text
                .lines()
                .any(|line| line.trim_start().starts_with("value:"))
        );
        assert!(text.contains("| Speed | 30 ft. |"));
        assert!(text.contains("splat_schema: 2"));
        assert!(!text.contains("splat_stats:"));
        let entry = Entry::parse("Copper Drake.md", &text).unwrap();
        assert!(entry.fields["splat_stats"]["max_hp"].get("value").is_none());
        assert!(
            entry.fields["splat_stats"]["armor_class"]
                .get("value")
                .is_none()
        );
        assert_eq!(
            entry.fields["splat_creature"]["type"].as_str(),
            Some("humanoid")
        );
        for key in [
            "strength",
            "dexterity",
            "constitution",
            "intelligence",
            "wisdom",
            "charisma",
        ] {
            assert_eq!(entry.fields["splat_stats"][key]["value"].as_i64(), Some(10));
        }
        assert_eq!(
            presentation::challenge_text(&entry),
            Some("1 (XP 200; PB +2)")
        );
        assert_eq!(presentation::subtitle(&entry), "Creature · CR 1");
        assert!(!entry.body.contains("Speed 30"));
        assert!(!entry.body.contains("Str 10"));
        assert!(!entry.body.contains("CR 1"));
        let mut conflicting = entry.clone();
        conflicting.body = format!("{}\nCR 9 (XP 5,000; PB +4)\n", conflicting.body).into();
        assert_eq!(
            presentation::challenge_text(&conflicting),
            Some("1 (XP 200; PB +2)")
        );
        assert_eq!(presentation::subtitle(&conflicting), "Creature · CR 1");
    }

    #[test]
    fn heading_repair_changes_only_the_first_h1() {
        let text = note_text("Watch Ashfall", "spell", None)
            .replace("# Watch Ashfall", "# Ashfall")
            + "\n# Another heading\n";
        let entry = Entry::parse("Ashfall.md", &text).unwrap();
        let (old, after) = presentation::heading_fix(&text, &entry).unwrap();
        assert_eq!(old, "Ashfall");
        assert_eq!(after, text.replacen("# Ashfall", "# Watch Ashfall", 1));
    }

    #[test]
    fn back_keeps_an_unsaved_homebrew_draft() {
        let mut library = navigation_library();
        library.open_entry(0);
        let first = library.place().unwrap();
        library.open_entry(1);
        library.draft.push_str("Unsaved ruling.");
        let draft = library.draft.as_str().to_owned();
        assert!(!library.open_place(&first));
        assert_eq!(library.selected(), Some(1));
        assert_eq!(library.draft.as_str(), draft);
        let first_id = library.catalogue().notes[0]
            .entry
            .as_ref()
            .map(|entry| entry.id);
        assert_eq!(
            library.peek.as_ref().map(Peek::id),
            first_id,
            "the entry opens beside it in Lookup"
        );
    }

    #[test]
    fn opening_an_entry_outside_the_scope_and_going_back_restores_the_scope_and_search() {
        let mut library = navigation_library();
        let owner = library.catalogue().notes[1].owner.package_id().unwrap();
        library.scope = Scope::Package(owner);
        library.open_entry(1);
        library.search = "Second".into();
        let second = library.place().unwrap();

        library.open_entry(2);
        assert_eq!(library.selected(), Some(2));
        assert_eq!(
            library.scope,
            Scope::All,
            "the other package's note becomes visible"
        );
        assert!(library.open_place(&second));
        assert_eq!(library.selected(), Some(1));
        assert_eq!(library.scope, Scope::Package(owner));
        assert_eq!(library.search, "Second");

        let campaigns = Campaigns::default();
        library.search_context = Some(StateContext::new());
        let list =
            |library: &mut Library| library.list_view(&campaigns, None, false, 1200.0).unwrap();
        assert_eq!(list(&mut library).rows, 1);
        library.loaded.as_mut().unwrap().edit(1, |note| {
            note.entry.as_mut().unwrap().body = "Paramnesia".into();
        });
        library.set_search("secodn");
        let early = list(&mut library);
        assert_eq!(early.heading, Some(model::ListHeading::Searching));
        assert_eq!(early.rows, 1, "a name match remains available");
        assert!(library.settled(), "a visible result is a place for Back");
        assert!(!early.close_names, "the text might still match exactly");
        library.wait_for_load();
        assert!(list(&mut library).close_names);

        library.set_search("paramnesia");
        let waiting = list(&mut library);
        assert!(library.body_search.busy());
        assert_eq!(waiting.rows, 0);
        assert!(
            waiting.empty.is_none(),
            "wait before offering a wider scope"
        );
        assert_eq!(waiting.heading, Some(model::ListHeading::Searching));
        library.wait_for_load();
        let ready = list(&mut library);
        assert_eq!(
            ready.heading,
            Some(model::ListHeading::Count("Search results"))
        );
        assert_eq!(ready.rows, 1);
        assert_eq!(ready.selected_row, Some(0));
        assert_eq!(library.selected(), Some(1));

        library.search_everything();
        library.set_search("Destination");
        let _ = list(&mut library);
        assert_eq!(library.selected(), Some(1));
        assert!(
            !library.settled(),
            "history would pair Second with Destination"
        );
        library.wait_for_load();
        let _ = list(&mut library);
        assert!(library.settled());
        assert_eq!(library.selected(), Some(2));

        use design::list_place::{PlaceKey, Places, RowKey};
        library.loaded.as_mut().unwrap().edit(1, |note| {
            note.entry.as_mut().unwrap().body = "Destination".into();
        });
        assert_eq!(list(&mut library).rows, 1);
        library.wait_for_load();
        assert_eq!(list(&mut library).rows, 2);
        library.press_entry(library.entry_row(1, None).unwrap().note);
        assert_eq!(list(&mut library).selected_row, Some(1));
        assert_eq!(library.selected(), Some(1));
        let mut scroll = Places::default();
        let key = PlaceKey::new("library-entries", None).view(&library.list_query());
        let row = |at| library.row_file(at).map(|file| RowKey::of(&file));
        scroll.keep(&key, || None, 2, row);
        scroll.keep(&key, || Some((1, 7.0)), 2, row);
        let saved = scroll.place(&key).unwrap();
        library.set_list_place(Some(saved.clone()));
        let back = library.place().unwrap();
        let return_to_search = |library: &mut Library| {
            assert!(library.open_link(0));
            let _ = list(library);
            assert!(library.open_place(&back));
            let early = list(library);
            assert_eq!(early.rows, 1);
            assert_eq!(early.selected_row, None);
            assert_eq!(early.list_move, None);
            assert!(library.take_restore_list().is_none());
        };
        return_to_search(&mut library);
        library.wait_for_load();
        let ready = list(&mut library);
        assert_eq!(ready.selected_row, Some(1));
        assert_eq!(ready.list_move, Some(model::ListMove::Restore));
        assert_eq!(library.take_restore_list(), Some(saved));
        assert!(library.take_restore_list().is_none());

        return_to_search(&mut library);
        library.press_entry(library.entry_row(0, None).unwrap().note);
        library.wait_for_load();
        let ready = list(&mut library);
        assert_eq!(ready.selected_row, Some(0));
        assert_eq!(ready.list_move, None);
        assert!(library.take_restore_list().is_none());

        let loaded = library.loaded.take().unwrap();
        let first = &loaded.notes[0];
        let entry = first.entry.as_ref().unwrap();
        let file = crate::lookup::EntryFile {
            folder: crate::lookup::Folder::from(&first.owner.key()),
            path: first.path.clone(),
            id: entry.id,
            heading: None,
        };
        library.repair_file_link(PathBuf::from("Second/Rule.md"), None);
        let (tx, rx) = mpsc::channel();
        library.pending = Some(rx);
        library.stale = false;
        library.read_from_lookup(Some(file), entry, None, None);
        tx.send(Ok(loaded)).unwrap();
        library.begin(&StateContext::new(), &mut Campaigns::default());
        assert_eq!(library.selected(), Some(0));
        assert!(!library.source_open());
        assert_eq!(library.search_text(), "Destination");
        let _ = list(&mut library);
        library.wait_for_load();
        let outside = list(&mut library);
        assert_eq!(outside.outside.as_deref(), Some("First"));
        assert_eq!(outside.selected_row, None);
        let searched = ROW_SEARCHES.get();
        assert_eq!(list(&mut library).outside, outside.outside);
        assert_eq!(
            ROW_SEARCHES.get(),
            searched,
            "a quiet frame also keeps a known absence"
        );
    }

    #[test]
    fn following_a_link_reveals_an_entry_outside_the_package_scope() {
        let mut library = navigation_library();
        let owner = library.catalogue().notes[1].owner.package_id().unwrap();
        library.scope = Scope::Package(owner);
        library.open_entry(1);
        let second = library.place().unwrap();
        library.open_entry(2);
        let loaded = library.catalogue();
        assert!(loaded.in_scope(&loaded.notes[2], library.scope));
        library.open_place(&second);
        assert_eq!(library.scope, Scope::Package(owner));
    }
    #[test]
    fn reader_names_the_package_once() {
        let package = Owner::Package(Module {
            id: Uuid::new_v4(),
            name: "Ashen Marches".into(),
            path: "ashen".into(),
        });
        assert_eq!(
            reader_subtitle(&Owner::Builtin, "Spell · Level 3", None, None),
            format!("Spell · Level 3 · {BUILTIN_NAME}")
        );
        assert_eq!(
            reader_subtitle(&package, "Spell · Level 3 · Ashen Marches", None, None),
            "Spell · Level 3 · Ashen Marches"
        );
        assert_eq!(
            reader_subtitle(&Owner::Builtin, "Spell · Level 3 · SRD", None, None),
            format!("Spell · Level 3 · {BUILTIN_NAME}")
        );
        let spell = |fields: &str| spell_kind(&serde_yaml_ng::from_str(fields).unwrap());
        assert_eq!(
            reader_subtitle(
                &package,
                "Spell · Level 1 · Ashen Marches",
                None,
                spell("level: 1\nschool: evocation\n")
            ),
            "Spell · Level 1 Evocation · Ashen Marches"
        );
        assert_eq!(
            reader_subtitle(
                &package,
                "Spell · Cantrip",
                None,
                spell("level: 0\nschool: illusion\n")
            ),
            "Spell · Illusion Cantrip"
        );
        assert_eq!(spell("level: 1\n"), None);
        assert_eq!(
            reader_subtitle(&package, "Rule", Some("Bard · Level 3".into()), None),
            "Class feature · Bard · Level 3 · Ashen Marches"
        );
        assert_eq!(
            reader_kind_line(&package, "Creature · CR 1 · Ashen Marches"),
            "Creature · CR 1"
        );
        assert_eq!(
            reader_kind_line(&package, "Creature · CR 1 · Ashen Marches · ashen/"),
            "Creature · CR 1 · ashen/"
        );
        assert_eq!(
            reader_kind_line(
                &package,
                &row_line_without_fault(&format!(
                    "{} {SAME_ENTRY} · Creature · CR 1 · Ashen Marches · ashen/",
                    icons::WARN
                ))
            ),
            "Creature · CR 1 · ashen/"
        );
        assert_eq!(
            reader_kind_line(
                &package,
                &row_line_without_fault(&format!(
                    "{} {SAME_ENTRY} · {HEADING_DIFFERS} · Creature · CR 1 · Ashen Marches · ashen/",
                    icons::WARN
                ))
            ),
            "Creature · CR 1 · ashen/"
        );
        let campaign = Owner::Campaign(Campaign::local(Uuid::new_v4(), "Ashen Marches", "ashen"));
        assert_eq!(
            reader_kind_line(&campaign, "Creature · CR 1 · Ashen Marches · ashen/"),
            "Creature · CR 1 · Ashen Marches · ashen/"
        );
    }

    #[test]
    fn repeated_rule_headings_name_their_subsection() {
        let loaded = load(None).unwrap();
        let subtitles = loaded.subtitles();
        for (suffix, context) in [
            ("ability_modifier", "Ability Checks"),
            ("ability_modifier_2", "Saving Throws"),
            ("ability_modifier_3", "Attack Rolls"),
        ] {
            let row = loaded
                .notes
                .iter()
                .position(|note| {
                    note.entry.as_ref().and_then(|entry| entry.key.as_deref())
                        == Some(format!("dnd2024:rules/d20_tests_{suffix}").as_str())
                })
                .unwrap();
            assert_eq!(subtitles[row], format!("Rule · D20 Tests › {context}"));
        }
    }

    #[test]
    fn same_name_entries_have_distinct_visible_labels() {
        let loaded = load(None).unwrap();
        let subtitles = loaded.subtitles();
        let labels: std::collections::HashSet<_> = loaded
            .notes
            .iter()
            .zip(subtitles)
            .map(|(note, subtitle)| (note.name(), subtitle))
            .collect();
        assert_eq!(labels.len(), loaded.notes.len());
    }

    #[test]
    fn imported_overview_renders_as_prose_without_source_markup() {
        for (path, expected) in [
            (
                "definitions/glossary/ability_check.md",
                "represents using one of the six abilities",
            ),
            (
                "definitions/spells/bless.md",
                "Whenever a target makes an attack roll",
            ),
            (
                "definitions/spells/command.md",
                "Approach. The target moves toward you by the shortest",
            ),
            (
                "definitions/rules/d20_tests_ability_modifier_2.md",
                "Physically resist direct force",
            ),
            (
                "definitions/rules/d20_tests_ability_modifier.md",
                "Notice things in the environment or in creatures’ behavior",
            ),
            (
                "definitions/spells/divine_smite.md",
                "if the target is a Fiend or an Undead.",
            ),
            (
                "definitions/spells/augury.md",
                "circumstances, such as other spells, that might change the results.",
            ),
        ] {
            let text = content::definitions::source_file(path).unwrap().to_owned();
            let entry = Entry::parse(path, &text).unwrap();
            let prose = match entry.spell() {
                Some(spell) => spell.description,
                None => {
                    presentation::reading_sections(&entry.body, &entry.name)
                        .into_iter()
                        .find(|section| section.title == "Source text")
                        .unwrap()
                        .body
                }
            };
            let readable = presentation::overview_markdown(prose);
            if path.ends_with("command.md") {
                for option in ["Approach.", "Drop.", "Flee.", "Grovel.", "Halt."] {
                    assert!(readable.contains(&format!("\n\n{option}")), "{readable}");
                }
                assert!(
                    readable.contains("holding and then ends its turn."),
                    "{readable}"
                );
            }
            if path.ends_with("augury.md") {
                assert!(
                    readable.contains(
                        "| Weal | Good |\n| Woe | Bad |\n| Weal and woe | Good and bad |"
                    ),
                    "{readable}"
                );
            }
            assert!(readable.contains(expected), "{readable}");
            assert!(!readable.contains('\\'), "{readable}");
            assert!(!readable.contains("[["), "{readable}");
            assert!(!readable.contains("Original layout:"), "{readable}");
        }
    }
    #[test]
    fn creature_spell_links_open_named_spells_and_protect_drafts() {
        let mut notes: Vec<Note> = [
            "creatures/adult_bronze_dragon",
            "spells/detect_magic",
            "spells/guiding_bolt",
            "spells/shapechange",
            "spells/speak_with_animals",
            "spells/thaumaturgy",
            "spells/detect_thoughts",
            "spells/water_breathing",
            "creatures/druid",
        ]
        .map(|name| {
            let path = format!("definitions/{name}.md");
            let source = content::definitions::source_file(&path).unwrap();
            Note::from_entry(
                Entry::parse(&path, source).unwrap(),
                content::SharedText::embedded(source),
                Owner::Builtin,
            )
        })
        .into_iter()
        .collect();
        let druid = notes.last_mut().unwrap();
        let text = druid.text.replacen(
            "\n\nSpellcasting. The druid",
            "\n\nDread Word. The druid casts Vellora's Storm, using the same spellcasting ability as Spellcasting.\n\nSpellcasting. The druid",
            1,
        );
        druid.text = crate::design::memo::Revised::new(text.into());
        druid.entry = Some(Entry::parse(&druid.path, &druid.text).unwrap());
        let loaded = Loaded::fixture(notes);
        let references = creature::spell_references(loaded.notes[0].entry.as_ref().unwrap());
        assert_eq!(references.len(), 7);
        for (reference, index) in references.iter().zip(1..8) {
            assert_eq!(loaded.resolve_spell(reference), Some(index));
        }
        let path = "definitions/creatures/adult_red_dragon.md";
        let dragon = Entry::parse(path, content::definitions::source_file(path).unwrap()).unwrap();
        assert_eq!(
            creature::spell_references(&dragon),
            ["command", "detect_magic", "scorching_ray", "fireball"]
                .map(|name| content::Reference::Key(format!("dnd2024:spells/{name}")))
        );
        let path = "definitions/creatures/druid.md";
        let druid = Entry::parse(path, content::definitions::source_file(path).unwrap()).unwrap();
        let keys: Vec<_> = creature::spell_references(&druid)
            .into_iter()
            .map(|reference| match reference {
                content::Reference::Key(key) => key,
                content::Reference::Id(id) => id.to_string(),
            })
            .collect();
        assert_eq!(
            keys.first().map(String::as_str),
            Some("dnd2024:spells/druidcraft")
        );
        assert_eq!(
            keys.last().map(String::as_str),
            Some("dnd2024:spells/moonbeam")
        );
        assert_eq!(keys.len(), 7);
        let by_id = content::Reference::Id(loaded.notes[2].entry.as_ref().unwrap().id);
        assert_eq!(loaded.resolve_spell(&by_id), Some(2));
        assert_eq!(
            loaded.resolve_spell(&content::Reference::Key("missing:spell".into())),
            None
        );

        let mut library = Library {
            draft: loaded.notes[0].text.as_str().into(),
            loaded: Some(loaded),
            section: Section::Creatures,
            search: "bronze".into(),
            ..Default::default()
        };
        library.set_open(Some(0));
        fn press_tile(library: &mut Library, name: &str) -> bool {
            let loaded = library.catalogue();
            let dragon = loaded.notes[0].entry.as_ref().unwrap();
            let line = |start: &str| {
                dragon
                    .body
                    .lines()
                    .find(|line| line.starts_with(start))
                    .unwrap()
            };
            let references = spells::resolve(dragon, loaded).references.clone();
            let caster = spells::caster(dragon, line("Spellcasting."));
            let tiles = spells::line(line("At Will:"), caster, &references, loaded).unwrap();
            let Some(tile) = tiles.tiles.iter().find(|tile| tile.name == name) else {
                return false;
            };
            let entry = view::Links::entry(loaded, tile.open).unwrap();
            let (id, path) = (entry.id, entry.path.clone());
            let owner = view::Links::owner(loaded, tile.open);
            library.open_link_to(id, &path, owner.as_deref());
            true
        }
        for (dirty, place, title) in [
            (false, 1, "# Detect Magic"),
            (false, 2, "# Guiding Bolt"),
            (true, 2, ""),
        ] {
            library.open_entry(0);
            library.search = "bronze".into();
            let loaded = library.catalogue();
            let found = loaded.index().find(
                loaded,
                (Scope::All, Section::Creatures, None),
                "bronze",
                &Filter::default(),
            );
            library.matches = Some((
                ListQuery {
                    scope: Scope::All,
                    section: Section::Creatures,
                    unreadable_kind: None,
                    words: "bronze".into(),
                    filter: Filter::default(),
                },
                std::sync::Arc::new(found),
            ));
            library.peek = None;
            if dirty {
                library.draft.push_str("\nUnsaved note.\n");
            }
            let name = if place == 1 {
                "Detect Magic"
            } else {
                "Guiding Bolt"
            };
            assert!(press_tile(&mut library, name), "{name} has a tile");
            if dirty {
                assert_eq!(library.selected(), Some(0));
                assert!(library.draft.ends_with("Unsaved note.\n"));
                assert_eq!(
                    library.peek.as_ref().map(Peek::id),
                    library.catalogue().notes[place]
                        .entry
                        .as_ref()
                        .map(|entry| entry.id),
                    "the spell opens beside the draft"
                );
                let _ = library
                    .draft
                    .replace(library.loaded.as_ref().unwrap().notes[0].text.as_str());
            } else {
                assert_eq!(library.selected(), Some(place));
                assert_eq!(library.section, Section::Spells);
                assert!(library.search.is_empty());
                assert!(library.matches.is_none());
                assert!(!library.source);
                assert!(library.draft.contains(title));
            }
        }
        let loaded = library.loaded.as_mut().unwrap();
        let copy = Note {
            owner: Owner::Campaign(Campaign::local(Uuid::new_v4(), "Ashen Marches", "ashen")),
            path: loaded.notes[1].path.clone(),
            text: loaded.notes[1].text.clone(),
            entry: loaded.notes[1].entry.clone(),
            error: None,
            fault: None,
            manifest_gone: false,
        };
        loaded.notes.fixture_mut().push(copy);
        loaded.fixture_changed();
        library.open_entry(0);
        library.peek = None;
        let loaded = library.catalogue();
        let broken = spells::resolve(&dragon, loaded);
        assert_eq!(
            broken
                .references
                .iter()
                .filter_map(|r| r.as_ref().err().map(String::as_str))
                .collect::<Vec<_>>(),
            [
                "dnd2024:spells/command · No matching entry",
                "dnd2024:spells/detect_magic · More than one matching entry",
                "dnd2024:spells/scorching_ray · No matching entry",
                "dnd2024:spells/fireball · No matching entry",
            ],
        );
        let pressed = press_tile(&mut library, "Detect Magic");
        assert_eq!(
            library.selected(),
            Some(0),
            "a tile for two copies opens neither (pressed: {pressed})"
        );
        assert!(library.peek.is_none(), "nor in Lookup");
        library.loaded.as_mut().unwrap().notes.fixture_mut().pop();
        library.loaded.as_mut().unwrap().fixture_changed();
        library.open_entry(8);
        let loaded = library.loaded.as_mut().unwrap();
        let druid = loaded.notes[8].entry.clone().unwrap();
        spells::resolve(&druid, &*loaded);
        let looked = SPELL_LOOKUPS.get();
        spells::resolve(&druid, &*loaded);
        assert_eq!(
            SPELL_LOOKUPS.get(),
            looked,
            "the Druid's spells are looked up once"
        );
        let loaded = library.loaded.as_mut().unwrap();
        let dragon = loaded.notes[0].entry.clone().unwrap();
        spells::resolve(&dragon, &*loaded);
        let looked = SPELL_LOOKUPS.get();
        spells::resolve(&dragon, &*loaded);
        assert_eq!(SPELL_LOOKUPS.get(), looked);
        loaded.fixture_changed();
        spells::resolve(&dragon, &*loaded);
        assert!(SPELL_LOOKUPS.get() > looked, "a change resolves again");
        let duplicate = loaded.notes[2].clone();
        loaded.notes.fixture_mut().push(Note {
            path: "duplicate.md".into(),
            text: duplicate.text.clone(),
            entry: duplicate.entry.clone(),
            error: None,
            fault: None,
            manifest_gone: false,
            owner: Owner::Builtin,
        });
        assert_eq!(loaded.resolve_spell(&by_id), None);
    }

    #[test]
    fn reviewed_summary_keeps_rules_and_source() {
        let loaded = load(None).unwrap();
        let index = loaded
            .notes
            .iter()
            .position(|note| note.name() == "Level 3: Bard Subclass")
            .unwrap();
        let entry = loaded.notes[index].entry.as_ref().unwrap();
        let mut original = entry.clone();
        original.fields.remove("splat_reading");
        assert_eq!(
            content::contracts::specification(entry).unwrap(),
            content::contracts::specification(&original).unwrap()
        );
        assert_eq!(
            serde_json::to_value(content::required_references(entry).or_stop().unwrap()).unwrap(),
            serde_json::to_value(content::required_references(&original).or_stop().unwrap())
                .unwrap()
        );
        assert!(
            entry
                .body
                .contains("of Lore subclass is detailed after this class’s description")
        );
    }

    #[test]
    fn library_toolbar_explains_the_draft_at_each_blocked_control() {
        let loaded = load(None).unwrap();
        let mut library = loaded_page(loaded);
        library.open_entry(0);
        library.open_entry(1);
        let painted = sd1_painted(&mut library);
        assert!(
            painted.lines().any(|text| text == "Read"),
            "Missing Read: {painted}"
        );

        let text = note_text("Cinder Wolf", "creature", None);
        let note = Note::from_entry(
            Entry::parse("Cinder Wolf.md", &text).unwrap(),
            text.clone(),
            Owner::Campaign(Campaign::local(Uuid::new_v4(), "Ashen Marches", "ashen")),
        );
        let mut library = loaded_page(Loaded::fixture(vec![note]));
        library.open_entry(0);
        library.source = true;
        let _ = library
            .draft
            .replace(text.replacen("# Cinder Wolf", "# Ash Wolf", 1));
        let painted = sd1_painted(&mut library);
        assert!(
            painted
                .lines()
                .any(|text| text.starts_with("The first heading says")),
            "the footer holds the heading warning: {painted}"
        );
        let reason = design::DraftBlocks::EntryInCampaign.long();
        assert!(!painted.lines().any(|text| text == reason));
        let campaigns = Campaigns::default();
        let (view, _) = library
            .reader_view(&PaneFrame::new(), None, &campaigns, None, "")
            .unwrap();
        assert!(view.toolbar.actions.iter().any(|(label, _, why)| {
            *label == "Make NPC note" && why.as_deref() == Some(reason)
        }));
    }

    #[test]
    fn class_names_have_no_colon_and_old_names_stay_aliases() {
        let loaded = load(None).unwrap();
        let colons: Vec<_> = loaded
            .notes
            .iter()
            .map(Note::name)
            .filter(|name| name.ends_with(':'))
            .collect();
        assert!(loaded.notes.len() > 100 && colons.is_empty(), "{colons:?}");
        let index = crate::lookup::ContentIndex::load(&[], None).unwrap();
        for (old, new) in [
            ("Barbarian Subclass:", "Barbarian Subclass"),
            ("Bard Subclass:", "Bard Subclass"),
            ("Druid Subclass:", "Druid Subclass"),
        ] {
            let crate::world::Go::Item(at, _) = index.resolve_link(old, None) else {
                panic!("row-144-link: [[{old}]] does not resolve");
            };
            assert_eq!(index.items[at].entry.name, new, "row-144-link");
            let found = index.search(old);
            assert!(
                found
                    .first()
                    .is_some_and(|&at| index.items[at].entry.name == new),
                "row-144-search: {old} finds {:?}",
                found
                    .iter()
                    .take(3)
                    .map(|&at| &index.items[at].entry.name)
                    .collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn iter8_e_package_plain_readme_is_not_a_second_manifest() {
        let (_temp, module) = package();
        fs::rename(
            module.path.join("Package.md"),
            module.path.join("Marches.md"),
        )
        .unwrap();
        fs::write(module.path.join("Package.md"), "Notes on this adventure.").unwrap();
        let folder = content::read_folder(&module.path).unwrap();
        assert!(folder.errors.is_empty(), "{:?}", folder.errors);
        let loaded = load(Some(&module)).unwrap();
        assert!(loaded.notes.iter().all(|note| note.error.is_none()));
        assert_eq!(
            loaded
                .notes
                .iter()
                .filter(|note| note.is_manifest())
                .count(),
            1
        );
        assert!(loaded.notes.iter().all(|note| note.path != "Package.md"));
        assert_eq!(
            loaded
                .notes
                .iter()
                .find(|note| note.is_manifest())
                .unwrap()
                .path,
            "Marches.md"
        );
        assert!(
            Catalogue::load(std::slice::from_ref(&module), None)
                .unwrap()
                .manifest_problems
                .is_empty()
        );
    }

    #[test]
    fn iter8_e_deleted_manifest_notice_and_action_do_not_guess_a_filename() {
        let filename = "Package.md";
        let (_temp, module) = package();
        fs::remove_file(module.path.join(filename)).unwrap();
        fs::write(
            module.path.join("Wolf.md"),
            note_text("Wolf", "creature", None),
        )
        .unwrap();
        let loaded = load_all(std::slice::from_ref(&module), None).unwrap();
        assert!(loaded.notes.iter().any(|note| note.name() == "Wolf"));
        let (about, note) = loaded
            .notes
            .iter()
            .enumerate()
            .find(|(_, note)| note.is_manifest() && note.owner.is_package(module.id))
            .expect("the missing manifest still has an About row");
        assert_eq!(
            note.error.as_deref(),
            Some(crate::content_workspace::DELETED_MANIFEST)
        );
        assert!(
            note.about_label(false).starts_with(icons::WARN),
            "iter-24-L-FC2-deleted: {}",
            note.about_label(false)
        );
        assert!(!loaded.unreadable_counted, "iter-24-L-FC2-deleted-header");
        assert!(
            loaded
                .diagnostic_texts()
                .iter()
                .any(|message| message.contains("Package.md"))
        );
        let catalogue = Catalogue::load(std::slice::from_ref(&module), None).unwrap();
        assert_eq!(
            catalogue.manifest_problems[&module.id],
            "The package manifest was deleted. Entries are still available. Write it again, or restore it from a backup."
        );
        let mut library = loaded_page(loaded);
        library.set_open(Some(about));
        let rendered = sd1_painted(&mut library);
        assert!(
            rendered.contains("The package manifest was deleted."),
            "{rendered}"
        );
        assert!(rendered.contains("Write the manifest again"), "{rendered}");
        assert!(!rendered.contains("Missing YAML frontmatter"), "{rendered}");
        let warning = colors().result.warning;
        assert_eq!(
            owner_line_look(&mut library, "Test · Manifest deleted"),
            Some((icons::WARN.to_owned(), warning)),
            "row-125-manifest-deleted ({filename})"
        );
        assert!(rendered.contains("Show folder"), "{rendered}");
        assert!(!rendered.contains("Show file"), "{rendered}");
        assert!(!rendered.contains("Package.md"), "{rendered}");
    }

    #[test]
    fn iter9_e_empty_or_malformed_manifest_still_opens_for_repair() {
        let filename = "Package.md";
        let (_temp, module) = package();
        let path = module.path.join(filename);
        for bad in ["", "---\nsplat_id: [\n---\n"] {
            fs::write(&path, bad).unwrap();
            let loaded = load(Some(&module)).unwrap();
            let note = loaded.notes.iter().find(|note| note.is_manifest()).unwrap();
            assert_eq!(note.path, filename);
            assert_eq!(note.text.as_str(), bad);
            assert!(note.error.is_some());
            assert!(
                crate::content_workspace::repair_problem(filename, bad)
                    .0
                    .is_some()
            );
            let catalogue = Catalogue::load(std::slice::from_ref(&module), None).unwrap();
            assert!(catalogue.manifest_problems[&module.id].starts_with(filename));
            assert!(catalogue.manifest_problems[&module.id].contains("cannot be read"));
        }
        fs::write(&path, [0xff]).unwrap();
        let loaded = load(Some(&module)).unwrap();
        assert!(
            loaded
                .notes
                .iter()
                .any(|note| note.path == filename && note.error.is_some())
        );
        let moved = module.path.join("Moved.md");
        fs::rename(&path, &moved).unwrap();
        assert!(
            load(Some(&module))
                .unwrap()
                .notes
                .iter()
                .any(|note| note.is_manifest() && note.error.is_some())
        );
        fs::remove_file(&moved).unwrap();
        fs::write(
            &path,
            content::patch_fields(
                &note_text("Test", "package", Some("test")),
                &[("splat_id", Some(module.id.to_string().into()))],
            )
            .unwrap(),
        )
        .unwrap();
        assert!(
            Catalogue::load(std::slice::from_ref(&module), None)
                .unwrap()
                .manifest_problems
                .is_empty()
        );
        assert!(
            load(Some(&module))
                .unwrap()
                .notes
                .iter()
                .all(|note| note.error.is_none())
        );
    }

    #[test]
    fn iter9_e_manifest_write_rechecks_the_offered_action() {
        let (_temp, module) = package();
        let path = module.path.join("Package.md");
        fs::remove_file(&path).unwrap();
        let bad = "---\nsplat_id: [\n---\n";
        fs::write(&path, bad).unwrap();
        assert!(
            crate::content_workspace::ManifestWrite::write_as(&module, "Package.md", false)
                .is_err()
        );
        assert_eq!(fs::read(&path).unwrap(), bad.as_bytes());
        let moved = module.path.join("Moved.md");
        fs::rename(&path, &moved).unwrap();
        assert!(
            crate::content_workspace::ManifestWrite::write_as(&module, "Package.md", true).is_err()
        );
        assert!(!path.exists());
        assert_eq!(fs::read(&moved).unwrap(), bad.as_bytes());
        fs::write(&path, "My README.\n").unwrap();
        assert!(
            crate::content_workspace::ManifestWrite::write_as(&module, "Package.md", false)
                .is_err()
        );
        assert_eq!(fs::read(&path).unwrap(), b"My README.\n");
    }

    #[test]
    fn iter9_e_plain_manifest_named_readme_is_never_replaced() {
        for readme in [
            "A package description without front matter.\n",
            "Overview\n---\n\nNotes.\n\n---\n\nMore.\n",
            "Notes.\r\n\r\n---\r\n\r\nMore.\r\n",
        ] {
            let (_temp, module) = package();
            let path = module.path.join("Package.md");
            fs::write(&path, readme).unwrap();
            let loaded = load(Some(&module)).unwrap();
            let note = loaded.notes.iter().find(|note| note.is_manifest()).unwrap();
            assert_eq!(
                note.error.as_deref(),
                Some(crate::content_workspace::DELETED_MANIFEST)
            );
            assert_eq!(note.name(), "Test");
            assert!(
                crate::content_workspace::ManifestWrite::write(&module)
                    .is_err_and(|why| why.contains("Package.md holds another note"))
            );
            assert_eq!(fs::read(&path).unwrap(), readme.as_bytes());
        }
    }

    #[test]
    fn iter10_e_stale_manifest_write_result_clears_on_reload() {
        use crate::content_workspace::ManifestWrite;
        let (_temp, module) = package();
        let path = module.path.join("Package.md");
        fs::remove_file(&path).unwrap();
        let mut kept = LibraryKept::default();
        kept.set_manifest(ManifestWrite::write(&module).unwrap());
        kept.files_changed(&design::results::FileEvent::Reload);
        assert!(kept.manifest().is_some_and(ManifestWrite::on_disk));
        let readme = "Notes on this adventure.\n";
        fs::write(&path, readme).unwrap();
        kept.files_changed(&design::results::FileEvent::Reload);
        assert!(kept.manifest().is_none());
        assert_eq!(fs::read(&path).unwrap(), readme.as_bytes());
        fs::remove_file(&path).unwrap();
        kept.set_manifest(ManifestWrite::write(&module).unwrap());
        fs::remove_file(&path).unwrap();
        kept.files_changed(&design::results::FileEvent::Reload);
        assert!(kept.manifest().is_none());
        let broken = "---\nsplat_kind: [\n---\n";
        fs::write(&path, broken).unwrap();
        kept.set_manifest(ManifestWrite::write(&module).unwrap());
        assert!(kept.manifest().unwrap().replaced());
        fs::write(&path, broken).unwrap();
        kept.files_changed(&design::results::FileEvent::Reload);
        assert!(kept.manifest().is_none());
        assert_eq!(fs::read(&path).unwrap(), broken.as_bytes());
    }

    #[test]
    fn iter8_e_manifest_repair_message_names_actual_file() {
        let filename = "Package.md";
        let (_temp, module) = package();
        let path = module.path.join(filename);
        let broken = "---\nsplat_namespace: [\n---\n";
        fs::write(&path, broken).unwrap();
        let write = crate::content_workspace::ManifestWrite::write(&module).unwrap();
        assert_eq!(write.path(), filename);
        assert!(write.replaced());
        let (entries, faults) = content::read_directory(&module.path).unwrap();
        assert!(faults.is_empty(), "{faults:?}");
        assert_eq!(entries.len(), 1, "repair leaves one manifest");
        assert_eq!(local_module(&module.path).unwrap().id, module.id);
        assert_eq!(
            write.message(),
            format!(
                "{filename} was written again. It now has the package’s name and ID in the \
                 current format. Undo puts your old text back."
            )
        );
        write.undo().unwrap();
        assert_eq!(fs::read(&path).unwrap(), broken.as_bytes());
    }

    #[test]
    fn iter8_e_new_package_manifest_is_package_md() {
        let temp = tempfile::tempdir().unwrap();
        let module = create_module(&temp.path().join("new"), "New", "new").unwrap();
        assert!(module.path.join("Package.md").is_file());
        let loaded = load(Some(&module)).unwrap();
        let manifest = loaded.notes.iter().find(|note| note.is_manifest()).unwrap();
        assert_eq!(manifest.path, "Package.md");
        assert_eq!(manifest.entry.as_ref().unwrap().id, module.id);

        let mut campaigns = Campaigns::at(temp.path().join("settings.json"));
        let mut drafts = splat_content::recovery::Drafts::default();
        let mut library = Library::default();
        library.toggle_package_form();
        let folder = temp.path().join("books");
        library.set_package_name("Atlas");
        library.set_package_folder(&folder.to_string_lossy(), &campaigns);
        library.toggle_package_used();
        library.set_package_path(&module.path.to_string_lossy());
        library.add_package_folder(&mut campaigns);
        assert_eq!(campaigns.modules()[0].id, module.id);
        library.recover(&mut drafts, &campaigns);
        drafts.restart();
        library = Library::default();
        library.recover(&mut drafts, &campaigns);
        let view = library.package_form_view(&campaigns);
        assert!(library.forms().0 && view.path.is_empty());
        assert_eq!(view.name, "Atlas");
        assert_eq!(view.folder, folder.to_string_lossy());
        assert!(library.package.creation.not_used);
        library.set_package_path("Another folder");
        let campaign = sd1_campaign(temp.path());
        campaigns.open_for_test(&campaign);
        library.set_package_folder(&campaign.path.to_string_lossy(), &campaigns);
        library.create_package(&mut campaigns);
        assert!(
            !campaign.path.join("atlas").exists(),
            "the campaign stays untouched"
        );
        library.set_package_folder(&module.path.join("nested").to_string_lossy(), &campaigns);
        library.create_package(&mut campaigns);
        assert!(
            !module.path.join("nested").exists(),
            "overlap checked before writing"
        );
        #[cfg(unix)]
        {
            let moved = temp.path().join("moved");
            fs::rename(&module.path, &moved).unwrap();
            std::os::unix::fs::symlink(&moved, &module.path).unwrap();
            for parent in [&moved, &module.path] {
                library.set_package_folder(&parent.to_string_lossy(), &campaigns);
                library.create_package(&mut campaigns);
                assert!(
                    !moved.join("atlas").exists(),
                    "a moved package must stay separate"
                );
            }
        }
        library.set_package_folder(&folder.to_string_lossy(), &campaigns);
        library.set_package_name("New");
        library.create_package(&mut campaigns);
        assert!(
            !folder.exists(),
            "duplicate namespace checked before writing"
        );
        library.set_package_name("Atlas");
        library.create_package(&mut campaigns);
        assert!(folder.join("atlas/Package.md").is_file());
        library.recover(&mut drafts, &campaigns);
        drafts.restart();
        library = Library::default();
        library.recover(&mut drafts, &campaigns);
        let view = library.package_form_view(&campaigns);
        assert!(library.forms().0 && !view.discard);
        assert_eq!(view.path, "Another folder");

        let manifest = campaign.path.join("Campaign.md");
        let original = fs::read(&manifest).unwrap();
        let write = campaigns
            .choose_in_campaign(campaign.id, module.id, None)
            .unwrap();
        let undo = crate::content_workspace::Made::choice(write);
        let chosen = fs::read(&manifest).unwrap();
        assert_ne!(original, chosen);
        let atlas = campaigns
            .modules()
            .iter()
            .find(|m| m.name == "Atlas")
            .unwrap()
            .id;
        campaigns.set_selection_draft(Some(campaign.id));
        assert!(
            campaigns
                .choose_in_campaign(campaign.id, atlas, None)
                .is_err()
        );
        assert!(undo.undo(&campaigns).is_err());
        assert_eq!(fs::read(&manifest).unwrap(), chosen);
        campaigns.set_selection_draft(None);
        assert!(
            campaigns
                .choose_in_campaign(Uuid::new_v4(), atlas, None)
                .is_err()
        );
        #[cfg(unix)]
        {
            let moved = campaign.path.join("choice.aside");
            fs::rename(&manifest, &moved).unwrap();
            std::os::unix::fs::symlink(&moved, &manifest).unwrap();
            assert!(
                undo.undo(&campaigns).is_err()
                    && fs::symlink_metadata(&manifest)
                        .unwrap()
                        .file_type()
                        .is_symlink()
                    && fs::read(&moved).unwrap() == chosen,
                "Choice Undo refuses a symbolic link at the campaign file"
            );
            fs::remove_file(&manifest).unwrap();
            fs::rename(&moved, &manifest).unwrap();
        }
        undo.undo(&campaigns).unwrap();
        assert_eq!(fs::read(&manifest).unwrap(), original);

        let moved = campaign.path.join("Campaign.md.aside");
        fs::rename(&manifest, &moved).unwrap();
        library.set_package_name("Briar");
        library.set_package_folder(&folder.to_string_lossy(), &campaigns);
        library.create_package(&mut campaigns);
        fs::rename(&moved, &manifest).unwrap();
        assert!(campaigns.modules().iter().any(|m| m.name == "Briar"));
        assert!(library.package_form_view(&campaigns).name.is_empty());
        let loaded = load_all(campaigns.modules(), Some(&campaign)).unwrap();
        library.accept_load(loaded, &mut campaigns);
        assert!(
            library
                .error
                .as_ref()
                .unwrap()
                .words()
                .contains("Created and registered “Briar” in "),
            "the partial success names the registered package"
        );
    }

    #[test]
    fn create_register_and_edit_preserves_identity_and_external_changes() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("module");
        assert_eq!(
            create_module(&root, "Dnd2024", "dnd2024").unwrap_err(),
            "Dnd2024 is reserved. Choose another package name."
        );
        assert!(!root.exists());
        let m = create_module(&root, "My Homebrew", "my_homebrew").unwrap();
        assert_eq!(local_module(&root).unwrap().id, m.id);
        assert!(create_module(&root, "Overwrite", "other").is_err());
        let text = note_text("Goblin", "creature", None);
        let entry =
            crate::test_support::write_note_fixture(&root, "Goblin.md", None, &text).unwrap();
        assert!(crate::test_support::write_note_fixture(&root, "Goblin.md", None, &text).is_err());
        let edited = format!("{text}New description\n");
        assert_eq!(
            crate::test_support::write_note_fixture(&root, "Goblin.md", Some(&text), &edited)
                .unwrap()
                .id,
            entry.id
        );
        fs::write(root.join("Goblin.md"), "external edit").unwrap();
        assert!(
            crate::test_support::write_note_fixture(&root, "Goblin.md", Some(&edited), &text)
                .is_err()
        );
        assert_eq!(
            fs::read_to_string(root.join("Goblin.md")).unwrap(),
            "external edit"
        );
        assert!(
            crate::test_support::write_note_fixture(&root, "../escape.md", None, &text).is_err()
        );
        #[cfg(unix)]
        {
            use crate::content_workspace::EntryUse;
            let campaign = sd1_campaign(temp.path());
            let mut campaigns = Campaigns::at(temp.path().join("settings.json"));
            campaigns.open_for_test(&campaign);
            campaigns.register_module(m.clone()).unwrap();
            let folder = root.join("Rules");
            let moved = root.join("Moved");
            let manifest = campaign
                .path
                .join(CampaignDocument::load(&campaign).unwrap().path);
            let original = fs::read(&manifest).unwrap();
            for (choose, failed) in [(false, false), (true, false), (true, true)] {
                let mut page = loaded_page(load_all(campaigns.modules(), Some(&campaign)).unwrap());
                let path = "Rules/Watch.md";
                let text = note_text("Watch", "rule", None);
                page.open_new_entry();
                page.set_new_name("Watch");
                let (entry, wrote) =
                    splat_content_ui::file_act::save_entry(&root, path, None, &text).unwrap();
                let usage = if failed {
                    EntryUse::ChoiceFailed(campaign.id, "Choice failed.".into())
                } else if choose {
                    let choice = campaigns
                        .choose_in_campaign(campaign.id, m.id, Some(entry.id))
                        .unwrap();
                    EntryUse::Active(campaign.id, Some(choice))
                } else {
                    EntryUse::Elsewhere
                };
                fs::rename(&folder, &moved).unwrap();
                std::os::unix::fs::symlink(&moved, &folder).unwrap();
                page.created_entry(Owner::Package(m.clone()), entry, wrote, usage, &campaigns);
                page.begin(&StateContext::new(), &mut campaigns);
                let lines = page.empty_reader_footer(&PaneFrame::new(), &campaigns);
                let press = || {
                    lines
                        .iter()
                        .find(|line| line.words.contains("Created “Watch”."))
                        .and_then(|line| line.press_undo())
                        .expect("A completed creation keeps its result and Undo")
                };
                let undo = press();
                let words = footer_words(&lines).join(" ");
                assert!(
                    page.open_file().is_none()
                        && !page.entry_draft()
                        && !page.form_open()
                        && words.contains("symbolic links")
                        && words.contains("Choice failed.") == failed,
                    "Show the path and any choice fault without opening the entry: {words}"
                );
                page.press_footer(undo, &StateContext::new(), &mut campaigns);
                assert!(
                    moved.join("Watch.md").exists()
                        && page.kept.ticket_of(KeptKind::Made).is_some(),
                    "Undo cannot remove the created note through a symbolic link"
                );
                fs::remove_file(&folder).unwrap();
                fs::rename(&moved, &folder).unwrap();
                if choose && !failed {
                    let chosen = fs::read(&manifest).unwrap();
                    let moved_campaign = temp.path().join("moved-campaign");
                    fs::rename(&campaign.path, &moved_campaign).unwrap();
                    std::os::unix::fs::symlink(&moved_campaign, &campaign.path).unwrap();
                    page.error = None;
                    page.press_footer(press(), &StateContext::new(), &mut campaigns);
                    assert!(
                        page.error
                            .as_ref()
                            .is_some_and(|error| error.words().contains("symbolic link")
                                && error.words().contains(&campaign.path.display().to_string()))
                            && fs::read(root.join(path)).unwrap() == text.as_bytes()
                            && fs::read(&manifest).unwrap() == chosen
                            && page.kept.ticket_of(KeptKind::Made) == press().ticket,
                        "A redirected campaign folder blocks the whole Undo and keeps both files and the ticket"
                    );
                    fs::remove_file(&campaign.path).unwrap();
                    fs::rename(&moved_campaign, &campaign.path).unwrap();
                }
                page.disk_change = Some(DiskChange::at_path(None));
                page.press_footer(press(), &StateContext::new(), &mut campaigns);
                assert!(
                    page.error
                        .take()
                        .is_some_and(|e| e.words() == CHANGED_FILE_FIRST.as_str())
                        && fs::read(root.join(path)).unwrap() == text.as_bytes()
                        && page.kept.ticket_of(KeptKind::Made) == press().ticket,
                    "A delayed creation Undo checks the live lock"
                );
                page.disk_change = None;
                page.press_footer(press(), &StateContext::new(), &mut campaigns);
                assert!(
                    !root.join(path).exists()
                        && page.kept.ticket_of(KeptKind::Made).is_none()
                        && fs::read(&manifest).unwrap() == original,
                    "The same creation ticket works after the path is restored"
                );
            }
        }
    }
    #[test]
    fn undo_discard_is_offered_only_to_the_note_it_came_from() {
        let temp = tempfile::tempdir().unwrap();
        let first = create_module(&temp.path().join("first"), "First", "first").unwrap();
        let second = create_module(&temp.path().join("second"), "Second", "second").unwrap();
        let note = |module: &Module, path: &str| Note {
            path: path.into(),
            text: crate::design::memo::Revised::default(),
            entry: None,
            error: None,
            fault: None,
            manifest_gone: false,
            owner: Owner::Package(module.clone()),
        };
        let mut kept = LibraryKept::default();
        kept.set_discarded(&note(&first, "a.md"), "words".to_owned());
        assert_eq!(kept.discarded(&note(&first, "a.md")), Some("words"));
        assert!(kept.discarded(&note(&first, "b.md")).is_none());
        assert!(kept.discarded(&note(&second, "a.md")).is_none());
        let campaign = Note {
            owner: Owner::Campaign(Campaign::local(
                first.id,
                "Campaign",
                temp.path().join("campaign"),
            )),
            ..note(&first, "a.md")
        };
        assert!(kept.discarded(&campaign).is_none());

        let mut campaigns = Campaigns::at(temp.path().join("settings.json"));
        let path = "Rules/A.md";
        let notes = [(&first, "Ash"), (&second, "Birch")]
            .into_iter()
            .map(|(module, name)| {
                let text = note_text(name, "rule", None);
                let file = module.path.join(path);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, &text).unwrap();
                Note::from_entry(
                    Entry::parse(path, &text).unwrap(),
                    text,
                    Owner::Package(module.clone()),
                )
            })
            .collect();
        let mut library = loaded_page(Loaded::fixture(notes));
        let undo = |ticket| Press {
            id: LibraryPress::Undo,
            ticket: Some(ticket),
        };
        let ctx = StateContext::new();
        open_file(&mut library, 0);
        library.edit_draft("Exact words for Ash.");
        library.discard();
        let delayed = library.kept.ticket_of(KeptKind::Discarded).unwrap();
        let ash = library.kept.ticket_of(KeptKind::Discarded).unwrap();
        open_file(&mut library, 1);
        let saved = format!("{}\nBirch survives.\n", library.draft.as_str());
        library.edit_draft(&saved);
        library.save(&campaigns);
        assert_eq!(fs::read_to_string(second.path.join(path)).unwrap(), saved);
        library.edit_draft("Other words for Birch.");
        library.discard();
        let birch = library.kept.ticket_of(KeptKind::Discarded).unwrap();
        library.press_footer(undo(delayed), &ctx, &mut campaigns);
        assert_eq!(
            library.draft.as_str(),
            saved,
            "A delayed press must leave Birch alone"
        );
        library.refresh_destination(&second.path, &ctx, &campaigns);
        open_file(&mut library, 0);
        library.press_footer(undo(ash), &ctx, &mut campaigns);
        assert_eq!(library.draft.as_str(), "Exact words for Ash.");
        assert_eq!(fs::read_to_string(second.path.join(path)).unwrap(), saved);
        library.discard();
        fs::write(first.path.join(path), "Changed elsewhere.").unwrap();
        library.refresh_destination(&first.path, &ctx, &campaigns);
        assert!(
            library
                .kept
                .discarded(&library.catalogue().notes[0])
                .is_none()
        );
        open_file(&mut library, 1);
        library.press_footer(undo(birch), &ctx, &mut campaigns);
        assert_eq!(library.draft.as_str(), "Other words for Birch.");
    }

    fn same_path_notes(text: &str, shared: Uuid, root: &Path) -> Vec<Note> {
        let module = |id: Uuid, name: &str| Module {
            id,
            name: name.into(),
            path: root.join(name),
        };
        let note = |owner: Owner| Note {
            path: "Rules/X.md".into(),
            entry: Entry::parse("Rules/X.md", text).ok(),
            text: crate::design::memo::Revised::new(text.to_owned().into()),
            error: None,
            fault: None,
            manifest_gone: false,
            owner,
        };
        vec![
            note(Owner::Package(module(shared, "a"))),
            note(Owner::Campaign(Campaign::local(
                shared,
                "B1",
                root.join("b1"),
            ))),
            note(Owner::Package(module(Uuid::new_v4(), "b2"))),
        ]
    }

    fn fix_fixture() -> (String, Entry, FileId, Uuid) {
        let text = format!(
            "{}\n**Hit Points** 45\n",
            note_text("Guard", "creature", None)
                .replace("| Hit Points |  |", "| Hit Points | 1 |")
                .replacen("# Guard", "# Old Guard", 1)
        );
        let entry = Entry::parse("Rules/X.md", &text).unwrap();
        let shared = Uuid::new_v4();
        (
            text,
            entry,
            (OwnerKey::Package(shared), "Rules/X.md".into()),
            shared,
        )
    }

    fn open_file(library: &mut Library, at: usize) -> FileId {
        library.open_entry(at);
        assert_eq!(library.selected(), Some(at), "fixture: entry {at} opens");
        Loaded::file_key(&library.catalogue().notes[at])
    }

    fn same_path_library(text: &str, shared: Uuid, root: &Path, kept: LibraryKept) -> Library {
        Library {
            loaded: Some(Loaded::fixture(same_path_notes(text, shared, root))),
            kept,
            ..Default::default()
        }
    }

    const OTHER_FILES: [(usize, &str); 2] =
        [(1, "same UUID, other kind"), (2, "same path, other owner")];

    #[test]
    fn a_heading_fix_undo_belongs_to_its_whole_file() {
        let temp = tempfile::tempdir().unwrap();
        let (text, entry, a, shared) = fix_fixture();
        let mut kept = LibraryKept::default();
        let mut after = crate::design::text_draft::TextDraft::new(text);
        assert!(Library::fix_heading(&mut after, &mut kept, a, &entry));
        let mut library = same_path_library(&after, shared, temp.path(), kept);
        check_fix_owner(&mut library, Library::heading_undo_applies);
    }

    fn check_fix_owner(library: &mut Library, applies: impl Fn(&Library, &FileId) -> bool) {
        let file = open_file(library, 0);
        assert!(applies(library, &file), "A's Undo shows and acts on A");
        for (at, case) in OTHER_FILES {
            let file = open_file(library, at);
            assert!(!applies(library, &file), "{case}");
        }
        let file = open_file(library, 0);
        assert!(applies(library, &file), "A → B → A: the Undo is back on A");
    }

    #[test]
    fn a_stat_fix_undo_belongs_to_its_whole_file() {
        let temp = tempfile::tempdir().unwrap();
        let (text, entry, a, shared) = fix_fixture();
        let (key, label, value, _) = creature::vital_checks(&entry)[0].clone();
        let mut fixed = Library {
            draft: (text).into(),
            ..Default::default()
        };
        Library::fix_stat(
            (&mut fixed.kept, &mut fixed.draft, &mut fixed.error),
            a,
            &entry,
            (key, label, value),
        );
        let kept = std::mem::take(&mut fixed.kept);
        let mut library = same_path_library(&fixed.draft, shared, temp.path(), kept);
        check_fix_owner(&mut library, |page, file| {
            page.stat_result_for(file).is_some()
        });
    }

    #[test]
    fn a_heading_fix_and_a_stat_fix_keep_their_own_slots() {
        let (text, entry, a, _) = fix_fixture();
        let (key, label, value, _) = creature::vital_checks(&entry)[0].clone();
        let mut library = Library {
            draft: (text).into(),
            ..Default::default()
        };
        Library::fix_stat(
            (&mut library.kept, &mut library.draft, &mut library.error),
            a.clone(),
            &entry,
            (key, label, value),
        );
        let stat_after = library.draft.as_str().to_owned();
        let stat_entry = Entry::parse("Rules/X.md", &stat_after).unwrap();
        let mut heading_after = crate::design::text_draft::TextDraft::new(stat_after.clone());
        Library::fix_heading(
            &mut heading_after,
            &mut library.kept,
            a.clone(),
            &stat_entry,
        );
        assert_ne!(
            stat_after,
            heading_after.as_str(),
            "fixture: the heading fix changed it"
        );
        assert!(
            library.stat_result_for(&a).is_some(),
            "a heading fix keeps the stat Undo"
        );
        let _ = library.draft.replace(heading_after.into_string());
        assert!(
            library.heading_undo_applies(&a),
            "the heading Undo stands beside the stat Undo"
        );
    }

    #[test]
    fn every_kept_result_comes_with_its_mark_from_its_real_writer() {
        let temp = tempfile::tempdir().unwrap();
        let m = create_module(&temp.path().join("module"), "Module", "test").unwrap();
        for name in ["Ash", "Brand", "Cinder", "Dusk"] {
            fs::write(
                m.path.join(format!("{name}.md")),
                note_text(name, "rule", None),
            )
            .unwrap();
        }
        let source = create_module(&temp.path().join("source"), "Source", "source").unwrap();
        for (creature, encounter) in [("Wolf", "Ambush"), ("Boar", "Raid")] {
            let text = note_text(creature, "creature", None);
            let id = Entry::parse("x.md", &text).unwrap().id;
            fs::write(source.path.join(format!("{creature}.md")), text).unwrap();
            let path = format!("{encounter}.md");
            let fields = format!(
                "splat_id: {}\nsplat_kind: encounter\nsplat_name: {encounter}\nsplat_encounter:\n  roster:\n  - key: foe\n    creature: {{id: {id}}}\n    side: enemies\n    controller: {{kind: manual, role: gm}}\n  sides:\n    party: {{hostile_to: [enemies]}}\n    enemies: {{hostile_to: [party]}}\n  assumptions: []\n  completion: {{mode: manual}}\n  limits: {{rounds: 20, resolution_events: 10000}}\n",
                Uuid::new_v4()
            );
            let text =
                content::formats::fixture(&path, &fields, &format!("\n# {encounter}\n")).unwrap();
            fs::write(m.path.join(path), text).unwrap();
        }
        let mut campaigns = Campaigns::at(temp.path().join("settings.json"));
        let unregistered: Vec<Module> = ["U1", "U2"]
            .into_iter()
            .map(|name| create_module(&temp.path().join(name), name, &name.to_lowercase()).unwrap())
            .collect();
        for module in [&m, &source].into_iter().chain(&unregistered) {
            campaigns.register_module(module.clone()).unwrap();
        }
        let campaign = sd1_campaign(temp.path());
        campaigns.open_for_test(&campaign);
        let mut library = loaded_page(load_all(&[m.clone(), source.clone()], None).unwrap());
        let at = |library: &Library, name: &str| {
            let path = format!("{name}.md");
            let notes = &library.catalogue().notes;
            notes.iter().position(|note| note.path == path).unwrap()
        };
        let newest = |library: &Library| library.kept.kinds_newest_first().first().copied();
        let replaced = |library: &Library, kind: KeptKind, before: Option<design::ResultOrder>| {
            let marks = library.kept.kinds_newest_first();
            assert_eq!(marks.first(), Some(&kind), "{kind:?}: the newest");
            assert_eq!(
                marks.iter().filter(|at| **at == kind).count(),
                1,
                "{kind:?}: one"
            );
            assert!(
                library.kept.order_of(kind) > before,
                "{kind:?}: a newer order"
            );
        };

        for name in ["Ash", "Brand"] {
            let before = library.kept.order_of(KeptKind::ScopeNotice);
            library.scope = Scope::Package(Uuid::new_v4());
            library.open_entry(at(&library, name));
            replaced(&library, KeptKind::ScopeNotice, before);
        }
        let painted = page_words;
        let notice = "Scope is now All sources, to show Brand.";
        let shown = painted(&mut library, &mut campaigns);
        assert!(
            shown.contains(notice) && library.kept.scope_notice().is_some(),
            "the scope notice shows after the list's frames\n{shown}"
        );
        library.search = "Ash".into();
        let searched = painted(&mut library, &mut campaigns);
        assert!(
            !searched.contains(notice) && library.kept.scope_notice().is_none(),
            "a search ends the scope notice\n{searched}"
        );
        library.search.clear();
        library.scope = Scope::Package(Uuid::new_v4());
        library.open_entry(at(&library, "Ash"));
        assert!(
            painted(&mut library, &mut campaigns)
                .contains("Scope is now All sources, to show Ash."),
            "fixture: a new notice shows"
        );
        library.scope = Scope::Builtin;
        let _ = painted(&mut library, &mut campaigns);
        assert!(
            library.kept.scope_notice().is_none(),
            "the DM's scope change ends the scope notice"
        );
        library.scope = Scope::Package(Uuid::new_v4());
        library.open_entry(at(&library, "Brand"));
        assert!(
            painted(&mut library, &mut campaigns)
                .contains("Scope is now All sources, to show Brand."),
            "fixture: a new notice shows"
        );
        library.scope = Scope::Campaign;
        let empty = painted(&mut library, &mut campaigns);
        assert!(
            empty.contains("No entries of your own yet"),
            "fixture: the empty Campaign scope\n{empty}"
        );
        assert!(
            library.kept.scope_notice().is_none() && !empty.contains("Scope is now All sources"),
            "an empty Campaign scope ends the scope notice\n{empty}"
        );
        library.scope = Scope::All;
        let earlier = m.path.join("Earlier/Brand.md");
        fs::create_dir(earlier.parent().unwrap()).unwrap();
        let initial = note_text("Ember", "rule", None);
        fs::write(&earlier, &initial).unwrap();
        library.loaded = Some(load_all(&[m.clone(), source.clone()], None).unwrap());
        for name in ["Earlier/Brand", "Brand"] {
            let copy = library
                .catalogue()
                .duplicate_entry(at(&library, name))
                .unwrap();
            library.give_new_identity(&copy, &campaigns).unwrap();
        }
        let brand = library
            .kept
            .separations
            .newest_first(&())
            .next()
            .unwrap()
            .ticket_for_caller_test();
        let saved = library.draft.as_str().to_owned();
        let lines = library.empty_reader_footer(&PaneFrame::new(), &campaigns);
        let repairs: Vec<_> = lines
            .iter()
            .filter(|line| line.words.contains("is now a separate entry."))
            .collect();
        assert_eq!(
            repairs
                .iter()
                .map(|line| line.undo.as_ref().unwrap().label.as_str())
                .collect::<Vec<_>>(),
            ["Undo separate Brand.md", "Undo separate Earlier/Brand.md"],
            "Both repairs have distinct Undo labels in newest-first order"
        );
        let unsaved = format!("{saved}\nUnsaved words.\n");
        let _ = library.draft.replace(unsaved.clone());
        let alias = m.path.join("Alias.md");
        fs::hard_link(m.path.join("Brand.md"), &alias).unwrap();
        library.loaded = Some(load_all(&[m.clone(), source.clone()], None).unwrap());
        library.set_open(Some(at(&library, "Alias")));
        let index = library.selected().unwrap();
        let loaded = library.loaded.as_mut().unwrap();
        let entry = loaded.notes[index].entry.clone();
        loaded.edit(index, |note| note.entry = None);
        let no_id = library.form_footer(&PaneFrame::new(), &campaigns);
        let waiting: Vec<_> = no_id
            .iter()
            .filter(|line| line.words.contains("is now a separate entry."))
            .collect();
        assert!(
            waiting.len() == 2
                && waiting
                    .iter()
                    .all(|line| line.undo.as_ref().unwrap().lock.reason()
                        == Some(UNDO_WAITS_FOR_DRAFT.as_str())
                        && line.press_undo().is_none()),
            "An unreadable ID under another path blocks every separation Undo"
        );
        library
            .loaded
            .as_mut()
            .unwrap()
            .edit(index, |note| note.entry = entry);
        let form = library.form_footer(&PaneFrame::new(), &campaigns);
        let locked: Vec<_> = form
            .iter()
            .filter(|line| line.words.contains("is now a separate entry."))
            .collect();
        assert!(
            locked.len() == 2
                && locked[0].undo.as_ref().unwrap().lock.reason()
                    == Some(UNDO_WAITS_FOR_DRAFT.as_str())
                && locked[0].press_undo().is_none()
                && locked[1].press_undo().is_some(),
            "Only the open Library entry waits for its draft through another path"
        );
        library.press_footer(
            repairs[0].press_undo().unwrap(),
            &StateContext::new(),
            &mut campaigns,
        );
        assert!(
            library
                .error
                .take()
                .is_some_and(|error| error.words() == UNDO_WAITS_FOR_DRAFT.as_str())
                && fs::read_to_string(m.path.join("Brand.md")).unwrap() == saved,
            "A stale press explains the draft lock and leaves the file alone"
        );
        library.press_footer(
            repairs[1].press_undo().unwrap(),
            &StateContext::new(),
            &mut campaigns,
        );
        assert!(
            fs::read_to_string(&earlier).unwrap() == initial
                && library.catalogue().notes[at(&library, "Earlier/Brand")]
                    .text
                    .as_str()
                    == initial
                && library.kept.separations.get_by(&brand).is_some()
                && library.draft.as_str() == unsaved
                && fs::read_to_string(m.path.join("Brand.md")).unwrap() == saved,
            "Undo restores the earlier entry and keeps the open entry and its ticket"
        );
        fs::remove_file(alias).unwrap();
        library.loaded = Some(load_all(&[m.clone(), source.clone()], None).unwrap());
        library.set_open(Some(at(&library, "Brand")));
        let _ = library
            .draft
            .replace(format!("{}\nSaved edit.\n", library.draft.as_str()));
        library.save_selected(false);
        assert!(
            library.kept.separations.get_by(&brand).is_none(),
            "Saving Brand ends its ticket without a reload"
        );
        let mut other = Library::default();
        let local = campaign.path.join("Local.md");
        fs::write(&local, note_text("Local", "rule", None)).unwrap();
        other.loaded = Some(load_all(&[], Some(&campaign)).unwrap());
        let copy = other
            .loaded
            .as_ref()
            .unwrap()
            .duplicate_entry(at(&other, "Local"))
            .unwrap();
        other.give_new_identity(&copy, &campaigns).unwrap();
        let ticket = other
            .kept
            .separations
            .newest_first(&())
            .next()
            .unwrap()
            .ticket_for_caller_test();
        let separated = fs::read(&local).unwrap();
        let second = sd1_campaign(&temp.path().join("second"));
        campaigns.open_for_test(&second);
        assert!(
            !reader_words(&mut other, &campaigns)
                .iter()
                .any(|line| line.contains("Local.md is now a separate entry.")),
            "Hide a separation owned by another campaign"
        );
        other.press_footer(
            Press {
                id: LibraryPress::Undo,
                ticket: Some(ticket),
            },
            &crate::state_context::StateContext::new(),
            &mut campaigns,
        );
        assert_eq!(
            fs::read(&local).unwrap(),
            separated,
            "A stale press cannot reach the other campaign"
        );
        campaigns.open_for_test(&campaign);
        assert!(
            reader_words(&mut other, &campaigns)
                .iter()
                .any(|line| line.contains("Local.md is now a separate entry.")),
            "Show the separation in its campaign"
        );
        let paths = ["Local.md".to_owned()];
        let mut twin = campaign.clone();
        twin.path = temp.path().join("copy/campaign");
        fs::create_dir_all(&twin.path).unwrap();
        let manifest = CampaignDocument::load(&campaign).unwrap().path;
        fs::copy(campaign.path.join(&manifest), twin.path.join(manifest)).unwrap();
        let mut copied = Campaigns::at(temp.path().join("twin.json"));
        copied.open_for_test(&twin);
        let twin_file = twin.path.join("Local.md");
        fs::write(&twin_file, &separated).unwrap();
        let mut repairs = Library::default();
        let separate = |page: &mut Library, campaigns: &Campaigns, paths: &[String]| {
            let active = campaigns.active_campaign().unwrap();
            let loaded = load_all(&[], Some(&active)).unwrap();
            let choices = paths
                .iter()
                .map(|path| {
                    let row = loaded.file(OwnerKey::Campaign(active.id), path).unwrap();
                    loaded.duplicate_entry(row).unwrap()
                })
                .collect::<Vec<_>>();
            page.loaded = Some(loaded);
            page.separate_entries(&choices, campaigns).unwrap();
        };
        separate(&mut repairs, &campaigns, &paths);
        let batch = |page: &Library, campaigns: &Campaigns| {
            page.empty_reader_footer(&PaneFrame::new(), campaigns)
                .into_iter()
                .find(|line| line.words.contains("are now separate entries."))
                .and_then(|line| line.press_undo())
        };
        let press = batch(&repairs, &campaigns).unwrap();
        let changed = fs::read(&local).unwrap();
        assert!(
            batch(&repairs, &copied).is_none(),
            "A copied campaign cannot see the original folder repair"
        );
        let locked_press = batch(&repairs, &campaigns).unwrap();
        repairs.disk_change = Some(DiskChange::at_path(None));
        repairs.press_footer(locked_press, &StateContext::new(), &mut copied);
        assert!(
            repairs.error.is_none(),
            "A stale ticket in the copy cannot issue a draft warning"
        );
        repairs.disk_change = None;
        repairs.press_footer(press, &StateContext::new(), &mut copied);
        assert_eq!(
            fs::read(&local).unwrap(),
            changed,
            "A delayed press in the copy cannot undo the original repair"
        );
        separate(&mut repairs, &copied, &paths);
        let twin_bytes = fs::read(&twin_file).unwrap();
        let ticket = batch(&repairs, &copied).unwrap().ticket.unwrap();
        let delayed =
            batch(&repairs, &campaigns).expect("The first folder repair survives the second");
        repairs.disk_change = Some(DiskChange::at_path(None));
        repairs.press_footer(delayed, &StateContext::new(), &mut campaigns);
        assert!(
            fs::read(&local).unwrap() == changed
                && repairs
                    .error
                    .take()
                    .is_some_and(|e| e.words() == CHANGED_FILE_FIRST.as_str()),
            "A delayed folder Undo checks the live lock"
        );
        repairs.disk_change = None;
        let earlier = batch(&repairs, &campaigns).unwrap().ticket;
        let mut successor = campaign.clone();
        successor.id = Uuid::new_v4();
        let manifest = campaign.path.join("Campaign.md");
        let original_manifest = fs::read(&manifest).unwrap();
        fs::write(&manifest, CampaignDocument::new(&successor).unwrap().text).unwrap();
        let mut registered = Campaigns::at(temp.path().join("successor.json"));
        registered.open_for_test(&successor);
        let later = ["East.md".to_owned(), "West.md".to_owned()];
        for path in &later {
            fs::write(campaign.path.join(path), note_text(path, "rule", None)).unwrap();
        }
        separate(&mut repairs, &registered, &later);
        let later_ticket = batch(&repairs, &registered).unwrap().ticket.unwrap();
        let later_bytes = later
            .each_ref()
            .map(|path| fs::read(campaign.path.join(path)).unwrap());
        fs::write(&manifest, original_manifest).unwrap();
        repairs.forget_changed_undos();
        assert_eq!(
            batch(&repairs, &campaigns).and_then(|press| press.ticket),
            earlier,
            "Disjoint repairs by different campaign IDs at one root keep the original ticket"
        );
        let returned = batch(&repairs, &campaigns).unwrap();
        repairs.press_footer(returned, &StateContext::new(), &mut campaigns);
        assert!(
            fs::read(&local).unwrap() == separated
                && fs::read(&twin_file).unwrap() == twin_bytes
                && batch(&repairs, &campaigns).is_none()
                && repairs.kept.identities_at(&ticket).is_some()
                && repairs.kept.identities_at(&later_ticket).is_some()
                && later
                    .each_ref()
                    .map(|path| fs::read(campaign.path.join(path)).unwrap())
                    == later_bytes,
            "Undo restores only the original folder and keeps the copy and its ticket"
        );
        separate(&mut repairs, &campaigns, &later[..1]);
        assert!(
            repairs.kept.identities_at(&later_ticket).is_none(),
            "A write to one shared file ends the other owner’s batch"
        );
        let undo = batch(&repairs, &campaigns).unwrap();
        repairs.press_footer(undo, &StateContext::new(), &mut campaigns);
        assert!(
            batch(&repairs, &campaigns).is_none()
                && fs::read(campaign.path.join(&later[0])).unwrap() == later_bytes[0],
            "Undo restores the separated entry and spends the ticket"
        );
        let reload = |library: &mut Library, name: &str, text: Option<&str>| {
            let index = at(library, name);
            library.set_open(Some(index));
            let _ = library.draft.replace("An unsaved draft.");
            library.disk_change = Some(DiskChange::at_path(text.map(str::to_owned)));
            library.reload_note_from_disk(index);
        };
        for words in ["A changed file.", "Changed again."] {
            let before = library.kept.order_of(KeptKind::Discarded);
            reload(&mut library, "Ash", Some(words));
            replaced(&library, KeptKind::Discarded, before);
        }
        for (name, count) in [("Cinder", 2), ("Dusk", 3)] {
            let before = library.kept.order_of(KeptKind::Discarded);
            let index = at(&library, name);
            library.set_open(Some(index));
            let _ = library.draft.replace(format!("A draft of {name}."));
            let note = &library.loaded.as_ref().unwrap().notes[index];
            Library::discard_draft(
                (&mut library.kept, &mut library.draft, &mut library.error),
                note,
            );
            assert_eq!(newest(&library), Some(KeptKind::Discarded));
            assert!(library.kept.order_of(KeptKind::Discarded) > before);
            assert_eq!(
                library
                    .kept
                    .kinds_newest_first()
                    .iter()
                    .filter(|&&kind| kind == KeptKind::Discarded)
                    .count(),
                count
            );
            assert_eq!(
                library.kept.discarded(note),
                Some(format!("A draft of {name}.").as_str())
            );
            assert_eq!(
                library.draft.as_str(),
                note.text.as_str(),
                "Discard: the file's words"
            );
        }
        for name in ["Ash", "Brand"] {
            let before = library.kept.order_of(KeptKind::Removed);
            reload(&mut library, name, None);
            replaced(&library, KeptKind::Removed, before);
            let gone = library.kept.removed().unwrap();
            assert_eq!(
                library.kept.discarded(&gone.note),
                Some("An unsaved draft.")
            );
        }
        let (text, entry, _, _) = fix_fixture();
        let file: FileId = (OwnerKey::Package(m.id), "Rules/X.md".into());
        for _ in 0..2 {
            let before = library.kept.order_of(KeptKind::Heading);
            let mut draft = crate::design::text_draft::TextDraft::new(text.clone());
            Library::fix_heading(&mut draft, &mut library.kept, file.clone(), &entry);
            replaced(&library, KeptKind::Heading, before);
        }
        let (key, label, value, _) = creature::vital_checks(&entry)[0].clone();
        for _ in 0..2 {
            let before = library.kept.order_of(KeptKind::Vital);
            let _ = library.draft.replace(text.clone());
            Library::fix_stat(
                (&mut library.kept, &mut library.draft, &mut library.error),
                file.clone(),
                &entry,
                (key, label, value),
            );
            replaced(&library, KeptKind::Vital, before);
        }
        let mut tickets = Vec::new();
        for module in &unregistered {
            let before = library.kept.order_of(KeptKind::Unregistered);
            library.unregister(module.clone(), &mut campaigns);
            replaced(&library, KeptKind::Unregistered, before);
            tickets.push(library.kept.ticket_of(KeptKind::Unregistered).unwrap());
        }
        let registered = |campaigns: &Campaigns, module: &Module| {
            campaigns
                .modules()
                .iter()
                .any(|known| known.id == module.id)
        };
        let undo = |ticket| Press {
            id: LibraryPress::Undo,
            ticket: Some(ticket),
        };
        let mut tickets = tickets.into_iter();
        let (stale, newer) = (tickets.next().unwrap(), tickets.next().unwrap());
        library.apply_footer_press(undo(stale), &mut campaigns);
        assert!(
            library.kept.unregistered() == Some(&unregistered[1])
                && !registered(&campaigns, &unregistered[0])
                && !registered(&campaigns, &unregistered[1]),
            "a replaced result's ticket reaches nothing"
        );
        library.apply_footer_press(undo(newer), &mut campaigns);
        assert!(
            library.kept.unregistered().is_none() && registered(&campaigns, &unregistered[1]),
            "the newer line's Undo registers U2 again: {:?}",
            library.error
        );
        for _ in 0..2 {
            let before = library.kept.order_of(KeptKind::Manifest);
            fs::remove_file(m.path.join("Package.md")).unwrap();
            library.write_manifest(m.clone(), "Package.md", false);
            assert_eq!(library.error, None, "fixture: the manifest was written");
            replaced(&library, KeptKind::Manifest, before);
        }
        for name in ["Cinder", "Dusk"] {
            let before = library.kept.order_of(KeptKind::Identities);
            let copy = library
                .catalogue()
                .duplicate_entry(at(&library, name))
                .unwrap();
            library.separate_entries(&[copy], &campaigns).unwrap();
            replaced(&library, KeptKind::Identities, before);
        }
        copied.register_module(m.clone()).unwrap();
        assert!(
            batch(&library, &copied).is_some(),
            "A registered package shares its folder repair across campaigns"
        );
        copied.unregister_module(&m).unwrap();
        assert!(
            batch(&library, &copied).is_none(),
            "An unregistered package hides its folder repair"
        );
        let mut other_package = m.clone();
        other_package.path = temp.path().join("other-package");
        fs::create_dir(&other_package.path).unwrap();
        fs::copy(
            m.path.join("Package.md"),
            other_package.path.join("Package.md"),
        )
        .unwrap();
        copied.register_module(other_package).unwrap();
        assert!(
            batch(&library, &copied).is_none(),
            "The same package ID at another path cannot show the repair"
        );
        for _ in 0..2 {
            let before = library.kept.order_of(KeptKind::PackageUse);
            library.choose_all(&m, &campaigns);
            replaced(&library, KeptKind::PackageUse, before);
        }
        library.undo_package_use(&campaigns);
        assert!(
            library.kept.package_use().is_none(),
            "Undo spends the package choice"
        );
        library.choose_all(&m, &campaigns);
        let copies = |library: &Library| {
            library
                .kept
                .kinds_newest_first()
                .into_iter()
                .filter(|kind| *kind == KeptKind::Copy)
                .count()
        };
        let raid = m.path.join("Raid.md");
        let before = fs::read_to_string(&raid).unwrap();
        for (encounter, creature) in [("Ambush", "Wolf"), ("Raid", "Boar")] {
            let shown = copies(&library);
            let loaded = library.loaded.as_ref().unwrap();
            let find = |name: &str| {
                loaded
                    .notes
                    .iter()
                    .find(|note| note.path == format!("{name}.md"))
                    .unwrap()
            };
            let root = Library::copy_dependency(
                &mut library.kept,
                &mut library.error,
                find(encounter),
                find(creature),
                &campaigns,
            )
            .unwrap();
            assert_eq!(root.as_deref(), Some(m.path.as_path()), "fixture: copied");
            assert_eq!(newest(&library), Some(KeptKind::Copy), "Copy: the newest");
            assert_eq!(
                (copies(&library), library.kept.copies().len()),
                (shown + 1, shown + 1),
                "Copy: one mark per copy, the first kept"
            );
        }
        for (at, copy) in library.kept.copies().iter().enumerate() {
            let ticket = library.kept.copy_ticket_for_test(copy).unwrap();
            assert_eq!(
                library.kept.copy_at(&ticket),
                Some(at),
                "each copy's own ticket"
            );
        }
        let copy = &library.kept.copies()[0];
        let ticket = library.kept.copy_ticket_for_test(copy).unwrap();
        let path = copy.root.join(&copy.copied_path);
        let source = copy.root.join(&copy.path);
        let linked = fs::read(&source).unwrap();
        let copied = fs::read(&path).unwrap();
        let missing = format!("Splat cannot find {}.", copy.copied_path);
        let press = |library: &mut Library, campaigns: &mut Campaigns| {
            let copy = &library.kept.copies()[library.kept.copy_at(&ticket).unwrap()];
            let press = undo(library.kept.copy_ticket_for_test(copy).unwrap());
            library.error = None;
            library.press_footer(press, &StateContext::new(), campaigns);
        };
        for (outside, expected) in [
            (None, missing.as_str()),
            (
                Some("outside"),
                "The copy changed on disk. Keep it, and change the link in Markdown.",
            ),
        ] {
            if let Some(words) = outside {
                fs::write(&path, words).unwrap();
            } else {
                fs::remove_file(&path).unwrap();
            }
            press(&mut library, &mut campaigns);
            assert!(
                library
                    .error
                    .as_ref()
                    .is_some_and(|error| error.words().starts_with(expected))
                    && fs::read(&source).unwrap() == linked
                    && fs::read_to_string(&path).ok().as_deref() == outside
                    && library.kept.copy_at(&ticket).is_some(),
                "Copy Undo names the refusal and keeps both paths: {expected}"
            );
        }
        fs::write(&path, &copied).unwrap();
        #[cfg(unix)]
        {
            let moved = path.with_extension("moved");
            fs::rename(&path, &moved).unwrap();
            std::os::unix::fs::symlink(&moved, &path).unwrap();
            let intact = |stage: &str| {
                assert_eq!(
                    fs::read_link(&path).unwrap(),
                    moved,
                    "Copy link target at {stage}"
                );
                assert_eq!(
                    fs::read(&moved).unwrap(),
                    copied,
                    "Moved copy bytes at {stage}"
                );
                assert_eq!(
                    fs::read(&source).unwrap(),
                    linked,
                    "Source bytes at {stage}"
                );
            };
            intact("setup");
            press(&mut library, &mut campaigns);
            assert!(
                library.error.as_ref().is_some_and(
                    |error| error.words() == "Editing through symbolic links is not supported."
                ) && path.is_symlink(),
                "Undo refuses a symbolic link before changing either note"
            );
            intact("refusal");
            library.forget_changed_undos();
            intact("reload");
            assert_eq!(
                (copies(&library), library.kept.copies().len()),
                (1, 1),
                "Reload drops the linked copy and its mark"
            );
        }
        let copy = library.kept.copies().last().unwrap();
        let ticket = library.kept.copy_ticket_for_test(copy).unwrap();
        let boar = m.path.join("Boar.md");
        let linked = fs::read_to_string(&raid).unwrap();
        let copied = fs::read_to_string(&boar).unwrap();
        let id = Entry::parse("Boar.md", &copied).unwrap().id;
        assert!(
            !before.contains(&id.to_string()) && linked.contains(&id.to_string()),
            "Raid now refers to the new Boar"
        );
        let other = m.path.join("Ash.md");
        fs::write(&other, "Later words").unwrap();
        let act = copy.made.act();
        assert_eq!(act.file_state().changed_file(), None, "Ash is unrelated");
        for (file, saved) in [(&boar, &copied), (&raid, &linked)] {
            fs::write(file, "Outside edit").unwrap();
            assert_eq!(
                act.file_state().changed_file(),
                Some(file.as_path()),
                "the linked copy checks each file"
            );
            assert!(act.undo().is_err(), "an outside edit stops Undo");
            assert_eq!(fs::read_to_string(file).unwrap(), "Outside edit");
            fs::write(file, saved).unwrap();
        }
        library.press_footer(undo(ticket), &StateContext::new(), &mut campaigns);
        assert_eq!(
            (
                boar.exists(),
                fs::read_to_string(raid).unwrap(),
                fs::read_to_string(other).unwrap()
            ),
            (false, before, "Later words".into()),
            "Undo removes Boar, restores Raid and leaves Ash alone"
        );
        let leaks: Vec<&str> = include_str!("library/kept.rs")
            .lines()
            .filter(|line| {
                line.split_once("-> ")
                    .is_some_and(|(_, returns)| returns.contains("&mut"))
            })
            .collect();
        assert!(
            leaks.is_empty(),
            "kept.rs returns a mutable payload: {leaks:?}"
        );
    }

    #[test]
    fn each_folder_repair_names_the_encounters_of_its_own_owner() {
        let root = tempfile::tempdir().unwrap();
        let shared = Uuid::new_v4();
        let creature = note_text("Cinder Wolf", "creature", None);
        let wolf = Entry::parse("Creatures/Cinder Wolf.md", &creature)
            .unwrap()
            .id;
        let fight = Uuid::new_v4();
        let encounter = |name: &str| {
            content::formats::fixture(
                "Encounters/Bridge.md",
                &format!(
                    "splat_id: {fight}\nsplat_kind: encounter\nsplat_name: {name}\nsplat_encounter:\n  roster:\n  - key: wolf\n    creature: {{id: {wolf}}}\n    side: enemies\n    controller: {{kind: manual, role: gm}}\n  sides:\n    party: {{hostile_to: [enemies]}}\n    enemies: {{hostile_to: [party]}}\n  assumptions: []\n  completion: {{mode: manual}}\n  limits: {{rounds: 20, resolution_events: 10000}}\n"
                ),
                &format!("\n# {name}\n"),
            )
            .unwrap()
        };
        let package = Owner::Package(Module {
            id: shared,
            name: "Ashen Marches".into(),
            path: root.path().join("ashen-marches"),
        });
        let campaign = Owner::Campaign(Campaign::local(shared, "Ember", root.path().join("ember")));
        let note = |path: &str, text: String, owner: &Owner| Note {
            path: path.into(),
            entry: Entry::parse(path, &text).ok(),
            text: crate::design::memo::Revised::new(text.into()),
            error: None,
            fault: None,
            manifest_gone: false,
            owner: owner.clone(),
        };
        let mut loaded = Loaded::fixture(vec![
            note("Creatures/Cinder Wolf.md", creature.clone(), &package),
            note("Encounters/Bridge.md", encounter("Bridge Ambush"), &package),
            note("Creatures/Cinder Wolf.md", creature, &campaign),
            note("Encounters/Bridge.md", encounter("Bridge Fight"), &campaign),
        ]);
        assert!(
            loaded.notes.iter().all(|note| note.entry.is_some())
                && loaded.duplicates(0) == [2]
                && loaded.duplicates(1) == [3],
            "fixture: the creature and the encounter are each in both owners"
        );
        let bridge = campaign.root().unwrap().join("Encounters/Bridge.md");
        assert_eq!(
            loaded.roster_using(wolf, &Default::default()),
            Some("Encounters/Bridge.md")
        );
        let changing = std::collections::HashSet::from([bridge.as_path()]);
        assert_eq!(
            loaded.roster_using(wolf, &changing),
            None,
            "only the package roster remains"
        );
        let path = "Groups/Watch.md";
        let group = content::formats::fixture(
            path,
            &format!(
                "splat_id: {}\nsplat_kind: encounter_group\nsplat_name: Watch\nsplat_encounter_group:\n  side: enemies\n  members:\n  - creature: {{id: {wolf}}}\n",
                Uuid::new_v4()
            ),
            "",
        ).unwrap();
        let groups = Loaded::fixture(vec![note(path, group, &campaign)]);
        assert_eq!(groups.roster_using(wolf, &changing), Some(path));
        assert_eq!(groups.roster_using(fight, &changing), None);
        let line = |lock| loaded.duplicate_notice(0, lock).unwrap().into_plain();
        let first = line(None);
        let batch = |line: &model::FooterLine<LibraryPress>| {
            (0..line.choices.len())
                .find_map(|at| match line.press_choice(at)?.id {
                    LibraryPress::SeparateEntries(copies) => Some(copies),
                    _ => None,
                })
                .unwrap()
        };
        let locked = line(Some(CHANGED_FILE_FIRST.clone()));
        let copies = batch(&first);
        let held = std::sync::Arc::strong_count(&copies);
        let _next = batch(&line(None));
        assert!(
            locked.choices.len() == first.choices.len()
                && (0..locked.choices.len()).all(|at| locked.press_choice(at).is_none())
                && std::sync::Arc::strong_count(&copies) == held + 1,
            "a changing draft lock reuses the displayed repair batch"
        );
        let mut messages = Messages::<LibraryPress>::new();
        messages.outcome(loaded.duplicate_notice(0, None).unwrap());
        let painted = footer_words(&messages.into_plain());
        assert!(
            loaded.in_scope(&loaded.notes[0], Scope::Package(shared))
                && !loaded.in_scope(&loaded.notes[2], Scope::Package(shared)),
            "the package's scope holds its own notes only"
        );
        assert_eq!(
            unregister_count(&loaded.notes, shared),
            2,
            "unregistering the package counts its own two entries"
        );
        for words in [
            "Bridge Fight keeps the files in ember/.",
            "Bridge Ambush will then use the files in ashen-marches/.",
        ] {
            assert!(
                painted.iter().any(|text| text == words),
                "each batch names its own owner's outside encounter: {words}\n{painted:#?}"
            );
        }

        loaded.edit(3, |row| {
            *row = note("Encounters/Bridge.md", encounter("Bridge Clash"), &campaign)
        });
        let updated = footer_words(&[loaded.duplicate_notice(0, None).unwrap().into_plain()]);
        assert!(
            updated
                .iter()
                .any(|text| text == "Bridge Clash keeps the files in ember/.")
                && !updated.iter().any(|text| text.contains("Bridge Fight")),
            "an encounter edit refreshes both repair choices"
        );
        let other = loaded.duplicate_notice(1, None).unwrap().into_plain();
        assert!(
            other
                .choices
                .iter()
                .any(|choice| choice.words.contains("Bridge.md")),
            "another reader selection has its own duplicate choices"
        );
    }

    #[test]
    fn the_empty_readers_undos_name_their_object_whole() {
        let temp = tempfile::tempdir().unwrap();
        let m = create_module(&temp.path().join("module"), "Module", "test").unwrap();
        let entry = "Ash Exposure in the Burning Wastes";
        let package = "The Ashen Marches of the Cinder Reach";
        let creature = note_text(entry, "creature", None);
        let id = Entry::parse("x.md", &creature).unwrap().id;
        fs::write(m.path.join(format!("{entry}.md")), creature).unwrap();
        for at in 1..=4 {
            let name = format!("Bridge {at}");
            let path = format!("{name}.md");
            let fields = format!(
                "splat_id: {}\nsplat_kind: encounter\nsplat_name: {name}\nsplat_encounter:\n  roster:\n  - key: foe\n    creature: {{id: {id}}}\n    side: enemies\n    controller: {{kind: manual, role: gm}}\n  sides:\n    party: {{hostile_to: [enemies]}}\n    enemies: {{hostile_to: [party]}}\n  assumptions: []\n  completion: {{mode: manual}}\n  limits: {{rounds: 20, resolution_events: 10000}}\n",
                Uuid::new_v4()
            );
            let text = content::formats::fixture(&path, &fields, &format!("\n# {name}\n")).unwrap();
            fs::write(m.path.join(path), text).unwrap();
        }
        let mut library = loaded_page(load(Some(&m)).unwrap());
        let index = library
            .catalogue()
            .notes
            .iter()
            .position(|note| note.path == format!("{entry}.md"))
            .unwrap();
        library.set_open(Some(index));
        let _ = library.draft.replace("An unsaved draft.");
        library.disk_change = Some(DiskChange::Missing);
        library.reload_note_from_disk(index);
        library.kept.set_unregistered(Module {
            id: Uuid::new_v4(),
            name: package.into(),
            path: temp.path().join("modules/ashen-marches"),
        });
        assert!(library.selected().is_none(), "fixture: no entry open");
        let campaigns = Campaigns::default();
        let words = reader_words(&mut library, &campaigns);
        for whole in [
            format!("Undo unregister {package}"),
            format!("Undo close {entry}"),
        ] {
            assert_eq!(
                words.iter().filter(|text| **text == whole).count(),
                1,
                "the whole label: {whole}\n{words:#?}"
            );
        }
        let scans = || DEPENDENT_SCANS.get();
        let copied = || DEPENDENT_NAMES.get();
        assert!(
            scans() > 0 && copied() >= 4,
            "fixture: the Remove line found the four encounters that need its entry"
        );
        assert!(
            words
                .iter()
                .any(|text| text.contains("Bridge 1, Bridge 2, Bridge 3 and 1 more now needs")),
            "fixture: the Remove line names them\n{words:#?}"
        );
        let (scanned, names) = (scans(), copied());
        for _ in 0..4 {
            let _ = reader_words(&mut library, &campaigns);
        }
        assert_eq!(
            scans(),
            scanned,
            "an unchanged frame reads no note for the Remove line"
        );
        assert_eq!(
            copied(),
            names,
            "an unchanged frame copies none of the names that need the removed entry"
        );
    }

    #[test]
    fn back_keeps_a_campaign_file_apart_from_a_package_file() {
        let temp = tempfile::tempdir().unwrap();
        let shared = Uuid::new_v4();
        let text = note_text("Watch", "rule", None);
        let notes = || {
            let mut notes = same_path_notes(&text, shared, temp.path());
            notes[2].path = "Other.md".into();
            notes
        };
        let mut library = loaded_page(Loaded::fixture(notes()));
        library.open_entry(1);
        let campaign_file = library.place().unwrap();
        library.open_entry(2);
        assert!(library.open_place(&campaign_file));
        assert_eq!(
            library.selected(),
            Some(1),
            "Back opens the campaign's file"
        );
    }

    #[test]
    fn a_reload_reselects_the_campaign_file_not_the_package_file() {
        let temp = tempfile::tempdir().unwrap();
        let shared = Uuid::new_v4();
        let text = note_text("Watch", "rule", None);
        let notes = || {
            let mut notes = same_path_notes(&text, shared, temp.path());
            notes[2].path = "Other.md".into();
            notes
        };
        let mut library = loaded_page(Loaded::fixture(notes()));
        library.open_entry(1);
        library.remember_selection();
        library.loaded = None;
        library.set_open(None);
        let (send, receive) = mpsc::channel();
        send.send(Ok(Loaded::fixture(notes()))).unwrap();
        library.pending = Some(receive);
        let mut campaigns = Campaigns::at(temp.path().join("settings.json"));
        let _ = page_words(&mut library, &mut campaigns);
        assert_eq!(
            library.selected(),
            Some(1),
            "the reload reselects the campaign's file"
        );
        let mut frame = || {
            let _ = page_words(&mut library, &mut campaigns);
        };
        frame();
        frame();
        let searched = ROW_SEARCHES.get();
        let read = index::NOTES_READ.get();
        frame();
        frame();
        frame();
        assert!(
            searched > 0 && ROW_SEARCHES.get() == searched,
            "#539: the selected row was found ({searched} searches) and then kept"
        );
        assert!(
            read > 0 && index::NOTES_READ.get() == read,
            "a quiet frame reads no note of the list"
        );

        let words = "---\nsplat_kind: [\nMy unfinished repair";
        library.edit_draft(words);
        let mut drafts = splat_content::recovery::Drafts::new(Some(shared));
        library.recover(&mut drafts, &campaigns);
        let outside = format!("{text}\nOutside edit.\n");
        for _ in 0..2 {
            drafts.restart();
            library = Library::default();
            library.recover(&mut drafts, &campaigns);
            let mut changed = notes();
            changed[1].text = design::memo::Revised::new(outside.clone().into());
            library.loaded = Some(Loaded::fixture(changed));
            library.load_key = Some((Some(Uuid::new_v4()), Vec::new()));
            library.recover(&mut drafts, &campaigns);
            assert!(
                !library.dirty(),
                "the previous catalogue cannot claim this draft"
            );
            library.load_key = Some(load_key(&campaigns));
            library.recover(&mut drafts, &campaigns);
            assert_eq!(library.selected(), Some(1));
            assert_eq!(library.draft_text(), words);
            assert!(library.source_open() && library.disk_changed());
            assert!(!library.save_allowed(&campaigns));
        }
        let conflict = |library: &mut Library| {
            let subtitle = library.open_subtitle();
            library
                .reader_view(&PaneFrame::new(), None, &campaigns, None, &subtitle)
                .unwrap()
                .0
                .disk
                .unwrap()
        };
        let old = conflict(&mut library);
        let path = temp.path().join("b1/Rules/X.md");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let outside = format!("{outside}Second outside edit.\n");
        fs::write(&path, &outside).unwrap();
        library.disk_change = Some(DiskChange::Changed(outside.clone().into()));
        let ctx = StateContext::new();
        for choice in [design::DraftChoice::Discard, design::DraftChoice::Keep] {
            library.choose_disk(&old, choice, &ctx, &campaigns);
            assert_eq!(
                library.draft_text(),
                words,
                "a stale press keeps the repair"
            );
            assert_eq!(fs::read(&path).unwrap(), outside.as_bytes());
            assert!(library.disk_changed());
        }
        let current = conflict(&mut library);
        library.choose_disk(&current, design::DraftChoice::Discard, &ctx, &campaigns);
        assert_eq!(library.draft_text(), outside);
        library.recover(&mut drafts, &campaigns);
        assert!(drafts.is_empty());
    }

    #[test]
    fn library_frame_keeps_campaign_selection_and_draft_independent() {
        let temp = tempfile::tempdir().unwrap();
        let m = create_module(&temp.path().join("module"), "Module", "test").unwrap();
        let mut campaigns = Campaigns::at(temp.path().join("settings.json"));
        campaigns.register_module(m.clone()).unwrap();
        let mut library = loaded_page(load(Some(&m)).unwrap());
        library.set_open(Some(0));
        let _ = library
            .draft
            .replace(library.loaded.as_ref().unwrap().notes[0].text.as_str());
        library.draft.push_str("Unsaved description");
        let expected = library.draft.as_str().to_owned();
        library.search = "no matching entry".into();
        let _ = page_words(&mut library, &mut campaigns);
        assert!(campaigns.active_campaign().is_none());
        assert_eq!(library.draft.as_str(), expected);
        let mut drafts = splat_content::recovery::Drafts::default();
        library.recover(&mut drafts, &campaigns);
        drafts.restart();
        library.discard();
        library.open_new_entry();
        assert!(!library.campaign_draft(), "an untouched form has no edits");
        library.set_new_kind("rule");
        library.set_new_name("Watch");
        library.set_new_folder("Home rules");
        library.toggle_new_used();
        library.toggle_package_form();
        library.set_package_name("Next book");
        library.recover(&mut drafts, &campaigns);
        drafts.restart();
        campaigns.unregister_module(&m).unwrap();
        assert!(m.path.join("Package.md").exists());
        let other = create_module(&temp.path().join("other"), "Other", "other").unwrap();
        campaigns.register_module(other.clone()).unwrap();
        let mut library = loaded_page(load(Some(&other)).unwrap());
        library.recover(&mut drafts, &campaigns);
        assert_eq!(library.package_form_view(&campaigns).name, "Next book");
        library.close_package_form();
        library.toggle_package_form();
        assert_eq!(library.package_form_view(&campaigns).name, "Next book");
        library.discard_package(&campaigns);
        library.open_new_entry();
        let view = library.new_entry_view(&campaigns).unwrap();
        assert_eq!(view.name, "Watch");
        assert_eq!(view.folder, "Home rules");
        assert_eq!(view.kind, "rule");
        assert!(library.form == Form::Entry && library.new_entry.not_used);
        assert!(view.place.is_none() && view.creation.reason().is_some());
        library.create_entry(&campaigns);
        assert!(!other.path.join("Home rules/Watch.md").exists());
        library.close_new_entry();
        library.open_entry(0);
        library.edit_draft("A second unfinished draft");
        library.recover(&mut drafts, &campaigns);
        drafts.restart();
        library = loaded_page(load(Some(&other)).unwrap());
        library.recover(&mut drafts, &campaigns);
        assert_eq!(library.draft_text(), "A second unfinished draft");
        let waiting = Library::waiting_sources(&drafts)
            .next()
            .expect("the unavailable source");
        let saved = waiting.read(&drafts).unwrap();
        assert_eq!(
            saved.words(),
            expected,
            "review has the complete first draft"
        );
        assert!(
            waiting.discard(&mut drafts, &saved),
            "discard the reviewed version"
        );
        assert!(
            !waiting.discard(&mut drafts, &saved),
            "a stale review cannot discard twice"
        );
        assert_eq!(
            library.draft_text(),
            "A second unfinished draft",
            "retiring A keeps B open"
        );
        assert!(
            waiting.vacant(&drafts, &library),
            "the first edit can be restored"
        );
        assert!(drafts.restore_source(&saved), "restore as pending");
        assert!(!waiting.vacant(&drafts, &library), "no duplicate Undo");
        library.discard();
        library.recover(&mut drafts, &campaigns);
        campaigns.register_module(m.clone()).unwrap();
        library.loaded = Some(load(Some(&m)).unwrap());
        library.set_open(None);
        library.recover(&mut drafts, &campaigns);
        assert_eq!(library.draft_text(), expected);
        library.discard();
        library.recover(&mut drafts, &campaigns);
        assert!(drafts.is_empty());
    }

    #[test]
    fn iter3_d_a_readable_entry_named_like_a_manifest_stays_an_entry() {
        let (_temp, module) = package();
        fs::rename(
            module.path.join("Package.md"),
            module.path.join("Marches.md"),
        )
        .unwrap();
        fs::write(
            module.path.join("Package.md"),
            note_text("Package Wolf", "creature", None),
        )
        .unwrap();
        fs::write(
            module.path.join("Marches.md"),
            "---\nsplat_kind: package\nsplat_id: [\n---\n",
        )
        .unwrap();
        let loaded = load_all(std::slice::from_ref(&module), None).unwrap();
        let wolf = loaded
            .notes
            .iter()
            .find(|note| note.path == "Package.md")
            .unwrap();
        assert!(!wolf.is_manifest());
        assert!(loaded.in_scope(wolf, Scope::Package(module.id)));
        assert_eq!(unregister_count(&loaded.notes, module.id), 1);
    }

    #[test]
    fn iter3_d_manifests_never_enter_content_counts_or_results() {
        let (_temp, module) = package();
        fs::write(
            module.path.join("Wolf.md"),
            note_text("Wolf", "creature", None),
        )
        .unwrap();
        for text in [
            "---\nsplat_id: [\n---\n",
            "---\nsplat_kind: package\nsplat_id: [\n---\n",
        ] {
            fs::write(module.path.join("Package.md"), text).unwrap();
            let loaded = load_all(std::slice::from_ref(&module), None).unwrap();
            let manifest = loaded.notes.iter().find(|note| note.is_manifest()).unwrap();
            assert!(manifest.error.is_some());
            assert!(
                manifest.about_label(false).starts_with(icons::ERROR)
                    && !manifest.about_label(false).contains(icons::WARN),
                "iter-24-L-FC2: {}",
                manifest.about_label(false)
            );
            assert!(loaded.unreadable_counted, "iter-24-L-FC2-header");
            assert!(
                loaded
                    .diagnostic_texts()
                    .iter()
                    .any(|line| line.contains("Package.md"))
            );
            for scope in [Scope::All, Scope::Uses, Scope::Package(module.id)] {
                assert!(
                    !loaded.in_scope(manifest, scope),
                    "manifest entered {scope:?}"
                );
            }
            assert_eq!(
                loaded
                    .notes
                    .iter()
                    .filter(|note| loaded.in_scope(note, Scope::Package(module.id)))
                    .count(),
                1
            );
            assert_eq!(unregister_count(&loaded.notes, module.id), 1);
            assert_eq!(
                loaded
                    .notes
                    .iter()
                    .filter(|note| loaded.in_scope(note, Scope::Package(module.id))
                        && note.section() == Section::Unreadable)
                    .count(),
                0
            );
        }
    }

    fn package_needing(root: &Path, name: &str, namespace: &str, needs: &str) -> Module {
        let module = create_module(&root.join(name), name, namespace).unwrap();
        let note = splat::content::formats::fixture(
            "Fixture.md",
            &format!(
                "splat_id: {}\nsplat_kind: item\nsplat_key: {namespace}:items/own\n\
             splat_name: Own\nsplat_item: {{category: gear}}\nsplat_requires:\n  - key: {needs}\n",
                Uuid::new_v4()
            ),
            "",
        )
        .expect("schema-2 fixture");
        fs::write(module.path.join("Own.md"), note).unwrap();
        module
    }

    #[test]
    fn references_resolve_across_the_whole_library() {
        let temp = tempfile::tempdir().unwrap();
        let modules = [
            package_needing(temp.path(), "First", "first", "dnd2024:equipment/battleaxe"),
            package_needing(temp.path(), "Second", "second", "first:items/own"),
        ];
        let mut loaded = load_all(&modules, None).unwrap();
        assert_eq!(loaded.diagnostic_texts(), Vec::<&str>::new());
        loaded.refresh_diagnostics();
        assert_eq!(loaded.diagnostic_texts(), Vec::<&str>::new());
    }

    #[test]
    fn a_reference_to_nothing_is_still_reported() {
        let temp = tempfile::tempdir().unwrap();
        let module = package_needing(temp.path(), "First", "first", "missing:items/gone");
        let loaded = load_all(&[module], None).unwrap();
        assert_eq!(
            loaded.diagnostic_texts().len(),
            1,
            "{:?}",
            loaded.diagnostic_texts()
        );
        assert!(loaded.diagnostic_texts()[0].contains("missing:items/gone"));
    }

    #[test]
    fn a_save_keeps_the_problems_that_kept_content_from_loading() {
        let temp = tempfile::tempdir().unwrap();
        let mut module = package_needing(temp.path(), "First", "first", "first:items/own");
        module.path = temp.path().join("deleted");
        let mut loaded = load_all(&[module], None).unwrap();
        assert_eq!(
            loaded.diagnostic_texts().len(),
            1,
            "{:?}",
            loaded.diagnostic_texts()
        );
        loaded.refresh_diagnostics();
        assert_eq!(
            loaded.diagnostic_texts().len(),
            1,
            "{:?}",
            loaded.diagnostic_texts()
        );
    }
    const NOT_TEXT: [u8; 3] = [0xff, 0xfe, b'\n'];

    fn sd1_campaign(root: &Path) -> Campaign {
        let campaign = Campaign::local(Uuid::new_v4(), "Test campaign", root.join("campaign"));
        fs::create_dir_all(campaign.path.join("Notes")).unwrap();
        CampaignDocument::new(&campaign).unwrap().save().unwrap();
        campaign
    }

    fn footer_words(lines: &[model::FooterLine<LibraryPress>]) -> Vec<String> {
        let mut words = Vec::new();
        for line in lines {
            words.push(line.words.clone());
            words.extend(line.help.iter().cloned());
            if let Some(undo) = &line.undo {
                words.push(undo.label.clone());
            }
            for choice in &line.choices {
                words.push(choice.words.clone());
                words.extend(choice.help.clone());
            }
            if let Some(file) = &line.file {
                words.push(file.shown.clone());
            }
        }
        words
    }

    fn sd1_painted(library: &mut Library) -> String {
        let campaigns = Campaigns::default();
        let _ = reader_words(library, &campaigns);
        reader_words(library, &campaigns).join("\n")
    }

    #[track_caller]
    fn check_reader(library: &mut Library, shown: &[&str], hidden: &[&str]) {
        let painted = sd1_painted(library);
        for words in shown {
            assert!(painted.contains(*words), "missing {words:?}\n{painted}");
        }
        for words in hidden {
            assert!(!painted.contains(*words), "unexpected {words:?}\n{painted}");
        }
    }

    fn reader_words(library: &mut Library, campaigns: &Campaigns) -> Vec<String> {
        let mut words: Vec<String> = Vec::new();
        {
            let subtitle = library.open_subtitle();
            let Some((view, lines)) =
                library.reader_view(&PaneFrame::new(), None, campaigns, None, &subtitle)
            else {
                words.push("No entry open".into());
                words.extend(footer_words(
                    &library.empty_reader_footer(&PaneFrame::new(), campaigns),
                ));
                return words;
            };
            words.push(view.title.clone());
            words.push(view.subtitle.clone());
            let bar = &view.toolbar;
            words.push("Read".into());
            words.push(bar.source_label.into());
            for (label, ..) in &bar.actions {
                words.push((*label).into());
            }
            let line = &view.file_line;
            words.push(format!("{} {}", line.status.0, line.status.1));
            if let Some((_, relative)) = &line.file {
                if line.folder_only {
                    if !relative.is_empty() && !line.status.1.contains("deleted") {
                        words.push(relative.clone());
                    }
                    words.push("Show folder".into());
                } else {
                    words.push(relative.clone());
                    words.extend(line.moved_from.clone());
                    if line.obsidian {
                        words.push("Edit in Obsidian".into());
                    }
                    words.push("Show file".into());
                }
            }
            if let Some(row) = &view.save_row {
                let status = row.word.status();
                words.push(format!("{} {}", status.icon, status.word));
                if row.discard {
                    words.push("Discard".into());
                }
                words.extend(row.problem.clone());
                words.push("Save".into());
            }
            for notice in &view.notices {
                words.push(notice.words.clone());
                if let Some((repair, _, help)) = &notice.repair {
                    words.push(repair.clone());
                    words.extend(help.clone());
                }
                if let Some(details) = &notice.details {
                    words.push("Technical details".into());
                    words.push(details.clone());
                }
            }
            if let Some(disk) = &view.disk {
                words.push(disk.words.clone());
                words.push(disk.keep());
                words.push(disk.lose().to_owned());
                if let Some(details) = disk.details() {
                    words.push("Technical details".into());
                    words.push(details.clone());
                }
            }
            words.extend(footer_words(view.discarded.as_slice()));
            words.extend(footer_words(view.duplicate.as_slice()));
            words.extend(footer_words(&lines));
        }
        words
    }

    fn page_words(library: &mut Library, campaigns: &mut Campaigns) -> String {
        let ctx = StateContext::new();
        let mut words = Vec::new();
        for _ in 0..2 {
            library.begin(&ctx, campaigns);
            if library.empty_scope() {
                words = vec!["No entries of your own yet".to_owned()];
                words.extend(footer_words(
                    &library.form_footer(&PaneFrame::new(), campaigns),
                ));
                continue;
            }
            let _ = library.list_view(campaigns, None, false, 1200.0);
            words = reader_words(library, campaigns);
        }
        words.join("\n")
    }

    fn sd1_type(library: &mut Library, words: &str) {
        let draft = format!("{}{words}", library.draft.as_str());
        library.edit_draft(&draft);
    }

    fn owner_line_look(
        library: &mut Library,
        words: &str,
    ) -> Option<(String, crate::design::Color)> {
        let subtitle = library.open_subtitle();
        let (view, _) = library.reader_view(
            &PaneFrame::new(),
            None,
            &Campaigns::default(),
            None,
            &subtitle,
        )?;
        let (icon, said, color) = view.file_line.status;
        said.ends_with(words).then(|| (icon.to_owned(), color))
    }

    fn sd1_select(loaded: Loaded, owner: OwnerKey, path: &str) -> Library {
        let selected = loaded
            .notes
            .iter()
            .position(|note| note.path == path && note.owner.key() == owner)
            .unwrap_or_else(|| panic!("{path} is listed"));
        let draft = loaded.notes[selected].text.clone();
        let mut library = loaded_page(loaded);
        library.draft = draft.as_str().into();
        library.set_open(Some(selected));
        library
    }

    #[test]
    fn iter20_e_sd1_both_load_paths_keep_the_read_fault() {
        let (temp, module) = package();
        let campaign = sd1_campaign(temp.path());
        let wolf = note_text("Wolf", "creature", None);
        fs::write(module.path.join("Wolf.md"), &wolf).unwrap();
        fs::write(module.path.join("Bad.md"), NOT_TEXT).unwrap();
        let yaml = wolf.replace("splat_kind: creature", "splat_kind: [");
        fs::write(module.path.join("Yaml.md"), &yaml).unwrap();
        fs::write(campaign.path.join("Notes/Bad.md"), NOT_TEXT).unwrap();
        fs::write(campaign.path.join("Notes/Yaml.md"), &yaml).unwrap();
        let rule = note_text("Rule", "rule", None);
        fs::write(campaign.path.join("Notes/Rule.md"), &rule).unwrap();

        let unknown_schema = "---\nsplat_schema: 999\n---\nBroken";
        fs::write(module.path.join("Broken.md"), unknown_schema).unwrap();
        let loaded = load_all(std::slice::from_ref(&module), Some(&campaign)).unwrap();
        let note = |owner: OwnerKey, path: &str| {
            loaded
                .notes
                .iter()
                .enumerate()
                .find(|(_, note)| note.owner.key() == owner && note.path == path)
                .unwrap_or_else(|| panic!("{path} is listed"))
        };
        let (_, broken) = note(OwnerKey::Package(module.id), "Broken.md");
        assert!(broken.error.is_some() && broken.entry.is_none());
        assert_eq!(broken.text.as_str(), unknown_schema);
        assert!(
            loaded
                .diagnostic_texts()
                .iter()
                .any(|text| text.starts_with("Broken.md"))
        );
        for (owner, path) in [
            (OwnerKey::Package(module.id), "Bad.md"),
            (OwnerKey::Campaign(campaign.id), "Notes/Bad.md"),
        ] {
            let (at, bad) = note(owner, path);
            let fault = bad.fault.as_ref().expect("SD1-kind-kept");
            assert_eq!(
                fault.kind,
                crate::world::file_fault::Kind::NotText,
                "{path}"
            );
            assert_eq!(fault.path, path, "SD1-fault-names-the-file");
            assert_eq!(
                bad.error.as_deref(),
                Some("Not a text file"),
                "SD1-plain-cause: {path}"
            );
            assert!(bad.text.is_empty() && bad.entry.is_none());
            assert!(
                loaded.subtitles()[at].starts_with(&format!("{} Not a text file", icons::ERROR)),
                "iter21-E-FD2-row, iter-24-L-AE1: {path}: {}",
                loaded.subtitles()[at]
            );
            assert!(
                !loaded
                    .diagnostic_texts()
                    .iter()
                    .any(|text| text.contains("UTF-8") || text.contains("stream")),
                "{:?}",
                loaded.diagnostic_texts()
            );
        }
        for (owner, path) in [
            (OwnerKey::Package(module.id), "Yaml.md"),
            (OwnerKey::Campaign(campaign.id), "Notes/Yaml.md"),
        ] {
            let (at, broken) = note(owner, path);
            assert!(broken.fault.is_none(), "a YAML fault is not a read fault");
            assert!(
                loaded.subtitles()[at].starts_with(&format!("{} Line ", icons::ERROR)),
                "iter21-E-FD2-yaml-line, iter-24-L-AE1: {path}: {}",
                loaded.subtitles()[at]
            );
            assert_eq!(
                broken.text.as_str(),
                yaml,
                "a YAML fault keeps its text for repair"
            );
            assert!(
                broken
                    .error
                    .as_deref()
                    .is_some_and(|e| e != "Not a text file")
            );
        }
        for (owner, path) in [
            (OwnerKey::Package(module.id), "Wolf.md"),
            (OwnerKey::Campaign(campaign.id), "Notes/Rule.md"),
        ] {
            let (at, plain) = note(owner, path);
            assert!(plain.fault.is_none() && plain.error.is_none() && plain.entry.is_some());
            assert!(
                !loaded.subtitles()[at].contains(icons::ERROR)
                    && !loaded.subtitles()[at].contains(icons::WARN),
                "{path}: {}",
                loaded.subtitles()[at]
            );
        }
        assert!(loaded.unreadable_counted, "iter-24-L-AE1-header");
        assert_eq!(fs::read(module.path.join("Bad.md")).unwrap(), NOT_TEXT);
        assert_eq!(
            fs::read(campaign.path.join("Notes/Bad.md")).unwrap(),
            NOT_TEXT
        );
    }

    #[cfg(unix)]
    #[test]
    fn iter20_e_sd1_a_refused_read_names_its_own_cause() {
        use std::os::unix::fs::PermissionsExt;
        let (_temp, module) = package();
        let file = module.path.join("Locked.md");
        fs::write(&file, note_text("Locked", "creature", None)).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read(&file).is_ok() {
            fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
            return;
        }
        let loaded = load(Some(&module));
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        let loaded = loaded.unwrap();
        let note = loaded.notes.iter().find(|n| n.path == "Locked.md").unwrap();
        assert_eq!(
            note.fault.as_ref().map(|fault| fault.kind),
            Some(crate::world::file_fault::Kind::ReadDenied)
        );
        assert_eq!(note.error.as_deref(), Some("No permission to read"));
    }

    #[test]
    fn iter20_e_sd1_reader_names_the_fault_and_blocks_source_repair() {
        let temp = tempfile::tempdir().unwrap();
        let campaign = sd1_campaign(temp.path());
        fs::write(campaign.path.join("Notes/Bad.md"), NOT_TEXT).unwrap();
        let yaml = note_text("Yaml", "rule", None).replace("splat_kind: rule", "splat_kind: [");
        fs::write(campaign.path.join("Notes/Yaml.md"), &yaml).unwrap();
        let other = note_text("Other", "rule", None);
        fs::write(campaign.path.join("Notes/Other.md"), &other).unwrap();

        let loaded = load_all(&[], Some(&campaign)).unwrap();
        let mut library = sd1_select(loaded, OwnerKey::Campaign(campaign.id), "Notes/Yaml.md");
        let error = colors().result.error;
        assert_eq!(
            owner_line_look(&mut library, "Campaign · Cannot be read"),
            Some((icons::ERROR.to_owned(), error)),
            "row-125-cannot-be-read"
        );
        check_reader(
            &mut library,
            &["Edit in Obsidian", "Fix in editor", "Show file"],
            &[],
        );

        library.source = true;
        check_reader(
            &mut library,
            &[
                "Line 4 opens a list",
                "Invalid",
                "Campaign · Cannot be read",
            ],
            &[],
        );
        let stored = library.catalogue().notes[library.selected().unwrap()]
            .error
            .clone()
            .unwrap();
        let stored = stored.split(" at line").next().unwrap().to_owned();
        assert!(!stored.contains("opens a list"), "{stored}");
        let valid = yaml.replace("splat_kind: [", "splat_kind: rule");
        let _ = library.draft.replace(valid.clone());
        check_reader(
            &mut library,
            &["Unsaved", "Campaign · Cannot be read"],
            &["opens a list", &stored, "Invalid"],
        );
        library.source = false;
        check_reader(
            &mut library,
            &[],
            &["opens a list", &stored, "Fix in editor"],
        );
        library.source = true;
        let _ = library
            .draft
            .replace(valid.replace("splat_name: Yaml", "splat_name: ["));
        check_reader(
            &mut library,
            &["Line 5 opens a list", "Invalid"],
            &["Line 4"],
        );
        let _ = library.draft.replace(yaml.clone());
        check_reader(&mut library, &["Line 4 opens a list", "Invalid"], &[]);
        let id_line = |text: &str| {
            text.lines()
                .find(|line| line.starts_with("splat_id: "))
                .unwrap()
                .to_owned()
        };
        let taken = valid.replace(&id_line(&valid), &id_line(&other));
        assert!(Entry::parse("Notes/Yaml.md", &taken).is_ok());
        let _ = library.draft.replace(taken.clone());
        let cause = "Another entry already uses this UUID or key.";
        check_reader(&mut library, &[cause, "Invalid"], &["Unsaved"]);
        library.save_selected(false);
        assert_eq!(
            fs::read(campaign.path.join("Notes/Yaml.md")).unwrap(),
            yaml.as_bytes(),
            "SD1-taken-not-written"
        );
        assert_eq!(library.draft.as_str(), taken, "SD1-taken-draft-kept");
        let painted = sd1_painted(&mut library);
        assert!(painted.contains(cause), "SD1-taken-after-save\n{painted}");
        let _ = library.draft.replace(valid.clone());
        let painted = sd1_painted(&mut library);
        assert!(!painted.contains(cause), "SD1-valid-again\n{painted}");
        library.save_selected(false);
        assert_eq!(
            fs::read_to_string(campaign.path.join("Notes/Yaml.md")).unwrap(),
            valid,
            "SD1-valid-written"
        );

        let path = campaign.path.join("Notes/Yaml.md");
        assert!(
            library.catalogue().notes[library.selected().unwrap()]
                .error
                .is_none()
        );
        let saved = fs::read(&path).unwrap();
        let moved_id =
            format!("{valid}\nA new line.\n").replace(&id_line(&valid), &id_line(&other));
        assert!(Entry::parse("Notes/Yaml.md", &moved_id).is_ok());
        let _ = library.draft.replace(moved_id.clone());
        let reason = "Keep this entry’s UUID and kind unchanged.";
        check_reader(&mut library, &[reason, "Invalid"], &["Unsaved"]);
        assert!(!library.can_save_and_close(), "ready-refused-no-close-save");
        library.save_selected(false);
        assert_eq!(fs::read(&path).unwrap(), saved, "ready-refused-not-written");
        assert_eq!(library.draft.as_str(), moved_id, "ready-refused-draft-kept");
        let _ = library.draft.replace(format!("{valid}\nA new line.\n"));
        check_reader(&mut library, &["Unsaved"], &[reason]);
        assert!(library.can_save_and_close(), "ready-accepted-close-save");

        use std::os::unix::fs::PermissionsExt;
        let notes = campaign.path.join("Notes");
        let writable = fs::metadata(&notes).unwrap().permissions();
        fs::set_permissions(&notes, fs::Permissions::from_mode(0o555)).unwrap();
        let accepted = library.draft.as_str().to_owned();
        library.save_selected(false);
        let reason = library
            .save_failure
            .as_ref()
            .map(|failure| failure.reason.clone())
            .expect("disk-failure-recorded");
        let painted = sd1_painted(&mut library);
        assert!(painted.contains("Not saved"), "disk-failure-check-reached");
        assert!(
            painted.contains(&reason),
            "disk-failure-reason {reason}\n{painted}"
        );
        assert!(
            !painted.contains("Unsaved"),
            "disk-failure-not-unsaved\n{painted}"
        );
        assert_eq!(fs::read(&path).unwrap(), saved, "disk-failure-not-written");
        assert_eq!(library.draft.as_str(), accepted, "disk-failure-draft-kept");
        assert_eq!(
            library
                .save_failure
                .as_ref()
                .and_then(|failure| failure.read_only),
            None,
            "FL1-folder-inside-not-read-only"
        );
        assert!(
            painted.contains("Campaign · Editable") && !painted.contains("Read only"),
            "FL1-folder-inside-owner-line\n{painted}"
        );
        for _ in 0..4 {
            assert!(sd1_painted(&mut library).contains("Not saved"));
        }
        assert!(library.source, "fixture: Edit Markdown is open");
        sd1_type(&mut library, "More.");
        assert_ne!(
            library.draft.as_str(),
            accepted,
            "fixture: the editor took the words"
        );
        let painted = sd1_painted(&mut library);
        assert!(
            painted.contains("Unsaved") && !painted.contains("Not saved"),
            "disk-failure-edit-ends"
        );
        let failed_again = |library: &mut Library| {
            library.save_selected(false);
            assert!(
                sd1_painted(library).contains("Not saved"),
                "fixture: the Save failed again"
            );
        };
        let _ = library.draft.replace(accepted.clone());
        failed_again(&mut library);
        sd1_type(&mut library, "More.");
        library.edit_draft(&accepted);
        assert_eq!(
            library.draft.as_str(),
            accepted,
            "fixture: Undo gave back the failed words"
        );
        let painted = sd1_painted(&mut library);
        assert!(
            !painted.contains("Not saved") && painted.contains("Unsaved"),
            "disk-failure-stays-ended\n{painted}"
        );
        failed_again(&mut library);
        let yaml_at = library.selected().unwrap();
        let other_at = library
            .catalogue()
            .notes
            .iter()
            .position(|note| note.path == "Notes/Other.md")
            .unwrap();
        library.set_open(Some(other_at));
        let _ = library.draft.replace(accepted.clone());
        check_reader(&mut library, &[], &["Not saved"]);
        library.set_open(Some(yaml_at));
        check_reader(&mut library, &[], &["Not saved"]);
        library.save_selected(false);
        assert!(
            sd1_painted(&mut library).contains("Not saved"),
            "disk-failure-again"
        );
        fs::set_permissions(&notes, writable).unwrap();
        library.save_selected(false);
        check_reader(&mut library, &[], &["Not saved"]);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            accepted,
            "disk-failure-then-written"
        );
        let file_permissions = fs::metadata(&path).unwrap().permissions();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
        let _ = library
            .draft
            .replace(format!("{accepted}\nA locked file.\n"));
        library.save_selected(false);
        let painted = sd1_painted(&mut library);
        fs::set_permissions(&path, file_permissions).unwrap();
        assert_eq!(
            library
                .save_failure
                .as_ref()
                .and_then(|failure| failure.read_only),
            Some(ReadOnly::File),
            "FL1-kind"
        );
        assert!(
            painted.contains("Campaign · Read only")
                && !painted.contains("Campaign · Editable")
                && painted.contains("This file is read only. Make it writable, then Save again."),
            "FL1-read-only-owner-line\n{painted}"
        );
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            accepted,
            "FL1-not-written"
        );
        sd1_type(&mut library, "More.");
        check_reader(&mut library, &["Campaign · Editable"], &["Read only"]);
        let broken = note_text("Broken", "rule", None).replace("splat_kind: rule", "splat_kind: [");
        fs::write(notes.join("Broken.md"), &broken).unwrap();
        let loaded = load_all(&[], Some(&campaign)).unwrap();
        let mut repair = sd1_select(loaded, OwnerKey::Campaign(campaign.id), "Notes/Broken.md");
        repair.source = true;
        assert!(
            sd1_painted(&mut repair).contains("Invalid"),
            "fixture: a repair draft"
        );
        let fixed = broken.replace("splat_kind: [", "splat_kind: rule");
        repair.edit_draft(&fixed);
        let writable = fs::metadata(&notes).unwrap().permissions();
        fs::set_permissions(&notes, fs::Permissions::from_mode(0o555)).unwrap();
        repair.save_selected(false);
        let painted = sd1_painted(&mut repair);
        let reason = repair
            .save_failure
            .as_ref()
            .map(|failure| failure.reason.clone())
            .expect("repair-disk-failure-recorded");
        fs::set_permissions(&notes, writable).unwrap();
        assert!(
            painted.contains("Not saved")
                && painted.contains(&reason)
                && !painted.contains("Unsaved"),
            "repair-disk-failure-state\n{painted}"
        );
        assert_eq!(
            fs::read_to_string(notes.join("Broken.md")).unwrap(),
            broken,
            "repair-disk-failure-not-written"
        );

        let module = create_module(&temp.path().join("package"), "Test", "test").unwrap();
        let manifest = module.path.join("Package.md");
        let text = fs::read_to_string(&manifest).unwrap();
        let other = text.replace(&module.id.to_string(), &Uuid::new_v4().to_string());
        fs::write(&manifest, &other).unwrap();
        let mut library = sd1_select(
            load(Some(&module)).unwrap(),
            OwnerKey::Package(module.id),
            "Package.md",
        );
        library.source = true;
        let _ = library.draft.replace(format!("{other}\nA description.\n"));
        assert!(
            crate::content_workspace::repair_problem("Package.md", &library.draft)
                .0
                .is_none()
        );
        check_reader(&mut library, &["another identity", "Invalid"], &[]);

        let loaded = load_all(&[], Some(&campaign)).unwrap();
        let mut library = sd1_select(loaded, OwnerKey::Campaign(campaign.id), "Notes/Bad.md");
        library.source = true;
        let painted = sd1_painted(&mut library);
        assert!(!library.source, "SD1-no-source-editing");
        for words in [
            "Splat cannot read this file as text.",
            "Splat reads notes as UTF-8 text.",
            "Then choose Try again.",
            "Show file",
            "Technical details",
            "Campaign · Cannot be read",
        ] {
            assert!(painted.contains(words), "SD1-shows: {words}\n{painted}");
        }
        for words in [
            "Edit in Obsidian",
            "Fix in editor",
            "Missing YAML frontmatter",
            "Missing frontmatter",
            "Save",
            "cannot read Notes/Bad.md",
        ] {
            assert!(!painted.contains(words), "SD1-hides: {words}\n{painted}");
        }
        assert_eq!(
            fs::read(campaign.path.join("Notes/Bad.md")).unwrap(),
            NOT_TEXT
        );
    }

    #[test]
    fn iter20_e_sd1_an_unreadable_manifest_offers_no_replacement() {
        let (_temp, module) = package();
        fs::write(module.path.join("Package.md"), NOT_TEXT).unwrap();
        let loaded = load(Some(&module)).unwrap();
        let mut library = sd1_select(loaded, OwnerKey::Package(module.id), "Package.md");
        assert!(
            library.catalogue().notes[library.selected().unwrap()].is_manifest(),
            "the manifest is found by its file name"
        );
        check_reader(
            &mut library,
            &["Splat cannot read this file as text.", "Try again"],
            &["Replace with a basic", "Write the manifest again"],
        );
        assert_eq!(fs::read(module.path.join("Package.md")).unwrap(), NOT_TEXT);
    }

    #[test]
    fn iter20_e_sd1_a_file_that_stops_reading_keeps_the_draft_and_its_bytes() {
        let temp = tempfile::tempdir().unwrap();
        fs::create_dir(temp.path().join(".obsidian")).unwrap();
        let module = create_module(&temp.path().join("package"), "Test", "test").unwrap();
        let file = module.path.join("Wolf.md");
        let text = note_text("Wolf", "creature", None);
        fs::write(&file, &text).unwrap();
        let ctx = StateContext::new();
        let mut library = sd1_select(
            load(Some(&module)).unwrap(),
            OwnerKey::Package(module.id),
            "Wolf.md",
        );
        let draft = format!("{text}\nMy draft.\n");
        let _ = library.draft.replace(draft.clone());
        check_reader(&mut library, &["Edit in Obsidian"], &[]);
        fs::write(&file, NOT_TEXT).unwrap();

        library.save_selected(false);
        let fault = |library: &Library| {
            library
                .disk_change
                .as_ref()
                .and_then(DiskChange::fault)
                .map(|fault| fault.kind)
        };
        assert_eq!(
            fault(&library),
            Some(crate::world::file_fault::Kind::NotText),
            "SD1-save"
        );
        assert!(library.error.is_none(), "{:?}", library.error);
        assert_eq!(library.draft.as_str(), draft, "SD1-save-keeps-draft");
        assert_eq!(fs::read(&file).unwrap(), NOT_TEXT, "SD1-save-keeps-bytes");
        check_reader(
            &mut library,
            &[
                "Splat cannot read this file as text. Your draft is safe here until you choose.",
                "Try again",
                "Use disk version",
                "Technical details",
            ],
            &[
                "Save my draft again",
                "Overwrite with my draft",
                "was deleted on disk",
                "Edit in Obsidian",
            ],
        );

        library.disk_change = None;
        library.refresh_destination(&module.path, &ctx, &Campaigns::default());
        assert_eq!(
            fault(&library),
            Some(crate::world::file_fault::Kind::NotText),
            "SD1-check"
        );

        fs::write(&file, &text).unwrap();
        library.refresh_destination(&module.path, &ctx, &Campaigns::default());
        assert!(library.disk_change.is_none(), "SD1-fault-ends");
        assert_eq!(library.draft.as_str(), draft);

        fs::write(&file, NOT_TEXT).unwrap();
        library.refresh_destination(&module.path, &ctx, &Campaigns::default());
        let selected = library.selected().unwrap();
        library.reload_note_from_disk(selected);
        let note = &library.catalogue().notes[selected];
        assert_eq!(
            note.fault.as_ref().map(|fault| fault.kind),
            Some(crate::world::file_fault::Kind::NotText),
            "SD1-reload"
        );
        assert!(note.text.is_empty() && note.entry.is_none());
        assert_eq!(
            library.kept.discarded(note),
            Some(draft.as_str()),
            "SD1-reload-undo"
        );
        assert!(library.stale, "the next frame reads every file again");
        assert_eq!(fs::read(&file).unwrap(), NOT_TEXT, "SD1-reload-keeps-bytes");

        let mut library = sd1_select(
            {
                fs::write(&file, &text).unwrap();
                load(Some(&module)).unwrap()
            },
            OwnerKey::Package(module.id),
            "Wolf.md",
        );
        fs::write(&file, NOT_TEXT).unwrap();
        library.refresh_destination(&module.path, &ctx, &Campaigns::default());
        assert!(library.disk_change.is_none() && library.stale);
        let loaded = load(Some(&module)).unwrap();
        let note = loaded.notes.iter().find(|n| n.path == "Wolf.md").unwrap();
        assert!(note.fault.is_some(), "SD1-reread");
        assert_eq!(fs::read(&file).unwrap(), NOT_TEXT);
    }

    #[test]
    fn iter20_e_sd1_a_moved_file_search_names_an_unreadable_file() {
        let (temp, module) = package();
        let text = note_text("Wolf", "creature", None);
        fs::write(module.path.join("Wolf.md"), &text).unwrap();
        let mut library = sd1_select(
            load(Some(&module)).unwrap(),
            OwnerKey::Package(module.id),
            "Wolf.md",
        );
        let _ = library.draft.replace(format!("{text}\nMy draft.\n"));
        fs::remove_file(module.path.join("Wolf.md")).unwrap();
        fs::write(module.path.join("Other.md"), NOT_TEXT).unwrap();
        library.save_selected(false);
        let error = library
            .error
            .as_ref()
            .map(PageError::words)
            .expect("the search stops at the unreadable file")
            .to_owned();
        assert!(
            error.starts_with("Splat cannot read Other.md as text."),
            "SD1-moved: {error}"
        );
        assert!(!error.contains("stream"), "{error}");
        assert!(
            matches!(library.error, Some(PageError::Outside(_))),
            "the system's words stay outside words"
        );
        assert!(!module.path.join("Wolf.md").exists(), "nothing is written");
        assert_eq!(fs::read(module.path.join("Other.md")).unwrap(), NOT_TEXT);
        fs::remove_file(module.path.join("Other.md")).unwrap();
        for name in ["Wolf A.md", "Wolf B.md"] {
            fs::write(module.path.join(name), &text).unwrap();
        }
        library.save_selected(false);
        assert_eq!(
            library.error,
            Some(PageError::Own(SEVERAL_FILES_KEEP_ONE.clone())),
            "one folder with two files of its ID"
        );
        fs::remove_file(module.path.join("Wolf B.md")).unwrap();
        let other = create_module(&temp.path().join("other"), "Other", "other").unwrap();
        fs::write(other.path.join("Wolf.md"), &text).unwrap();
        library
            .loaded
            .as_mut()
            .unwrap()
            .owners
            .push(Owner::Package(other));
        library.save_selected(false);
        assert_eq!(
            library.error,
            Some(PageError::Own(SEVERAL_FILES_CHOOSE_ONE.clone())),
            "two folders, each with a file of its ID"
        );
    }
}

type DraftParts<'a> = (
    &'a mut LibraryKept,
    &'a mut crate::design::text_draft::TextDraft,
    &'a mut Option<PageError>,
);

struct SaveFailure {
    pub owner: OwnerKey,
    pub path: String,
    pub revision: crate::design::text_draft::DraftKey,
    pub reason: String,
    pub read_only: Option<ReadOnly>,
}

impl SaveFailure {
    fn owns(
        &self,
        owner: OwnerKey,
        path: &str,
        revision: crate::design::text_draft::DraftKey,
    ) -> bool {
        self.owner == owner && self.path == path && self.revision == revision
    }
}

crate::create_reasons! {
    enum PackageReason {
        ChangedFile => "Choose what to do with the changed file first.",
        CampaignDraft => "Save or discard to copy, add an entry, change packages or switch campaign.",
        Draft => "Save or discard to copy, add an entry or change packages.",
        Loading => "Wait for the Library to load.",
        NoFolder => "Choose a folder first.",
        Copy => "Register it as a new package to add it.",
        NoName => "Type a name first.",
    }
}
