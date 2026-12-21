//! The section tile: the words under one heading of this session's note or a note of the
//! campaign, as one more view of that note's one draft.
use super::super::settings::{DraftMut, SectionFor, choose_section, on_draft};
use super::super::tile::{self, Body, Room, View};
use super::super::{lookup_for_link, tabs};
use crate::gui::pages::sessions::{self, planner};
use crate::gui::pages::world::reader::{text_edited, text_stepped};
use crate::gui::theme::Type;
use crate::gui::{SplatRoot, kit, theme};
use crate::lookup::NoteFile;
use crate::lookup::card::Destination;
use crate::screen::{Kind, Section, TabKey, Target, Tile, TileKey};
use crate::sessions::{HeadingKey, Headings, SharedHeadings};
use crate::world::texts::{Place, TextState};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, SharedString, Styled, Window, div,
};
use splat_content_ui::note_editor::history::{BodyRevision, Edit, Exact, Snapshot};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use uuid::Uuid;

/// The one draft that holds a note's words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoteDraft {
    Session(Uuid),
    World { campaign: Uuid, id: Uuid },
}

impl NoteDraft {
    /// Sessions has one draft: that of the note open there.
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

    /// Splat's own write of the whole words: one step of the note's history.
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

/// The words of a draft, or of one load of the index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Revision {
    Draft(BodyRevision),
    Read(u64),
}

type Of = (NoteId, Revision, String);

#[derive(Default)]
pub(crate) struct Kept {
    /// The editor of one draft under one heading.
    editor: Option<((NoteDraft, String), kit::NoteHandle)>,
    /// What the heading finds, read once for each revision of the words.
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

pub(in crate::gui::pages::screen) fn composing_in(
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

/// The note a target names now.
struct Source {
    note: NoteId,
    /// Whether the tile can edit the draft.
    editable: bool,
    /// The note's name, for a tile on a note by its path.
    name: Option<String>,
    words: Words,
    notice: Option<Notice>,
}

enum Words {
    Live(Snapshot),
    Indexed(Arc<crate::lookup::ContentIndex>, usize),
}

enum Notice {
    Failed(String),
    ReadOnly(&'static str),
    Conflict(NoteFile, String),
}

impl Source {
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
            Words::Indexed(index, at) => index.items[*at].entry.body.clone().into(),
        }
    }
}

/// Why a target names no note to show.
#[derive(Clone, PartialEq)]
enum Stop {
    NoNote,
    Blocked,
    NotOpened(String, std::path::PathBuf),
    WorldConflict(NoteFile, String),
    NoFile(String),
    Unreadable(String),
}

/// The draft the DM writes in this tile now.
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
        Target::ThisSession if root.pages.screen.mode.last().arranging() => {
            // Opening the note here would change Prep's selection and end its Undo.
            let session = root.app.sessions.gv_explicit_play().ok_or(Stop::NoNote)?;
            if root.app.sessions.gv_selected() == Some(session) {
                return session_source(root, session, None);
            }
            let snapshot = root.app.sessions.gv_played_snapshot(session);
            return Ok(Source {
                note: NoteId::Draft(NoteDraft::Session(session)),
                editable: false,
                name: None,
                words: Words::Live(snapshot.ok_or_else(|| not_opened(root, session))?),
                notice: None,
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
    source.notice = match view.state {
        TextState::Conflict { .. }
            if editable && writing.is_some_and(|w| Some(w) == source.draft()) =>
        {
            Some(Notice::Conflict(file, name))
        }
        TextState::Conflict { .. } => return Err(Stop::WorldConflict(file, name)),
        TextState::Missing => return Err(Stop::NoFile(file.path().to_owned())),
        TextState::Failed(reason) => Some(Notice::Failed(reason)),
        TextState::Writing if editable => view.read_only.map(Notice::ReadOnly),
        TextState::Writing => None,
    };
    source.words = Words::Live(view.snapshot);
    Ok(source)
}

fn not_opened(root: &SplatRoot, session: Uuid) -> Stop {
    let note = root.app.sessions.gv_note_of(session);
    note.map_or(Stop::NoNote, |note| {
        Stop::NotOpened(note.label(), note.path.clone())
    })
}

fn session_source(root: &SplatRoot, session: Uuid, name: Option<String>) -> Result<Source, Stop> {
    let words = root.app.sessions.gv_note_snapshot();
    Ok(Source {
        note: NoteId::Draft(NoteDraft::Session(session)),
        editable: true,
        name,
        words: Words::Live(words.ok_or_else(|| not_opened(root, session))?),
        notice: None,
    })
}

/// What a heading finds in a note's words.
#[derive(Clone, Debug, PartialEq)]
enum Found {
    /// No one of several matching sections is safe to edit.
    Repeated,
    /// `add`: the note's own reading would find the heading at its end.
    Missing {
        add: bool,
    },
    /// `line` is false when a line break must come first.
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

/// A section less the blank lines under its heading.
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

/// The draft a tile's target names, its words, and what the heading finds in them.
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

/// The body's scroll place. Another note or heading starts at the top.
fn scroll_for(
    root: &mut SplatRoot,
    key: &TabKey,
    now: Reading,
    cx: &mut gpui::App,
) -> gpui::ScrollHandle {
    let state = root.pages.screen.tab(key, cx);
    if state.kind.section.scroll.as_ref() != Some(&now) {
        state.body.set_offset(gpui::Point::default());
        state.kind.section.scroll = Some(now);
    }
    state.body.clone()
}

/// Read words, with the session's own Timeline links and unresolved names for a live scene.
fn reader(
    root: &mut SplatRoot,
    key: &TabKey,
    reading: Reading,
    text: kit::TileProse,
    body: Range<usize>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let live = matches!(reading, Reading::Live(_));
    let scroll = scroll_for(root, key, reading, cx);
    let origin = key.clone();
    let open = tile::on(key, cx, move |root, to: &Destination, window, cx| {
        if live && matches!(to, Destination::Timeline(_) | Destination::Nothing { .. }) {
            root.app.sessions.gv_open_destination(to);
        } else {
            lookup_for_link(root, &origin, window, cx, |root| {
                root.app.lookup.open_destination(to);
                root.ctx.request_repaint();
            });
        }
        cx.notify();
    });
    text.find(&root.pages.screen.tab(key, cx).find)
        .section(body, &scroll, open)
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
    if seen.revision != revision
        || sessions.gv_open_played() != Some(session)
        || sessions.gv_conflict()
    {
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

/// The Current section tile follows the live draft.
pub(super) fn current_scene(
    root: &mut SplatRoot,
    room: &Room,
    cx: &mut Context<SplatRoot>,
) -> View {
    let section = match planner::live_section(root, cx) {
        Ok(section) => section,
        Err(planner::LiveIssue::NoSession) => return stopped(root, &room.key, Stop::NoNote, cx),
        Err(planner::LiveIssue::Note(words)) => {
            return empty(words, Some(open_session(&room.key, cx)));
        }
        Err(planner::LiveIssue::Choice(words)) => return empty(words, None),
    };
    if room.arranging {
        return View::body(Body::Content(room.preview(&section.words[section.body])));
    }
    let (session, revision) = (section.scene.session, section.revision);
    // A new session can start from the same template: its rolls and folds are its own.
    let id = element(&room.key, &format!("scene-{session}"));
    let mut prose = kit::TileProse::new(id, section.words);
    if let Some(note) = root.app.sessions.gv_note_of(session)
        && let Some(file) = sessions::note::document(&root.app.campaigns, &note.path)
    {
        prose = prose.note(note.label(), file);
    }
    let tick = tile::on(
        &room.key,
        cx,
        move |root, act: &kit::markdown::TaskAct, _, cx| {
            tick_scene(root, session, revision, *act, cx);
        },
    );
    let prose = prose.on_task_press(move |act, window, cx| tick(&act, window, cx));
    let reading = Reading::Live(section.scene);
    let text = reader(root, &room.key, reading, prose, section.body, cx);
    let title = kit::text::one_line(Type::Strong, theme::colors().text, section.label.clone());
    let mut header = kit::h_flex().gap(theme::S).child(kit::target(
        title.min_w_0().flex_1(),
        format!("Current scene · {}", section.label),
    ));
    let loaded = root.pages.screen.loaded.as_ref();
    if loaded.and_then(|loaded| loaded.task) == Some(revision) {
        let button = kit::Button::quiet(element(&room.key, "undo-task"), "Undo")
            .name("Undo task")
            .density(theme::Density::Read);
        let undo = tile::on_act(&room.key, cx, move |root, _, cx| {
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

fn empty(words: impl Into<SharedString>, action: Option<AnyElement>) -> View {
    View::body(Body::Empty {
        words: words.into(),
        action,
    })
}

fn in_column(first: impl IntoElement, body: Body) -> Body {
    let column = kit::v_flex().child(first).child(tile::body(body));
    Body::Content(column.into_any_element())
}

pub(super) fn view(
    root: &mut SplatRoot,
    section: &Section,
    room: &Room,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> View {
    let key = &room.key;
    let active = writing(root, key, section, window, cx);
    let mut now = source(root, &section.target, active);
    let mut heading = section.heading.clone();
    if let Some(held) = root.pages.screen.composing.clone()
        && held.key == *key
        && let Some(words) = held.draft.words(root)
    {
        let same = matches!(&now, Ok(now) if now.draft() == Some(held.draft));
        if !same {
            now = Ok(Source {
                note: NoteId::Draft(held.draft),
                editable: true,
                name: None,
                words: Words::Live(words),
                notice: None,
            });
        }
        heading = held.heading;
    }
    let mut source = match now {
        Ok(source) => source,
        Err(stop) => {
            if !room.arranging {
                keyboard_to_tile(root, key, window, cx);
            }
            return stopped(root, key, stop, cx);
        }
    };
    let (found, text) = found(root, key, &heading, &source, cx);
    let draft = source.draft();
    let of = draft.map(|draft| (draft, heading.clone()));
    let editor = kept_editor(root, key)
        .filter(|(now, _)| Some(now) == of.as_ref())
        .map(|(_, handle)| handle.clone());
    // An editor given the keyboard before its first frame is not in the tile's focus tree yet.
    let writes = editor.as_ref().is_some_and(|handle| {
        handle.focused(window, cx)
            || root.pages.screen.tab_if(key).is_some_and(|state| {
                state.focus.contains_focused(window, cx) && !state.focus.is_focused(window)
            })
    });
    let composes = writes && editor.is_some_and(|handle| handle.composing(window, cx));
    let editing = draft.filter(|_| match found {
        Found::Words(_) => true,
        Found::Empty { .. } => writes,
        Found::Repeated | Found::Missing { .. } => composes,
    });
    if room.arranging && (editing.is_some() || matches!(found, Found::Words(_))) {
        let words = match found {
            Found::Words(range) => &text[range],
            _ => "",
        };
        return View::body(Body::Content(room.preview(words)));
    }
    if !room.arranging && editing.is_none() {
        keyboard_to_tile(root, key, window, cx);
    }
    let notice = source.notice.take();
    let populated = editing.is_some() || matches!(found, Found::Words(_));
    let mut view = match found {
        _ if editing.is_some() => {
            let Words::Live(snapshot) = source.words else {
                unreachable!("a draft has live words")
            };
            let of = (editing.expect("checked"), heading);
            View::body(self::editing(
                root,
                key,
                of,
                snapshot,
                source.name,
                window,
                cx,
            ))
        }
        Found::Words(range) => {
            let mut prose = kit::TileProse::new(element(key, "text"), text);
            if let (NoteId::Read(file), Some(name)) = (&source.note, &source.name) {
                prose = prose.note(name.clone(), file.clone());
            }
            let reading = Reading::Pin(source.note, heading);
            View::body(Body::Content(reader(root, key, reading, prose, range, cx)))
        }
        Found::Repeated => {
            let action = match draft {
                Some(NoteDraft::Session(_)) => Some(open_session(key, cx)),
                _ => show_file(root, key, &section.target),
            };
            empty(REPEATED, action).warning(REPEATED)
        }
        Found::Missing { add } => missing(root, key, section, draft.map(|_| add), source.name, cx),
        Found::Empty { .. } if draft.is_some() => empty(
            format!("Nothing under “{}” yet.", section.heading),
            Some(open_link(key, section, "write-here", "Write here", cx)),
        ),
        Found::Empty { .. } => empty(
            format!("Nothing under “{}”. Read-only.", section.heading),
            change_section(root, key, cx),
        ),
    };
    if room.arranging {
        return view;
    }
    if populated && !matches!(notice, Some(Notice::Conflict(..))) {
        view.actions.insert(0, open_note(key, section, draft, cx));
    }
    let message = |tone, words: SharedString| kit::Message::new(tone, words).small();
    match notice {
        None => {}
        Some(Notice::Conflict(file, name)) => {
            view.warning = Some(format!("“{name}” changed on disk.").into());
            let review = stopped(root, key, Stop::WorldConflict(file, name), cx);
            view.body = in_column(tile::body(review.body), view.body);
        }
        Some(Notice::ReadOnly(words)) => {
            view.warning = Some(words.into());
            view.body = in_column(message(kit::Tone::Warning, words.into()), view.body);
        }
        Some(Notice::Failed(reason)) => {
            let place = if editing.is_some() {
                "the note"
            } else {
                "World or Lookup"
            };
            let words: SharedString = format!("{reason} Retry with Ctrl+S in {place}.").into();
            view.warning = Some(words.clone());
            view.body = in_column(message(kit::Tone::Error, words), view.body);
        }
    }
    if let Some(NoteDraft::Session(session)) = draft
        && root.app.sessions.gv_conflict()
        && let Some(note) = root.app.sessions.gv_note_of(session)
    {
        let words: SharedString = format!("“{}” changed on disk.", note.label()).into();
        view.warning.get_or_insert_with(|| words.clone());
        // The Notes panel beside the page shows the session note's comparison.
        let panel = root.app.sessions.notes_open && !root.app.lookup.open;
        let place = if panel {
            "Choose in Notes"
        } else {
            "Choose in Session"
        };
        let choose = kit::Link::new(element(key, "choose"), place)
            .small()
            .wrap()
            .on_click(tile::on(key, cx, move |root, _, _, cx| {
                if panel {
                    root.app.lookup.open = false;
                    root.app.sessions.notes_open = true;
                    cx.notify();
                } else {
                    root.show_page(crate::Page::Sessions, cx);
                }
            }));
        let words = kit::text(Type::Small, theme::colors().result.warning, words).min_w_0();
        let line = kit::wrapping_row()
            .gap_x(theme::S)
            .child(words)
            .child(choose);
        view.body = in_column(line, view.body);
    }
    view
}

/// The note is there and the heading is not. `add` is none for a note the tile only reads.
fn missing(
    root: &SplatRoot,
    key: &TabKey,
    section: &Section,
    add: Option<bool>,
    name: Option<String>,
    cx: &mut Context<SplatRoot>,
) -> View {
    let place = name.map_or("this session’s note".to_owned(), |name| {
        format!("“{name}”")
    });
    let words = format!("No “{}” heading in {place}.", section.heading);
    let action = match add {
        Some(true) => Some(open_link(
            key,
            section,
            "add-heading",
            "Add the heading",
            cx,
        )),
        Some(false) => Some(
            kit::text(
                Type::Body,
                theme::colors().muted,
                "Splat cannot add it at the note’s end. Add it in the note by hand.",
            )
            .into_any_element(),
        ),
        None => change_section(root, key, cx),
    };
    let action = if add.is_some() && !root.app.screen.temporary() {
        let choose = kit::Link::new(element(key, "choose-heading"), "Choose heading…")
            .on_click(super::super::settings::section_settings(root, key, cx));
        let row = kit::wrapping_row().gap_x(theme::L).children(action);
        Some(row.child(choose).into_any_element())
    } else {
        action
    };
    empty(words.clone(), action).warning(words)
}

fn open_link(
    key: &TabKey,
    section: &Section,
    id: &str,
    label: &'static str,
    cx: &Context<SplatRoot>,
) -> AnyElement {
    let (tab, section) = (key.clone(), section.clone());
    kit::Link::new(element(key, id), label)
        .on_click(tile::on(key, cx, move |root, _, window, cx| {
            open(root, &tab, &section, window, cx);
            cx.notify();
        }))
        .into_any_element()
}

fn open_note(
    key: &TabKey,
    section: &Section,
    draft: Option<NoteDraft>,
    cx: &Context<SplatRoot>,
) -> AnyElement {
    let tip = match draft {
        None => "Read-only section. Open the note in Lookup.",
        Some(NoteDraft::Session(_)) => "Open the note in Session",
        Some(_) => "Open the note in Lookup",
    };
    let (from, section) = (key.clone(), section.clone());
    let press = tile::on(key, cx, move |root, _, window, cx| {
        if let Some((NoteDraft::Session(_), _, found)) = draft_found(root, &from, &section, cx) {
            if let Found::Words(range) = found {
                root.app.sessions.gv_show_in_note(range.start);
            }
            root.show_page(crate::Page::Sessions, cx);
        } else if let Target::Note(path) = &section.target
            && let Some(index) = root.app.lookup.index()
            && let Some(at) = index.at_path(path)
        {
            let to = Destination::Object {
                id: index.items[at].entry.id,
                path: index.items[at].entry.path.clone(),
                heading: Some(section.heading.clone()),
            };
            lookup_for_link(root, &from, window, cx, |root| {
                root.app.lookup.open_destination(&to);
            });
        }
        cx.notify();
    });
    kit::IconButton::new(
        element(key, "open-note"),
        crate::gui::icons::OPEN_OUT,
        "Open note",
    )
    .hint(tip)
    .on_click(press)
    .into_any_element()
}

fn editing(
    root: &mut SplatRoot,
    key: &TabKey,
    (draft, heading): (NoteDraft, String),
    snapshot: Snapshot,
    name: Option<String>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Body {
    use crate::gui::links::{Host, note_links};
    let handle = editor(root, key, draft, &heading, window, cx);
    handle.follow(&snapshot, window, cx);
    let reading = Reading::Pin(NoteId::Draft(draft), heading.clone());
    let scroll = scroll_for(root, key, reading, cx);
    let links = match draft {
        NoteDraft::World { id, .. } => note_links(root, cx, Host::World(id)),
        NoteDraft::Session(id) => note_links(root, cx, Host::Session(Some(id))),
    };
    // Relative links and pasted images start from the note's file.
    let (document, file) = match draft {
        NoteDraft::World { campaign, id } => {
            if handle.focused(window, cx) {
                root.app.world_notes.texts().writing(campaign, id);
            }
            let document = root.app.lookup.index().and_then(|index| {
                let at = index.position(id)?;
                Some(NoteFile::of(&index.items[at].entry))
            });
            let file = document.as_ref().map(|file| file.path().into());
            (document, file)
        }
        NoteDraft::Session(id) => {
            let path = root
                .app
                .sessions
                .gv_note_of(id)
                .map(|note| note.path.clone());
            let document = path
                .as_ref()
                .and_then(|path| sessions::note::document(&root.app.campaigns, path));
            (document, path)
        }
    };
    let (from, origin) = (document.clone(), key.clone());
    let on_link = tile::on(
        key,
        cx,
        move |root: &mut SplatRoot, note: &str, window, cx| {
            lookup_for_link(root, &origin, window, cx, |root| {
                let lookup = &mut root.app.lookup;
                lookup.open_note_link(note, from.as_ref(), &root.ctx);
            });
            cx.notify();
        },
    );
    let (on_edit, edits) = (cx.weak_entity(), key.clone());
    let (on_step, steps) = (cx.weak_entity(), key.clone());
    let mut editor = kit::TileProse::editor(element(key, "note"), snapshot, links)
        .handle(&handle)
        .find(&root.pages.screen.tab(key, cx).find)
        .document(document)
        .name(heading)
        .scroll_in(&scroll)
        .on_note_link(on_link)
        .on_edit(move |edit, base, window, cx| {
            let answer = on_edit.update(cx, |root, cx| {
                let composed = root.pages.screen.composing.as_ref();
                let composed =
                    composed.is_some_and(|held| held.key == edits && held.draft == draft);
                if composed || tile::plays(root, &edits, window, cx) {
                    draft.edited(root, base, edit, cx)
                } else {
                    None
                }
            });
            answer.ok().flatten()
        })
        .on_step(move |back, window, cx| {
            let answer = on_step.update(cx, |root, cx| {
                let plays = tile::plays(root, &steps, window, cx);
                plays.then(|| draft.stepped(root, back, cx)).flatten()
            });
            answer.ok().flatten()
        });
    if let Some(file) = file {
        editor = editor.file(file.as_path().into());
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

/// The id of a part of a tile: the Reader keeps a roll's result by it.
fn element(key: &TabKey, what: &str) -> ElementId {
    ElementId::Name(format!("screen-{}-{what}", key.element_name()).into())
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

/// A keyboard in an editor that is no longer drawn goes to the tile.
fn keyboard_to_tile(
    root: &mut SplatRoot,
    key: &TabKey,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let state = root.pages.screen.tab(key, cx);
    if state.kind.section.editor.take().is_some()
        && state.focus.contains_focused(window, cx)
        && !state.focus.is_focused(window)
    {
        let focus = state.focus.clone();
        window.focus(&focus, cx);
    }
}

const NO_NOTE: &str = "No session note is being played";
const UNSAVED_NOTE: &str = "The note open in Session has unsaved changes.";

pub(super) fn no_session(key: &TabKey, cx: &mut Context<SplatRoot>) -> Body {
    Body::Empty {
        words: NO_NOTE.into(),
        action: Some(open_session(key, cx)),
    }
}

pub(super) fn open_session(key: &TabKey, cx: &mut Context<SplatRoot>) -> AnyElement {
    kit::Link::new(element(key, "open-sessions"), "Open Session")
        .on_click(tile::on(key, cx, |root, _, _, cx| {
            root.show_page(crate::Page::Sessions, cx);
        }))
        .into_any_element()
}

/// A saved path can differ in case or extension, so the link uses the file the index found.
fn show_file(root: &SplatRoot, key: &TabKey, target: &Target) -> Option<AnyElement> {
    let Target::Note(path) = target else {
        return None;
    };
    let index = root.app.lookup.index()?;
    let file = &index.items[index.at_path(path)?].entry.path;
    let path = root.app.campaigns.active_campaign()?.path.join(file);
    let link = kit::OpenFile::Show(path).footer_link(element(key, "show-file"), file);
    Some(link.into_any_element())
}

fn change_section(root: &SplatRoot, key: &TabKey, cx: &Context<SplatRoot>) -> Option<AnyElement> {
    if root.app.screen.temporary() {
        return None;
    }
    let tab = key.clone();
    let link = kit::Link::new(element(key, "change-section"), "Change section…");
    let link = link.on_click(tile::on(key, cx, move |root, _, window, cx| {
        choose_section(root, SectionFor::Change(&tab), window, cx);
    }));
    Some(link.into_any_element())
}

fn stopped(root: &SplatRoot, key: &TabKey, stop: Stop, cx: &mut Context<SplatRoot>) -> View {
    match stop {
        Stop::NoNote => View::body(no_session(key, cx)),
        Stop::Blocked => empty(UNSAVED_NOTE, Some(open_session(key, cx))),
        Stop::WorldConflict(file, name) => {
            let from = key.clone();
            let to = Destination::Object {
                id: file.id(),
                path: file.path().to_owned(),
                heading: None,
            };
            let choose = kit::Link::new(element(key, "choose"), "Choose in Lookup").on_click(
                tile::on(key, cx, move |root, _, window, cx| {
                    lookup_for_link(root, &from, window, cx, |root| {
                        root.app.lookup.open_destination(&to);
                    });
                    cx.notify();
                }),
            );
            let words = format!("“{name}” changed on disk.");
            empty(words, Some(choose.into_any_element()))
        }
        Stop::NoFile(path) => {
            let words = format!("No note at “{path}”.");
            let change = change_section(root, key, cx);
            let action = match copy_draft(root, key, path, cx) {
                Some(copy) => {
                    let column = kit::v_flex().items_start().child(copy).children(change);
                    Some(column.into_any_element())
                }
                None => change,
            };
            empty(words.clone(), action).warning(words)
        }
        Stop::NotOpened(label, path) => {
            let file = path.file_name().unwrap_or_default();
            let file = file.to_string_lossy().into_owned();
            let words = format!("“{label}” could not be opened.");
            let link = kit::OpenFile::Show(path).footer_link(element(key, "show-file"), &file);
            let action = kit::v_flex()
                .items_start()
                .child(kit::secondary_text(file))
                .child(link);
            empty(words.clone(), Some(action.into_any_element())).warning(words)
        }
        Stop::Unreadable(error) => View::body(Body::Missing {
            words: error.into(),
            next: None,
        }),
    }
}

/// The unsaved words of a note whose file is gone.
fn copy_draft(
    root: &SplatRoot,
    key: &TabKey,
    path: String,
    cx: &Context<SplatRoot>,
) -> Option<gpui::Div> {
    let campaign = root.app.campaigns.active_id()?;
    let revision = (root.app.world_notes.texts().waiting_at(campaign, &path)?).revision;
    let tab = root.pages.screen.tab_if(key)?;
    let copied = tab
        .kind
        .section
        .copied
        .as_ref()
        .and_then(|copied| copied.owner());
    let button = kit::Button::quiet(element(key, "copy-draft"), "Copy draft text")
        .copied(copied == Some(&revision));
    let tab = key.clone();
    let copy = button.on_click(tile::on(key, cx, move |root, _, window, cx| {
        if let Some(held) = root.app.world_notes.texts().waiting_at(campaign, &path) {
            let copied = kit::Copied::write(held.revision, held.words.to_string(), window, cx);
            root.pages.screen.tab(&tab, cx).kind.section.copied = Some(copied);
            cx.notify();
        }
    }));
    Some(kit::button::flush_line([copy]))
}

/// The tile's way into its words. A missing heading or first line is a step of the note's own
/// history.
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
    let caret = match found {
        Found::Repeated => return,
        Found::Missing { .. } => {
            let Some((added, caret)) = with_heading(words, &section.heading) else {
                return;
            };
            draft.own(root, added, caret);
            Some(caret)
        }
        Found::Empty { at, line: true } => Some(at),
        Found::Empty { at, line: false } => {
            let mut added = words.to_string();
            added.insert(at, '\n');
            let caret = if at == words.len() { at + 1 } else { at };
            draft.own(root, added, caret);
            Some(caret)
        }
        Found::Words(_) => None,
    };
    write_at(root, key, section, caret, window, cx);
}

/// Give the keyboard to the tile's editor, at `caret`, else where the caret was, else at the end.
fn write_at(
    root: &mut SplatRoot,
    key: &TabKey,
    section: &Section,
    caret: Option<usize>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let Some((draft, snapshot, Found::Words(_) | Found::Empty { line: true, .. })) =
        draft_found(root, key, section, cx)
    else {
        return false;
    };
    let handle = editor(root, key, draft, &section.heading, window, cx);
    handle.follow(&snapshot, window, cx);
    match caret {
        Some(at) => handle.set_caret(at, window, cx),
        None if handle.at_rest(cx) => handle.move_to_end(window, cx),
        None => {}
    }
    handle.focus(window, cx);
    true
}

/// Ctrl+Shift+J: the end of the session log. It changes tabs only for one hidden log.
pub(in crate::gui::pages::screen) fn write_notes(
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
        let selected = super::super::selected(root, &key, tile).map(|s| s.tab().id());
        for tab in tile.tabs().as_slice() {
            if let Kind::Section(section) = tab.kind()
                && section.target == Target::ThisSession
                && HeadingKey::of(&section.heading) == log
            {
                let shown = Some(tab.id()) == selected;
                let list = if shown { &mut visible } else { &mut hidden };
                list.push((key.tab_key(tab), section));
            }
        }
    }
    let switch = visible.is_empty() && hidden.len() == 1;
    for (key, section) in if switch { hidden } else { visible } {
        let Some((_, _, found)) = draft_found(root, &key, section, cx) else {
            continue;
        };
        let to = match found {
            Found::Words(range) => Some(range.end),
            Found::Empty { .. } => None,
            Found::Missing { .. } | Found::Repeated => continue,
        };
        if switch && !tabs::choose(root, &key, window, cx) {
            return false;
        }
        if to.is_some() {
            return write_at(root, &key, section, to, window, cx);
        }
        open(root, &key, section, window, cx);
        return true;
    }
    false
}

/// Ctrl+S in a section tile's editor saves its note.
pub(in crate::gui::pages::screen) fn save_key(
    root: &mut SplatRoot,
    tiles: &[(TileKey, &Tile)],
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    for (key, tile) in tiles {
        let tab = super::super::selected(root, key, tile).map(|selected| selected.tab());
        if let Some(tab) = tab
            && let Kind::Section(section) = tab.kind()
            && let Some(draft) = writing(root, &key.tab_key(tab), section, window, cx)
        {
            draft.save(root);
            return true;
        }
    }
    false
}

/// Enter on the tile itself opens its words.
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
        let why = "This section is read-only. Open the note in Lookup to edit it.";
        root.app.screen.acts.refuse(why);
        cx.notify();
    } else {
        open(root, held, section, window, cx);
    }
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum On {
    ThisSession,
    Note,
}

/// The settings form of a section tile, also kept as a draft on disk.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Settings {
    on: On,
    /// Kept while `This session` is chosen.
    path: String,
    heading: String,
}

/// The note the settings form names, read once for each revision of it.
#[derive(Default)]
pub(crate) struct Offered(Option<(OfTarget, NoteHeadings)>);

type OfTarget = (Target, Result<(NoteId, Revision), Stop>, Option<u64>);

#[derive(Clone)]
pub(in crate::gui::pages::screen) struct NoteHeadings {
    /// The note found, or why there is none.
    pub(in crate::gui::pages::screen) found: SharedString,
    pub(in crate::gui::pages::screen) headings: Option<Rc<Choices>>,
    paths: Vec<String>,
}

/// One row for each heading name, in the order of the note.
#[derive(Default)]
pub(in crate::gui::pages::screen) struct Choices {
    pub(in crate::gui::pages::screen) names: Vec<String>,
    /// The row, and whether several headings have its name.
    rows: HashMap<HeadingKey, (usize, bool)>,
}

impl Choices {
    fn of(headings: &Headings<'_>) -> Self {
        let mut choices = Self::default();
        for heading in headings.iter() {
            let row = choices.rows.entry(heading.key.clone());
            row.and_modify(|(_, repeated)| *repeated = true)
                .or_insert_with(|| {
                    choices.names.push(heading.words.clone());
                    (choices.names.len() - 1, false)
                });
        }
        choices
    }

    pub(in crate::gui::pages::screen) fn blocked(&self, name: &str) -> Option<&'static str> {
        let (_, repeated) = self.rows.get(&HeadingKey::of(name))?;
        repeated.then_some(REPEATED)
    }
}

/// A pin, unlike a new section in settings, must name one heading that exists.
pub(in crate::gui::pages::screen) fn pin_issue(
    root: &mut SplatRoot,
    section: &Section,
) -> Option<&'static str> {
    let Some(choices) = offered(root, section.target.clone()).headings else {
        return Some("Open the note again before pinning this section.");
    };
    if !choices.rows.contains_key(&HeadingKey::of(&section.heading)) {
        return Some(GONE);
    }
    choices.blocked(&section.heading)
}

/// At the click the file, or the unsaved words over it, must still hold the heading.
pub(in crate::gui::pages::screen) fn check_pin(
    root: &mut SplatRoot,
    section: &Section,
) -> Result<(), String> {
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
    pub(in crate::gui::pages::screen) fn draft_words(&self) -> String {
        format!("{}\n{}", self.path, self.heading).trim().to_owned()
    }

    pub(in crate::gui::pages::screen) fn this_session() -> Self {
        Self {
            on: On::ThisSession,
            path: String::new(),
            heading: String::new(),
        }
    }

    pub(in crate::gui::pages::screen) fn of(section: &Section) -> Self {
        let (on, path) = match &section.target {
            Target::ThisSession => (On::ThisSession, String::new()),
            Target::Note(path) => (On::Note, path.clone()),
        };
        Self {
            on,
            path,
            heading: section.heading.clone(),
        }
    }

    fn target(&self) -> Option<Target> {
        let path = self.path.trim();
        match self.on {
            On::ThisSession => Some(Target::ThisSession),
            On::Note => (!path.is_empty()).then(|| Target::Note(path.to_owned())),
        }
    }

    pub(in crate::gui::pages::screen) fn offered(
        &self,
        root: &mut SplatRoot,
    ) -> Option<NoteHeadings> {
        Some(offered(root, self.target()?))
    }

    /// The path of a note that is not there (yet): the ordinary Save does not keep it.
    pub(in crate::gui::pages::screen) fn unresolved(&self, root: &mut SplatRoot) -> Option<String> {
        let missing = self.on == On::Note && self.offered(root)?.headings.is_none();
        missing.then(|| self.path.clone())
    }

    pub(in crate::gui::pages::screen) fn choose(&mut self, name: &str) {
        name.clone_into(&mut self.heading);
    }

    pub(in crate::gui::pages::screen) fn selected_heading(&self, all: &Choices) -> Option<usize> {
        all.rows
            .get(&HeadingKey::of(&self.heading))
            .map(|(row, _)| *row)
    }

    /// The settings to write, with the picked heading or the form's words.
    pub(in crate::gui::pages::screen) fn for_heading(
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

/// Up to four notes whose names match the typed words, by paths that open that exact file.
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
        Err(Stop::WorldConflict(_, name)) => {
            format!("“{name}” changed on disk. Choose in Lookup.")
        }
        Err(Stop::NoFile(_)) => "No note at this path.".into(),
        Err(Stop::Unreadable(error)) => error.clone(),
        Err(Stop::NoNote) => NO_NOTE.into(),
        Err(Stop::Blocked) => UNSAVED_NOTE.into(),
        Err(Stop::NotOpened(label, _)) => format!("“{label}” could not be opened."),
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

/// A handler that changes the section settings of the open form.
fn on_section<E: ?Sized + 'static>(
    root: &SplatRoot,
    cx: &Context<SplatRoot>,
    set: impl Fn(&mut Settings, &E) + 'static,
) -> impl Fn(&E, &mut Window, &mut gpui::App) + 'static {
    on_draft(root, cx, move |draft, event: &E| {
        if let DraftMut::Section(settings) = draft {
            set(settings, event);
        }
    })
}

pub(super) fn settings_form(
    root: &mut SplatRoot,
    settings: &Settings,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let note = settings.on == On::Note;
    let found = settings.offered(root);
    let target = kit::Segmented::new(
        "screen-section-on",
        ["This session", "A note"],
        usize::from(note),
    )
    .on_select(on_section(root, cx, |settings, at: &usize| {
        settings.on = if *at == 1 { On::Note } else { On::ThisSession };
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
            .on_change(on_section(root, cx, |settings, words: &str| {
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
                .on_click(on_section(root, cx, move |settings, _| {
                    settings.path = path.clone();
                }));
            form = form.child(div().pl(theme::S).child(kit::button::line([option])));
        }
    }
    let unresolved = note && found.is_none_or(|note| note.headings.is_none());
    let choices = super::super::settings::headings_button(root, unresolved, cx);
    let heading = kit::TextField::new("screen-section-heading", settings.heading.clone())
        .name("Heading")
        .on_change(on_section(root, cx, |settings, words: &str| {
            words.clone_into(&mut settings.heading);
        }))
        .trailing(choices);
    form = form.child(kit::field("Heading", None, None, heading));
    Some(form.into_any_element())
}
