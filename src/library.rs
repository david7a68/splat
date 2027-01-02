//! The Library page: its list, the open entry with its draft, its forms, and the results of its
//! acts.
#[path = "library/entry.rs"]
mod entry;
#[path = "library/fields.rs"]
mod fields;
#[path = "library/forms.rs"]
mod forms;
#[path = "library/list.rs"]
mod list;
#[path = "library/recovery.rs"]
mod recovery;
#[cfg(test)]
#[path = "library/tests.rs"]
mod tests;
use crate::{
    campaigns::Campaigns,
    content_workspace::{CatalogueChange, CatalogueRead, Made},
    design::{
        self, Acts,
        memo::{Kept, Memo, Revision, kept},
        text_draft::TextDraft,
    },
    lookup::{Changed, ContentIndex, EntryFile, panel_view::ReaderMatch},
    persistence::Module,
    state_context::StateContext,
    world::{file_fault::FileFault, texts::Texts},
};
use entry::CampaignLink;
pub use entry::{DiskChange, OPEN_NEEDS_ONE_FILE, Parsed};
pub use fields::{FormFocus, Mode};
pub use forms::{NewEntry, NewPackage, PackageFocus, PackageRemoval, Packages};
pub use list::{EntryRow, LinkChoices, Place, Query, Reveal, Rows, SeenAround, View};
pub use presentation::Section;
pub use recovery::WaitingSource;
use splat::content::{self, Entry, SharedText};
use splat_content::recovery::Editor;
use splat_content_ui::copy_dialog::Copied;
use splat_content_ui::library::facts::Sort;
pub use splat_content_ui::library::*;
use splat_content_ui::requests::{LibraryRepair, RepairLink, RepairPlace};
use std::{
    cell::RefCell,
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    rc::Weak,
    sync::{Arc, mpsc},
};
use uuid::Uuid;

pub const EDITOR_MAX_WIDTH: f32 = 720.0;
use design::CHANGED_ON_DISK as CHANGED_FILE_FIRST;
/// How many entries the group `Recent` has.
const RECENT: usize = 5;
const COPY_KEPT: &str = "copy draft";
const WIDENED: &str = "Splat changed the list to everything on this computer, to show";
const SAVE_ENTRY_FIRST: &str = "Save or discard the changes to this entry first.";
const LOADING: &str = "Wait for the Library to load.";
const FAILED_CHOICE: &str = "failed choice ";

fn failed_choice(package: Uuid, id: Uuid) -> String {
    format!("{FAILED_CHOICE}{package} {id}")
}

fn save_first(name: &str) -> String {
    format!("Save or discard the changes to “{name}” first.")
}

const UNDO_WAITS: &str = "Save or discard this draft to undo.";

/// What an act of the Library can reach.
pub type World = dyn Desk;

pub trait Desk {
    fn library(&mut self) -> (&mut Library, &mut Campaigns);
    fn library_is_open(&self) -> bool;
    /// Why an encounter, a group or its Undo still needs this creature.
    fn draft_uses(
        &self,
        _creature: Uuid,
        _restored: &std::collections::HashSet<&Path>,
    ) -> Option<String> {
        None
    }
}

/// Only the Library page starts a catalogue load and takes its reply.
fn load_advice(desk: &World) -> &'static str {
    if desk.library_is_open() {
        LOADING
    } else {
        "The Library was not ready. Try again with the Library open."
    }
}

#[derive(Clone, Copy, Default, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Form {
    #[default]
    Closed,
    Entry,
    Packages,
}

/// Who opened the entry.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
enum OpenedBy {
    /// The search shows its first hit.
    #[default]
    Preview,
    Dm,
    /// A link or a request: the entry stays open outside the list.
    Link,
}

/// What to open when the notes are loaded.
enum Wanted {
    Read {
        campaign: Option<Uuid>,
        file: EntryFile,
        find: Option<(SharedText, ReaderMatch)>,
    },
    Edit {
        campaign: Option<Uuid>,
        id: Uuid,
    },
    Repair(RepairTarget),
    /// Unsaved changes that `recover` takes back.
    Draft(WaitingSource),
}

enum RepairTarget {
    File(LibraryRepair),
    Campaign(FileId),
}

/// The passage to show once the requested file is open.
pub enum LookupTarget {
    Match(ReaderMatch),
    Heading(Uuid, String),
}

struct MissingLink {
    file: FileId,
    link: RepairLink,
    line: Memo<Revision, Option<usize>>,
}

/// An entry to show beside the open draft.
#[derive(Debug, PartialEq, Eq)]
pub enum Peek {
    File(EntryFile),
    Link(Uuid),
}

/// An explicit jump in this window, with its link target for the history menu.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Visit {
    pub id: u64,
    heading: Option<Arc<str>>,
}

/// The entry that the reader shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    pub id: Uuid,
    pub file: FileId,
}

type LinkedOffer = (
    design::ResultOrder,
    Weak<crate::content_workspace::LinkedCopy>,
);

#[derive(Default)]
pub struct Library {
    pub acts: Acts<World>,
    /// The unsaved words of the other pages.
    texts: Texts,
    /// What the acts left in their files.
    left: HashMap<String, Option<Vec<u8>>>,
    /// Each Undo owns its copy. Several can have changed the same package rule.
    linked: HashMap<PathBuf, Vec<LinkedOffer>>,
    pub loaded: Option<Loaded>,
    pending: Option<CatalogueRead<Loaded>>,
    load_key: Option<LoadKey>,
    campaign: Option<Uuid>,
    /// Why nothing is loaded.
    pub load_error: Option<String>,
    stale: bool,
    ctx: Option<StateContext>,

    pub view: View,
    /// The order that the DM chose for a kind.
    sorts: HashMap<Section, Sort>,
    found: Option<(list::Query, Arc<index::Found>)>,
    /// The entries that the DM opened or read, the newest first.
    recent: Vec<FileId>,
    /// The ones that the list shows, from when the DM asked for its rows.
    recent_shown: (Option<list::Query>, Arc<[FileId]>),
    search: index::Search,
    /// Enter waits for rows, and this is what the DM saw at the press.
    enter: Option<list::Seen>,
    pub entered: bool,
    pub reveal: Option<Reveal>,
    /// Where the list was, for the history.
    pub list_place: Option<design::list_place::ListPlace>,
    visits: crate::world::passage::Visits<Visit, FileId>,

    open: Option<usize>,
    opened_by: OpenedBy,
    /// The DM asked for other rows: the best match opens when the search has its answer.
    best_opens: bool,
    /// The entry shows in an editor.
    pub source: bool,
    fields: fields::Fields,
    pub draft: TextDraft,
    parsed: RefCell<Option<(Revision, Arc<Parsed>)>>,
    pub disk: Option<DiskChange>,
    /// What the open editor knows about the last file check or save.
    draft_check: Option<entry::DraftCheck>,
    just_saved: bool,
    repairs: Kept<(usize, Revision), Arc<Vec<Repair>>>,
    broken_lines: Kept<(Revision, u64), Vec<usize>>,
    campaign_links: Option<((FileId, Revision, u64), Vec<CampaignLink>)>,
    /// Obsidian can open the entry.
    pub obsidian: bool,
    missing_link: Option<MissingLink>,
    pub link_choices: Option<LinkChoices>,
    /// The editor takes the focus: at a line, at the body, or where it was.
    pub focus: Option<Focus>,

    pub form: Form,
    pub new_entry: NewEntry,
    /// The path that the form will write, and whether a file is there.
    new_file: Option<(PathBuf, bool)>,
    pub package: Packages,
    /// The removal result owns its list. Undo or the end of the visit releases it.
    pub removal: Weak<PackageRemoval>,
    pub focus_new_name: bool,
    pub focus_package: Option<PackageFocus>,

    wanted: Option<Wanted>,
    pub lookup_target: Option<(FileId, LookupTarget)>,
    forms_editor: Editor,
    draft_slot: recovery::Slot,
    draft_origin: entry::DraftOrigin,
    /// Corrections to this list for the next edit. A row can change
    /// in place, so the source, path and ID must all match.
    next_edits: HashMap<(FileId, Uuid), entry::NextEdit>,
    /// The drafts that the DM left, by their files.
    left_drafts: std::collections::BTreeMap<FileId, recovery::Left>,
    /// Each Undo owns its discarded draft until the action ends.
    discarded_drafts: Vec<Weak<RefCell<recovery::Source>>>,
    /// The places of drafts that are saved or discarded.
    ended_drafts: Vec<recovery::Slot>,
    checkpoint: Option<recovery::Stamp>,

    /// What other pages must read again.
    pub content_changed: Writes,
    pub renamed: Option<(Uuid, String)>,
    pub asks: Vec<splat_content_ui::requests::Ask>,
    peek: Option<Peek>,
}

#[derive(Default)]
pub struct Writes {
    pub files: Changed,
    pub refresh_campaign: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Kept,
    Body,
    Line(usize),
    /// The place of what a creature does not have yet.
    Gap(&'static str),
}

fn owner_words(owner: &Owner) -> String {
    match owner {
        Owner::Package(module) => format!("the {} package", module.name),
        Owner::Campaign(campaign) => format!("the {} campaign", campaign.name),
        Owner::Builtin => "the built-in package".to_owned(),
    }
}

fn not_there(file: &EntryFile) -> String {
    format!(
        "Library cannot find this entry in {}. {}, then try again.",
        file.path,
        crate::design::RELOAD
    )
}

fn entry_file(note: &Note) -> Option<EntryFile> {
    let entry = note.entry.as_ref()?;
    Some(EntryFile {
        folder: (&note.owner.key()).into(),
        path: entry.path.clone(),
        id: entry.id,
        heading: None,
    })
}

impl Library {
    pub fn with_world_notes(notes: &crate::world::texts::Texts) -> Self {
        Self {
            texts: notes.clone(),
            ..Self::default()
        }
    }

    /// Keep the result of an act on `object` with its Undo. The Undo waits for an open draft and for
    /// the drafts of `files`: every file that the Undo writes.
    fn did(
        &mut self,
        object: String,
        files: Vec<PathBuf>,
        words: String,
        label: String,
        undo: impl Fn(&mut Self, &mut Campaigns) -> Result<(), String> + 'static,
    ) -> design::ResultOrder {
        self.did_checking(object, files, words, label, |_| Ok(()), undo)
    }

    fn did_checking(
        &mut self,
        object: String,
        files: Vec<PathBuf>,
        words: String,
        label: String,
        check: impl Fn(&mut World) -> Result<(), String> + 'static,
        undo: impl Fn(&mut Self, &mut Campaigns) -> Result<(), String> + 'static,
    ) -> design::ResultOrder {
        self.leave(&object);
        let mut undo = self.undoes(files, undo);
        let id = design::ResultOrder::step(design::HasUndo::Now);
        self.acts.done_at(id, object, words, label, move |desk| {
            check(desk)?;
            undo(desk)
        });
        id
    }

    /// A delete keeps its own copy for Undo, even if the DM empties the Trash or reuses the path.
    fn deleted(
        &mut self,
        path: PathBuf,
        words: String,
        label: String,
        undo: impl Fn(&mut Self, &mut Campaigns) -> Result<(), String> + 'static,
    ) {
        let object = entry::file_object(&path);
        self.leave(&object);
        let undo = self.undoes(vec![path], undo);
        self.acts.checked(object, words, label, undo);
    }

    fn undoes(
        &self,
        files: Vec<PathBuf>,
        mut undo: impl FnMut(&mut Self, &mut Campaigns) -> Result<(), String> + 'static,
    ) -> impl FnMut(&mut World) -> Result<(), String> + 'static {
        // Capture only the affected roots. Removing a package ends its reader,
        // but its named Undo can still be on screen.
        let owners = self.loaded.iter().flat_map(|loaded| &loaded.owners);
        let owners: Vec<_> = owners
            .filter_map(|owner| {
                let root = owner.root()?;
                files.iter().any(|file| file.starts_with(root)).then(|| {
                    crate::content_workspace::RepairKey {
                        owner: owner.key(),
                        root: root.to_owned(),
                    }
                })
            })
            .collect();
        move |desk| {
            let (library, campaigns) = desk.library();
            library.may_undo(&files)?;
            for owner in &owners {
                let paths = files
                    .iter()
                    .filter_map(|file| file.strip_prefix(&owner.root).ok());
                owner.check_undo(campaigns, paths)?;
            }
            undo(library, campaigns)?;
            // A second Ctrl+Z can arrive before the catalogue reloads.
            for path in &files {
                library.check_linked_hosts(Some(path));
            }
            Ok(())
        }
    }

    /// Remember what an act left in its file: the result ends when the file changes.
    fn leave(&mut self, object: &str) {
        self.left.insert(object.to_owned(), fs::read(object).ok());
    }

    /// Another act can restore the exact package rule. The copy itself
    /// belongs to this step alone: replacing it ends the offer for good.
    fn check_linked_hosts(&mut self, saved: Option<&Path>) {
        let mut check = |host: &Path, copies: &mut Vec<LinkedOffer>| {
            copies.retain(|(id, copy)| {
                let Some(copy) = copy.upgrade() else {
                    return false;
                };
                match copy.changed_file() {
                    Some(file) if file != host => {
                        self.acts.forget(*id);
                        return false;
                    }
                    changed => self.acts.set_suspended(*id, changed.is_some()),
                }
                true
            });
        };
        if let Some(path) = saved {
            if let Some(copies) = self.linked.get_mut(path) {
                check(path, copies);
            }
        } else {
            self.linked.retain(|host, copies| {
                check(host, copies);
                !copies.is_empty()
            });
        }
    }

    /// A link update or a repair can touch both package and campaign files. Check
    /// every affected folder once before the first change.
    fn check_file_owners(&self, files: &[PathBuf]) -> Result<(), String> {
        let Some(loaded) = &self.loaded else {
            return Ok(());
        };
        loaded
            .owners
            .iter()
            .try_for_each(|owner| owner.check_files(files))
    }

    /// An Undo that changes these files waits for the open draft and for the drafts of the files.
    fn may_undo(&self, files: &[PathBuf]) -> Result<(), String> {
        match self.may_change(files) {
            _ if self.disk.is_some() => Err(CHANGED_FILE_FIRST.into()),
            _ if self.dirty() => Err(UNDO_WAITS.into()),
            waits => waits,
        }
    }

    /// An act that writes these files waits for their drafts, here and on the other pages.
    fn may_change(&self, files: &[PathBuf]) -> Result<(), String> {
        let waiting = files.iter().find_map(|path| {
            let file = self.file_id(path)?;
            let here = self.draft_of(&file).map(save_first);
            here.or_else(|| {
                self.waits_elsewhere(&file)
                    .then(|| save_first(&self.name_of(&file)))
            })
        });
        waiting.map_or(Ok(()), Err)
    }

    fn waits_elsewhere(&self, (owner, path): &FileId) -> bool {
        matches!(owner, OwnerKey::Campaign(id) if self.texts.waits(*id, path))
    }

    fn name_of(&self, (owner, path): &FileId) -> String {
        let loaded = self.loaded.as_ref();
        let note = loaded.and_then(|loaded| Some(loaded.notes[loaded.file(*owner, path)?].name()));
        note.unwrap_or(path).to_owned()
    }

    /// Files changed: read the notes again, here and on the other pages.
    fn wrote(&mut self) {
        self.stale = true;
        self.record_write(Changed::Everything, Recheck::LibraryAndCampaign);
    }

    fn record_write(&mut self, files: Changed, check: Recheck) {
        self.content_changed.files.add(files);
        self.content_changed.refresh_campaign |=
            self.stale || self.load_error.is_some() || check != Recheck::Neither;
    }

    /// Called at the press, also when a saved roster arrived after the last Library load.
    /// The only exemptions are files whose references this very Undo restores.
    fn check_retiring_ids(
        desk: &mut World,
        retiring: Retiring<'_>,
        changing: &[PathBuf],
    ) -> Result<(), String> {
        let restored = changing.iter().map(PathBuf::as_path).collect();
        let ids = retiring.ids();
        if let Some(why) = ids.iter().find_map(|&id| desk.draft_uses(id, &restored)) {
            return Err(why);
        }
        if let Some(campaign) = desk.library().1.active_campaign()
            && let Some(path) = roster_using(&campaign, retiring, &restored)?
        {
            return Err(format!(
                "The saved roster in {path} uses this creature. Remove it from that roster and save before trying again."
            ));
        }
        Ok(())
    }

    fn offer_choice_retry(&mut self, made: &Made, id: Uuid, name: &str) {
        if let Some((campaign, package, why)) = made.failed_choice() {
            let owner = failed_choice(package, id);
            let words =
                format!("“{name}” is saved. Splat could not choose it for this campaign. {why}");
            self.acts.warn(&owner, words);
            self.acts
                .offer("Try choosing again", move |desk: &mut World| {
                    let waiting = load_advice(desk);
                    let (library, campaigns) = desk.library();
                    if matches!(library.wanted, Some(Wanted::Edit { .. })) {
                        return library.acts.refuse(waiting);
                    }
                    let Some(at) = library.selected() else { return };
                    if campaigns.active_id() != Some(campaign) || !library.shows_act(&owner) {
                        return;
                    }
                    if let Some(why) = library.entry_locked(at) {
                        return library.acts.refuse(why);
                    }
                    library.choose(at, campaigns);
                });
        }
    }

    /// Keep the result of new notes. Their Undo deletes them again, unless a roster uses one, and
    /// opens the `original` of a copy that is open.
    fn made(
        &mut self,
        object: String,
        (id, name): (Uuid, &str),
        mut made: Made,
        (words, label): (String, String),
        original: Option<EntryFile>,
    ) {
        self.leave(&object);
        self.offer_choice_retry(&made, id, name);
        let name = name.to_owned();
        let step = design::ResultOrder::step(design::HasUndo::Now);
        let files = made.act().files();
        let text = files
            .iter()
            .map(|file| file.after.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let mut changing: Vec<_> = files.iter().map(|file| file.path.clone()).collect();
        changing.extend(made.choice_file());
        let redo = design::acts::Redo::Note(design::acts::RedoWords::Retry(text.into()));
        let owner = object.clone();
        let swap = move |desk: &mut World| {
            if desk.library().0.acts.applied(step) == Some(false) {
                let (library, campaigns) = desk.library();
                library.may_undo(&changing)?;
                made.redo(campaigns)?;
                library.leave(&object);
                library.offer_choice_retry(&made, id, &name);
                library.wrote();
                return Ok(());
            }
            let files = made.act().files();
            let new = files.iter().filter(|file| file.before.is_none());
            let new: Vec<_> = new
                .filter_map(|file| crate::content_workspace::note_id(&file.after))
                .collect();
            Self::check_retiring_ids(desk, Retiring::Removed(&new), &changing)?;
            let waiting = load_advice(desk);
            let (library, campaigns) = desk.library();
            library.may_undo(&changing)?;
            if made.failed_choice().is_some() {
                let loaded = library.current_catalogue(waiting)?;
                if loaded.only_entry(id).is_some_and(|at| loaded.chose(at)) {
                    return Err("Undo the package choice before removing this entry.".into());
                }
            }
            made.undo(campaigns)?;
            if let Some((_, package, _)) = made.failed_choice() {
                library.acts.changed(failed_choice(package, id));
            }
            library.wanted = None;
            library.wrote();
            let open = library.open_file().map(|file| entry::file_object(&file));
            let original = original.as_ref().filter(|_| open.as_ref() == Some(&object));
            if let Some(at) = original.and_then(|original| library.entry_at(original)) {
                library.open_beside_search(at);
            }
            Ok(())
        };
        self.acts.swap_at(step, owner, words, label, redo, swap);
    }

    /// Keep the result of a copy. The copy goes to the editor, with the original one press away. The
    /// editor stays as it is for a copy in another campaign and beside a draft whose file changed.
    pub fn copy_made(&mut self, copied: Copied, campaign: Option<Uuid>) {
        self.follow_campaign(campaign);
        let object = entry::file_object(&copied.path);
        let label = format!("Undo copy {} to {}", copied.name, copied.place);
        let original = copied.original.clone();
        self.made(
            object,
            (copied.id, &copied.name),
            copied.made,
            (copied.words, label),
            original,
        );
        if !copied.opens || !self.leave_draft() {
            return;
        }
        if let Some(original) = copied.original {
            self.acts
                .offer("Show the original", move |desk: &mut World| {
                    let (library, _) = desk.library();
                    match library.entry_at(&original) {
                        Some(at) => library.open_beside_search(at),
                        None => library.acts.refuse(not_there(&original)),
                    }
                });
        }
        self.edit_copy(copied.id, campaign);
    }

    pub fn copy_opened(&mut self) {
        self.acts.changed(COPY_KEPT);
    }

    /// The copy dialog closed: its changed fields wait for the next copy of the entry.
    pub fn copy_kept(&mut self, name: &str) {
        let words = format!("Your copy of “{name}” is not made yet. Copy to… goes on with it.");
        self.acts.say(COPY_KEPT, words);
    }

    /// An act that depends on the last write must wait for its catalogue.
    fn current_catalogue(&self, waiting: &'static str) -> Result<&Loaded, &str> {
        if let Some(why) = self.load_error.as_deref() {
            return Err(why);
        }
        self.loaded
            .as_ref()
            .filter(|_| !self.stale && !self.loading())
            .ok_or(waiting)
    }

    pub fn loading(&self) -> bool {
        self.pending.is_some()
    }

    pub fn needs_catalogue(&mut self, change: &CatalogueChange) -> bool {
        let current = self
            .loaded
            .as_ref()
            .and_then(|loaded| loaded.catalogue.as_ref());
        self.dirty()
            || self.load_error.is_some()
            || CatalogueRead::needed(self.pending.as_mut(), current, change)
    }

    /// A parked draft compares its saved words with the Library's copy when it opens.
    pub fn needs_file_check(&self) -> bool {
        self.dirty() || !self.left_drafts.is_empty() || self.loading() || self.load_error.is_some()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn busy(&self) -> bool {
        self.pending.is_some() || self.search.busy() && !self.search.held
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn wait_for_load(&mut self) {
        self.search.wait();
        if let Some(load) = &mut self.pending {
            crate::state_context::wait_for_answer(&mut load.answer);
        }
    }

    pub fn reload(&mut self, ctx: &StateContext, campaigns: &Campaigns) {
        self.load_error = None;
        self.stale = false;
        self.load_key = Some(LoadKey::new(campaigns));
        let modules = campaigns.modules().to_vec();
        let campaign = campaigns.active_campaign();
        let index = ctx.get(splat_content_ui::requests::LINK_INDEX);
        self.pending = Some(CatalogueRead::new(ctx.background(move || {
            let loaded = load_all(&modules, campaign.as_ref())?;
            loaded.issues(index.as_ref());
            Ok(loaded)
        })));
    }

    fn follow_campaign(&mut self, id: Option<Uuid>) {
        if self.campaign != id {
            self.campaign = id;
            self.acts.campaign(id);
            self.recent.clear();
            self.recent_shown = (None, Arc::default());
            self.left_drafts.clear();
            if !self.dirty() {
                self.set_loaded(None);
            }
        }
    }

    /// The frame starts: take a finished load, start one that waits, and open what was asked for.
    pub fn begin(&mut self, ctx: &StateContext, campaigns: &mut Campaigns, pending: Option<&str>) {
        if self.ctx.is_none() {
            self.ctx = Some(ctx.clone());
        }
        let changed = self
            .load_key
            .as_ref()
            .is_some_and(|known| !known.matches(campaigns));
        self.follow_campaign(campaigns.active_id());
        // A draft of a package that is gone waits in the file of drafts until the package is back.
        self.left_drafts.retain(|_, left| left.stays(campaigns));
        if let Some(read) = &self.pending {
            match read.answer.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {}
                answer => {
                    let answer = answer.unwrap_or_else(|_| Err("Library loading stopped.".into()));
                    let key = answer
                        .as_ref()
                        .ok()
                        .and_then(|loaded| loaded.catalogue.as_ref());
                    self.stale |= read.stale(key);
                    self.pending = None;
                    let current = !changed && !self.stale;
                    if current && let Ok(loaded) = &answer {
                        self.observe_drafts(loaded);
                    }
                    match answer {
                        answer if current && self.looking().is_some() => {
                            self.follow_file(&answer.unwrap_or_default());
                        }
                        _ if !current || self.dirty() => self.stale = true,
                        Ok(loaded) => self.accept(loaded, campaigns),
                        Err(error) => self.load_error = Some(error),
                    }
                }
            }
        }
        let first = self.loaded.is_none() && self.load_error.is_none();
        let may_load = self.looking().is_some() || !self.dirty();
        if self.pending.is_none() && (first || (changed || self.stale) && may_load) {
            self.reload(ctx, campaigns);
        }
        if self.pending.is_none() && !self.stale && !changed {
            self.open_wanted(campaigns.active_id());
        }
        self.look_at_new_file(campaigns);
        self.acts
            .open(format!("{:?} {:?}", self.form, self.open_file()));
        self.find_rows(pending);
        self.check_link_choices(ctx);
    }

    fn set_loaded(&mut self, loaded: Option<Loaded>) {
        let old = std::mem::replace(&mut self.loaded, loaded);
        self.next_edits.clear();
        self.open = None;
        self.found = None;
        self.repairs = None;
        self.link_choices = None;
        self.new_file = None;
        // A large catalogue takes a while to free.
        if old.is_some() {
            std::thread::spawn(move || drop(old));
        }
    }

    fn accept(&mut self, loaded: Loaded, campaigns: &mut Campaigns) {
        for module in campaigns.modules().to_vec() {
            if let Some(name) = loaded.package_name(module.id)
                && name != module.name
            {
                let _ = campaigns.rename_module(module.id, name.to_owned());
            }
        }
        self.check_linked_hosts(None);
        self.left.retain(|object, bytes| {
            // A delete keeps its Undo even when another file takes its place.
            let same = bytes.is_none()
                || self.acts.of(object).is_none()
                || fs::read(object).ok() == *bytes;
            if !same {
                self.acts.changed(object);
            }
            same
        });
        let open = self.open_note().map(|note| {
            let (owner, path) = note.file();
            let id = note.entry.as_ref().map(|entry| entry.id);
            let id = id.filter(|_| loaded.file(owner, &path).is_none());
            // Another program can give the file another name. Its entry has the same id. An entry of
            // another source can have that id too.
            let of_owner = |id| {
                let mut files = loaded.files_with_id(id);
                files.retain(|&at| loaded.notes[at].owner.key() == owner);
                files
            };
            match id.map(of_owner).as_deref() {
                Some(&[at]) => loaded.notes[at].file(),
                _ => (owner, path),
            }
        });
        let text = self.open_note().map(|note| note.text.clone());
        let (by, source) = (self.opened_by, self.source);
        let edit_as = self.fields.edit_as;
        let repaired = self.view.section == Section::Unreadable;
        let stays = |at: usize| {
            let file = self.note(at).map(Note::file);
            file.filter(|(owner, path)| loaded.file(*owner, path).is_some())
        };
        // The file of the open entry went away: the reader goes on beside it, as after a delete.
        let next = self.open.filter(|&at| stays(at).is_none()).and_then(|at| {
            let next = |at| self.previews(at) && stays(at).is_some();
            stays(self.found()?.beside(at, next)?)
        });
        let rows = self.found.take().filter(|_| self.view.searching());
        let files = self.loaded.as_ref().map(|loaded| loaded.index().files());
        let old = self.open;
        // A partial World notice can require this read even after Library
        // has the new paths. Only a complete answer can confirm the choice.
        let choices = self.link_choices.take().filter(|_| {
            self.loaded
                .as_ref()
                .and_then(|old| old.catalogue.as_ref())
                .zip(loaded.catalogue.as_ref())
                .is_some_and(|(before, now)| before.confirmed_by(now))
        });
        self.set_loaded(Some(loaded));
        let open = open.and_then(|(owner, path)| self.file_at(owner, &path));
        if let (Some(loaded), Some((query, rows)), Some(files)) = (&self.loaded, rows, files) {
            let rows = rows.after_load(&files, loaded.index(), old.zip(open));
            self.found = Some((query, Arc::new(rows)));
        }
        let Some(at) = open else {
            self.start_draft("");
            self.source = false;
            if let Some(at) = next.and_then(|(owner, path)| self.file_at(owner, &path)) {
                self.show(at, OpenedBy::Preview);
            }
            return;
        };
        let just_saved = self.just_saved;
        self.show_again(at, by);
        self.just_saved = just_saved;
        if self.open_note().map(|note| &note.text) == text.as_ref() {
            self.link_choices = choices;
        } else if let Some(file) = self.open_file() {
            self.acts.changed(entry::draft_object(&file));
        }
        self.source = source && self.note(at).is_some_and(|note| note.fault.is_none());
        self.fields.edit_as = edit_as;
        if repaired && self.note(at).is_some_and(|note| note.entry.is_some()) {
            self.follow_section(at);
        }
    }

    fn note(&self, at: usize) -> Option<&Note> {
        self.loaded.as_ref()?.notes.get(at)
    }

    fn file_at(&self, owner: OwnerKey, path: &str) -> Option<usize> {
        self.loaded.as_ref()?.file(owner, path)
    }

    /// The entry of `file`, while the file is there and has the same id.
    fn entry_at(&self, file: &EntryFile) -> Option<usize> {
        let owner = match file.folder {
            crate::lookup::Folder::Builtin => OwnerKey::Builtin,
            crate::lookup::Folder::Package(id) => OwnerKey::Package(id),
            crate::lookup::Folder::Campaign => OwnerKey::Campaign(self.campaign?),
        };
        let at = self.file_at(owner, &file.path)?;
        (self.note(at)?.entry.as_ref()?.id == file.id).then_some(at)
    }

    pub fn selected(&self) -> Option<usize> {
        self.open
    }

    pub fn open_note(&self) -> Option<&Note> {
        self.note(self.open?)
    }

    pub fn open_id(&self) -> Option<Uuid> {
        Some(self.open_note()?.entry.as_ref()?.id)
    }

    pub fn open_name(&self) -> Option<&str> {
        self.open_note().map(Note::name)
    }

    pub fn open_file(&self) -> Option<PathBuf> {
        let note = self.open_note()?;
        Some(note.owner.root().unwrap_or(Path::new("")).join(&note.path))
    }

    pub fn draft_text(&self) -> &str {
        self.draft.as_str()
    }

    pub fn dirty(&self) -> bool {
        let refused = !self.fields.refused.is_empty();
        self.open_note()
            .is_some_and(|note| refused || *note.text != *self.draft.as_str())
    }

    /// The name and the place of the unsaved entry.
    pub fn draft_place(&self) -> Option<(String, String)> {
        let note = self.open_note().filter(|_| self.dirty())?;
        Some((note.name().to_owned(), owner_words(&note.owner)))
    }

    /// The entry has words that are not in its file.
    pub fn unsaved(&self, at: usize) -> bool {
        self.note(at)
            .is_some_and(|note| self.has_draft(&note.file()))
    }

    /// A draft whose file changed keeps the page until the DM chooses.
    pub fn draft_stays(&self) -> bool {
        self.dirty() && self.disk.is_some()
    }

    /// Why the page must stay at the open entry. An ordinary draft waits when the DM leaves it.
    pub fn page_locked(&self) -> Option<&'static str> {
        let waits = self.loaded.is_none() && self.pending.is_some();
        match () {
            () if self.disk.is_some() => Some(CHANGED_FILE_FIRST),
            () => waits.then_some(LOADING),
        }
    }

    /// Why an act that uses the saved words of an entry waits.
    pub fn entry_locked(&self, at: usize) -> Option<&'static str> {
        let draft = self.unsaved(at).then_some(SAVE_ENTRY_FIRST);
        self.page_locked().or(draft)
    }

    pub fn open_locked(&self) -> Option<&'static str> {
        match self.open {
            Some(at) => self.entry_locked(at),
            None => self.page_locked(),
        }
    }

    pub fn reading(&self) -> Option<Reading> {
        let note = self
            .open_note()
            .filter(|_| self.form == Form::Closed && !self.source)?;
        Some(Reading {
            id: note.entry.as_ref()?.id,
            file: note.file(),
        })
    }

    /// Show an entry. One that waits for a load does not open over it, unless the list shows this one
    /// by itself.
    fn show(&mut self, at: usize, by: OpenedBy) {
        self.show_again(at, by);
        if by != OpenedBy::Preview {
            self.wanted = None;
            self.count_recent();
        }
        self.resume_draft(at);
    }

    /// The open entry is the first one of the next `Recent`.
    fn count_recent(&mut self) {
        let Some(note) = self.open_note().filter(|note| !note.is_manifest()) else {
            return;
        };
        let file = note.file();
        self.recent.retain(|recent| *recent != file);
        self.recent.insert(0, file);
        self.recent.truncate(RECENT);
    }

    fn show_again(&mut self, at: usize, by: OpenedBy) {
        let Some(note) = self.note(at).cloned() else {
            return;
        };
        if !self.fields.refused.is_empty() || *note.text != *self.draft.as_str() {
            self.start_draft(note.text.to_string());
        }
        self.obsidian = match (&note.owner, note.owner.root()) {
            (Owner::Campaign(_), _) => true,
            (_, Some(root)) => root.ancestors().any(|up| up.join(".obsidian").is_dir()),
            _ => false,
        };
        self.open = Some(at);
        self.draft_origin = entry::DraftOrigin::Catalogue;
        self.opened_by = by;
        self.best_opens = false;
        self.source = false;
        self.fields.leave_line();
        self.set_disk(Ok(None));
        self.parsed.take();
        self.just_saved = false;
        self.link_choices = None;
    }

    /// A press on a row. The open draft waits for its entry. A draft whose file changed holds the page,
    /// and the entry opens in Lookup. False when Lookup cannot show it.
    pub fn press(&mut self, at: usize) -> bool {
        let same = self.open == Some(at) && self.dirty();
        if !same && !self.leave_draft() {
            return self.peek_at(at);
        }
        self.form = Form::Closed;
        self.reveal = None;
        if same {
            return true;
        }
        // The rows that come can leave out this one, which the DM chose from the rows before them.
        let by = if self.rows_wait() {
            OpenedBy::Link
        } else {
            OpenedBy::Dm
        };
        self.show(at, by);
        true
    }

    fn peek_at(&mut self, at: usize) -> bool {
        let Some(note) = self.note(at) else {
            return false;
        };
        let Some(file) = entry_file(note) else {
            let why = format!(
                "Save or discard the open draft to inspect {}. Lookup cannot read this file.",
                note.path
            );
            self.acts.refuse(why);
            return false;
        };
        self.peek = Some(Peek::File(file));
        true
    }

    pub fn peek_id(&self) -> Option<Uuid> {
        match self.peek.as_ref()? {
            Peek::File(file) => Some(file.id),
            Peek::Link(id) => Some(*id),
        }
    }

    pub fn take_peek(&mut self) -> Option<Peek> {
        self.peek.take()
    }

    /// Open an entry from elsewhere, and show a list that holds it.
    fn open_entry(&mut self, at: usize) {
        if !self.leave_draft() {
            return;
        }
        let Some(loaded) = &self.loaded else { return };
        let note = &loaded.notes[at];
        let name = note.name().to_owned();
        let widens = !note.is_manifest() && !loaded.in_scope(at, self.view.scope);
        self.view.search.clear();
        self.form = Form::Closed;
        self.show(at, OpenedBy::Link);
        if widens {
            self.view.scope = Scope::All;
            // The result of the entry has its name, and must stay in view with its Undo.
            let file = self.open_file().map(|file| entry::file_object(&file));
            let words = format!("{WIDENED} it.");
            if !file.is_some_and(|file| self.acts.add_words(&file, &words)) {
                self.acts.say("scope", format!("{WIDENED} {name}."));
            }
        }
        self.follow_section(at);
        self.reveal = Some(Reveal::Row);
    }

    /// Open an entry from elsewhere. The words and the filter of a search stay.
    fn open_beside_search(&mut self, at: usize) {
        let searched = self.view.searching() || !self.view.filter().is_empty();
        if !self.leave_draft() {
            self.peek_at(at);
        } else if searched && self.note(at).is_some_and(|note| !note.is_manifest()) {
            self.form = Form::Closed;
            self.show(at, OpenedBy::Link);
            self.reveal = Some(Reveal::Row);
        } else {
            self.open_entry(at);
        }
    }

    /// Open an entry that Splat just made, from New entry or from Copy, to write in it.
    fn open_to_edit(&mut self, at: usize) {
        self.open_beside_search(at);
        if self.open == Some(at) {
            self.show_source();
        }
    }

    /// The list goes to the section of an entry, unless it shows all kinds: then the DM keeps the
    /// place in it. A filter that the section kept and that hides the entry is cleared.
    fn follow_section(&mut self, at: usize) {
        let Some(loaded) = &self.loaded else { return };
        let note = &loaded.notes[at];
        if self.view.section != Section::All {
            self.view.section = match note.is_manifest() || note.has_own_page() {
                true => Section::All,
                false => note.section(),
            };
        }
        let filtered = !note.is_manifest() && !note.has_own_page();
        if filtered && !loaded.index().passes(at, &self.view.filter()) {
            self.view.set_filter(Default::default());
        }
    }

    pub fn read_from_lookup(
        &mut self,
        file: EntryFile,
        entry: &Entry,
        campaign: Option<Uuid>,
        find: Option<ReaderMatch>,
    ) {
        let find = find.map(|found| (entry.body.clone(), found));
        self.want(Wanted::Read {
            campaign,
            file,
            find,
        });
    }

    /// The open draft waits from now on: a load starts only without one.
    fn want(&mut self, wanted: Wanted) {
        self.leave_draft();
        self.wanted = Some(wanted);
    }

    pub fn read_file(&mut self, file: EntryFile, campaign: Option<Uuid>) {
        self.want(Wanted::Read {
            campaign,
            file,
            find: None,
        });
    }

    /// The entry that another page asked for is still to come.
    pub fn waits_to_read(&self) -> bool {
        matches!(self.wanted, Some(Wanted::Read { .. }))
    }

    /// An act of the World page moved the file of a campaign note: the reader goes on with it.
    pub fn follow_moved(&mut self, from: Uuid, to: Uuid, path: &str) {
        let open = self.open_note().filter(|note| {
            let own = matches!(note.owner, Owner::Campaign(_));
            own && note.entry.as_ref().is_some_and(|entry| entry.id == from)
        });
        if open.is_none() {
            return;
        }
        self.stale = true;
        let file = EntryFile {
            folder: crate::lookup::Folder::Campaign,
            path: path.to_owned(),
            id: to,
            heading: None,
        };
        self.read_file(file, self.campaign);
    }

    pub fn cancel_lookup(&mut self) {
        if matches!(self.wanted, Some(Wanted::Read { .. })) {
            self.wanted = None;
        }
    }

    pub fn edit_copy(&mut self, id: Uuid, campaign: Option<Uuid>) {
        self.want(Wanted::Edit { campaign, id });
    }

    /// Open the named file, even when this entry also has a page of its own.
    pub fn repair_file_link(&mut self, repair: LibraryRepair) {
        self.want(Wanted::Repair(RepairTarget::File(repair)));
        self.stale = true;
    }

    pub fn repair_campaign(&mut self, campaign: Uuid, path: String) {
        self.missing_link = None;
        let file = (OwnerKey::Campaign(campaign), path);
        self.want(Wanted::Repair(RepairTarget::Campaign(file)));
        self.stale = true;
    }

    fn repair_at(&self, repair: &LibraryRepair) -> Option<usize> {
        let (owner, file) = self.file_id(&repair.path)?;
        let at = self.file_at(owner, &file)?;
        if let Some(link) = &repair.link
            && self.note(at)?.entry.as_ref()?.id != link.owner
        {
            return None;
        }
        Some(at)
    }

    fn open_wanted(&mut self, campaign: Option<Uuid>) {
        let Some(loaded) = &self.loaded else { return };
        let dirty = self.dirty();
        match self.wanted {
            Some(Wanted::Repair(_)) if dirty => return,
            Some(Wanted::Draft(_)) => return,
            _ => {}
        }
        match self.wanted.take() {
            None | Some(Wanted::Draft(_)) => {}
            Some(Wanted::Read {
                campaign: asked, ..
            }) if dirty || asked != campaign => {}
            Some(Wanted::Read { file, find, .. }) => {
                let Some(at) = self.entry_at(&file) else {
                    return self.acts.refuse(not_there(&file));
                };
                let note = &loaded.notes[at];
                let same = |body: &SharedText| {
                    note.entry.as_ref().is_some_and(|entry| entry.body == *body)
                };
                let target = find
                    .filter(|(body, _)| same(body))
                    .map(|(_, found)| LookupTarget::Match(found))
                    .or_else(|| {
                        file.heading
                            .map(|words| LookupTarget::Heading(file.id, words))
                    });
                self.lookup_target = target.map(|target| (note.file(), target));
                self.open_beside_search(at);
            }
            Some(Wanted::Edit {
                campaign: asked, ..
            }) if asked != campaign => {}
            Some(Wanted::Edit { .. }) if dirty => self.acts.refuse(CHANGED_FILE_FIRST),
            Some(Wanted::Edit { id, .. }) => match loaded.only_entry(id) {
                Some(at) => self.open_to_edit(at),
                None => self.acts.refuse(format!(
                    "Library cannot find the note. {}, then check its file.",
                    crate::design::RELOAD
                )),
            },
            Some(Wanted::Repair(target)) => {
                let at = match target {
                    RepairTarget::File(repair) => {
                        let Some(at) = self.repair_at(&repair) else {
                            return self.acts.refuse(format!(
                                "Splat cannot find the same entry in {}. Check the file and press F5.",
                                repair.path.display()
                            ));
                        };
                        self.missing_link = repair.link.map(|link| MissingLink {
                            file: loaded.notes[at].file(),
                            link,
                            line: Memo::new(),
                        });
                        at
                    }
                    RepairTarget::Campaign(file) => match loaded.campaign_to_repair(&file) {
                        Some(at) if self.load_error.is_none() => at,
                        _ => return self.acts.refuse(format!(
                            "Splat cannot confirm that {} is the campaign file. Check Campaign → Packages again.",
                            file.1
                        )),
                    },
                };
                let note = &loaded.notes[at];
                self.view.scope = match &note.owner {
                    Owner::Package(package) if note.is_manifest() => Scope::Package(package.id),
                    _ => Scope::All,
                };
                self.open_entry(at);
                self.set_source(true);
                if let Some(line) = self.problem_line() {
                    self.focus_line(line);
                }
            }
        }
    }

    pub fn passage(&self, file: &FileId) -> Visit {
        self.visits.resume(self.campaign, file.clone())
    }

    pub fn jump(&mut self, file: &FileId, heading: Option<&str>) -> Visit {
        self.visits.jump(self.campaign, file.clone(), |id| Visit {
            id,
            heading: heading.map(Arc::from),
        })
    }

    pub fn place(&self) -> Option<Place> {
        let note = self.open_note()?;
        let file = note.file();
        Some(Place {
            passage: self.passage(&file),
            file,
            id: note.entry.as_ref().map(|entry| entry.id),
            view: self.view.clone(),
            sort: self.kind_sort(),
            preview: self.opened_by == OpenedBy::Preview,
            list: self.list_place,
            recent: Arc::clone(&self.recent_shown.1),
        })
    }

    /// The file of a place, unless another entry stands in it now.
    fn place_at(&self, place: &Place) -> Option<usize> {
        let at = self.file_at(place.file.0, &place.file.1)?;
        let now = self.note(at)?.entry.as_ref().map(|entry| entry.id);
        now.zip(place.id)
            .is_none_or(|(now, then)| now == then)
            .then_some(at)
    }

    fn placed(&self, place: &Place) -> Option<&Note> {
        self.note(self.place_at(place)?)
    }

    pub fn place_name(&self, place: &Place) -> Option<&str> {
        self.placed(place).map(Note::name)
    }

    pub fn place_source(&self, place: &Place) -> Option<String> {
        let source = self.placed(place)?.owner.source();
        let source = match place.file.1.rsplit_once('/') {
            Some((folder, _)) => format!("{source} · {folder}"),
            None => source.to_owned(),
        };
        Some(match &place.passage.heading {
            Some(heading) => format!("{heading} · {source}"),
            None => source,
        })
    }

    pub fn has_place(&self, place: &Place) -> bool {
        self.loaded.is_none() || self.placed(place).is_some()
    }

    /// The page shows what it was asked to show.
    pub fn settled(&self) -> bool {
        let listed =
            || self.open_note().is_none_or(Note::is_manifest) || self.selected_row().is_some();
        self.loaded.is_some()
            && !matches!(self.reveal, Some(Reveal::Place(_)))
            && (!self.search.busy() || listed())
    }

    pub fn shows(&self, place: &Place) -> bool {
        self.settled()
            && self.passage(&place.file) == place.passage
            && self.view == place.view
            && self.kind_sort() == place.sort
            && (self.opened_by == OpenedBy::Preview) == place.preview
            && self.list_place == place.list
            && self.recent_shown.1 == place.recent
            && self
                .open_note()
                .is_some_and(|note| note.file() == place.file)
    }

    /// A kept place, with the search and the order that the page has now. A search that stays shows
    /// its first hit itself.
    pub fn arriving(&self, kept: &Place) -> Option<Place> {
        if kept.preview && self.view.searching() {
            return None;
        }
        let mut place = kept.clone();
        // Within this window the file still has its last visit in this campaign.
        place.passage = self.passage(&kept.file);
        place.view = View {
            scope: kept.view.scope,
            section: kept.view.section,
            ..self.view.clone()
        };
        let sort = self.sorts.get(&place.view.section);
        place.sort = sort.copied().unwrap_or_default();
        place.recent = self.recent.as_slice().into();
        Some(place)
    }

    pub fn open_place(&mut self, place: &Place) -> bool {
        let Some(at) = self.place_at(place) else {
            return false;
        };
        // A jump inside a draft changes the visit without closing or reloading the file.
        if self.open != Some(at) || !self.dirty() {
            if !self.leave_draft() {
                self.peek_at(at);
                return false;
            }
            self.form = Form::Closed;
            self.show(at, OpenedBy::Link);
        } else if self.passage(&place.file) == place.passage {
            return false;
        }
        self.visits
            .restore(self.campaign, place.file.clone(), place.passage.clone());
        self.view = place.view.clone();
        self.sorts.insert(self.view.section, place.sort);
        if self.recent_shown.1 != place.recent {
            self.found = None;
        }
        self.recent_shown = (Some(self.query()), Arc::clone(&place.recent));
        self.list_place = None;
        self.reveal = Some(Reveal::Place(place.list));
        true
    }
}
