//! Links to the campaign's notes and Timeline events, as every note editor finds and writes them,
//! and the unfinished names and characters that belong to a note.
use super::{SplatRoot, kit};
use crate::design::ResultOrder;
use crate::library::presentation::kind_label;
use crate::lookup::{Changed, ContentIndex, EntryFile, IndexRead, NoteFile, card::Destination};
use crate::persistence::Campaign;
use crate::sessions::StoryTask;
use crate::timeline::EventNames;
use crate::world::{
    CreateError, MadeNote, SuggestedPlace, UnmakeError, WorldType, attach, indexed_path, world_type,
};
use crate::{Page, Splat};
use gpui::{App, Context, WeakEntity, Window};
use kit::note_editor::{EntryName, NamePlace, NoteRoll, NpcAction, NpcCard};
use kit::picker::Detail;
use kit::{Made, NewNote, NoteKey, NoteLink, PickerRow};
use splat::content::links::{Inside, LinkText, RelativePath};
use splat_content::recovery::key;
use splat_content_ui::note_draft::headings::{self, LinkHeading, link_heading_words};
use splat_content_ui::note_editor::history::{BodyRevision, InsertedLink, Snapshot};
use splat_content_ui::npc_generator::{Generated, Tables};
use splat_note_editor::LinkContext;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Weak};
use uuid::Uuid;

pub(crate) mod offers;
use offers::{Offers, Targets};
use splat_content_ui::note_editor::parsed_link as parsed;

const NO_CAMPAIGN: &str = "Open a campaign first.";
const LOADING: &str = "The campaign’s notes are still loading.";
const GONE: &str = "That note is gone from the campaign.";

pub(crate) fn unread(why: &str) -> String {
    format!("Splat could not read the campaign’s notes: {why}")
}

/// The note that an editor writes in. Its unfinished names and character stay with it in every
/// view of the note.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub(crate) enum Host {
    Session(Option<Uuid>),
    Event(String),
    Encounter(Uuid),
    World(Uuid),
    Template(Rc<Path>),
}

enum Card {
    Held(NpcCard),
    Discarded(Uuid, Rc<NoteRoll>, ResultOrder),
}

pub(crate) type NameKey = (Host, WorldType, String);

#[derive(Clone, Default)]
struct Drafts {
    cards: Rc<RefCell<BTreeMap<Host, Card>>>,
    names: Rc<RefCell<BTreeMap<NameKey, EntryName>>>,
    /// The name that a menu asked for. The editor that shows its place takes it while it draws.
    request: Rc<RefCell<Option<(NameKey, String)>>>,
}

pub(crate) struct HeldDraft {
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
        let text = line.split_once("] ").map_or(line, |(_, text)| text);
        let text = text.replace('\n', " ");
        Some(match prior {
            0 => text,
            _ => format!("{text} ({})", prior.saturating_add(1)),
        })
    });
    let command = task.strip_prefix('/').and_then(|key| key.split_once(' '));
    match (numbered, command) {
        (Some(text), _) => format!("{label} · {text}"),
        (_, Some((line, _))) => format!("{label} · Line {line}"),
        _ if task.is_empty() => label,
        _ => format!("{label} · {task}"),
    }
}

impl EditorDrafts {
    pub(crate) fn held(&self, campaign: Uuid) -> Vec<HeldDraft> {
        let Some(local) = self.0.get(&campaign) else {
            return Vec::new();
        };
        let (cards, names) = (local.cards.borrow(), local.names.borrow());
        let cards = cards.iter().filter_map(|(host, card)| {
            let Card::Held(card) = card else { return None };
            Some(HeldDraft {
                host: host.clone(),
                label: format!("NPC · {}", card.draft.borrow().current().npc.name),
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

    pub(crate) fn show_npc(&self, campaign: Uuid, host: &Host) {
        let cards = self.0.get(&campaign).map(|local| local.cards.borrow());
        if let Some(Card::Held(card)) = cards.as_ref().and_then(|cards| cards.get(host)) {
            card.hidden.set(false);
        }
    }

    pub(crate) fn request_name(&self, campaign: Uuid, key: NameKey, label: String) {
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
            (Some(Card::Held(now)), NpcAction::Discard(id)) if now.id == id => Card::Discarded(
                id,
                Rc::new(now.draft.borrow().current().clone()),
                ResultOrder::issue(),
            ),
            (Some(Card::Discarded(now, npc, _)), NpcAction::UndoDiscard(id)) if *now == id => {
                let card = NpcCard::from_roll((**npc).clone());
                cards.insert(host.clone(), Card::Held(card.clone()));
                return Some(card);
            }
            _ => return None,
        };
        cards.insert(host.clone(), next);
        None
    }
}

impl Host {
    pub(crate) fn place(&self) -> &'static str {
        match self {
            Self::Session(_) => "Session",
            Self::Event(_) => "Timeline",
            Self::Encounter(_) => "Encounters",
            Self::World(_) => "World",
            Self::Template(_) => "Templates",
        }
    }

    /// The host's own name, while the host exists.
    pub(crate) fn name(&self, app: &mut Splat) -> Option<String> {
        Some(match self {
            Self::Session(Some(id)) => app.sessions.distinct_name(*id)?,
            Self::Session(None) => return app.sessions.gv_selected().is_none().then(String::new),
            Self::Template(path) => {
                let mut templates = app.sessions.templates().iter();
                templates.find(|template| template.path.as_deref() == Some(path.as_ref()))?;
                path.file_stem()?.to_string_lossy().into_owned()
            }
            Self::World(id) => {
                let index = app.lookup.index()?;
                index.items[index.position(*id)?].entry.name.clone()
            }
            Self::Event(id) => {
                let at = app.timeline.position(id)?;
                app.timeline.events()[at].title.clone()
            }
            Self::Encounter(id) => {
                let encounters = &app.encounters;
                let name = encounters.encounter_name(*id);
                name.or_else(|| encounters.group_name(*id))?.to_owned()
            }
        })
    }

    pub(crate) fn open(&self, app: &mut Splat, name: &str) {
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
                app.timeline_page.reveal(id, &mut app.timeline);
                Page::Timeline
            }
            Self::Encounter(id) => {
                app.encounters.return_to(Some(*id));
                Page::Encounters
            }
        };
    }
}

impl SplatRoot {
    pub(crate) fn review_npc(&mut self, campaign: Uuid, host: Host, label: String) {
        if host.name(&mut self.app).is_some() {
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
            (card.id, card.draft.borrow().current().npc.clone())
        };
        let words = format!("{}\n\n{}", npc.name, npc.details());
        let reason = "Restore the original note to edit this character.";
        self.review_draft(format!("{host:?}"), label, reason, words, move |root| {
            let same = matches!(local.cards.borrow().get(&host), Some(Card::Held(card))
                if card.id == id && card.draft.borrow().current().npc == npc);
            if !same || host.name(&mut root.app).is_some() {
                return None;
            }
            local.npc_action(&host, NpcAction::Discard(id));
            let (host, local) = (host.clone(), local.clone());
            Some(Box::new(move |_| {
                let undo = NpcAction::UndoDiscard(id);
                local.npc_action(&host, undo).is_some()
            }))
        });
    }

    /// Show the name that a menu asked for and no editor took: its place in the note is gone.
    fn review_name(&mut self, local: &Drafts, key: NameKey, label: String) {
        let Some(name) = local.names.borrow().get(&key).cloned() else {
            return;
        };
        let (names, words) = (local.names.clone(), name.words.clone());
        let reason = "Splat could not find where to put this link. You can copy the name.";
        self.review_draft(format!("{key:?}"), label, reason, words, move |root| {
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
            let (key, names) = (key.clone(), names.clone());
            Some(Box::new(move |_| {
                let mut names = names.borrow_mut();
                let free = !names.contains_key(&key);
                if free {
                    names.insert(key.clone(), removed.clone());
                }
                free
            }))
        });
    }
}

/// After this frame, review a requested name that no editor took while it drew.
pub(super) fn saved_name(root: &SplatRoot, window: &Window, cx: &mut Context<SplatRoot>) {
    let campaign = root.app.campaigns.active_id();
    let local = campaign.and_then(|id| root.pages.editor_drafts.0.get(&id));
    if let Some(local) = local.filter(|local| local.request.borrow().is_some()) {
        let local = local.clone();
        cx.defer_in(window, move |root, _, cx| {
            if let Some((key, label)) = local.request.take() {
                root.review_name(&local, key, label);
                cx.notify();
            }
        });
    }
}

pub(crate) fn note_links(
    root: &mut SplatRoot,
    cx: &Context<SplatRoot>,
    host: Host,
) -> kit::NoteLinks {
    links_in(root, cx, host, false)
}

pub(crate) fn links_in(
    root: &mut SplatRoot,
    cx: &Context<SplatRoot>,
    host: Host,
    on_world_page: bool,
) -> kit::NoteLinks {
    let mut links = campaign_links(root, cx);
    links.on_world_page = on_world_page;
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
        on_world_page: false,
        revision: generation.rotate_left(32) ^ serial,
        index: index.as_ref().map_or_else(Weak::new, Arc::downgrade),
        fault: match root.app.lookup.index_read() {
            IndexRead::Failed(why) if index.is_none() => Some(why.to_owned()),
            _ => None,
        },
        events: events.as_ref().map_or_else(Weak::new, Arc::downgrade),
        root: cx.weak_entity(),
    }
}

/// What an editor's link picker reads. It holds the indexes weakly: an editor that no page draws
/// keeps no old index.
pub struct CampaignLinks {
    owner: Option<(Host, Drafts)>,
    /// On the World page a new note goes to the place that the list keeps to.
    on_world_page: bool,
    index: Weak<ContentIndex>,
    /// Why there is no index.
    fault: Option<String>,
    events: Weak<EventNames>,
    revision: u64,
    root: WeakEntity<SplatRoot>,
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

fn note_key(index: &ContentIndex, at: usize) -> NoteKey {
    let entry = &index.items[at].entry;
    NoteKey::File {
        id: entry.id,
        path: entry.path.clone().into(),
    }
}

fn note_row(index: &ContentIndex, at: usize) -> Option<PickerRow<NoteKey>> {
    let item = index.items.get(at)?;
    let path = &item.entry.path;
    let link = written_link(index, at, None, LinkContext::Prose);
    let detail = if !item.is_private() {
        let what = item.source_detail();
        Detail::Words(format!("{SPLAT_ONLY}{what}").into())
    } else if matches!(link, Ok(NoteLink::Vault(_))) {
        let untyped = item.entry.kind == "world" && world_type(&item.entry).is_none();
        match item.note_role().is_some() || untyped {
            true => Detail::Path(path.clone().into()),
            false => Detail::Words(kind_label(&item.entry).into()),
        }
    } else {
        Detail::Words(format!("{SPLAT_ONLY}{path}").into())
    };
    Some(PickerRow {
        key: note_key(index, at),
        words: item.entry.name.clone().into(),
        detail: Some(detail),
    })
}

/// `None`: a link cannot hold this name.
fn canvas_link(name: &str, shown: Option<&str>, context: LinkContext) -> Option<NoteLink> {
    let link = crate::world::canvas::link(name, shown)?;
    Some(NoteLink::Vault(for_context(&link, context)))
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
            let path = RelativePath::wiki(target)?.placed_in(campaign, folder)?;
            return Some(format!("{up}{path}"));
        }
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
    campaign: &Campaign,
) -> Result<MadeNote, CreateError> {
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
                    let to = crate::world::planned_entry(campaign, index, name, kind)?;
                    moved_words(&mut root.app, &campaign.path, *id, summary, &to)?
                }
                _ => summary.clone(),
            };
            (name, kind, words, place)
        }
    };
    let made = crate::world::create_placed(campaign, index, place.as_ref(), name, kind, &words);
    note_created(root, campaign.id, made)
}

/// A card or link may discover a changed template between the preview and the write.
pub(crate) fn note_created(
    root: &mut SplatRoot,
    campaign: Uuid,
    made: Result<MadeNote, CreateError>,
) -> Result<MadeNote, CreateError> {
    match &made {
        Ok(note) => {
            if !root.app.lookup.follow_created(campaign, note) {
                note_written(root, campaign, &note.relative);
            }
        }
        Err(CreateError::Template(..)) => {
            root.app.lookup.files_written(Changed::templates(campaign))
        }
        Err(CreateError::Other(_)) => {}
    }
    made
}

fn note_written(root: &mut SplatRoot, campaign: Uuid, relative: &str) {
    let lookup = &mut root.app.lookup;
    lookup.files_written(Changed::note(campaign, relative));
    lookup.files_changed = true;
}

/// Removes a note that a link made, while it is as Splat wrote it.
fn unmake(
    root: &mut SplatRoot,
    campaign: &Campaign,
    made: &crate::world::MadeNote,
) -> Result<(), UnmakeError> {
    let app = &root.app;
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
    crate::world::unmake(campaign, made)?;
    note_written(root, campaign.id, &made.relative);
    root.pages.world.made.changed(made.id);
    let went = &mut root.app.world_page.files.went;
    went.push(crate::world::files::Went::Gone(made.id, None));
    Ok(())
}

/// Removes the note, and puts back the words that its link replaced in the note `host`.
fn unmake_linked(
    root: &mut SplatRoot,
    campaign: &Campaign,
    made: &crate::world::MadeNote,
    host: Uuid,
    link: &InsertedLink,
) -> Result<(), String> {
    let index = root.app.lookup.index().ok_or(LOADING)?;
    let texts = root.app.world_notes.clone();
    let changed = || UnmakeError::host_changed().reason();
    let at = index.position(host).ok_or_else(changed)?;
    let entry = &index.items[at].entry;
    if root.app.world_note_unsaved(host) {
        let name = &entry.name;
        return Err(format!("“{name}” has unsaved changes. Save them first."));
    }
    let path = entry.path.clone();
    let words = texts.whole(campaign, &path, host)?;
    let body = texts
        .saved_body(campaign.id, host, &path, &words)
        .ok_or_else(changed)?;
    if !link.follow(&body) || link.restored() {
        return Err(kit::MadeKind::Note.words_changed(&made.name, true));
    }
    words
        .strip_suffix(body.words.as_ref())
        .ok_or_else(changed)?;
    // A second copy still needs the file. Its words never identify the insertion.
    if words.matches(link.link.as_str()).count() > usize::from(link.range().is_some()) {
        return Err(format!(
            "“{}” still uses this link. Remove the other links first.",
            entry.name
        ));
    }
    unmake(root, campaign, made).map_err(UnmakeError::reason)?;
    if link.range().is_some() {
        let written = texts.remove_link(campaign, &path, host, words, link);
        written.map_err(|why| format!("“{}” was removed. Its link stays: {why}", made.name))?;
        note_written(root, campaign.id, &path);
    } else {
        texts.end_link_redo(campaign.id, host, link);
    }
    Ok(())
}

/// A campaign image needs only its link. A copy waits for the editor or reader to accept it.
pub(crate) enum Image {
    Existing(String),
    Copy(attach::PreparedImage, String),
}

impl Image {
    pub(crate) fn publish(self) -> Result<kit::Attached, String> {
        match self {
            Self::Existing(embed) => Ok(kit::Attached { embed, made: None }),
            Self::Copy(copy, folder) => {
                let made = copy.publish()?;
                Ok(kit::Attached {
                    embed: made.embed.clone(),
                    made: Some((made, folder)),
                })
            }
        }
    }
}

/// The task owns the request. An editor or picture field can close before the task reports back.
pub(crate) struct ImageImport<T>(std::rc::Weak<Waiting<T>>);

impl<T> Default for ImageImport<T> {
    fn default() -> Self {
        Self(std::rc::Weak::new())
    }
}

/// An inline image belongs to its editor in this place. A portrait follows the field itself.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum ImagePlace {
    Page(Page),
    Panel,
    LookupTile,
    Portrait,
}

impl ImagePlace {
    fn lookup_moved(self, now: Self) -> bool {
        matches!(
            (self, now),
            (Self::LookupTile, Self::Panel) | (Self::Panel, Self::LookupTile)
        )
    }
}

fn image_name(image: &kit::NewImage) -> Option<String> {
    match image {
        kit::NewImage::File(path) => Some(path.file_name()?.to_string_lossy().into_owned()),
        kit::NewImage::Pasted { .. } => None,
    }
}

/// Keep a few file names per reason, never their source folders or bytes.
#[derive(Default)]
struct Images {
    count: usize,
    names: Vec<String>,
}

impl Images {
    const LIMIT: usize = 3;

    fn of(images: &[kit::NewImage]) -> Self {
        Self {
            count: images.len(),
            names: images
                .iter()
                .filter_map(image_name)
                .take(Self::LIMIT)
                .collect(),
        }
    }

    fn add(&mut self, images: &Self) {
        self.count += images.count;
        let room = Self::LIMIT - self.names.len();
        self.names.extend(images.names.iter().take(room).cloned());
    }

    fn description(&self, unnamed: &str) -> String {
        let count = crate::design::count(self.count, "image", "images");
        if self.names.is_empty() {
            return if self.count == 1 {
                format!("{count}{unnamed}")
            } else {
                count
            };
        }
        let names = self.names.join("”, “");
        let rest = match self.count - self.names.len() {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        format!("{count} (“{names}”{rest})")
    }
}

#[derive(Default)]
struct Skipped {
    busy: Images,
    changed: Images,
    moved: Images,
}

pub(crate) struct Waiting<T> {
    campaign: Uuid,
    note: PathBuf,
    images: Images,
    pub(crate) place: ImagePlace,
    pub(crate) target: T,
    /// A retry at a changed target takes the report. Only the last request can show it.
    skipped: Cell<Option<Skipped>>,
}

impl<T: PartialEq> ImageImport<T> {
    pub(crate) fn start(
        &mut self,
        campaign: Uuid,
        note: &Path,
        place: ImagePlace,
        target: T,
        images: &[kit::NewImage],
    ) -> Result<Rc<Waiting<T>>, String> {
        let images = Images::of(images);
        let mut skipped = Skipped::default();
        if let Some(first) = self.0.upgrade()
            && first.campaign == campaign
            && first.note == note
            && let Some(prior) = first.skipped.take()
        {
            skipped = prior;
            if first.place.lookup_moved(place) {
                skipped.moved.add(&first.images);
            } else if first.place == place && first.target == target {
                skipped.busy.add(&images);
                let why = first.busy(&skipped.busy);
                first.skipped.set(Some(skipped));
                return Err(why);
            } else {
                skipped.changed.add(&first.images);
            }
        }
        let waiting = Rc::new(Waiting {
            campaign,
            note: note.to_owned(),
            images,
            place,
            target,
            skipped: Cell::new(Some(skipped)),
        });
        self.0 = Rc::downgrade(&waiting);
        Ok(waiting)
    }

    pub(crate) fn owns(&self, waiting: &Rc<Waiting<T>>) -> bool {
        self.0.ptr_eq(&Rc::downgrade(waiting))
    }
}

impl<T> Waiting<T> {
    fn busy(&self, busy: &Images) -> String {
        let count = busy.description(" from the later request");
        let note = splat_content::file_fault::shown(&self.note);
        format!(
            "Splat skipped {count} for “{note}”. The previous import was still in progress. Try again."
        )
    }

    /// An editor can disappear. A completed edit can also replace the refusal of a later request
    /// in that pane. Keep the explanation with the window in both cases.
    pub(crate) fn finish(&self, root: &mut SplatRoot, at: Option<ImagePlace>) {
        let Some(mut skipped) = self.skipped.take() else {
            return;
        };
        let mut messages = Vec::new();
        let note = splat_content::file_fault::shown(&self.note);
        let moved = at.is_some_and(|now| self.place.lookup_moved(now));
        if moved {
            skipped.moved.add(&self.images);
        } else if at != Some(self.place) {
            let count = self.images.description("");
            let why = if root.app.campaigns.active_id() == Some(self.campaign) {
                "The note is no longer open for this import."
            } else {
                "The campaign changed."
            };
            messages.push(format!(
                "Splat did not add {count} to “{note}”. {why} Open the note and try again."
            ));
        }
        if skipped.moved.count > 0 {
            let count = skipped.moved.description(if moved {
                ""
            } else {
                " from the earlier request"
            });
            let retry = if moved { " Try again." } else { "" };
            messages.push(format!(
                "Splat skipped {count} for “{note}”. Lookup moved between its tile and the side panel.{retry}"
            ));
        }
        if skipped.changed.count > 0 {
            let count = skipped.changed.description(" from the earlier request");
            messages.push(format!(
                "Splat skipped {count} for “{note}”. The note or selection changed before the next import."
            ));
        }
        if skipped.busy.count > 0 {
            messages.push(self.busy(&skipped.busy));
        }
        root.image_warnings
            .retain(|warning| warning.campaign != self.campaign || warning.note != self.note);
        if !messages.is_empty() {
            root.image_warnings.push(ImageWarning {
                shown_in: root.app.campaigns.active_id(),
                campaign: self.campaign,
                note: self.note.clone(),
                order: ResultOrder::issue(),
                words: messages.join(" "),
            });
        }
    }
}

pub(super) struct ImageWarning {
    pub(super) shown_in: Option<Uuid>,
    campaign: Uuid,
    note: PathBuf,
    order: ResultOrder,
    words: String,
}

impl ImageWarning {
    pub(super) fn show(&self, cx: &Context<SplatRoot>) {
        let warning = || kit::Message::new(kit::Tone::Warning, self.words.clone());
        kit::results::report(cx, self.order, warning, false);
    }
}

pub(crate) type Prepared = (Option<String>, Result<Image, String>);

/// Read and stage a whole drop in order. The worker owns the bytes, including a clipboard image.
pub(crate) fn prepare_images(
    campaign: &Campaign,
    note: &Path,
    images: Vec<kit::NewImage>,
    cx: &App,
) -> gpui::Task<Vec<Prepared>> {
    let campaign = campaign.clone();
    let note = campaign.path.join(note);
    cx.background_executor().spawn(async move {
        let folder = match campaign.read_folder() {
            Ok(folder) => folder,
            Err(why) => return vec![(None, Err(why))],
        };
        let owners = &folder.other_campaigns;
        let campaign = &campaign.path;
        if let Err(why) = owners.check_destination(indexed_path(campaign, &note)) {
            return vec![(None, Err(why))];
        }
        let mut taken = HashSet::new();
        images
            .into_iter()
            .map(|image| {
                let name = image_name(&image);
                (name, prepare(campaign, &note, owners, image, &mut taken))
            })
            .collect()
    })
}

fn prepare(
    campaign: &Path,
    note: &Path,
    owners: &splat::content::OtherCampaigns,
    image: kit::NewImage,
    taken: &mut HashSet<PathBuf>,
) -> Result<Image, String> {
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
            use std::io::Read as _;
            let mut file = std::fs::File::open(&path).map_err(fault)?;
            let mut bytes = Vec::new();
            file.by_ref()
                .take(attach::HEAD as u64)
                .read_to_end(&mut bytes)
                .map_err(fault)?;
            attach::dropped(&name, &bytes)?;
            if let Ok(relative) = path.strip_prefix(campaign) {
                owners.check_destination(relative)?;
                let mut folder = path.parent().into_iter();
                if folder.any(|folder| crate::world::scan_reaches(campaign, folder)) {
                    return attach::embed_for(campaign, &path).map(Image::Existing);
                }
                return Err(format!(
                    "“{name}” is in a folder Splat does not read (a hidden folder, or a link to another folder), so it cannot show here. Move it, then try again."
                ));
            }
            file.read_to_end(&mut bytes).map_err(fault)?;
            let extension = words(path.extension()).to_lowercase();
            (bytes, words(path.file_stem()), extension)
        }
    };
    let folder = attach::folder_for(campaign, note, owners);
    let copy = attach::prepare(campaign, &folder, &stem, &extension, &bytes, taken)?;
    let words = if Some(folder.as_path()) == note.parent() {
        "the note’s folder".to_owned()
    } else if folder == campaign {
        "the campaign folder".to_owned()
    } else {
        indexed_path(campaign, &folder)
    };
    Ok(Image::Copy(copy, words))
}

/// A draft can still refuse the edit after publication. Checking a copy before removing it reads
/// the entire file, so keep that work off the input thread too.
pub(crate) fn discard_images<T: 'static>(
    copies: Vec<attach::MadeImage>,
    cx: &mut Context<T>,
    report: impl FnOnce(&mut T, String) + 'static,
) {
    if copies.is_empty() {
        return;
    }
    let removing = cx.background_executor().spawn(async move {
        let errors: Vec<_> = copies
            .iter()
            .filter_map(|file| attach::unmake(file).err())
            .map(UnmakeError::reason)
            .collect();
        errors.join(" ")
    });
    cx.spawn(async move |this, cx| {
        let errors = removing.await;
        if !errors.is_empty() {
            let _ = this.update(cx, |state, cx| {
                report(state, errors);
                cx.notify();
            });
        }
    })
    .detach();
}

fn for_context(link: &str, context: LinkContext) -> String {
    match context {
        LinkContext::Prose => link.to_owned(),
        LinkContext::Table => link.replace('|', "\\|"),
    }
}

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

pub(crate) fn with_section(
    link: &str,
    heading: &str,
    context: LinkContext,
) -> Result<String, String> {
    let invalid = "Choose a heading or a block in this note.";
    let inside = Inside::whole(link).ok_or(invalid)?;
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
    write_target(index, at, None, shown, context)
}

/// The link to a file that a drag or a copy named earlier, by its path first.
pub(crate) fn written_entry_link(
    index: &ContentIndex,
    file: &EntryFile,
    context: LinkContext,
) -> Result<NoteLink, String> {
    let note = index.at_entry_file(file)?;
    write_target(index, note, file.heading.as_deref(), None, context)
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
    let inside = Inside::whole(&base).unwrap_or(Inside::of(&base));
    let target = inside.target;
    let shown = shown.unwrap_or(inside.label.unwrap_or(target));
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
        let vault = item.is_private() && name.parse::<Uuid>().is_err();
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

    fn loaded(&self) -> Result<Arc<ContentIndex>, String> {
        self.index().ok_or_else(|| match self.names() {
            IndexRead::Failed(why) => unread(why),
            _ => LOADING.to_owned(),
        })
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

    /// The headings and blocks of the note that a link in `from` leads to.
    pub fn sections(&self, name: &str, from: Option<&NoteFile>) -> Option<(NoteKey, Vec<String>)> {
        let index = self.index()?;
        let Destination::Object { id, path, .. } = index.note_link(name, from) else {
            return None;
        };
        let found = anchors(&index.items[index.at_file(id, &path)?].entry.body);
        let path = path.into();
        Some((NoteKey::File { id, path }, found))
    }

    fn at(&self, key: &NoteKey) -> Option<(Arc<ContentIndex>, usize)> {
        let NoteKey::File { id, path } = key else {
            return None;
        };
        let index = self.index()?;
        let at = index.at_file(*id, path)?;
        Some((index, at))
    }

    pub fn icon(&self, key: &NoteKey) -> Option<&'static str> {
        let Some((index, at)) = self.at(key) else {
            return match key {
                NoteKey::Event { .. } => Some(crate::design::icons::TIMELINE),
                NoteKey::Canvas { .. } => Some(crate::design::icons::WORLD),
                NoteKey::File { .. } => None,
            };
        };
        let item = &index.items[at];
        let world = item.in_world().then(|| world_type(&item.entry));
        world.as_ref().map(crate::world::type_icon)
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
                root.app.world_notes.check_link(campaign, *id, base)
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

    /// Whether the picker has the names of the campaign.
    pub fn names(&self) -> IndexRead<'_> {
        match &self.fault {
            _ if self.index.strong_count() > 0 => IndexRead::Current,
            Some(why) => IndexRead::Failed(why),
            None => IndexRead::Reading,
        }
    }

    pub fn ready(&self) -> bool {
        matches!(self.names(), IndexRead::Current)
    }

    pub fn new_index_since(&self, old: &Self) -> bool {
        self.ready() && !self.index.ptr_eq(&old.index)
    }

    pub fn read_again(&self, cx: &mut App) {
        let _ = self.in_root(cx, |root| {
            root.app.lookup.read_again();
            Ok(())
        });
    }

    /// The rows for the typed words in the note `from`. `near`: the notes of tonight.
    pub fn offers(&self, near: &[NoteKey], from: Option<&NoteFile>, words: &str) -> Offers {
        let (index, events) = (self.index(), self.events.upgrade());
        index.map_or_else(Offers::default, |index| {
            Offers::new(&index, Targets::All(events.as_deref()), near, from, words)
        })
    }

    /// The notes of tonight, for a link between these words of the file `from`.
    pub fn near(&self, from: Option<&NoteFile>, around: (&str, &str), cx: &App) -> Vec<NoteKey> {
        let root = self.root.upgrade();
        root.map_or_else(Vec::new, |root| offers::near(root.read(cx), from, around))
    }

    /// Whether the note has `words` as another name.
    pub fn is_alias(&self, key: &NoteKey, words: &str) -> bool {
        let found = self.at(key);
        found.is_some_and(|(index, at)| index.items[at].name_match(words) == Some((0, true)))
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
        let link = match key {
            NoteKey::File { .. } => None,
            NoteKey::Event { id } => {
                let events = self.events.upgrade();
                events.and_then(|events| event_link(&events, events.place(id)?, shown, context))
            }
            NoteKey::Canvas { name } => {
                let index = self.index();
                let there = index.is_some_and(|index| index.canvases().iter().any(|n| n == name));
                there.then(|| canvas_link(name, shown, context)).flatten()
            }
        };
        link.ok_or_else(|| GONE.to_owned())
    }

    pub fn entry_link(&self, entry: &EntryFile, context: LinkContext) -> Result<NoteLink, String> {
        written_entry_link(&*self.loaded()?, entry, context)
    }

    pub fn plan(&self, made: Made, context: LinkContext, cx: &mut App) -> Result<NewNote, String> {
        self.in_root(cx, |root| plan(root, made, context))
    }

    pub fn make(&self, new: &NewNote, cx: &mut App) -> Result<kit::MadeFile, CreateError> {
        let (made, campaign) = self.in_root(cx, |root| {
            let campaign = root.app.campaigns.active_campaign().ok_or(NO_CAMPAIGN)?;
            let source = self.owner.as_ref().map(|(host, _)| host);
            let made = make(root, new, source, &campaign);
            Ok((made, campaign))
        })?;
        let made = made?;
        let root = self.root.clone();
        let name = made.name.clone();
        let made = Rc::new(made);
        let step = match &self.owner {
            Some((Host::World(host), _)) => Some(self.made_step(*host, &campaign, &made)),
            _ => None,
        };
        let unmake = move |cx: &mut App| {
            let taken = root.update(cx, |root, cx| {
                cx.notify();
                unmake(root, &campaign, &made)
            });
            taken.unwrap_or_else(|_| Err(UnmakeError::Ended("The campaign closed.".into())))
        };
        Ok(kit::MadeFile {
            name,
            kind: kit::MadeKind::Note,
            step,
            unmake: Rc::new(unmake),
        })
    }

    fn made_step(
        &self,
        host: Uuid,
        campaign: &Campaign,
        made: &Rc<crate::world::MadeNote>,
    ) -> kit::MadeStep {
        let taken = Rc::new(std::cell::Cell::new(false));
        let (root, campaign, made) = (self.root.clone(), campaign.clone(), made.clone());
        let gone = taken.clone();
        let keep = move |link: Rc<InsertedLink>, cx: &mut App| {
            let (campaign, made, gone) = (campaign.clone(), made.clone(), gone.clone());
            let _ = root.update(cx, |root, _| {
                root.pages.world.made.done(
                    made.id,
                    kit::MadeKind::Note.done(&made.name),
                    format!("Undo add “{}”", made.name),
                    move |root| {
                        unmake_linked(root, &campaign, &made, host, &link)?;
                        gone.set(true);
                        Ok(())
                    },
                );
            });
        };
        kit::MadeStep {
            keep: Rc::new(keep),
            taken,
        }
    }

    pub(crate) fn host(&self) -> Option<&Host> {
        self.owner.as_ref().map(|(host, _)| host)
    }

    /// A side panel can keep its editor when the page beside it changes.
    /// A page or a tile can show the same note in a different editor.
    pub(crate) fn image_target(
        &self,
        editor: &kit::NoteHandle,
        cx: &App,
    ) -> Result<(Campaign, ImagePlace), String> {
        use super::pages::{lookup, sessions};
        let root = self.root.upgrade().ok_or(NO_CAMPAIGN)?;
        let root = root.read(cx);
        let campaign = root.app.campaigns.active_campaign().ok_or(NO_CAMPAIGN)?;
        let lookup = lookup::reading(root).is_some_and(|id| {
            let visit = root.app.lookup.here.seen.passage;
            root.pages
                .lookup
                .jump
                .shows_editor(campaign.id, id, visit, editor)
        });
        let notes = !root.lookup_beside()
            && root.notes_beside()
            && sessions::note::handle(root, sessions::NoteView::Panel).as_ref() == Some(editor);
        let place = if notes || lookup && root.lookup_beside() {
            ImagePlace::Panel
        } else if lookup && root.app.page == Page::Screen {
            ImagePlace::LookupTile
        } else {
            ImagePlace::Page(root.app.page)
        };
        Ok((campaign, place))
    }

    pub(crate) fn finish_images<T>(
        &self,
        waiting: &Waiting<T>,
        at: Option<ImagePlace>,
        cx: &mut App,
    ) {
        let _ = self.in_root(cx, |root| {
            waiting.finish(root, at);
            Ok(())
        });
    }

    pub(crate) fn added_image(
        &self,
        campaign: &Campaign,
        made: attach::MadeImage,
        folder: String,
        cx: &mut App,
    ) -> kit::MadeFile {
        let written = Changed::note(campaign.id, &indexed_path(&campaign.path, &made.path));
        let _ = self.in_root(cx, |root| {
            root.app.lookup.files_written(written.clone());
            Ok(())
        });
        let root = self.root.clone();
        let (name, path) = (made.name.clone(), made.path.clone());
        let campaign = campaign.clone();
        let unmake = move |cx: &mut App| {
            campaign
                .check_files([made.path.as_path()])
                .map_err(UnmakeError::Retry)?;
            attach::unmake(&made)?;
            let _ = root.update(cx, |root, cx| {
                root.app.lookup.files_written(written.clone());
                cx.notify();
            });
            Ok(())
        };
        kit::MadeFile {
            name,
            kind: kit::MadeKind::Image { folder, path },
            step: None,
            unmake: Rc::new(unmake),
        }
    }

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

    pub fn discarded_npc(&self) -> Option<(Uuid, Rc<NoteRoll>, ResultOrder)> {
        let (host, drafts) = self.owner.as_ref()?;
        match drafts.cards.borrow().get(host)? {
            Card::Held(_) => None,
            Card::Discarded(id, card, order) => Some((*id, card.clone(), *order)),
        }
    }

    pub fn npc_action(&self, action: NpcAction) -> Option<NpcCard> {
        let (host, drafts) = self.owner.as_ref()?;
        drafts.npc_action(host, action)
    }

    pub fn custom_types(&self) -> crate::matching::choices::ChoiceList<WorldType> {
        let index = self.index();
        index.map_or_else(Default::default, |index| {
            index.world_lists.custom_types().clone()
        })
    }

    pub fn proposed_place(&self, kind: Option<&WorldType>, repair: bool, cx: &App) -> Option<Uuid> {
        let (Host::World(id), _) = self.owner.as_ref()? else {
            return None;
        };
        let index = self.index()?;
        // The DM chooses a type after this for a new note of any type.
        let kind = kind.unwrap_or(&WorldType::NONE);
        let place = if self.on_world_page && !repair {
            let root = self.root.upgrade()?;
            let page = &root.read(cx).app.world_page;
            page.place_for_new(&index, kind, Some(*id))
        } else {
            SuggestedPlace::of(&index, *id).filter(|_| SuggestedPlace::suits(kind))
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
        let choices = super::pages::world::reader::new_place_choices(Uuid::nil());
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
        let path = crate::world::destination(&index, name, kind)?;
        Ok(match crate::world::template_hint(&index, kind) {
            Some(template) => format!("{path} · {template}"),
            None => path,
        })
    }

    pub fn npc_destination(&self, name: &str) -> Result<String, String> {
        crate::world::npc_destination(&*self.loaded()?, name)
    }

    pub fn npc_tables(&self) -> Result<Tables, String> {
        self.loaded().map(|index| index.npc_tables())
    }
}

/// The notes to link in a field of this session.
pub(crate) struct Notes(pub Uuid);

impl kit::PickerSource<SplatRoot> for Notes {
    type Key = NoteKey;
    type Matches = Offers;
    type Revision = u64;

    fn revision(&self, root: &SplatRoot) -> u64 {
        let index = root.app.lookup.index();
        index.map_or(0, |index| index.generation())
    }

    fn find(&self, root: &SplatRoot, words: &str) -> Offers {
        let Some(index) = root.app.lookup.index() else {
            return Offers::default();
        };
        let file = offers::session_file(root, Some(self.0));
        let near = offers::near(root, file.as_ref(), ("", ""));
        Offers::new(&index, Targets::Notes, &near, None, words)
    }

    fn count(&self, found: &Offers) -> usize {
        found.rows.len()
    }

    fn ranked(&self, _: &Offers) -> bool {
        true
    }

    fn suggests(&self, _: &SplatRoot) -> bool {
        true
    }

    fn second_part(&self, found: &Offers) -> Option<(usize, &'static str)> {
        found.second_part
    }

    fn allow_create(&self, root: &SplatRoot, _: &Offers, _: &str) -> bool {
        root.app.lookup.index().is_some()
    }

    fn unusable(
        &self,
        root: &SplatRoot,
        _: &Offers,
        name: &str,
        creates: bool,
    ) -> Option<gpui::SharedString> {
        if !creates {
            return None;
        }
        let index = root.app.lookup.index()?;
        crate::world::destination(&index, name, &WorldType::NONE)
            .err()
            .map(Into::into)
    }

    fn preselect(&self, _: &SplatRoot, found: &Offers, _: &str) -> Option<usize> {
        Some(found.enter(true))
    }

    fn rows(
        &self,
        _: &SplatRoot,
        found: &Offers,
        range: std::ops::Range<usize>,
    ) -> Vec<PickerRow<NoteKey>> {
        found.rows[range].to_vec()
    }

    fn position(&self, _: &SplatRoot, found: &Offers, key: &NoteKey) -> Option<usize> {
        found.rows.iter().position(|row| row.key == *key)
    }
}

/// Append the pick to the scene. A new note keeps the scene with its Undo.
pub(crate) fn picked_scene(
    root: &mut SplatRoot,
    pick: kit::Pick<NoteKey>,
    session: Uuid,
    before: String,
) -> Result<String, String> {
    use crate::world::files::{SavedCard, SceneLink};
    let append = |link: &str| {
        format!("{} {link}", before.trim_end())
            .trim_start()
            .to_owned()
    };
    match pick {
        kit::Pick::Row(NoteKey::File { id, path }) => {
            let index = root.app.lookup.index().ok_or(GONE)?;
            let at = index.at_file(id, &path).ok_or(GONE)?;
            let link = written_link(&index, at, None, LinkContext::Prose)?;
            Ok(append(link.text()))
        }
        kit::Pick::Row(NoteKey::Event { .. } | NoteKey::Canvas { .. }) => Err(GONE.to_owned()),
        kit::Pick::Create(name) => {
            let new = plan(root, Made::Note { name, shown: None }, LinkContext::Prose)?;
            let campaign = root.app.campaigns.active_campaign().ok_or(NO_CAMPAIGN)?;
            let made = make(root, &new, None, &campaign)?;
            let words = append(&new.link);
            let scene = SceneLink {
                session,
                before,
                after: words.clone(),
            };
            let source = SavedCard::Scene(Arc::new(scene));
            let files = &mut root.app.world_page.files;
            let id = files.record(&campaign, made, Some(source));
            root.app.sessions.created_scene_link(id, &new.link);
            root.pages.sessions.made_note = Some(id);
            Ok(words)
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
    use crate::gui::harness::{Exit, Shell};

    #[test]
    fn a_busy_import_names_the_skipped_files_in_drop_order() {
        use kit::NewImage::{File, Pasted};
        let mut imports = ImageImport::default();
        let mut request = |images: &[kit::NewImage]| {
            imports.start(
                Uuid::nil(),
                Path::new("Quay.md"),
                ImagePlace::Panel,
                (),
                images,
            )
        };
        let file = |name| File(Path::new("Private").join(name));
        let _first = request(&[file("Ford.png")]).unwrap();
        let warning = |names| {
            format!(
                "Splat skipped {names} for “Quay.md”. The previous import was still in progress. Try again."
            )
        };
        assert_eq!(
            request(&[file("Bridge.png")]).err().unwrap(),
            warning("1 image (“Bridge.png”)")
        );
        assert_eq!(
            request(&[file("Pier.png")]).err().unwrap(),
            warning("2 images (“Bridge.png”, “Pier.png”)")
        );
        let batch = [
            file("Mill.png"),
            file("Boat.png"),
            Pasted { bytes: vec![1] },
        ];
        assert_eq!(
            request(&batch).err().unwrap(),
            warning("5 images (“Bridge.png”, “Pier.png”, “Mill.png” and 2 more)")
        );
    }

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
            attributes: ["Red scarf", "Wants a map", "Lost at sea"].map(Into::into),
        };
        shell.update_and_notify(|root| {
            let campaign = root.app.campaigns.active_id().unwrap();
            let local = root.pages.editor_drafts.0.entry(campaign).or_default();
            for (id, name) in [(first, "Mey"), (other, "Aldous")] {
                let rolled = NpcAction::Rolled(NpcCard::new(npc(name)));
                local.npc_action(&Host::Session(id), rolled);
            }
            root.checkpoint();
        });
        std::fs::remove_file(&path).unwrap();
        let mut shell = shell.restart(name, Exit::Crash);
        shell.expect_index();
        shell.click("id:rail-saved-drafts-trigger");
        shell.click_starting("Review NPC · Mey");
        shell.click("Copy draft");
        let card = format!("Mey\n\n{}", npc("Mey").details());
        assert_eq!(shell.clipboard_text(), Some(card));
        shell.click_through(&["Discard draft", "id:close-draft-review"]);
        shell.click("id:rail-saved-drafts-trigger");
        shell.click_starting("NPC · Aldous");
        assert_eq!(shell.selected_session(), other);
        shell.click_through(&["id:rail-saved-drafts-trigger", "Discarded drafts"]);
        shell.click_starting("Undo discard of NPC");
        // A form that this Splat cannot read hides no other draft.
        let local = shell.read_app(|app| app.ui_store.draft_path(app.campaigns.active_id()));
        let local = local.unwrap();
        let mut data: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&local).unwrap()).unwrap();
        data["entries"]["entry-names"] = serde_json::json!({ "old": "form" });
        std::fs::write(&local, data.to_string()).unwrap();
        let mut shell = shell.restart(name, Exit::Crash);
        shell.expect_index();
        shell.expect_unclipped("Draft not read");
        shell.click("id:rail-saved-drafts-trigger");
        assert!(shell.has_target("Review NPC · Mey · Not found · Session"));
        assert!(!path.exists());
        assert!(!shell.campaign().path.join("NPCs/Mey.md").exists());
    }

    /// Calls the source outside the root's own update, as an editor does.
    fn outside<R: 'static>(shell: &mut Shell, act: impl FnOnce(&mut App) -> R + 'static) -> R {
        let out = Rc::new(std::cell::RefCell::new(None));
        let put = out.clone();
        shell.update(move |_, window, cx| {
            window.defer(cx, move |_, cx| *put.borrow_mut() = Some(act(cx)));
        });
        out.take().expect("the act ran")
    }

    fn splat_only(row: &PickerRow<NoteKey>) -> bool {
        matches!(&row.detail, Some(kit::picker::Detail::Words(words)) if words.starts_with("Splat only"))
    }

    /// A link leads back to the file chosen, also when names repeat, differ by case, or hold
    /// the marks of a link. A book's entry is Splat only, and its row says so.
    #[test]
    fn a_written_link_reads_back_to_the_file_chosen() {
        let mut shell = Shell::new("links-written", Seed::Campaign);
        let dir = shell.campaign().path;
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
            let name = path.file_stem().unwrap().to_string_lossy();
            splat_campaign::file_batch::outside::create(&path, format!("# {name}\n\nWords.\n"))
                .unwrap();
        }
        shell.reload_index(None);
        let index = shell.read(|root| root.app.lookup.index().expect("the index"));
        let at = |path: &str| {
            let mut items = index.items.iter();
            items.position(|item| item.entry.path == path).expect(path)
        };
        let mut items = index.items.iter();
        let book = items.position(|item| item.entry.kind == "creature");
        let written = |at| match written_link(&index, at, None, LinkContext::Prose) {
            Ok(NoteLink::Vault(link)) => (link, true),
            Ok(NoteLink::SplatOnly(link)) => (link, false),
            Err(why) => panic!("{why}"),
        };
        let book = book.expect("a creature of a book");
        assert!(!written(book).1);
        for at in files.map(at).into_iter().chain([book]) {
            let (link, vault) = written(at);
            let (target, _) = parsed(&link).expect("one wiki link");
            assert!(leads_to(&index, &target, at, None), "{link}");
            assert_eq!(splat_only(&note_row(&index, at).unwrap()), !vault, "{link}");
        }
        let bran = at("Places/Bran.md");
        for (shown, context, link) in [
            (
                Some("a [b] c"),
                LinkContext::Prose,
                "[[Places/Bran|a [b] c]]",
            ),
            (None, LinkContext::Table, "[[Places/Bran\\|Bran]]"),
        ] {
            let written = written_link(&index, bran, shown, context);
            assert_eq!(written, Ok(NoteLink::Vault(link.to_owned())));
        }
        drop(index);
        let links = shell.update(|root, _, cx| campaign_links(root, cx));
        let (key, _) = links.sections("Places/Bran", None).expect("a unique file");
        assert_eq!(links.link_text("Room #3|there").name, "Room #3");
        assert!(
            links.sections("Bran", None).is_none(),
            "two files have the name"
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
            links.index().is_none(),
            "an editor keeps no old index alive"
        );
    }

    /// An event's link leads back to the event. A Day has no block in the file: Splat only.
    #[test]
    fn a_timeline_event_is_a_link() {
        use crate::timeline::{Event, Kind};
        let mut shell = Shell::new("links-events", Seed::Campaign);
        shell.expect_index();
        shell.update(|root, _, _| {
            let mut day = Event::new("t-eve".into(), Kind::Day, None);
            day.title = "Storm eve".into();
            let mut storm = Event::new("t-storm".into(), Kind::Event, None);
            storm.title = "Storm over the [ford]|marsh".into();
            let rests = ["t-rest-1", "t-rest-2"].map(|id| {
                let mut rest = Event::new(id.into(), Kind::Event, None);
                rest.title = "Short rest".into();
                rest
            });
            let events = root.app.timeline.events_mut();
            events.extend([day, storm].into_iter().chain(rests));
            root.app.timeline.touch();
            root.app.timeline.save();
        });
        let asks = shell.update(|root, _, cx| campaign_links(root, cx));
        outside(&mut shell, move |cx| asks.prepare(cx));
        let links = shell.update(|root, _, cx| campaign_links(root, cx));
        let row = |words: &str, id: &str| {
            let mut rows = links.offers(&[], None, words).rows.into_iter();
            rows.find(|row| row.key == NoteKey::Event { id: id.into() })
                .unwrap_or_else(|| panic!("{id} is a row"))
        };
        let (eve, storm) = (row("storm", "t-eve"), row("storm", "t-storm"));
        // Two events with one name on one day are two rows, each with its own link.
        for id in ["t-rest-1", "t-rest-2"] {
            let link = links.link(&row("short rest", id).key, None, LinkContext::Prose);
            let link = link.expect("an event has a link");
            assert_eq!(crate::timeline::referenced_ids(link.text()), [id]);
            let place = links.events.upgrade().unwrap().place(id).unwrap() + 1;
            let detail = format!("Event {place} · Timeline · Day 1").into();
            assert_eq!(row("short rest", id).detail, Some(Detail::Words(detail)));
        }
        let day = links.link(&eve.key, None, LinkContext::Prose);
        assert!(splat_only(&eve) && matches!(day, Ok(NoteLink::SplatOnly(_))));
        let index = shell.read(|root| root.app.lookup.index().expect("the index"));
        for (shown, context) in [
            (None, LinkContext::Prose),
            (Some("the storm"), LinkContext::Table),
        ] {
            let Ok(NoteLink::Vault(link)) = links.link(&storm.key, shown, context) else {
                panic!("an event's link is a vault link");
            };
            let inside = splat::content::links::Inside::of(&link[2..link.len() - 2]);
            assert!(
                matches!(index.note_link(inside.target, None), Destination::Timeline(id) if id == "t-storm"),
                "{link}"
            );
            assert_eq!(crate::timeline::referenced_ids(&link), ["t-storm"]);
            assert_eq!(
                inside.label,
                Some(shown.unwrap_or("Storm over the fordmarsh"))
            );
            assert_eq!(inside.escaped, context == LinkContext::Table);
        }
    }

    /// Undo of a note made from a link removes the file only while it holds Splat's words.
    #[test]
    fn a_changed_note_refuses_the_undo_of_its_create() {
        let mut shell = Shell::new("links-made", Seed::Campaign);
        shell.expect_index();
        let links = Rc::new(shell.update(|root, _, cx| campaign_links(root, cx)));
        let make = |shell: &mut Shell, name: &str| {
            let (links, name) = (links.clone(), name.to_owned());
            outside(shell, move |cx| {
                let new = links.plan(Made::Note { name, shown: None }, LinkContext::Prose, cx)?;
                links.make(&new, cx)
            })
            .expect("the note is made")
        };
        let dir = shell.campaign().path;
        let file = |shell: &mut Shell, name: &str| {
            shell.reload_index(None);
            let index = shell.read(|root| root.app.lookup.index().expect("the index"));
            let mut items = index.items.iter();
            let made = items.find(|item| item.entry.name == name);
            dir.join(&made.expect("the made note").entry.path)
        };
        // A plain note takes a path even though the Library has no row for it.
        shell.show_page(Page::Library);
        shell.update_app(|app| {
            app.library.open_new_entry();
            app.library.edit_new_entry(|entry| {
                entry.set_folder("Notes");
                entry.name = "Quiet Mere".into();
            });
        });
        let blocked = |shell: &mut Shell| {
            shell.read_app(|app| {
                assert_eq!(app.library.new_entry.path(), "Notes/Quiet Mere.md");
                app.library.create_blocked(&app.campaigns)
            })
        };
        assert_eq!(blocked(&mut shell), None);
        shell.show_page(Page::World);
        let mere = make(&mut shell, "Quiet Mere");
        shell.show_page(Page::Library);
        assert_eq!(
            blocked(&mut shell).as_deref(),
            Some("Notes/Quiet Mere.md is already there.")
        );
        let path = file(&mut shell, "Quiet Mere");
        // An editor that saves other line endings changes no word.
        let words = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, words.replace('\n', "\r\n")).unwrap();
        assert_eq!(outside(&mut shell, move |cx| (mere.unmake)(cx)), Ok(()));
        assert!(!path.exists());
        assert_eq!(blocked(&mut shell), None);
        let pool = make(&mut shell, "Still Pool");
        let file = file(&mut shell, "Still Pool");
        std::fs::write(&file, "More words.\n").unwrap();
        let refused = outside(&mut shell, move |cx| (pool.unmake)(cx));
        assert!(
            matches!(&refused, Err(UnmakeError::Ended(why)) if why.contains("Still Pool.md changed on disk")),
            "{refused:?}"
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "More words.\n");
    }
}
