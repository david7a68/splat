//! New and Save NPC have one result per note in this window. Both readers show it.
//! The background reader checks links. The window still owns the ticket,
//! the drafts and the decision to remove the file when the check comes back.
use super::{Change, FooterAct, MadeNote, Reader, ReaderFault, ReaderResult, Stamp};
use crate::{
    design::{
        Results,
        outcome::{Done, FaultMessage, Messages, PaneFrame, Verb},
        results::{self, Ticket},
    },
    lookup::{ContentIndex, GeneratedCard, Item},
    persistence::Campaign,
    state_context::StateContext,
};
use splat_content::content::{
    self,
    uses::{self, UseTarget},
};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
};
use uuid::Uuid;

/// Restore a saved card where it came from, including its proposed parent.
pub enum SavedCard {
    World(GeneratedCard),
    Lookup(GeneratedCard),
    Canvas(crate::canvas::Placement),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Owner {
    campaign: Uuid,
    note: Uuid,
}

results::result_scope!(Owner, campaign: Uuid);

struct Creation {
    owner: Owner,
    root: PathBuf,
    made: MadeNote,
    stamp: Option<Stamp>,
    card: Option<SavedCard>,
}

impl results::Kept for Creation {
    type Owner = Owner;
    const ENDS: results::Ends = results::Ends::UNDO_WHILE_FILES_MATCH;
    fn owner(&self) -> Owner {
        self.owner
    }
}

impl Creation {
    fn placement(&self) -> Option<Arc<super::batch::FileAct>> {
        match &self.card {
            Some(SavedCard::Canvas(placement)) => placement.current(),
            _ => None,
        }
    }

    fn belongs_to(&self, campaign: &Campaign) -> bool {
        self.owner.campaign == campaign.id && self.root == campaign.path
    }

    // An intervening write ends this action, even if a second write restored
    // exactly the same bytes (notably a plain note recreated at the same path).
    fn unchanged(&self) -> Result<bool, String> {
        let path = &self.made.act.files()[0].path;
        let current = match std::fs::metadata(path) {
            Ok(meta) => Stamp::from_metadata(&meta),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(error) => {
                return Err(
                    super::file_fault::FileFault::read(&self.made.relative, &error).message(),
                );
            }
        };
        match self.stamp {
            Some(original) => Ok(original == current),
            None if self.made.act.file_state().changed_file().is_some() => Ok(false),
            None => Err(format!(
                "Splat could not check {} when it was created. Nothing was removed.",
                self.made.relative
            )),
        }
    }
}

#[derive(Default)]
struct Slot {
    result: Results<Owner, Creation>,
    checked: Option<(u64, u64)>,
    error: Option<String>,
}

#[derive(Default)]
pub struct Creations {
    by_note: HashMap<Owner, Slot>,
    checking: Option<Checking>,
}

struct Checking {
    owner: Owner,
    ticket: Ticket,
    // A relationship receipt belongs to one reader. Creation receipts are shared.
    reader: Option<u64>,
    answer: mpsc::Receiver<Result<Checked<Vec<Target>>, String>>,
}

pub(super) struct Checked<T = Target> {
    pub(super) target: T,
    sessions: Option<PathBuf>,
    seen: HashMap<PathBuf, Stamp>,
    boards: Option<Vec<(String, Stamp)>>,
    placement: Option<super::batch::Change>,
}

// Only Markdown can supply a reference or a second copy. Reuse the World
// scanner's visibility rule and its metadata. Order does not affect a stamp.
fn visit_stamps(
    folder: &Path,
    skip: Option<&Path>,
    visit: &mut impl FnMut(PathBuf, Stamp) -> bool,
) -> bool {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return false;
    };
    for entry in entries {
        let Ok(entry) = entry else { return false };
        let path = entry.path();
        if Some(path.as_path()) == skip {
            continue;
        }
        let Some(meta) = super::scanned(&path) else {
            continue;
        };
        if meta.is_dir() {
            if !visit_stamps(&path, skip, visit) {
                return false;
            }
        } else if content::is_note_file(&path) && !visit(path, Stamp::from_metadata(&meta)) {
            return false;
        }
    }
    true
}

fn seen(
    root: &Path,
    sessions: Option<&Path>,
    fresh: Option<&ContentIndex>,
) -> Result<HashMap<PathBuf, Stamp>, String> {
    let mut files = match fresh {
        Some(index) => index.campaign_stamps(root).ok_or(CHANGED)?,
        None => HashMap::new(),
    };
    let mut add = |path, stamp| {
        files.insert(path, stamp);
        true
    };
    if (fresh.is_none() && !visit_stamps(root, None, &mut add))
        || sessions.is_some_and(|folder| !visit_stamps(folder, Some(root), &mut add))
    {
        return Err(CHANGED.into());
    }
    Ok(files)
}

/// A draft can belong to the new file or link to it from another file. Ask
/// about both with the same names, paths and ids as the folder's use index.
#[derive(Clone)]
pub struct Target {
    pub id: Uuid,
    pub path: String,
    targets: Vec<UseTarget>,
    locations: HashSet<String>,
}

impl Target {
    pub(super) fn of(entry: &content::Entry, index: &ContentIndex) -> Self {
        // Where links a unique name or alias. A template can supply aliases.
        let locations = ContentIndex::location_names(entry)
            .map(str::to_lowercase)
            .filter(|name| {
                index
                    .place_named(name)
                    .is_some_and(|place| place.id == entry.id)
            })
            .collect();
        Self {
            locations,
            ..Self::for_links(entry)
        }
    }

    pub(crate) fn for_links(entry: &content::Entry) -> Self {
        Self {
            locations: HashSet::new(),
            id: entry.id,
            path: entry.path.clone(),
            targets: UseTarget::of_entry(entry),
        }
    }

    pub(super) fn draft_refusal(&self) -> String {
        format!(
            "{} stays because you have unsaved changes. Save or discard them first.",
            self.path
        )
    }

    pub fn at_place(&self, words: &str) -> bool {
        !self.locations.is_empty() && self.locations.contains(&words.trim().to_lowercase())
    }

    pub fn linked(&self, path: &str, words: &str) -> bool {
        let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        uses::of_file(words, folder, None)
            .iter()
            .any(|target| self.targets.contains(target))
    }

    /// Status, Log and answer drafts keep the note ID. A relative link
    /// starts in that note's folder, even after the DM leaves the editor.
    pub fn in_entry(&self, index: Option<&ContentIndex>, id: Uuid, words: &str) -> bool {
        let path = index.and_then(|index| {
            let at = index.position(id)?;
            Some(index.items[at].entry.path.as_str())
        });
        id == self.id || self.linked(path.unwrap_or_default(), words)
    }

    /// A source editor can change an id or a reference before the note parses.
    pub fn source(&self, path: &str, words: &str) -> bool {
        path == self.path
            || words.contains(&self.id.to_string())
            || self.linked(path, words)
            || content::Entry::parse(path, words).is_ok_and(|entry| {
                uses::of_file("", "", Some(&entry))
                    .iter()
                    .any(|target| self.targets.contains(target))
            })
    }

    pub fn field(&self, value: &serde_yaml_ng::Value) -> bool {
        uses::world_targets(value)
            .iter()
            .any(|key| self.targets.contains(key))
    }

    fn check_folder(
        &self,
        root: &Path,
        campaign: &Path,
        folder: &content::Folder,
        retiring: &HashSet<&str>,
        links: &mut BTreeSet<String>,
    ) -> Result<(), String> {
        let own_folder = root == campaign;
        let label = |path: &str| super::indexed_path(campaign, &root.join(path));
        let other = |path: &str| !own_folder || !retiring.contains(path);
        if own_folder
            && folder
                .note(&self.path)
                .map_or_else(|| super::note_id(&self.path), |note| note.id)
                != self.id
        {
            return Err(format!(
                "{} no longer holds this note. The file stays.",
                self.path
            ));
        }
        for entry in folder
            .entries
            .iter()
            .chain(folder.broken())
            .filter(|entry| other(&entry.path))
        {
            if entry.id == self.id {
                return Err(format!(
                    "{} is a second copy of this note. Both files stay.",
                    entry.path
                ));
            }
        }
        // A bad field can be omitted from a readable note. Check the source
        // for this id without making every unrelated bad field block Undo.
        let id = self.id.to_string();
        for path in folder
            .errors
            .iter()
            .map(|error| error.path.as_str())
            .chain(
                folder
                    .entries
                    .iter()
                    .filter(|entry| !entry.flags.is_empty())
                    .map(|entry| entry.path.as_str()),
            )
            .chain(folder.users(&UseTarget::Anything))
            .filter(|path| other(path))
        {
            let Some(text) = folder.text(path) else {
                return Err(format!("Splat could not check {path}. The note stays."));
            };
            if content::file_id(text).named() == Some(self.id) || text.contains(&id) {
                return Err(format!("{path} may use this note. Check that file first."));
            }
        }
        for path in self
            .targets
            .iter()
            .flat_map(|target| folder.users(target))
            .filter(|path| other(path))
        {
            links.insert(label(path));
        }
        Ok(())
    }

    pub(super) fn check_restore(self, campaign: &Campaign) -> Result<Checked, String> {
        let root = &campaign.path;
        let path = crate::library::note_path(root, &self.path)?;
        if !matches!(path.try_exists(), Ok(false)) {
            return Err(format!(
                "{} is no longer free. Nothing was restored.",
                self.path
            ));
        }
        let folder = crate::session_notes::folder(campaign)
            .unwrap_or_else(|_| root.join(crate::session_notes::DEFAULT_FOLDER));
        let sessions = (!folder.starts_with(root)).then_some(folder);
        let seen = seen(root, sessions.as_deref(), None)?;
        for root in std::iter::once(root).chain(sessions.as_ref()) {
            let folder = content::read_folder(root)?;
            for entry in folder.entries.iter().chain(folder.broken()) {
                if entry.id == self.id {
                    return Err(format!(
                        "{} already holds this note. Nothing was restored.",
                        entry.path
                    ));
                }
            }
            for error in &folder.errors {
                if folder
                    .text(&error.path)
                    .is_none_or(|text| content::file_id(text).named() == Some(self.id))
                {
                    return Err(format!("Check {} before restoring the note.", error.path));
                }
            }
        }
        Ok(Checked {
            target: self,
            sessions,
            seen,
            boards: None,
            placement: None,
        })
    }

    /// Timeline stores locations as unmarked names. A rename only drops the
    /// old name. The aliases of that location still work.
    pub(super) fn check_place(&self, folder: &Path, dropped: Option<&str>) -> Result<(), String> {
        if !self.locations.is_empty()
            && let Ok(text) = std::fs::read_to_string(folder.join(super::timeline::FILE))
            && let Ok(events) = super::timeline::parse(&text)
            && events.iter().any(|event| {
                self.at_place(&event.place)
                    && dropped
                        .is_none_or(|name| content::links::same_name(event.place.trim(), name))
            })
        {
            return Err(linked_by(super::timeline::FILE));
        }
        Ok(())
    }
}

impl AsRef<[Target]> for Target {
    fn as_ref(&self) -> &[Target] {
        std::slice::from_ref(self)
    }
}

impl<T: AsRef<[Target]>> Checked<T> {
    /// Delete, Undo create and Undo relationship all read the folders and
    /// take their stamps once, even when a field edit made several notes.
    pub(super) fn removing(
        target: T,
        campaign: &Campaign,
        fresh: Option<&ContentIndex>,
        original: Option<Arc<super::batch::FileAct>>,
        change: Option<&Change>,
    ) -> Result<Self, Refusal> {
        let root = &campaign.path;
        let folder = crate::session_notes::folder(campaign)
            .unwrap_or_else(|_| root.join(crate::session_notes::DEFAULT_FOLDER));
        let sessions = (!folder.starts_with(root)).then(|| folder.clone());
        let seen = seen(root, sessions.as_deref(), fresh)?;
        let notes = content::read_folder(root)?;
        let outside = sessions.as_deref().map(content::read_folder).transpose()?;
        let boards = crate::canvas::stamps(root)?;
        let targets = target.as_ref();
        let mut retiring: HashSet<_> = targets.iter().map(|t| t.path.as_str()).collect();
        if let Some(change) = change {
            // Undo replaces the exact after-image. Check the restored bytes
            // for links that would survive, even elsewhere in that same note.
            if targets
                .iter()
                .any(|t| t.source(&change.path, change.before()))
            {
                return Err(linked_by(&change.path).into());
            }
            retiring.insert(change.path.as_str());
        }
        let mut placement = None;
        for t in targets {
            let mut links = BTreeSet::new();
            t.check_folder(root, root, &notes, &retiring, &mut links)?;
            if let Some((folder, outside)) = sessions.as_deref().zip(outside.as_deref()) {
                t.check_folder(folder, root, outside, &retiring, &mut links)?;
            }
            if t.check_place(&folder, None).is_err() {
                links.insert(super::indexed_path(
                    root,
                    &folder.join(super::timeline::FILE),
                ));
            }
            if let Some(first) = links.first() {
                let reason = if links.len() == 1 {
                    linked_by(first)
                } else {
                    format!(
                        "{} files link to {}. Remove those links first, starting with {first}.",
                        links.len(),
                        t.path
                    )
                };
                return Err(Refusal {
                    reason,
                    links: Some(links.into_iter().collect::<Vec<_>>().join("\n").into()),
                    offset: 0,
                });
            }
            placement = crate::canvas::check_removal(root, t, &boards, original.clone())?;
        }
        Ok(Self {
            target,
            sessions,
            seen,
            boards: Some(boards),
            placement,
        })
    }
}

impl Change {
    pub(super) fn check_links(
        &self,
        campaign: &Campaign,
        index: &ContentIndex,
    ) -> Result<Checked<Vec<Target>>, String> {
        let targets = self
            .created
            .iter()
            .map(|made| {
                let at = index
                    .at_file(made.id, &made.path)
                    .filter(|&at| index.items[at].is_campaign_file())
                    .ok_or_else(|| made.changed(campaign).unwrap_or_else(|| CHANGED.into()))?;
                Ok(Target::of(&index.items[at].entry, index))
            })
            .collect::<Result<Vec<_>, String>>()?;
        Checked::removing(targets, campaign, Some(index), None, Some(self))
            .map_err(|error| error.reason)
    }
}

impl Checked<Vec<Target>> {
    pub(super) fn drafts(
        self,
        campaign: Uuid,
        readers: [&Reader; 2],
        index: Option<&ContentIndex>,
        mut other: impl FnMut(&Target) -> bool,
    ) -> Result<Self, String> {
        for target in &self.target {
            if protected(target, campaign, readers, index, &mut other) {
                return Err(target.draft_refusal());
            }
        }
        Ok(self)
    }
}

impl Reader {
    pub(super) fn undo_links(
        &mut self,
        ticket: Ticket,
        campaign: &Campaign,
        note: Uuid,
        checked: Result<Checked<Vec<Target>>, String>,
    ) -> Option<super::Go> {
        let texts = &self.held.texts;
        let result = self
            .held
            .results
            .undo_with_ticket(ticket, |result, ticket| {
                let ReaderResult::Change(_, change) = result else {
                    return Err((ticket, CHANGED.into()));
                };
                checked
                    .and_then(|mut checked| checked.unchanged(&campaign.path))
                    .and_then(|_| super::owned(change, campaign)?.undo(texts))
                    .map_err(|why| (ticket, why))
            });
        match result {
            Ok((result, ())) => {
                self.record_files(&result);
                if self.showing == Some(note) {
                    self.error = None;
                }
                Some(super::Go::Reload(note))
            }
            Err(results::ByTicket::Failed((ticket, why))) => {
                self.held.results.refuse_links(&ticket, why);
                None
            }
            Err(results::ByTicket::Gone) => None,
        }
    }
}

pub(super) struct Refusal {
    pub reason: String,
    pub links: Option<Arc<str>>,
    pub offset: usize,
}

impl From<String> for Refusal {
    fn from(reason: String) -> Self {
        Self {
            reason,
            links: None,
            offset: 0,
        }
    }
}

const CHANGED: &str = "A file changed during the check. Try again.";

impl<T> Checked<T> {
    /// Only at the commit of an explicit removal or restore. The file being
    /// written is guarded by exact bytes. A note or board can acquire a
    /// reference even after the worker answers. Check both sets of stamps.
    pub(super) fn unchanged(&mut self, root: &Path) -> Result<(), String> {
        if let Some(boards) = &self.boards
            && *boards != crate::canvas::stamps(root)?
        {
            return Err(CHANGED.into());
        }
        let mut same = |path, stamp| self.seen.remove(&path) == Some(stamp);
        if visit_stamps(root, None, &mut same)
            && self
                .sessions
                .as_deref()
                .is_none_or(|folder| visit_stamps(folder, Some(root), &mut same))
            && self.seen.is_empty()
        {
            Ok(())
        } else {
            Err(CHANGED.into())
        }
    }
}

pub(super) fn protected(
    target: &Target,
    campaign: Uuid,
    readers: [&Reader; 2],
    index: Option<&ContentIndex>,
    other: impl FnOnce(&Target) -> bool,
) -> bool {
    readers[0].held.texts.protects(target, campaign)
        || readers
            .iter()
            .any(|reader| reader.protects(target, campaign, index))
        || other(target)
}

fn linked_by(path: &str) -> String {
    format!("{path} links to this note. Remove the link first.")
}

impl Creations {
    pub fn end_superseded(&mut self) {
        self.by_note.retain(|owner, slot| {
            slot.result
                .get(owner)
                .is_some_and(|shown| !shown.value().made.act.superseded())
        });
    }

    /// A new action ends Undo create, even if its own Undo puts back the same bytes.
    pub fn changed(&mut self, campaign: Uuid, note: Uuid) {
        self.by_note.remove(&Owner { campaign, note });
    }

    pub fn record(&mut self, campaign: &Campaign, made: MadeNote, card: Option<SavedCard>) -> Uuid {
        let owner = Owner {
            campaign: campaign.id,
            note: made.id,
        };
        let mut slot = Slot::default();
        slot.result.record(Creation {
            owner,
            root: campaign.path.clone(),
            stamp: Stamp::of(&campaign.path.join(&made.relative)),
            made,
            card,
        });
        self.by_note.insert(owner, slot);
        owner.note
    }

    pub fn messages<'f>(
        &mut self,
        frame: &'f PaneFrame,
        messages: &mut Messages<'f, FooterAct>,
        item: &Item,
        index: &ContentIndex,
        reader: &Reader,
    ) {
        let Some(campaign) = index.campaign.as_ref().filter(|_| item.is_campaign_file()) else {
            return;
        };
        let owner = Owner {
            campaign: campaign.id,
            note: item.entry.id,
        };
        let Some(slot) = self.by_note.get_mut(&owner) else {
            return;
        };
        let check = (index.generation(), reader.held.texts.writes());
        if slot.checked != Some(check)
            && self
                .checking
                .as_ref()
                .is_none_or(|pending| pending.owner != owner)
        {
            slot.checked = Some(check);
            slot.result
                .disk_changed(|creation| creation.unchanged().unwrap_or(true));
            if slot.result.is_empty() {
                self.by_note.remove(&owner);
                return;
            }
        }
        if let Some(shown) = slot.result.get(&owner)
            && shown.value().belongs_to(campaign)
            && shown.value().made.relative == item.entry.path
        {
            let warning = shown.value().made.act.warning();
            messages.kept(shown.outcome(frame, |creation| {
                let detail = if creation.placement().is_some() {
                    crate::sentence!("Undo removes the note and its card.")
                } else {
                    crate::sentence!("Saved in {}.", creation.made.relative)
                };
                let done = Done::named(Verb::Create, &creation.made.name)
                    .more(detail)
                    .undo(FooterAct::UndoCreation(owner.note));
                if self.checking.is_some() {
                    done.undo_blocked(crate::sentence!("Checking notes for links."))
                        .into()
                } else {
                    done.into()
                }
            }));
            if let Some(words) = warning {
                messages.outcome(FaultMessage::new(&ReaderFault::Action(words.to_owned())));
            }
            if let Some(words) = &slot.error {
                messages.outcome(FaultMessage::new(&ReaderFault::Action(words.clone())));
            }
        }
    }

    pub fn press(&mut self, note: Uuid, ticket: Ticket, index: &ContentIndex, ctx: &StateContext) {
        if self.checking.is_some() {
            return;
        }
        let Some(campaign) = &index.campaign else {
            return;
        };
        let owner = Owner {
            campaign: campaign.id,
            note,
        };
        let Some(slot) = self.by_note.get_mut(&owner) else {
            return;
        };
        let Some(shown) = slot.result.get_by(&ticket) else {
            return;
        };
        let creation = shown.value();
        if !creation.belongs_to(campaign) {
            return;
        }
        let Some(at) = index
            .at_file(note, &creation.made.relative)
            .filter(|&at| index.items[at].is_campaign_file())
        else {
            slot.error =
                Some("Splat cannot find this note. Reload from disk and try again.".into());
            return;
        };
        let target = Target::of(&index.items[at].entry, index);
        let campaign = campaign.clone();
        let made = creation.made.clone();
        let placement = creation.placement();
        slot.error = None;
        self.checking = Some(Checking {
            owner,
            ticket,
            reader: None,
            answer: ctx.background(move || {
                super::made_unchanged(&campaign.path, &made)?;
                Checked::removing(vec![target], &campaign, None, placement, None)
                    .map_err(|error| error.reason)
            }),
        });
    }

    pub fn press_links(
        &mut self,
        reader: &Reader,
        ticket: Ticket,
        index: Arc<ContentIndex>,
        ctx: &StateContext,
    ) {
        if self.checking.is_some() {
            return;
        }
        let Some(shown) = reader.held.results.get_by(&ticket) else {
            return;
        };
        let ReaderResult::Change(source, change) = shown.value() else {
            return;
        };
        let Some(campaign) = index.campaign.clone().filter(|c| c.id == source.campaign) else {
            return;
        };
        let change = change.clone();
        self.checking = Some(Checking {
            owner: Owner {
                campaign: campaign.id,
                note: source.id,
            },
            reader: Some(reader.held.number),
            ticket,
            answer: ctx.background(move || {
                let fresh = index.checked()?;
                change.check_links(&campaign, &fresh)
            }),
        });
    }

    /// Consume only the pressed ticket, and only after checking the open campaign,
    /// both readers and any work started while the folder was being read.
    pub fn poll(
        &mut self,
        active: Option<&Campaign>,
        readers: [&mut Reader; 2],
        index: Option<&ContentIndex>,
        other_draft: impl FnMut(&Target) -> bool,
        restore: impl FnOnce(&SavedCard) -> Result<(), String>,
    ) -> Option<(Uuid, Option<SavedCard>)> {
        let checking = self.checking.as_ref()?;
        let checked = match checking.answer.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("The check stopped. Try Undo again.".into())
            }
            Ok(result) => result,
        };
        let Checking {
            owner,
            ticket,
            reader,
            ..
        } = self.checking.take()?;
        let checked = checked.and_then(|checked| {
            checked.drafts(
                owner.campaign,
                [&*readers[0], &*readers[1]],
                index,
                other_draft,
            )
        });
        if let Some(number) = reader {
            let active = active.filter(|c| c.id == owner.campaign)?;
            let reader = readers.into_iter().find(|r| r.held.number == number)?;
            reader.undo_links(ticket, active, owner.note, checked);
            return None;
        }
        let slot = self.by_note.get_mut(&owner)?;
        match slot.result.undo_by(ticket, |creation| {
            let mut checked = checked?;
            let campaign = active
                .filter(|campaign| creation.belongs_to(campaign))
                .ok_or_else(|| super::made_changed(&creation.made))?;
            if !creation.unchanged()? {
                return Err(super::made_changed(&creation.made));
            }
            if let Some(card) = &creation.card {
                restore(card)?;
            }
            checked.unchanged(&creation.root)?;
            super::unmake_checked(
                campaign,
                &creation.made,
                &readers[0].held.texts,
                checked.placement,
            )
            .map(|warning| {
                readers[0].held.texts.file_written(
                    &creation.root.join(&creation.made.relative),
                    warning.as_deref(),
                );
            })
            .map_err(super::UnmakeError::reason)
        }) {
            Ok((creation, ())) => {
                self.by_note.remove(&owner);
                Some((owner.note, creation.card))
            }
            Err(results::ByTicket::Failed(words)) => {
                slot.error = Some(words);
                None
            }
            Err(results::ByTicket::Gone) => None,
        }
    }

    pub fn checking(&self) -> bool {
        self.checking.is_some()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn wait(&mut self) {
        if let Some(check) = &mut self.checking {
            crate::state_context::wait_for_answer(&mut check.answer);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "the outside edits and sync copies under test"
    )]
    use super::*;
    use crate::world::{WorldType, create_made, texts::Place};
    use std::fs;

    struct Trial {
        _dir: tempfile::TempDir,
        campaign: Campaign,
        owner: Owner,
        made: MadeNote,
        index: ContentIndex,
        creations: Creations,
        world: Reader,
        lookup: Reader,
    }

    impl Trial {
        fn new(kind: &WorldType) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let campaign = Campaign::local(Uuid::new_v4(), "Sample", dir.path());
            let made = create_made(&campaign, "Rook", kind, "").unwrap();
            let owner = Owner {
                campaign: campaign.id,
                note: made.id,
            };
            let mut creations = Creations::default();
            creations.record(&campaign, made.clone(), None);
            let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
            let notes = crate::world::texts::WorldNotes::default();
            let world = notes.reader();
            let lookup = notes.reader();
            Self {
                _dir: dir,
                campaign,
                owner,
                made,
                index,
                creations,
                world,
                lookup,
            }
        }

        fn path(&self) -> PathBuf {
            self.campaign.path.join(&self.made.relative)
        }

        fn start(&mut self) {
            let ticket = self.creations.by_note[&self.owner]
                .result
                .get(&self.owner)
                .unwrap()
                .ticket_for_caller_test();
            self.creations
                .press(self.owner.note, ticket, &self.index, &StateContext::new());
            assert!(self.creations.checking());
            self.creations.wait();
        }

        fn finish(&mut self) -> Option<Uuid> {
            let result = self.creations.poll(
                Some(&self.campaign),
                [&mut self.world, &mut self.lookup],
                Some(&self.index),
                |_| false,
                |_| Ok(()),
            );
            assert!(!self.creations.checking());
            result.map(|(id, _)| id)
        }

        fn refused(&mut self, why: &str) {
            assert_eq!(self.finish(), None, "should keep the file because of {why}");
            let words = self.creations.by_note[&self.owner]
                .error
                .as_deref()
                .unwrap();
            assert!(words.contains(why), "{words} does not name {why}");
        }
    }

    #[test]
    fn creation_undo_respects_the_original_placement_and_later_cards() {
        use crate::canvas::Board;
        for card_first in [false, true] {
            let mut trial = Trial::new(&WorldType::NPC);
            let root = trial.campaign.path.clone();
            let path = root.join("Canvases/Ferry.canvas");
            let mut board = Board::create(&root, "Ferry").unwrap();
            let before = fs::read(&path).unwrap();
            let add = |b: &mut Board| {
                b.add(&trial.made.relative, Some(trial.made.id), 20, 40, 240, 280)
                    .unwrap()
            };
            let id = add(&mut board);
            trial.creations.record(
                &trial.campaign,
                trial.made.clone(),
                board.placement_undo().map(SavedCard::Canvas),
            );
            let mut other = Board::create(&root, "Vote").unwrap();
            let second = add(&mut other);
            trial.start();
            trial.refused("Vote.canvas");
            other.remove_card(&second).unwrap();
            let untouched = fs::read(root.join("Canvases/Vote.canvas")).unwrap();
            if card_first {
                board.move_card(&id, 22, 50).unwrap();
                trial.start();
                trial.refused("Ferry.canvas");
                board.remove_card(&id).unwrap();
            }
            trial.start();
            let undone = trial.finish();
            assert_eq!(
                (
                    undone,
                    trial.path().exists(),
                    fs::read(&path).unwrap(),
                    fs::read(root.join("Canvases/Vote.canvas")).unwrap()
                ),
                (Some(trial.made.id), false, before, untouched),
                "Undo leaves no broken card. Card removed first = {card_first}"
            );
        }
    }

    #[test]
    fn canvas_text_links_survive_creation_undo() {
        let mut trial = Trial::new(&WorldType::NPC);
        let path = trial.campaign.path.join("Canvases/Ferry.canvas");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let write = |text: &str| {
            let bytes =
                serde_json::json!({"nodes":[{"type":"text","id":"map","text":text}]}).to_string();
            fs::write(&path, &bytes).unwrap();
            bytes
        };
        for text in ["[[Rook]]", "[Captain](../NPCs/Rook.md)"] {
            let before = write(text);
            trial.start();
            assert_eq!(trial.finish(), None, "text card protects {text}");
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                before,
                "keep text card bytes for {text}"
            );
        }
        write("Example: `[[Rook]]`\n\n```\n[Captain](../NPCs/Rook.md)\n```");
        trial.start();
        assert_eq!(
            trial.finish(),
            Some(trial.made.id),
            "examples are not links"
        );
    }

    #[test]
    fn a_fresh_check_reads_links_and_duplicates_added_after_the_index() {
        let mut trial = Trial::new(&WorldType::NPC);
        let id = trial.made.id;
        let other = trial.campaign.path.join("Sessions/Outside.md");
        fs::create_dir_all(other.parent().unwrap()).unwrap();
        for words in [
            "[[Rook#Log|the captain]]".into(),
            "[[../NPCs/Rook#^ford|crossing]]".into(),
            "![[NPCs/Rook]]".into(),
            format!("[[{id}|someone]]"),
            "[Captain](../NPCs/Rook.md)".into(),
            "[Captain]( ../NPCs/Rook.md )".into(),
            "[Captain](<splat-note:Rook>)".into(),
            "See [Captain][watch].\n\n[watch]: ../NPCs/Rook.md".into(),
            format!(
                "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_name: Gate\nsplat_type: npc\nsplat_home: Rook\n---\n",
                Uuid::new_v4()
            ),
            format!(
                "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_name: Guild\nsplat_type: organization\nsplat_leader: Rook\n---\n",
                Uuid::new_v4()
            ),
            format!(
                "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_name: Dinner\nsplat_type: event\nsplat_participants: [Rook]\n---\n",
                Uuid::new_v4()
            ),
            format!(
                "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_name: Dock\nsplat_type: location\nsplat_relationships: ['Managed by [[Rook|the captain]]']\n---\n",
                Uuid::new_v4()
            ),
            format!(
                "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_name: Gate\nsplat_type: npc\nsplat_home: {{ id: {id} }}\n---\n",
                Uuid::new_v4()
            ),
            trial.made.text().to_owned(),
            format!("---\nsplat_id: {id}\nsplat_kind: [\n---\n"),
        ] {
            fs::write(&other, &words).unwrap();
            trial.start();
            assert_eq!(trial.finish(), None, "a dependency must keep Rook: {words}");
            let refusal = trial.creations.by_note[&trial.owner]
                .error
                .as_deref()
                .unwrap();
            assert!(refusal.contains("Outside.md"), "{refusal}");
            assert_eq!(fs::read_to_string(trial.path()).unwrap(), trial.made.text());
            assert_eq!(fs::read_to_string(&other).unwrap(), words);
        }
        fs::write(&other, "Other words. `[[Rook]]`").unwrap();
        trial.start();
        fs::write(trial.campaign.path.join("portrait.png"), b"new image").unwrap();
        assert_eq!(trial.finish(), Some(id));
        assert!(!trial.path().exists());
        assert_eq!(
            fs::read_to_string(other).unwrap(),
            "Other words. `[[Rook]]`"
        );
    }

    #[test]
    fn a_link_or_copy_arriving_after_the_check_keeps_both_notes() {
        let mut trial = Trial::new(&WorldType::NPC);
        let other = trial.campaign.path.join("Other.md");
        for words in ["[[Rook]]".to_owned(), trial.made.text().to_owned()] {
            fs::write(&other, "Not yet").unwrap();
            trial.start();
            fs::write(&other, &words).unwrap();
            trial.refused(CHANGED);
            assert_eq!(fs::read_to_string(&other).unwrap(), words);
            assert_eq!(fs::read_to_string(trial.path()).unwrap(), trial.made.text());
        }
        fs::write(&other, "Not yet").unwrap();
        trial.start();
        let mut board = crate::canvas::Board::create(&trial.campaign.path, "Late").unwrap();
        board
            .add(&trial.made.relative, None, 2, 3, 240, 180)
            .unwrap();
        trial.refused(CHANGED);
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_stamp_check_keeps_undo_creation() {
        let mut trial = Trial::new(&WorldType::NPC);
        let path = trial.path();
        let folder = path.parent().unwrap();
        let aside = trial.campaign.path.join("aside");
        fs::rename(folder, &aside).unwrap();
        std::os::unix::fs::symlink(folder, folder).unwrap();
        let frame = PaneFrame::new();
        let mut messages = Messages::new();
        let item = &trial.index.items[trial.index.position(trial.owner.note).unwrap()];
        trial
            .creations
            .messages(&frame, &mut messages, item, &trial.index, &trial.world);
        fs::remove_file(folder).unwrap();
        fs::rename(&aside, folder).unwrap();
        assert!(
            trial.creations.by_note.contains_key(&trial.owner),
            "a failed metadata lookup keeps Undo creation"
        );
        trial.start();
        assert_eq!(
            trial.finish(),
            Some(trial.owner.note),
            "retry verifies the original stamp"
        );
    }

    #[test]
    fn changed_moved_or_replaced_files_stay_even_at_the_original_path() {
        for kind in [WorldType::NONE, WorldType::NPC] {
            let mut trial = Trial::new(&kind);
            let path = trial.path();
            let moved = trial.campaign.path.join("Moved.md");
            let changed = trial.made.text().replace('\n', "\r\n");
            fs::write(&path, &changed).unwrap();
            trial.start();
            trial.refused("changed or moved");
            assert_eq!(fs::read_to_string(&path).unwrap(), changed);
            fs::rename(&path, &moved).unwrap();
            trial.start();
            trial.refused("Splat cannot find Rook.md");
            assert!(
                matches!(
                    super::super::unmake(&trial.campaign, &trial.made, &trial.world.held.texts),
                    Err(super::super::UnmakeError::Ended(reason)) if reason.starts_with("Splat cannot find Rook.md.")
                ),
                "Linked note Undo ends and names a missing file"
            );
            assert!(!path.exists());
            assert_eq!(fs::read_to_string(&moved).unwrap(), changed);
            fs::write(&path, trial.made.text()).unwrap();
            fs::remove_file(&moved).unwrap();
            trial.start();
            trial.refused("changed or moved");
            assert_eq!(fs::read_to_string(&path).unwrap(), trial.made.text());
        }
    }

    #[test]
    fn the_answer_belongs_to_the_pressed_receipt() {
        let mut trial = Trial::new(&WorldType::NONE);
        trial.start();
        fs::remove_file(trial.path()).unwrap();
        let made = create_made(&trial.campaign, "Rook", &WorldType::NONE, "").unwrap();
        trial.creations.record(&trial.campaign, made, None);
        assert_eq!(trial.finish(), None);
        assert!(trial.path().exists());
        trial.start();
        assert_eq!(trial.finish(), Some(trial.made.id));
    }

    #[test]
    fn both_readers_protect_work_started_while_the_check_ran() {
        let mut trial = Trial::new(&WorldType::NPC);
        let campaign = trial.campaign.id;
        let id = trial.made.id;
        let other = create_made(&trial.campaign, "Other", &WorldType::NPC, "")
            .unwrap()
            .id;
        trial.index = ContentIndex::load(&[], Some(&trial.campaign)).unwrap();
        trial.start();
        trial
            .world
            .texts()
            .set_rename(campaign, id, Some("Rookery".into()));
        trial.refused("unsaved name");
        assert_eq!(
            trial.lookup.texts().rename_draft(campaign, id).as_deref(),
            Some("Rookery")
        );
        trial.world.texts().set_rename(campaign, id, None);
        trial.start();
        trial.lookup.open_log(campaign, id, "Rook", "Keep this");
        trial.refused("unsaved");
        assert!(trial.lookup.unsaved(id));
        trial.lookup.discard_log(campaign, id, "Keep this");
        trial.start();
        trial
            .world
            .open_log(campaign, other, "Other", "See [[Rook]]");
        trial.refused("unsaved");
        trial.start();
        trial
            .world
            .set_log_words(campaign, other, "See [the captain](../NPCs/Rook.md)");
        trial.refused("unsaved");
        trial.start();
        trial
            .world
            .set_log_words(campaign, other, "See [[../NPCs/Rook#^ford|crossing]]");
        trial.refused("unsaved");
        trial
            .world
            .set_log_words(campaign, other, "A separate edit");
        trial.start();
        let item = &trial.index.items[trial.index.position(id).unwrap()];
        let texts = trial.lookup.texts();
        texts.view(&trial.campaign, item, Place::Lookup).unwrap();
        texts.edited(campaign, id, Place::Lookup, "Keep this too");
        trial.refused("unsaved");
        assert!(trial.lookup.texts().unsaved_at(id, Place::Lookup));
        assert!(trial.world.unsaved(other));
        assert_eq!(fs::read_to_string(trial.path()).unwrap(), trial.made.text());
        assert!(trial.world.texts().discard(campaign, id).is_some());
        trial
            .world
            .texts()
            .set_rename(campaign, other, Some("Other draft".into()));
        trial.start();
        assert_eq!(trial.finish(), Some(id));
        assert_eq!(
            trial.world.texts().rename_draft(campaign, other).as_deref(),
            Some("Other draft")
        );
    }
}
