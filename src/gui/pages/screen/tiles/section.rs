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
use crate::sessions::{HeadingKey, Headings};
use crate::world::texts::{Place, TextState};
use gpui::{AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, Window, div};
use splat_content_ui::note_editor::history::{BodyRevision, Edit, Exact, Snapshot};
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
            Self::World { campaign, id } => {
                let (words, _) = root.app.world_notes.texts().headings(campaign, id)?;
                Some(words)
            }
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
        let texts = root.app.world_notes.texts();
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
            Self::World { campaign, id } => root.app.world_notes.texts().save_now(campaign, id),
        }
    }
}

/// A reader follows the exact file: a sync copy can share its id.
#[derive(Clone, Debug, PartialEq, Eq)]
enum NoteId {
    Draft(NoteDraft),
    Read(NoteFile),
}

#[derive(PartialEq)]
enum Reading {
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
    found: Option<(Of, Found, SharedString)>,
    copied: Option<kit::Copied<BodyRevision>>,
    scroll: Option<Reading>,
}

/// A tile whose editor holds a composition of the input method. It stays on its draft and
/// heading until the composition ends, so the letters land where the DM composed them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Composing {
    key: TabKey,
    draft: NoteDraft,
    heading: String,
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
    let tabs = &root.pages.screen.loaded.as_ref()?.tabs;
    let (key, (draft, heading), handle) = tabs.iter().find_map(|(key, state)| {
        let (of, handle) = state.kind.section.editor.as_ref()?;
        handle.focused(window, cx).then_some((key, of, handle))
    })?;
    handle.composing(window, cx).then(|| Composing {
        key: key.clone(),
        draft: *draft,
        heading: heading.clone(),
    })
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
    editable: bool,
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
            editable: true,
            name,
            words: Words::Live(words),
            notice: None,
            conflict: None,
        }
    }

    fn draft(&self) -> Option<NoteDraft> {
        match self.note {
            NoteId::Draft(draft) if self.editable => Some(draft),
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
    NoNote,
    Blocked,
    NotOpened(String, std::path::PathBuf),
    WorldConflict(NoteFile, String),
    NoFile(String),
    Unreadable(String),
}

impl Stop {
    fn words(&self) -> String {
        match self {
            Self::NoNote => "No session note is being played.".to_owned(),
            Self::Blocked => "The note open in Session has unsaved changes.".to_owned(),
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

/// The one note source of a target, for the tile and its settings: the open draft of the file,
/// else the index's words. A conflict stops it, but not under the DM's hands (`writing`).
fn source(
    root: &mut SplatRoot,
    target: &Target,
    writing: Option<NoteDraft>,
) -> Result<Source, Stop> {
    use crate::sessions::page::Played;
    let path = match target {
        Target::ThisSession if root.pages.screen.arranging => {
            // Opening the note here would change Prep's selection and end its Undo.
            let session = root.app.sessions.gv_explicit_play().ok_or(Stop::NoNote)?;
            if root.app.sessions.gv_selected() == Some(session) {
                return session_source(root, session, None);
            }
            let words = root.app.sessions.gv_played_snapshot(session);
            let words = words.ok_or_else(|| not_opened(root, session))?;
            return Ok(Source {
                editable: false,
                ..Source::of(NoteDraft::Session(session), None, words)
            });
        }
        Target::ThisSession => {
            if let Some(session) = root.app.sessions.gv_open_played() {
                return session_source(root, session, None);
            }
            return Err(match root.app.sessions.played_session() {
                Played::Session(id) if root.app.sessions.gv_selected() == Some(id) => {
                    not_opened(root, id)
                }
                Played::Session(_) => Stop::Blocked,
                _ => Stop::NoNote,
            });
        }
        Target::Note(path) => path,
    };
    let no_file = || Stop::NoFile(path.clone());
    let campaign = root.app.campaigns.active_campaign().ok_or_else(no_file)?;
    let index = root.app.lookup.index();
    let at = index.as_ref().and_then(|index| index.at_path(path));
    // Sessions owns the file of the note open there, also when it could not open it.
    let file = campaign.path.join(path);
    if let Some(session) = root.app.sessions.gv_selected()
        && let Some(note) = root.app.sessions.gv_note_of(session)
        && note.path == file
    {
        let label = note.label();
        let name = match (&index, at) {
            (Some(index), Some(at)) => index.items[at].entry.name.clone(),
            _ => label,
        };
        return session_source(root, session, Some(name));
    }
    let (Some(index), Some(at)) = (index, at) else {
        return Err(no_file());
    };
    let item = &index.items[at];
    let name = item.entry.name.clone();
    let texts = root.app.world_notes.texts();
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
        editable,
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
            source.notice = read_only.map(|words| (kit::Tone::Warning, words.to_owned()));
        }
    }
    source.words = Words::Live(view.snapshot);
    Ok(source)
}

fn not_opened(root: &mut SplatRoot, session: Uuid) -> Stop {
    let note = root.app.sessions.gv_note_of(session);
    note.map_or(Stop::NoNote, |note| {
        Stop::NotOpened(note.label(), note.path.clone())
    })
}

fn session_source(
    root: &mut SplatRoot,
    session: Uuid,
    name: Option<String>,
) -> Result<Source, Stop> {
    let words = root.app.sessions.gv_note_snapshot();
    let words = words.ok_or_else(|| not_opened(root, session))?;
    Ok(Source::of(NoteDraft::Session(session), name, words))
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

fn window_of(heading: String) -> splat_content_ui::note_editor::PartRule {
    splat_content_ui::note_editor::PartRule::Bounded(Rc::new(move |words: &str| {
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

fn reader(
    room: &mut Room,
    reading: Reading,
    text: kit::TileProse,
    body: Range<usize>,
) -> AnyElement {
    let live = matches!(reading, Reading::Live(_));
    let scroll = scroll_for(room, reading);
    let origin = room.key.clone();
    let open = room.on(move |root, to: &Destination, window, cx| {
        if live && matches!(to, Destination::Timeline(_) | Destination::Nothing { .. }) {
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

fn tick_scene(
    root: &mut SplatRoot,
    session: Uuid,
    revision: BodyRevision,
    act: kit::markdown::TaskAct,
    cx: &mut Context<SplatRoot>,
) -> Option<()> {
    let sessions = &mut root.app.sessions;
    let seen = sessions.gv_played_snapshot(session)?;
    let open = sessions.gv_open_played() == Some(session) && !sessions.gv_conflict();
    if seen.revision != revision || !open {
        return None;
    }
    // Opening the note for this edit makes a new revision of the same words.
    let now = sessions.gv_note_snapshot()?;
    if now.revision != revision && now.words != seen.words {
        return None;
    }
    let edit = Edit::Exact(Exact::SetTask {
        at: act.at(),
        done: !act.done(),
    });
    let answer = NoteDraft::Session(session).edited(root, now.revision, edit, cx)?;
    if answer.now.revision != now.revision {
        root.pages.screen.loaded.as_mut()?.task = Some(answer.now.revision);
    }
    Some(())
}

pub(super) fn current_scene(room: &mut Room) -> View {
    let section = match planner::live_section(room.root, room.cx) {
        Ok(section) => section,
        Err(planner::LiveIssue::NoSession) => return no_session(room),
        Err(planner::LiveIssue::Note(words)) => return View::empty(words, open_session(room)),
        Err(planner::LiveIssue::Choice(words)) => return View::empty(words, None),
    };
    if room.arranging {
        return View::body(Body::Content(room.preview(&section.words[section.body])));
    }
    let (session, revision) = (section.scene.session, section.revision);
    let mut prose = kit::TileProse::new(room.id(&format!("scene-{session}")), section.words);
    if let Some(note) = room.root.app.sessions.gv_note_of(session)
        && let Some(file) = sessions::note::document(&room.root.app.campaigns, &note.path)
    {
        prose = prose.note(note.label(), file);
    }
    let tick = room.on(move |root, act: &kit::markdown::TaskAct, _, cx| {
        tick_scene(root, session, revision, *act, cx);
    });
    let prose = prose.on_task_press(move |act, window, cx| tick(&act, window, cx));
    let text = reader(room, Reading::Live(section.scene), prose, section.body);
    let title = kit::text::one_line(Type::Strong, theme::colors().text, section.label.clone());
    let name = format!("Current scene · {}", section.label);
    let header = kit::h_flex().gap(theme::S);
    let mut header = header.child(kit::target(title.min_w_0().flex_1(), name));
    let loaded = room.root.pages.screen.loaded.as_ref();
    if loaded.and_then(|loaded| loaded.task) == Some(revision) {
        let button = kit::Button::quiet(room.id("undo-task"), "Undo")
            .name("Undo task")
            .density(theme::Density::Read);
        let undo = tile::on_act(&room.key, room.cx, move |root, _, cx| {
            let now = root.app.sessions.gv_played_snapshot(session);
            if now.is_some_and(|now| now.revision == revision) {
                NoteDraft::Session(session).stepped(root, true, cx);
            }
        });
        let undo = kit::Undo::new(&tile::scope(&room.key), None, button, undo);
        header = header.child(undo.fixed_width());
    }
    let mut column = kit::v_flex().gap(theme::XS).child(header).child(text);
    if let Some(reminder) = section.reminder {
        column = column.child(kit::rule()).child(reminder);
    }
    View::body(Body::Content(column.into_any_element()))
}

pub(super) fn view(room: &mut Room, section: &Section) -> View {
    let active = writing(room.root, &room.key, section, room.window, room.cx);
    let mut now = source(room.root, &section.target, active);
    let mut heading = section.heading.clone();
    if let Some(held) = room.root.pages.screen.composing.clone()
        && held.key == room.key
        && let Some(words) = held.draft.words(room.root)
    {
        if !matches!(&now, Ok(now) if now.draft() == Some(held.draft)) {
            now = Ok(Source::of(held.draft, None, words));
        }
        heading = held.heading;
    }
    let source = match now {
        Ok(source) => source,
        Err(stop) => {
            keyboard_to_tile(room);
            return stopped(room, stop);
        }
    };
    let (found, text) = found(room.root, &room.key, &heading, &source, room.cx);
    let draft = source.draft();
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
    if room.arranging && populated {
        let words = match found {
            Found::Words(range) => &text[range],
            _ => "",
        };
        return View::body(Body::Content(room.preview(words)));
    }
    if editing.is_none() {
        keyboard_to_tile(room);
    }
    let mut view = match (found, editing, source.words) {
        (_, Some(of), Words::Live(snapshot)) => {
            View::body(self::editing(room, of, snapshot, source.name))
        }
        (Found::Words(range), ..) => {
            let mut prose = kit::TileProse::new(room.id("text"), text);
            if let (NoteId::Read(file), Some(name)) = (&source.note, &source.name) {
                prose = prose.note(name.clone(), file.clone());
            }
            let reading = Reading::Pin(source.note, heading);
            View::body(Body::Content(reader(room, reading, prose, range)))
        }
        (Found::Repeated, ..) => {
            let action = match draft {
                Some(NoteDraft::Session(_)) => open_session(room),
                _ => show_file(room, &section.target),
            };
            View::empty(REPEATED, action).warned(REPEATED)
        }
        (Found::Missing { add }, ..) => missing(room, section, draft.map(|_| add), source.name),
        (Found::Empty { .. }, ..) if draft.is_some() => View::empty(
            format!("Nothing under “{}” yet.", section.heading),
            open_link(room, section, "write-here", "Write here"),
        ),
        (Found::Empty { .. }, ..) => View::empty(
            format!("Nothing under “{}”. Read-only.", section.heading),
            change_section(room),
        ),
    };
    if room.arranging {
        return view;
    }
    if populated && source.conflict.is_none() {
        view.actions.insert(0, open_note(room, section, draft));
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
    if let Some(NoteDraft::Session(session)) = draft
        && room.root.app.sessions.gv_conflict()
        && let Some(note) = room.root.app.sessions.gv_note_of(session)
    {
        let words = format!("“{}” changed on disk.", note.label());
        let panel = room.root.app.sessions.notes_open && !room.root.app.lookup.open;
        let place = match panel {
            true => "Choose in Notes",
            false => "Choose in Session",
        };
        let choose = room.link("choose", place, move |root, _, cx| {
            if panel {
                root.app.lookup.open = false;
                root.app.sessions.notes_open = true;
            } else {
                root.show_page(crate::Page::Sessions, cx);
            }
        });
        let color = theme::colors().result.warning;
        let line = kit::wrapping_row().gap_x(theme::S);
        let line = line.child(kit::text(Type::Small, color, words.clone()).min_w_0());
        view = view.under(words, line.child(choose.small().wrap()));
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

fn open_link(
    room: &Room,
    section: &Section,
    part: &str,
    words: &'static str,
) -> Option<AnyElement> {
    let (key, section) = (room.key.clone(), section.clone());
    let link = room.link(part, words, move |root, window, cx| {
        open(root, &key, &section, window, cx);
    });
    Some(link.into_any_element())
}

fn open_note(room: &Room, section: &Section, draft: Option<NoteDraft>) -> AnyElement {
    let tip = match draft {
        None => "Read-only section. Open the note in Lookup.",
        Some(NoteDraft::Session(_)) => "Open the note in Session",
        Some(_) => "Open the note in Lookup",
    };
    let (from, section) = (room.key.clone(), section.clone());
    let press = room.on(move |root, _, window, cx| {
        if let Some((NoteDraft::Session(_), _, found)) = draft_found(root, &from, &section, cx) {
            if let Found::Words(range) = found {
                root.app.sessions.gv_show_in_note(range.start);
            }
            root.show_page(crate::Page::Sessions, cx);
        } else if let Target::Note(path) = &section.target
            && let Some(index) = root.app.lookup.index()
            && let Some(at) = index.at_path(path)
        {
            let entry = &index.items[at].entry;
            let to = Destination::Object {
                id: entry.id,
                path: entry.path.clone(),
                heading: Some(section.heading.clone()),
            };
            lookup_for_link(root, &from, window, cx, |root| {
                root.app.lookup.open_destination(&to);
            });
        }
    });
    kit::IconButton::new(room.id("open-note"), icons::OPEN_OUT, "Open note")
        .hint(tip)
        .on_click(press)
        .into_any_element()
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
                app.world_notes.texts().writing(campaign, id);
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
    let mut editor = kit::TileProse::editor(room.id("note"), snapshot, links)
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
    let handle = kit::NoteHandle::part("", window_of(heading.to_owned()), window, cx);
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

pub(super) fn no_session(room: &Room) -> View {
    View::empty(Stop::NoNote.words(), open_session(room))
}

pub(super) fn open_session(room: &Room) -> Option<AnyElement> {
    room.page_link("Open Session", crate::Page::Sessions)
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
    let field = settings::Field::tab(&room.key, SettingsKind::Section);
    let link = room.link(
        "change-section",
        "Change section…",
        move |root, window, cx| {
            settings::open(root, field.clone(), true, window, cx);
        },
    );
    (!room.root.app.screen.temporary()).then(|| link.into_any_element())
}

fn stopped(room: &mut Room, stop: Stop) -> View {
    let words = stop.words();
    let column = kit::v_flex().items_start();
    let action = match stop {
        Stop::NoNote | Stop::Blocked => return View::empty(words, open_session(room)),
        Stop::Unreadable(_) => return View::missing(words, None),
        Stop::WorldConflict(file, _) => {
            let from = room.key.clone();
            let to = Destination::Object {
                id: file.id(),
                path: file.path().to_owned(),
                heading: None,
            };
            let choose = room.link("choose", "Choose in Lookup", move |root, window, cx| {
                lookup_for_link(root, &from, window, cx, |root| {
                    root.app.lookup.open_destination(&to);
                });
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
    let revision = app
        .world_notes
        .texts()
        .waiting_at(campaign, &path)?
        .revision;
    let copied = room.state().kind.section.copied.as_ref();
    let copied = copied.and_then(kit::Copied::owner) == Some(&revision);
    let button = kit::Button::quiet(room.id("copy-draft"), "Copy draft text").copied(copied);
    let tab = room.key.clone();
    let copy = button.on_click(room.on(move |root, _, window, cx| {
        if let Some(held) = root.app.world_notes.texts().waiting_at(campaign, &path) {
            let copied = kit::Copied::write(held.revision, held.words.to_string(), window, cx);
            root.pages.screen.tab(&tab, cx).kind.section.copied = Some(copied);
        }
    }));
    Some(kit::button::flush_line([copy]))
}

fn open(
    root: &mut SplatRoot,
    key: &TabKey,
    section: &Section,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let Some((draft, snapshot, found)) = draft_found(root, key, section, cx) else {
        return;
    };
    let words = &snapshot.words;
    let (added, caret) = match found {
        Found::Repeated => return,
        Found::Words(_) => (None, None),
        Found::Empty { at, line: true } => (None, Some(at)),
        Found::Empty { at, line: false } => {
            let mut added = words.to_string();
            added.insert(at, '\n');
            (Some(added), Some(at + usize::from(at == words.len())))
        }
        Found::Missing { .. } => match with_heading(words, &section.heading) {
            Some((added, caret)) => (Some(added), Some(caret)),
            None => return,
        },
    };
    if let (Some(added), Some(caret)) = (added, caret) {
        draft.own(root, added, caret);
    }
    write_at(root, key, section, caret, window, cx);
}

fn write_at(
    root: &mut SplatRoot,
    key: &TabKey,
    section: &Section,
    caret: Option<usize>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let Some((draft, snapshot, Found::Words(_) | Found::Empty { line: true, .. })) =
        draft_found(root, key, section, cx)
    else {
        return;
    };
    super::super::end_refusal(root);
    let handle = editor(root, key, draft, &section.heading, window, cx);
    handle.follow(&snapshot, window, cx);
    match caret {
        Some(at) => handle.set_caret(at, window, cx),
        None if handle.at_rest(cx) => handle.move_to_end(window, cx),
        None => {}
    }
    handle.focus(window, cx);
}

pub(crate) fn write_notes(
    root: &mut SplatRoot,
    grid: &crate::screen::ShownGrid,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    if root.pages.screen.composing.is_some() {
        return false;
    }
    let log = HeadingKey::of(crate::sessions::WHAT_HAPPENED);
    let (mut hidden, mut visible) = (Vec::new(), Vec::new());
    for (key, tile) in grid.tiles() {
        let selected = super::super::selected(root, &key, tile).map(|tab| tab.id.clone());
        for tab in &tile.tabs {
            if let Kind::Section(section) = &tab.kind
                && section.target == Target::ThisSession
                && HeadingKey::of(&section.heading) == log
            {
                let shown = selected.as_ref() == Some(&tab.id);
                let list = if shown { &mut visible } else { &mut hidden };
                list.push((key.with(&tab.id), section));
            }
        }
    }
    let switch = visible.is_empty() && hidden.len() == 1;
    for (key, section) in if switch { hidden } else { visible } {
        let found = draft_found(root, &key, section, cx).map(|(.., found)| found);
        let (Some(Found::Words(_)) | Some(Found::Empty { .. })) = found else {
            continue;
        };
        if switch && !tabs::choose(root, &key, window, cx) {
            return false;
        }
        match found {
            Some(Found::Words(range)) => {
                write_at(root, &key, section, Some(range.end), window, cx);
            }
            _ => open(root, &key, section, window, cx),
        }
        return true;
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
    if matches!(now, Ok(now) if !now.editable) {
        let why = "This section is read-only. Open the note in Lookup.";
        root.app.screen.acts.refuse(why);
        cx.notify();
    } else {
        open(root, held, section, window, cx);
    }
    true
}

#[derive(Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Settings {
    note: bool,
    path: String,
    heading: String,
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
        _ => (root.app.world_notes.texts().waiting_at(campaign.id, path)).is_some(),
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

    pub(crate) fn choose(&mut self, name: &str) {
        name.clone_into(&mut self.heading);
    }

    pub(crate) fn selected_heading(&self, all: &Choices) -> Option<usize> {
        let row = all.rows.get(&HeadingKey::of(&self.heading))?;
        Some(row.0)
    }

    pub(crate) fn for_heading(
        &self,
        root: &mut SplatRoot,
        picked: Option<&str>,
    ) -> Result<Section, &'static str> {
        let heading = picked.unwrap_or(&self.heading).trim();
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
    let mut seen = std::collections::HashSet::new();
    let (best, _) = index.search_best(&query.trim().to_lowercase(), 32);
    best.into_iter()
        .map(|at| index.entry_of(at))
        .filter(|&at| seen.insert(at) && index.folder_of(at) == crate::lookup::Folder::Campaign)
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
        for (at, file) in found.iter().flat_map(|found| &found.paths).enumerate() {
            let path = file.clone();
            let id = format!("screen-note-option-{at}");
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
