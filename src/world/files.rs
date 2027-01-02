//! The files of World notes: create, rename, move and delete, each with its Undo. An act looks at
//! the campaign's files again before it writes.
use super::{file_fault::read_note, *};
use crate::{
    design::Acts,
    link_rename::{
        self, Asked, Follows, Kept, LinkEdits, LinkReport, Linking, OwnWords, Place, PlannedEdits,
        Renames, Returns, Seen, Shows, To,
    },
    lookup::{Changed, GeneratedCard, NoteFile},
};
use splat::content::{
    Requirements,
    links::{LinkText, NOTE_LINK, RelativePath, fold, percent_decoded, same_name, with_edits},
    uses::{self, UseTarget},
};
use std::collections::{BTreeMap, BTreeSet};

/// The files of each result, as its act left them. `None` is a file that the act removed.
#[derive(Default)]
pub struct Watch(HashMap<String, Vec<(PathBuf, Option<batch::Print>)>>);

impl Watch {
    pub(super) fn forget(&mut self, object: &str) {
        self.0.remove(object);
    }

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

/// The campaign and the note of a result’s object, and the rest of its words.
pub fn act_parts(object: &str) -> Option<(Uuid, Option<Uuid>, &str)> {
    let (campaign, rest) = object.split_once('/')?;
    let (note, part) = rest.split_once('/').unwrap_or((rest, ""));
    let note = Uuid::parse_str(note).ok();
    let part = if note.is_some() { part } else { rest };
    Some((Uuid::parse_str(campaign).ok()?, note, part))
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
        if !edit::editable_text(item, index) || !item.is_private() {
            return None;
        }
        Self::seen(item)
    }

    /// A Library entry of the campaign. Its links go by the name of its file, so the file must have
    /// the name of the entry.
    pub fn of_entry(index: &ContentIndex, id: Uuid, path: &str) -> Option<Self> {
        let item = &index.items[index.at_file(id, path)?];
        if !own_entry(item) || path_and_stem(path).1 != item.entry.name {
            return None;
        }
        Self::seen(item)
    }

    fn seen(item: &Item) -> Option<Self> {
        Some(Self {
            id: item.entry.id,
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
                (edit::editable_text(item, index) || own_entry(item))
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

/// An entry of the campaign that the Library keeps: World and Encounters have their own notes.
fn own_entry(item: &Item) -> bool {
    let entry = &item.entry;
    item.is_private()
        && crate::lookup::is_content(entry)
        && !item.is_note()
        && entry.kind != "world"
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

/// Why a note stays, and the files that link to it when a delete can make those links text.
struct InUse {
    why: String,
    links: Vec<String>,
}

impl From<String> for InUse {
    fn from(why: String) -> Self {
        let links = Vec::new();
        Self { why, links }
    }
}

/// What a link to a note can name.
#[derive(Clone)]
pub struct Target {
    pub id: Uuid,
    pub path: String,
    targets: Vec<UseTarget>,
    locations: HashSet<String>,
    undo_scene: Option<Arc<SceneLink>>,
}

impl Target {
    pub fn of(entry: &Entry, index: &ContentIndex) -> Self {
        let own = |name: &String| {
            index
                .place_named(name)
                .is_some_and(|place| place.id == entry.id)
        };
        let names = ContentIndex::location_names(entry).map(str::to_lowercase);
        let mut target = Self::for_links(entry);
        target.locations = names.filter(own).collect();
        // A session note outside the campaign counts to the path on the disk.
        let file = index
            .campaign
            .as_ref()
            .map(|own| own.path.join(&entry.path));
        let file = file.as_deref().and_then(Path::to_str);
        let names = &mut target.targets;
        names.extend(file.map(|file| UseTarget::Name(fold(file.trim_end_matches(".md")))));
        target
    }

    pub(super) fn made(made: &MadeNote, index: &ContentIndex) -> Result<Self, String> {
        Self::created(made.id, &made.relative, index)
    }

    fn created(id: Uuid, path: &str, index: &ContentIndex) -> Result<Self, String> {
        let at = index
            .at_file(id, path)
            .filter(|&at| index.items[at].is_private())
            .ok_or_else(|| format!("Splat cannot find {path}. Press F5 and try again."))?;
        Ok(Self::of(&index.items[at].entry, index))
    }

    pub fn for_links(entry: &Entry) -> Self {
        Self {
            locations: HashSet::new(),
            id: entry.id,
            path: entry.path.clone(),
            targets: UseTarget::of_entry(entry),
            undo_scene: None,
        }
    }

    fn names(&self, uses: &[UseTarget]) -> bool {
        uses.iter().any(|target| self.targets.contains(target))
    }

    /// The words that a file has when it can use the note.
    fn needles(&self) -> impl Iterator<Item = String> {
        self.targets.iter().filter_map(|target| match target {
            UseTarget::Id(id) => Some(id.to_string()),
            UseTarget::Key(name) | UseTarget::Name(name) => Some(name.to_lowercase()),
            UseTarget::Anything => None,
        })
    }

    /// Whether the entry can need the note by its ID or key, and not by a link.
    fn required(&self, entry: &Entry) -> bool {
        match splat::content::required_references(entry) {
            Requirements::Known(references) => references
                .iter()
                .any(|reference| self.names(&[UseTarget::of_reference(reference)])),
            Requirements::Unknown(_) => true,
        }
    }

    /// Refuses when another file holds the same note.
    fn single(&self, index: &ContentIndex) -> Result<(), String> {
        let copies = index.duplicate_world.get(&self.path);
        if copies.is_some_and(|copies| copies[0].needs_library()) {
            return Err(crate::content_workspace::DuplicateCopy::CHECK_LIBRARY.into());
        }
        let other = copies.and_then(|copies| copies.iter().find(|copy| copy.path() != self.path));
        other.map_or(Ok(()), |other| {
            let other = other.path();
            Err(format!(
                "{other} is a second copy of this note. Both files stay."
            ))
        })
    }

    pub fn at_place(&self, words: &str) -> bool {
        self.locations.contains(&words.trim().to_lowercase())
    }

    /// `text`: a whole file, or its properties alone.
    fn linked(&self, path: &str, text: &str) -> bool {
        let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        self.names(&uses::of_file(text, folder, None))
    }

    /// A note body, scene or card has links but no properties.
    pub fn linked_in_body(&self, path: &str, words: &str) -> bool {
        let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        self.names(&uses::of_body(words, folder, None))
    }

    pub fn source(&self, path: &str, words: &str) -> bool {
        path == self.path
            || words.contains(&self.id.to_string())
            || self.linked(path, words)
            || Entry::parse(path, words)
                .is_ok_and(|entry| self.names(&uses::of_file("", "", Some(&entry))))
    }

    pub fn in_draft(&self, draft: &texts::DraftUse) -> bool {
        if let texts::DraftPart::Scene { id, .. } = draft.part {
            let undo = self.undo_scene.as_ref();
            return !undo.is_some_and(|scene| scene.matches(id, &draft.words))
                && self.linked_in_body(&draft.path, &draft.words);
        }
        draft.note == Some(self.id)
            || self.at_place(&draft.words)
            || self.source(&draft.path, &draft.words)
            || self.names(&uses::world_targets(&draft.words.as_str().into()))
    }

    /// Checks that nothing uses the note, so that its file can go. `host` is the file that goes
    /// back in the same act to its words from before the note. The answer is the canvas card to
    /// remove with it.
    pub(super) fn unused(
        &self,
        campaign: &Campaign,
        index: &ContentIndex,
        texts: &texts::Texts,
        host: Option<&str>,
        card: Option<Arc<batch::FileAct>>,
    ) -> Result<Option<batch::Change>, String> {
        let unsaved = texts.unsaved_file(Some(self), index, campaign.id, &HashSet::new());
        if let Some(draft) = unsaved {
            return Err(draft.refusal(&self.path, "Undo", None));
        }
        texts.guard_roster(self.id)?;
        self.single(index)?;
        let skip = |path: &str| path == self.path || host == Some(path);
        let mut links = BTreeSet::new();
        for needle in self.needles() {
            for at in index.linking_candidates(&needle) {
                let entry = &index.items[at].entry;
                let path = entry.path.split(".md#").next().unwrap_or(&entry.path);
                if skip(path) || links.contains(path) {
                    continue;
                }
                let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
                let uses = uses::of_body(&entry.body, folder, Some(entry));
                if self.names(&uses)
                    || index.items[at]
                        .session_links
                        .as_deref()
                        .is_some_and(|front| self.linked(path, front))
                {
                    links.insert(path.to_owned());
                } else if uses.contains(&UseTarget::Anything) || !entry.flags.is_empty() {
                    return Err(format!("{path} may use this note. Check that file first."));
                }
            }
        }
        let faulty = index
            .items
            .iter()
            .filter(|item| item.property_fault().is_some());
        let broken = faulty.map(|item| item.entry.path.as_str());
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
            let notes = splat::content::read_campaign(&folder, Some(campaign.id))?;
            if notes.other_campaigns.check_destination("").is_ok() {
                let users = self.targets.iter().flat_map(|target| notes.users(target));
                links.extend(users.map(|path| indexed_path(&campaign.path, &folder.join(path))));
            }
        }
        if let Some(file) = own_timeline(campaign, &folder) {
            let own = indexed_path(&campaign.path, &file);
            if fs::read_to_string(&file).is_ok_and(|text| self.linked(&own, &text))
                || self.placed(&file, None)
            {
                links.insert(own);
            }
        }
        if let Some(first) = links.first() {
            return Err(match links.len() {
                1 => format!("{first} links to this note. Remove the link first."),
                n => format!(
                    "{n} files link to {}. Remove those links first, starting with {first}.",
                    self.path
                ),
            });
        }
        let boards = crate::canvas::stamps(&campaign.path)?;
        crate::canvas::check_removal(&campaign.path, self, &boards, card)
    }

    /// The note and every file that changes with it must still be ours,
    /// and none of those files can have unsaved words.
    fn settled(
        &self,
        texts: &texts::Texts,
        index: &ContentIndex,
        campaign: &Campaign,
        edits: &PlannedEdits,
        writes: &[&str],
        action: &str,
    ) -> Result<(), String> {
        check_linked(
            campaign,
            &[&self.path],
            edits.changes().map(|(file, _)| file),
        )?;
        for path in writes {
            index.other_campaigns.check_destination(path)?;
        }
        let writes = writes.iter().copied().collect();
        match texts.unsaved_file(Some(self), index, campaign.id, &writes) {
            Some(draft) => Err(draft.refusal(&self.path, action, Some(&writes))),
            None => Ok(()),
        }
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

impl texts::Named for Target {
    fn in_draft(&self, draft: &texts::DraftUse) -> bool {
        Self::in_draft(self, draft)
    }

    fn in_text(&self, id: Uuid, path: &str, words: &str) -> bool {
        id == self.id || path == self.path || self.linked_in_body(path, words)
    }
}

impl texts::Unsaved {
    fn next_step(&self) -> &'static str {
        match self.part {
            texts::DraftPart::Log(texts::Place::World) => {
                "Open the note in World to add or discard the Log line."
            }
            texts::DraftPart::Log(texts::Place::Lookup) => {
                "Open the note in Lookup to add or discard the Log line."
            }
            _ => "Save or discard them first.",
        }
    }

    /// With no writes, Undo of creation needs the note to be unused. Otherwise a scene
    /// can also block the act because it would change the session file under that scene.
    fn refusal(&self, target: &str, action: &str, writes: Option<&HashSet<&str>>) -> String {
        let path = self.path.as_str();
        if let texts::DraftPart::Scene { label, .. } = &self.part {
            if path.is_empty() {
                return format!(
                    "{target} stays because the unfinished scene {label} links to it. Restore the session and remove the link in Scene, then try {action} again."
                );
            }
            let scene = format!("the unfinished scene {label} ({path})");
            if writes.is_some_and(|files| files.contains(path)) {
                return format!(
                    "To change {target}, Splat must also change the session file for {scene}. Open Scene and add the scene to the plan or clear the field, then try {action} again."
                );
            }
            return format!(
                "{target} stays because {scene} links to it. Remove the link in Scene, then try {action} again."
            );
        }
        if writes.is_some() && !path.is_empty() {
            return format!("{path} has unsaved words. {}", self.next_step());
        }
        let place = if path.is_empty() || path == target {
            String::new()
        } else {
            format!(" in {path}")
        };
        format!(
            "{target} stays because you have unsaved changes{place}. {}",
            self.next_step()
        )
    }
}

/// Undo can restore an exact link in the original Session folder even when
/// a new scan does not see that file. Check each actual root before the move.
fn check_linked<'a>(
    campaign: &Campaign,
    local: &[&str],
    edits: impl Iterator<Item = &'a Linking>,
) -> Result<(), String> {
    let mut roots = BTreeMap::<&Path, Vec<&Path>>::new();
    roots
        .entry(&campaign.path)
        .or_default()
        .extend(local.iter().map(Path::new));
    for file in edits {
        roots
            .entry(&file.root)
            .or_default()
            .push(Path::new(file.relative()));
    }
    for (root, files) in roots {
        splat::content::check_campaign_files(root, campaign.id, files.into_iter())?;
    }
    Ok(())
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
    /// How many notes use the old name without a link.
    pub unlinked: usize,
}

impl Rename {
    pub fn new(note: Note, index: &ContentIndex) -> Self {
        // A name that leads to two notes stays with the other one.
        let at = index.at_file(note.id, &note.path);
        let at = at.filter(|at| index.names_only(&note.name, *at));
        let unlinked = at.map_or(0, |at| {
            super::related::named_without_link(&index.items[at], index)
        });
        let words = note.name.clone();
        Self {
            note,
            words,
            unlinked,
        }
    }

    /// The old name stays as an alias when notes need it to lead here. Capitals make no other name.
    pub fn keeps_name(&self) -> bool {
        self.unlinked > 0 && !same_name(self.words.trim(), &self.note.name)
    }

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

/// A checked destination for the text of a canvas card.
pub struct CardNote<'a> {
    relative: &'a str,
    path: PathBuf,
    title: &'a str,
}

impl<'a> CardNote<'a> {
    pub fn with_text(self, words: &str, heading: Option<&str>) -> (&'a str, batch::Change) {
        let words = splat_content::normalise_line_endings(words);
        let details = if heading == Some(self.title) {
            words.split_once('\n').map_or("", |(_, rest)| rest)
        } else {
            &words
        };
        let note = batch::Change {
            path: self.path,
            before: None,
            after: Some(plain_body(self.title, details).into_bytes()),
        };
        (self.relative, note)
    }
}

/// A link inserted by Create in an unsent scene. Undo restores the exact previous words.
pub struct SceneLink {
    pub session: Uuid,
    pub before: String,
    pub after: String,
}

impl SceneLink {
    pub fn matches(&self, session: Uuid, words: &str) -> bool {
        self.session == session && self.after == words
    }
}

/// A note that the DM starts: a type from the New menu, or `note` with a type to choose.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct NewForm {
    /// Tells the fields of this form from those of the form before it.
    pub id: Uuid,
    pub kind: String,
    pub name: String,
    pub note_type: String,
    pub place: Option<SuggestedPlace>,
    /// Only a fresh suggestion can be closed without a discard. Recovered and submitted
    /// forms belong to the DM, even when the suggested name was accepted unchanged.
    #[serde(skip)]
    given: Option<(String, Option<Uuid>)>,
    #[serde(skip)]
    pub focus_name: bool,
    /// The DM asked for the note without a name.
    #[serde(skip)]
    pub tried: bool,
}

impl NewForm {
    pub fn new(kind: &str, name: &str, place: Option<SuggestedPlace>) -> Self {
        Self {
            id: Uuid::new_v4(),
            kind: kind.to_owned(),
            name: name.to_owned(),
            note_type: String::new(),
            given: Some((name.to_owned(), place.as_ref().map(|place| place.location))),
            place,
            focus_name: true,
            tried: false,
        }
    }

    pub fn submitted(mut self) -> SavedCard {
        self.given = None;
        self.focus_name = true;
        SavedCard::Form(Box::new(self))
    }

    /// Whether the form stays until Create or Discard.
    pub fn touched(&self) -> bool {
        !self.note_type.is_empty()
            || self.given.as_ref().is_none_or(|(name, place)| {
                self.name != *name || self.place.as_ref().map(|place| place.location) != *place
            })
    }

    pub fn title(&self) -> &str {
        match self.name.trim() {
            "" => "New note",
            name => name,
        }
    }

    pub fn world_type(&self) -> WorldType {
        WorldType::from_words(if self.kind == "note" {
            &self.note_type
        } else {
            &self.kind
        })
    }
}

/// What Undo gives back when it removes a new note.
#[derive(Clone)]
pub enum SavedCard {
    Form(Box<NewForm>),
    World(GeneratedCard),
    Lookup(GeneratedCard),
    Canvas(crate::canvas::Placement),
    Scene(Arc<SceneLink>),
}

/// A note that a file act took away, moved or brought back.
pub enum Went {
    Gone(Uuid, Option<SavedCard>),
    Moved {
        from: (Uuid, String),
        to: (Uuid, String),
    },
}

#[derive(Default)]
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
    /// One creation form, open or held, including one restored by Undo.
    pub form: Option<NewForm>,
}

impl Files {
    pub fn new(texts: texts::Texts) -> Self {
        Self {
            texts,
            ..Default::default()
        }
    }

    pub fn follow(
        &mut self,
        campaign: Option<&Campaign>,
        index: Option<&Arc<ContentIndex>>,
        written: bool,
    ) {
        let place = campaign.map(Campaign::place);
        let index = index.filter(|index| index.campaign.as_ref().map(Campaign::place) == place);
        let generation = |index: Option<&Arc<ContentIndex>>| index.map(|index| index.generation());
        let moved = generation(self.index.as_ref()) != generation(index);
        if self.campaign.as_ref().map(Campaign::place) != place {
            self.campaign = campaign.cloned();
            self.acts.campaign(campaign.map(|campaign| campaign.id));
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

    /// Whether the result of `object` shows beside the note `open`. The World page shows the
    /// deleted notes too.
    pub fn shows_act(&self, object: &str, open: Option<Uuid>, gone: bool) -> bool {
        let (Some((campaign, Some(note), _)), Some(own)) = (act_parts(object), &self.campaign)
        else {
            return false;
        };
        let lost = |index: &Arc<ContentIndex>| index.position(note).is_none();
        own.id == campaign && (open == Some(note) || gone && self.index.as_ref().is_some_and(lost))
    }

    fn fresh(&self) -> Result<(Campaign, Arc<ContentIndex>), String> {
        let (Some(campaign), Some(index)) = (&self.campaign, &self.index) else {
            return Err("The campaign’s notes are still loading.".into());
        };
        Ok((campaign.clone(), fresh(&self.texts, index)?))
    }

    /// The note with the words of its open text, which would save themselves in a moment.
    pub fn saved(&self, id: Uuid) -> Result<Note, String> {
        let (_, index) = self.fresh()?;
        Note::of(&index, id).ok_or_else(|| "This note changed or moved. Try again.".into())
    }

    /// A refused act shows the file as it is now.
    fn read_again(&mut self, path: &str) {
        if let Some(campaign) = &self.campaign {
            self.reload.add(Changed::note(campaign.id, path));
        }
    }

    fn refuse(&mut self, note: &Note, why: String) {
        self.acts.refuse(why);
        if let Some(campaign) = &self.campaign {
            self.acts.owned_by(Self::object(campaign, note.id));
        }
    }

    fn wrote(&mut self, campaign: &Campaign, path: &str) {
        self.texts.file_written(&campaign.path.join(path));
        self.reload.add(Changed::note(campaign.id, path));
    }

    /// Only notify readers once the caller has written the note and the canvas together.
    pub fn make_from_card(
        &mut self,
        name: &str,
        save: impl FnOnce(CardNote<'_>) -> Result<(), String>,
    ) -> Result<(), String> {
        let (campaign, index) = self.fresh()?;
        let relative = planned_entry(&campaign, Some(&index), name, &WorldType::NONE)?;
        let path = writable(&campaign.path, &relative)?;
        save(CardNote {
            relative: &relative,
            path,
            title: entry_title(name),
        })?;
        self.wrote(&campaign, &relative);
        Ok(())
    }

    /// Moves a canvas with `save`, and gives each link to it the new name. `undo`: the links of
    /// the rename that this one takes back. The words say what followed.
    pub fn move_canvas<T>(
        &mut self,
        paths: [&str; 2],
        undo: Option<&LinkEdits>,
        save: impl FnOnce() -> Result<T, String>,
    ) -> Result<(T, String, LinkEdits), String> {
        self.move_canvas_for(paths, undo, "Rename", save)
    }

    fn move_canvas_for<T>(
        &mut self,
        [from, to]: [&str; 2],
        undo: Option<&LinkEdits>,
        forward: &str,
        save: impl FnOnce() -> Result<T, String>,
    ) -> Result<(T, String, LinkEdits), String> {
        let (campaign, index) = self.fresh()?;
        let links = CanvasLinks::new(&campaign, [from, to]);
        let plan = |own: &OwnWords| -> Result<_, String> {
            let mut edits = plan_canvas(&campaign, &index, &links, own)?;
            edits.done(from);
            Ok(edits)
        };
        let stays = format!("It still links to {}.", file_name(from));
        let edits = match undo {
            Some(moved) => moved.back(&links, &stays, plan)?,
            None => plan(&OwnWords::new())?,
        };
        check_linked(
            &campaign,
            &[from, to],
            edits.changes().map(|(file, _)| file),
        )?;
        let writes = edits.paths().collect();
        let waits = (self.texts).unsaved_file(Some(&links), &index, campaign.id, &writes);
        if let Some(draft) = waits {
            let action = if undo.is_some() { "Undo" } else { forward };
            return Err(draft.refusal(from, action, Some(&writes)));
        }
        let saved = save()?;
        let links = edits.write();
        self.links_wrote(&campaign, links.paths());
        Ok((saved, Moved::followed(&links), links))
    }

    /// Undoes or redoes the rename of a canvas. `links`: what an Undo takes back. The answer names
    /// the files that stay.
    pub fn swap_canvas_name(
        &mut self,
        act: &mut Arc<batch::FileAct>,
        links: &mut Option<LinkEdits>,
    ) -> Result<String, String> {
        let name = |gone: bool| {
            let file = act.files().iter().find(|file| file.after.is_none() == gone);
            let stem = file.and_then(|file| file.path.file_stem()?.to_str());
            canvas::relative(stem.unwrap_or_default())
        };
        let (now, before) = (name(false)?, name(true)?);
        let save = || Arc::make_mut(act).swap();
        let ((), _, wrote) = self.move_canvas_for([&now, &before], links.as_ref(), "Redo", save)?;
        let kept = wrote.report.words();
        *links = links.is_none().then_some(wrote);
        Ok(kept)
    }

    /// Recheck references before taking a note off the board and out of World.
    pub fn swap_canvas(&mut self, act: &mut Arc<batch::FileAct>) -> Result<(), String> {
        let campaign = self
            .campaign
            .as_ref()
            .ok_or("Open the campaign of this canvas first.")?;
        crate::canvas::check_changes(campaign.place(), act.files())?;
        let Some(note) = act
            .files()
            .iter()
            .find(|f| splat::content::is_note_file(&f.path))
        else {
            return Arc::make_mut(act).swap();
        };
        let (campaign, index) = self.fresh()?;
        let relative = indexed_path(&campaign.path, &note.path);
        for file in act.files() {
            index
                .other_campaigns
                .check_destination(indexed_path(&campaign.path, &file.path))?;
        }
        if writable(&campaign.path, &relative)? != note.path {
            return Err("Open the campaign of this note first.".into());
        }
        let id = note_id(&relative);
        let removing = note.after.is_some();
        if removing {
            let target = Target::created(id, &relative, &index)?;
            target.unused(&campaign, &index, &self.texts, None, Some(act.clone()))?;
        }
        Arc::make_mut(act).swap()?;
        self.wrote(&campaign, &relative);
        if removing {
            self.went.push(Went::Gone(id, None));
        }
        Ok(())
    }

    /// Undo puts a removed canvas back. Redo moves it to the Trash again. `gone` is its deletion
    /// while the file is away.
    pub fn swap_removed_canvas(
        &mut self,
        act: &mut Arc<batch::FileAct>,
        gone: &mut Option<batch::DeletedNote>,
    ) -> Result<(), String> {
        let campaign = self
            .campaign
            .as_ref()
            .ok_or("Open the campaign of this canvas first.")?;
        crate::canvas::check_changes(campaign.place(), act.files())?;
        let batch::Change {
            path,
            before,
            after,
        } = &act.files()[0];
        if let Some(deleted) = gone {
            deleted.undo()?;
            let back = batch::FileAct::completed(vec![batch::Change {
                path: path.clone(),
                before: None,
                after: before.clone(),
            }]);
            (*act, *gone) = (Arc::new(back), None);
        } else {
            let seen = batch::Print::of(after.as_deref().expect("the canvas that came back"));
            let plan = batch::NoteDeletion::new(path, seen)
                .again("Remove canvas", splat_content::file_fault::shown(path))?;
            let deleted = plan.delete(path, &seen)?;
            (*act, *gone) = (Arc::new(deleted.act().clone()), Some(deleted));
        }
        Ok(())
    }

    fn object(campaign: &Campaign, note: Uuid) -> String {
        format!("{}/{note}", campaign.id)
    }

    pub fn check_form_slot(&self) -> Result<(), String> {
        if let Some(other) = &self.form {
            return Err(format!("Create or discard {} first.", other.title()));
        }
        Ok(())
    }

    /// Keeps the result of a new note.
    pub fn record(
        &mut self,
        campaign: &Campaign,
        made: MadeNote,
        mut card: Option<SavedCard>,
    ) -> Uuid {
        let (id, name, path) = (made.id, made.name.clone(), made.relative.clone());
        let object = Self::object(campaign, id);
        let file = campaign.path.join(&path);
        self.watch
            .keep(&object, [(file, Some(made.text().to_owned()))]);
        let words = match &card {
            Some(SavedCard::Canvas(_)) => format!("Created {name}."),
            _ => format!("Created “{name}”. Saved in {path}."),
        };
        let campaign = campaign.clone();
        self.acts
            .done(object, words, format!("Undo create {name}"), move |files| {
                files.uncreate(&campaign, &made, card.as_ref())?;
                // Claim the slot here. A later action need not wait for the page to follow.
                if let Some(SavedCard::Form(form)) = &card {
                    files.form = Some(form.as_ref().clone());
                }
                files.wrote(&campaign, &made.relative);
                files.went.push(Went::Gone(id, card.take()));
                Ok(())
            });
        id
    }

    fn uncreate(
        &self,
        owner: &Campaign,
        made: &MadeNote,
        card: Option<&SavedCard>,
    ) -> Result<(), String> {
        let (campaign, index) = self.fresh()?;
        if campaign.place() != owner.place() {
            return Err("Open the campaign of this note first.".into());
        }
        made_unchanged(&campaign.path, made)?;
        if matches!(card, Some(SavedCard::Form(_))) {
            self.check_form_slot()?;
        }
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
        let mut target = Target::made(made, &index)?;
        let card = match card {
            Some(SavedCard::Canvas(placement)) => placement.current(),
            Some(SavedCard::Scene(scene)) => {
                target.undo_scene = Some(scene.clone());
                None
            }
            _ => None,
        };
        let placement = target.unused(&campaign, &index, &self.texts, None, card)?;
        let batch::Change { path, after, .. } = &made.act.files()[0];
        let removed = batch::Change {
            path: path.clone(),
            before: batch::held(path, Some(after.as_bytes())).map_err(|why| why.words(path))?,
            after: None,
        };
        let changes = placement.into_iter().chain([removed]).collect::<Vec<_>>();
        crate::canvas::check_changes(campaign.place(), &changes)?;
        batch::apply(&changes)
    }

    /// Keep the same file, words and Trash choice through both questions.
    pub fn deletion(&mut self, note: &Note) -> Option<batch::NoteDeletion> {
        let campaign = self.campaign.as_ref()?;
        let read = file_fault::read_campaign_note(campaign, &note.path);
        let text = match read {
            Ok(text) if crate::lookup::text_hash(&text) == note.seen => text,
            other => {
                self.read_again(&note.path);
                self.refuse(note, other.err().unwrap_or_else(|| note.changed()));
                return None;
            }
        };
        let file = match writable(&campaign.path, &note.path) {
            Ok(file) => file,
            Err(why) => {
                self.refuse(note, why);
                return None;
            }
        };
        Some(batch::NoteDeletion::new(
            &file,
            batch::Print::of(text.as_bytes()),
        ))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn delete(&mut self, note: &Note, as_text: bool) {
        if let Some(plan) = self.deletion(note) {
            self.delete_with(note, &plan.confirmed(), as_text);
        }
    }

    /// `as_text`: each link to the note becomes the text that it shows. Without it, a note that has
    /// links stays, and the DM chooses.
    pub fn delete_with(&mut self, note: &Note, plan: &batch::NoteDeletion, as_text: bool) {
        let Err(InUse { why, links }) = self.try_delete(note, plan, as_text) else {
            return;
        };
        self.read_again(&note.path);
        self.refuse(note, why);
        if links.is_empty() {
            return;
        }
        let entries = links.iter().filter_map(|path| {
            let index = self.index.as_ref()?;
            Some((path, index.items[index.at_path(path)?].entry.id))
        });
        let entries: Vec<_> = entries.take(3).collect();
        for (path, id) in entries {
            self.acts
                .offer(format!("Open {path}"), move |files| files.show = Some(id));
        }
        self.offer_list((links.len() > 1).then(|| links.join("\n")));
        let label = if plan.permanent() {
            "Delete for good and keep the names as text"
        } else {
            "Delete and keep the names as text"
        };
        let (note, plan) = (note.clone(), plan.clone());
        self.acts.offer_removal(label, move |files| {
            files.delete_with(&note, &plan, true);
        });
    }

    fn try_delete(
        &mut self,
        note: &Note,
        plan: &batch::NoteDeletion,
        as_text: bool,
    ) -> Result<(), InUse> {
        let (campaign, index) = self.fresh()?;
        let at = note.current(&index)?;
        let file = writable(&campaign.path, &note.path)?;
        let target = Target::of(&index.items[at].entry, &index);
        target.single(&index)?;
        let own = OwnWords::new();
        let (text, edits) = plan_links(&campaign, &NoteLinks::goes(&index, at), &own, false)?;
        let writes: Vec<_> = edits.paths().collect();
        target.settled(&self.texts, &index, &campaign, &edits, &writes, "Delete")?;
        if let Some((path, why)) = edits.stays() {
            let note = &note.path;
            return Err(format!("{note} stays, because Splat cannot change {path}. {why}").into());
        }
        let named = edits.named.iter().map(String::as_str);
        let users: BTreeSet<_> = edits.paths().chain(named).map(str::to_owned).collect();
        let links = edits.into_changes();
        let changes = links.iter().map(|(file, after)| {
            Ok(batch::Change {
                path: writable(&file.root, file.relative())?,
                before: Some(file.text.clone().into_bytes()),
                after: Some(after.clone().into_bytes()),
            })
        });
        let changes = changes.collect::<Result<Vec<batch::Change>, String>>()?;
        if let Some(first) = users.first().filter(|_| !as_text) {
            let why = match users.len() {
                1 => format!("{first} links to {}.", note.name),
                n => format!("{n} files link to {}.", note.name),
            };
            let links = users.into_iter().collect();
            return Err(InUse { why, links });
        }
        let deleted = plan.delete_with(&file, &batch::Print::of(text.as_bytes()), changes)?;
        let object = Self::object(&campaign, note.id);
        self.watch.keep(&object, [(file.clone(), None)]);
        self.wrote(&campaign, &note.path);
        self.links_wrote(&campaign, links.iter().map(|(file, _)| &*file.path));
        self.went.push(Went::Gone(note.id, None));
        let Note { id, name, path, .. } = note.clone();
        let mut words = format!("Deleted “{name}”. Splat removed {path}.");
        if !users.is_empty() {
            let files = design::count(users.len(), "file keeps", "files keep");
            words.push_str(&format!(" {files} the name as text."));
        }
        let undo = format!("Undo delete {name}");
        // Keep the Undo while the path is busy, even if the DM empties the Trash.
        self.acts.checked(object, words, undo, move |files| {
            let (campaign, index) = files.fresh()?;
            check_linked(&campaign, &[&path], links.iter().map(|(file, _)| file))?;
            writable(&campaign.path, &path)?;
            if let Some(at) = index.position(id) {
                let other = &index.items[at].entry.path;
                return Err(format!(
                    "{other} already holds this note. Nothing was restored."
                ));
            }
            let writes = links.iter().map(|(file, _)| &*file.path).collect();
            let waits = files.texts.unsaved_file(None, &index, campaign.id, &writes);
            if let Some(draft) = waits {
                return Err(draft.refusal(&path, "Undo", Some(&writes)));
            }
            let mut changes = Vec::new();
            let mut report = LinkReport::default();
            for (file, after) in &links {
                let back = file.back(after).and_then(|(now, before)| {
                    Ok(batch::Change {
                        path: writable(&file.root, file.relative())?,
                        before: Some(now.into_bytes()),
                        after: Some(before.into_bytes()),
                    })
                });
                match back {
                    Ok(change) => changes.push(change),
                    Err(reason) => report.kept.push(Kept {
                        path: file.path.clone(),
                        reason,
                    }),
                }
            }
            deleted.undo_with(changes)?;
            files.wrote(&campaign, &path);
            files.links_wrote(&campaign, links.iter().map(|(file, _)| &*file.path));
            files.show = Some(id);
            files.say_kept(Self::object(&campaign, id), &report);
            Ok(())
        });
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
            self.refuse(note, why);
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
        let moved = self.make_move(campaign, index, note, to, retitle, "Rename")?;
        self.keep_move(campaign, note.id, moved);
        Ok(())
    }

    fn make_move(
        &self,
        campaign: &Campaign,
        index: &ContentIndex,
        note: &Note,
        to: &str,
        retitle: Option<bool>,
        action: &str,
    ) -> Result<Moved, String> {
        writable(&campaign.path, &note.path)?;
        index.other_campaigns.check_destination(to)?;
        let at = note.current(index)?;
        let target = Target::of(&index.items[at].entry, index);
        let (before, after, mut edits) = plan_move(campaign, index, at, to, retitle)?;
        let writes: Vec<_> = edits.paths().collect();
        target.settled(&self.texts, index, campaign, &edits, &writes, action)?;
        if retitle.is_some() {
            for board in self.texts.labels(&note.name) {
                let why = format!("An unsaved arrow label still says {}.", note.name);
                edits.keep(&board, why);
            }
        }
        move_retitled(&campaign.path, &note.path, to, &before, &after)?;
        self.texts.moved(campaign, Some(note.id), to);
        Ok(Moved {
            from: note.path.clone(),
            to: to.to_owned(),
            name: note.name.clone(),
            retitle,
            links: edits.write(),
            before,
            after,
        })
    }

    /// The pages and the watch follow a file to its new name.
    fn follow_move(&mut self, campaign: &Campaign, [from, id]: [Uuid; 2], moved: &Moved) {
        self.moved_files(campaign, moved);
        if from != id {
            // The new path is a new id. The rename says there which links stay.
            link_rename::kept_links(&mut self.acts, Self::object(campaign, from), String::new());
        }
        let (from, to) = ((from, moved.from.clone()), (id, moved.to.clone()));
        self.went.push(Went::Moved { from, to });
        let file = campaign.path.join(&moved.to);
        let object = Self::object(campaign, id);
        self.watch
            .keep(&object, [(file, Some(moved.after.clone()))]);
    }

    /// Undo gives the old name back. Redo is a new rename: words and links that came since the
    /// Undo stay, and follow it.
    fn keep_move(&mut self, campaign: &Campaign, from: Uuid, mut moved: Moved) {
        let id = if from == note_id(&moved.from) {
            note_id(&moved.to)
        } else {
            from
        };
        self.follow_move(campaign, [from, id], &moved);
        let object = Self::object(campaign, id);
        let label = if moved.retitle.is_some() {
            format!("Undo rename {}", path_and_stem(&moved.to).1)
        } else {
            "Undo rename file".to_owned()
        };
        let kept = moved.links.report.short().unwrap_or_default();
        let list = moved.links.report.list();
        let (words, now, mut undone) = (moved.words(), object.clone(), false);
        let redo = if moved.retitle.is_some() {
            design::acts::Redo::retry(path_and_stem(&moved.to).1)
        } else {
            design::acts::Redo::NoWords
        };
        self.acts
            .swap(object.clone(), words, label, redo, move |files| {
                if undone {
                    let (campaign, index) = files.fresh()?;
                    let at = index.at_file(from, &moved.from);
                    let note = at.and_then(|at| Note::seen(&index.items[at]));
                    let note = note.filter(|note| note.name == moved.name);
                    let note =
                        note.ok_or_else(|| batch::Refusal::Changed.words(Path::new(&moved.from)))?;
                    moved = files.make_move(
                        &campaign,
                        &index,
                        &note,
                        &moved.to,
                        moved.retitle,
                        if moved.retitle.is_some() {
                            "Redo"
                        } else {
                            "Rename"
                        },
                    )?;
                    files.follow_move(&campaign, [from, id], &moved);
                    files.say_kept(now.clone(), &moved.links.report);
                    undone = false;
                    return Ok(());
                }
                let campaign = files.campaign.clone().ok_or("Open the campaign first.")?;
                let index = files.index.as_ref().ok_or("Open the campaign first.")?;
                let index = index.checked()?;
                let report = moved.undo(&files.texts, &campaign, &index, [id, from])?;
                files.moved_files(&campaign, &moved);
                files.went.push(Went::Moved {
                    from: (id, moved.to.clone()),
                    to: (from, moved.from.clone()),
                });
                // The file at the new name is gone, and that must not end the words about the Undo.
                files.watch.forget(&now);
                let owner = Self::object(&campaign, from);
                if now != owner {
                    link_rename::kept_links(&mut files.acts, now.clone(), String::new());
                }
                files.say_kept(owner, &report);
                undone = true;
                Ok(())
            });
        link_rename::kept_links(&mut self.acts, object, kept);
        self.offer_list(list);
    }

    /// Names the files that an Undo left as they are.
    fn say_kept(&mut self, owner: String, report: &LinkReport) {
        link_rename::kept_links(&mut self.acts, owner, report.short().unwrap_or_default());
        self.offer_list(report.list());
    }

    fn offer_list(&mut self, list: Option<String>) {
        if let Some(list) = list {
            self.acts.offer("Copy file list", move |files| {
                files.copy = Some(list.clone())
            });
        }
    }

    fn moved_files(&mut self, campaign: &Campaign, moved: &Moved) {
        self.links_wrote(
            campaign,
            moved.links.paths().chain([&*moved.from, &*moved.to]),
        );
    }

    fn links_wrote<'a>(&mut self, campaign: &Campaign, paths: impl Iterator<Item = &'a str>) {
        for path in paths {
            if splat::content::is_note_file(Path::new(path)) {
                self.reload.add(Changed::note(campaign.id, path));
            }
        }
    }
}

/// A file that moved, and the links that followed it.
struct Moved {
    from: String,
    to: String,
    /// The name of the note before.
    name: String,
    before: String,
    after: String,
    /// The note takes the name of its file, and `true` keeps the old name as an alias.
    retitle: Option<bool>,
    links: LinkEdits,
}

impl Moved {
    fn words(&self) -> String {
        let (from, to) = (path_and_stem(&self.from).1, path_and_stem(&self.to).1);
        let words = if self.retitle.is_some() {
            format!("Renamed “{from}” to “{to}”. Moved the file to {}.", self.to)
        } else {
            format!("The file is now {to}.md.")
        };
        words + &Self::followed(&self.links)
    }

    /// What the result says about the files that follow a rename.
    fn followed(links: &LinkEdits) -> String {
        let boards = links.canvases();
        let files = links.files() - boards;
        let mut words = String::new();
        if files > 0 {
            let files = design::count(files, "file", "files");
            words.push_str(&format!(" Links in {files} now name it."));
        }
        if boards > 0 {
            let boards = design::count(boards, "canvas", "canvases");
            words.push_str(&format!(" Updated {boards}."));
        }
        words
    }

    /// Moves the file back, then gives each linking file its words back. In a file that changed
    /// since, only the links go back, as in a rename to the old name. The answer names the files
    /// that keep the new name.
    fn undo(
        &self,
        texts: &texts::Texts,
        campaign: &Campaign,
        index: &ContentIndex,
        [now, before]: [Uuid; 2],
    ) -> Result<LinkReport, String> {
        index.other_campaigns.check_destination(&self.from)?;
        let at = index
            .at_file(now, &self.to)
            .ok_or_else(|| batch::Refusal::Changed.words(Path::new(&self.to)))?;
        let target = Target::of(&index.items[at].entry, index);
        let links = NoteLinks::moves(index, at, &self.from, &self.name);
        let stays = format!("It still links to {}.", path_and_stem(&self.to).1);
        let back = self.links.back(&links, &stays, |own| {
            let (_, mut back) = plan_links(campaign, &links, own, false)?;
            back.done(&self.from);
            Ok(back)
        })?;
        let writes: Vec<_> = self.links.paths().collect();
        target.settled(texts, index, campaign, &back, &writes, "Undo")?;
        move_retitled(
            &campaign.path,
            &self.to,
            &self.from,
            &self.after,
            &self.before,
        )?;
        texts.moved(campaign, Some(before), &self.from);
        Ok(back.write().report)
    }
}

/// The words of the renamed note before and after, and the edits of every file that links to it.
fn plan_move(
    campaign: &Campaign,
    index: &ContentIndex,
    at: usize,
    to: &str,
    retitle: Option<bool>,
) -> Result<(String, String, PlannedEdits), String> {
    let item = &index.items[at];
    let name = match item.is_note() || retitle.is_some() {
        true => path_and_stem(to).1,
        false => &item.entry.name,
    };
    let links = NoteLinks::moves(index, at, to, name);
    let (before, mut edits) = plan_links(campaign, &links, &OwnWords::new(), retitle.is_some())?;
    let own = edits.take_after(&campaign.path, to);
    let mut after = own.unwrap_or_else(|| before.clone());
    if let Some(keep_alias) = retitle {
        after = retitled(&after, item, name, to)?;
        if keep_alias {
            after = fields::keep_alias(&after, &item.entry.name)?;
        }
    }
    Ok((before, after, edits))
}

/// The words of the note, and the edits of each link to it when it moves or goes. A file that names
/// a note without a link refuses the move, or keeps the name and is in the result.
fn plan_links(
    campaign: &Campaign,
    links: &NoteLinks<'_>,
    own: &OwnWords,
    refuse: bool,
) -> Result<(String, PlannedEdits), String> {
    let &NoteLinks {
        now: index,
        at,
        from,
        ref moves,
    } = links;
    let entry = &index.items[at].entry;
    let target = Target::of(entry, index);
    let new_name = moves.as_ref().map(|moves| moves.name);
    let renamed = new_name.is_some_and(|name| entry.name != name);
    let sessions = sessions_folder(campaign, index);
    let book = own_timeline(campaign, &sessions);
    let placed = book.as_ref().filter(|book| match new_name {
        Some(_) => renamed && target.placed(book, Some(&entry.name)),
        None => target.placed(book, None),
    });
    if placed.is_some() && refuse {
        let file = timeline::FILE;
        return Err(format!("{file} links to this note. Remove the link first."));
    }
    let changed = |path: &str| {
        format!("{path} changed while the files were checked. Nothing else changed. Try again.")
    };
    let before = index.read_as_seen(from)?.ok_or_else(|| changed(from))?;
    let old_stem = path_and_stem(from).1;
    let link = |place: Place<'_>, name: &str| links.link(place, name);
    let markdown = |path: &str, to: &str, angled: bool| links.markdown(path, to, angled);
    let renames = Renames {
        link: &link,
        markdown: Some(&markdown),
        shows: match moves {
            Some(moves) => Shows::Name {
                old: &entry.name,
                new: moves.name,
                own,
            },
            None => Shows::Text,
        },
    };
    // Only the links by the name of the file change when it moves.
    let needles: Vec<_> = match moves {
        Some(moves) => {
            // A link to another note with the new name can lead to this one then.
            let new_stem = path_and_stem(moves.to).1;
            let taken = |name: &&str| index.named_items(&fold(name)).next().is_some();
            let new = Some(new_stem).filter(taken);
            let stems = [old_stem].into_iter().chain(new);
            stems.map(str::to_lowercase).collect()
        }
        None => target.needles().collect(),
    };
    let candidates = needles
        .iter()
        .flat_map(|needle| index.linking_candidates(needle));
    let candidates: BTreeMap<&str, &Item> = candidates
        .map(|source| &*index.items[source])
        .map(|item| (item.entry.path.as_str(), item))
        .collect();
    let files = linking_files(index, candidates.values().copied(), from);
    let mut linking = Vec::new();
    let mut edits = PlannedEdits::default();
    for (path, item) in files {
        let in_properties = item.is_ok_and(|item| {
            let mut fields = item.entry.fields.iter();
            fields.any(|(key, value)| match key.as_str() {
                Some("splat_world") if item.entry.kind == "world" => {
                    uses::world_references(value).any(|value| links.names_in_properties(value))
                }
                Some("tags" | "tag" | "aliases" | "alias") => false,
                _ => links.names_in_properties(value),
            })
        });
        if in_properties && refuse {
            return Err(format!(
                "{path} uses {old_stem} as a name. Change it to [[{old_stem}]] before renaming the note."
            ));
        }
        match moves {
            Some(moves) if in_properties && renamed => {
                let new_stem = path_and_stem(moves.to).1;
                edits.keep(path, format!(
                    "Its properties name {old_stem} without a link. Change them to {new_stem} in Obsidian."
                ));
            }
            None if candidates
                .get(path)
                .is_some_and(|item| target.required(&item.entry)) =>
            {
                let why = "It can need the note without a link. Check that file first.";
                edits.keep(path, why.to_owned());
            }
            None if in_properties => {
                edits.named.insert(path.to_owned());
            }
            _ => {}
        }
        let text = match index.read_as_seen(path) {
            Ok(Some(text)) => text,
            Ok(None) => return Err(changed(path)),
            Err(reason) => {
                edits.keep(path, item.err().map_or(reason, str::to_owned));
                continue;
            }
        };
        if moves.is_some() && item.map_or(true, |item| item.property_fault().is_some()) {
            let after = renames.changed(path, &text);
            let (_, front, _) = link_rename::parts(after.as_ref().unwrap_or(&text));
            if crate::lookup::names_word(front, old_stem) {
                edits.keep(path, link_rename::PROPERTIES_STAY.to_owned());
            }
        }
        linking.push(Linking {
            root: campaign.path.clone(),
            path: path.to_owned(),
            text,
        });
    }
    outside_notes(campaign, &sessions, &mut linking, &mut edits);
    linking.extend(moves.as_ref().map(|moves| Linking {
        root: campaign.path.clone(),
        path: moves.to.to_owned(),
        text: before.clone(),
    }));
    edits.plan(linking, renames);
    if moves.is_none() {
        let other = |(file, after): (&Linking, &str)| {
            Some((
                file.path.clone(),
                links.names_another(&file.path, &file.text, after)?,
            ))
        };
        let others: Vec<_> = edits.changes().filter_map(other).collect();
        for (path, why) in others {
            edits.keep(&path, why);
        }
    }
    if let Some(file) = &book {
        plan_timeline(campaign, file, Some(links), renames, &mut edits);
    }
    if let Some(book) = placed {
        let book = indexed_path(&campaign.path, book);
        match new_name {
            Some(name) => edits.keep(
                &book,
                format!(
                    "An event has the place {} without a link. Change it to {name}.",
                    entry.name
                ),
            ),
            None => {
                edits.named.insert(book);
            }
        }
    }
    let card = moves.as_ref().map_or(&*entry.name, |moves| moves.to);
    canvas::plan(&campaign.path, (from, card, entry.id), renames, &mut edits);
    Ok((before, edits))
}

/// The files of the campaign that can hold a link: `found`, and each file with a fault.
fn linking_files<'a>(
    index: &'a ContentIndex,
    found: impl Iterator<Item = &'a Item>,
    from: &str,
) -> BTreeMap<&'a str, Result<&'a Item, &'a str>> {
    let items = index.items.iter().map(|item| &**item);
    let faulty = items.filter(|item| item.property_fault().is_some());
    let own = found.chain(faulty).filter(|item| {
        let path = item.entry.path.as_str();
        item.is_private() && path != from && Path::new(path).is_relative()
    });
    // A note with a fault in its World properties, or that cannot be read, has no item.
    let broken = index.broken_world.iter();
    broken
        .map(|(path, why)| (path.as_str(), Err(why.as_str())))
        .chain(own.map(|item| (item.entry.path.as_str(), Ok(item))))
        .collect()
}

/// The edits of each link to a canvas when its file gets another name.
fn plan_canvas(
    campaign: &Campaign,
    index: &ContentIndex,
    links: &CanvasLinks<'_>,
    own: &OwnWords,
) -> Result<PlannedEdits, String> {
    let found = index.linking_candidates(&file_name(links.from).to_lowercase());
    let found = found.into_iter().map(|at| &*index.items[at]);
    let mut edits = PlannedEdits::default();
    let mut linking = Vec::new();
    for (path, item) in linking_files(index, found, links.from) {
        match index.read_as_seen(path) {
            Ok(Some(text)) => linking.push(Linking {
                root: campaign.path.clone(),
                path: path.to_owned(),
                text,
            }),
            Ok(None) => return Err(batch::Refusal::Changed.words(Path::new(path))),
            Err(why) => edits.keep(path, item.err().map_or(why, str::to_owned)),
        }
    }
    let sessions = sessions_folder(campaign, index);
    outside_notes(campaign, &sessions, &mut linking, &mut edits);
    links.renames(own, |renames| {
        edits.plan(linking, renames);
        if let Some(file) = own_timeline(campaign, &sessions) {
            plan_timeline(campaign, &file, None, renames, &mut edits);
        }
        let card = (links.from, links.to, Uuid::nil());
        canvas::plan(&campaign.path, card, renames, &mut edits);
    });
    Ok(edits)
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn retitled(text: &str, item: &Item, name: &str, to: &str) -> Result<String, String> {
    let old = &item.entry.name;
    let after = splat_content::normalise_line_endings(text).into_owned();
    let mut after = crate::content_workspace::rename_first_heading(after, old, name);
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

pub fn path_and_stem(path: &str) -> (&str, &str) {
    let path = path
        .rsplit_once('.')
        .filter(|(_, ext)| ext.eq_ignore_ascii_case("md"))
        .map_or(path, |(base, _)| base);
    (path, path.rsplit('/').next().unwrap_or(path))
}

/// The session notes in a folder outside the campaign. The index does not follow their files.
fn outside_notes(
    campaign: &Campaign,
    folder: &Path,
    linking: &mut Vec<Linking>,
    edits: &mut PlannedEdits,
) {
    use crate::session_notes::{
        CampaignFolders, FolderFault, each_note_path, folder_typed, parse_note, unreadable_note,
    };
    if let Err(FolderFault::Missing(folder)) = folder_typed(campaign) {
        let path = folder.to_string_lossy().into_owned();
        return edits.keep(&path, FolderFault::Missing(folder).into());
    }
    if folder.starts_with(&campaign.path) {
        return;
    }
    let mut folders = CampaignFolders::new(Some(campaign.files_in(folder)));
    each_note_path(folder, &mut folders, &mut |found| {
        let (file, read) = match found {
            Ok(file) => {
                let relative = file.strip_prefix(folder).unwrap_or(&file).to_string_lossy();
                let read = read_note(folder, &relative);
                (file, read)
            }
            Err((file, error)) => {
                let why = file_fault::FileFault::read(&file, &error).message();
                (file, Err(why))
            }
        };
        let path = indexed_path(&campaign.path, &file);
        match read {
            Ok(text) if parse_note(&file, &text).is_some() || unreadable_note(&file, &text) => {
                let root = folder.to_owned();
                linking.push(Linking { root, path, text });
            }
            Ok(_) => {}
            Err(why) => edits.keep(&path, why),
        }
    });
}

fn own_timeline(campaign: &Campaign, sessions: &Path) -> Option<PathBuf> {
    let file = sessions.join(timeline::FILE);
    if matches!(file.try_exists(), Ok(false)) {
        return None;
    }
    let claims = campaign.files_in(sessions);
    claims.check_note(&file).is_ok().then_some(file)
}

/// The Timeline with its links changed. One with a fault that has no such link stays unread.
fn plan_timeline(
    campaign: &Campaign,
    file: &Path,
    links: Option<&NoteLinks<'_>>,
    renames: Renames<'_>,
    edits: &mut PlannedEdits,
) {
    let path = indexed_path(&campaign.path, file);
    let root = campaign
        .files_in(file.parent().expect("a Timeline in a Session folder"))
        .root;
    let mut asked = Asked::default();
    let edit = file_fault::read_indexed_note(campaign, &path).and_then(|before| {
        let text = splat_content::normalise_line_endings(&before);
        let definitions = splat::content::written::definitions(&text);
        let find = |words: &str, value| {
            renames.in_timeline(&path, words, (value, &definitions), &mut asked)
        };
        let unread =
            "Splat could not read it after the change, so its links stay. Change them in Obsidian.";
        let (new, day_stays) = timeline::formats::map_words(&text, find).ok_or(unread)?;
        asked.file(&text, &new);
        let after = (!new.is_empty()).then(|| with_edits(&text, &new));
        let events = match after.is_some() || day_stays {
            true => timeline::parse(&before)?,
            false => Vec::new(),
        };
        if let Some(after) = &after {
            let then = timeline::parse(after).map_err(|_| unread)?;
            if let Some(why) = links.and_then(|links| links.places_another(&events, &then)) {
                return Err(why);
            }
        }
        if day_stays {
            asked.stays.push("The title of a day keeps the old link. Save the Timeline in Splat, then change the title.".into());
        }
        Ok(after.map(|after| (before, after)))
    });
    edits.include(&root, path, edit, asked);
}

/// The links to a canvas whose file gets another name. A link has the name of the file or its path.
struct CanvasLinks<'a> {
    root: &'a Path,
    from: &'a str,
    to: &'a str,
    /// The other canvases of the campaign, in each folder.
    others: Vec<String>,
}

impl<'a> CanvasLinks<'a> {
    fn new(campaign: &'a Campaign, [from, to]: [&'a str; 2]) -> Self {
        let mut others = Vec::new();
        let _ = splat::content::walk_files(&campaign.path, &mut |file| {
            let path = file.map(|file| indexed_path(&campaign.path, &file));
            let canvas = |path: &String| path.ends_with(".canvas") && path != from;
            others.extend(path.ok().filter(canvas));
        });
        let root = &campaign.path;
        Self {
            root,
            from,
            to,
            others,
        }
    }

    fn renames<T>(&self, own: &OwnWords, act: impl FnOnce(Renames<'_>) -> T) -> T {
        let link = |place: Place<'_>, name: &str| self.follows(place.path, name, name, None);
        let markdown = |path: &str, to: &str, angled: bool| {
            let name = percent_decoded(to).unwrap_or_default();
            self.follows(path, &name, to, Some(angled))
        };
        let shown = |file| file_name(file).trim_end_matches(".canvas");
        act(Renames {
            link: &link,
            markdown: Some(&markdown),
            shows: Shows::Name {
                old: shown(self.from),
                new: shown(self.to),
                own,
            },
        })
    }

    /// Whether `name` leads to `file`, or why Splat cannot tell.
    fn leads(&self, file: &str, path: &str, name: &str) -> Result<bool, String> {
        let name = name.split('#').next().unwrap_or(name);
        let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        let link = RelativePath {
            path: name.to_owned(),
            section: String::new(),
        };
        let placed = link.placed_in(self.root, folder);
        match super::canvas::leads(file, name, placed.as_deref()) {
            Some(super::canvas::Leads::ByPath) => return Ok(true),
            Some(super::canvas::Leads::ByName) => {}
            None => return Ok(false),
        }
        // The name alone must lead there before the rename and after it.
        let taken = [self.from, self.to]
            .map(file_name)
            .into_iter()
            .find(|name| {
                let mut others = self.others.iter().map(|other| file_name(other));
                others.any(|other| same_name(other, name))
            });
        taken.map_or(Ok(true), |name| {
            Err(format!(
                "Another folder has a {name} too, so a link without a folder stays."
            ))
        })
    }

    /// `link` with the new name of the file, when `name` leads there. Its folder and its heading
    /// stay. `angled`: the destination of a Markdown link.
    fn follows(&self, path: &str, name: &str, link: &str, angled: Option<bool>) -> Follows {
        if !self.leads(self.from, path, name)? {
            return Ok(None);
        }
        let (file, heading) = link.split_at(link.find('#').unwrap_or(link.len()));
        let folder = &file[..file.len() - file_name(file).len()];
        let new = file_name(self.to);
        let new = angled.map_or(new.into(), |angled| link_rename::encoded(new, angled));
        Ok(Some(format!("{folder}{new}{heading}")))
    }

    fn named(&self, file: &str, path: &str, to: &To) -> Result<bool, String> {
        match to {
            To::Card(card) => Ok(card == file),
            To::Name(_, name) => self.leads(file, path, name),
            To::Markdown(to, _) => {
                percent_decoded(to).map_or(Ok(false), |name| self.leads(file, path, &name))
            }
        }
    }
}

impl texts::Named for CanvasLinks<'_> {
    fn in_draft(&self, draft: &texts::DraftUse) -> bool {
        self.in_text(Uuid::nil(), &draft.path, &draft.words)
    }

    /// The canvas takes its own unsaved words along.
    fn in_text(&self, _: Uuid, path: &str, words: &str) -> bool {
        path != self.from && self.renames(&OwnWords::new(), |links| links.concerns(path, words))
    }
}

impl Returns for CanvasLinks<'_> {
    fn comes_back(&self, path: &str, link: &Seen) -> bool {
        self.named(self.to, path, &link.to) == Ok(true)
    }

    fn is_caught(&self, path: &str, link: &Seen) -> bool {
        self.named(self.from, path, &link.to) == Ok(true)
    }

    fn has_new_name(&self, path: &str, to: &To) -> bool {
        self.named(self.from, path, to) != Ok(false)
    }
}

/// The links to one note, and what they become.
struct NoteLinks<'a> {
    now: &'a ContentIndex,
    at: usize,
    from: &'a str,
    /// Its file moves. `None`: its file goes, and the links become text.
    moves: Option<Moves<'a>>,
}

struct Moves<'a> {
    then: ContentIndex,
    to: &'a str,
    /// The name of the note after the move.
    name: &'a str,
}

impl Returns for NoteLinks<'_> {
    fn comes_back(&self, path: &str, link: &Seen) -> bool {
        let Some(Moves { then, to: file, .. }) = &self.moves else {
            return false;
        };
        match (&link.to, &link.new) {
            (To::Name(key, name), Some(new)) => {
                let key = key.as_deref();
                let value = self.is_value(Place { path, key }, new);
                self.leads(then, path, name, value.unwrap_or_default())
            }
            (To::Markdown(to, _), _) => note_by_path(then, path, to) == Some(self.at),
            (To::Card(card), _) => card == file,
            (To::Name(..), None) => false,
        }
    }

    fn is_caught(&self, path: &str, link: &Seen) -> bool {
        let follows = match &link.to {
            To::Name(key, name) => {
                let key = key.as_deref();
                self.link(Place { path, key }, name)
            }
            To::Markdown(to, angled) => self.markdown(path, to, *angled),
            To::Card(file) => return file == self.from,
        };
        follows != Ok(None)
    }

    fn has_new_name(&self, path: &str, to: &To) -> bool {
        let Some(name) = to.file() else {
            return false;
        };
        let (own_path, own_stem) = path_and_stem(self.from);
        // A card has the whole path of its file.
        if !name.contains('/') && !matches!(to, To::Card(_)) {
            return same_name(&name, own_stem);
        }
        let link = RelativePath {
            path: name,
            section: String::new(),
        };
        let placed = self
            .now
            .placed(&link, Some(&NoteFile::new(Uuid::nil(), path)));
        same_name(&link.path, own_path) || placed.is_some_and(|name| same_name(&name, own_path))
    }
}

impl<'a> NoteLinks<'a> {
    fn moves(now: &'a ContentIndex, at: usize, to: &'a str, name: &'a str) -> Self {
        let then = now.after_move(at, to, name);
        Self {
            moves: Some(Moves { then, to, name }),
            ..Self::goes(now, at)
        }
    }

    fn goes(now: &'a ContentIndex, at: usize) -> Self {
        Self {
            now,
            at,
            from: &now.items[at].entry.path,
            moves: None,
        }
    }

    /// The answer of a press on the link. The value of a World field leads to a note of the
    /// campaign before an entry of the Library, so it can lead where the same link in a text asks.
    fn leads(&self, index: &ContentIndex, path: &str, name: &str, value: bool) -> bool {
        let from = NoteFile::new(Uuid::nil(), path);
        let go = index.resolve_link(name, Some(&from));
        matches!(go, Go::Item(at, _) if at == self.at)
            || value && index.world_value_target(&format!("[[{name}]]").into()) == Some(self.at)
    }

    /// Whether this link in a property is the whole value of a World field. `None`: one is, and
    /// another is a part of a longer value.
    fn is_value(&self, place: Place<'_>, name: &str) -> Option<bool> {
        let moved = self.moves.as_ref();
        let at = match moved.is_some_and(|moves| moves.to == place.path) {
            true => Some(self.at),
            false => self.now.at_path(place.path),
        };
        let fields = splat::content::formats::WORLD_FIELDS;
        let value = at.and_then(|at| {
            let (field, _) = fields.iter().find(|(_, key)| Some(*key) == place.key)?;
            self.now.items[at]
                .entry
                .fields
                .get("splat_world")?
                .get(field)
        });
        let values = value.into_iter().flat_map(|value| match value {
            Value::Sequence(values) => values.iter().collect(),
            value => vec![value],
        });
        let words =
            values.filter_map(|value| value.as_str().or_else(|| value.get("link")?.as_str()));
        let whole = words.flat_map(|words| {
            let links = uses::link_spans(words, "[[");
            let named = links.filter(|(_, link)| same_name(LinkText::of(link).name, name));
            named.map(|(at, _)| at == (0..words.len()))
        });
        let whole: BTreeSet<bool> = whole.collect();
        match whole.len() {
            0 => Some(false),
            1 => whole.first().copied(),
            _ => None,
        }
    }

    /// Whether the link is the whole value of a field, when it leads to the note and to no other.
    fn leads_now(&self, place: Place<'_>, name: &str) -> Result<Option<bool>, String> {
        let leads = |value| self.leads(self.now, place.path, name, value);
        let value = self.is_value(place, name);
        if leads(true) != leads(false) && value.is_none() {
            return Err(format!("[[{name}]] can lead to two notes there."));
        }
        let value = value.unwrap_or_default();
        Ok(leads(value).then_some(value))
    }

    fn link(&self, place: Place<'_>, name: &str) -> Follows {
        let Some(Moves { then, to, .. }) = &self.moves else {
            let leads = self.leads_now(place, name)?;
            return Ok(leads.map(|_| self.shown(name)));
        };
        let (old_path, old_stem) = path_and_stem(self.from);
        let (new_path, new_stem) = path_and_stem(to);
        let bare = path_and_stem(name).0;
        let md = &name[bare.len()..];
        let relative = RelativePath::wiki(name).is_some();
        let by_path = old_path.contains('/') && same_name(bare, old_path);
        let stem = if relative {
            path_and_stem(bare).1
        } else {
            bare
        };
        if !by_path && !same_name(stem, old_stem) {
            return Ok(None);
        }
        let Some(value) = self.leads_now(place, name)? else {
            return Ok(None);
        };
        let short = match by_path {
            true => new_path.to_owned(),
            false => format!("{}{new_stem}", &bare[..bare.len() - stem.len()]),
        };
        let new = [short, new_path.to_owned()].map(|name| name + md);
        let new = new
            .into_iter()
            .find(|name| self.leads(then, place.path, name, value));
        new.map(Some).ok_or_else(|| no_way(to, name))
    }

    /// The text of a link that shows only its destination. A path shows the name of the file, and
    /// an ID shows the name of the note.
    fn shown(&self, name: &str) -> String {
        let stem = path_and_stem(name).1;
        match Uuid::parse_str(stem) {
            Ok(_) => self.now.items[self.at].entry.name.clone(),
            Err(_) => stem.to_owned(),
        }
    }

    /// Why a file with links to the note cannot have their words as text: a World field finds a
    /// note by its name, and with the note gone the words name another one.
    fn names_another(&self, path: &str, before: &str, after: &str) -> Option<String> {
        let [before, after] = [before, after].map(|words| Entry::parse(path, words).ok());
        let (before, after) = (before?, after?);
        let values = |entry: &Entry| {
            let world = entry.fields.get("splat_world");
            let values = world.into_iter().flat_map(uses::world_references);
            values.cloned().collect::<Vec<_>>()
        };
        let (before, after) = (values(&before), values(&after));
        let mut changed = before.iter().zip(&after).filter(|(was, is)| was != is);
        changed.find_map(|(_, is)| {
            let other = self.now.world_value_target_without(is, self.at)?;
            let words = is.as_str().or_else(|| is.get("link")?.as_str())?;
            Some(another_there(words, &self.now.items[other].entry))
        })
    }

    /// The same for the places of the Timeline.
    fn places_another(
        &self,
        before: &[timeline::Event],
        after: &[timeline::Event],
    ) -> Option<String> {
        if self.moves.is_some() {
            return None;
        }
        let mut changed = before
            .iter()
            .zip(after)
            .filter(|(was, is)| was.place != is.place);
        changed.find_map(|(_, is)| {
            let place = is.place.trim();
            let other = self
                .now
                .place_named_without(&place.to_lowercase(), Some(self.at))?;
            Some(another_there(place, other))
        })
    }

    fn markdown(&self, path: &str, destination: &str, angled: bool) -> Follows {
        if let Some(note) = destination.strip_prefix(NOTE_LINK) {
            let (name, section) = note.split_at(note.find('#').unwrap_or(note.len()));
            let new = self.link(Place { path, key: None }, name.trim())?;
            let (Some(new), Some(Moves { to, .. })) = (&new, &self.moves) else {
                return Ok(new);
            };
            // This destination has no coding of its own. A space needs the `<…>`, which cannot
            // hold these two signs.
            if new.contains(['<', '>']) {
                return Err(no_way(to, destination));
            }
            let bare = angled || !new.contains([' ', '(', ')']);
            return Ok(Some(match bare {
                true => format!("{NOTE_LINK}{new}{section}"),
                false => format!("<{NOTE_LINK}{new}{section}>"),
            }));
        }
        let leads =
            |index, destination: &str| note_by_path(index, path, destination) == Some(self.at);
        let Some(Moves { then, to, .. }) = &self.moves else {
            let link = RelativePath::of(destination).filter(|_| leads(self.now, destination));
            return Ok(link.map(|link| self.shown(&link.path)));
        };
        let led = note_by_path(self.now, path, destination);
        if let Some(other) = led.filter(|at| *at != self.at)
            && leads(then, destination)
        {
            let other = &self.now.items[other].entry.path;
            return Err(format!(
                "“{destination}” led to {other}, and now it leads to {to}."
            ));
        }
        let old_stem = path_and_stem(self.from).1;
        let (new_path, new_stem) = path_and_stem(to);
        let named = RelativePath::of(destination)
            .filter(|link| same_name(path_and_stem(&link.path).1, old_stem));
        let stem = named.and_then(|_| RelativePath::stem_range(destination));
        let Some(stem) = stem.filter(|_| leads(self.now, destination)) else {
            return Ok(None);
        };
        let start = destination.len() - destination.trim_start().len();
        let new = [(stem.start, new_stem), (start, new_path)].map(|(start, name)| {
            let new = link_rename::encoded(name, angled);
            format!("{}{new}{}", &destination[..start], &destination[stem.end..])
        });
        let new = new.into_iter().find(|new| leads(then, new));
        new.map(Some).ok_or_else(|| no_way(to, destination))
    }

    fn names_in_properties(&self, value: &Value) -> bool {
        match value {
            Value::String(words) => {
                !words.contains("[[")
                    && (self.moves.is_none() || same_name(words.trim(), path_and_stem(self.from).1))
                    && self.now.world_value_target(value) == Some(self.at)
            }
            Value::Sequence(values) => values.iter().any(|value| self.names_in_properties(value)),
            Value::Mapping(map) => map.values().any(|value| self.names_in_properties(value)),
            Value::Tagged(tagged) => self.names_in_properties(&tagged.value),
            _ => false,
        }
    }
}

/// The note that the destination of a Markdown link leads to.
pub fn note_by_path(index: &ContentIndex, path: &str, destination: &str) -> Option<usize> {
    let from = NoteFile::new(Uuid::nil(), path);
    match destination.strip_prefix(NOTE_LINK) {
        Some(name) => lines::by_name(index, name, Some(&from)),
        None => lines::by_path(index, destination, Some(&from)),
    }
}

fn another_there(words: &str, other: &Entry) -> String {
    let other = &other.path;
    format!("Without the link, “{words}” there would mean {other}. Change that value first.")
}

fn no_way(to: &str, link: &str) -> String {
    format!("No link from there leads only to {to}, so “{link}” stays.")
}

pub fn valid_note_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains(|c| crate::session_notes::FORBIDDEN_IN_FILE.contains(c))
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
    let held = move_note(root, from, to, before)?;
    if before == after {
        return Ok(());
    }
    crate::link_rename::write(root, to, &held, after)
        .map(drop)
        .map_err(|reason| match move_note(root, to, from, before).map(drop) {
            Ok(()) => format!("{from} kept its name. {reason}"),
            Err(why) => format!("Check {from} and {to}. {reason} {why}"),
        })
}

/// Moves a file to a free path while it holds the words that Splat read, and gives its text.
fn move_note(root: &Path, from: &str, to: &str, expected: &str) -> Result<String, String> {
    let source = crate::library::note_path(root, from)?;
    let target = crate::library::note_path(root, to)?;
    let held = read_note(root, from)?;
    if batch::Print::of(held.as_bytes()) != batch::Print::of(expected.as_bytes()) {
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
    batch::move_new(&source, &target).map_err(failed)?;
    Ok(held)
}
