//! The files of World notes: create, rename, move and delete, each with its Undo. An act looks at
//! the campaign's files again before it writes.
use super::{file_fault::read_note, *};
use crate::{
    design::Acts,
    link_rename::{Kept, LinkEdits, Linking, PlannedEdits, Renames},
    lookup::{Changed, GeneratedCard, NoteFile, RelativeLink},
};
use splat::content::{
    links::{RelativePath, same_name},
    uses::{self, UseTarget},
};
use std::collections::BTreeSet;

/// The files of each result, as its act left them. `None` is a file that the act removed.
#[derive(Default)]
pub struct Watch(HashMap<String, Vec<(PathBuf, Option<batch::Print>)>>);

impl Watch {
    pub fn keep(
        &mut self,
        object: &str,
        files: impl IntoIterator<Item = (PathBuf, Option<String>)>,
    ) {
        let print = |text: String| batch::Print::of(text.as_bytes());
        let files = files
            .into_iter()
            .map(|(path, text)| (path, text.map(print)));
        self.0.insert(object.to_owned(), files.collect());
    }

    /// The objects whose files changed since. A file that cannot be read now ends nothing.
    pub fn ended(&mut self) -> Vec<String> {
        let same = |(path, print): &(PathBuf, Option<batch::Print>)| match fs::read(path) {
            Ok(bytes) => *print == Some(batch::Print::of(&bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => print.is_none(),
            Err(_) => true,
        };
        self.0
            .extract_if(|_, files| !files.iter().all(same))
            .map(|(object, _)| object)
            .collect()
    }
}

/// The index of the files as they are now, with the open texts saved first.
pub fn fresh(texts: &texts::Texts, index: &Arc<ContentIndex>) -> Result<Arc<ContentIndex>, String> {
    texts.save_pending();
    index.checked()
}

/// A note as the DM saw it when an act on its file began.
#[derive(Clone)]
pub struct Note {
    pub id: Uuid,
    pub name: String,
    pub path: String,
    seen: u64,
}

impl Note {
    pub fn of(index: &ContentIndex, id: Uuid) -> Option<Self> {
        let item = &index.items[index.position(id)?];
        if !edit::editable_text(item, index) || !item.is_campaign_file() {
            return None;
        }
        Some(Self {
            id,
            name: item.entry.name.clone(),
            path: item.entry.path.clone(),
            seen: item.source_text()?,
        })
    }

    fn current(&self, index: &ContentIndex) -> Result<usize, String> {
        index
            .at_file(self.id, &self.path)
            .filter(|&at| {
                let item = &index.items[at];
                edit::editable_text(item, index)
                    && item.entry.name == self.name
                    && item.source_text() == Some(self.seen)
            })
            .ok_or_else(|| self.changed())
    }

    fn changed(&self) -> String {
        let path = &self.path;
        format!("{path} changed or moved. Check the note and try again.")
    }
}

fn writable(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let path = note_path(root, relative)?;
    let locked = |folder: &Path| fs::metadata(folder).is_ok_and(|m| m.permissions().readonly());
    if crate::library::ReadOnly::of(root, &path).is_some() || path.parent().is_some_and(locked) {
        return Err(format!(
            "{relative} or its folder is read only. Make it writable and try again."
        ));
    }
    Ok(path)
}

/// Why a note must stay, and the files that link to it.
#[derive(Debug)]
pub struct InUse {
    pub why: String,
    pub links: Vec<String>,
}

impl From<String> for InUse {
    fn from(why: String) -> Self {
        let links = Vec::new();
        Self { why, links }
    }
}

impl From<InUse> for String {
    fn from(used: InUse) -> Self {
        used.why
    }
}

/// What a link to a note can name.
#[derive(Clone)]
pub struct Target {
    pub id: Uuid,
    pub path: String,
    targets: Vec<UseTarget>,
    locations: HashSet<String>,
}

impl Target {
    pub fn of(entry: &Entry, index: &ContentIndex) -> Self {
        let own = |name: &String| {
            index
                .place_named(name)
                .is_some_and(|place| place.id == entry.id)
        };
        let names = ContentIndex::location_names(entry).map(str::to_lowercase);
        Self {
            locations: names.filter(own).collect(),
            ..Self::for_links(entry)
        }
    }

    pub(super) fn made(made: &MadeNote, index: &ContentIndex) -> Result<Self, String> {
        let at = index
            .at_file(made.id, &made.relative)
            .filter(|&at| index.items[at].is_campaign_file())
            .ok_or_else(|| {
                let path = &made.relative;
                format!("Splat cannot find {path}. Reload from disk and try again.")
            })?;
        Ok(Self::of(&index.items[at].entry, index))
    }

    pub fn for_links(entry: &Entry) -> Self {
        Self {
            locations: HashSet::new(),
            id: entry.id,
            path: entry.path.clone(),
            targets: UseTarget::of_entry(entry),
        }
    }

    fn names(&self, uses: &[UseTarget]) -> bool {
        uses.iter().any(|target| self.targets.contains(target))
    }

    pub fn at_place(&self, words: &str) -> bool {
        self.locations.contains(&words.trim().to_lowercase())
    }

    pub fn linked(&self, path: &str, words: &str) -> bool {
        let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        self.names(&uses::of_file(words, folder, None))
    }

    pub fn in_entry(&self, index: Option<&ContentIndex>, id: Uuid, words: &str) -> bool {
        let path = index.and_then(|index| {
            let at = index.position(id)?;
            Some(index.items[at].entry.path.as_str())
        });
        id == self.id || self.linked(path.unwrap_or_default(), words)
    }

    pub fn source(&self, path: &str, words: &str) -> bool {
        path == self.path
            || words.contains(&self.id.to_string())
            || self.linked(path, words)
            || Entry::parse(path, words)
                .is_ok_and(|entry| self.names(&uses::of_file("", "", Some(&entry))))
    }

    pub fn field(&self, value: &Value) -> bool {
        self.names(&uses::world_targets(value))
    }

    pub fn in_draft(&self, draft: &texts::DraftUse) -> bool {
        draft.note == Some(self.id)
            || self.source(&draft.path, &draft.words)
            || self.field(&draft.words.as_str().into())
    }

    /// Checks that nothing uses the note, so that its file can go. `host` is the file that goes
    /// back to other words in the same act. The answer is the canvas card to remove with it.
    pub(super) fn unused(
        &self,
        campaign: &Campaign,
        index: &ContentIndex,
        texts: &texts::Texts,
        host: Option<(&str, &str)>,
        card: Option<Arc<batch::FileAct>>,
    ) -> Result<Option<batch::Change>, InUse> {
        if texts.protects(self, campaign.id) {
            return Err(self.draft_refusal().into());
        }
        texts.guard_identity(campaign.id, self.id)?;
        if let Some(copies) = index.duplicate_world.get(&self.path)
            && let Some(other) = copies.iter().find(|copy| copy.path() != self.path)
        {
            let why = format!(
                "{} is a second copy of this note. Both files stay.",
                other.path()
            );
            return Err(why.into());
        }
        let skip = |path: &str| path == self.path || host.is_some_and(|(host, _)| host == path);
        let mut links = BTreeSet::new();
        if let Some((path, words)) = host
            && self.source(path, words)
        {
            links.insert(path.to_owned());
        }
        for needle in self.targets.iter().filter_map(|target| match target {
            UseTarget::Id(id) => Some(id.to_string()),
            UseTarget::Key(name) | UseTarget::Name(name) => Some(name.to_lowercase()),
            UseTarget::Anything => None,
        }) {
            for at in index.linking_candidates(&needle) {
                let entry = &index.items[at].entry;
                let path = entry.path.split(".md#").next().unwrap_or(&entry.path);
                if skip(path) || links.contains(path) {
                    continue;
                }
                let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
                let uses = uses::of_file(&entry.body, folder, Some(entry));
                if self.names(&uses) {
                    links.insert(path.to_owned());
                } else if uses.contains(&UseTarget::Anything) || !entry.flags.is_empty() {
                    let why = format!("{path} may use this note. Check that file first.");
                    return Err(why.into());
                }
            }
        }
        let broken = index.errors.iter().filter_map(|error| {
            let (path, _) = error.split_once(": ")?;
            splat::content::is_note_file(Path::new(path)).then_some(path)
        });
        let broken = broken.chain(index.broken_world.iter().map(|(path, _)| path.as_str()));
        for path in broken.filter(|path| !skip(path)) {
            let text = read_note(&campaign.path, path)
                .map_err(|_| format!("Splat could not check {path}. The note stays."))?;
            if self.source(path, &text) {
                links.insert(path.to_owned());
            }
        }
        let folder = sessions_folder(campaign, index);
        if !folder.starts_with(&campaign.path) {
            let notes = splat::content::read_folder(&folder)?;
            let users = self.targets.iter().flat_map(|target| notes.users(target));
            links.extend(users.map(|path| indexed_path(&campaign.path, &folder.join(path))));
        }
        let file = folder.join(timeline::FILE);
        let own = indexed_path(&campaign.path, &file);
        if fs::read_to_string(&file).is_ok_and(|text| self.linked(&own, &text))
            || self.placed(&file, None)
        {
            links.insert(own);
        }
        if let Some(first) = links.first() {
            let why = match links.len() {
                1 => format!("{first} links to this note. Remove the link first."),
                n => format!(
                    "{n} files link to {}. Remove those links first, starting with {first}.",
                    self.path
                ),
            };
            let links = links.into_iter().collect();
            return Err(InUse { why, links });
        }
        let boards = crate::canvas::stamps(&campaign.path)?;
        Ok(crate::canvas::check_removal(
            &campaign.path,
            self,
            &boards,
            card,
        )?)
    }

    fn draft_refusal(&self) -> String {
        format!(
            "{} stays because you have unsaved changes. Save or discard them first.",
            self.path
        )
    }

    /// Whether an event is at this place by a name other than `dropped`.
    fn placed(&self, file: &Path, dropped: Option<&str>) -> bool {
        !self.locations.is_empty()
            && fs::read_to_string(file)
                .ok()
                .and_then(|text| timeline::parse(&text).ok())
                .is_some_and(|events| {
                    events.iter().any(|event| {
                        self.at_place(&event.place)
                            && dropped.is_none_or(|name| same_name(event.place.trim(), name))
                    })
                })
    }
}

fn sessions_folder(campaign: &Campaign, index: &ContentIndex) -> PathBuf {
    index
        .timeline_folder
        .clone()
        .unwrap_or_else(|| campaign.path.join(sessions::DEFAULT_FOLDER))
}

/// The new name of a note, while the DM types it.
#[derive(Clone)]
pub struct Rename {
    pub note: Note,
    pub words: String,
}

impl Rename {
    pub fn path(&self, index: &ContentIndex) -> Result<String, String> {
        let at = self.note.current(index)?;
        if renamed_file(&index.items[at], index).is_some() {
            return Err("Match the file name and the note name in the reader first.".into());
        }
        let name = self.words.trim();
        if name.is_empty() || name == self.note.name {
            return Err("Type a new name.".into());
        }
        let to = renamed_path(&self.note.path, name)
            .filter(|_| !name.chars().any(char::is_control))
            .ok_or("Choose a name that can be a new file name.")?;
        entry_path_problem(index, &to).map_or(Ok(to), Err)
    }
}

/// Where the generated NPC of a new note came from; Undo gives it back.
#[derive(Clone)]
pub enum SavedCard {
    World(GeneratedCard),
    Lookup(GeneratedCard),
    Canvas(crate::canvas::Placement),
}

/// A note that a file act took away, moved or brought back.
pub enum Went {
    Gone(Uuid, Option<SavedCard>),
    Moved { from: Uuid, to: Uuid },
}

pub struct Files {
    pub acts: Acts<Files>,
    watch: Watch,
    pub texts: texts::Texts,
    pub campaign: Option<Campaign>,
    pub index: Option<Arc<ContentIndex>>,
    pub rename: Option<Rename>,
    pub error: Option<String>,
    pub reload: Changed,
    pub went: Vec<Went>,
    pub show: Option<Uuid>,
    pub copy: Option<String>,
    /// Why the World page and Lookup cannot take a generated NPC back now.
    pub npc_waits: [bool; 2],
}

impl Files {
    pub fn new(texts: texts::Texts) -> Self {
        Self {
            acts: Acts::default(),
            watch: Watch::default(),
            texts,
            campaign: None,
            index: None,
            rename: None,
            error: None,
            reload: Changed::Nothing,
            went: Vec::new(),
            show: None,
            copy: None,
            npc_waits: [false; 2],
        }
    }

    pub fn follow(
        &mut self,
        campaign: Option<&Campaign>,
        index: Option<&Arc<ContentIndex>>,
        written: bool,
    ) {
        let index = index.filter(|index| index.campaign.as_ref() == campaign);
        let generation = |index: Option<&Arc<ContentIndex>>| index.map(|index| index.generation());
        let moved = generation(self.index.as_ref()) != generation(index);
        if self.campaign.as_ref() != campaign {
            self.campaign = campaign.cloned();
            self.rename = None;
        }
        if moved {
            self.index = index.cloned();
        }
        if moved || written {
            for object in self.watch.ended() {
                self.acts.changed(object);
            }
        }
    }

    /// The notes that an Undo here can remove.
    pub fn undo_targets(&self) -> Vec<Target> {
        let Some(index) = &self.index else {
            return Vec::new();
        };
        let acts = self.acts.newest_first().filter(|act| act.undo.is_some());
        acts.filter_map(|act| Uuid::parse_str(act.object.split_once('/')?.1).ok())
            .filter_map(|id| Some(Target::of(&index.items[index.position(id)?].entry, index)))
            .collect()
    }

    /// Whether the result of `object` shows beside the note `open`. The World page shows the
    /// deleted notes too.
    pub fn shows_act(&self, object: &str, open: Option<Uuid>, gone: bool) -> bool {
        let Some((campaign, note)) = object.split_once('/') else {
            return false;
        };
        let id = |words: &str| Uuid::parse_str(words).ok();
        self.campaign.as_ref().map(|campaign| campaign.id) == id(campaign)
            && (id(note) == open
                || (gone
                    && self.index.as_ref().is_some_and(|index| {
                        id(note).is_some_and(|note| index.position(note).is_none())
                    })))
    }

    fn fresh(&self) -> Result<(Campaign, Arc<ContentIndex>), String> {
        let (Some(campaign), Some(index)) = (&self.campaign, &self.index) else {
            return Err("The campaign’s notes are still loading.".into());
        };
        Ok((campaign.clone(), fresh(&self.texts, index)?))
    }

    /// A refused act shows the file as it is now.
    fn read_again(&mut self, path: &str) {
        if let Some(campaign) = &self.campaign {
            self.reload.add(Changed::note(campaign.id, path));
        }
    }

    fn wrote(&mut self, campaign: &Campaign, path: &str) {
        self.texts.file_written(&campaign.path.join(path));
        self.reload.add(Changed::note(campaign.id, path));
    }

    fn object(campaign: &Campaign, note: Uuid) -> String {
        format!("{}/{note}", campaign.id)
    }

    /// Keeps the result of a new note.
    pub fn record(&mut self, campaign: &Campaign, made: MadeNote, card: Option<SavedCard>) -> Uuid {
        let (id, name, path) = (made.id, made.name.clone(), made.relative.clone());
        let object = Self::object(campaign, id);
        let file = campaign.path.join(&path);
        self.watch
            .keep(&object, [(file, Some(made.text().to_owned()))]);
        let more = match &card {
            Some(SavedCard::Canvas(placement)) if placement.current().is_some() => {
                "Undo removes the note and its card.".to_owned()
            }
            _ => format!("Saved in {path}."),
        };
        let campaign = campaign.clone();
        self.acts.done(
            object,
            format!("Created “{name}”. {more}"),
            format!("Undo create {name}"),
            move |files| {
                files.uncreate(&campaign, &made, card.as_ref())?;
                files.wrote(&campaign, &made.relative);
                files.went.push(Went::Gone(id, card.clone()));
                Ok(())
            },
        );
        id
    }

    fn uncreate(
        &self,
        owner: &Campaign,
        made: &MadeNote,
        card: Option<&SavedCard>,
    ) -> Result<(), String> {
        let (campaign, index) = self.fresh()?;
        if campaign != *owner {
            return Err("Open the campaign of this note first.".into());
        }
        made_unchanged(&campaign.path, made)?;
        let waits = match card {
            Some(SavedCard::World(_)) => self.npc_waits[0].then_some("the World page"),
            Some(SavedCard::Lookup(_)) => self.npc_waits[1].then_some("Lookup"),
            _ => None,
        };
        if let Some(place) = waits {
            return Err(format!(
                "{place} still holds another NPC. Save it, or dismiss its result, first. The note stays."
            ));
        }
        let card = match card {
            Some(SavedCard::Canvas(placement)) => placement.current(),
            _ => None,
        };
        let target = Target::made(made, &index)?;
        let placement = target.unused(&campaign, &index, &self.texts, None, card)?;
        unmake_checked(&campaign, made, placement).map_err(UnmakeError::reason)
    }

    pub fn delete(&mut self, note: &Note) {
        if let Err(used) = self.try_delete(note) {
            self.read_again(&note.path);
            self.acts.refuse(used.why);
            let Some(index) = &self.index else { return };
            for path in used.links.iter().take(3) {
                if let Some(at) = index.at_path(path) {
                    let id = index.items[at].entry.id;
                    self.acts
                        .offer(format!("Open {path}"), move |files| files.show = Some(id));
                }
            }
            if used.links.len() > 1 {
                let list = used.links.join("\n");
                self.acts.offer("Copy file list", move |files| {
                    files.copy = Some(list.clone())
                });
            }
        }
    }

    fn try_delete(&mut self, note: &Note) -> Result<(), InUse> {
        let (campaign, index) = self.fresh()?;
        let entry = &index.items[note.current(&index)?].entry;
        let path = writable(&campaign.path, &note.path)?;
        Target::of(entry, &index).unused(&campaign, &index, &self.texts, None, None)?;
        let text = index
            .read_as_seen(&note.path)?
            .filter(|text| crate::lookup::text_hash(text) == note.seen)
            .ok_or_else(|| note.changed())?;
        let change = batch::Change {
            path: path.clone(),
            before: Some(text.into_bytes()),
            after: None,
        };
        let act: batch::FileAct = batch::FileAct::write(vec![change])?;
        let object = Self::object(&campaign, note.id);
        self.watch.keep(&object, [(path, None)]);
        self.wrote(&campaign, &note.path);
        self.went.push(Went::Gone(note.id, None));
        let Note { id, name, path, .. } = note.clone();
        self.acts.done(
            object,
            format!("Deleted “{name}”. Splat removed {path}."),
            format!("Undo delete {name}"),
            move |files| {
                let (campaign, index) = files.fresh()?;
                writable(&campaign.path, &path)?;
                if let Some(at) = index.position(id) {
                    let other = &index.items[at].entry.path;
                    return Err(format!(
                        "{other} already holds this note. Nothing was restored."
                    ));
                }
                act.undo()?;
                files.wrote(&campaign, &path);
                files.show = Some(id);
                Ok(())
            },
        );
        Ok(())
    }

    /// Renames the note, its file and the links to it. `keep_alias` keeps the old name findable.
    pub fn submit_rename(&mut self, keep_alias: bool) {
        let Some(rename) = self.rename.clone() else {
            return;
        };
        let moved = self.fresh().and_then(|(campaign, index)| {
            let to = rename.path(&index)?;
            self.move_file(&campaign, &index, &rename.note, &to, Some(keep_alias))
        });
        match moved {
            Ok(()) => (self.rename, self.error) = (None, None),
            Err(why) => {
                self.read_again(&rename.note.path);
                self.error = Some(why);
            }
        }
    }

    /// Gives the file the name of its note.
    pub fn rename_file(&mut self, note: &Note) {
        let moved = self.fresh().and_then(|(campaign, index)| {
            let to = renamed_path(&note.path, &note.name).ok_or_else(|| note.changed())?;
            self.move_file(&campaign, &index, note, &to, None)
        });
        if let Err(why) = moved {
            self.read_again(&note.path);
            self.acts.refuse(why);
        }
    }

    fn move_file(
        &mut self,
        campaign: &Campaign,
        index: &ContentIndex,
        note: &Note,
        to: &str,
        retitle: Option<bool>,
    ) -> Result<(), String> {
        writable(&campaign.path, &note.path)?;
        let at = note.current(index)?;
        let target = Target::of(&index.items[at].entry, index);
        if self.texts.protects(&target, campaign.id) {
            return Err(target.draft_refusal());
        }
        let file = sessions_folder(campaign, index).join(timeline::FILE);
        if retitle.is_some() && target.placed(&file, Some(&note.name)) {
            let file = timeline::FILE;
            return Err(format!("{file} links to this note. Remove the link first."));
        }
        let plan = plan_move(campaign, index, at, to, retitle)?;
        if crate::lookup::text_hash(&plan.before) != note.seen {
            return Err(note.changed());
        }
        if self.texts.writing_files(campaign.id, plan.edits.paths()) {
            return Err("Save or discard the unsaved text in the linked notes first.".into());
        }
        let Plan {
            before,
            after,
            edits,
        } = plan;
        move_retitled(&campaign.path, &note.path, to, &before, &after)?;
        self.texts.moved(campaign, Some(note.id), to);
        let moved = Moved {
            from: note.path.clone(),
            to: to.to_owned(),
            retitled: retitle.is_some(),
            links: edits.write(|| Ok(()))?,
            before,
            after,
        };
        self.keep_move(campaign, note.id, moved);
        Ok(())
    }

    fn keep_move(&mut self, campaign: &Campaign, from: Uuid, moved: Moved) {
        let id = if from == note_id(&moved.from) {
            note_id(&moved.to)
        } else {
            from
        };
        self.moved_files(campaign, &moved);
        self.went.push(Went::Moved { from, to: id });
        let object = Self::object(campaign, id);
        let file = campaign.path.join(&moved.to);
        self.watch
            .keep(&object, [(file, Some(moved.after.clone()))]);
        let label = if moved.retitled {
            format!("Undo rename {}", path_and_stem(&moved.to).1)
        } else {
            "Undo rename file".to_owned()
        };
        let list = (moved.links.report.len() > 1).then(|| moved.links.report.words());
        let (words, kept) = (moved.words(), object.clone());
        self.acts.done(object, words, label, move |files| {
            let campaign = files.campaign.clone().ok_or("Open the campaign first.")?;
            let left = moved.undo(&files.texts, &campaign, from)?;
            files.moved_files(&campaign, &moved);
            files.went.push(Went::Moved { from: id, to: from });
            if let Some(words) = left {
                files.acts.say(&kept, words);
            }
            Ok(())
        });
        if let Some(list) = list {
            self.acts.offer("Copy file list", move |files| {
                files.copy = Some(list.clone())
            });
        }
    }

    fn moved_files(&mut self, campaign: &Campaign, moved: &Moved) {
        for path in moved.links.paths().chain([&*moved.from, &*moved.to]) {
            if splat::content::is_note_file(Path::new(path)) {
                self.reload.add(Changed::note(campaign.id, path));
            }
        }
    }
}

struct Plan {
    before: String,
    after: String,
    edits: PlannedEdits,
}

/// A file that moved, and the links that followed it.
struct Moved {
    from: String,
    to: String,
    before: String,
    after: String,
    retitled: bool,
    links: LinkEdits,
}

impl Moved {
    fn words(&self) -> String {
        let (from, to) = (path_and_stem(&self.from).1, path_and_stem(&self.to).1);
        let mut words = if self.retitled {
            format!("Renamed “{from}” to “{to}”. Moved the file to {}.", self.to)
        } else {
            format!("The file is now {to}.md.")
        };
        let boards = self.links.canvases();
        match self.links.files() - boards {
            0 => {}
            1 => words.push_str(" Links in 1 file now name it."),
            files => words.push_str(&format!(" Links in {files} files now name it.")),
        }
        match boards {
            0 => {}
            1 => words.push_str(" Updated 1 canvas."),
            _ => words.push_str(&format!(" Updated {boards} canvases.")),
        }
        if let Some(first) = self.links.report.details().next() {
            words.push_str(&format!(" {first}"));
            match self.links.report.len() - 1 {
                0 => {}
                rest => words.push_str(&format!(" {rest} more.")),
            }
        }
        words
    }

    /// Moves the file back, then gives each linking file its words back. The answer names the
    /// files that keep the new name.
    fn undo(
        &self,
        texts: &texts::Texts,
        campaign: &Campaign,
        id: Uuid,
    ) -> Result<Option<String>, String> {
        let paths = self.links.paths().chain([self.to.as_str()]);
        if texts.writing_files(campaign.id, paths) {
            return Err("Save or discard the unsaved note text before Undo.".into());
        }
        move_retitled(
            &campaign.path,
            &self.to,
            &self.from,
            &self.after,
            &self.before,
        )?;
        let report = match self.links.undo() {
            Ok((_, report)) | Err(report) => report,
        };
        texts.moved(campaign, Some(id), &self.from);
        Ok((report.len() > 0).then(|| report.words()))
    }
}

/// The renamed note's new words and the edits of every file that links to it.
fn plan_move(
    campaign: &Campaign,
    index: &ContentIndex,
    at: usize,
    to: &str,
    retitle: Option<bool>,
) -> Result<Plan, String> {
    let entry = &index.items[at].entry;
    let from = entry.path.as_str();
    let changed =
        |path: &str| format!("{path} changed while the files were checked. Nothing was renamed.");
    let before = index.read_as_seen(from)?.ok_or_else(|| changed(from))?;
    let (old_path, old_stem) = path_and_stem(from);
    let (new_path, new_stem) = path_and_stem(to);
    let mut links = MovedLinks {
        index,
        at,
        old_path,
        old_stem,
        new_path,
        new_stem,
        bare: index.names_only(new_stem, at),
        sources: HashMap::from([(to.to_owned(), NoteFile::of(entry))]),
    };
    let mut linking = Vec::new();
    let mut kept = Vec::new();
    for source in index.linking_candidates(&old_stem.to_lowercase()) {
        let item = &index.items[source];
        let path = item.entry.path.as_str();
        if path == from || !item.is_campaign_file() || links.sources.contains_key(path) {
            continue;
        }
        let in_properties = item
            .entry
            .fields
            .iter()
            .any(|(key, value)| match key.as_str() {
                Some("splat_world") if item.entry.kind == "world" => {
                    uses::world_references(value).any(|value| links.names_in_properties(value))
                }
                Some("tags" | "tag" | "aliases" | "alias") => false,
                _ => links.names_in_properties(value),
            });
        if in_properties && retitle.is_some() {
            return Err(format!(
                "{path} uses {old_stem} as a name. Change it to [[{old_stem}]] before renaming the note."
            ));
        }
        let mut keep = |reason: String| {
            kept.push(Kept {
                path: path.to_owned(),
                reason,
            });
        };
        if in_properties && index.items[at].is_note() {
            keep(format!(
                "Its properties name {old_stem} without a link. Change them to {new_stem} in Obsidian."
            ));
        }
        links
            .sources
            .insert(path.to_owned(), NoteFile::of(&item.entry));
        match index.read_as_seen(path) {
            Ok(Some(text)) => linking.push(Linking {
                root: campaign.path.clone(),
                path: path.to_owned(),
                text,
            }),
            Ok(None) => return Err(changed(path)),
            Err(reason) => keep(reason),
        }
    }
    linking.push(Linking {
        root: campaign.path.clone(),
        path: to.to_owned(),
        text: before.clone(),
    });
    let link = |path: &str, name: &str| links.link(name, links.sources.get(path));
    let markdown = |path: &str, destination: &str| links.markdown(path, destination);
    let renames = Renames {
        link: &link,
        markdown: Some((&markdown, new_stem)),
    };
    let mut edits = LinkEdits::plan(linking, kept, renames);
    links.timeline(campaign, &mut edits);
    canvas::plan(&campaign.path, from, to, entry.id, &mut edits);
    let own = edits.take_after(&campaign.path, to);
    let mut after = own.unwrap_or_else(|| before.clone());
    if let Some(keep_alias) = retitle {
        after = retitled(&after, &index.items[at], new_stem, to)?;
        if keep_alias {
            after = fields::keep_alias(&after, &entry.name)?;
        }
    }
    Ok(Plan {
        before,
        after,
        edits,
    })
}

fn retitled(text: &str, item: &Item, name: &str, to: &str) -> Result<String, String> {
    let old = &item.entry.name;
    let mut after = splat_content::normalise_line_endings(text).into_owned();
    let body = sessions::split_note(&after)
        .map_or_else(|| after.trim_start_matches('\u{feff}'), |(_, body)| body)
        .trim_start_matches('\n');
    let first = body.lines().next().unwrap_or_default().trim_end();
    if (first.strip_prefix("# ")).is_some_and(|title| title.trim().eq_ignore_ascii_case(old)) {
        let start = after.len() - body.len();
        after.replace_range(start..start + first.len(), &format!("# {name}"));
    }
    if !item.is_note() {
        after = patch_fields(&after, &[("splat_name", Some(name.to_owned().into()))])?;
        let changed = Entry::parse(to, &after)?;
        if changed.id != item.entry.id || changed.name != name {
            let path = &item.entry.path;
            return Err(format!("Splat could not change the name in {path}."));
        }
    }
    Ok(after)
}

struct MovedLinks<'a> {
    index: &'a ContentIndex,
    at: usize,
    old_path: &'a str,
    old_stem: &'a str,
    new_path: &'a str,
    new_stem: &'a str,
    bare: bool,
    sources: HashMap<String, NoteFile>,
}

pub(super) fn path_and_stem(path: &str) -> (&str, &str) {
    let path = path
        .rsplit_once('.')
        .filter(|(_, ext)| ext.eq_ignore_ascii_case("md"))
        .map_or(path, |(base, _)| base);
    (path, path.rsplit('/').next().unwrap_or(path))
}

impl MovedLinks<'_> {
    fn resolves(&self, name: &str, from: Option<&NoteFile>) -> bool {
        matches!(self.index.resolve_link(name, from), Go::Item(at, _) if at == self.at)
    }

    fn link(&self, name: &str, from: Option<&NoteFile>) -> Option<String> {
        let written = name.trim();
        let (bare, md) = match written.len().checked_sub(3) {
            Some(cut)
                if written.is_char_boundary(cut) && written[cut..].eq_ignore_ascii_case(".md") =>
            {
                written.split_at(cut)
            }
            _ => (written, ""),
        };
        let by_path = self.old_path.contains('/') && same_name(bare, self.old_path);
        let relative = RelativePath::wiki(written);
        if bare.is_empty()
            || !(by_path || relative.is_some() || same_name(bare, self.old_stem))
            || !self.resolves(written, from)
        {
            return None;
        }
        if let Some(relative) = relative {
            let (prefix, stem) = relative.path.rsplit_once('/')?;
            return same_name(stem, self.old_stem)
                .then(|| format!("{prefix}/{}{md}", self.new_stem));
        }
        let new = if by_path || !self.bare {
            self.new_path
        } else {
            self.new_stem
        };
        Some(format!("{new}{md}"))
    }

    fn timeline(&self, campaign: &Campaign, edits: &mut PlannedEdits) {
        let Some(folder) = &self.index.timeline_folder else {
            return;
        };
        let file = folder.join(timeline::FILE);
        if matches!(file.try_exists(), Ok(false)) {
            return;
        }
        let (root, path) = match file.strip_prefix(&campaign.path) {
            Ok(relative) => (
                campaign.path.as_path(),
                relative.to_string_lossy().into_owned(),
            ),
            Err(_) => (folder.as_path(), timeline::FILE.to_owned()),
        };
        let edit = read_note(root, &path).and_then(|before| {
            if !before.contains("[[") {
                return Ok(None);
            }
            let source = indexed_path(&campaign.path, &file);
            let from = NoteFile::new(note_id(&source), &source);
            timeline::parse(&before)?;
            let after = timeline::formats::map_check_words(&before, |words| {
                rename_links_with(words, |name| self.link(name, Some(&from))).0
            });
            Ok(after.map(|after| (before, after)))
        });
        edits.include(root, path, edit);
    }

    fn markdown(&self, path: &str, destination: &str) -> bool {
        let Some(from) = self.sources.get(path) else {
            return false;
        };
        match self.index.relative_link(destination, Some(from)) {
            Some(RelativeLink::Note(at, _)) => at == self.at,
            Some(RelativeLink::Name(name, _)) => {
                same_name(path_and_stem(&name).1, self.old_stem) && self.resolves(&name, Some(from))
            }
            _ => false,
        }
    }

    fn names_in_properties(&self, value: &Value) -> bool {
        match value {
            Value::String(words) => {
                !words.contains("[[")
                    && same_name(words.trim(), self.old_stem)
                    && self.index.world_value_target(value) == Some(self.at)
            }
            Value::Sequence(values) => values.iter().any(|value| self.names_in_properties(value)),
            Value::Mapping(map) => map.values().any(|value| self.names_in_properties(value)),
            Value::Tagged(tagged) => self.names_in_properties(&tagged.value),
            _ => false,
        }
    }
}

pub fn valid_note_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains([
            '/', '\\', ':', '*', '?', '"', '<', '>', '|', '#', '^', '[', ']',
        ])
}

pub fn renamed_path(path: &str, name: &str) -> Option<String> {
    let name = name.trim();
    let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
    let to = path_in(folder, name);
    (valid_note_name(name) && to != path && crate::library::note_path_rule(&to).is_none())
        .then_some(to)
}

fn move_retitled(
    root: &Path,
    from: &str,
    to: &str,
    before: &str,
    after: &str,
) -> Result<(), String> {
    writable(root, from)?;
    move_note(root, from, to, before)?;
    if before == after {
        return Ok(());
    }
    crate::link_rename::write(root, to, before, after)
        .map(drop)
        .map_err(|reason| match move_note(root, to, from, before) {
            Ok(()) => format!("{from} kept its name. {reason}"),
            Err(why) => format!("Check {from} and {to}. {reason} {why}"),
        })
}

/// Moves a file to a free path while it holds the words that Splat read.
fn move_note(root: &Path, from: &str, to: &str, expected: &str) -> Result<(), String> {
    let source = crate::library::note_path(root, from)?;
    let target = crate::library::note_path(root, to)?;
    if read_note(root, from)? != expected {
        return Err(batch::Refusal::Changed.words(Path::new(from)));
    }
    let exists = || batch::Refusal::Exists.words(Path::new(to));
    if fs::symlink_metadata(&target).is_ok() {
        return Err(exists());
    }
    let failed = |error: std::io::Error| match error.kind() {
        std::io::ErrorKind::AlreadyExists => exists(),
        _ => file_fault::FileFault::write(from, &error).message(),
    };
    let unsupported = |error: &std::io::Error| {
        error.kind() == std::io::ErrorKind::Unsupported
            || matches!(
                error.raw_os_error(),
                Some(libc::EINVAL | libc::ENOSYS | libc::EOPNOTSUPP)
            )
    };
    match batch::move_new(&source, &target) {
        Err(error) if unsupported(&error) => {}
        moved => return moved.map_err(failed),
    }
    // Some file systems cannot rename without replacing: link the new name, then drop the old.
    if let Err(error) = batch::link_new(&source, &target) {
        return Err(
            if unsupported(&error) || error.raw_os_error() == Some(libc::EPERM) {
                "Splat cannot rename files safely in this folder, so nothing was moved.".into()
            } else {
                failed(error)
            },
        );
    }
    let seen = batch::Print::of(expected.as_bytes());
    let Err(reason) = batch::remove_seen(&source, &seen) else {
        return Ok(());
    };
    match batch::remove_seen(&target, &seen) {
        Ok(_) => Err(reason.words(Path::new(from))),
        Err(_) => Err(format!(
            "Splat could remove neither {from} nor {to}. Compare the files. Delete {to} in your file manager only if both files are the same."
        )),
    }
}
