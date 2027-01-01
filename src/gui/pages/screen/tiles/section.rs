//! The section tile: the words under one heading of this session's note or a note of the
//! campaign, as one more view of that note's one draft.
use super::super::settings::{self, SettingsKind, Value, on_draft};
use super::super::tile::{self, Body, Room, View};
use super::super::{lookup_for_link, tabs};
use crate::gui::pages::sessions::{self, planner};
use crate::gui::pages::world::reader::{text_edited, text_stepped};
use crate::gui::theme::Type;
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::lookup::NoteFile;
use crate::lookup::card::Destination;
use crate::screen::{Kind, Section, TabKey, Target, Tile, TileKey};
use crate::sessions::page::{NOTE_WAITS, play::OnScreen};
use crate::sessions::{HeadingKey, Headings};
use crate::world::texts::{Place, TextState};
use gpui::{AnyElement, Context, ParentElement, SharedString, Window, div, prelude::*};
use splat_content_ui::note_editor::history::{BodyRevision, Edit, Snapshot};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoteDraft {
    Session(Uuid),
    World { campaign: Uuid, id: Uuid },
}

impl NoteDraft {
    fn open(self, root: &SplatRoot) -> bool {
        !matches!(self, Self::Session(id) if root.app.sessions.gv_selected() != Some(id))
    }

    fn words(self, root: &SplatRoot) -> Option<Snapshot> {
        match self {
            _ if !self.open(root) => None,
            Self::Session(_) => root.app.sessions.gv_note_snapshot(),
            Self::World { campaign, id } => root.app.world_notes.snapshot(campaign, id),
        }
    }

    fn edited(
        self,
        root: &mut SplatRoot,
        base: BodyRevision,
        edit: Edit,
        cx: &mut Context<SplatRoot>,
    ) -> Option<kit::EditAnswer> {
        match self {
            _ if !self.open(root) => None,
            Self::Session(_) => sessions::note_edited(root, edit, base, cx),
            Self::World { campaign, id } => {
                text_edited(root, campaign, id, Place::World, base, edit, cx)
            }
        }
    }

    fn stepped(
        self,
        root: &mut SplatRoot,
        back: bool,
        cx: &mut Context<SplatRoot>,
    ) -> Option<Snapshot> {
        match self {
            _ if !self.open(root) => None,
            Self::Session(_) => sessions::note_stepped(root, back, cx),
            Self::World { campaign, id } => {
                text_stepped(root, campaign, id, Place::World, back, cx)
            }
        }
    }

    fn own(self, root: &mut SplatRoot, words: String, caret: usize) {
        let texts = &root.app.world_notes;
        match self {
            _ if !self.open(root) => {}
            Self::Session(_) => root.app.sessions.gv_note_own(words, caret),
            Self::World { campaign, id } => texts.own(campaign, id, Place::World, words, caret),
        }
    }

    fn save(self, root: &mut SplatRoot) {
        match self {
            _ if !self.open(root) => {}
            Self::Session(_) => root.app.sessions.gv_save_note(),
            Self::World { campaign, id } => root.app.world_notes.save_now(campaign, id),
        }
    }
}

/// A reader follows the exact file: a sync copy can share its id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum NoteId {
    Draft(NoteDraft),
    Read(NoteFile),
}

#[derive(PartialEq)]
pub(super) enum Reading {
    Pin(NoteId, String),
    /// Two live headings can share one name, so the scene keeps its place in the outline.
    Live(planner::Scene),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Revision {
    Draft(BodyRevision),
    Read(u64),
}

type Of = (NoteId, Revision, String);

#[derive(Default)]
pub(crate) struct Kept {
    editor: Option<((NoteDraft, String), kit::NoteHandle)>,
    /// Where the keyboard was before Ctrl+J put it in this editor.
    back: Option<Back>,
    found: Option<(Of, Found, SharedString)>,
    copied: Option<kit::Copied<BodyRevision>>,
    scroll: Option<Reading>,
}

/// A tile whose editor holds a composition of the input method. Its session stays the played one
/// until the composition ends, so the letters land where the DM composed them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Composing {
    key: TabKey,
    draft: NoteDraft,
}

impl Composing {
    pub(crate) fn session(&self) -> Option<Uuid> {
        match self.draft {
            NoteDraft::Session(session) => Some(session),
            NoteDraft::World { .. } => None,
        }
    }
}

pub(crate) fn poll_editor(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut gpui::App,
) -> Option<Composing> {
    let tabs = &mut root.pages.screen.loaded.as_mut()?.tabs;
    for Kept { editor, back, .. } in tabs.values_mut().map(|tab| &mut tab.kind.section) {
        let stays = |(_, editor): &(_, kit::NoteHandle)| editor.focused(window, cx);
        back.take_if(|_| !editor.as_ref().is_some_and(stays));
    }
    let (key, (draft, _), handle) = tabs.iter().find_map(|(key, state)| {
        let (of, handle) = state.kind.section.editor.as_ref()?;
        handle.focused(window, cx).then_some((key, of, handle))
    })?;
    handle.composing(window, cx).then(|| Composing {
        key: key.clone(),
        draft: *draft,
    })
}

/// What had the keyboard before Ctrl+J. In another tab of the same tile, `focus` is the tile, and
/// the control has the keyboard again when its tab draws it.
struct Back {
    focus: gpui::FocusHandle,
    tab: Option<(TabKey, Option<kit::pane_step::Origin>)>,
}

fn kept_editor<'a>(
    root: &'a SplatRoot,
    key: &TabKey,
) -> Option<&'a ((NoteDraft, String), kit::NoteHandle)> {
    root.pages.screen.tab_if(key)?.kind.section.editor.as_ref()
}

pub(crate) fn composing_in(
    root: &SplatRoot,
    key: &TabKey,
    window: &mut Window,
    cx: &mut gpui::App,
) -> bool {
    kept_editor(root, key).is_some_and(|(_, editor)| editor.composing(window, cx))
}

#[cfg(test)]
pub(crate) fn editor_of(
    root: &mut SplatRoot,
    key: &TabKey,
    section: &Section,
) -> Option<kit::NoteHandle> {
    let draft = source(root, &section.target, None).ok()?.draft()?;
    let (of, handle) = kept_editor(root, key)?;
    (*of == (draft, section.heading.clone())).then(|| handle.clone())
}

struct Source {
    note: NoteId,
    /// Why the tile does not write in the note.
    read_only: Option<&'static str>,
    name: Option<String>,
    words: Words,
    notice: Option<(kit::Tone, String)>,
    conflict: Option<Stop>,
}

enum Words {
    Live(Snapshot),
    Indexed(Arc<crate::lookup::ContentIndex>, usize),
}

impl Source {
    fn of(draft: NoteDraft, name: Option<String>, words: Snapshot) -> Self {
        Self {
            note: NoteId::Draft(draft),
            read_only: None,
            name,
            words: Words::Live(words),
            notice: None,
            conflict: None,
        }
    }

    fn draft(&self) -> Option<NoteDraft> {
        match self.note {
            NoteId::Draft(draft) if self.read_only.is_none() => Some(draft),
            _ => None,
        }
    }

    fn session(&self) -> Option<Uuid> {
        match self.note {
            NoteId::Draft(NoteDraft::Session(session)) => Some(session),
            _ => None,
        }
    }

    fn revision(&self) -> Revision {
        match &self.words {
            Words::Live(snapshot) => Revision::Draft(snapshot.revision),
            Words::Indexed(index, _) => Revision::Read(index.generation()),
        }
    }

    fn with_headings<T>(&self, read: impl FnOnce(&Headings<'_>) -> T) -> T {
        match &self.words {
            Words::Live(snapshot) => read(&snapshot.headings()),
            Words::Indexed(index, at) => {
                read(&crate::sessions::headings(&index.items[*at].entry.body))
            }
        }
    }

    fn text(&self) -> SharedString {
        match &self.words {
            Words::Live(snapshot) => Arc::clone(&snapshot.words).into(),
            Words::Indexed(index, at) => index.items[*at].entry.body.to_string().into(),
        }
    }
}

#[derive(Clone, PartialEq)]
enum Stop {
    NoSession(&'static str),
    NoNote,
    NotOpened(String, std::path::PathBuf),
    WorldConflict(NoteFile, String),
    NoFile(String),
    Unreadable(String),
}

impl Stop {
    fn words(&self) -> String {
        match self {
            Self::NoSession(words) => (*words).to_owned(),
            Self::NoNote => planner::NO_NOTE.to_owned(),
            Self::NotOpened(label, _) => format!("“{label}” could not be opened."),
            Self::WorldConflict(_, name) => format!("“{name}” changed on disk."),
            Self::NoFile(path) => format!("No note at “{path}”."),
            Self::Unreadable(error) => error.clone(),
        }
    }
}

fn writing(
    root: &SplatRoot,
    key: &TabKey,
    section: &Section,
    window: &Window,
    cx: &gpui::App,
) -> Option<NoteDraft> {
    let ((draft, heading), handle) = kept_editor(root, key)?;
    (heading == &section.heading && handle.focused(window, cx)).then_some(*draft)
}

pub(in super::super) const PLAY_FIRST: &str = "Play this session to write here.";
pub(in super::super) const PLAY_TASKS: &str = "Play this session to change tasks.";
const TASKS_WAIT: &str = "Choose what to keep in Session before changing tasks.";
/// Why Ctrl+J opened the Notes panel beside a grid with a log.
const LOG_WAITS: &str = "The What happened tile takes words only in play, so Notes opened.";
const LOOKUP_ONLY: &str = "This section is read-only. Open the note in Lookup.";

/// The Current section reads without opening the note. Opening it would change Prep's
/// selection and end its Undo.
pub(super) enum Access {
    Read,
    Edit,
}

pub(super) fn session_here(
    root: &mut SplatRoot,
    access: Access,
) -> Option<(Uuid, Option<&'static str>)> {
    let arranging = root.pages.screen.arranging;
    let sessions = &mut root.app.sessions;
    Some(match sessions.on_screen() {
        OnScreen::Nothing => return None,
        OnScreen::Next(next) => (next, Some(PLAY_FIRST)),
        OnScreen::Playing(playing) if arranging => (playing, None),
        OnScreen::Playing(playing) if matches!(access, Access::Read) => {
            let waits = sessions.gv_selected() != Some(playing) && sessions.gv_locked();
            (playing, waits.then_some(NOTE_WAITS))
        }
        OnScreen::Playing(playing) => match sessions.gv_open_played() {
            // An input method keeps the note that its text began in.
            Some(open) => (open, None),
            None => (playing, Some(NOTE_WAITS)),
        },
    })
}

/// The note of the session on the screen.
fn this_session(root: &mut SplatRoot) -> Result<Source, Stop> {
    let (session, read_only) = session_here(root, Access::Edit)
        .ok_or_else(|| Stop::NoSession(planner::no_session(root)))?;
    let words = root.app.sessions.gv_shown_snapshot(session);
    let words = words.ok_or_else(|| not_opened(root, session))?;
    Ok(Source {
        read_only,
        ..Source::of(NoteDraft::Session(session), None, words)
    })
}

/// The one note source of a target, for the tile and its settings: the open draft of the file,
/// else the index's words. A conflict stops it, but not under the DM's hands (`writing`).
fn source(
    root: &mut SplatRoot,
    target: &Target,
    writing: Option<NoteDraft>,
) -> Result<Source, Stop> {
    let path = match target {
        Target::ThisSession => return this_session(root),
        Target::Note(path) => path,
    };
    let no_file = || Stop::NoFile(path.clone());
    let campaign = root.app.campaigns.active_campaign().ok_or_else(no_file)?;
    let index = root.app.lookup.index();
    let at = index.as_ref().and_then(|index| index.at_path(path));
    // Sessions owns the file of the note open there, also when it could not open it.
    let file = campaign.path.join(path);
    if let Some(session) = root.app.sessions.gv_selected()
        && let Some((note, name)) = root.app.sessions.gv_labeled_note(session)
        && note.path == file
    {
        let words = root.app.sessions.gv_note_snapshot();
        let words = words.ok_or_else(|| not_opened(root, session))?;
        return Ok(Source::of(NoteDraft::Session(session), Some(name), words));
    }
    let (Some(index), Some(at)) = (index, at) else {
        return Err(no_file());
    };
    let item = &index.items[at];
    let name = if item.note_role() == Some(crate::world::Role::Session) {
        index.reader_title(item).to_owned()
    } else {
        item.entry.name.clone()
    };
    let texts = &root.app.world_notes;
    let editable = crate::world::edit::editable(item, &index);
    let file = NoteFile::of(&item.entry);
    let view = if editable {
        let view = texts.view(&campaign, item, Place::World);
        Some(view.map_err(Stop::Unreadable)?)
    } else if crate::world::edit::editable_text(item, &index) {
        texts.held_view(&campaign, &file)
    } else {
        None
    };
    let mut source = Source {
        note: NoteId::Read(file.clone()),
        read_only: (!editable).then_some(LOOKUP_ONLY),
        name: Some(name.clone()),
        words: Words::Indexed(index, at),
        notice: None,
        conflict: None,
    };
    let Some(view) = view else {
        return Ok(source);
    };
    if editable {
        source.note = NoteId::Draft(NoteDraft::World {
            campaign: campaign.id,
            id: file.id(),
        });
    }
    let held = writing.is_some() && writing == source.draft();
    match view.state {
        TextState::Conflict { .. } if held => {
            source.conflict = Some(Stop::WorldConflict(file, name));
        }
        TextState::Conflict { .. } => return Err(Stop::WorldConflict(file, name)),
        TextState::Missing => return Err(Stop::NoFile(file.path().to_owned())),
        TextState::Failed(reason) => {
            let place = if editable {
                "the note"
            } else {
                "World or Lookup"
            };
            let words = format!("{reason} Retry with Ctrl+S in {place}.");
            source.notice = Some((kit::Tone::Error, words));
        }
        TextState::Writing => {
            let read_only = view.read_only.filter(|_| editable);
            source.notice =
                read_only.map(|why| (kit::Tone::Warning, why.draft_warning().to_owned()));
        }
    }
    source.words = Words::Live(view.snapshot);
    Ok(source)
}

fn not_opened(root: &mut SplatRoot, session: Uuid) -> Stop {
    let note = root.app.sessions.gv_labeled_note(session);
    note.map_or(Stop::NoNote, |(note, label)| {
        Stop::NotOpened(label, note.path.clone())
    })
}

#[derive(Clone, Debug, PartialEq)]
enum Found {
    Repeated,
    /// `add`: the note's own reading would find the heading at its end.
    Missing {
        add: bool,
    },
    Empty {
        at: usize,
        line: bool,
    },
    Words(Range<usize>),
}

pub(super) fn nothing_yet(heading: &str) -> String {
    format!("Nothing under “{heading}” yet.")
}

const REPEATED: &str = "This heading occurs more than once. Rename it or choose another.";
const GONE: &str = "This heading is gone. Choose another section.";

fn unique_section(
    headings: &Headings<'_>,
    heading: &str,
) -> Result<Option<crate::sessions::Section>, &'static str> {
    let mut matches = headings.sections(heading);
    let first = matches.next();
    match matches.next() {
        Some(_) => Err(REPEATED),
        None => Ok(first),
    }
}

fn find(headings: &Headings<'_>, heading: &str) -> Found {
    let words = headings.body();
    let range = match unique_section(headings, heading) {
        Err(_) => return Found::Repeated,
        Ok(None) => {
            let add = with_heading(words, heading).is_some();
            return Found::Missing { add };
        }
        Ok(Some(found)) => found.words,
    };
    if words[range.clone()].trim().is_empty() {
        // The caret can stand on a blank line, or on the empty last line of the note.
        let line = !range.is_empty() || (range.start == words.len() && words.ends_with('\n'));
        return Found::Empty {
            at: range.start,
            line,
        };
    }
    Found::Words(shown(words, range))
}

/// `words` with the heading at their end, and the caret under it, if the note's own reading then
/// finds it there (not in an open code block).
fn with_heading(words: &str, heading: &str) -> Option<(String, usize)> {
    let before = match words {
        "" => "",
        _ if words.ends_with("\n\n") => "",
        _ if words.ends_with('\n') => "\n",
        _ => "\n\n",
    };
    let added = format!("{words}{before}## {}\n", heading.trim());
    let caret = added.len();
    unique_section(&crate::sessions::headings(&added), heading)
        .ok()?
        .filter(|found| found.words.start == caret)
        .map(|_| (added, caret))
}

fn window_of(heading: String) -> splat_note_editor::PartRule {
    splat_note_editor::PartRule::Bounded(Rc::new(move |words: &str| {
        let found = unique_section(&crate::sessions::headings(words), &heading);
        found
            .ok()
            .flatten()
            .map_or(words.len()..words.len(), |section| {
                shown(words, section.words)
            })
    }))
}

fn shown(words: &str, section: Range<usize>) -> Range<usize> {
    let text = &words[section.clone()];
    let start = section.start + text.len() - text.trim_start_matches('\n').len();
    if start < section.end {
        start..section.end
    } else {
        section
    }
}

fn found(
    root: &mut SplatRoot,
    key: &TabKey,
    heading: &str,
    source: &Source,
    cx: &mut gpui::App,
) -> (Found, SharedString) {
    let of = (source.note.clone(), source.revision(), heading.to_owned());
    let kept = &mut root.pages.screen.tab(key, cx).kind.section.found;
    if kept.as_ref().is_none_or(|(now, ..)| *now != of) {
        let found = source.with_headings(|headings| find(headings, heading));
        *kept = Some((of, found, source.text()));
    }
    let (_, found, text) = kept.as_ref().expect("read above");
    (found.clone(), text.clone())
}

fn draft_found(
    root: &mut SplatRoot,
    key: &TabKey,
    section: &Section,
    cx: &mut gpui::App,
) -> Option<(NoteDraft, Snapshot, Found)> {
    let source = source(root, &section.target, None).ok()?;
    let draft = source.draft()?;
    let (found, _) = found(root, key, &section.heading, &source, cx);
    let Words::Live(snapshot) = source.words else {
        return None;
    };
    Some((draft, snapshot, found))
}

fn scroll_for(room: &mut Room, now: Reading) -> gpui::ScrollHandle {
    let state = room.state();
    if state.kind.section.scroll.as_ref() != Some(&now) {
        state.body.set_offset(gpui::Point::default());
        state.kind.section.scroll = Some(now);
    }
    state.body.clone()
}

pub(super) fn reader(
    room: &mut Room,
    reading: Reading,
    text: kit::TileProse,
    body: Range<usize>,
) -> AnyElement {
    let live = matches!(reading, Reading::Live(_));
    let scroll = scroll_for(room, reading);
    let origin = room.key.clone();
    let open = room.on(move |root, to: &Destination, window, cx| {
        let elsewhere = matches!(to, Destination::Timeline(_) | Destination::Canvas(_));
        if live && (elsewhere || matches!(to, Destination::Nothing { .. })) {
            root.app.sessions.gv_open_destination(to);
        } else {
            lookup_for_link(root, &origin, window, cx, |root| {
                root.app.lookup.open_destination(to);
                root.ctx.request_repaint();
            });
        }
    });
    text.find(&room.state().find).section(body, &scroll, open)
}

/// The error says why the note does not change. Words that changed under the press draw again
/// first, and the DM presses again.
pub(super) fn tick_scene(
    root: &mut SplatRoot,
    session: Uuid,
    revision: BodyRevision,
    act: kit::markdown::TaskAct,
    cx: &mut Context<SplatRoot>,
) -> Result<(), &'static str> {
    let seen = root.app.sessions.gv_shown_snapshot(session);
    if let Some((_, Some(why))) = session_here(root, Access::Edit) {
        return Err(task_reason(why));
    }
    let sessions = &root.app.sessions;
    let open = sessions.gv_selected() == Some(session);
    let seen = seen.filter(|seen| open && seen.revision == revision);
    // Opening the note for this edit makes a new revision of the same words.
    let now = sessions.gv_note_snapshot().zip(seen);
    let now = now.filter(|(now, seen)| now.revision == revision || now.words == seen.words);
    let Some((now, _)) = now else {
        return Ok(());
    };
    let edit = Edit::task(act.at, !act.done);
    let answer = NoteDraft::Session(session).edited(root, now.revision, edit, cx);
    if let Some(answer) = answer.filter(|answer| answer.now.revision != now.revision) {
        let sessions = &mut root.app.sessions;
        sessions.ticked_scene(session, act.at, &now, &answer.now);
    }
    Ok(())
}

fn task_reason(why: &'static str) -> &'static str {
    match why {
        PLAY_FIRST => PLAY_TASKS,
        NOTE_WAITS => TASKS_WAIT,
        _ => why,
    }
}

/// A press on a task in a tile that reads: `act` changes the note, or says why it cannot.
pub(super) fn on_task(
    room: &Room,
    prose: kit::TileProse,
    read_only: Option<&'static str>,
    act: impl Fn(
        &mut SplatRoot,
        kit::markdown::TaskAct,
        &mut Context<SplatRoot>,
    ) -> Result<(), &'static str>
    + 'static,
) -> kit::TileProse {
    let press = room.on(move |root, task: &kit::markdown::TaskAct, _, cx| {
        let done = act(root, *task, cx).map_err(str::to_owned);
        super::super::taken(root, done);
    });
    let hint = read_only.map(task_reason);
    prose.on_task_press(hint, move |task, window, cx| press(&task, window, cx))
}

/// Keep the title's controls in place between an edit and a save. In a narrow tile the icon
/// carries the same name and hint as the full status.
pub(super) enum NoteState {
    ReadOnly(&'static str),
    TasksLocked(&'static str),
    Editing(Uuid),
}

impl NoteState {
    pub(super) fn show(self, room: &Room, view: &mut View) {
        use crate::design::SaveWord;
        use kit::WithTooltip as _;
        let width = |word: &str| kit::measure::width(room.window, Type::Small, word);
        let lock = |word: &'static str, why| {
            let ink = theme::colors().document.read_only;
            (
                kit::Status::new(icons::READ_ONLY, word, ink),
                width(word),
                Some(why),
            )
        };
        let (mut status, length, reason) = match self {
            Self::TasksLocked(why) => lock("Tasks locked", task_reason(why)),
            Self::ReadOnly(why) => {
                let word = if why == PLAY_FIRST {
                    "Play to edit"
                } else {
                    "Read-only"
                };
                lock(word, why)
            }
            Self::Editing(id) => {
                if !NoteDraft::Session(id).open(room.root) {
                    return;
                }
                let Some(status) = room.root.app.sessions.gv_note_status() else {
                    return;
                };
                let length = width(SaveWord::Edited.words()).max(width(SaveWord::Saved.words()));
                (
                    kit::Status::of(&status),
                    length.max(width(status.word)),
                    None,
                )
            }
        };
        let word = status.word.clone();
        let icon = kit::status::ICON_WIDTH;
        let mut space = icon + theme::XS + length;
        if room.actions < space + tile::CONTROL * view.actions.len() as f32 {
            space = icon;
            status.word = Default::default();
        }
        let hint = reason.map_or_else(|| word.clone(), SharedString::from);
        let mark = kit::status(&status)
            .id(room.id("note-state"))
            .w(space)
            .flex_none()
            .with_tooltip(hint)
            .when_some(reason, |mark, why| mark.aria_description(why));
        let mark = kit::named_target(mark, gpui::Role::Status, word);
        view.actions.insert(0, mark.into_any_element());
    }
}

pub(super) fn view(room: &mut Room, section: &Section) -> View {
    let active = writing(room.root, &room.key, section, room.window, room.cx);
    let heading = section.heading.clone();
    let source = match source(room.root, &section.target, active) {
        Ok(source) => source,
        Err(stop) => {
            keyboard_to_tile(room);
            return stopped(room, stop);
        }
    };
    let (found, text) = found(room.root, &room.key, &heading, &source, room.cx);
    let (draft, session) = (source.draft(), source.session());
    let of = draft.map(|draft| (draft, heading.clone()));
    let editor = kept_editor(room.root, &room.key)
        .filter(|(now, _)| Some(now) == of.as_ref())
        .map(|(_, handle)| handle.clone());
    // An editor given the keyboard before its first frame is not in the tile's focus tree yet.
    let writes = editor.as_ref().is_some_and(|handle| {
        let focus = room.state().focus.clone();
        handle.focused(room.window, room.cx)
            || focus.contains_focused(room.window, room.cx) && !focus.is_focused(room.window)
    });
    let composes = writes && editor.is_some_and(|handle| handle.composing(room.window, room.cx));
    let editing = of.filter(|_| match found {
        Found::Words(_) => true,
        Found::Empty { .. } => writes,
        Found::Repeated | Found::Missing { .. } => composes,
    });
    let populated = editing.is_some() || matches!(found, Found::Words(_));
    let state = match (source.read_only, &found, &editing) {
        (Some(why), Found::Words(_) | Found::Empty { .. }, _) => Some(NoteState::ReadOnly(why)),
        (_, _, Some((NoteDraft::Session(id), _))) if active == draft => {
            Some(NoteState::Editing(*id))
        }
        _ => None,
    };
    if room.arranging && populated {
        let words = match found {
            Found::Words(range) => range,
            _ => 0..0,
        };
        let prose = kit::TileProse::new(room.id("still"), text, room.prose_size());
        return View::body(Body::Content(prose.still(words, editing.is_some())));
    }
    if editing.is_none() {
        keyboard_to_tile(room);
    }
    let mut view = match (found, editing, source.words) {
        (_, Some(of), Words::Live(snapshot)) => {
            View::body(self::editing(room, of, snapshot, source.name))
        }
        (Found::Words(range), ..) => {
            let mut prose = kit::TileProse::new(room.id("text"), text, room.prose_size());
            let app = &mut room.root.app;
            let named = match (&source.note, &source.name) {
                (NoteId::Read(file), Some(name)) => Some((name.clone(), file.clone())),
                _ => session.and_then(|session| {
                    let (note, label) = app.sessions.gv_labeled_note(session)?;
                    let file = sessions::note::document(&app.campaigns, &note.path)?;
                    Some((label, file))
                }),
            };
            if let Some((name, file)) = named {
                prose = prose.note(name, file);
            }
            if let Some(why) = source.read_only {
                prose = on_task(room, prose, Some(why), move |_, _, _| Err(why));
            }
            let reading = Reading::Pin(source.note, heading);
            View::body(Body::Content(reader(room, reading, prose, range)))
        }
        (Found::Repeated, ..) => {
            let action = match session {
                Some(_) => open_session(room),
                None => show_file(room, &section.target),
            };
            View::empty(REPEATED, action).warned(REPEATED)
        }
        (Found::Missing { add }, ..) => missing(room, section, draft.map(|_| add), source.name),
        // Arrange takes no words, and its links do nothing.
        (Found::Empty { .. }, ..) if draft.is_some() && !room.arranging => {
            let write = open_link(room, section, "write-here", "Write here");
            let links = kit::wrapping_row().gap_x(theme::L).children(write);
            let links = links.children(add_events(room, section, session));
            // The links take their own clicks.
            let action = Some(links.occlude().into_any_element());
            let words = nothing_yet(&section.heading);
            let nothing = tile::body(Body::Empty { words, action });
            let (key, section) = (room.key.clone(), section.clone());
            let write = room.on(move |root, _: &gpui::ClickEvent, window, cx| {
                open(root, &key, &section, false, window, cx);
            });
            let bare = source.conflict.is_none() && source.notice.is_none();
            let area = div().id(room.id("empty")).w_full().cursor_text();
            let area = area
                .when(bare, |area| area.min_h(room.body_height))
                .child(nothing);
            View::body(Body::Content(area.on_click(write).into_any_element()))
        }
        (Found::Empty { .. }, ..) if draft.is_some() || session.is_some() => {
            View::empty(nothing_yet(&section.heading), None)
        }
        (Found::Empty { .. }, ..) => View::empty(
            format!("Nothing under “{}”. Read-only.", section.heading),
            change_section(room),
        ),
    };
    if room.arranging {
        return view;
    }
    if populated && source.conflict.is_none() {
        let place = (session, source.read_only.is_some());
        view.actions.insert(0, open_note(room, section, place));
    }
    if let Some(state) = state {
        state.show(room, &mut view);
    }
    if let Some(stop) = source.conflict {
        let words = stop.words();
        let review = tile::body(stopped(room, stop).body);
        view = view.under(words, review);
    }
    if let Some((tone, words)) = source.notice {
        let message = kit::Message::new(tone, words.clone()).small();
        view = view.under(words, message);
    }
    view
}

fn missing(room: &Room, section: &Section, add: Option<bool>, name: Option<String>) -> View {
    let place = name.map(|name| format!("“{name}”"));
    let place = place.unwrap_or_else(|| "this session’s note".to_owned());
    let words = format!("No “{}” heading in {place}.", section.heading);
    let first = match add {
        None => return View::empty(words.clone(), change_section(room)).warned(words),
        Some(true) => open_link(room, section, "add-heading", "Add the heading"),
        Some(false) => {
            let words = "Splat cannot add it at the note’s end. Add it in the note by hand.";
            Some(kit::text(Type::Body, theme::colors().muted, words).into_any_element())
        }
    };
    let choose = kit::Link::new(room.id("choose-heading"), "Choose heading…").on_click(
        settings::on_settings(&room.key, SettingsKind::Section, room.cx),
    );
    let choose = (!room.root.app.screen.temporary()).then_some(choose);
    let row = kit::wrapping_row().gap_x(theme::L).children(first);
    View::empty(words.clone(), Some(row.children(choose).into_any_element())).warned(words)
}

/// The events of the session, for its empty What happened.
fn add_events(room: &Room, section: &Section, session: Option<Uuid>) -> Option<AnyElement> {
    let session = session.filter(|_| section.heading == crate::sessions::WHAT_HAPPENED)?;
    let link = room.link("add-events", "Add the events so far", move |root, _, _| {
        let app = &mut root.app;
        let added = app.sessions.add_events(session, &app.timeline);
        super::super::taken(root, added);
    });
    let any = room.root.app.timeline.shape().eventful(session);
    any.then(|| link.into_any_element())
}

fn open_link(
    room: &Room,
    section: &Section,
    part: &str,
    words: &'static str,
) -> Option<AnyElement> {
    let (key, section) = (room.key.clone(), section.clone());
    let link = room.link(part, words, move |root, window, cx| {
        open(root, &key, &section, false, window, cx);
    });
    Some(link.into_any_element())
}

fn open_note(
    room: &Room,
    section: &Section,
    (session, read_only): (Option<Uuid>, bool),
) -> AnyElement {
    let tip = match session {
        Some(_) => "Open the note in Session",
        None if read_only => "Read-only section. Open the note in Lookup.",
        None => "Open the note in Lookup",
    };
    let (from, section) = (room.key.clone(), section.clone());
    let press = room.on(move |root, _, window, cx| {
        let session = source(root, &section.target, None).ok();
        let session = session.and_then(|source| Some((source.session()?, source)));
        if let Some((session, source)) = session {
            let (found, _) = found(root, &from, &section.heading, &source, cx);
            let sessions = &mut root.app.sessions;
            let opened = sessions.gv_go_to_note(session);
            if let (Ok(()), Found::Words(Range { start, .. }) | Found::Empty { at: start, .. }) =
                (opened, found)
            {
                sessions.gv_write_under(start);
            }
            let opened = opened.map_err(str::to_owned);
            if super::super::taken(root, opened).is_some() {
                root.show_page(crate::Page::Sessions, cx);
            }
        } else if let Target::Note(path) = &section.target
            && let Some(index) = root.app.lookup.index()
            && let Some(at) = index.at_path(path)
        {
            let (file, heading) = (NoteFile::of(&index.items[at].entry), &section.heading);
            show_in_lookup(root, &from, &file, Some(heading), window, cx);
        }
    });
    kit::IconButton::new(room.id("open-note"), icons::OPEN_OUT, "Open note")
        .hint(tip)
        .on_click(press)
        .into_any_element()
}

fn show_in_lookup(
    root: &mut SplatRoot,
    from: &TabKey,
    file: &NoteFile,
    heading: Option<&String>,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let to = Destination::Object {
        id: file.id(),
        path: file.path().to_owned(),
        heading: heading.cloned(),
    };
    lookup_for_link(root, from, window, cx, |root| {
        root.app.lookup.open_destination(&to);
    });
}

fn editing(
    room: &mut Room,
    (draft, heading): (NoteDraft, String),
    snapshot: Snapshot,
    name: Option<String>,
) -> Body {
    use crate::gui::links::{Host, note_links};
    let handle = editor(room.root, &room.key, draft, &heading, room.window, room.cx);
    handle.follow(&snapshot, room.window, room.cx);
    let reading = Reading::Pin(NoteId::Draft(draft), heading.clone());
    let scroll = scroll_for(room, reading);
    let app = &mut room.root.app;
    let (host, document, file) = match draft {
        NoteDraft::World { campaign, id } => {
            if handle.focused(room.window, room.cx) {
                app.world_notes.writing(campaign, id);
            }
            let index = app.lookup.index();
            let document = index.and_then(|index| {
                let at = index.position(id)?;
                Some(NoteFile::of(&index.items[at].entry))
            });
            let file = document.as_ref().map(|file| file.path().into());
            (Host::World(id), document, file)
        }
        NoteDraft::Session(id) => {
            let path = app.sessions.gv_note_of(id).map(|note| note.path.clone());
            let document = path.as_ref();
            let document = document.and_then(|path| sessions::note::document(&app.campaigns, path));
            (Host::Session(Some(id)), document, path)
        }
    };
    let links = note_links(room.root, room.cx, host);
    let (from, origin) = (document.clone(), room.key.clone());
    let on_link = room.on(move |root, note: &str, window, cx| {
        lookup_for_link(root, &origin, window, cx, |root| {
            let lookup = &mut root.app.lookup;
            lookup.open_note_link(note, from.as_ref(), &root.ctx);
        });
    });
    let (on_edit, edits) = (room.cx.weak_entity(), room.key.clone());
    let (on_step, steps) = (on_edit.clone(), edits.clone());
    let mut editor = kit::note_editor::tile(room.id("note"), snapshot, links, room.prose_size())
        .handle(&handle)
        .find(&room.state().find)
        .document(document)
        .name(heading)
        .scroll_in(&scroll)
        .on_note_link(on_link)
        .on_edit(move |edit, base, _, cx| {
            let answer = on_edit.update(cx, |root, cx| {
                let composed = root.pages.screen.composing.as_ref();
                let composed =
                    composed.is_some_and(|held| held.key == edits && held.draft == draft);
                let takes = composed || tile::plays(root, &edits);
                takes.then(|| draft.edited(root, base, edit, cx)).flatten()
            });
            answer.ok().flatten()
        })
        .on_step(move |back, _, cx| {
            let answer = on_step.update(cx, |root, cx| {
                let plays = tile::plays(root, &steps);
                plays.then(|| draft.stepped(root, back, cx)).flatten()
            });
            answer.ok().flatten()
        });
    if let Some(file) = file {
        editor = editor.file(file.as_path());
    }
    match (draft, name) {
        (NoteDraft::Session(session), _) => editor = editor.rolls_of(session),
        (_, Some(name)) => {
            editor = editor
                .entry(name)
                .managed(crate::world::texts::managed_block);
        }
        _ => {}
    }
    Body::Content(div().relative().child(editor).into_any_element())
}

fn editor(
    root: &mut SplatRoot,
    key: &TabKey,
    draft: NoteDraft,
    heading: &str,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> kit::NoteHandle {
    let of = (draft, heading.to_owned());
    let kept = &mut root.pages.screen.tab(key, cx).kind.section.editor;
    if let Some((_, handle)) = kept.as_ref().filter(|(now, _)| *now == of) {
        return handle.clone();
    }
    let handle = kit::NoteHandle::part(window_of(heading.to_owned()), window, cx);
    *kept = Some((of, handle.clone()));
    handle
}

fn keyboard_to_tile(room: &mut Room) {
    if room.arranging {
        return;
    }
    let state = room.state();
    let (had, focus) = (state.kind.section.editor.take(), state.focus.clone());
    let (window, cx) = (&mut *room.window, &mut *room.cx);
    if had.is_some() && focus.contains_focused(window, cx) && !focus.is_focused(window) {
        window.focus(&focus, cx);
    }
}

/// The session on the screen when it has a note, else what a tile says.
pub(super) fn shown_session(room: &mut Room) -> Result<Uuid, View> {
    let sessions = &mut room.root.app.sessions;
    let session = sessions.on_screen().session();
    let noted = session.filter(|session| sessions.gv_note_of(*session).is_some());
    noted.ok_or_else(|| {
        let stop = match session {
            Some(_) => Stop::NoNote,
            None => Stop::NoSession(planner::no_session(room.root)),
        };
        stopped(room, stop)
    })
}

pub(super) fn open_session(room: &Room) -> Option<AnyElement> {
    let open = room.link("open-page", "Open Session", |root, _, cx| {
        planner::show_session(root, cx);
    });
    (!room.arranging).then(|| open.into_any_element())
}

/// A saved path can differ in case or extension, so the link uses the file the index found.
fn show_file(room: &Room, target: &Target) -> Option<AnyElement> {
    let Target::Note(path) = target else {
        return None;
    };
    let app = &room.root.app;
    let index = app.lookup.index()?;
    let file = &index.items[index.at_path(path)?].entry.path;
    let path = app.campaigns.active_campaign()?.path.join(file);
    let link = kit::OpenFile::Show(path).footer_link(room.id("show-file"), file);
    Some(link.into_any_element())
}

fn change_section(room: &Room) -> Option<AnyElement> {
    let link = kit::Link::new(room.id("change-section"), "Change section…").on_click(
        settings::on_settings(&room.key, SettingsKind::Section, room.cx),
    );
    (!room.root.app.screen.temporary()).then(|| link.into_any_element())
}

fn stopped(room: &mut Room, stop: Stop) -> View {
    let words = stop.words();
    let column = kit::v_flex().items_start();
    let action = match stop {
        Stop::NoSession(_) => return View::empty(words, open_session(room)),
        Stop::NoNote => return View::empty(words, None),
        Stop::Unreadable(_) => return View::missing(words, None),
        Stop::WorldConflict(file, _) => {
            let from = room.key.clone();
            let choose = room.link("choose", "Choose in Lookup", move |root, window, cx| {
                show_in_lookup(root, &from, &file, None, window, cx);
            });
            return View::empty(words, Some(choose.into_any_element()));
        }
        Stop::NoFile(path) => column
            .children(copy_draft(room, path))
            .children(change_section(room)),
        Stop::NotOpened(_, path) => {
            let file = path.file_name().unwrap_or_default();
            let file = file.to_string_lossy().into_owned();
            let link = kit::OpenFile::Show(path).footer_link(room.id("show-file"), &file);
            column.child(kit::secondary_text(file)).child(link)
        }
    };
    View::empty(words.clone(), Some(action.into_any_element())).warned(words)
}

fn copy_draft(room: &mut Room, path: String) -> Option<gpui::Div> {
    let app = &room.root.app;
    let campaign = app.campaigns.active_id()?;
    let revision = app.world_notes.waiting_at(campaign, &path)?.revision;
    let copied = room.state().kind.section.copied.as_ref();
    let copied = copied.and_then(kit::Copied::owner) == Some(&revision);
    let button = kit::Button::quiet(room.id("copy-draft"), "Copy draft text").copied(copied);
    let tab = room.key.clone();
    let copy = button.on_click(room.on(move |root, _, window, cx| {
        if let Some(held) = root.app.world_notes.waiting_at(campaign, &path) {
            let copied = kit::Copied::write(held.revision, held.words.to_string(), window, cx);
            root.pages.screen.tab(&tab, cx).kind.section.copied = Some(copied);
        }
    }));
    Some(kit::button::flush_line([copy]))
}

/// Give the section the keyboard, with a heading and a line to write on. `end` opens a new line
/// under its last word.
fn open(
    root: &mut SplatRoot,
    key: &TabKey,
    section: &Section,
    end: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let Some((draft, mut snapshot, found)) = draft_found(root, key, section, cx) else {
        return;
    };
    let words = &snapshot.words;
    // The new line is in the note from its first word on.
    let fresh = match found {
        Found::Words(_) => end,
        Found::Empty { line, .. } => !line,
        _ => false,
    };
    let (added, caret) = match found {
        Found::Repeated => return,
        Found::Words(range) => (None, end.then_some(range.end)),
        Found::Empty { at, .. } => (None, Some(at)),
        Found::Missing { .. } => match with_heading(words, &section.heading) {
            Some((added, caret)) => (Some(added), Some(caret)),
            None => return,
        },
    };
    if let (Some(added), Some(caret)) = (added, caret) {
        draft.own(root, added, caret);
        let Some(now) = draft.words(root) else { return };
        snapshot = now;
    }
    super::super::end_refusal(root);
    let handle = editor(root, key, draft, &section.heading, window, cx);
    handle.follow(&snapshot, window, cx);
    match caret {
        Some(at) if fresh => {
            let line = crate::sessions::fresh_line_at(&snapshot.words, at);
            handle.open_line(line, window, cx);
        }
        Some(at) => handle.set_caret(at, window, cx),
        None if handle.at_rest(cx) => handle.move_to_end(window, cx),
        None => {}
    }
    handle.focus(window, cx);
}

/// The logs in sight on the grid, else those in hidden tabs (true).
fn logs(root: &SplatRoot) -> Option<(bool, Vec<(TabKey, Section)>)> {
    let grid = super::super::shown(root)?;
    let (mut hidden, mut visible) = (Vec::new(), Vec::new());
    for (key, tile) in grid.tiles() {
        let selected = super::super::selected(root, &key, tile).map(|tab| tab.id.clone());
        for tab in &tile.tabs {
            if let Kind::Section(section) = &tab.kind
                && tab.kind.is_log()
            {
                let shown = selected.as_ref() == Some(&tab.id);
                let list = if shown { &mut visible } else { &mut hidden };
                list.push((key.with(&tab.id), section.clone()));
            }
        }
    }
    let switch = visible.is_empty();
    Some((switch, if switch { hidden } else { visible }))
}

/// The log is in front of its tile on this grid.
pub(crate) fn log_in_sight(root: &SplatRoot) -> bool {
    logs(root).is_some_and(|(hidden, logs)| !hidden && !logs.is_empty())
}

/// Arrange and forms still show the log, but their tiles take no typing.
fn logs_for_input(root: &SplatRoot) -> Option<(bool, Vec<(TabKey, Section)>)> {
    let screen = &root.pages.screen;
    if screen.arranging || screen.form.is_some() || screen.composing.is_some() {
        return None;
    }
    logs(root)
}

fn takes_words(root: &mut SplatRoot, key: &TabKey, section: &Section, cx: &mut gpui::App) -> bool {
    let found = draft_found(root, key, section, cx);
    matches!(found, Some((.., Found::Words(_) | Found::Empty { .. })))
}

/// The grid has a log that Ctrl+J writes in.
pub(crate) fn log_takes_words(root: &mut SplatRoot, cx: &mut gpui::App) -> bool {
    let logs = logs_for_input(root).map_or_else(Vec::new, |(_, logs)| logs);
    let mut logs = logs.iter();
    logs.any(|(key, section)| takes_words(root, key, section, cx))
}

/// Ctrl+J on the screen: the caret goes to a new line of the log, and a second press gives the
/// keyboard back. False when no log here takes words. The Notes panel opens then.
pub(crate) fn notes_key(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let Some((switch, logs)) = logs_for_input(root) else {
        return false;
    };
    for (key, section) in &logs {
        let inside = writing(root, key, section, window, cx).is_some();
        let back = root.pages.screen.tab(key, cx).kind.section.back.take();
        if let Some(Back { focus, tab }) = back.filter(|_| inside) {
            window.focus(&focus, cx);
            if let Some((tab, Some(control))) = tab
                && tabs::choose(root, &tab, window, cx)
            {
                match kept_editor(root, &tab).filter(|_| control.writing()) {
                    Some((_, editor)) => editor.clone().focus(window, cx),
                    None => root.pages.screen.returns = Some((focus, control)),
                }
            }
            return true;
        }
        if !takes_words(root, key, section, cx) {
            continue;
        }
        let tile = root.pages.screen.tile(&key.tile, cx).focus.clone();
        // The control that has the keyboard goes with its tab.
        let goes = switch && tile.contains_focused(window, cx);
        let focus = match goes {
            true => tile,
            false => kit::pane_step::holder(window, cx).unwrap_or_else(|| root.focus.clone()),
        };
        let tab = super::super::current_tab(root, &key.tile).filter(|_| goes);
        let tab = tab.map(|tab| (tab, kit::pane_step::Origin::here(window, cx)));
        let back = Back { focus, tab };
        if switch && !tabs::choose(root, key, window, cx) {
            return false;
        }
        open(root, key, section, true, window, cx);
        root.pages.screen.tab(key, cx).kind.section.back = (!inside).then_some(back);
        root.pages.screen.grid(&key.tile.grid).reveal = Some(key.tile.tile.clone());
        return true;
    }
    if !logs.is_empty()
        && matches!(
            session_here(root, Access::Edit),
            Some((_, Some(PLAY_FIRST)))
        )
    {
        root.app.screen.acts.refuse(LOG_WAITS);
    }
    false
}

pub(crate) fn save_key(
    root: &mut SplatRoot,
    tiles: &[(TileKey, &Tile)],
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    for (key, tile) in tiles {
        let tab = super::super::selected(root, key, tile);
        if let Some(tab) = tab
            && let Kind::Section(section) = &tab.kind
            && let Some(draft) = writing(root, &key.with(&tab.id), section, window, cx)
        {
            draft.save(root);
            return true;
        }
    }
    false
}

pub(super) fn key(
    root: &mut SplatRoot,
    held: &TabKey,
    section: &Section,
    key: &str,
    own: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    if key != "enter" || !own {
        return false;
    }
    let now = source(root, &section.target, None);
    if let Ok(Some(why)) = now.map(|now| now.read_only) {
        super::super::refuse(root, why.to_owned());
        cx.notify();
    } else {
        open(root, held, section, false, window, cx);
    }
    true
}

#[derive(Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Settings {
    note: bool,
    path: String,
    pub(crate) heading: String,
}

#[derive(Default)]
pub(crate) struct Offered(Option<(OfTarget, NoteHeadings)>);

type OfTarget = (Target, Result<(NoteId, Revision), Stop>, Option<u64>);

#[derive(Clone)]
pub(crate) struct NoteHeadings {
    pub(crate) found: SharedString,
    pub(crate) headings: Option<Rc<Choices>>,
    paths: Vec<String>,
}

#[derive(Default)]
pub(crate) struct Choices {
    pub(crate) names: Vec<String>,
    rows: HashMap<HeadingKey, (usize, bool)>,
}

impl Choices {
    fn of(headings: &Headings<'_>) -> Self {
        let mut choices = Self::default();
        for heading in headings.iter() {
            if let Some((_, repeated)) = choices.rows.get_mut(&heading.key) {
                *repeated = true;
                continue;
            }
            let row = (choices.names.len(), false);
            choices.rows.insert(heading.key.clone(), row);
            choices.names.push(heading.words.clone());
        }
        choices
    }

    pub(crate) fn blocked(&self, name: &str) -> Option<&'static str> {
        let (_, repeated) = self.rows.get(&HeadingKey::of(name))?;
        repeated.then_some(REPEATED)
    }
}

/// A pin, unlike a new section in settings, must name one heading that exists.
pub(crate) fn pin_issue(root: &mut SplatRoot, section: &Section) -> Option<&'static str> {
    let Some(choices) = offered(root, section.target.clone()).headings else {
        return Some("Open the note again before pinning this section.");
    };
    if !choices.rows.contains_key(&HeadingKey::of(&section.heading)) {
        return Some(GONE);
    }
    choices.blocked(&section.heading)
}

/// At the click the file, or the unsaved words over it, must still hold the heading.
pub(crate) fn check_pin(root: &mut SplatRoot, section: &Section) -> Result<(), String> {
    // A tile on this session's note can be made before the session has the heading.
    let Target::Note(path) = &section.target else {
        return Ok(());
    };
    if let Some(reason) = pin_issue(root, section) {
        return Err(reason.into());
    }
    let Some(campaign) = root.app.campaigns.active_campaign() else {
        return Ok(());
    };
    let note = crate::world::file_fault::read_indexed_note(&campaign, path)?;
    let index = root.app.lookup.index();
    let name = index
        .as_ref()
        .and_then(|index| Some(index.items[index.at_path(path)?].entry.name.as_str()));
    let body = crate::world::edit::split_text(&note, name.unwrap_or_default());
    let body = body.map_or(note.as_str(), |(_, body)| body);
    let unsaved = match source(root, &section.target, None).map(|source| source.note) {
        Ok(NoteId::Draft(NoteDraft::Session(_))) => root.app.sessions.has_unsaved_words(),
        _ => (root.app.world_notes.waiting_at(campaign.id, path)).is_some(),
    };
    if unique_section(&crate::sessions::headings(body), &section.heading)?.is_none() && !unsaved {
        return Err(GONE.into());
    }
    Ok(())
}

impl Settings {
    pub(crate) fn draft_words(&self) -> String {
        format!("{}\n{}", self.path, self.heading).trim().to_owned()
    }

    pub(crate) fn of(section: &Section) -> Self {
        let path = match &section.target {
            Target::ThisSession => None,
            Target::Note(path) => Some(path.clone()),
        };
        Self {
            note: path.is_some(),
            path: path.unwrap_or_default(),
            heading: section.heading.clone(),
        }
    }

    fn target(&self) -> Option<Target> {
        let path = self.path.trim();
        match self.note {
            false => Some(Target::ThisSession),
            true => (!path.is_empty()).then(|| Target::Note(path.to_owned())),
        }
    }

    pub(crate) fn offered(&self, root: &mut SplatRoot) -> Option<NoteHeadings> {
        Some(offered(root, self.target()?))
    }

    pub(crate) fn unresolved(&self, root: &mut SplatRoot) -> Option<String> {
        let missing = self.note && self.offered(root)?.headings.is_none();
        missing.then(|| self.path.clone())
    }

    pub(crate) fn selected_heading(&self, all: &Choices) -> Option<usize> {
        let row = all.rows.get(&HeadingKey::of(&self.heading))?;
        Some(row.0)
    }

    pub(crate) fn to_save(&self, root: &mut SplatRoot) -> Result<Section, &'static str> {
        let heading = self.heading.trim();
        if heading.is_empty() {
            return Err("Choose or type a heading.");
        }
        let target = self.target().ok_or("Type the note’s path.")?;
        let choices = offered(root, target.clone()).headings;
        if let Some(reason) = choices.and_then(|choices| choices.blocked(heading)) {
            return Err(reason);
        }
        Ok(Section {
            target,
            heading: heading.to_owned(),
        })
    }
}

fn matching_notes(root: &SplatRoot, target: &Target) -> Vec<String> {
    let (Target::Note(query), Some(index)) = (target, root.app.lookup.index()) else {
        return Vec::new();
    };
    if query.trim().is_empty() || index.at_path(query).is_some() {
        return Vec::new();
    }
    let best = index.search_best(query, 32).into_iter();
    best.filter(|&at| index.items[at].folder == crate::lookup::Folder::Campaign)
        .filter(|&at| index.at_path(&index.items[at].entry.path) == Some(at))
        .map(|at| index.items[at].entry.path.clone())
        .take(4)
        .collect()
}

fn offered(root: &mut SplatRoot, target: Target) -> NoteHeadings {
    let source = source(root, &target, None);
    let note = source
        .as_ref()
        .map(|source| (source.note.clone(), source.revision()));
    let index = root.app.lookup.index().map(|index| index.generation());
    let of = (target, note.map_err(Clone::clone), index);
    if let Some((now, found)) = &root.pages.screen.offered.0
        && *now == of
    {
        return found.clone();
    }
    let found = match &source {
        Ok(source) => source.name.as_ref().map_or_else(
            || "This session’s note.".to_owned(),
            |name| format!("Finds “{name}”."),
        ),
        Err(stop) => stop.words(),
    };
    let headings = source
        .ok()
        .map(|source| Rc::new(source.with_headings(Choices::of)));
    let found = NoteHeadings {
        found: found.into(),
        paths: matching_notes(root, &of.0),
        headings,
    };
    root.pages.screen.offered = Offered(Some((of, found.clone())));
    found
}

fn on_section<E: ?Sized + 'static>(
    cx: &mut Context<SplatRoot>,
    set: impl Fn(&mut Settings, &E) + 'static,
) -> impl Fn(&E, &mut Window, &mut gpui::App) + 'static {
    on_draft(cx, move |value, event: &E| {
        if let Value::Section(settings) = value {
            set(settings, event);
        }
    })
}

pub(crate) fn settings_form(
    root: &mut SplatRoot,
    settings: &Settings,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let note = settings.note;
    let found = settings.offered(root);
    let target = kit::Segmented::new(
        "screen-section-on",
        ["This session", "A note"],
        usize::from(note),
    )
    .on_select(on_section(cx, |settings, at: &usize| {
        settings.note = *at == 1;
    }));
    let mut form = kit::v_flex().child(kit::field("Heading of", None, None, target));
    if note {
        let help: SharedString = match &found {
            None => "Search by name or type the path in the campaign folder.".into(),
            Some(found) if found.paths.is_empty() => found.found.clone(),
            Some(_) => "Choose a matching note.".into(),
        };
        let path = kit::TextField::new("screen-section-note", settings.path.clone())
            .name("Note")
            .placeholder("Search notes or type Folder/Note.md…")
            .on_change(on_section(cx, |settings, words: &str| {
                words.clone_into(&mut settings.path);
            }));
        form = form.child(kit::field("Note", Some(help), None, path));
        for file in found.iter().flat_map(|found| &found.paths) {
            let path = file.clone();
            let id = format!("screen-note-option-{file}");
            let option = kit::Button::quiet(id, file.clone())
                .density(theme::Density::Read)
                .fit()
                .hint(file.clone())
                .on_click(on_section(cx, move |settings, _| {
                    settings.path = path.clone();
                }));
            form = form.child(div().pl(theme::S).child(kit::button::line([option])));
        }
    }
    let unresolved = note && found.is_none_or(|note| note.headings.is_none());
    let choices = settings::headings_button(unresolved, cx);
    let heading = kit::TextField::new("screen-section-heading", settings.heading.clone())
        .name("Heading")
        .on_change(on_section(cx, |settings, words: &str| {
            words.clone_into(&mut settings.heading);
        }))
        .trailing(choices);
    form = form.child(kit::field("Heading", None, None, heading));
    Some(form.into_any_element())
}
