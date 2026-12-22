//! Links to the campaign's notes and Timeline events, as every note editor finds and writes them,
//! and the unfinished names and characters that belong to a note.
use super::{DiscardedDraft, DraftId, SplatRoot, kit};
use crate::lookup::{Changed, ContentIndex, EntryFile, NoteFile, card::Destination};
use crate::sessions::StoryTask;
use crate::timeline::EventNames;
use crate::world::{SuggestedPlace, UnmakeError, WorldType, attach};
use crate::{Page, Splat};
use gpui::{App, Context, WeakEntity, Window};
use kit::note_editor::{EntryName, NamePlace, NpcAction, NpcCard};
use kit::picker::Detail;
use kit::{Made, NewNote, NoteKey, NoteLink, PickerRow};
use splat::content::links::{Inside, LinkText, RelativePath};
use splat_content::recovery::key;
use splat_content_ui::note_draft::headings::{self, LinkHeading, link_heading_words};
use splat_content_ui::note_editor::LinkContext;
use splat_content_ui::note_editor::history::{BodyRevision, Snapshot};
use splat_content_ui::npc_generator::{Generated, Tables};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Weak};
use uuid::Uuid;

const NO_CAMPAIGN: &str = "Open a campaign first.";
const LOADING: &str = "The campaign’s notes are still loading.";
const GONE: &str = "That note is gone from the campaign.";

/// The note that an editor writes in. Its unfinished names and character stay with it in every
/// view of the note.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub(crate) enum Host {
    Session(Option<Uuid>),
    Event(String),
    /// An encounter or a group.
    Encounter(Uuid),
    World(Uuid),
    Template(Rc<Path>),
}

enum Card {
    Held(NpcCard),
    Discarded(Uuid, Rc<Generated>),
}

pub(super) type NameKey = (Host, WorldType, String);

#[derive(Clone, Default)]
struct Drafts {
    cards: Rc<RefCell<BTreeMap<Host, Card>>>,
    names: Rc<RefCell<BTreeMap<NameKey, EntryName>>>,
    /// The name that a menu asked for. The editor that shows its place takes it while it draws.
    request: Rc<RefCell<Option<(NameKey, String)>>>,
}

pub(super) struct HeldDraft {
    pub host: Host,
    pub label: String,
    pub name: Option<(WorldType, String)>,
}

#[derive(Default)]
pub(crate) struct EditorDrafts(BTreeMap<Uuid, Drafts>, splat_content::recovery::Editor);

/// `Storyline title · Ash · the task's words (2)`.
fn name_label(kind: &WorldType, task: &str, words: &str) -> String {
    let prompt = kind.definition().map_or("Note name", |def| def.prompt);
    let label = format!("{prompt} · {words}");
    let numbered = task.split_once(' ').and_then(|(prior, line)| {
        let prior: usize = prior.parse().ok()?;
        Some((prior, line.split_once("] ").map_or(line, |(_, text)| text)))
    });
    let command = task.strip_prefix('/').and_then(|key| key.split_once(' '));
    match (numbered, command) {
        (Some((0, text)), _) => format!("{label} · {}", text.replace('\n', " ")),
        (Some((prior, text)), _) => {
            format!(
                "{label} · {} ({})",
                text.replace('\n', " "),
                prior.saturating_add(1)
            )
        }
        (_, Some((line, _))) => format!("{label} · Line {line}"),
        _ if task.is_empty() => label,
        _ => format!("{label} · {task}"),
    }
}

impl EditorDrafts {
    pub(super) fn held(&self, campaign: Uuid) -> Vec<HeldDraft> {
        let Some(local) = self.0.get(&campaign) else {
            return Vec::new();
        };
        let (cards, names) = (local.cards.borrow(), local.names.borrow());
        let cards = cards.iter().filter_map(|(host, card)| {
            let Card::Held(card) = card else { return None };
            Some(HeldDraft {
                host: host.clone(),
                label: format!("NPC · {}", card.draft.borrow().current().name),
                name: None,
            })
        });
        let names = names.iter().map(|((host, kind, task), name)| HeldDraft {
            host: host.clone(),
            label: name_label(kind, task, &name.words),
            name: Some((kind.clone(), task.clone())),
        });
        cards.chain(names).collect()
    }

    pub(super) fn request_name(&self, campaign: Uuid, key: NameKey, label: String) {
        if let Some(local) = self.0.get(&campaign)
            && local.names.borrow().contains_key(&key)
        {
            local.request.replace(Some((key, label)));
        }
    }

    pub(crate) fn recover(&mut self, drafts: &mut splat_content::recovery::Drafts) {
        let Some(campaign) = drafts.campaign() else {
            return;
        };
        let local = self.0.entry(campaign).or_default();
        let (claim, saved) = drafts.claim::<Vec<(NameKey, EntryName)>>(&self.1, key::ENTRY_NAMES);
        let mut names = local.names.borrow_mut();
        for (key, value) in saved.into_iter().flatten() {
            names.entry(key).or_insert(value);
        }
        claim.changes(drafts, !names.is_empty(), || Vec::from_iter(names.iter()));

        let mut cards = local.cards.borrow_mut();
        let (claim, saved) = drafts.claim::<Vec<(Host, Generated)>>(&self.1, key::SLASH_NPCS);
        for (host, npc) in saved.into_iter().flatten() {
            let held = || Card::Held(NpcCard::new(npc));
            cards.entry(host).or_insert_with(held);
        }
        let held = cards.iter().filter_map(|(host, card)| match card {
            Card::Held(card) => Some((host, &card.draft)),
            Card::Discarded(..) => None,
        });
        let held: Vec<_> = held.collect();
        claim.changes(drafts, !held.is_empty(), || held);
    }
}

impl Drafts {
    fn npc_action(&self, host: &Host, action: NpcAction) -> Option<NpcCard> {
        let mut cards = self.cards.borrow_mut();
        let next = match (cards.get(host), action) {
            (None | Some(Card::Discarded(..)), NpcAction::Rolled(card)) => Card::Held(card),
            (Some(Card::Held(now)), NpcAction::Saved(id)) if now.id == id => {
                cards.remove(host);
                return None;
            }
            (Some(Card::Held(now)), NpcAction::Discard(id)) if now.id == id => {
                Card::Discarded(id, Rc::new(now.draft.borrow().current().clone()))
            }
            (Some(Card::Discarded(now, npc)), NpcAction::UndoDiscard(id)) if *now == id => {
                let card = NpcCard::new((**npc).clone());
                cards.insert(host.clone(), Card::Held(card.clone()));
                return Some(card);
            }
            _ => return None,
        };
        cards.insert(host.clone(), next);
        None
    }
}

impl Splat {
    pub(super) fn session_name(&mut self, id: Uuid) -> String {
        let note = self.sessions.gv_note_of(id);
        note.map_or_else(|| "Unavailable session".to_owned(), |note| note.label())
    }

    /// The host's page and its name there.
    pub(super) fn host_name(&mut self, host: &Host) -> (&'static str, String) {
        let name = match host {
            Host::Session(id) => {
                let name = id.map(|id| self.session_name(id));
                return ("Session", name.unwrap_or_default());
            }
            Host::Template(path) => {
                let name = path.file_stem().unwrap_or_default().to_string_lossy();
                return ("Templates", name.into_owned());
            }
            Host::World(id) => {
                let index = self.lookup.index();
                let name = index
                    .and_then(|index| Some(index.items[index.position(*id)?].entry.name.clone()));
                return ("World", name.unwrap_or_default());
            }
            Host::Event(id) => {
                let at = self.timeline.position(id);
                let name = at.map(|at| self.timeline.events()[at].title.clone());
                return ("Timeline", name.unwrap_or_default());
            }
            Host::Encounter(id) => {
                let encounters = &self.encounters;
                encounters
                    .encounter_name(*id)
                    .or_else(|| encounters.group_name(*id))
            }
        };
        ("Encounters", name.unwrap_or_default().to_owned())
    }
}

impl Host {
    pub(super) fn available(&self, app: &mut Splat) -> bool {
        match self {
            Self::Session(Some(id)) => app.sessions.gv_note_of(*id).is_some(),
            Self::Session(None) => app.sessions.gv_selected().is_none(),
            Self::Template(path) => {
                let templates = app.sessions.gv_templates();
                let mut paths = templates.iter().map(|template| template.path.as_deref());
                paths.any(|other| other == Some(path.as_ref()))
            }
            Self::Event(id) => app.timeline.position(id).is_some(),
            Self::World(id) => {
                let index = app.lookup.index();
                index.is_some_and(|index| index.position(*id).is_some())
            }
            Self::Encounter(id) => {
                app.encounters.encounter_name(*id).is_some()
                    || app.encounters.group_name(*id).is_some()
            }
        }
    }

    pub(super) fn open(&self, app: &mut Splat, name: &str) {
        app.page = match self {
            Self::Session(id) => {
                if let Some(id) = id {
                    app.sessions.open(*id);
                }
                Page::Sessions
            }
            Self::World(id) => {
                app.world_page.press_note(*id);
                Page::World
            }
            Self::Template(_) => {
                app.sessions
                    .keep_editing(crate::sessions::page::CloseWork::Template);
                app.sessions.gv_choose_template(name);
                Page::Sessions
            }
            Self::Event(id) => {
                app.timeline_page.reveal(id, &app.timeline);
                Page::Timeline
            }
            Self::Encounter(id) => {
                if let Some(active) = app.campaigns.active_campaign() {
                    if app.encounters.group_name(*id).is_some() {
                        app.encounters.return_to_group(*id, &active);
                    } else {
                        let _ = app.encounters.edit_from_plan(*id, None, &active);
                    }
                }
                Page::Encounters
            }
        };
    }
}

impl SplatRoot {
    pub(super) fn review_npc(&mut self, campaign: Uuid, host: Host, label: String) {
        if host.available(&mut self.app) {
            return;
        }
        let Some(local) = self.pages.editor_drafts.0.get(&campaign).cloned() else {
            return;
        };
        let (id, npc) = {
            let cards = local.cards.borrow();
            let Some(Card::Held(card)) = cards.get(&host) else {
                return;
            };
            (card.id, card.draft.borrow().current().clone())
        };
        let words = format!("{}\n\n{}", npc.name, npc.details());
        let reason = "Restore the original note to edit this character.";
        let draft = DraftId::Npc(host.clone());
        self.review_draft(draft, label, reason.into(), words, move |root| {
            let same = matches!(local.cards.borrow().get(&host), Some(Card::Held(card))
                if card.id == id && card.draft.borrow().current() == &npc);
            if !same || host.available(&mut root.app) {
                return None;
            }
            local.npc_action(&host, NpcAction::Discard(id));
            let (owner, target) = (host.clone(), host.clone());
            let (held, drafts) = (local.clone(), local.clone());
            Some(DiscardedDraft::new(
                move |_, _| {
                    let cards = held.cards.borrow();
                    matches!(cards.get(&owner), Some(Card::Discarded(now, _)) if *now == id)
                },
                move |_, _| {
                    let undo = NpcAction::UndoDiscard(id);
                    drafts.npc_action(&target, undo).is_some()
                },
            ))
        });
    }

    /// Show the name that a menu asked for and no editor took: its place in the note is gone.
    fn review_name(&mut self, local: &Drafts, key: NameKey, label: String) {
        let Some(name) = local.names.borrow().get(&key).cloned() else {
            return;
        };
        let (names, words) = (local.names.clone(), name.words.clone());
        let reason = "Splat could not find where to put this link. You can copy the name.";
        let draft = DraftId::EntryName(key.clone());
        self.review_draft(draft, label, reason.into(), words, move |root| {
            let (host, kind, task) = &key;
            if let Host::Session(Some(id)) = host
                && *kind == WorldType::STORYLINE
                && root.app.sessions.gv_selected() == Some(*id)
                && let Some(snapshot) = root.app.sessions.gv_note_snapshot()
                && StoryTask::saved(&snapshot.headings(), task).is_some()
            {
                return None;
            }
            if names.borrow().get(&key) != Some(&name) {
                return None;
            }
            let removed = names.borrow_mut().remove(&key)?;
            let (owner, restore) = (key.clone(), key.clone());
            let (held, undo) = (names.clone(), names.clone());
            Some(DiscardedDraft::new(
                move |_, _| !held.borrow().contains_key(&owner),
                move |_, _| {
                    let mut names = undo.borrow_mut();
                    names.insert(restore.clone(), removed.clone()).is_none()
                },
            ))
        });
    }
}

/// After this frame, review a requested name that no editor took while it drew.
pub(super) fn saved_name(root: &SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let campaign = root.app.campaigns.active_id();
    let local = campaign.and_then(|id| root.pages.editor_drafts.0.get(&id));
    let Some(local) = local
        .filter(|local| local.request.borrow().is_some())
        .cloned()
    else {
        return;
    };
    let weak = cx.weak_entity();
    window.defer(cx, move |_, cx| {
        let Some((key, label)) = local.request.take() else {
            return;
        };
        let _ = weak.update(cx, |root, cx| {
            if root.app.campaigns.active_id() == campaign {
                root.review_name(&local, key, label);
                cx.notify();
            }
        });
    });
}

pub(crate) fn note_links(
    root: &mut SplatRoot,
    cx: &Context<SplatRoot>,
    host: Host,
) -> kit::NoteLinks {
    links_in(root, cx, host, false)
}

/// `world_directory`: a new note can go in the directory that World shows.
pub(crate) fn links_in(
    root: &mut SplatRoot,
    cx: &Context<SplatRoot>,
    host: Host,
    world_directory: bool,
) -> kit::NoteLinks {
    let mut links = campaign_links(root, cx);
    links.world_directory = world_directory;
    links.from = match &host {
        Host::Session(Some(id)) => root.app.sessions.gv_note_of(*id).and_then(|note| {
            super::pages::sessions::note::document(&root.app.campaigns, &note.path)
        }),
        Host::World(id) => links
            .index()
            .and_then(|index| Some(NoteFile::of(&index.items[index.position(*id)?].entry))),
        _ => None,
    };
    links.owner = root.app.campaigns.active_id().map(|campaign| {
        let drafts = root.pages.editor_drafts.0.entry(campaign).or_default();
        (host, drafts.clone())
    });
    Rc::new(links)
}

fn campaign_links(root: &mut SplatRoot, cx: &Context<SplatRoot>) -> CampaignLinks {
    let index = root.app.lookup.index();
    let events = root.app.timeline.event_names_made();
    let serial = events
        .as_ref()
        .map_or(0, |events| Arc::as_ptr(events) as u64);
    let generation = index.as_ref().map_or(0, |index| index.generation());
    CampaignLinks {
        owner: None,
        from: None,
        world_directory: false,
        revision: generation.rotate_left(32) ^ serial,
        index: index.as_ref().map_or_else(Weak::new, Arc::downgrade),
        events: events.as_ref().map_or_else(Weak::new, Arc::downgrade),
        root: cx.weak_entity(),
    }
}

/// What an editor's link picker reads. It holds the indexes weakly: an editor that no page draws
/// keeps no old index.
pub struct CampaignLinks {
    from: Option<NoteFile>,
    owner: Option<(Host, Drafts)>,
    world_directory: bool,
    index: Weak<ContentIndex>,
    events: Weak<EventNames>,
    revision: u64,
    root: WeakEntity<SplatRoot>,
}

/// A row that `find` gave: an item of the content index, or an event of the events' index. The
/// picker holds it as one number.
#[derive(Clone, Copy)]
enum Place {
    Note(usize),
    Event(usize),
}

impl Place {
    fn encode(self) -> usize {
        match self {
            Self::Note(at) => at * 2,
            Self::Event(at) => at * 2 + 1,
        }
    }

    fn decode(place: usize) -> Self {
        match place % 2 {
            0 => Self::Note(place / 2),
            _ => Self::Event(place / 2),
        }
    }
}

const SPLAT_ONLY: &str = "Splat only · ";

fn event_row(events: &EventNames, at: usize) -> Option<PickerRow<NoteKey>> {
    let event = events.event(at)?;
    let only = if event.block { "" } else { SPLAT_ONLY };
    let detail = match event.day {
        0 => format!("{only}Timeline"),
        day => format!("{only}Timeline · Day {day}"),
    };
    let id = event.id.clone().into();
    Some(PickerRow {
        key: NoteKey::Event { id },
        words: event.name.clone().into(),
        detail: Some(Detail::Words(detail.into())),
    })
}

/// A campaign note says where it is; a book's entry says what it is.
fn note_row(index: &ContentIndex, at: usize) -> Option<PickerRow<NoteKey>> {
    let item = index.items.get(at)?;
    let path = &item.entry.path;
    let link = written_link(index, at, None, LinkContext::Prose);
    let detail = if !item.is_campaign_note() {
        let what = item.result_detail_marked(None);
        Detail::Words(format!("{SPLAT_ONLY}{what}").into())
    } else if matches!(link, Ok(NoteLink::Vault(_))) {
        Detail::Path(path.clone().into())
    } else {
        Detail::Words(format!("{SPLAT_ONLY}{path}").into())
    };
    Some(PickerRow {
        key: NoteKey::File {
            id: item.entry.id,
            path: path.clone().into(),
        },
        words: item.entry.name.clone().into(),
        detail: Some(detail),
    })
}

/// The link to an event. Obsidian follows it only when `Timeline.md` has a block for the event.
fn event_link(
    events: &EventNames,
    at: usize,
    shown: Option<&str>,
    context: LinkContext,
) -> Option<NoteLink> {
    let event = events.event(at)?;
    let link = match shown {
        Some(shown) => format!("[[Timeline#^{}|{shown}]]", event.id),
        None => event.link.clone(),
    };
    let (_, words) = parsed(&link)?;
    let link = for_context(&link, context);
    shown
        .is_none_or(|shown| words == shown)
        .then_some(match event.block {
            true => NoteLink::Vault(link),
            false => NoteLink::SplatOnly(link),
        })
}

/// The link to a note that no index has yet: its bare name when that can mean nothing else.
fn planned_link(index: Option<&ContentIndex>, relative: &str, name: &str) -> String {
    let name = name.trim();
    let target = relative.strip_suffix(".md").unwrap_or(relative);
    let stem = target.rsplit('/').next().unwrap_or(target);
    let free = index.is_none_or(|index| {
        !index.has_file_named(stem)
            && matches!(index.note_link(name, None), Destination::Nothing { .. })
    });
    if stem == name && free {
        return format!("[[{name}]]");
    }
    format!("[[{target}|{}]]", name.replace(['|', '[', ']'], ""))
}

/// Where a new note would go, and its link.
fn plan(root: &SplatRoot, made: Made, context: LinkContext) -> Result<NewNote, String> {
    let campaign = root.app.campaigns.active_campaign().ok_or(NO_CAMPAIGN)?;
    let none = WorldType::NONE;
    let (name, kind, shown) = match &made {
        Made::Note { name, shown } => (name, &none, shown.as_ref()),
        Made::Npc(npc) => (&npc.name, &WorldType::NPC, None),
        Made::Entry {
            name, kind, shown, ..
        } => (name, kind, shown.as_ref()),
    };
    let index = root.app.lookup.index();
    let relative = crate::world::planned_entry(&campaign, index.as_deref(), name, kind)?;
    let mut link = planned_link(index.as_deref(), &relative, name);
    if let Some(label) = shown {
        let unreadable = "A link cannot show these words. Select plain text.";
        let (target, given) = parsed(&link).ok_or(unreadable)?;
        if given != *label {
            link = format!("[[{target}|{label}]]");
            if parsed(&link) != Some((target, label.clone())) {
                return Err(unreadable.to_owned());
            }
        }
    }
    let link = for_context(&link, context);
    Ok(NewNote { made, link })
}

/// Words that move from a session note to a new note: their relative links lead to the same files.
fn moved_words(
    app: &mut Splat,
    campaign: &Path,
    session: Uuid,
    words: &str,
    to: &str,
) -> Result<String, String> {
    let note = app
        .sessions
        .gv_note_of(session)
        .ok_or("The session moved.")?;
    let from = NoteFile::session(campaign, &note.path);
    let up = "../".repeat(to.matches('/').count());
    let folder = from
        .path()
        .rsplit_once('/')
        .map_or("", |(parent, _)| parent);
    let moved = crate::world::rename_links_with(words, |target| {
        if !target.is_empty() {
            let path = RelativePath::wiki(target)?.placed(folder)?;
            return Some(format!("{up}{path}"));
        }
        // A session file outside the campaign has no path in it.
        if from.path().starts_with('/') || from.path().contains(['#', '|', '[', ']']) {
            return Some(from.id().to_string());
        }
        let path = from.path().strip_suffix(".md").unwrap_or(from.path());
        Some(format!("{up}{path}"))
    });
    Ok(moved.0)
}

fn make(
    root: &mut SplatRoot,
    new: &NewNote,
    source: Option<&Host>,
) -> Result<crate::world::MadeNote, String> {
    let campaign = root.app.campaigns.active_campaign().ok_or(NO_CAMPAIGN)?;
    let index = root.app.lookup.index();
    let index = index.as_deref();
    let none = WorldType::NONE;
    let (name, kind, words, place) = match &new.made {
        Made::Note { name, .. } => (name, &none, String::new(), None),
        Made::Npc(npc) => {
            let place = match source {
                Some(Host::World(id)) => index.and_then(|index| SuggestedPlace::of(index, *id)),
                _ => None,
            };
            (&npc.name, &WorldType::NPC, npc.details(), place)
        }
        Made::Entry {
            kind,
            name,
            summary,
            place,
            ..
        } => {
            let place = match place {
                Some(id) => {
                    let place = index.and_then(|index| {
                        let place = SuggestedPlace::of(index, *id)?;
                        (place.id(index) == Some(*id)).then_some(place)
                    });
                    Some(place.ok_or("That place changed. Choose a location again.")?)
                }
                None => None,
            };
            let words = match source {
                Some(Host::Session(Some(id))) if !summary.is_empty() => {
                    let to = crate::world::planned_entry(&campaign, index, name, kind)?;
                    moved_words(&mut root.app, &campaign.path, *id, summary, &to)?
                }
                _ => summary.clone(),
            };
            (name, kind, words, place)
        }
    };
    let made = crate::world::create_placed(&campaign, index, place.as_ref(), name, kind, &words)?;
    note_written(root, campaign.id, &made.relative);
    Ok(made)
}

fn note_written(root: &mut SplatRoot, campaign: Uuid, relative: &str) {
    let lookup = &mut root.app.lookup;
    lookup.files_written(Changed::note(campaign, relative));
    lookup.files_changed = true;
}

enum Attach {
    /// A new image, and its folder in the DM's words.
    Saved(attach::MadeImage, String),
    /// The embed of a file that the campaign already has.
    Embed(String),
}

fn slashed(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Save `image` where the campaign keeps the images of `note`. The first bytes give its kind.
fn attach(campaign: &Path, note: &Path, image: kit::NewImage) -> Result<Attach, String> {
    let (bytes, stem, extension) = match image {
        kit::NewImage::Pasted { bytes } => {
            let extension = attach::pasted(&bytes)?.to_owned();
            let stem = format!("Pasted image {}", crate::hermetic::image_stamp());
            (bytes, stem, extension)
        }
        kit::NewImage::File(path) => {
            let words = |part: Option<&std::ffi::OsStr>| {
                part.unwrap_or_default().to_string_lossy().into_owned()
            };
            let name = words(path.file_name());
            let fault = |error| crate::world::file_fault::FileFault::read(&path, &error).message();
            let mut head = Vec::new();
            let read = std::fs::File::open(&path).and_then(|file| {
                use std::io::Read;
                file.take(attach::HEAD as u64).read_to_end(&mut head)
            });
            read.map_err(fault)?;
            attach::dropped(&name, &head)?;
            if path.starts_with(campaign) {
                let mut folder = path.parent().into_iter();
                if folder.any(|folder| crate::world::scan_reaches(campaign, folder)) {
                    return Ok(Attach::Embed(attach::embed_for(campaign, &path)?));
                }
                return Err(format!(
                    "“{name}” is in a folder Splat does not read (a hidden folder, or a link to another folder), so it cannot show here. Move it, then try again."
                ));
            }
            let bytes = std::fs::read(&path).map_err(fault)?;
            let extension = words(path.extension()).to_lowercase();
            (bytes, words(path.file_stem()), extension)
        }
    };
    let folder = attach::folder_for(campaign, note);
    let made = attach::save(campaign, &folder, &stem, &extension, &bytes)?;
    let words = if Some(folder.as_path()) == note.parent() {
        "the note’s folder".to_owned()
    } else if folder == campaign {
        "the campaign folder".to_owned()
    } else {
        slashed(folder.strip_prefix(campaign).unwrap_or(&folder))
    };
    Ok(Attach::Saved(made, words))
}

/// The target and the shown words of a text that is one wiki link, as the reader parses it.
fn parsed(link: &str) -> Option<(String, String)> {
    use pulldown_cmark::{Event, Tag, TagEnd};
    let mut events = splat_content_ui::note_editor::parse(link).map(|(event, _)| event);
    let Some(Event::Start(Tag::Paragraph)) = events.next() else {
        return None;
    };
    let Some(Event::Start(Tag::Link { dest_url, .. })) = events.next() else {
        return None;
    };
    let mut shown = String::new();
    loop {
        match events.next()? {
            Event::Text(text) => shown.push_str(&text),
            Event::End(TagEnd::Link) => break,
            _ => return None,
        }
    }
    let ends = matches!(events.next(), Some(Event::End(TagEnd::Paragraph)));
    let whole = ends && events.next().is_none() && link.starts_with("[[");
    whole.then(|| (dest_url.into_string(), shown))
}

/// In a table a bar would cut the cell.
fn for_context(link: &str, context: LinkContext) -> String {
    match context {
        LinkContext::Prose => link.to_owned(),
        LinkContext::Table => link.replace('|', "\\|"),
    }
}

/// The headings and block ids that a link can lead to.
pub(crate) fn anchors(body: &str) -> Vec<String> {
    let outline = headings::headings(body);
    let titles = outline.iter().map(|item| link_heading_words(&item.words));
    let blocks = outline.blocks(0..body.len()).filter_map(|block| {
        let headings::Kind::Words(line) = block.kind else {
            return None;
        };
        Some(
            line[headings::block_id_start(line)?..]
                .trim_end()
                .to_owned(),
        )
    });
    let all = titles.chain(blocks);
    all.filter(|word| !word.is_empty()).collect()
}

/// `link` with a heading or a block id after its name.
pub(crate) fn with_section(
    link: &str,
    heading: &str,
    context: LinkContext,
) -> Result<String, String> {
    let invalid = "Choose a heading or a block in this note.";
    let inside = link
        .strip_prefix("[[")
        .and_then(|rest| rest.strip_suffix("]]"));
    let inside = Inside::of(inside.ok_or(invalid)?);
    let heading = heading.trim();
    if heading.is_empty() || heading.contains(['[', ']', '|', '\n', '\r']) {
        return Err(invalid.to_owned());
    }
    let target = format!("{}#{heading}", LinkText::of(inside.target).name);
    let prose = match inside.label {
        Some(label) => format!("[[{target}|{label}]]"),
        None => format!("[[{target}]]"),
    };
    let reads = parsed(&prose).is_some_and(|(to, _)| to == target);
    reads
        .then(|| for_context(&prose, context))
        .ok_or_else(|| invalid.to_owned())
}

/// Whether `target` leads to the file at `at` and to no other.
fn leads_to(index: &ContentIndex, target: &str, at: usize, section: Option<&str>) -> bool {
    let entry = &index.items[at].entry;
    matches!(
        index.note_link(target, None),
        Destination::Object { id, path, heading }
            if id == entry.id && path == entry.path && heading.as_deref() == section
    )
}

/// The link to the item at `at`. Every writer of a link comes here: a link that does not lead
/// back to that file is refused.
pub(crate) fn written_link(
    index: &ContentIndex,
    at: usize,
    shown: Option<&str>,
    context: LinkContext,
) -> Result<NoteLink, String> {
    let (note, heading) = index.target_of(at);
    write_target(index, note, heading.as_deref(), shown, context)
}

/// The link to a file that a drag or a copy named earlier, by its path first.
pub(crate) fn written_entry_link(
    index: &ContentIndex,
    file: &EntryFile,
    shown: Option<&str>,
    context: LinkContext,
) -> Result<NoteLink, String> {
    let note = index.entry_of(index.at_entry_file(file)?);
    write_target(index, note, file.heading.as_deref(), shown, context)
}

fn write_target(
    index: &ContentIndex,
    note: usize,
    heading: Option<&str>,
    shown: Option<&str>,
    context: LinkContext,
) -> Result<NoteLink, String> {
    let item = &index.items[note];
    let base = index.link_to_section(note, heading);
    let inner = base.trim_start_matches("[[").trim_end_matches("]]");
    let (target, given) = inner.split_once('|').unwrap_or((inner, inner));
    let shown = shown.unwrap_or(given);
    let link = match shown == target {
        true => format!("[[{target}]]"),
        false => format!("[[{target}|{shown}]]"),
    };
    let section = heading
        .map(link_heading_words)
        .filter(|words| !words.is_empty());
    let reads = |link: &str| {
        parsed(link).is_some_and(|(found, words)| {
            words == shown && leads_to(index, &found, note, section.as_deref())
        })
    };
    let name = target.split('#').next().unwrap_or_default();
    if reads(&link) {
        let link = for_context(&link, context);
        let vault = item.is_campaign_note() && name.parse::<Uuid>().is_err();
        return Ok(match vault {
            true => NoteLink::Vault(link),
            false => NoteLink::SplatOnly(link),
        });
    }
    let suffix = section
        .as_ref()
        .map(|words| format!("#{words}"))
        .unwrap_or_default();
    let by_id = format!("[[{}{suffix}|{shown}]]", item.entry.id);
    if reads(&by_id) {
        return Ok(NoteLink::SplatOnly(for_context(&by_id, context)));
    }
    Err(format!(
        "Two files claim the id of {}, and no link can name this one alone. Repair one of them first.",
        item.entry.path
    ))
}

impl CampaignLinks {
    fn index(&self) -> Option<Arc<ContentIndex>> {
        self.index.upgrade()
    }

    fn events(&self) -> Option<Arc<EventNames>> {
        self.events.upgrade()
    }

    fn loaded(&self) -> Result<Arc<ContentIndex>, String> {
        self.index().ok_or_else(|| LOADING.to_owned())
    }

    fn in_root<T>(
        &self,
        cx: &mut App,
        act: impl FnOnce(&mut SplatRoot) -> Result<T, String>,
    ) -> Result<T, String> {
        let done = self.root.update(cx, |root, cx| {
            cx.notify();
            act(root)
        });
        done.unwrap_or_else(|_| Err(NO_CAMPAIGN.to_owned()))
    }

    pub fn link_text<'a>(&self, target: &'a str) -> LinkText<'a> {
        let parsed = LinkText::of(target);
        match self.index().filter(|_| parsed.heading.is_some()) {
            Some(index) => splat::content::links::leads_to(&*index, target).1,
            None => parsed,
        }
    }

    pub fn sections(&self, name: &str) -> Option<(NoteKey, Vec<String>)> {
        let index = self.index()?;
        let Destination::Object { id, path, .. } = index.note_link(name, self.from.as_ref()) else {
            return None;
        };
        let found = anchors(&index.items[index.at_file(id, &path)?].entry.body);
        let path = path.into();
        Some((NoteKey::File { id, path }, found))
    }

    /// The item of a note's key.
    fn at(&self, key: &NoteKey) -> Option<(Arc<ContentIndex>, usize)> {
        let NoteKey::File { id, path } = key else {
            return None;
        };
        let index = self.index()?;
        let at = index.at_file(*id, path)?;
        Some((index, at))
    }

    pub fn has_section(&self, key: &NoteKey, heading: &str) -> bool {
        let wanted = LinkHeading::of_link(heading);
        self.at(key).is_some_and(|(index, at)| {
            let anchors = anchors(&index.items[at].entry.body);
            anchors
                .iter()
                .any(|name| LinkHeading::of_link(name) == wanted)
        })
    }

    pub fn section_link(
        &self,
        key: &NoteKey,
        heading: &str,
        shown: Option<&str>,
        context: LinkContext,
    ) -> Result<String, String> {
        let invalid = "Choose a note with that heading or block.";
        let (index, at) = self.at(key).ok_or(invalid)?;
        let at = index.entry_of(at);
        let base = written_link(&index, at, shown, LinkContext::Prose)?;
        let prose = with_section(base.text(), heading, LinkContext::Prose)?;
        let (to, _) = parsed(&prose).ok_or(invalid)?;
        if !leads_to(&index, &to, at, Some(heading)) {
            return Err(invalid.to_owned());
        }
        Ok(for_context(&prose, context))
    }

    pub fn check_host(&self, base: BodyRevision, link: &str, cx: &App) -> Result<(), UnmakeError> {
        let closed = || UnmakeError::Ended("The campaign closed.".into());
        let entity = self.root.upgrade().ok_or_else(closed)?;
        let root = entity.read(cx);
        let Some((host, _)) = &self.owner else {
            return Err(UnmakeError::Ended(NO_CAMPAIGN.into()));
        };
        match host {
            Host::Encounter(id) => root.app.encounters.check_note_link(*id, base, link),
            Host::Event(id) => super::pages::timeline::notes::check_host(root, id, base),
            Host::Session(_) | Host::Template(_) => root.app.sessions.gv_check_link(base),
            Host::World(id) => {
                let campaign = root.app.campaigns.active_id();
                let campaign = campaign.ok_or_else(UnmakeError::host_changed)?;
                root.app.world_notes.texts().check_link(campaign, *id, base)
            }
        }
    }

    /// Whether the events' index is made. A draw never makes it; an open picker asks for it.
    pub fn prepared(&self) -> bool {
        self.events.strong_count() > 0
    }

    pub fn prepare(&self, cx: &mut App) {
        let _ = self.in_root(cx, |root| {
            root.app.timeline.event_names();
            Ok(())
        });
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn loading(&self) -> bool {
        self.index.strong_count() == 0
    }

    /// The best rows for `words`, and how many match. Notes and events take turns in one rank.
    pub fn find(&self, words: &str, best: usize) -> (Vec<usize>, usize) {
        let Some(index) = self.index() else {
            return Default::default();
        };
        let (notes, all_notes) = index.search_best(words, best);
        let events = self.events().map(|events| events.find(words, best));
        let (events, all_events) = events.unwrap_or_default();
        let notes = notes.into_iter().map(Place::Note).enumerate();
        let rows = notes.chain(events.into_iter().map(Place::Event).enumerate());
        let mut found: Vec<_> = rows
            .map(|(row, place)| {
                let at = place.encode();
                let rank = self.completion_rank(at, words);
                (rank.unwrap_or((u8::MAX, false)), row, at)
            })
            .collect();
        found.sort_by_key(|&(rank, row, _)| (rank, row));
        let shown = found.into_iter().take(best).map(|(.., at)| at);
        (shown.collect(), all_notes + all_events)
    }

    pub fn name_match(&self, at: usize, words: &str) -> Option<(u8, bool)> {
        match Place::decode(at) {
            Place::Note(at) => self.index()?.items.get(at)?.name_match(words),
            Place::Event(at) => {
                let name = self.events()?.event(at)?.name.to_lowercase();
                let tier = splat_content::matching::name_rank(&name, words)?;
                Some((tier, false))
            }
        }
    }

    pub fn matched_alias(&self, at: usize, words: &str) -> Option<String> {
        let Place::Note(at) = Place::decode(at) else {
            return None;
        };
        let index = self.index()?;
        index.items.get(at)?.matched_alias(words).map(str::to_owned)
    }

    /// The campaign's own note comes before a book's entry, except for an exact name.
    pub fn completion_rank(&self, at: usize, words: &str) -> Option<(u8, bool)> {
        let (tier, _) = self.name_match(at, words)?;
        let library = match Place::decode(at) {
            Place::Note(at) => !self.index()?.items.get(at)?.is_campaign_note(),
            Place::Event(_) => false,
        };
        Some((tier, tier != 0 && library))
    }

    pub fn note_type(&self, at: usize) -> Option<String> {
        let Place::Note(at) = Place::decode(at) else {
            return None;
        };
        let index = self.index()?;
        let item = index.items.get(at).filter(|item| item.is_campaign_note())?;
        Some(match &*item.entry.kind {
            "world" => crate::world::type_label(&crate::world::world_type(&item.entry)),
            _ => item.subtitle.clone(),
        })
    }

    pub fn row(&self, at: usize) -> Option<PickerRow<NoteKey>> {
        match Place::decode(at) {
            Place::Note(at) => note_row(&*self.index()?, at),
            Place::Event(at) => event_row(&*self.events()?, at),
        }
    }

    pub fn place(&self, key: &NoteKey) -> Option<usize> {
        let place = match key {
            NoteKey::File { .. } => Place::Note(self.at(key)?.1),
            NoteKey::Event { id } => Place::Event(self.events()?.place(id)?),
        };
        Some(place.encode())
    }

    pub fn link(
        &self,
        key: &NoteKey,
        shown: Option<&str>,
        context: LinkContext,
    ) -> Result<NoteLink, String> {
        if let Some((index, at)) = self.at(key) {
            return written_link(&index, at, shown, context);
        }
        let NoteKey::Event { id } = key else {
            return Err(GONE.to_owned());
        };
        let events = self.events();
        let link = events.and_then(|events| event_link(&events, events.place(id)?, shown, context));
        link.ok_or_else(|| GONE.to_owned())
    }

    pub fn entry_link(
        &self,
        entry: &EntryFile,
        shown: Option<&str>,
        context: LinkContext,
    ) -> Result<NoteLink, String> {
        written_entry_link(&*self.loaded()?, entry, shown, context)
    }

    pub fn plan(&self, made: Made, context: LinkContext, cx: &mut App) -> Result<NewNote, String> {
        self.in_root(cx, |root| plan(root, made, context))
    }

    pub fn make(&self, new: &NewNote, cx: &mut App) -> Result<kit::MadeFile, String> {
        let (made, campaign) = self.in_root(cx, |root| {
            let campaign = root.app.campaigns.active_campaign().ok_or(NO_CAMPAIGN)?;
            let made = make(root, new, self.owner.as_ref().map(|(host, _)| host))?;
            Ok((made, campaign))
        })?;
        let root = self.root.clone();
        let name = made.name.clone();
        let unmake = move |cx: &mut App| {
            let closed = || UnmakeError::Ended("The campaign closed.".into());
            let entity = root.upgrade().ok_or_else(closed)?;
            let app = &entity.read(cx).app;
            let index = app.lookup.index();
            if index.is_some_and(|index| index.duplicate_world.contains_key(&made.relative)) {
                return Err(UnmakeError::Retry(format!(
                    "Another note has the same ID as {}. Resolve the duplicate before you undo this addition.",
                    made.relative
                )));
            }
            if app.world_note_unsaved(made.id) {
                let name = &made.name;
                return Err(UnmakeError::Retry(format!(
                    "“{name}” has unsaved changes, so it stays."
                )));
            }
            crate::world::unmake(&campaign, &made, app.world_notes.texts())?;
            entity.update(cx, |root, cx| {
                note_written(root, campaign.id, &made.relative);
                cx.notify();
            });
            Ok(())
        };
        Ok(kit::MadeFile {
            name,
            kind: kit::MadeKind::Note,
            unmake: Rc::new(unmake),
        })
    }

    pub fn attach(
        &self,
        note: &Path,
        image: kit::NewImage,
        cx: &mut App,
    ) -> Result<kit::Attached, String> {
        let campaign = self.in_root(cx, |root| {
            let campaign = root.app.campaigns.active_campaign();
            campaign.ok_or_else(|| NO_CAMPAIGN.to_owned())
        })?;
        // Joining keeps the whole path of a session note outside the campaign.
        let note = campaign.path.join(note);
        let (made, folder) = match attach(&campaign.path, &note, image)? {
            Attach::Embed(embed) => return Ok(kit::Attached { embed, made: None }),
            Attach::Saved(made, folder) => (made, folder),
        };
        let inside = made.path.strip_prefix(&campaign.path);
        let written = Changed::note(campaign.id, &inside.map(slashed).unwrap_or_default());
        let _ = self.in_root(cx, |root| {
            root.app.lookup.files_written(written.clone());
            Ok(())
        });
        let root = self.root.clone();
        let (embed, name, path) = (made.embed.clone(), made.name.clone(), made.path.clone());
        let unmake = move |cx: &mut App| {
            attach::unmake(&made)?;
            let _ = root.update(cx, |root, cx| {
                root.app.lookup.files_written(written.clone());
                cx.notify();
            });
            Ok(())
        };
        let made = Some(kit::MadeFile {
            name,
            kind: kit::MadeKind::Image { folder, path },
            unmake: Rc::new(unmake),
        });
        Ok(kit::Attached { embed, made })
    }

    /// Give a requested name to `open` when its place is still in this note.
    pub fn resume_name(&self, snapshot: &Snapshot, open: &mut dyn FnMut(NamePlace) -> bool) {
        let Some((host, drafts)) = &self.owner else {
            return;
        };
        let mut request = drafts.request.borrow_mut();
        let Some((key, _)) = &*request else {
            return;
        };
        let (owner, kind, task) = key;
        if owner != host || !drafts.names.borrow().contains_key(key) {
            return;
        }
        let place = if task.starts_with('/') {
            let command = kind.definition();
            command.map(|def| NamePlace::Command(def, task.clone()))
        } else if *kind == WorldType::STORYLINE {
            StoryTask::saved(&snapshot.headings(), task).map(NamePlace::Storyline)
        } else {
            None
        };
        if place.is_some_and(open) {
            *request = None;
        }
    }

    pub fn entry_name(&self, kind: WorldType, task: &str) -> Option<EntryName> {
        let (host, drafts) = self.owner.as_ref()?;
        let key = (host.clone(), kind, task.to_owned());
        drafts.names.borrow().get(&key).cloned()
    }

    pub fn set_entry_name(&self, kind: WorldType, task: &str, words: &str, place: Option<Uuid>) {
        let Some((host, drafts)) = &self.owner else {
            return;
        };
        let key = (host.clone(), kind, task.to_owned());
        let mut names = drafts.names.borrow_mut();
        if words.is_empty() {
            names.remove(&key);
        } else {
            let words = words.to_owned();
            names.insert(key, EntryName { words, place });
        }
    }

    pub fn held_npc(&self) -> Option<NpcCard> {
        let (host, drafts) = self.owner.as_ref()?;
        match drafts.cards.borrow().get(host)? {
            Card::Held(card) => Some(card.clone()),
            Card::Discarded(..) => None,
        }
    }

    pub fn discarded_npc(&self) -> Option<(Uuid, Rc<Generated>)> {
        let (host, drafts) = self.owner.as_ref()?;
        match drafts.cards.borrow().get(host)? {
            Card::Held(_) => None,
            Card::Discarded(id, card) => Some((*id, card.clone())),
        }
    }

    pub fn npc_action(&self, action: NpcAction) -> Option<NpcCard> {
        let (host, drafts) = self.owner.as_ref()?;
        drafts.npc_action(host, action)
    }

    pub fn custom_types(&self) -> crate::matching::choices::ChoiceList<WorldType> {
        let index = self.index();
        index.map_or_else(Default::default, |index| {
            index.world_lists().custom_types.clone()
        })
    }

    pub fn proposed_place(&self, repair: bool, cx: &App) -> Option<Uuid> {
        let (Host::World(id), _) = self.owner.as_ref()? else {
            return None;
        };
        let index = self.index()?;
        let place = if self.world_directory && !repair {
            let root = self.root.upgrade()?;
            root.read(cx)
                .app
                .world_page
                .place_for_new(&index, Some(*id))
        } else {
            SuggestedPlace::of(&index, *id)
        };
        place?.id(&index)
    }

    pub fn place_picker(
        &self,
        id: gpui::ElementId,
        place: Rc<std::cell::Cell<Option<Uuid>>>,
        entry: Option<(WorldType, String)>,
        cx: &mut App,
    ) -> Option<gpui::AnyElement> {
        let index = self.index()?;
        let saved = entry.zip(self.owner.as_ref());
        let saved = saved.map(|((kind, task), (host, drafts))| {
            (drafts.names.clone(), (host.clone(), kind, task))
        });
        let shown = kit::world_type::Place::Id(place.get());
        let choices = super::pages::world::reader::place_choices(Uuid::nil());
        let choose = move |_: &mut SplatRoot, picked| {
            place.set(picked);
            if let Some((names, key)) = &saved
                && let Some(entry) = names.borrow_mut().get_mut(key)
            {
                entry.place = picked;
            }
        };
        let picker = self.root.update(cx, |_, cx| {
            kit::world_type::place(id, shown, &index, choices, cx, choose)
        });
        picker.ok()
    }

    pub fn destination(&self, name: &str, kind: &WorldType) -> Result<String, String> {
        let index = self.loaded()?;
        let path = crate::world::new_entry_path(Some(&index), name, kind);
        if let Some(problem) = crate::world::entry_path_problem(&index, &path) {
            return Err(problem);
        }
        Ok(match crate::world::template_hint(&index, kind) {
            Some(template) => format!("{path} · {template}"),
            None => path,
        })
    }

    pub fn npc_destination(&self, name: &str) -> Result<String, String> {
        crate::world::npc_destination(self.index().as_deref(), name)
    }

    pub fn npc_tables(&self) -> Result<Tables, String> {
        self.loaded().map(|index| index.npc_tables())
    }
}

/// The campaign's notes for a `kit::Picker`.
pub(crate) struct Notes;

impl kit::PickerSource<SplatRoot> for Notes {
    type Key = NoteKey;
    type Matches = Vec<usize>;
    type Revision = u64;

    fn revision(&self, root: &SplatRoot) -> u64 {
        let index = root.app.lookup.index();
        index.map_or(0, |index| index.generation())
    }

    fn find(&self, root: &SplatRoot, words: &str) -> Vec<usize> {
        match root.app.lookup.index() {
            Some(index) if !words.is_empty() => index.search_best(words, kit::note_editor::BEST).0,
            _ => Vec::new(),
        }
    }

    fn count(&self, found: &Vec<usize>) -> usize {
        found.len()
    }

    fn ranked(&self, _: &Self::Matches) -> bool {
        true
    }

    fn preselect(
        &self,
        root: &SplatRoot,
        found: &Vec<usize>,
        words: &str,
        _: bool,
    ) -> Option<usize> {
        let index = root.app.lookup.index()?;
        let first = found.first().map(|&at| &index.items[at]);
        if first.is_none_or(|item| item.name_match(words).is_none()) {
            return Some(found.len());
        }
        index.unique_first(found, words).then_some(0)
    }

    fn rows(
        &self,
        root: &SplatRoot,
        found: &Vec<usize>,
        range: std::ops::Range<usize>,
    ) -> Vec<PickerRow<NoteKey>> {
        let Some(index) = root.app.lookup.index() else {
            return Vec::new();
        };
        let shown = found.iter().take(range.end).skip(range.start);
        shown.filter_map(|&at| note_row(&index, at)).collect()
    }

    fn position(&self, root: &SplatRoot, found: &Vec<usize>, key: &NoteKey) -> Option<usize> {
        let NoteKey::File { id, path } = key else {
            return None;
        };
        let at = root.app.lookup.index()?.at_file(*id, path)?;
        found.iter().position(|&other| other == at)
    }
}

/// The link for a pick of `Notes`. A pick of Create makes the note.
pub(crate) fn picked(root: &mut SplatRoot, pick: kit::Pick<NoteKey>) -> Result<String, String> {
    match pick {
        kit::Pick::Row(NoteKey::File { id, path }) => {
            let index = root.app.lookup.index().ok_or(GONE)?;
            let at = index.at_file(id, &path).ok_or(GONE)?;
            let link = written_link(&index, at, None, LinkContext::Prose)?;
            Ok(link.text().to_owned())
        }
        kit::Pick::Row(NoteKey::Event { .. }) => Err(GONE.to_owned()),
        kit::Pick::Create(name) => {
            let new = plan(root, Made::Note { name, shown: None }, LinkContext::Prose)?;
            make(root, &new, None)?;
            Ok(new.link)
        }
        kit::Pick::Clear => Err(String::new()),
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures in a temporary folder"
    )]
    use super::*;
    use crate::fixtures::Seed;
    use crate::gui::harness::Shell;

    #[test]
    fn two_cards_and_one_missing_host() {
        use crate::gui::pages::sessions::tests::{new_session, new_session_on_page, session_file};
        let name = "missing-card";
        let mut shell = Shell::new(name, Seed::Campaign);
        new_session_on_page(&mut shell, "The gate");
        let first = shell.selected_session();
        let path = session_file(&mut shell);
        new_session(&mut shell, "The road");
        let other = shell.selected_session();
        let npc = |name: &str| Generated {
            name: name.into(),
            attributes: [
                "Red scarf".into(),
                "Wants a map".into(),
                "Lost at sea".into(),
            ],
        };
        shell.update_and_notify(|root| {
            let campaign = root.app.campaigns.active_id().unwrap();
            let local = root.pages.editor_drafts.0.entry(campaign).or_default();
            for (id, name) in [(first, "Mey"), (other, "Aldous")] {
                local.npc_action(
                    &Host::Session(id),
                    NpcAction::Rolled(NpcCard::new(npc(name))),
                );
            }
            root.checkpoint();
        });
        std::fs::remove_file(&path).unwrap();
        let mut shell = shell.restart(name, crate::gui::harness::Exit::Crash);
        shell.expect_index();
        shell.click("Drafts saved locally");
        shell.click_starting("Review NPC · Mey");
        shell.click("Copy draft");
        assert_eq!(
            shell.clipboard_text(),
            Some(format!("Mey\n\n{}", npc("Mey").details())),
            "copy the whole card"
        );
        shell.click_through(&[
            "Discard draft",
            "id:close-draft-review",
            "Draft saved locally",
        ]);
        shell.click_starting("NPC · Aldous");
        assert_eq!(
            shell.selected_session(),
            other,
            "the other host still opens"
        );
        shell.click_through(&["Draft saved locally", "Discarded drafts"]);
        shell.click_starting("Undo discard of NPC");
        let mut shell = shell.reopen(name);
        shell.click("Drafts saved locally");
        assert!(
            shell.has_target("Review NPC · Mey · Unavailable session"),
            "restored card survives restart"
        );
        assert!(!path.exists(), "restore never creates the host");
        let npcs = shell.campaign().path.join("NPCs");
        for name in ["Mey", "Aldous"] {
            assert!(
                !npcs.join(format!("{name}.md")).exists(),
                "no NPC created for {name}"
            );
        }
    }

    /// The link a pick writes reads back to the FILE chosen, or says it is Splat's only, before
    /// the pick and after: a note at the vault's root beside one of the same name in a folder,
    /// names that differ only by case, a literal `.md` in a name, `]]` and `|` in a file name,
    /// and a book's entry. The words a link shows stay as given; a table writes `\|`. An editor
    /// that keeps its source holds no old index alive.
    #[test]
    fn a_written_link_reads_back_to_the_file_chosen() {
        let mut shell = Shell::new("links-written", Seed::Campaign);
        let dir = shell.read(|root| root.app.campaigns.active_campaign().unwrap().path.clone());
        let files = [
            "Bran.md",
            "Places/Bran.md",
            "Folk/rook.md",
            "Folk/Rook.md",
            "Gate.md.md",
            "Room #3.md",
            "Odd]]Name.md",
            "Pipe|Name.md",
        ];
        for file in files {
            let path = dir.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let name = file
                .rsplit('/')
                .next()
                .unwrap()
                .strip_suffix(".md")
                .unwrap();
            std::fs::write(&path, format!("# {name}\n\nWords.\n")).unwrap();
        }
        shell.reload_index(None);
        shell.read(|root| {
            let index = root.app.lookup.index().expect("the index");
            let mut book = None;
            for (at, item) in index.items.iter().enumerate() {
                let campaign = files.contains(&item.entry.path.as_str());
                if !campaign && book.is_some() || item.is_heading() {
                    continue;
                }
                if !campaign {
                    if item.entry.kind == "creature" {
                        book = Some(at);
                    } else {
                        continue;
                    }
                }
                let written = written_link(&index, at, None, LinkContext::Prose);
                let row = note_row(&index, at).expect("a row");
                let says = matches!(&row.detail, Some(kit::picker::Detail::Words(words)) if words.starts_with("Splat only"));
                match &written.expect("a link") {
                    NoteLink::Vault(link) => {
                        let (target, _) = parsed(link).expect("one wiki link");
                        assert!(
                            leads_to(&index, &target, index.entry_of(at), None),
                            "{link} reads back to {}",
                            item.entry.path
                        );
                        assert!(campaign && !says, "{link}: a vault link, and its row says so");
                    }
                    NoteLink::SplatOnly(link) => {
                        let (target, _) = parsed(link).expect("one wiki link");
                        assert!(
                            leads_to(&index, &target, index.entry_of(at), None),
                            "{link} reads back to {} in Splat",
                            item.entry.path
                        );
                        assert!(says, "{}: its row says Splat only before the pick", item.entry.path);
                    }
                }
            }
            assert!(book.is_some(), "a book's entry was checked");
            let at = |path: &str| {
                index
                    .items
                    .iter()
                    .position(|item| item.entry.path == path)
                    .expect(path)
            };
            assert_eq!(
                written_link(&index, at("Places/Bran.md"), Some("a [b] c"), LinkContext::Prose),
                Ok(NoteLink::Vault("[[Places/Bran|a [b] c]]".to_owned())),
                "the words shown stay as given"
            );
            assert_eq!(
                written_link(&index, at("Places/Bran.md"), None, LinkContext::Table),
                Ok(NoteLink::Vault("[[Places/Bran\\|Bran]]".to_owned())),
                "a table writes \\|"
            );
        });
        // A source an editor keeps holds the index weakly: a new read frees the old one.
        let links = shell.update(|root, _, cx| campaign_links(root, cx));
        assert!(!links.loading(), "the source reads the index");
        let (key, _) = links.sections("Places/Bran").expect("a unique file");
        assert_eq!(links.link_text("Room #3|there").name, "Room #3");
        assert!(
            links.sections("Bran").is_none(),
            "a shared name needs a choice"
        );
        assert_eq!(
            links.section_link(&key, "^my-Block", Some("there"), LinkContext::Table),
            Ok("[[Places/Bran#^my-Block\\|there]]".to_owned()),
        );
        assert_eq!(
            anchors("## Lantern **ford**\n\nThis light. ^lamp\n\n```\n## Code\nHidden ^id\n```"),
            ["Lantern ford", "^lamp"],
        );
        shell.reload_index(None);
        assert!(
            links.loading() && links.index().is_none(),
            "the old index is freed while the source lives"
        );
        // A file of the campaign by its name, in any folder.
        let found = |name: &str| {
            let mut folders = vec![dir.clone()];
            while let Some(folder) = folders.pop() {
                for entry in std::fs::read_dir(&folder).unwrap().flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        folders.push(path);
                    } else if path.file_name().is_some_and(|file| file == name) {
                        return Some(path);
                    }
                }
            }
            None
        };
        // A Timeline event is a row by its name, after the notes; its link is the Timeline's
        // own form, which the Reader reads back to that event (`Destination::Timeline`), in
        // prose and in a table. A Day is a heading in the Timeline file, with no block for
        // Obsidian to follow: its row and link are Splat only.
        shell.update(|root, _, _| {
            use crate::timeline::{Event, Kind};
            let mut day = Event::new("t-eve".into(), Kind::Day, None);
            day.title = "Storm eve".into();
            let mut storm = Event::new("t-storm".into(), Kind::Event, None);
            storm.title = "Storm over the [ford]|marsh".into();
            root.app.timeline.events_mut().extend([day, storm]);
            root.app.timeline.touch();
            root.app.timeline.save();
        });
        // A draw makes no events' index; the open picker asks for it.
        let links = shell.update(|root, _, cx| campaign_links(root, cx));
        assert!(!links.prepared(), "a draw made no events' index");
        let links = Rc::new(links);
        let asks = links.clone();
        outside(&mut shell, move |cx| asks.prepare(cx));
        let links = shell.update(|root, _, cx| campaign_links(root, cx));
        assert!(links.prepared(), "the picker's ask made it");
        let saved = shell.read(|root| {
            let book = &root.app.timeline;
            assert!(
                book.error.is_none(),
                "the Timeline was saved: {:?}",
                book.error
            );
            std::fs::read_to_string(book.path().expect("the Timeline file's path"))
                .expect("the Timeline file")
        });
        let event_row = |links: &CampaignLinks, id: &str| {
            let (found, all) = links.find("storm", kit::note_editor::BEST);
            assert!(all >= 2, "the events are found");
            found
                .iter()
                .find_map(|&at| {
                    links
                        .row(at)
                        .filter(|row| row.key == NoteKey::Event { id: id.into() })
                })
                .unwrap_or_else(|| panic!("{id} is a row"))
        };
        let eve = event_row(&links, "t-eve");
        assert!(
            !saved.contains("^t-eve")
                && matches!(&eve.detail, Some(kit::picker::Detail::Words(words)) if words.starts_with("Splat only"))
                && matches!(
                    links.link(&eve.key, None, LinkContext::Prose),
                    Ok(NoteLink::SplatOnly(_))
                ),
            "a Day has no block in the Timeline file, so its row and link are Splat only"
        );
        let row = event_row(&links, "t-storm");
        assert!(
            saved.contains("^t-storm"),
            "the event's block is in the file"
        );
        assert_eq!(&*row.words, "Storm over the [ford]|marsh");
        assert_eq!(
            links
                .place(&row.key)
                .and_then(|at| links.row(at))
                .map(|again| again.key),
            Some(row.key.clone()),
            "a pick finds the event again"
        );
        let index = shell.read(|root| root.app.lookup.index().expect("the index"));
        for (shown, context) in [
            (None, LinkContext::Prose),
            (Some("the storm"), LinkContext::Prose),
            (Some("the storm"), LinkContext::Table),
        ] {
            let Ok(NoteLink::Vault(link)) = links.link(&row.key, shown, context) else {
                panic!("an event's link is a vault link");
            };
            // The bytes as written, `\|` and all, through each reader's one split.
            let inside = splat::content::links::Inside::of(&link[2..link.len() - 2]);
            assert!(
                matches!(index.note_link(inside.target, None), Destination::Timeline(id) if id == "t-storm"),
                "{link} reads back to the event"
            );
            assert_eq!(
                crate::timeline::referenced_ids(&link),
                ["t-storm"],
                "{link}: the session's reference scan reads the event's one id"
            );
            assert_eq!(
                inside.label,
                Some(shown.unwrap_or("Storm over the fordmarsh")),
                "{link}"
            );
            assert_eq!(context == LinkContext::Table, inside.escaped, "{link}");
        }
        // The events' index is the book's: a change of the events makes a new one, and the
        // source holds the old one weakly.
        shell.update(|root, _, _| {
            root.app.timeline.events_mut().pop();
            let _ = root.app.timeline.event_names();
        });
        assert!(links.events().is_none(), "the old events' index is freed");
        // Create's Undo, on the campaign's files: the made note goes while it holds the bytes
        // Splat wrote; one changed since stays as it is, and the reason says so.
        // The editor calls the source outside the root's own update, as here.
        fn outside<R: 'static>(shell: &mut Shell, act: impl FnOnce(&mut App) -> R + 'static) -> R {
            let out = Rc::new(std::cell::RefCell::new(None));
            let put = out.clone();
            shell.update(move |_, window, cx| {
                window.defer(cx, move |_, cx| *put.borrow_mut() = Some(act(cx)));
            });
            out.take().expect("the act ran")
        }
        let links = Rc::new(shell.update(|root, _, cx| campaign_links(root, cx)));
        let make = |shell: &mut Shell, name: &str| {
            let (links, name) = (links.clone(), name.to_owned());
            outside(shell, move |cx| {
                let new = links.plan(Made::Note { name, shown: None }, LinkContext::Prose, cx)?;
                links.make(&new, cx)
            })
            .expect("the note is made")
        };
        let mere = make(&mut shell, "Quiet Mere");
        assert!(found("Quiet Mere.md").is_some(), "Create made the file");
        assert_eq!(outside(&mut shell, move |cx| (mere.unmake)(cx)), Ok(()));
        assert!(found("Quiet Mere.md").is_none(), "its Undo removed it");
        let pool = make(&mut shell, "Still Pool");
        let file = found("Still Pool.md").expect("Create made the file");
        let changed = format!("{}More words.\n", std::fs::read_to_string(&file).unwrap());
        std::fs::write(&file, &changed).unwrap();
        let refused = outside(&mut shell, move |cx| (pool.unmake)(cx));
        assert!(
            refused
                .as_ref()
                .is_err_and(|error| matches!(error, UnmakeError::Ended(reason) if reason.contains("Still Pool.md changed on disk"))),
            "a file changed since its make refuses its Undo: {refused:?}"
        );
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            changed,
            "the changed file stays as it is"
        );
    }
}
