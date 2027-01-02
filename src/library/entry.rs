//! The open entry: its draft, its file on disk, and the acts on it.
use super::*;
use crate::content_workspace::{
    Catalogue, CopyPlan, CopySource, ManifestRepair, NewIdentities, RepairKey, note_id,
};
use crate::link_rename::{
    LinkEdits, Linking, OwnWords, Place, PlannedEdits, Renames, Shows, by_name, kept_links,
};
use splat::content::links::RelativePath;
use splat_campaign::file_batch::{FileAct, NoteDeletion, Print};
use splat_content_ui::requests::Ask;
use std::{
    collections::{BTreeMap, HashSet},
    rc::Rc,
};

pub const OPEN_NEEDS_ONE_FILE: &str =
    "Another file has this entry’s id. Make one of them a separate entry first.";
const LINKS_NOT_CHANGED: &str = "No links were changed. This entry changed on disk since it was renamed. Choose Reload from disk in Settings, then rename it again.";
const SEVERAL_FILES: &str = "Several files have this entry’s ID. Choose one in Library.";

/// What goes on when the file under the draft is found, or is in no folder.
#[derive(Clone, Copy, PartialEq)]
pub enum Then {
    Ask,
    /// A Save: with no file, the DM chooses.
    Save,
    /// The DM chose to write the file again.
    SaveAgain,
}

/// The editor keeps the identity it checked even if a copy disappears.
#[derive(Default)]
pub(super) enum DraftOrigin {
    #[default]
    Catalogue,
    Checked(Option<MoveId>),
}

/// After an explicit Save, Discard or Reload a new draft can use the first
/// fresh read of its file. Other drafts keep every copy they have seen.
#[derive(Clone, Copy)]
pub(super) enum NextEdit {
    Refreshing(Option<MoveId>),
    Checked(Option<MoveId>),
}

impl NextEdit {
    pub(super) fn move_id(self) -> Option<MoveId> {
        match self {
            Self::Refreshing(id) | Self::Checked(id) => id,
        }
    }
}

fn draft_id(note: &Note) -> Option<Uuid> {
    note.entry
        .as_ref()
        .map(|entry| entry.id)
        .or_else(|| note_id(&note.text))
}

/// Each campaign or package may have its own copy of a rule.
/// A draft follows an ID across sources only if it had no other copy.
#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub(super) enum MoveId {
    Unique(Uuid),
    InSource {
        // The draft's file key identifies the source. Keep the saved spelling.
        #[serde(rename = "campaign_entry")]
        id: Uuid,
    },
}

/// The distinct paths in each source. A recovered draft and its moved
/// file can have two rows for the same path.
type Paths<'a> = HashMap<OwnerKey, HashSet<&'a str>>;

/// Group the files for an ID once, even if several copies have drafts.
pub(super) struct DraftScan<'a> {
    loaded: &'a Loaded,
    paths: HashMap<Uuid, Paths<'a>>,
}

impl<'a> DraftScan<'a> {
    pub(super) fn new(loaded: &'a Loaded) -> Self {
        Self {
            loaded,
            paths: HashMap::new(),
        }
    }

    fn paths(&mut self, id: Uuid) -> &Paths<'a> {
        self.paths.entry(id).or_insert_with(|| {
            let mut paths = Paths::new();
            for at in self.loaded.files_with_id(id) {
                let note = &self.loaded.notes[at];
                paths
                    .entry(note.owner.key())
                    .or_default()
                    .insert(&note.path);
            }
            paths
        })
    }
}

impl MoveId {
    pub(super) fn unique(self) -> Option<Uuid> {
        match self {
            Self::Unique(id) => Some(id),
            Self::InSource { .. } => None,
        }
    }

    pub(super) fn checked(self, scan: &mut DraftScan<'_>, owner: OwnerKey) -> Option<Self> {
        let id = match self {
            Self::Unique(id) | Self::InSource { id } => id,
        };
        let paths = scan.paths(id);
        if paths.get(&owner).is_some_and(|files| files.len() > 1) {
            None
        } else if paths.len() > 1 || paths.values().any(|files| files.len() > 1) {
            Some(Self::InSource { id })
        } else {
            Some(self)
        }
    }
}

/// Editing can end a write error. Only another file check can clear a change of owner.
pub(super) enum DraftCheck {
    /// The draft and its menu stay in place during a search for a move.
    Owner(String, Option<Then>),
    /// The DM went back to the editor to correct this draft. A background
    /// check can look for a move without taking the editor away.
    Resumed(DiskChange, Option<Then>),
    Write(Revision, String, bool),
}

pub(super) type Disk = Result<Option<DiskChange>, String>;

/// What happened to the file under the draft.
#[derive(Clone, PartialEq)]
pub enum DiskChange {
    /// The next load says where the file is.
    Looking(Then),
    Missing,
    Unreadable(FileFault),
    Changed(Arc<str>),
    Moved {
        owner: Owner,
        path: String,
        text: Arc<str>,
    },
}

impl DiskChange {
    pub(super) fn at_path(text: Option<String>) -> Self {
        text.map_or(Self::Missing, |text| Self::Changed(text.into()))
    }

    /// A file that no load lists can be there without an entry in it.
    pub(super) fn in_place(file: CheckedFile<'_>) -> Self {
        file.read().map_or_else(Self::Unreadable, Self::at_path)
    }

    /// The buttons: the one that keeps the draft, and the one that loses it.
    pub fn choices(&self) -> Option<(String, &'static str)> {
        let keep = match self {
            Self::Looking(_) => return None,
            Self::Unreadable(_) => "Try again".to_owned(),
            Self::Moved { path, .. } => format!("Save my draft to {path}"),
            Self::Changed(_) => design::OVERWRITE_DRAFT.to_owned(),
            Self::Missing => "Save my draft again".to_owned(),
        };
        let lose = match self {
            Self::Missing => "Close entry and lose draft",
            _ => design::RELOAD_DRAFT,
        };
        Some((keep, lose))
    }

    pub fn text(&self) -> Option<&Arc<str>> {
        match self {
            Self::Moved { text, .. } | Self::Changed(text) => Some(text),
            _ => None,
        }
    }
}

/// The warning about a line, the words for its button, and the number if the stat block takes one.
pub type Correction = (String, String, Option<creature::PrintedVital>);

fn corrections(entry: &Entry) -> Vec<Correction> {
    let vitals = creature::vital_checks(entry).into_iter();
    let vitals = vitals.map(|(vital, words)| (words, vital.2.to_string(), Some(vital)));
    let heading = presentation::heading_differs(entry).filter(|(_, place)| place.is_some());
    let heading = heading.map(|(words, _)| (words, entry.name.clone(), None));
    vitals.chain(heading).collect()
}

const ITEM_OR_CONTAINER: &str = "This item has contents, and splat_kind is missing in the properties. Type splat_kind: container when it holds them. Else type splat_kind: item.";

/// The draft as the reader reads it.
pub struct Parsed {
    pub revision: Revision,
    corrections: Vec<Correction>,
    pub entry: Result<Entry, String>,
    pub reading: Option<content::Reading>,
    /// What a creature does not have yet.
    pub gaps: Vec<&'static str>,
    /// The values of the form, if the entry has one.
    pub fields: Vec<content::form::Field>,
    lost: Lost,
}

pub(super) const ARMOR_CLASS: &str = "Armor Class";
const ACTIONS: &str = "actions";

fn actions(text: &str) -> Option<std::ops::Range<usize>> {
    let document = content::layout::Document::new(text);
    document.section(ACTIONS).map(|section| section.range())
}

fn gaps(entry: &Entry) -> Vec<&'static str> {
    let vitals = super::creature::empty_vitals(entry).map(|label| match label {
        "ARMOR CLASS" => ARMOR_CLASS,
        _ => "Hit Points",
    });
    let empty = actions(&entry.body).is_some_and(|range| entry.body[range].trim().is_empty());
    vitals.chain(empty.then_some(ACTIONS)).collect()
}

/// Where the DM writes what is missing: in the row of the stat table, or under `## Actions`.
fn gap_place(text: &str, gap: &str) -> Option<usize> {
    if gap == ACTIONS {
        return actions(text).map(|range| range.start);
    }
    let short = if gap == ARMOR_CLASS { "AC" } else { "HP" };
    let in_line = |line: &str| {
        let (label, value) = line.strip_prefix('|')?.split_once('|')?;
        let mut names = [gap, short].into_iter();
        let named = names.any(|name| content::layout::same_label(label, name));
        named.then_some(label.len() + 2 + usize::from(value.starts_with(' ')))
    };
    let mut start = 0;
    text.split_inclusive('\n').find_map(|line| {
        let at = in_line(line).map(|at| start + at);
        start += line.len();
        at
    })
}

impl Parsed {
    fn new(path: &str, text: &str, revision: Revision) -> Self {
        let entry = Entry::parse(path, text);
        let read = entry.as_ref().ok();
        let creature = read.filter(|entry| entry.kind == "creature");
        Self {
            revision,
            corrections: read.map(corrections).unwrap_or_default(),
            reading: read.and_then(|entry| entry.reading().ok().flatten()),
            gaps: creature.map(gaps).unwrap_or_default(),
            fields: content::form::fields(text),
            lost: match entry.is_err() {
                true => lost_lines(path, text),
                false => Lost::Nothing,
            },
            entry,
        }
    }
}

/// The first line of a note's words, after its properties and its title.
fn body_start(text: &str) -> usize {
    let (front, body) = splat_content::split_note(text).unwrap_or_default();
    let mut at = front.len();
    let mut title = false;
    for line in body.split_inclusive('\n') {
        if !line.trim().is_empty() && (title || !line.starts_with("# ")) {
            break;
        }
        title |= line.starts_with("# ");
        at += line.len();
    }
    at
}

fn chosen_count(count: index::PackageCount, whole: bool) -> String {
    if whole {
        return "Whole package".into();
    }
    let chosen = design::chosen_count(count.chosen, count.total, "entries");
    match count.needed {
        0 => chosen,
        needed => {
            let needed = design::count(needed, "entry", "entries");
            format!("{chosen} · {needed} required")
        }
    }
}

/// What the notes that used a lost entry have now.
fn left_words(mut words: String, users: &EntryUsers) -> String {
    let need = match users.requires.len() {
        1 => " now needs a missing entry.",
        _ => " now need a missing entry.",
    };
    for (names, before, after) in [
        (&users.requires, "", need),
        (&users.links, "Links to it in ", " now lead nowhere."),
        (&users.copies, "Copies of it stay: ", "."),
        (
            &users.unread,
            "Splat could not read ",
            ", so it may use this entry too.",
        ),
    ] {
        if !names.is_empty() {
            words.push_str(&format!(" {before}{}{after}", name_list(names)));
        }
    }
    words
}

/// A saved entry with a new name, and the links that still have its old one.
struct Renamed {
    path: PathBuf,
    file: FileId,
    saved: String,
    old: String,
    new: String,
}

/// `act` with the links that follow the new name of an entry: the target of a link by its name, and
/// the words of a link by its name, its file, its id or its key where they are the old name. With
/// another note of the name, a link by the name alone stays. `links`: the package or the campaign with
/// the links. In that of the entry, a path from the folder of a note can lead to it.
fn renaming(
    loaded: &Loaded,
    at: usize,
    links: OwnerKey,
    [old, new]: [&str; 2],
    act: impl FnOnce(Renames<'_>),
) {
    let note = &loaded.notes[at];
    let sole = loaded.also_named(at, old, new).is_none();
    let [by_file, by_id, by_key] = loaded.exact_links(at);
    let file = note.path.trim_end_matches(".md");
    // At the top of the folder, a path is a name, which another note can have too.
    let own_name = || sole && loaded.also_named(at, file, file).is_none();
    let by_file = by_file && (file.contains('/') || own_name());
    let id = note.entry.as_ref().map(|entry| entry.id);
    let key = note.entry.as_ref().and_then(|entry| entry.key.as_deref());
    let named = by_name(old, new);
    let beside = links == note.owner.key();
    // The file at the path from the folder of the link is first, as when the DM follows it.
    let by_path = |from: &str, link: Option<RelativePath>| {
        let Some(link) = link else { return false };
        let top = !link.only_placed() && content::links::same_name(&link.path, file);
        let folder = from.rsplit_once('/').map_or("", |(folder, _)| folder);
        let own = |path: &String| beside && content::links::same_name(path, file);
        let there = |path: &String| loaded.file(links, &format!("{path}.md")).is_some();
        let placed = link.placed(folder).filter(|path| own(path) || there(path));
        placed.map_or(top && (beside || by_file), |path| own(&path))
    };
    let link = |place: Place<'_>, name: &str| {
        let new = if sole { named(place, name)? } else { None };
        let own = || {
            by_file && content::links::same_name(name.trim_end_matches(".md"), file)
                || by_id && Uuid::parse_str(name.trim()).is_ok_and(|name| Some(name) == id)
                || by_path(place.path, RelativePath::wiki(name))
        };
        Ok(new.or_else(|| own().then(|| name.to_owned())))
    };
    let markdown = |from: &str, to: &str, _: bool| {
        let to_key = to.strip_prefix("splat:");
        let own = by_key && to_key.is_some_and(|to| Some(to) == key)
            || by_path(from, RelativePath::of(to));
        Ok(own.then(|| to.to_owned()))
    };
    let own = &OwnWords::new();
    act(Renames {
        link: &link,
        markdown: Some(&markdown),
        // These characters end the words of a link.
        shows: match new.contains(['[', ']', '|', '\\']) {
            true => Shows::Same,
            false => Shows::Name { old, new, own },
        },
    });
}

/// The edits of the notes with links to an entry that got another name.
fn link_plan(loaded: &Loaded, at: usize, names: [&str; 2]) -> PlannedEdits {
    let mut owners = BTreeMap::<OwnerKey, Vec<_>>::new();
    for user in loaded.linking(at, names[0]) {
        owners.entry(user.owner.key()).or_default().push(user);
    }
    let mut edits = PlannedEdits::default();
    for (links, users) in owners {
        let files = users.into_iter().filter_map(|user| {
            Some(Linking {
                root: user.owner.root()?.to_owned(),
                path: user.path.clone(),
                text: user.text.to_string(),
            })
        });
        let plan = |renames: Renames<'_>| edits.plan(files.collect(), renames);
        renaming(loaded, at, links, names, plan);
    }
    edits
}

/// The source and the filename behind one repair in the open package entry.
pub(super) struct CampaignLink {
    source: EntryFile,
    place: String,
    stem: Result<String, String>,
    words: String,
    label: String,
}

impl CampaignLink {
    fn shown(&self) -> (Uuid, String, String) {
        (self.source.id, self.words.clone(), self.label.clone())
    }
}

/// The results of an act on a file, and of an act on its draft only.
pub(super) fn file_object(path: &Path) -> String {
    path.display().to_string()
}

pub(super) fn draft_object(path: &Path) -> String {
    format!("draft {}", path.display())
}

fn links_object(path: &Path) -> String {
    format!("links {}", path.display())
}

/// A result can outlive the entry. Capture its source before the list changes.
fn history_source(loaded: &Loaded, note: &Note) -> String {
    let owners = loaded
        .owners
        .iter()
        .filter_map(|owner| Some((owner, owner.root()?)));
    let named = owners.clone().map(|(owner, root)| (owner.source(), root));
    let mut labels = owners.zip(crate::campaigns::folder_labels(named));
    labels
        .find(|((owner, _), _)| owner.key() == note.owner.key())
        .map_or_else(|| note.owner.source().to_owned(), |(_, label)| label)
}

impl Library {
    pub fn parsed(&self) -> Option<Arc<Parsed>> {
        let note = self.open_note()?;
        let revision = self.draft.revision();
        let mut kept = self.parsed.borrow_mut();
        if kept.as_ref().is_none_or(|(seen, _)| *seen != revision) {
            let parsed = Parsed::new(&note.path, &self.draft, revision);
            *kept = Some((revision, Arc::new(parsed)));
        }
        kept.as_ref().map(|(_, parsed)| Arc::clone(parsed))
    }

    fn refusal(&self) -> Option<String> {
        if let Some(label) = self.fields.refused.keys().next() {
            return Some(format!(
                "A table cannot hold the words in “{label}”. Change them to save."
            ));
        }
        let parsed = self.parsed()?;
        self.loaded
            .as_ref()?
            .draft_refusal(self.open?, &parsed.entry)
    }

    /// Why the draft cannot be saved.
    fn wrong(&self) -> Option<String> {
        let refusal = self.refusal()?;
        Some(self.draft_problem().unwrap_or(refusal))
    }

    /// Why the draft does not parse, in the words of the editor that shows it.
    fn draft_problem(&self) -> Option<String> {
        if self.mode() == Mode::Form {
            let parsed = self.parsed()?;
            let mut fields = parsed.fields.iter();
            if fields
                .any(|field| field.label == content::form::NAME && field.value.trim().is_empty())
            {
                return Some(super::forms::NO_NAME.into());
            }
        }
        if self.parsed()?.lost == Lost::Kind {
            return Some(ITEM_OR_CONTAINER.into());
        }
        self.open_note()?.repair_problem(&self.draft).0
    }

    pub fn save_state(&self) -> design::Save<'_> {
        let changed = self.dirty();
        design::Save {
            changed,
            wrong: self.wrong().filter(|_| changed).map(Into::into),
            waits: None,
            conflict: self.disk.is_some(),
            failed: self.failure().is_some(),
            saved: self.just_saved && !changed,
            repair: None,
        }
    }

    /// Why the file check or last save of this draft failed.
    pub fn failure(&self) -> Option<&str> {
        match self.draft_check.as_ref()? {
            DraftCheck::Resumed(..) => None,
            DraftCheck::Owner(why, _) => Some(why),
            DraftCheck::Write(at, why, _) => (*at == self.draft.revision()).then_some(why),
        }
    }

    /// A known change of owner also stops external links to the open file.
    pub fn owner_refused(&self) -> bool {
        matches!(self.draft_check, Some(DraftCheck::Owner(..)))
    }

    fn read_only(&self) -> bool {
        matches!(self.draft_check, Some(DraftCheck::Write(at, _, true)) if at == self.draft.revision())
    }

    pub fn editable(&self) -> bool {
        self.open_note()
            .is_some_and(|note| note.owner.editable() && !note.occupied_manifest())
    }

    pub fn can_save_and_close(&self) -> bool {
        self.save_state().can_save()
    }

    pub fn save_for_close(&mut self) -> bool {
        self.save();
        !self.dirty()
    }

    pub fn set_source(&mut self, source: bool) {
        if self.source == source || self.open_note().is_none_or(|note| note.fault.is_some()) {
            return;
        }
        self.use_reader();
        self.dismiss_links();
        self.acts.changed("scope");
        match source {
            true => self.show_source(),
            false => {
                (self.source, self.focus) = (false, None);
                self.fields.leave_line();
            }
        }
    }

    /// Open the entry in the editor.
    pub fn edit(&mut self, at: usize) {
        if self.open != Some(at) {
            self.press(at);
        }
        self.form = Form::Closed;
        match self.source {
            true => self.focus = Some(Focus::Kept),
            false => self.set_source(true),
        }
    }

    /// Edit the entry with the keyboard in its name.
    pub fn edit_name(&mut self, at: usize) {
        self.edit(at);
        if self.mode() == Mode::Form {
            self.focus = Some(Focus::Gap(content::form::NAME));
            return;
        }
        let mut lines = self.draft.as_str().lines();
        if let Some(line) = lines.position(|line| line.starts_with("splat_name:")) {
            self.focus_line(line + 1);
        }
    }

    /// Show the entry in an editor. The editor has the keyboard, at the line to repair if there is one.
    pub(super) fn show_source(&mut self) {
        let broken = self.open_note().is_some_and(|note| note.error.is_some());
        let line = self.problem_line().filter(|_| broken);
        self.source = true;
        self.keep_markdown();
        self.focus = Some(line.map_or(Focus::Kept, Focus::Line));
    }

    /// Go on with the draft that waits.
    pub fn refocus_draft(&mut self) {
        if self.dirty() {
            self.form = Form::Closed;
            self.set_source(true);
            self.focus = Some(Focus::Kept);
        }
    }

    pub fn edit_line(&mut self, line: usize) {
        if self.disk.is_none() && self.editable() {
            self.set_source(true);
            self.focus_line(line);
        }
    }

    /// Open the editor at the first gap of the creature.
    pub fn edit_gap(&mut self) {
        let gap = self
            .parsed()
            .and_then(|parsed| parsed.gaps.first().copied());
        if let Some(gap) = gap.filter(|_| self.disk.is_none() && self.editable()) {
            self.set_source(true);
            self.focus = Some(Focus::Gap(gap));
        }
    }

    /// Where the caret goes, if it does not stay.
    pub fn caret(&self, focus: Focus) -> Option<usize> {
        let text = self.draft.as_str();
        match focus {
            Focus::Kept => None,
            Focus::Body => Some(body_start(text)),
            Focus::Line(line) => {
                let before = text.split_inclusive('\n').take(line.saturating_sub(1));
                Some(before.map(str::len).sum())
            }
            Focus::Gap(gap) => Some(gap_place(text, gap).unwrap_or_else(|| body_start(text))),
        }
    }

    pub fn edit_draft(&mut self, words: &str) {
        if self.draft.as_str() != words {
            self.draft.replace(words);
            if let Some(file) = self.open_file() {
                self.acts.changed(draft_object(&file));
            }
        }
    }

    pub(super) fn draft_name(&self, note: &Note) -> String {
        if let Some(loaded) = &self.loaded
            && loaded.has_editable_namesake(note)
        {
            let source = history_source(loaded, note);
            return format!("{} · {source}/{}", note.name(), note.path);
        }
        note.name().to_owned()
    }

    /// An Undo that puts a draft back over its file as it is now.
    fn undo_loss(&mut self, words: String, label: String) {
        let (Some(source), Some(file)) = (self.unsaved_source(), self.open_file()) else {
            return;
        };
        let source = Rc::new(RefCell::new(source));
        self.discarded_drafts.retain(|old| old.strong_count() > 0);
        self.discarded_drafts.push(Rc::downgrade(&source));
        self.did(
            draft_object(&file),
            Vec::new(),
            words,
            label,
            move |library, _| {
                library
                    .restore_source(source.borrow().clone())
                    .ok_or_else(|| "Splat cannot find where this entry was.".into())
            },
        );
    }

    pub fn discard(&mut self) {
        let Some(note) = self.open_note().filter(|_| self.dirty()) else {
            return;
        };
        let (name, text) = (self.draft_name(note), note.text.to_string());
        let (file, id) = (note.file(), draft_id(note));
        self.undo_loss(
            design::discarded_draft(&name),
            format!("Undo discard of {name}"),
        );
        self.end_draft(file, id);
        self.start_draft(text);
        self.just_saved = false;
    }

    /// An inaccessible path leaves an ordinary draft. The DM can still work
    /// on another entry and try this one again when its folder is back.
    pub(super) fn set_disk(&mut self, disk: Disk) {
        match disk {
            Ok(change) => {
                if let Some(DraftCheck::Resumed(seen, pending)) = &mut self.draft_check
                    && change.as_ref() == Some(seen)
                {
                    *pending = None;
                    return;
                }
                self.draft_check
                    .take_if(|check| !matches!(check, DraftCheck::Write(..)));
                self.disk = change;
            }
            Err(why) => {
                self.stale = true;
                self.disk = None;
                self.draft_check = Some(DraftCheck::Owner(why, None));
            }
        }
    }

    pub(super) fn looking(&self) -> Option<Then> {
        match (&self.disk, &self.draft_check) {
            (Some(DiskChange::Looking(then)), _) => Some(*then),
            (None, Some(DraftCheck::Owner(_, then) | DraftCheck::Resumed(_, then))) => *then,
            _ => None,
        }
    }

    /// The list can still show an earlier name of a file that moved.
    pub(super) fn move_id(&self) -> Option<MoveId> {
        self.origin()?.move_id()
    }

    fn origin(&self) -> Option<NextEdit> {
        if let DraftOrigin::Checked(id) = self.draft_origin {
            return Some(NextEdit::Checked(id));
        }
        self.catalogue_origin(self.open?)
    }

    pub(super) fn catalogue_origin(&self, at: usize) -> Option<NextEdit> {
        let loaded = self.loaded.as_ref()?;
        let note = &loaded.notes[at];
        let id = draft_id(note)?;
        if let Some(edit) = self.next_edits.get(&(note.file(), id)) {
            return Some(*edit);
        }
        let checked = MoveId::Unique(id).checked(&mut DraftScan::new(loaded), note.owner.key());
        Some(NextEdit::Checked(checked))
    }

    /// Save, Discard and Reload end a draft. The next edit starts from the
    /// last reliable read, even if the DM visits another entry meanwhile.
    fn end_draft(&mut self, file: FileId, id: Option<Uuid>) {
        if let Some(id) = id {
            let key = (file, id);
            if self.current_catalogue(LOADING).is_err()
                && self.open_note().and_then(draft_id) == Some(id)
            {
                let checked = self
                    .next_edits
                    .get(&key)
                    .copied()
                    .map(NextEdit::move_id)
                    .unwrap_or_else(|| self.move_id());
                self.next_edits.insert(key, NextEdit::Refreshing(checked));
            } else {
                // A fresh list or a repaired ID starts a new check.
                self.next_edits.remove(&key);
            }
        }
        self.draft_origin = DraftOrigin::Catalogue;
    }

    /// With no file at the original path, follow_file must first resolve
    /// the move. A restored draft can only gain restrictions.
    fn observe_open_draft(&mut self, scan: &mut DraftScan<'_>) {
        if let Some(note) = self.open_note()
            && let Some(origin) = self.origin()
            && let Some(at) = scan.loaded.file(note.owner.key(), &note.path)
        {
            let before = origin.move_id();
            let id = if matches!(origin, NextEdit::Refreshing(_))
                && let Some(id) = draft_id(note)
                && draft_id(&scan.loaded.notes[at]) == Some(id)
            {
                Some(MoveId::Unique(id))
            } else {
                before
            };
            let checked = id.and_then(|id| id.checked(scan, note.owner.key()));
            self.draft_origin = DraftOrigin::Checked(checked);
            if checked != before {
                self.checkpoint = None;
            }
        }
    }

    /// Typing can keep the old list on screen. Check the active draft
    /// before updating future edits, including rows the DM has yet to open.
    pub(super) fn observe_draft_files(&mut self, scan: &mut DraftScan<'_>) {
        if !self.dirty() {
            return;
        }
        self.observe_open_draft(scan);
        let Some(shown) = &self.loaded else { return };
        let copies = shown.possible_copies().chain(scan.loaded.possible_copies());
        let previous = self.next_edits.keys().map(|(_, id)| *id);
        let ids: HashSet<_> = copies.filter_map(draft_id).chain(previous).collect();
        let mut old = DraftScan::new(shown);
        for id in ids {
            for at in shown.files_with_id(id) {
                let note = &shown.notes[at];
                let owner = note.owner.key();
                let here = scan.paths(id).get(&owner);
                if !here.is_some_and(|paths| paths.contains(note.path.as_str())) {
                    continue;
                }
                let checked = MoveId::Unique(id).checked(scan, owner);
                let key = (note.file(), id);
                if checked == MoveId::Unique(id).checked(&mut old, owner) {
                    self.next_edits.remove(&key);
                } else {
                    self.next_edits.insert(key, NextEdit::Checked(checked));
                }
            }
        }
    }

    fn can_follow(&self, note: &Note) -> bool {
        // A file with no ID can return at its path.
        self.move_id().is_some() || draft_id(note).is_none()
    }

    /// The new load says where the file of the draft is now.
    pub(super) fn follow_file(&mut self, new: &Loaded) {
        let Some(then) = self.looking() else { return };
        self.disk = None;
        if let Some(DraftCheck::Owner(_, pending) | DraftCheck::Resumed(_, pending)) =
            &mut self.draft_check
        {
            *pending = None;
        }
        self.stale = true;
        let (Some(at), Some(note)) = (self.open, self.open_note().cloned()) else {
            return;
        };
        let id = match &note.owner {
            Owner::Package(module) if note.manifest_gone() => Some(module.id),
            _ => note_id(&note.text),
        };
        let here = new.file(note.owner.key(), &note.path);
        let here = here.filter(|&at| !new.notes[at].manifest_gone());
        let moved = || id.map(|id| new.files_with_id(id)).unwrap_or_default();
        let mut files = here.map_or_else(moved, |here| vec![here]);
        files.retain(|&at| !new.notes[at].manifest_gone());
        let refusal = match &note.owner {
            Owner::Campaign(_) => note.owner.checked_file(&note.path).err(),
            _ => None,
        };
        let origin = self.move_id();
        if refusal.is_some() || matches!(origin, Some(MoveId::InSource { .. })) {
            files.retain(|&at| new.notes[at].owner.key() == note.owner.key());
        }
        if files.len() != 1
            && let Some(why) = refusal
        {
            return self.set_disk(Err(why));
        }
        match files[..] {
            [] if then == Then::SaveAgain || then == Then::Save && note.manifest_gone() => {
                self.write(true);
            }
            [] => self.set_disk(
                note.checked_file()
                    .map(|file| Some(DiskChange::in_place(file))),
            ),
            [file] => {
                let Note { owner, path, .. } = new.notes[file].clone();
                // A draft for a missing manifest compares against an arriving
                // file, even when the DM must move that file before saving.
                let check = if note.manifest_gone() && here.is_some() {
                    note.checked_file()
                } else {
                    new.notes[file].checked_file()
                };
                if let Err(why) = check {
                    return self.set_disk(Err(why));
                }
                // The old list can lack a known copy. Carry the check to both
                // the draft and the new row, even if the DM must choose first.
                if here.is_none()
                    && let Some(id) = draft_id(&note)
                {
                    let checked =
                        origin.and_then(|id| id.checked(&mut DraftScan::new(new), owner.key()));
                    self.draft_origin = DraftOrigin::Checked(checked);
                    self.checkpoint = None;
                    self.next_edits.remove(&(note.file(), id));
                    self.next_edits
                        .insert((new.notes[file].file(), id), NextEdit::Checked(checked));
                }
                let text = Arc::from(&*new.notes[file].text);
                if note.manifest_gone() || *text != *note.text {
                    let change = match here {
                        Some(_) => DiskChange::Changed(text),
                        None => DiskChange::Moved { owner, path, text },
                    };
                    return self.set_disk(Ok(Some(change)));
                }
                self.set_disk(Ok(None));
                self.rebase(at, note.over(owner, &path, text));
                if then != Then::Ask {
                    self.save();
                }
            }
            _ => self.acts.refuse(SEVERAL_FILES),
        }
    }

    /// A typed World note also has a Library row, wherever the DM edited it.
    pub fn follow_world(&mut self, campaigns: &Campaigns, saved: &Changed) {
        if *saved == Changed::Nothing {
            return;
        }
        let Some(campaign) = campaigns
            .active_campaign()
            .filter(|c| Some(c.id) == self.campaign)
        else {
            return;
        };
        let root = &campaign.path;
        let Changed::Notes(files) = saved else {
            return self.refresh_destination(root);
        };
        for (owner, path) in files {
            if *owner != OwnerKey::Campaign(campaign.id) {
                continue;
            }
            if self.needs_file_check() {
                return self.refresh_destination(root);
            }
            let Some(at) = self.file_at(*owner, path) else {
                continue;
            };
            let Some(note) = self.saved_world_text(at, root, None) else {
                return self.refresh_destination(root);
            };
            self.rebase(at, note);
        }
    }

    /// An outside edit can change the header. Lookup checked both versions of this file.
    pub fn follow_watched(
        &mut self,
        campaign: &crate::persistence::Campaign,
        edit: &crate::lookup::WorldEdit,
    ) {
        if Some(campaign.id) != self.campaign {
            return;
        }
        let root = &campaign.path;
        if !self.needs_file_check()
            && let Some(at) = self.entry_at(edit.file())
            && let Some(note) = self.saved_world_text(at, root, Some(edit))
        {
            self.rebase(at, note);
        } else {
            self.refresh_destination(root);
        }
    }

    /// The editor reports a save when it loses focus. The file may have changed since.
    fn saved_world_text(
        &self,
        at: usize,
        root: &Path,
        edit: Option<&crate::lookup::WorldEdit>,
    ) -> Option<Note> {
        let note = self.note(at)?;
        let before = note.entry.as_ref()?;
        if self.open == Some(at)
            || note.owner.root() != Some(root)
            || before.kind != "world"
            || self.left.contains_key(&file_object(&root.join(&note.path)))
        {
            return None;
        }
        let text = note.owner.checked_file(&note.path).ok()?.read().ok()??;
        let next = Note::read(note.owner.clone(), &note.path, text);
        let same = match edit {
            Some(edit) => edit.matches(&note.text, &next.text),
            // The body editor keeps the header. For a field change, check the
            // same identity, links and stat block as for a change on disk.
            None => {
                splat_content::split_note(&note.text)?.0 == splat_content::split_note(&next.text)?.0
                    || self.loaded.as_ref()?.duplicates(at).is_empty()
                        && crate::world::same_roster_fields(before, next.entry.as_ref()?)
            }
        };
        same.then_some(next)
    }

    /// Files in `root` changed outside: look at the file of the open draft.
    pub fn refresh_destination(&mut self, root: &Path) {
        self.stale = true;
        let Some(note) = self
            .open_note()
            .filter(|note| self.dirty() && note.owner.root() == Some(root))
        else {
            return;
        };
        let then = self.looking().unwrap_or(Then::Ask);
        let baseline = (!note.manifest_gone()).then_some(note.text.as_str());
        let disk = note.checked_file().map(|file| match file.read() {
            Err(fault) => Some(DiskChange::Unreadable(fault)),
            Ok(text) if text.as_deref() == baseline => None,
            Ok(text) => Some(DiskChange::at_path(text)),
        });
        self.check_move(disk, then);
    }

    /// A sync can move a note, then restore another campaign in its old folder.
    /// Keep the refusal visible while the next load looks for the note by ID.
    fn check_move(&mut self, disk: Disk, then: Then) {
        let Some(note) = self.open_note() else { return };
        let search = match &disk {
            Ok(Some(DiskChange::Missing)) => self.can_follow(note),
            Err(_) => {
                matches!(note.owner, Owner::Campaign(_))
                    && note.entry.is_some()
                    && self.move_id().is_some()
            }
            _ => false,
        };
        if search && let Some(DraftCheck::Resumed(_, pending)) = &mut self.draft_check {
            *pending = Some(then);
            return;
        }
        // A second reader can report the old folder while the DM is
        // comparing a move. Keep Copy my draft in place during that check.
        if search && self.disk.is_some() {
            return self.set_disk(Ok(Some(DiskChange::Looking(then))));
        }
        self.set_disk(disk);
        if search {
            if let Some(DraftCheck::Owner(_, pending)) = &mut self.draft_check {
                *pending = Some(then);
            } else {
                self.disk = Some(DiskChange::Looking(then));
            }
        }
    }

    /// Why nothing can add the entry: its file is not as the Library read it.
    pub fn add_refused(&self, at: usize) -> Option<String> {
        let note = self.note(at)?;
        note.owner.root()?;
        let file = match note.owner.checked_file(&note.path) {
            Ok(file) => file,
            Err(why) => return Some(why),
        };
        let same = file
            .read()
            .is_ok_and(|text| text.as_deref() == Some(note.text.as_str()));
        (!same).then(|| {
            let (name, path) = (note.name(), &note.path);
            format!("Could not add “{name}”. Check {path} and try again, or reload the Library.")
        })
    }

    /// The shortest folder names that distinguish the two locations of a moved file.
    pub fn moved_paths(&self) -> Option<(String, String)> {
        let note = self.open_note()?;
        let DiskChange::Moved { owner, path, .. } = self.disk.as_ref()? else {
            return None;
        };
        let same = note.owner != *owner && note.owner.folder() == owner.folder();
        let location = |owner: &Owner, path: &str| match owner.root() {
            Some(root) if same => root.join(path).display().to_string(),
            Some(_) => format!("{}/{path}", owner.folder()),
            None => format!("{}/{path}", owner.source()),
        };
        Some((location(&note.owner, &note.path), location(owner, path)))
    }

    pub fn disk_words(&self) -> Option<String> {
        let note = self.open_note()?;
        Some(match self.disk.as_ref()? {
            DiskChange::Looking(_) => {
                "This entry’s file is not in its place. Splat is looking for it.".into()
            }
            DiskChange::Unreadable(fault) => format!(
                "{} Your draft is safe here until you choose. {}",
                fault.headline_naming("this file"),
                fault.recovery_with_try_again()
            ),
            DiskChange::Moved { owner, .. } => {
                let (mut from, to) = self.moved_paths()?;
                if owner.source() != note.owner.source() {
                    from = format!("{} · {from}", note.owner.source());
                }
                format!(
                    "This entry moved from {from}. Saving your draft replaces the text in {to}."
                )
            }
            DiskChange::Changed(text) => {
                let name = note.entry.as_ref().map_or("", |entry| entry.name.trim());
                let name = if name.is_empty() { "This entry" } else { name };
                let other = Entry::parse(&note.path, text).ok();
                let own = |other: &Entry| note.entry.as_ref().is_none_or(|own| own.id == other.id);
                match other.filter(|other| !own(other)) {
                    Some(other) => format!(
                        "{} now has another entry, “{}”. Saving your draft replaces it.",
                        note.path, other.name
                    ),
                    None => {
                        format!("{name} changed on disk. Your draft is safe until you choose.")
                    }
                }
            }
            DiskChange::Missing => {
                "This entry’s file was deleted on disk. Your draft is safe until you choose.".into()
            }
        })
    }

    /// A sync can claim the file after the comparison opened. Check before
    /// either choice replaces the draft or the text it started from.
    fn checked_choice(&mut self) -> Option<(usize, Note, DiskChange)> {
        let at = self.open?;
        let note = self.note(at)?;
        let change = self.disk.as_ref()?;
        change.choices()?;
        let checked = match change {
            DiskChange::Moved { owner, path, .. } => owner.checked_file(path),
            _ => note.checked_file(),
        };
        if let Err(why) = checked {
            self.set_disk(Err(why));
            return None;
        }
        Some((at, note.clone(), change.clone()))
    }

    /// An unfinished draft needs its editor before the DM can choose a replacement.
    pub fn edit_before_save(&self) -> Option<&'static str> {
        match self.disk.as_ref()? {
            DiskChange::Looking(_) | DiskChange::Unreadable(_) => return None,
            _ => {}
        }
        self.refusal()?;
        Some(if self.fields.refused.is_empty() {
            "Resume editing leaves the file unchanged. Correct the draft, then save."
        } else {
            "Resume editing leaves the file unchanged. Fix the unfinished fields, then save."
        })
    }

    /// Resume an unfinished draft, or write a complete one over the file as the DM saw it.
    pub fn keep_draft(&mut self) {
        let Some((at, note, change)) = self.checked_choice() else {
            return;
        };
        // The reason that Ctrl+S gave was about this choice.
        self.acts.take_refusal();
        if self.edit_before_save().is_some() {
            // Keep the original baseline. Save must compare again before replacing any words.
            self.disk = None;
            self.draft_check = Some(DraftCheck::Resumed(change, None));
            self.stale = true;
            self.refocus_draft();
            if let Some(parsed) = self.parsed()
                && let Some(field) = parsed
                    .fields
                    .iter()
                    .find(|field| self.fields.refused.contains_key(field.label))
            {
                self.show_as(Mode::Form);
                self.focus = Some(Focus::Gap(field.label));
            }
            return;
        }
        self.disk = None;
        match change {
            DiskChange::Unreadable(_) => {
                if let Some(root) = note.owner.root() {
                    self.refresh_destination(root);
                }
                return;
            }
            DiskChange::Looking(_) => {
                self.disk = Some(change);
                return;
            }
            // A sync can have put the file in another folder.
            DiskChange::Missing => {
                if !self.can_follow(&note) {
                    return self.write(true);
                }
                self.disk = Some(DiskChange::Looking(Then::SaveAgain));
                self.stale = true;
                return;
            }
            DiskChange::Changed(text) => {
                // The file behind this draft can differ from what the catalogue checked.
                self.stale = true;
                self.rebase(at, note.over(note.owner.clone(), &note.path, text));
            }
            DiskChange::Moved { owner, path, text } => {
                self.stale = true;
                self.rebase(at, note.over(owner, &path, text));
            }
        }
        self.write(false);
    }

    /// Take the disk version, or close the entry when its file is gone.
    pub fn lose_draft(&mut self) {
        let Some((at, note, change)) = self.checked_choice() else {
            return;
        };
        let Some(loaded) = &self.loaded else { return };
        let name = self.draft_name(&note);
        let (words, label) = match &change {
            DiskChange::Missing => {
                let words = format!("Closed “{name}” and discarded its draft.");
                let words = left_words(words, &loaded.users_of(at));
                (words, format!("Undo close {name}"))
            }
            _ => (
                design::discarded_draft(&name),
                format!("Undo discard of {name}"),
            ),
        };
        self.undo_loss(words, label);
        self.disk = None;
        self.stale = true;
        let note = match change {
            DiskChange::Missing | DiskChange::Looking(_) => {
                self.open = None;
                self.source = false;
                self.start_draft("");
                return;
            }
            DiskChange::Unreadable(fault) => Note {
                entry: None,
                error: Some(fault.cause().to_owned()),
                fault: Some(fault),
                text: SharedText::default(),
                ..note
            },
            DiskChange::Changed(text) => Note::read(note.owner, &note.path, text),
            DiskChange::Moved { owner, path, text } => Note::read(owner, &path, text),
        };
        self.source &= note.fault.is_none();
        self.end_draft(note.file(), draft_id(&note));
        self.start_draft(note.text.to_string());
        self.rebase(at, note);
    }

    /// The draft goes on over this version of the file.
    pub(super) fn rebase(&mut self, at: usize, note: Note) -> Recheck {
        self.parsed.take();
        let Some(loaded) = &mut self.loaded else {
            return Recheck::LibraryAndCampaign;
        };
        if self.link_choices.is_some() && loaded.notes[at].text != note.text {
            self.link_choices = None;
        }
        let check = loaded.set(at, note);
        self.stale |= check == Recheck::LibraryAndCampaign;
        check
    }

    pub fn save(&mut self) {
        if let Some(disk) = self.disk.as_ref().filter(|disk| disk.choices().is_some()) {
            let compares = disk.text().is_some();
            return self.acts.refuse(match compares {
                true => "Choose one of the two versions first.",
                false => "Choose what to do with your draft first.",
            });
        }
        if self.form == Form::Closed && self.editable() && self.save_state().can_save() {
            self.write(false);
        }
    }

    fn write(&mut self, gone: bool) {
        self.draft_check
            .take_if(|check| matches!(check, DraftCheck::Resumed(..)));
        let (Some(at), Some(loaded)) = (self.open, &self.loaded) else {
            return;
        };
        let note = loaded.notes[at].clone();
        let Some(root) = note.owner.root().map(Path::to_owned) else {
            return;
        };
        let absent =
            note.manifest_gone() || note_path(&root, &note.path).is_ok_and(|path| !path.exists());
        if absent && !gone && self.can_follow(&note) {
            self.disk = Some(DiskChange::Looking(Then::Save));
            self.stale = true;
            return;
        }
        let gone = gone || note.manifest_gone();
        if self.refusal().is_some() {
            return;
        }
        let file = match note.checked_file() {
            Ok(file) => file,
            Err(why) => return self.check_move(Err(why), Then::Save),
        };
        self.set_disk(Ok(None));
        let baseline = (!gone).then_some(note.text.as_str());
        #[allow(clippy::disallowed_methods, reason = "the Library owns this draft")]
        let written =
            splat_content_ui::file_act::save_entry(&root, &note.path, baseline, &self.draft);
        match written {
            Ok((entry, _)) => self.saved(at, &root, &note, entry),
            Err(why) => match file.read() {
                Err(fault) => self.disk = Some(DiskChange::Unreadable(fault)),
                Ok(text) if text.as_deref() != baseline => {
                    self.disk = Some(DiskChange::at_path(text));
                }
                Ok(_) => {
                    let locked = note_path(&root, &note.path)
                        .is_ok_and(|path| ReadOnly::of(&root, &path).is_some());
                    self.draft_check = Some(DraftCheck::Write(self.draft.revision(), why, locked));
                }
            },
        }
    }

    fn saved(&mut self, at: usize, root: &Path, old: &Note, entry: Entry) {
        if let Owner::Campaign(campaign) = &old.owner {
            content::campaign_note_written(root, campaign.id, &old.path);
        }
        let path = root.join(&old.path);
        self.check_linked_hosts(Some(&path));
        self.acts.changed(file_object(&path));
        self.acts.changed(draft_object(&path));
        self.acts.changed(links_object(&path));
        let renamed = old
            .entry
            .as_ref()
            .filter(|before| before.name != entry.name)
            .map(|before| (before.name.clone(), entry.name.clone()));
        let (id, package) = (old.owner.package_id(), entry.kind == "package");
        let text = self.draft.as_str().to_owned();
        self.end_draft(old.file(), Some(entry.id));
        let check = self.rebase(at, Note::from_entry(entry, text, old.owner.clone()));
        self.fields.saved(self.draft.shared());
        // A load that began before this write does not have it.
        self.stale |= self.pending.is_some();
        if package && let (Some(id), Some(note)) = (id, self.note(at)) {
            let name = note.name().to_owned();
            if let Some(loaded) = &mut self.loaded {
                loaded.rename_package(id, &name);
            }
            self.renamed = Some((id, name));
        } else if let Some((old, new)) = renamed {
            self.offer_link_update(&path, old, new);
        }
        self.just_saved = true;
        self.draft_check = None;
        self.missing_link = None;
        self.opened_by = OpenedBy::Link;
        let file = Changed::file(old.owner.key(), &old.path);
        self.record_write(file, check);
    }

    fn offer_link_update(&mut self, path: &Path, old: String, new: String) {
        let (Some(loaded), Some(at)) = (&self.loaded, self.open) else {
            return;
        };
        if link_plan(loaded, at, [&old, &new]).files() == 0 {
            return;
        }
        let renamed = Rc::new(Renamed {
            path: path.to_owned(),
            file: loaded.notes[at].file(),
            saved: self.draft.as_str().to_owned(),
            old: old.clone(),
            new: new.clone(),
        });
        self.say_links(renamed);
    }

    fn say_links(&mut self, renamed: Rc<Renamed>) {
        let Renamed { path, old, new, .. } = &*renamed;
        self.acts.ask(
            links_object(path),
            format!("Change links from “{old}” to “{new}”."),
        );
        self.acts.offer("Update links", move |desk: &mut World| {
            let waiting = load_advice(desk);
            let (library, _) = desk.library();
            if let Err(why) = library.update_links(&renamed, waiting) {
                library.acts.refuse(why);
            }
        });
    }

    /// A failed choice and the offer to update links stay with their entries.
    pub fn shows_act(&self, owner: &str) -> bool {
        if owner.starts_with(FAILED_CHOICE) {
            // Show both parts of the result together, even while the copy loads.
            if let Some(Wanted::Edit { id, .. }) = self.wanted {
                return owner.ends_with(&id.to_string());
            }
            let (Some(loaded), Some(at), Some(id)) = (&self.loaded, self.open, self.open_id())
            else {
                return false;
            };
            let package = loaded.notes[at].owner.package_id();
            return package.is_some_and(|package| owner == failed_choice(package, id))
                && loaded.only_entry(id) == Some(at)
                && !loaded.chose(at);
        }
        let Some(path) = owner.strip_prefix("links ") else {
            return true;
        };
        self.open_file()
            .is_some_and(|open| file_object(&open) == path)
    }

    fn update_links(&mut self, renamed: &Rc<Renamed>, waiting: &'static str) -> Result<(), String> {
        let Renamed {
            path,
            file: (owner, relative),
            saved,
            old,
            new,
        } = &**renamed;
        if let Some(why) = self.open_locked() {
            return Err(why.into());
        }
        let loaded = self.current_catalogue(waiting)?;
        let at = loaded.file(*owner, relative);
        let unchanged = || std::fs::read_to_string(path).is_ok_and(|text| text == *saved);
        let at = at.filter(|_| unchanged()).ok_or(LINKS_NOT_CHANGED)?;
        let linking = loaded.linking(at, old);
        let by_name = by_name(old, new);
        let texts = linking.iter().map(|note| (&*note.path, &*note.text));
        let other = loaded.also_named(at, old, new).map(|other| &other.path);
        let other = other.filter(|_| LinkEdits::count(texts, Renames::names(&by_name)) > 0);
        let plan = link_plan(loaded, at, [old, new]);
        let files = plan.changes().map(|(file, _)| file.root.join(&file.path));
        let changing: Vec<_> = files.collect();
        self.may_change(&changing)?;
        self.check_file_owners(&changing)?;
        let edits = plan.write();
        let mut details = edits.report.words();
        if let Some(other) = other {
            let which = format!("can mean {relative} or {other}.");
            if edits.files() == 0 && details.is_empty() {
                return Err(format!(
                    "No links were changed. A link {which} Rename one of them first."
                ));
            }
            let stays = format!("A link by the name “{old}” stays, because it {which}");
            details = [stays, details].join(" ").trim_end().to_owned();
        }
        if edits.files() == 0 && details.is_empty() {
            let none = format!("No note links to “{old}” now.");
            self.acts.say(links_object(path), none);
            return Ok(());
        }
        if edits.files() == 0 {
            return Err(details);
        }
        self.wrote();
        let count = design::count(edits.files(), "note", "notes");
        let words = format!("Links in {count} now say “{new}”.");
        let renamed = Rc::clone(renamed);
        self.did(
            links_object(path),
            changing,
            words,
            format!("Undo link update to {new}"),
            move |library, _| {
                let undone = edits.undo().map_err(|report| report.words())?;
                library.wrote();
                kept_links(
                    &mut library.acts,
                    links_object(&renamed.path),
                    undone.words(),
                );
                library.say_links(Rc::clone(&renamed));
                Ok(())
            },
        );
        self.acts.owned_by(file_object(path));
        kept_links(&mut self.acts, links_object(path), details);
        Ok(())
    }

    /// The editor shows: the DM can correct the draft.
    pub fn editing(&self) -> bool {
        self.editable() && self.disk.is_none() && (self.source || self.dirty())
    }

    /// What the package's manifest needs, when it cannot be read.
    pub fn manifest_repair(&self) -> Option<ManifestRepair> {
        let note = self.open_note().filter(|note| {
            note.is_manifest() && !note.occupied_manifest() && note.fault.is_none()
        })?;
        let (Owner::Package(module), Some(problem)) = (&note.owner, &note.error) else {
            return None;
        };
        Some(ManifestRepair {
            module: module.clone(),
            path: note.path.clone(),
            seen: (!note.manifest_gone()).then(|| note.text.to_string()),
            problem: problem.clone(),
        })
    }

    /// Only the reviewed campaign file can use this ID. Never suggest the
    /// campaign ID for another note with a damaged ID in the same folder.
    pub fn registered_campaign_id(&self) -> Option<Uuid> {
        let note = self.open_note()?;
        let Owner::Campaign(campaign) = &note.owner else {
            return None;
        };
        self.loaded.as_ref()?.campaign_to_repair(&note.file())?;
        note_id(&note.text).is_none().then_some(campaign.id)
    }

    pub fn write_manifest(&mut self) {
        let locked = self.open_locked().is_some();
        let Some(repair) = self.manifest_repair().filter(|_| !locked) else {
            return;
        };
        match repair.write() {
            Err(why) => self.acts.refuse(why),
            Ok(write) => {
                let root = repair.module.path;
                let file = root.join(&write.path);
                self.wrote();
                self.did(
                    file_object(&file),
                    vec![file],
                    write.message(),
                    format!("Undo write {}", write.path),
                    move |library, _| {
                        write.undo()?;
                        library.wrote();
                        Ok(())
                    },
                );
            }
        }
    }

    pub(super) fn problem_line(&mut self) -> Option<usize> {
        let note = self.open_note()?;
        note.repair_problem(&self.draft)
            .1
            .or_else(|| self.missing_link_line())
    }

    /// Why the entry cannot be read, in the draft or else in its file.
    pub fn problem(&self) -> Option<String> {
        let note = self.open_note().filter(|note| note.fault.is_none())?;
        if note.occupied_manifest() {
            return note.error.clone();
        }
        let problem = self.draft_problem();
        let Some(error) = &note.error else {
            let refusal = self.refusal().filter(|_| self.dirty())?;
            return Some(problem.unwrap_or(refusal));
        };
        if self
            .manifest_repair()
            .is_some_and(|repair| repair.seen.is_none())
        {
            return Some(error.clone());
        }
        let parses = note.repair_problem(&note.text).0.is_none();
        problem
            .or_else(|| self.refusal())
            .or_else(|| parses.then(|| error.clone()))
    }

    /// The row with the link that the DM came to repair.
    fn missing_link_line(&mut self) -> Option<usize> {
        let (owner, path) = &self.missing_link.as_ref()?.file;
        let note = self.open_note()?;
        if note.owner.key() != *owner || note.path != *path {
            return None;
        }
        let parsed = self.parsed()?;
        let missing = self.missing_link.as_mut()?;
        *missing.line.get_or(parsed.revision, || {
            let entry = parsed.entry.as_ref().ok()?;
            match missing.link.place(entry)? {
                RepairPlace::Row(line) => Some(line),
                RepairPlace::StatBlock => self
                    .draft
                    .as_str()
                    .lines()
                    .take(entry.body_line.saturating_sub(1))
                    .position(|line| content::line_key(line).as_deref() == Some("splat_stat_block"))
                    .map(|at| at + 1),
            }
        })
    }

    /// The lines of the draft with a link that leads nowhere.
    pub fn broken_lines(&mut self, index: &ContentIndex) -> Vec<(usize, String)> {
        let Some(parsed) = self.parsed().filter(|_| self.editing()) else {
            return Vec::new();
        };
        let Ok(entry) = &parsed.entry else {
            return Vec::new();
        };
        let mut lines = Vec::new();
        let missing = self.missing_link_line();
        if let (Some(line), Some(MissingLink { link, .. })) = (missing, &self.missing_link) {
            let advice = if entry.kind == "world" {
                "Replace the stat block link or remove the splat_stat_block property."
            } else {
                "Replace the link on this line with another creature, or remove its row."
            };
            lines.push((line, format!("Line {line}: {} {advice}", link.words)));
        }
        if entry.kind != "package" {
            let key = (self.draft.revision(), index.generation());
            let find = |_: &_| broken_lines(&self.draft, entry, index);
            let found = kept(&mut self.broken_lines, key, find);
            lines.extend(
                found
                    .iter()
                    .filter(|line| Some(**line) != missing)
                    .map(|line| (*line, format!("Line {line}: This link names no entry."))),
            );
        }
        lines
    }

    /// What one press corrects in the open entry. A number waits for the editor.
    pub fn corrections(&self) -> Vec<Correction> {
        let open = self.editable() && self.disk.is_none();
        let parsed = self.parsed().filter(|_| open);
        let mut lines = parsed.map_or_else(Vec::new, |parsed| parsed.corrections.clone());
        lines.retain(|(.., number)| number.is_none() || self.editing());
        lines
    }

    pub fn correct(&mut self, seen: &Correction) {
        let known = self.corrections().contains(seen);
        if let Some(Err(why)) = known.then(|| self.correct_line(seen)) {
            self.acts.refuse(why);
        }
    }

    fn correct_line(&mut self, seen: &Correction) -> Result<(), String> {
        let parsed = self.parsed().ok_or(NOTE_CHANGED)?;
        let entry = parsed.entry.as_ref().map_err(Clone::clone)?;
        let before = self.draft.as_str();
        match seen.2 {
            Some((name, key, value)) => {
                let words = format!("The stat block now says {name} {value}.");
                let after = creature::use_vital(before, entry, key, value)?;
                self.rewrite(after, words, "Undo stat change")
            }
            None => {
                let words = format!("The first heading now says {}.", entry.name);
                let after = presentation::name_heading(before, entry).ok_or(NOTE_CHANGED)?;
                self.rewrite(after, words, "Undo heading change")
            }
        }
    }

    /// The file lost lines of its properties, and Splat can write them again.
    pub fn lost_lines(&self) -> bool {
        let broken = self.open_note().is_some_and(|note| note.entry.is_none());
        let open = broken && self.editable() && self.disk.is_none();
        open && self
            .parsed()
            .is_some_and(|parsed| parsed.lost == Lost::Lines)
    }

    pub fn add_lost_lines(&mut self) {
        if self.lost_lines()
            && let Err(why) = self.write_lost_lines()
        {
            self.acts.refuse(why);
        }
    }

    fn write_lost_lines(&mut self) -> Result<(), String> {
        let (open, loaded) = self.open.zip(self.loaded.as_ref()).ok_or(NOTE_CHANGED)?;
        let path = &loaded.notes[open].path;
        let (after, new) = with_lost_lines(path, &self.draft).ok_or(NOTE_CHANGED)?;
        let entry = Entry::parse(path, &after)?;
        let mut others = loaded.files_with_id(entry.id).into_iter();
        if let Some(other) = others.find(|at| *at != open) {
            let other = loaded.file_label(&loaded.notes[other]);
            return Err(format!(
                "{other} has the same splat_id. Nothing was written."
            ));
        }
        if let Some(why) = loaded.draft_refusal(open, &Ok(entry)) {
            return Err(why);
        }
        let words = match new {
            true => {
                "Added the missing lines. The id is new: choose this entry again where you used it."
            }
            false => "Added the missing lines.",
        };
        self.rewrite(after, words.to_owned(), "Undo added lines")
    }

    /// Write the new text to the draft while the DM edits it, and else to the file that Splat read.
    fn rewrite(&mut self, after: String, words: String, label: &str) -> Result<(), String> {
        let note = self.open_note().ok_or(NOTE_CHANGED)?;
        let root = note.owner.root().ok_or(NOTE_CHANGED)?.to_owned();
        let path = note_path(&root, &note.path)?;
        let before = self.draft.as_str().to_owned();
        let shown_with = links_object(&path);
        if self.editing() {
            let name = self.draft_name(note);
            self.draft.replace(after.clone());
            let (mut expected, mut replacement) = (after, before);
            self.remember_edit(
                draft_object(&path),
                format!("{name} · {words}"),
                format!("{label} in {name}"),
                move |text, _| {
                    if *text != expected {
                        return false;
                    }
                    std::mem::swap(&mut expected, &mut replacement);
                    text.clone_from(&expected);
                    true
                },
            );
        } else {
            self.check_file_owners(std::slice::from_ref(&path))?;
            let locked = ReadOnly::of(&root, &path);
            locked.map_or(Ok(()), |locked| Err(locked.reason()))?;
            let act = FileAct::save(&path, before, &after).map_err(|why| why.words(&path))?;
            self.wrote();
            let undo = move |library: &mut Self, _: &mut Campaigns| {
                act.undo()?;
                library.wrote();
                Ok(())
            };
            self.did(
                file_object(&path),
                vec![path],
                words,
                label.to_owned(),
                undo,
            );
        }
        self.acts.owned_by(shown_with);
        Ok(())
    }

    pub fn title(&self) -> String {
        let Some(note) = self.open_note() else {
            return String::new();
        };
        let parsed = self.parsed();
        let reading = parsed.as_ref().and_then(|parsed| parsed.reading.as_ref());
        match reading {
            Some(reading) => reading.title.clone(),
            None if note.entry.is_none() && !note.manifest_gone() => {
                let name = Path::new(&note.path).file_name();
                name.map_or_else(
                    || note.name().into(),
                    |name| name.to_string_lossy().into_owned(),
                )
            }
            None => note.name().to_owned(),
        }
    }

    pub fn kind_line(&self) -> String {
        let (Some(at), Some(loaded)) = (self.open, &self.loaded) else {
            return String::new();
        };
        let note = &loaded.notes[at];
        let one = |section: Section| section.label().trim_end_matches('s').to_owned();
        if note.error.is_some() {
            return String::new();
        }
        let scope = match &note.owner {
            Owner::Builtin => None,
            Owner::Package(module) => Some(Scope::Package(module.id)),
            Owner::Campaign(_) => Some(Scope::Campaign),
        };
        let parsed = self.parsed();
        let entry = parsed
            .as_ref()
            .and_then(|parsed| parsed.entry.as_ref().ok());
        let level = entry
            .filter(|_| {
                parsed
                    .as_ref()
                    .is_some_and(|parsed| parsed.reading.is_some())
            })
            .and_then(presentation::class_level);
        let line = match level {
            Some(level) if note.owner == Owner::Builtin => {
                return format!("Class feature · {level} · {BUILTIN_NAME}");
            }
            Some(level) => format!("Class feature · {level}"),
            None => {
                let builtin = note.owner == Owner::Builtin;
                rule_kind(&loaded.subtitle(at, scope), builtin)
            }
        };
        match line.is_empty() {
            true => one(note.section()),
            false => line,
        }
    }

    /// The entry's source and its state: an icon, the words and a colour.
    pub fn status(&self, campaigns: &Campaigns) -> (&'static str, String, design::Color) {
        use design::{Tone, icons};
        let colors = design::colors();
        let (Some(at), Some(loaded)) = (self.open, &self.loaded) else {
            return (icons::EDIT, String::new(), colors.document.clean);
        };
        let note = &loaded.notes[at];
        let (name, package) = match &note.owner {
            Owner::Builtin => {
                let words = "Built-in · Read only".to_owned();
                return (icons::READ_ONLY, words, colors.document.read_only);
            }
            Owner::Package(module) => (module.name.as_str(), Some(module.id)),
            Owner::Campaign(_) => ("Campaign", None),
        };
        let tone = |tone: Tone, words: String| {
            let (icon, color) = tone.parts_in(colors.result);
            (icon, words, color)
        };
        if let Some(DiskChange::Moved { owner, .. }) = &self.disk {
            return tone(Tone::Warning, format!("{} · Moved on disk", owner.source()));
        }
        let unreadable =
            self.owner_refused() || matches!(self.disk, Some(DiskChange::Unreadable(_)));
        let about = note
            .entry
            .as_ref()
            .is_some_and(|entry| entry.kind == "package");
        if note.manifest_gone() && !unreadable && !about {
            return tone(Tone::Warning, format!("{name} · Manifest deleted"));
        }
        if unreadable || note.error.is_some() {
            let mut words = format!("{name} · Cannot be read");
            if self.dirty() && !unreadable {
                words.push_str(" on disk");
            }
            return tone(Tone::Error, words);
        }
        if self.read_only() {
            let words = format!("{name} · Read only");
            return (icons::READ_ONLY, words, colors.document.read_only);
        }
        let state = match package {
            None => "Editable".to_owned(),
            Some(_) if about && self.dirty() => "Package draft".into(),
            Some(_) if campaigns.active_id().is_none() => "No campaign open".into(),
            Some(_) if loaded.chosen.is_none() => "Campaign choices unknown".into(),
            Some(id) if about => {
                let count = loaded.index().package_count(id).unwrap_or_default();
                chosen_count(count, loaded.whole.contains(&id))
            }
            Some(_) if loaded.chose(at) => "Chosen for this campaign".into(),
            Some(_) if loaded.in_scope(at, Scope::Uses) => "Required by this campaign".into(),
            Some(_) => "Not chosen".into(),
        };
        let words = match about && !self.dirty() {
            true => state,
            false => format!("{name} · {state}"),
        };
        (icons::EDIT, words, colors.document.clean)
    }

    pub fn repairs(&mut self) -> Arc<Vec<Repair>> {
        let (Some(at), Some(loaded)) = (self.open, &self.loaded) else {
            return Arc::default();
        };
        let key = (at, loaded.index().revision());
        kept(&mut self.repairs, key, |_| Arc::new(loaded.repairs(at))).clone()
    }

    pub fn separate(&mut self, repair: &Repair, campaigns: &Campaigns) {
        if let Err(why) = self.separate_copies(repair, campaigns) {
            self.acts.refuse(why);
        }
    }

    fn separate_copies(&mut self, repair: &Repair, campaigns: &Campaigns) -> Result<(), String> {
        let Some((first, _)) = repair.copies.first() else {
            return Ok(());
        };
        if let Some(why) = self.open_locked() {
            return Err(why.into());
        }
        if !first.key().current(campaigns) {
            return Err(first.changed());
        }
        let changing = repair.copies.iter().map(|(copy, _)| copy);
        let changing: Vec<_> = changing
            .map(|copy| copy.key().root.join(copy.path()))
            .collect();
        self.may_change(&changing)?;
        self.check_file_owners(&changing)?;
        let next = self
            .loaded
            .as_ref()
            .zip(self.open)
            .and_then(|(loaded, at)| {
                let paths = changing.iter().cloned().collect();
                let left = loaded.remaining_copy(at, &paths)?;
                entry_file(left)
            });
        let notes = NewIdentities::separate(&repair.copies, campaigns).inspect_err(|_| {
            self.stale = true;
        })?;
        let key = first.key().clone();
        let kind = self.open_note().and_then(|note| note.entry.as_ref());
        let usual = kind.map_or("", copy_folder);
        let path = Path::new(first.path());
        let file = path.strip_prefix(usual).unwrap_or(path).display();
        let (object, words) = match repair.copies.len() {
            1 => (
                key.root.join(first.path()),
                format!("{file} is now a separate entry."),
            ),
            count => (
                key.root.clone(),
                format!("{count} files are now separate entries. The links between them follow."),
            ),
        };
        self.wrote();
        if let Some(file) = next
            && !self.dirty()
        {
            self.read_file(file, self.campaign);
        }
        let ids = notes.new_ids();
        self.did_checking(
            file_object(&object),
            changing.clone(),
            words,
            "Undo separate entry".to_owned(),
            move |desk| Self::check_retiring_ids(desk, Retiring::Reidentified(&ids), &changing),
            move |library, campaigns| {
                if !key.current(campaigns) {
                    return Err("Your list of packages changed. Nothing was undone.".into());
                }
                notes.edits.undo()?;
                library.wrote();
                Ok(())
            },
        );
        Ok(())
    }

    /// The entry with its saved text, to copy elsewhere.
    pub fn copy(&mut self, at: usize) {
        let Some(note) = self.note(at) else { return };
        let Some(entry) = note.entry.clone() else {
            return;
        };
        let source = CopySource {
            entry,
            text: note.text.to_string(),
            root: note.owner.root().map(Path::to_owned),
            campaign: match &note.owner {
                Owner::Campaign(campaign) => Some(campaign.clone()),
                _ => None,
            },
        };
        self.asks.push(Ask::Copy(source));
    }

    pub fn npc_source_changed(path: &str) -> String {
        format!(
            "Could not create the NPC note. Check {path} and reopen the creature in the Library."
        )
    }

    pub fn make_npc_note(
        &mut self,
        at: usize,
        index: Option<&ContentIndex>,
        name: Option<&str>,
    ) -> Result<(), String> {
        let missing = "Open the campaign creature again.";
        let note = self.note(at).ok_or(missing)?;
        let (Owner::Campaign(campaign), Some(entry)) = (&note.owner, &note.entry) else {
            return Err(missing.into());
        };
        // An unrelated draft can hold the old catalogue through a sync. Check the
        // creature before leaving that draft, even when the first name is free.
        let changed = || Self::npc_source_changed(&note.path);
        if self.campaign != Some(campaign.id) || entry.kind != "creature" {
            return Err(changed());
        }
        // Explicit Create still permits a changed root manifest, but a nested
        // campaign cannot supply this campaign's stat block.
        crate::world::check_explicit_create(campaign.place(), &note.path)
            .map_err(|why| format!("Could not create the NPC note. {why}"))?;
        let text = crate::world::file_fault::read_note(&campaign.path, &note.path)
            .map_err(|_| changed())?;
        if text != note.text.as_str() {
            return Err(changed());
        }
        let (campaign, id) = (campaign.clone(), entry.id);
        let name = name.unwrap_or(&entry.name).to_owned();
        if self.dirty() && !self.press(at) {
            return Err(CHANGED_FILE_FIRST.into());
        }
        let made = crate::world::make_named_npc_note(&campaign, index, id, &name)?;
        // World updates the index with just the note it opens.
        self.stale = true;
        self.asks.push(Ask::NpcMade(campaign, made));
        Ok(())
    }

    /// The button that chooses the entry or its package for the campaign.
    pub fn choose_label(&self, at: usize, campaigns: &Campaigns) -> Option<&'static str> {
        let loaded = self.loaded.as_ref()?;
        let note = &loaded.notes[at];
        let package = note.owner.package_id()?;
        campaigns.active_id()?;
        loaded.chosen.as_ref()?;
        if note.entry.as_ref()?.kind == "package" {
            let open = self.open == Some(at) && self.about_open();
            return (open && !self.dirty() && !loaded.whole.contains(&package))
                .then_some("Use whole package now");
        }
        (!loaded.in_scope(at, Scope::Uses)).then_some("Choose for this campaign")
    }

    pub fn choose(&mut self, at: usize, campaigns: &Campaigns) {
        let (Some(loaded), Some(campaign)) = (&self.loaded, campaigns.active_campaign()) else {
            return;
        };
        let Some(note) = loaded.notes.get(at) else {
            return;
        };
        let (Some(package), Some(entry)) = (note.owner.package_id(), &note.entry) else {
            return;
        };
        let chosen =
            (entry.kind != "package").then(|| crate::content_workspace::PackageEntry::of(entry));
        let source = history_source(loaded, note);
        let what = match chosen {
            Some(_) => format!("{} · {source}/{}", entry.name, note.path),
            None => format!("Every entry in {source}"),
        };
        let words = format!("{what} is now chosen for this campaign.");
        let label = format!("Undo package choice · {what}");
        let object = format!("choice {} {package} {}", campaign.id, entry.id);
        match campaigns.choose_in_campaign(campaign.id, package, chosen.as_ref()) {
            Ok(mut choice) => {
                if let Some(target) = &chosen {
                    self.acts.changed(failed_choice(package, target.id));
                }
                self.wrote();
                if !choice.changed() {
                    return;
                }
                let open = campaigns.open_at();
                let redo = design::acts::Redo::retry(choice.written_row());
                let swap = self.undoes(vec![choice.file()], move |library, campaigns| {
                    campaigns.still_open(&open)?;
                    choice.swap_current(campaigns)?;
                    library.wrote();
                    Ok(())
                });
                self.acts.swap(object, words, label, redo, swap);
            }
            Err(why) => self.acts.refuse(why),
        }
    }

    /// The entries of the campaign that this package's entry links to: another campaign that
    /// uses the package does not have them.
    pub fn campaign_links(&mut self, index: &ContentIndex) -> Vec<(Uuid, String, String)> {
        let open = self
            .open_note()
            .filter(|_| !self.source && self.disk.is_none());
        let (Some(note), Some(loaded)) = (open, &self.loaded) else {
            return Vec::new();
        };
        let (Owner::Package(package), Some(entry)) = (&note.owner, &note.entry) else {
            return Vec::new();
        };
        let key = (note.file(), loaded.index().revision(), index.generation());
        if let Some((_, links)) = self.campaign_links.as_ref().filter(|(at, _)| *at == key) {
            return links.iter().map(CampaignLink::shown).collect();
        }
        // A link can find several paths. The button and the write both
        // identify a single requirement by ID.
        let mut seen = HashSet::new();
        let found = index
            .campaign_dependencies(entry)
            .into_iter()
            .filter_map(|at| {
                let item = &index.items[at];
                // Lookup can give each World copy a temporary ID. Library
                // checks the ID on disk, including for a link by path.
                let id = index
                    .duplicate_copies(item)
                    .map_or(item.entry.id, |group| group[0].id());
                seen.insert(id).then_some((id, &item.entry))
            });
        // Use the same package names as the scope menu, from the catalogue that
        // owns this offer. Its result and Undo keep the name the DM agreed to.
        let packages = loaded.owners.iter().filter_map(|owner| match owner {
            Owner::Package(module) => Some(module),
            _ => None,
        });
        let labels = crate::campaigns::folder_labels(
            packages
                .clone()
                .map(|m| (m.name.as_str(), m.path.as_path())),
        );
        let Some((_, place)) = packages.zip(labels).find(|(m, _)| m.id == package.id) else {
            return Vec::new();
        };
        let links: Vec<_> = found
            .map(|(id, linked)| {
                let source = EntryFile {
                    folder: crate::lookup::Folder::Campaign,
                    path: linked.path.clone(),
                    id,
                    heading: None,
                };
                let stem = CopyPlan::free_stem(&package.path, &linked.name);
                let effect = match &stem {
                    Ok(file) => format!("Copy to {place}/{file}.md and update the link."),
                    Err(why) => why.clone(),
                };
                let words = format!(
                    "Only this campaign has {} ({}). {effect}",
                    linked.name, linked.path
                );
                let label = format!("Copy {} to {place}", linked.path);
                CampaignLink {
                    source,
                    place: place.clone(),
                    stem,
                    words,
                    label,
                }
            })
            .collect();
        let shown = links.iter().map(CampaignLink::shown).collect();
        self.campaign_links = Some((key, links));
        shown
    }

    pub fn copy_linked(&mut self, id: Uuid, campaigns: &Campaigns) {
        if let Err(why) = self.copy_linked_entry(id, campaigns) {
            self.acts.refuse(why);
        }
    }

    fn copy_linked_entry(&mut self, id: Uuid, campaigns: &Campaigns) -> Result<(), String> {
        if let Some(why) = self.open_locked() {
            return Err(why.into());
        }
        let (Some(note), Some(loaded)) = (self.open_note(), &self.loaded) else {
            return Ok(());
        };
        let Owner::Package(package) = &note.owner else {
            return Ok(());
        };
        let package = package.clone();
        let changed = "The link changed. Check the entry and try again.";
        let link = self
            .campaign_links
            .as_ref()
            .filter(|((file, revision, _), _)| {
                *file == note.file() && *revision == loaded.index().revision()
            })
            .and_then(|(_, links)| links.iter().find(|link| link.source.id == id))
            .ok_or(changed)?;
        let at = self.entry_at(&link.source).ok_or(changed)?;
        let linked = &loaded.notes[at];
        let disputed = |paths: Vec<String>| {
            format!(
                "{} needs “{}”. These files share its ID: {}. Separate the copies in Library first.",
                loaded.file_label(note),
                linked.name(),
                paths.join(", ")
            )
        };
        let files = loaded.files_with_id(id);
        if files != [at] {
            return Err(disputed(
                files
                    .iter()
                    .map(|&file| loaded.file_label(&loaded.notes[file]))
                    .collect(),
            ));
        }
        let entry = linked.entry.clone().ok_or(changed)?;
        if let Some(name) = self.draft_of(&linked.file()) {
            return Err(save_first(name));
        }
        linked.owner.checked_file(&linked.path)?;
        let source = CopySource {
            entry,
            text: linked.text.to_string(),
            root: linked.owner.root().map(Path::to_owned),
            campaign: None,
        };
        let stem = link.stem.clone()?;
        let relative = format!("{stem}.md");
        if note_path(&package.path, &relative)?.exists() {
            self.campaign_links = None;
            return Err(format!(
                "{relative} already exists. Check the new destination and try again."
            ));
        }
        let catalogue = Catalogue::load(campaigns.modules(), campaigns.active_campaign().as_ref())?;
        let files = catalogue.disputed_files(id);
        if !files.is_empty() {
            return Err(disputed(files));
        }
        let plan = CopyPlan::linked(&source, &package.path, &stem, &catalogue)?;
        let path = note.path.clone();
        let file = package.path.join(&path);
        let copy = package.path.join(&plan.relative);
        let files = vec![file.clone(), copy.clone()];
        self.may_change(&files)?;
        self.check_file_owners(&files)?;
        let index = ContentIndex::load(campaigns.modules(), campaigns.active_campaign().as_ref())?;
        let made =
            Rc::new(plan.save_linked(&source.entry, &path, &note.text, &catalogue, &index)?);
        let receipt = Rc::downgrade(&made);
        let target = format!("{}/{}", link.place, plan.relative);
        let from = &source.entry.path;
        self.wrote();
        let ids = made.new_ids();
        let step = self.did_checking(
            file_object(&copy),
            files,
            format!("Copied {from} to {target} and updated {path}."),
            format!("Undo copy {from} to {target}"),
            move |desk| Self::check_retiring_ids(desk, Retiring::Removed(&ids), &[]),
            move |library, _| {
                made.undo(&package.path, &path)?;
                library.wrote();
                Ok(())
            },
        );
        self.linked.entry(file).or_default().push((step, receipt));
        Ok(())
    }

    fn deletion_target(&self, at: usize) -> Result<(PathBuf, Print), String> {
        if let Some(why) = self.entry_locked(at) {
            return Err(why.into());
        }
        let note = self.note(at).ok_or(NOTE_CHANGED)?;
        let root = note.owner.root().ok_or(NOTE_CHANGED)?;
        let path = note_path(root, &note.path)?;
        if let Some(locked) = ReadOnly::of(root, &path) {
            return Err(locked.delete_reason());
        }
        let files = std::slice::from_ref(&path);
        self.may_change(files)?;
        self.check_file_owners(files)?;
        Ok((path, Print::of(note.text.as_bytes())))
    }

    pub fn plan_delete(&self, at: usize) -> Result<NoteDeletion, String> {
        let (path, seen) = self.deletion_target(at)?;
        Ok(NoteDeletion::new(&path, seen))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn delete(&mut self, at: usize) -> Result<(), String> {
        let plan = self.plan_delete(at)?.confirmed();
        self.delete_entry(at, &plan)
    }

    /// Check the file again after the question, then open its neighbour in the list.
    pub fn delete_entry(&mut self, at: usize, plan: &NoteDeletion) -> Result<(), String> {
        let (path, seen) = self.deletion_target(at)?;
        let loaded = self.loaded.as_ref().ok_or(NOTE_CHANGED)?;
        let note = &loaded.notes[at];
        let (Some(root), Some(file)) = (note.owner.root(), entry_file(note)) else {
            return Err(NOTE_CHANGED.into());
        };
        let key = RepairKey {
            owner: note.owner.key(),
            root: root.to_owned(),
        };
        let name = note.name().to_owned();
        let source = history_source(loaded, note);
        let place = format!("{source}/{}", note.path);
        let mut words = left_words(
            format!("Deleted “{name}” from {place}."),
            &loaded.users_of(at),
        );
        let campaign = loaded.owners.iter().find_map(|owner| match owner {
            Owner::Campaign(campaign) => Some(&campaign.name),
            _ => None,
        });
        if let Some(campaign) = campaign.filter(|_| loaded.chose(at)) {
            words.push_str(&format!(" {campaign} chose it."));
        }
        let act = plan.delete(&path, &seen)?;
        let next = |found: &Arc<index::Found>| found.beside(at, |at| self.previews(at));
        match self.found().and_then(next) {
            Some(next) => {
                self.form = Form::Closed;
                self.wanted = None;
                // The DM did not choose this one, so it is not recent.
                self.show(next, OpenedBy::Preview);
                self.reveal = Some(Reveal::Row);
            }
            None => self.close_entry(),
        }
        if let Some((_, found)) = &mut self.found {
            Arc::make_mut(found).remove(at);
        }
        self.wrote();
        let label = format!("Undo delete {name} · {place}");
        self.deleted(path, words, label, move |library, campaigns| {
            if let OwnerKey::Campaign(id) = key.owner {
                campaigns.still_open(&Some((id, key.root.clone())))?;
            } else if !key.current(campaigns) {
                return Err("Add the package to Splat again, then undo.".into());
            }
            act.undo()?;
            library.wrote();
            library.read_file(file.clone(), campaigns.active_id());
            Ok(())
        });
        Ok(())
    }
}

fn broken_lines(draft: &str, entry: &Entry, index: &ContentIndex) -> Vec<usize> {
    let from = crate::lookup::NoteFile::of(entry);
    let body = splat_content::split_note(draft).map_or(draft, |(_, body)| body);
    let front = draft[..draft.len() - body.len()].lines().count();
    let missing =
        ContentIndex::body_links(body).filter(|(_, link)| index.link_is_missing(link, &from));
    let mut lines: Vec<_> = missing
        .map(|(at, _)| front + body[..at].matches('\n').count() + 1)
        .collect();
    lines.dedup();
    lines
}
