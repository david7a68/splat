//! The campaign's notes and Timeline events as every note editor's link picker reads them
//! (`kit::LinkSource`). Each host of `kit::NoteEditor` gives the same campaign source,
//! so the session note, World and Lookup's notes and a DM screen tile find, link and make notes
//! the same way.
//!
//! Note rows come from the content index's search (`ContentIndex::search_best`: the best few and
//! a count), which holds the campaign's notes, sessions and every installed package's entries
//! (the Library's); a note row is a FILE (`kit::NoteKey::File`), and its link is written by
//! `written_link`, which reads it back as the Reader does and says when only Splat can read it.
//! Event rows come from the Timeline's name index (`timeline::EventNames`); an event's link is
//! `[[Timeline#^id|name]]` (`timeline::reference`), read back by the same rule
//! (`ContentIndex::note_link` gives `Destination::Timeline`).
use super::{SplatRoot, kit};
use crate::lookup::{ContentIndex, card::Destination};
use crate::timeline::EventNames;
use crate::world::{UnmakeError, WorldType};
use gpui::{App, Context, WeakEntity, Window};
use kit::note_editor::{EntryName, NamePlace, NpcAction, NpcCard};
use kit::{Made, NewNote, NoteKey, NoteLink};
use splat_content_ui::note_editor::LinkContext;
use splat_content_ui::note_editor::history::{BodyRevision, Snapshot};
use splat_content_ui::npc_generator::Generated;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::{Arc, Weak};
use uuid::Uuid;

/// A slash card belongs to the note, even when another view of it opens. Never remember an
/// insertion point: the next /gen chooses one in the current words, also after an outside edit.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub(crate) enum Host {
    Session(Option<Uuid>),
    Event(String),
    /// An encounter or a group, including a group edited in its encounter.
    Encounter(Uuid),
    World(Uuid),
    Template(Rc<std::path::Path>),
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
    request: Rc<RefCell<Option<NameRequest>>>,
}

/// A menu choice lasts one draw. If no editor can take it, offer the original
/// words without creating a note or guessing a new place for the link.
struct NameRequest(NameKey, String);

fn task_line(task: &str) -> Option<(usize, &str)> {
    let (prior, line) = task.split_once(' ')?;
    Some((prior.parse().ok()?, line))
}

pub(super) struct HeldDraft {
    pub host: Host,
    pub label: String,
    pub name: Option<(WorldType, String)>,
}

#[derive(Default)]
pub(crate) struct EditorDrafts(BTreeMap<Uuid, Drafts>, splat_content::recovery::Editor);

impl EditorDrafts {
    pub(super) fn held(&self, campaign: Uuid) -> Vec<HeldDraft> {
        let Some(local) = self.0.get(&campaign) else {
            return Vec::new();
        };
        let cards = local.cards.borrow();
        let npcs = cards.iter().filter_map(|(host, card)| {
            let Card::Held(card) = card else { return None };
            let npc = card.draft.borrow();
            Some(HeldDraft {
                host: host.clone(),
                label: format!("NPC · {}", npc.current().name),
                name: None,
            })
        });
        let names = local.names.borrow();
        npcs.chain(names.iter().map(|((host, kind, task), name)| {
            let prompt = kind.definition().map_or("Note name", |def| def.prompt);
            let mut label = format!("{prompt} · {}", name.words);
            if let Some((prior, line)) = task_line(task) {
                let text = line.split_once("] ").map_or(line, |(_, text)| text);
                label.push_str(&format!(" · {}", text.replace('\n', " ")));
                if prior > 0 {
                    label.push_str(&format!(" ({})", prior.saturating_add(1)));
                }
            } else if let Some((line, _)) =
                task.strip_prefix('/').and_then(|key| key.split_once(' '))
            {
                label.push_str(&format!(" · Line {line}"));
            } else if !task.is_empty() {
                label.push_str(&format!(" · {task}"));
            }
            HeldDraft {
                host: host.clone(),
                label,
                name: Some((kind.clone(), task.clone())),
            }
        }))
        .collect()
    }

    pub(super) fn request_name(&self, campaign: Uuid, key: NameKey, label: String) {
        if let Some(local) = self.0.get(&campaign)
            && local.names.borrow().contains_key(&key)
        {
            local.request.replace(Some(NameRequest(key, label)));
        }
    }

    pub(crate) fn recover(&mut self, drafts: &mut splat_content::recovery::Drafts) {
        let Some(campaign) = drafts.campaign() else {
            return;
        };
        let local = self.0.entry(campaign).or_default();
        // Upgrade title-only recovery entries on the next collection.
        #[derive(serde::Deserialize)]
        #[serde(untagged)]
        enum Saved {
            Entry(EntryName),
            Title(String),
        }
        let (claim, saved) = drafts
            .claim::<Vec<(NameKey, Saved)>>(&self.1, splat_content::recovery::Kind::ENTRY_NAMES);
        let mut names = local.names.borrow_mut();
        for (key, value) in saved.into_iter().flatten() {
            names.entry(key).or_insert_with(|| match value {
                Saved::Entry(entry) => entry,
                Saved::Title(words) => EntryName { words, place: None },
            });
        }
        claim.changes(drafts, !names.is_empty(), || {
            names.iter().collect::<Vec<_>>()
        });

        let mut cards = local.cards.borrow_mut();
        let (draft, draft_work) = drafts
            .claim::<Vec<(Host, Generated)>>(&self.1, splat_content::recovery::Kind::SLASH_NPCS);
        if let Some(saved) = draft_work {
            for (host, npc) in saved {
                cards
                    .entry(host)
                    .or_insert_with(|| Card::Held(NpcCard::new(npc)));
            }
        }
        // Only unfinished cards survive a restart. Discard Undo lasts for
        // this session and never puts a discarded card into recovery.
        let held: Vec<_> = cards
            .iter()
            .filter_map(|(host, card)| match card {
                Card::Held(card) => Some((host, &card.draft)),
                Card::Discarded(..) => None,
            })
            .collect();
        draft.changes(drafts, !held.is_empty(), || held);
    }
}

impl Drafts {
    fn npc_action(&self, host: &Host, action: NpcAction) -> Option<NpcCard> {
        let mut cards = self.cards.borrow_mut();
        match (cards.get(host), action) {
            (None | Some(Card::Discarded(..)), NpcAction::Rolled(card)) => {
                cards.insert(host.clone(), Card::Held(card));
            }
            (Some(Card::Held(current)), NpcAction::Saved(id)) if current.id == id => {
                cards.remove(host);
            }
            (Some(Card::Held(current)), NpcAction::Discard(id)) if current.id == id => {
                let snapshot = Rc::new(current.draft.borrow().current().clone());
                cards.insert(host.clone(), Card::Discarded(id, snapshot));
            }
            (Some(Card::Discarded(current, snapshot)), NpcAction::UndoDiscard(id))
                if *current == id =>
            {
                let card = NpcCard::new((**snapshot).clone());
                cards.insert(host.clone(), Card::Held(card.clone()));
                return Some(card);
            }
            _ => {}
        }
        None
    }
}

impl Host {
    pub(super) fn available(&self, app: &mut crate::Splat) -> bool {
        match self {
            Host::Session(Some(id)) => app.sessions.gv_note_of(*id).is_some(),
            Host::Session(None) => app.sessions.gv_selected().is_none(),
            Host::Template(path) => app
                .sessions
                .gv_templates()
                .iter()
                .any(|template| template.path.as_deref() == Some(path.as_ref())),
            Host::Event(id) => app.timeline.position(id).is_some(),
            Host::World(id) => app
                .lookup
                .index()
                .is_some_and(|index| index.position(*id).is_some()),
            Host::Encounter(id) => {
                app.encounters.encounter_name(*id).is_some()
                    || app.encounters.group_name(*id).is_some()
            }
        }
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
        self.review_draft(super::DraftId::Npc(host.clone()), label,
            "Restore the original note to edit this character.".into(), words, move |root| {
                if host.available(&mut root.app) { return None; }
                if !matches!(local.cards.borrow().get(&host), Some(Card::Held(card))
                    if card.id == id && card.draft.borrow().current() == &npc) { return None; }
                local.npc_action(&host, NpcAction::Discard(id));
                let owner = host.clone();
                let target = host.clone();
                let cards = local.cards.clone();
                let drafts = local.clone();
                Some(super::DiscardedDraft::new(
                    move |_, _| matches!(cards.borrow().get(&owner), Some(Card::Discarded(now, _)) if *now == id),
                    move |_, _| drafts.npc_action(&target, NpcAction::UndoDiscard(id)).is_some(),
                ))
            });
    }
}

/// Editors claim requests while drawing. Only a name no editor claimed
/// reaches the read-only review after that frame.
pub(super) fn saved_name(root: &SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let Some(campaign) = root.app.campaigns.active_id() else {
        return;
    };
    let Some(local) = root.pages.editor_drafts.0.get(&campaign) else {
        return;
    };
    if local.request.borrow().is_none() {
        return;
    }
    let local = local.clone();
    let weak = cx.weak_entity();
    window.defer(cx, move |_, cx| {
        let Some(NameRequest(key, label)) = local.request.take() else {
            return;
        };
        let Some(name) = local.names.borrow().get(&key).cloned() else {
            return;
        };
        let _ = weak.update(cx, |root, cx| {
            if root.app.campaigns.active_id() != Some(campaign) {
                return;
            }
            root.review_draft(
                super::DraftId::EntryName(key.clone()),
                label,
                "Splat could not find where to put this link. You can copy the name.".into(),
                name.words.clone(),
                move |root| {
                    if let (Host::Session(Some(id)), kind, task) = &key
                        && *kind == WorldType::STORYLINE
                        && root.app.sessions.gv_selected() == Some(*id)
                        && let Some(snapshot) = root.app.sessions.gv_note_snapshot()
                        && crate::sessions::StoryTask::saved(&snapshot.headings(), task).is_some()
                    {
                        return None;
                    }
                    let mut names = local.names.borrow_mut();
                    if names.get(&key) != Some(&name) {
                        return None;
                    }
                    let removed = names.remove(&key)?;
                    let owner = key.clone();
                    let restore = key.clone();
                    let entries = local.names.clone();
                    let undo = entries.clone();
                    Some(super::DiscardedDraft::new(
                        move |_, _| !entries.borrow().contains_key(&owner),
                        move |_, _| {
                            undo.borrow_mut()
                                .insert(restore.clone(), removed.clone())
                                .is_none()
                        },
                    ))
                },
            );
            cx.notify();
        });
    });
}

/// The link source for a note editor drawn in this frame. It keeps the indexes weakly: an editor
/// kept for a session that is not on screen holds no old index alive; the next frame that draws
/// it gives the indexes then. A draw never makes the events' index: it gives the one made for
/// the events now, if any, and an open picker asks for it (`LinkSource::prepare`).
pub(crate) fn note_links(
    root: &mut SplatRoot,
    cx: &Context<SplatRoot>,
    host: Host,
) -> kit::NoteLinks {
    links_in(root, cx, host, false)
}

/// Only World’s own reader can propose the open directory as a parent.
/// Lookup uses the same host for drafts and links but has no directory.
pub(crate) fn links_in(
    root: &mut SplatRoot,
    cx: &Context<SplatRoot>,
    host: Host,
    world_directory: bool,
) -> kit::NoteLinks {
    #[cfg(test)]
    SOURCES_GIVEN.with(|given| given.set(given.get() + 1));
    let mut links = campaign_links(root, cx);
    links.world_directory = world_directory;
    links.from = match &host {
        Host::Session(Some(id)) => root.app.sessions.gv_note_of(*id).and_then(|note| {
            crate::gui::pages::sessions::note::document(&root.app.campaigns, &note.path)
        }),
        Host::World(id) => links.index().and_then(|index| {
            index
                .position(*id)
                .map(|at| crate::lookup::NoteFile::of(&index.items[at].entry))
        }),
        _ => None,
    };
    links.owner = root.app.campaigns.active_id().map(|campaign| {
        (
            host,
            root.pages
                .editor_drafts
                .0
                .entry(campaign)
                .or_default()
                .clone(),
        )
    });
    Rc::new(links)
}

#[cfg(test)]
thread_local! {
    /// How many link sources this thread gave note editors (one per editor per draw).
    pub(crate) static SOURCES_GIVEN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn campaign_links(root: &mut SplatRoot, cx: &Context<SplatRoot>) -> CampaignLinks {
    let index = root.app.lookup.index();
    let events = root.app.timeline.event_names_made();
    CampaignLinks {
        owner: None,
        from: None,
        world_directory: false,
        generation: index.as_ref().map_or(0, |index| index.generation()),
        index: index.as_ref().map_or_else(Weak::new, Arc::downgrade),
        serial: events.as_ref().map_or(0, |events| events.serial()),
        events: events.as_ref().map_or_else(Weak::new, Arc::downgrade),
        root: cx.weak_entity(),
    }
}

struct CampaignLinks {
    from: Option<crate::lookup::NoteFile>,
    owner: Option<(Host, Drafts)>,
    world_directory: bool,
    index: Weak<ContentIndex>,
    generation: u64,
    events: Weak<EventNames>,
    serial: u64,
    root: WeakEntity<SplatRoot>,
}

/// A row's place in what `find` gave: a note's in the content index, or an event's in the
/// events' index. `encode` and `decode` are the one pair that turns it into the picker's `usize`
/// and back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
        if place.is_multiple_of(2) {
            Self::Note(place / 2)
        } else {
            Self::Event(place / 2)
        }
    }
}

/// The event `id`'s row: its name, and that it is on the Timeline and on which day.
fn event_row(events: &EventNames, at: usize) -> Option<kit::PickerRow<NoteKey>> {
    let event = events.event(at)?;
    let place = match event.day {
        0 => "Timeline".to_owned(),
        day => format!("Timeline · Day {day}"),
    };
    // A link that only Splat follows says so before the pick (`event_link`).
    let detail = if event.block {
        place
    } else {
        format!("Splat only · {place}")
    };
    Some(kit::PickerRow {
        key: NoteKey::Event {
            id: event.id.clone().into(),
        },
        words: event.name.clone().into(),
        detail: Some(kit::picker::Detail::Words(detail.into())),
    })
}

/// The link to the event at `at`, showing `shown` (else its name), as written in `context`, when
/// the Reader reads it back to that event (`Destination::Timeline`). A vault link when Obsidian
/// follows it to the event's block in `Timeline.md`; a Day has no block there (`EventName::block`),
/// so its link is Splat only.
fn event_link(
    index: &ContentIndex,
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
    let (target, words) = parsed(&link)?;
    let reads_back = shown.is_none_or(|shown| words == shown)
        && matches!(index.note_link(&target, None), Destination::Timeline(id) if id == event.id);
    let link = for_context(&link, context);
    reads_back.then_some(if event.block {
        NoteLink::Vault(link)
    } else {
        NoteLink::SplatOnly(link)
    })
}

/// The planned note's link: a bare name when the name is the file's and names nothing else, else
/// its path and its name. A planned file is in no index yet, so the name is checked against the
/// index as it is.
fn planned_link(index: Option<&ContentIndex>, relative: &str, name: &str) -> String {
    let name = name.trim();
    let target = relative.strip_suffix(".md").unwrap_or(relative);
    let stem = target.rsplit('/').next().unwrap_or(target);
    let free = index.is_none_or(|index| {
        !index.has_file_named(stem)
            && matches!(index.note_link(name, None), Destination::Nothing { .. })
    });
    if (stem == name || target == name) && free {
        format!("[[{name}]]")
    } else {
        let shown: String = name
            .chars()
            .filter(|c| !matches!(c, '|' | '[' | ']'))
            .collect();
        format!("[[{target}|{shown}]]")
    }
}

/// A note planned in the active campaign: where it would go, and its link.
fn plan(root: &SplatRoot, made: Made, context: LinkContext) -> Result<NewNote, String> {
    let campaign = root
        .app
        .campaigns
        .active_campaign()
        .ok_or_else(|| "Open a campaign first.".to_owned())?;
    let (name, kind) = match &made {
        Made::Note { name, .. } => (name.clone(), WorldType::NONE),
        Made::Npc(npc) => (npc.name.clone(), WorldType::NPC),
        Made::Entry { name, kind, .. } => (name.clone(), kind.clone()),
    };
    let index = root.app.lookup.index();
    let relative = crate::world::planned_entry(&campaign, index.as_deref(), &name, &kind)?;
    let mut link = planned_link(index.as_deref(), &relative, &name);
    if let Made::Note {
        shown: Some(label), ..
    }
    | Made::Entry {
        shown: Some(label), ..
    } = &made
    {
        let unreadable = || "A link cannot show these words. Select plain text.".to_owned();
        let (target, given) = parsed(&link).ok_or_else(unreadable)?;
        if given != *label {
            link = format!("[[{target}|{label}]]");
            if parsed(&link).is_none_or(|(to, words)| to != target || words != *label) {
                return Err(unreadable());
            }
        }
    }
    let link = for_context(&link, context);
    Ok(NewNote { made, link })
}

/// Make the planned note by the campaign's one create path (it never writes over a file); the
/// index reads the files again. Its Undo removes that file of that campaign only while it holds
/// the bytes made, and the index reads the files again.
fn make(
    root: &mut SplatRoot,
    new: &NewNote,
    source: Option<&Host>,
) -> Result<crate::world::MadeNote, String> {
    let campaign = root
        .app
        .campaigns
        .active_campaign()
        .ok_or_else(|| "Open a campaign first.".to_owned())?;
    let index = root.app.lookup.index();
    let place = match (&new.made, source) {
        (
            Made::Entry {
                place: Some(id), ..
            },
            _,
        ) => Some(
            index
                .as_deref()
                .and_then(|index| {
                    crate::world::SuggestedPlace::of(index, *id)
                        .filter(|place| place.id(index) == Some(*id))
                })
                .ok_or("That place changed. Choose a location again.")?,
        ),
        (Made::Npc(_), Some(Host::World(id))) => index
            .as_deref()
            .and_then(|index| crate::world::SuggestedPlace::of(index, *id)),
        _ => None,
    };
    let made = match &new.made {
        Made::Note { name, .. } => crate::world::create_placed(
            &campaign,
            index.as_deref(),
            None,
            name,
            &WorldType::NONE,
            "",
        )?,
        Made::Entry {
            kind,
            name,
            summary,
            ..
        } => {
            // Only the copy changes. The stamped edit and its Undo keep the
            // original task, including aliases and any local block ID.
            let mut details = std::borrow::Cow::Borrowed(summary.as_str());
            if !summary.is_empty()
                && let Some(Host::Session(Some(id))) = source
            {
                let note = root
                    .app
                    .sessions
                    .gv_note_of(*id)
                    .ok_or("The session moved.")?;
                let from = crate::lookup::NoteFile::session(&campaign.path, &note.path);
                let destination =
                    crate::world::planned_entry(&campaign, index.as_deref(), name, kind)?;
                let up = "../".repeat(destination.matches('/').count());
                let folder = from
                    .path()
                    .rsplit_once('/')
                    .map_or("", |(parent, _)| parent);
                details = crate::world::rename_links_with(summary, |target| {
                    if target.is_empty() {
                        // External session files have no path inside the campaign.
                        if from.path().starts_with('/')
                            || from.path().contains(['#', '|', '[', ']'])
                        {
                            return Some(from.id().to_string());
                        }
                        let path = from.path().strip_suffix(".md").unwrap_or(from.path());
                        return Some(format!("{up}{path}"));
                    }
                    let relative = splat::content::links::RelativePath::wiki(target)?;
                    let path = relative.placed(folder)?;
                    Some(format!("{up}{path}"))
                })
                .0
                .into();
            }
            crate::world::create_placed(
                &campaign,
                index.as_deref(),
                place.as_ref(),
                name,
                kind,
                &details,
            )?
        }
        Made::Npc(npc) => crate::world::create_placed(
            &campaign,
            index.as_deref(),
            place.as_ref(),
            &npc.name,
            &WorldType::NPC,
            &npc.details(),
        )?,
    };
    root.app
        .lookup
        .files_written(crate::lookup::Changed::note(campaign.id, &made.relative));
    root.app.lookup.files_changed = true;
    Ok(made)
}

/// What an attach did: an image saved (where, as the DM reads it), or a file already in the
/// campaign, embedded as it is.
enum Attach {
    Saved(crate::world::attach::MadeImage, String),
    Embed(String),
}

/// `image` for the note at `note` in the campaign at `campaign` (`LinkSource::attach`): its kind
/// read from its first bytes, then saved under a free name where the campaign keeps a new
/// image (`attach::folder_for`), or, for a file the scan already reads, embedded as it is.
fn attach(
    campaign: &std::path::Path,
    note: &std::path::Path,
    image: kit::NewImage,
) -> Result<Attach, String> {
    use crate::world::attach;
    let (bytes, stem, extension) = match image {
        kit::NewImage::Pasted { bytes } => {
            let extension = attach::pasted(&bytes)?.to_owned();
            let stem = format!("Pasted image {}", crate::hermetic::image_stamp());
            (bytes, stem, extension)
        }
        kit::NewImage::File(path) => {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let read = |error: &std::io::Error| {
                crate::world::file_fault::FileFault::read(&path, error).message()
            };
            // Splat reads the original file and never changes it.
            let mut head = Vec::new();
            std::fs::File::open(&path)
                .and_then(|file| {
                    use std::io::Read;
                    file.take(attach::HEAD as u64).read_to_end(&mut head)
                })
                .map_err(|error| read(&error))?;
            attach::dropped(&name, &head)?;
            // A file of the campaign's own: embedded as it is, while the scan reads it.
            if path.starts_with(campaign) {
                if !path
                    .parent()
                    .is_some_and(|folder| crate::world::scan_reaches(campaign, folder))
                {
                    return Err(format!(
                        "“{name}” is in a folder Splat does not read (a hidden folder, or a link \
                         to another folder), so it cannot show here. Move it, then try again."
                    ));
                }
                return Ok(Attach::Embed(attach::embed_for(campaign, &path)?));
            }
            let bytes = std::fs::read(&path).map_err(|error| read(&error))?;
            let stem = path
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default();
            let extension = path
                .extension()
                .map(|extension| extension.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            (bytes, stem, extension)
        }
    };
    let folder = attach::folder_for(campaign, note);
    let made = attach::save(campaign, &folder, &stem, &extension, &bytes)?;
    let words = if Some(folder.as_path()) == note.parent() {
        "the note’s folder".to_owned()
    } else if folder == campaign {
        "the campaign folder".to_owned()
    } else {
        folder
            .strip_prefix(campaign)
            .map(|inside| inside.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| folder.display().to_string())
    };
    Ok(Attach::Saved(made, words))
}

/// The row of the item at `at`: its file, name, and what tells it from another of the same name.
/// A note of the DM's says where it is (two notes of one name differ by their path); a book's
/// entry says what it is. A row whose link only Splat reads says so before the pick.
fn note_row(index: &ContentIndex, at: usize) -> Option<kit::PickerRow<NoteKey>> {
    let item = index.items.get(at)?;
    // A file no link can name alone (`written_link` refuses) says so too: its pick says why.
    let splat_only = !matches!(
        written_link(index, at, None, LinkContext::Prose),
        Ok(NoteLink::Vault(_))
    );
    let detail = match (item.is_campaign_note(), splat_only) {
        (true, false) => kit::picker::Detail::Path(item.entry.path.clone().into()),
        (true, true) => {
            kit::picker::Detail::Words(format!("Splat only · {}", item.entry.path).into())
        }
        // A book's entry: what it is (no fault scan of the campaign on the typing path).
        (false, _) => kit::picker::Detail::Words(
            format!("Splat only · {}", item.result_detail_marked(None)).into(),
        ),
    };
    Some(kit::PickerRow {
        key: NoteKey::File {
            id: item.entry.id,
            path: item.entry.path.clone().into(),
        },
        words: item.entry.name.clone().into(),
        detail: Some(detail),
    })
}

/// A link's target and shown words, as the Reader's parse reads it: `None` when the words are
/// not one wiki link.
fn parsed(link: &str) -> Option<(String, String)> {
    use pulldown_cmark::{Event, LinkType, Tag, TagEnd};
    let mut events = splat_content_ui::note_editor::parse(link).map(|(event, _)| event);
    let target = match events.next() {
        Some(Event::Start(Tag::Paragraph)) => match events.next()? {
            Event::Start(Tag::Link {
                link_type: LinkType::WikiLink { .. },
                dest_url,
                ..
            }) => dest_url.into_string(),
            _ => return None,
        },
        _ => return None,
    };
    let mut shown = String::new();
    for event in events.by_ref() {
        match event {
            Event::Text(text) => shown.push_str(&text),
            Event::End(TagEnd::Link) => break,
            _ => return None,
        }
    }
    matches!(events.next(), Some(Event::End(TagEnd::Paragraph)))
        .then_some(())
        .and(events.next().is_none().then_some((target, shown)))
}

/// `link` as written in `context`: in a table its `|` is written `\|`, or it would cut the cell.
fn for_context(link: &str, context: LinkContext) -> String {
    match context {
        LinkContext::Prose => link.to_owned(),
        LinkContext::Table => link.replace('|', "\\|"),
    }
}

/// Offer the same heading words and block ids that the reader can jump to.
pub(crate) fn anchors(body: &str) -> Vec<String> {
    use splat_content_ui::note_draft::headings::{
        Kind, block_id_start, headings, link_heading_words,
    };
    let outline = headings(body);
    let titles = outline.iter().map(|item| link_heading_words(&item.words));
    let blocks = outline.blocks(0..body.len()).filter_map(|block| {
        let Kind::Words(line) = block.kind else {
            return None;
        };
        Some(line[block_id_start(line)?..].trim_end().to_owned())
    });
    titles
        .chain(blocks)
        .filter(|word| !word.is_empty())
        .collect()
}

/// Add a target to a planned link without mistaking a table bar for part of the path.
pub(crate) fn with_section(
    link: &str,
    heading: &str,
    context: LinkContext,
) -> Result<String, String> {
    use splat::content::links::{Inside, LinkText};
    let invalid = || "Choose a heading or a block in this note.".to_owned();
    let inside = Inside::of(
        link.strip_prefix("[[")
            .and_then(|s| s.strip_suffix("]]"))
            .ok_or_else(invalid)?,
    );
    let name = LinkText::of(inside.target).name;
    let heading = heading.trim();
    if heading.is_empty() || heading.contains(['[', ']', '|', '\n', '\r']) {
        return Err(invalid());
    }
    let target = format!("{name}#{heading}");
    let prose = match inside.label {
        Some(label) => format!("[[{target}|{label}]]"),
        None => format!("[[{target}]]"),
    };
    parsed(&prose)
        .filter(|(to, _)| to == &target)
        .ok_or_else(invalid)?;
    Ok(for_context(&prose, context))
}

/// Whether a link's target leads to the note at `at`, its file and no other, by the rule every
/// link host follows (`ContentIndex::note_link`, the card's and the press's `Destination`).
fn leads_to(index: &ContentIndex, target: &str, at: usize, section: Option<&str>) -> bool {
    let entry = &index.items[at].entry;
    matches!(
        index.note_link(target, None),
        Destination::Object { id, path, heading }
            if id == entry.id && path == entry.path && heading.as_deref() == section
    )
}

/// The link to the item at `at`, showing `shown` (else as `ContentIndex::link_to` shows it), as
/// written in `context`. Read back as the Reader reads it, the link names that item with those
/// words; when its name or path cannot (two files one name can make sure of, `]]` in a file
/// name), the link names the item's id. It is a vault link when the item is a file of the
/// campaign named by its name or path; a book's entry or a link by id only Splat reads. The one
/// writer of a link to an item, for every caller (the picker, Copy link, a drop): a link that
/// does not read back to that file, by the Reader's own resolver, is refused with why (two files
/// claim the id, and no name or path tells this one apart).
pub(crate) fn written_link(
    index: &ContentIndex,
    at: usize,
    shown: Option<&str>,
    context: LinkContext,
) -> Result<NoteLink, String> {
    let (note, heading) = index.target_of(at);
    write_target(index, note, heading.as_deref(), shown, context)
}

/// A drag or Copy link rechecks the file and heading against the current index.
pub(crate) fn written_entry_link(
    index: &ContentIndex,
    file: &crate::lookup::EntryFile,
    shown: Option<&str>,
    context: LinkContext,
) -> Result<NoteLink, String> {
    let at = index.at_entry_file(file)?;
    write_target(
        index,
        index.entry_of(at),
        file.heading.as_deref(),
        shown,
        context,
    )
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
    let inner = base
        .strip_prefix("[[")
        .and_then(|link| link.strip_suffix("]]"))
        .unwrap_or(&base);
    let (target, given) = inner.split_once('|').unwrap_or((inner, inner));
    let shown = shown.unwrap_or(given);
    let link = if shown == target {
        format!("[[{target}]]")
    } else {
        format!("[[{target}|{shown}]]")
    };
    let section = heading
        .map(splat_content_ui::note_draft::headings::link_heading_words)
        .filter(|words| !words.is_empty());
    let reads = |link: &str| {
        parsed(link).is_some_and(|(found, words)| {
            words == shown && leads_to(index, &found, note, section.as_deref())
        })
    };
    let reads_back = reads(&link);
    let by_id = target
        .split('#')
        .next()
        .is_some_and(|name| name.parse::<uuid::Uuid>().is_ok());
    match (reads_back, item.is_campaign_note() && !by_id) {
        (true, true) => Ok(NoteLink::Vault(for_context(&link, context))),
        (true, false) => Ok(NoteLink::SplatOnly(for_context(&link, context))),
        (false, _) => {
            let suffix = section
                .as_ref()
                .map_or_else(String::new, |words| format!("#{words}"));
            let by_id = format!("[[{}{suffix}|{shown}]]", item.entry.id);
            if reads(&by_id) {
                Ok(NoteLink::SplatOnly(for_context(&by_id, context)))
            } else {
                Err(format!(
                    "Two files claim the id of {}, and no link can name this one alone. Repair \
                     one of them first.",
                    item.entry.path
                ))
            }
        }
    }
}

impl CampaignLinks {
    fn index(&self) -> Option<Arc<ContentIndex>> {
        self.index.upgrade()
    }

    fn events(&self) -> Option<Arc<EventNames>> {
        self.events.upgrade()
    }

    fn in_root<T>(
        &self,
        cx: &mut App,
        act: impl FnOnce(&mut SplatRoot) -> Result<T, String>,
    ) -> Result<T, String> {
        self.root
            .update(cx, |root, cx| {
                let done = act(root);
                cx.notify();
                done
            })
            .unwrap_or_else(|_| Err("Open a campaign first.".to_owned()))
    }
}

impl kit::LinkSource for CampaignLinks {
    fn link_text<'a>(&self, target: &'a str) -> splat::content::links::LinkText<'a> {
        use splat::content::links::{LinkText, leads_to};
        let parsed = LinkText::of(target);
        if parsed.heading.is_some()
            && let Some(index) = self.index()
        {
            return leads_to(&*index, target).1;
        }
        parsed
    }

    fn sections(&self, name: &str) -> Option<(NoteKey, Vec<String>)> {
        let index = self.index()?;
        let Destination::Object { id, path, .. } = index.note_link(name, self.from.as_ref()) else {
            return None;
        };
        let item = &index.items[index.at_file(id, &path)?];
        Some((
            NoteKey::File {
                id,
                path: path.into(),
            },
            anchors(&item.entry.body),
        ))
    }

    fn has_section(&self, key: &NoteKey, heading: &str) -> bool {
        use splat_content_ui::note_draft::headings::LinkHeading;
        let NoteKey::File { id, path } = key else {
            return false;
        };
        let Some(index) = self.index() else {
            return false;
        };
        let Some(at) = index.at_file(*id, path) else {
            return false;
        };
        let wanted = LinkHeading::of_link(heading);
        anchors(&index.items[at].entry.body)
            .iter()
            .any(|name| LinkHeading::of_link(name) == wanted)
    }

    fn section_link(
        &self,
        key: &NoteKey,
        heading: &str,
        shown: Option<&str>,
        context: LinkContext,
    ) -> Result<String, String> {
        let invalid = || "Choose a note with that heading or block.".to_owned();
        let NoteKey::File { id, path } = key else {
            return Err(invalid());
        };
        let index = self.index().ok_or_else(invalid)?;
        let at = index.entry_of(index.at_file(*id, path).ok_or_else(invalid)?);
        let base = written_link(&index, at, shown, LinkContext::Prose)?;
        let prose = with_section(base.text(), heading, LinkContext::Prose)?;
        let (to, _) = parsed(&prose).ok_or_else(invalid)?;
        if !leads_to(&index, &to, at, Some(heading)) {
            return Err(invalid());
        }
        Ok(for_context(&prose, context))
    }

    fn check_host(&self, base: BodyRevision, link: &str, cx: &App) -> Result<(), UnmakeError> {
        let entity = self
            .root
            .upgrade()
            .ok_or_else(|| UnmakeError::Ended("The campaign closed.".into()))?;
        let root = entity.read(cx);
        match &self.owner {
            Some((Host::Encounter(id), _)) => root.app.encounters.check_note_link(*id, base, link),
            Some((Host::Event(id), _)) => {
                crate::gui::pages::timeline::notes::check_host(root, id, base)
            }
            Some((Host::Session(_) | Host::Template(_), _)) => {
                root.app.sessions.gv_check_link(base)
            }
            Some((Host::World(id), _)) => {
                let campaign = root
                    .app
                    .campaigns
                    .active_id()
                    .ok_or_else(UnmakeError::host_changed)?;
                root.app.world_notes.texts().check_link(campaign, *id, base)
            }
            None => Err(UnmakeError::Ended("Open a campaign first.".into())),
        }
    }

    fn prepared(&self) -> bool {
        self.events.strong_count() > 0
    }

    fn prepare(&self, cx: &mut App) {
        let _ = self.root.update(cx, |root, cx| {
            if root.app.timeline.event_names_made().is_none() {
                root.app.timeline.event_names();
                cx.notify();
            }
        });
    }

    fn revision(&self) -> u64 {
        self.generation.rotate_left(32) ^ self.serial
    }

    fn loading(&self) -> bool {
        self.index.strong_count() == 0
    }

    fn find(&self, words: &str, best: usize) -> (Vec<usize>, usize) {
        let Some(index) = self.index() else {
            return Default::default();
        };
        let (notes, all_notes) = index.search_best(words, best);
        let (events, all_events) = self
            .events()
            .map_or_else(Default::default, |events| events.find(words, best));
        // Compare the two indexes before limiting the visible rows. On ties,
        // share space between notes and events in their own orders.
        let mut found: Vec<_> = notes
            .into_iter()
            .map(Place::Note)
            .enumerate()
            .chain(events.into_iter().map(Place::Event).enumerate())
            .map(|(row, place)| {
                let at = place.encode();
                (
                    self.completion_rank(at, words).unwrap_or((u8::MAX, false)),
                    row,
                    at,
                )
            })
            .collect();
        found.sort_by_key(|&(tier, row, _)| (tier, row));
        (
            found.into_iter().take(best).map(|(_, _, at)| at).collect(),
            all_notes + all_events,
        )
    }

    fn lower_name(&self, at: usize) -> Option<String> {
        match Place::decode(at) {
            Place::Note(at) => Some(self.index()?.items.get(at)?.entry.name.to_lowercase()),
            Place::Event(at) => Some(self.events()?.event(at)?.name.to_lowercase()),
        }
    }

    fn name_match(&self, at: usize, words: &str) -> Option<(u8, bool)> {
        match Place::decode(at) {
            Place::Note(at) => self.index()?.items.get(at)?.name_match(words),
            Place::Event(_) => splat_content::matching::name_rank(&self.lower_name(at)?, words)
                .map(|tier| (tier, false)),
        }
    }

    fn matched_alias(&self, at: usize, words: &str) -> Option<String> {
        let Place::Note(at) = Place::decode(at) else {
            return None;
        };
        self.index()?
            .items
            .get(at)?
            .matched_alias(words)
            .map(str::to_owned)
    }

    fn completion_rank(&self, at: usize, words: &str) -> Option<(u8, bool)> {
        let (tier, _) = self.name_match(at, words)?;
        let library = match Place::decode(at) {
            Place::Note(at) => !self.index()?.items.get(at)?.is_campaign_note(),
            Place::Event(_) => false,
        };
        Some((tier, tier != 0 && library))
    }

    fn note_type(&self, at: usize) -> Option<String> {
        let Place::Note(at) = Place::decode(at) else {
            return None;
        };
        let index = self.index()?;
        let item = index.items.get(at)?;
        item.is_campaign_note().then(|| {
            if item.entry.kind == "world" {
                crate::world::type_label(&crate::world::world_type(&item.entry))
            } else {
                item.subtitle.clone()
            }
        })
    }

    fn row(&self, at: usize) -> Option<kit::PickerRow<NoteKey>> {
        match Place::decode(at) {
            Place::Note(at) => note_row(&*self.index()?, at),
            Place::Event(at) => event_row(&*self.events()?, at),
        }
    }

    fn place(&self, key: &NoteKey) -> Option<usize> {
        let place = match key {
            NoteKey::File { id, path } => Place::Note(self.index()?.at_file(*id, path)?),
            NoteKey::Event { id } => Place::Event(self.events()?.place(id)?),
        };
        Some(place.encode())
    }

    fn link(
        &self,
        key: &NoteKey,
        shown: Option<&str>,
        context: LinkContext,
    ) -> Result<NoteLink, String> {
        let gone = || "That note is gone from the campaign.".to_owned();
        let index = self.index().ok_or_else(gone)?;
        match key {
            NoteKey::File { id, path } => {
                let at = index.at_file(*id, path).ok_or_else(gone)?;
                written_link(&index, at, shown, context)
            }
            NoteKey::Event { id } => self
                .events()
                .and_then(|events| event_link(&index, &events, events.place(id)?, shown, context))
                .ok_or_else(gone),
        }
    }

    fn entry_link(
        &self,
        entry: &crate::lookup::EntryFile,
        shown: Option<&str>,
        context: LinkContext,
    ) -> Result<NoteLink, String> {
        let index = self
            .index()
            .ok_or_else(|| "The campaign’s notes are still loading.".to_owned())?;
        written_entry_link(&index, entry, shown, context)
    }

    fn plan(&self, made: Made, context: LinkContext, cx: &mut App) -> Result<NewNote, String> {
        self.in_root(cx, |root| plan(root, made, context))
    }

    fn make(&self, new: &NewNote, cx: &mut App) -> Result<kit::MadeFile, String> {
        let (made, campaign) = self.in_root(cx, |root| {
            let made = make(root, new, self.owner.as_ref().map(|(host, _)| host))?;
            let campaign = root.app.campaigns.active_campaign();
            Ok((made, campaign))
        })?;
        let Some(campaign) = campaign else {
            return Err("Open a campaign first.".to_owned());
        };
        let root = self.root.clone();
        Ok(kit::MadeFile {
            name: made.name.clone(),
            kind: kit::MadeKind::Note,
            unmake: Rc::new(move |cx| {
                // World or Lookup can have edits that the file check cannot see yet.
                let entity = root
                    .upgrade()
                    .ok_or_else(|| UnmakeError::Ended("The campaign closed.".into()))?;
                let app = &entity.read(cx).app;
                if app
                    .lookup
                    .index()
                    .is_some_and(|index| index.duplicate_world.contains_key(&made.relative))
                {
                    return Err(UnmakeError::Retry(format!(
                        "Another note has the same ID as {}. Resolve the duplicate before you undo this addition.",
                        made.relative
                    )));
                }
                if app.world_note_unsaved(made.id) {
                    return Err(UnmakeError::Retry(format!(
                        "“{}” has unsaved changes, so it stays.",
                        made.name
                    )));
                }
                let warning = crate::world::unmake(&campaign, &made, app.world_notes.texts())?;
                entity.update(cx, |root, cx| {
                    root.app
                        .lookup
                        .files_written(crate::lookup::Changed::note(campaign.id, &made.relative));
                    root.app.lookup.files_changed = true;
                    cx.notify();
                });
                Ok(warning)
            }),
        })
    }

    fn attach(
        &self,
        note: &std::path::Path,
        image: kit::NewImage,
        cx: &mut App,
    ) -> Result<kit::Attached, String> {
        let (campaign, id) = self.in_root(cx, |root| {
            root.app
                .campaigns
                .active_campaign()
                .map(|campaign| (campaign.path.clone(), campaign.id))
                .ok_or_else(|| "Open a campaign first.".to_owned())
        })?;
        // A World note's path is its path in the campaign; a session note's may be a whole path
        // (a sessions folder outside the campaign): joining keeps a whole path as it is.
        let note = campaign.join(note);
        let (made, folder) = match attach(&campaign, &note, image)? {
            Attach::Embed(embed) => return Ok(kit::Attached { embed, made: None }),
            Attach::Saved(made, folder) => (made, folder),
        };
        // The index takes the one image in (`ContentIndex::follow_image`), so the embed finds it
        // at once; its Undo takes it out the same way.
        let inside = made
            .path
            .strip_prefix(&campaign)
            .map(|inside| inside.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        let followed = crate::lookup::Changed::note(id, &inside);
        let _ = self.in_root(cx, |root| {
            root.app.lookup.files_written(followed.clone());
            Ok(())
        });
        let root = self.root.clone();
        Ok(kit::Attached {
            embed: made.embed.clone(),
            made: Some(kit::MadeFile {
                name: made.name.clone(),
                kind: kit::MadeKind::Image {
                    folder,
                    path: made.path.clone(),
                },
                unmake: Rc::new(move |cx| {
                    let warning = crate::world::attach::unmake(&made)?;
                    let _ = root.update(cx, |root, cx| {
                        root.app.lookup.files_written(followed.clone());
                        cx.notify();
                    });
                    Ok(warning)
                }),
            }),
        })
    }

    fn resume_name(&self, snapshot: &Snapshot, open: &mut dyn FnMut(NamePlace) -> bool) {
        let Some((host, drafts)) = &self.owner else {
            return;
        };
        let mut request = drafts.request.borrow_mut();
        let Some(NameRequest(key, _)) = request.as_ref() else {
            return;
        };
        let (owner, kind, task) = key;
        if owner != host || !drafts.names.borrow().contains_key(key) {
            return;
        }
        let place = if task.is_empty() || task.starts_with('/') {
            kind.definition()
                .map(|def| NamePlace::Command(def, task.clone()))
        } else if *kind == WorldType::STORYLINE {
            crate::sessions::StoryTask::saved(&snapshot.headings(), task).map(NamePlace::Storyline)
        } else {
            None
        };
        if place.is_some_and(open) {
            *request = None;
        }
    }

    fn entry_name(&self, kind: WorldType, task: &str) -> Option<EntryName> {
        let (host, drafts) = self.owner.as_ref()?;
        drafts
            .names
            .borrow()
            .get(&(host.clone(), kind, task.to_owned()))
            .cloned()
    }

    fn set_entry_name(&self, kind: WorldType, task: &str, words: &str, place: Option<Uuid>) {
        let Some((host, drafts)) = &self.owner else {
            return;
        };
        let key = (host.clone(), kind, task.to_owned());
        let mut names = drafts.names.borrow_mut();
        if words.is_empty() {
            names.remove(&key);
        } else {
            names.insert(
                key,
                EntryName {
                    words: words.to_owned(),
                    place,
                },
            );
        }
    }

    fn held_npc(&self) -> Option<NpcCard> {
        let (host, drafts) = self.owner.as_ref()?;
        match drafts.cards.borrow().get(host)? {
            Card::Held(card) => Some(card.clone()),
            Card::Discarded(..) => None,
        }
    }

    fn discarded_npc(&self) -> Option<(Uuid, Rc<Generated>)> {
        let (host, drafts) = self.owner.as_ref()?;
        match drafts.cards.borrow().get(host)? {
            Card::Held(_) => None,
            Card::Discarded(id, card) => Some((*id, card.clone())),
        }
    }

    fn npc_action(&self, action: NpcAction) -> Option<NpcCard> {
        let (host, drafts) = self.owner.as_ref()?;
        drafts.npc_action(host, action)
    }

    fn custom_types(&self) -> crate::matching::choices::ChoiceList<WorldType> {
        self.index()
            .map(|index| index.world_lists().custom_types.clone())
            .unwrap_or_default()
    }

    fn proposed_place(&self, repair: bool, cx: &App) -> Option<Uuid> {
        let (Host::World(id), _) = self.owner.as_ref()? else {
            return None;
        };
        let index = self.index()?;
        let place = if self.world_directory && !repair {
            self.root
                .upgrade()?
                .read(cx)
                .app
                .world_page
                .place_for_new(&index, Some(*id))
        } else {
            crate::world::SuggestedPlace::of(&index, *id)
        };
        place?.id(&index)
    }

    fn place_picker(
        &self,
        id: gpui::ElementId,
        place: Rc<std::cell::Cell<Option<Uuid>>>,
        entry: Option<(WorldType, String)>,
        cx: &mut App,
    ) -> Option<gpui::AnyElement> {
        let index = self.index()?;
        let saved = entry.and_then(|(kind, task)| {
            let (host, drafts) = self.owner.as_ref()?;
            Some((drafts.names.clone(), (host.clone(), kind, task)))
        });
        self.root
            .update(cx, |_, cx| {
                kit::world_type::place(
                    id,
                    kit::world_type::Place::Id(place.get()),
                    &index,
                    super::pages::world::reader::place_choices(Uuid::nil()),
                    cx,
                    move |_, picked| {
                        place.set(picked);
                        if let Some((names, key)) = &saved
                            && let Some(entry) = names.borrow_mut().get_mut(key)
                        {
                            entry.place = picked;
                        }
                    },
                )
            })
            .ok()
    }

    fn destination(&self, name: &str, kind: &WorldType) -> Result<String, String> {
        let index = self
            .index()
            .ok_or("The campaign’s notes are still loading.")?;
        let mut path = crate::world::new_entry_path(Some(&index), name, kind);
        if let Some(problem) = crate::world::entry_path_problem(&index, &path) {
            return Err(problem);
        }
        if let Some(template) = crate::world::template_hint(&index, kind) {
            path.push_str(&format!(" · {template}"));
        }
        Ok(path)
    }

    fn npc_destination(&self, name: &str) -> Result<String, String> {
        crate::world::npc_destination(self.index().as_deref(), name)
    }

    fn npc_tables(&self) -> Result<splat_content_ui::npc_generator::Tables, String> {
        self.index()
            .map(|index| index.npc_tables())
            .ok_or_else(|| "The campaign’s notes are still loading.".to_owned())
    }
}

/// The campaign's notes for a `kit::Picker` (the plan's Scene field): the same search, rows and
/// links as every note editor's link picker.
pub(crate) struct Notes;

impl kit::PickerSource<SplatRoot> for Notes {
    type Key = NoteKey;
    type Matches = Vec<usize>;
    type Revision = u64;

    fn revision(&self, root: &SplatRoot) -> u64 {
        root.app
            .lookup
            .index()
            .map_or(0, |index| index.generation())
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
        if found
            .first()
            .is_none_or(|&at| index.items[at].name_match(words).is_none())
        {
            return Some(found.len());
        }
        index.unique_first(found, words).then_some(0)
    }

    fn rows(
        &self,
        root: &SplatRoot,
        found: &Vec<usize>,
        range: std::ops::Range<usize>,
    ) -> Vec<kit::PickerRow<NoteKey>> {
        let Some(index) = root.app.lookup.index() else {
            return Vec::new();
        };
        found[range.start.min(found.len())..range.end.min(found.len())]
            .iter()
            .filter_map(|&at| note_row(&index, at))
            .collect()
    }

    fn position(&self, root: &SplatRoot, found: &Vec<usize>, key: &NoteKey) -> Option<usize> {
        let NoteKey::File { id, path } = key else {
            return None;
        };
        let at = root.app.lookup.index()?.at_file(*id, path)?;
        found.iter().position(|&other| other == at)
    }
}

/// The link a pick of `Notes` writes: the chosen note's, or a new note's for `Create`; or why
/// there is none, in the DM's words.
pub(crate) fn picked(root: &mut SplatRoot, pick: kit::Pick<NoteKey>) -> Result<String, String> {
    match pick {
        kit::Pick::Row(key) => root
            .app
            .lookup
            .index()
            .and_then(|index| {
                let NoteKey::File { id, path } = &key else {
                    return None;
                };
                let at = index.at_file(*id, path)?;
                Some(written_link(&index, at, None, LinkContext::Prose))
            })
            .unwrap_or_else(|| Err("That note is gone from the campaign.".to_owned()))
            .map(|link| link.text().to_owned()),
        kit::Pick::Create(name) => {
            let new = plan(root, Made::Note { name, shown: None }, LinkContext::Prose)?;
            // The Scene field's Create has no Undo of its own yet.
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
    use kit::LinkSource as _;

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
        assert!(shell.has_target("Drafts saved locally"), "count both NPCs");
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
        assert_eq!(outside(&mut shell, move |cx| (mere.unmake)(cx)), Ok(None));
        assert!(found("Quiet Mere.md").is_none(), "its Undo removed it");
        let pool = make(&mut shell, "Still Pool");
        let file = found("Still Pool.md").expect("Create made the file");
        let changed = format!("{}More words.\n", std::fs::read_to_string(&file).unwrap());
        std::fs::write(&file, &changed).unwrap();
        let refused = outside(&mut shell, move |cx| (pool.unmake)(cx));
        assert!(
            refused
                .as_ref()
                .is_err_and(|error| matches!(error, UnmakeError::Ended(reason) if reason.contains("“Still Pool” changed or moved"))),
            "a file changed since its make refuses its Undo: {refused:?}"
        );
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            changed,
            "the changed file stays as it is"
        );
    }
}
