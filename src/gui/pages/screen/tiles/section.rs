//! The section tile (`docs/design-system.md`, Section tile): the words under one heading, this
//! session's (by its words, in the note of the session being played) or a note's (by its path).
//! Its title is the heading's words; a fixed note's name follows in muted `Small` while the line
//! holds it.
//!
//! - **One more view of the note's one draft.** The body is the note editor (`kit::NoteEditor`)
//!   as a window on the whole note with a start and an end (`NoteModel::window`): the words
//!   under the heading, read again from the words at each change (`unique_section`). The
//!   tile reads and writes the words only through the note's one draft ([`NoteDraft`]): the
//!   Sessions draft for this session's note, World's draft (`world::texts`) for a note of the
//!   campaign. The draft owns the words, their autosave and their one typing history.
//! - **One source for one file** ([`source`]): the note's open draft when there is one (also
//!   for a tile that names the session note's file by its path), else the index's words, else
//!   why there is none. The tile and its settings both read it.
//! - **One body state** ([`BodyState`], moved only by [`body_state`]): what the heading finds
//!   ([`Resolved`], read once per revision of the words and heading) decides it, except while
//!   the DM writes in the tile: the editor stays.
//! - **One editor for one note and one heading** (`Kept::editor`): another note (the next
//!   session) or another heading makes a new one, so no caret is carried from one note into
//!   another; the body's scroll place starts at the top for it.
//! - **A wrong reference stops only this tile**: a note that is gone, a heading that is not
//!   there (`Add the heading`, a text step of the note, only when the note's reading then finds
//!   it), a section with no words yet (`Write here`). A conflict stops saving while the tile
//!   keeps the draft open.
//! - **Keys.** Enter opens the section. Ctrl+Shift+J goes to the end of the session log.
//!   Ctrl+J opens the separate Notes pane.
//!   Ctrl+S saves the note of the tile that has the keyboard (`save_key`).
//! - A session tile shares the draft's edits and history. Its `/` menu acts on the same
//!   draft as the Session page. World notes have no `/` menu.
use super::super::tile::{Body, Room, Stamped, View};
use crate::gui::pages::sessions::planner;
use crate::gui::pages::world::reader::{text_edited, text_stepped};
use crate::gui::theme::Type;
use crate::gui::{SplatRoot, kit, theme};
use crate::lookup::NoteFile;
use crate::screen::{Section, TabKey, Target, Tile, TileKey};
use crate::sessions::{HeadingKey, Headings, SharedHeadings};
use crate::world::texts::{Place, TextState};
use gpui::{Context, ElementId, IntoElement, ParentElement, SharedString, Styled, Window, div};
use splat_content_ui::note_editor::history::{BodyRevision, Edit, Snapshot};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use uuid::Uuid;

/// The note's one draft that a section tile is a view of. The tile reads and writes the note's
/// words only through it: the editor's edits and steps, `Add the heading`, `Write here`, Ctrl+S.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoteDraft {
    /// The Sessions draft of the note of the session being played, by its session. It answers
    /// only while that note is the one open (`Sessions::gv_open_played`).
    Session(Uuid),
    /// The draft of a note of the campaign (`world::texts`), shared with World and Lookup.
    World { campaign: Uuid, id: Uuid },
}

impl NoteDraft {
    /// The draft's words now, with their headings (read once per change of the words).
    fn words(self, root: &SplatRoot) -> Option<(Snapshot, SharedHeadings)> {
        match self {
            Self::Session(session) => (root.app.sessions.gv_selected() == Some(session))
                .then(|| root.app.sessions.gv_note_headings())
                .flatten(),
            Self::World { campaign, id } => root.app.world_notes.texts().headings(campaign, id),
        }
    }

    /// The DM's edit in this tile, from words of revision `base`, and the draft after it. This
    /// session's note takes it as the Sessions note takes every view's edit, `/` menu and all.
    fn edited(
        self,
        root: &mut SplatRoot,
        base: BodyRevision,
        edit: Edit,
        cx: &mut Context<SplatRoot>,
    ) -> Option<kit::EditAnswer> {
        match self {
            Self::Session(session) => (root.app.sessions.gv_selected() == Some(session))
                .then(|| crate::gui::pages::sessions::note_edited(root, edit, base, cx))
                .flatten(),
            Self::World { campaign, id } => {
                text_edited(root, campaign, id, Place::World, base, edit, cx)
            }
        }
    }

    /// Ctrl+Z (`back`) or Ctrl+Y in the tile: a step of the note's one typing history, and the
    /// draft after it.
    fn stepped(
        self,
        root: &mut SplatRoot,
        back: bool,
        cx: &mut Context<SplatRoot>,
    ) -> Option<Snapshot> {
        match self {
            Self::Session(session) => (root.app.sessions.gv_selected() == Some(session))
                .then(|| crate::gui::pages::sessions::note_stepped(root, back, cx))
                .flatten(),
            Self::World { campaign, id } => {
                text_stepped(root, campaign, id, Place::World, back, cx)
            }
        }
    }

    /// The app's own write of the whole words, the caret after it at `caret`: one text step.
    fn own(self, root: &mut SplatRoot, words: String, caret: usize) {
        match self {
            Self::Session(session) => {
                if root.app.sessions.gv_selected() == Some(session) {
                    root.app.sessions.gv_note_own(words, caret);
                }
            }
            Self::World { campaign, id } => {
                root.app
                    .world_notes
                    .texts()
                    .own(campaign, id, Place::World, words, caret)
            }
        }
    }

    /// Ctrl+S: save the note now.
    fn save(self, root: &mut SplatRoot) {
        match self {
            Self::Session(session) => {
                if root.app.sessions.gv_selected() == Some(session) {
                    root.app.sessions.gv_save_note();
                }
            }
            Self::World { campaign, id } => root.app.world_notes.texts().save_now(campaign, id),
        }
    }
}

/// A reader follows the exact file, even when a sync copy shares its ID.
#[derive(Clone, Debug, PartialEq, Eq)]
enum NoteId {
    Draft(NoteDraft),
    Read(NoteFile),
}

/// A pinned heading and a live choice have different identities. In particular,
/// two live headings with the same name have separate places in the outline.
#[derive(PartialEq)]
enum Reading {
    Pin(NoteId, String),
    Live(planner::Scene),
}

/// The words a value was read from: a draft's revision, or the index's load.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Revision {
    Draft(BodyRevision),
    Read(u64),
}

/// What a resolved heading was read from: the note, its words' revision, and the heading.
#[derive(PartialEq)]
struct Of {
    note: NoteId,
    revision: Revision,
    heading: String,
}

crate::view_state! {
    /// What a section tile keeps with its state (`tiles::Kept`): view state only, each value
    /// stamped with what it was made from (`tile::Stamped`), so it reads as nothing once that
    /// changed. The draft owns the words, their autosave and their history; the tile keeps none.
    #[derive(Default)]
    pub(crate) struct Kept {
        /// The editor of the note's one draft under one heading: kept, so a change of grid keeps
        /// its caret, its selection and its scroll place. Another note (the next session) or
        /// another heading reads none, so no caret is carried from one note into another.
        editor: Option<Stamped<(NoteDraft, String), kit::NoteHandle>>,
        /// What the heading finds in the note's words ([`Resolved`]): read once per revision of
        /// the words and heading, never per frame.
        resolved: Option<Stamped<Of, Resolved>>,
        /// A read note's words, made once per draft revision or index load and
        /// shared with each frame's draw.
        text: Option<Stamped<(NoteFile, Revision), SharedString>>,
        /// Receipt for copying a missing note's held words, until the next edit.
        copied: Option<kit::Copied<BodyRevision>>,
        /// The note and heading the body's scroll place belongs to: another starts at the top.
        scroll: Option<Stamped<Reading, ()>>,
    }
}

/// The editor of the note's draft under its heading.
impl super::super::ViewState for Option<Stamped<(NoteDraft, String), kit::NoteHandle>> {}
/// What the heading finds in the note's words.
impl super::super::ViewState for Option<Stamped<Of, Resolved>> {}
impl super::super::ViewState for Option<kit::Copied<BodyRevision>> {}
/// A read note's words, by their revision.
impl super::super::ViewState for Option<Stamped<(NoteFile, Revision), SharedString>> {}
/// The note and heading the scroll place belongs to.
impl super::super::ViewState for Option<Stamped<Reading, ()>> {}

/// A section tile's editor while the input method holds a composition in it: the tile, and the
/// draft and heading the editor is of. The one guard of a composition: while it holds, no event
/// replaces that editor or its draft (a heading gone, a change of the session played, an outside
/// edit of the tile's note or heading in the DM screen file, the session note's file moved). The
/// tile keeps its editor on its draft and heading ([`body_state`]), and Sessions keeps that note
/// open (`Sessions::gv_composing`). When the composition ends, its letters reach the draft
/// through the editor, and only then does the tile follow.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Composing {
    key: TabKey,
    draft: NoteDraft,
    heading: String,
}

impl Composing {
    /// The session whose note it composes in.
    pub(crate) fn session(&self) -> Option<Uuid> {
        match self.draft {
            NoteDraft::Session(session) => Some(session),
            NoteDraft::World { .. } => None,
        }
    }
}

/// Once before drawing, follow the section editor that has the keyboard and
/// keep its draft while it holds a composition.
pub(crate) fn poll_editor(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut gpui::App,
) -> Option<Composing> {
    let loaded = root.pages.screen.loaded.as_ref()?;
    for (key, state) in &loaded.tabs {
        let Some(editor) = state.kind.section.editor.as_ref() else {
            continue;
        };
        let ((draft, heading), handle) = editor.parts();
        if handle.focused(window, cx) {
            root.app.screen.section_editor_opened();
            return handle.composing(window, cx).then(|| Composing {
                key: key.clone(),
                draft: *draft,
                heading: heading.clone(),
            });
        }
    }
    None
}

pub(in crate::gui::pages::screen) fn composing_in(
    root: &SplatRoot,
    key: &TabKey,
    window: &mut Window,
    cx: &mut gpui::App,
) -> bool {
    root.pages
        .screen
        .tab_if(key)
        .and_then(|state| state.kind.section.editor.as_ref())
        .is_some_and(|editor| editor.parts().1.composing(window, cx))
}

/// Tile `key`'s editor of its section's note as it is now, if it has one (tests).
#[cfg(test)]
pub(crate) fn editor_of(
    root: &mut SplatRoot,
    key: &TabKey,
    section: &Section,
) -> Option<kit::NoteHandle> {
    let Source::Draft { draft, .. } = source(root, &section.target) else {
        return None;
    };
    let now = (draft, section.heading.clone());
    root.pages
        .screen
        .tab_if(key)?
        .kind
        .section
        .editor
        .as_ref()?
        .get(&now)
        .cloned()
}

/// A tile's one note source now, by the file its target names ([`source`]).
enum Source {
    /// The live session's checked words in Arrange while Prep has another note open.
    Played { session: Uuid, snapshot: Snapshot },
    /// The note's one draft: the Sessions draft when the file is the note open there (this
    /// session's note, or the same file by its path), World's draft for a world note of the DM's.
    Draft {
        draft: NoteDraft,
        snapshot: Snapshot,
        headings: SharedHeadings,
        /// The note's name, for a tile on a note by its path.
        name: Option<String>,
        notice: Option<Notice>,
    },
    /// Plain campaign notes can have a live draft, but only a reader edits it.
    Read {
        file: NoteFile,
        name: String,
        words: ReadWords,
        notice: Option<Notice>,
    },
    /// No note to show: what is wrong, by name, with recovery actions.
    Stop(Stop),
}

enum Notice {
    Failed(String),
    ReadOnly(&'static str),
    Conflict(NoteFile, String),
}

enum ReadWords {
    Live(Snapshot),
    Indexed {
        index: Arc<crate::lookup::ContentIndex>,
        at: usize,
    },
}

impl ReadWords {
    fn revision(&self) -> Revision {
        match self {
            Self::Live(snapshot) => Revision::Draft(snapshot.revision),
            Self::Indexed { index, .. } => Revision::Read(index.generation()),
        }
    }

    fn body(&self) -> &str {
        match self {
            Self::Live(snapshot) => &snapshot.words,
            Self::Indexed { index, at } => &index.items[*at].entry.body,
        }
    }

    fn headings(&self) -> Arc<Headings<'_>> {
        match self {
            Self::Live(snapshot) => snapshot.headings(),
            Self::Indexed { .. } => Arc::new(crate::sessions::headings(self.body())),
        }
    }
}

impl Source {
    /// The note and the revision of its words.
    fn of(&self) -> Result<(NoteId, Revision), Stop> {
        match self {
            Self::Played { session, snapshot } => Ok((
                NoteId::Draft(NoteDraft::Session(*session)),
                Revision::Draft(snapshot.revision),
            )),
            Self::Draft {
                draft, snapshot, ..
            } => Ok((NoteId::Draft(*draft), Revision::Draft(snapshot.revision))),
            Self::Read { file, words, .. } => Ok((NoteId::Read(file.clone()), words.revision())),
            Self::Stop(stop) => Err(stop.clone()),
        }
    }

    fn choices(&self) -> Option<Rc<Choices>> {
        let choices = match self {
            Self::Played { snapshot, .. } => Choices::of(&snapshot.headings()),
            Self::Draft { headings, .. } => Choices::of(headings),
            Self::Read { words, .. } => Choices::of(&words.headings()),
            Self::Stop(_) => return None,
        };
        Some(Rc::new(choices))
    }
}

/// Why a section tile shows no note.
#[derive(Clone, PartialEq)]
enum Stop {
    /// No session's note is played (a fight is open, or a recording is live, with no note).
    NoNote,
    /// The open note on Sessions holds words that could not be saved: they come first.
    Blocked,
    /// The session's note is the one Sessions opens, and its file could not be opened there (its
    /// properties cannot be read, it holds another session): Sessions owns the file, so no
    /// other draft of it is made, and the tile names it.
    NotOpened {
        label: String,
        path: std::path::PathBuf,
    },
    /// A World note awaits the DM's choice in Lookup.
    WorldConflict(NoteFile, String),
    /// No note at the tile's path.
    NoFile(String),
    /// The note cannot be read.
    Unreadable(String),
}

/// The one note source of `target` now, by file identity: the open draft of that file when
/// there is one (Sessions' note, World's draft), else the index's words, else why there is none.
/// The tile and its settings both read it, so the words shown and the headings offered are of
/// one file. Each step reads a cache made once per change: the played session, the index's map
/// of paths, the session notes' map of ids, the draft's headings.
fn source(root: &mut SplatRoot, target: &Target) -> Source {
    source_while_writing(root, target, None)
}

/// A conflict blocks starting a second editor. Preserve the active editor
/// only while it still addresses the same campaign, note and heading.
fn writing(
    root: &SplatRoot,
    key: &TabKey,
    section: &Section,
    window: &Window,
    cx: &gpui::App,
) -> Option<NoteDraft> {
    let ((draft, heading), handle) = root
        .pages
        .screen
        .tab_if(key)?
        .kind
        .section
        .editor
        .as_ref()?
        .parts();
    (heading == &section.heading && handle.focused(window, cx)).then_some(*draft)
}

fn source_while_writing(
    root: &mut SplatRoot,
    target: &Target,
    writing: Option<NoteDraft>,
) -> Source {
    match target {
        Target::ThisSession if root.pages.screen.mode.last().arranging() => {
            // Opening the live editor here would also change Prep's selection and end its Undo.
            let Some(session) = root.app.sessions.gv_explicit_play() else {
                return Source::Stop(Stop::NoNote);
            };
            if root.app.sessions.gv_selected() == Some(session) {
                return session_source(root, session, None);
            }
            match root.app.sessions.gv_played_snapshot(session) {
                Some(snapshot) => Source::Played { session, snapshot },
                None => Source::Stop(not_opened(root, session)),
            }
        }
        Target::ThisSession => match root.app.sessions.gv_open_played() {
            Some(session) => session_source(root, session, None),
            None => match root.app.sessions.played_session() {
                crate::sessions::page::Played::Session(played)
                    if root.app.sessions.gv_selected() == Some(played) =>
                {
                    // Selected and not open: its file could not be opened.
                    Source::Stop(not_opened(root, played))
                }
                crate::sessions::page::Played::Session(_) => Source::Stop(Stop::Blocked),
                _ => Source::Stop(Stop::NoNote),
            },
        },
        Target::Note(path) => {
            let Some(campaign) = root.app.campaigns.active_campaign() else {
                return Source::Stop(Stop::NoFile(path.clone()));
            };
            let index = root.app.lookup.index();
            let at = index.as_ref().and_then(|index| index.at_path(path));
            // The note open on Sessions, by its file, before the index: its one draft, as in a
            // tile on this session's note. Sessions owns that file: when it could not open it,
            // the tile says so, and reads no other copy of the session's words. The index need
            // not hold it (a file whose properties cannot be read is not in it).
            let file = campaign.path.join(path);
            if let Some(session) = root.app.sessions.gv_selected()
                && let Some(note) = root
                    .app
                    .sessions
                    .gv_note_of(session)
                    .filter(|note| note.path == file)
            {
                let name = match (&index, at) {
                    (Some(index), Some(at)) => index.items[at].entry.name.clone(),
                    _ => note.label(),
                };
                return match root.app.sessions.gv_note_snapshot() {
                    Some(_) => session_source(root, session, Some(name)),
                    None => Source::Stop(not_opened(root, session)),
                };
            }
            let (Some(index), Some(at)) = (index, at) else {
                return Source::Stop(Stop::NoFile(path.clone()));
            };
            let item = &index.items[at];
            let name = item.entry.name.clone();
            let texts = root.app.world_notes.texts();
            let editable = crate::world::edit::editable(item, &index);
            let file = NoteFile::of(&item.entry);
            let view = if editable {
                match texts.view(&campaign, item, Place::World) {
                    Ok(view) => Some(view),
                    Err(error) => return Source::Stop(Stop::Unreadable(error)),
                }
            } else if crate::world::edit::editable_text(item, &index) {
                texts.held_view(&campaign, &file)
            } else {
                None
            };
            let Some(view) = view else {
                return Source::Read {
                    file,
                    name,
                    words: ReadWords::Indexed { index, at },
                    notice: None,
                };
            };
            let draft = NoteDraft::World {
                campaign: campaign.id,
                id: file.id(),
            };
            let notice = match view.state {
                TextState::Conflict { .. } if editable && writing == Some(draft) => {
                    Some(Notice::Conflict(file.clone(), name.clone()))
                }
                TextState::Conflict { .. } => return Source::Stop(Stop::WorldConflict(file, name)),
                TextState::Missing => return Source::Stop(Stop::NoFile(file.path().to_owned())),
                TextState::Failed(reason) => Some(Notice::Failed(reason)),
                TextState::Writing if editable => view.read_only.map(Notice::ReadOnly),
                TextState::Writing => None,
            };
            if !editable {
                return Source::Read {
                    file,
                    name,
                    words: ReadWords::Live(view.snapshot),
                    notice,
                };
            }
            Source::Draft {
                draft,
                headings: view.snapshot.headings(),
                snapshot: view.snapshot,
                name: Some(name),
                notice,
            }
        }
    }
}

/// Use the same label and file for the played note and any tile that names it by path.
fn not_opened(root: &mut SplatRoot, session: Uuid) -> Stop {
    let Some(note) = root.app.sessions.gv_note_of(session) else {
        return Stop::NoNote;
    };
    Stop::NotOpened {
        label: note.label(),
        path: note.path.clone(),
    }
}

/// The Sessions draft of `session`'s note, open now.
fn session_source(root: &mut SplatRoot, session: Uuid, name: Option<String>) -> Source {
    let draft = NoteDraft::Session(session);
    match draft.words(root) {
        Some((snapshot, headings)) => Source::Draft {
            draft,
            snapshot,
            headings,
            name,
            notice: None,
        },
        None => Source::Stop(Stop::NoNote),
    }
}

/// What a heading finds in a note's words: read once per revision of the words and heading
/// (`Kept::resolved`).
#[derive(Clone, Debug, PartialEq)]
enum Resolved {
    /// The tile stores a name, so no one of several matching sections is safe to edit.
    Repeated,
    /// The note has no such heading. `add`: Splat can add it at the note's end, as the note's
    /// own reading then finds it ([`with_heading`]).
    Missing { add: bool },
    /// The heading has no words under it (none, or blank lines only). `Write here` puts the
    /// caret at `at`, after a line break put in there first when `line` is false.
    Empty { at: usize, line: bool },
    /// The bytes the tile shows: the words under the heading, less the blank lines under it.
    Words(std::ops::Range<usize>),
}

const REPEATED: &str = "This heading occurs more than once. Rename it or choose another.";
const GONE: &str = "This heading is gone. Choose another section.";

/// Recheck the same name even for tiles that were saved before the note changed.
fn unique_section(
    headings: &Headings<'_>,
    heading: &str,
) -> Result<Option<crate::sessions::Section>, &'static str> {
    let mut matches = headings.sections(heading);
    let first = matches.next();
    if matches.next().is_some() {
        return Err(REPEATED);
    }
    Ok(first)
}

fn resolve(headings: &Headings<'_>, heading: &str) -> Resolved {
    let words = headings.body();
    let found = match unique_section(headings, heading) {
        Err(_) => return Resolved::Repeated,
        Ok(None) => {
            return Resolved::Missing {
                add: with_heading(words, heading).is_some(),
            };
        }
        Ok(Some(found)) => found,
    };
    if words[found.words.clone()].trim().is_empty() {
        // A blank line under the heading, or the empty last line of a note that ends with its
        // heading: the caret can stand there now.
        let line =
            !found.words.is_empty() || (found.words.start == words.len() && words.ends_with('\n'));
        return Resolved::Empty {
            at: found.words.start,
            line,
        };
    }
    Resolved::Words(shown(words, found.words))
}

/// `words` with `heading` added at their end, and the caret on the line under it: only when the
/// note's own reading (`unique_section`) then finds that heading there. A heading in an open
/// code block, or words a heading line cannot hold, find nothing: the note stays as it is.
fn with_heading(words: &str, heading: &str) -> Option<(String, usize)> {
    let before = if words.is_empty() || words.ends_with("\n\n") {
        ""
    } else if words.ends_with('\n') {
        "\n"
    } else {
        "\n\n"
    };
    let added = format!("{words}{before}## {}\n", heading.trim());
    let caret = added.len();
    unique_section(&crate::sessions::headings(&added), heading)
        .ok()?
        .filter(|found| found.words.start == caret)
        .map(|_| (added, caret))
}

/// The bytes a section tile's window shows of `words`: the words under `heading`, or none when
/// it has no such heading. The editor reads it again at each change of the words.
fn window_of(heading: String) -> splat_content_ui::note_editor::PartRule {
    splat_content_ui::note_editor::PartRule::Bounded(Rc::new(move |words: &str| {
        unique_section(&crate::sessions::headings(words), &heading)
            .ok()
            .flatten()
            .map_or(words.len()..words.len(), |section| {
                shown(words, section.words)
            })
    }))
}

/// The bytes of a section a tile shows: its words less the blank lines under the heading, which
/// would show as a gap above them.
fn shown(words: &str, section: std::ops::Range<usize>) -> std::ops::Range<usize> {
    let blank =
        words[section.clone()].len() - words[section.clone()].trim_start_matches('\n').len();
    let start = if section.start + blank < section.end {
        section.start + blank
    } else {
        section.start
    };
    start..section.end
}

/// What a heading finds in the note's words now: tile `key`'s kept value while the words and
/// the heading are the ones it was read from (`of`), else `read` once, and kept.
fn resolved(
    root: &mut SplatRoot,
    key: &TabKey,
    of: Of,
    read: impl FnOnce() -> Resolved,
    cx: &mut gpui::App,
) -> Resolved {
    let kept = &mut root.pages.screen.tab(key, cx).kind.section;
    if let Some(found) = kept.resolved.as_ref().and_then(|kept| kept.get(&of)) {
        return found.clone();
    }
    let found = read();
    kept.resolved = Some(Stamped::new(of, found.clone()));
    found
}

/// The draft a tile's target names now, its words, and what the heading finds in them; `None`
/// when the source is not a draft.
fn draft_resolved(
    root: &mut SplatRoot,
    key: &TabKey,
    section: &Section,
    cx: &mut gpui::App,
) -> Option<(NoteDraft, Snapshot, Option<String>, Resolved)> {
    let Source::Draft {
        draft,
        snapshot,
        headings,
        name,
        ..
    } = source(root, &section.target)
    else {
        return None;
    };
    let found = draft_found(
        root,
        key,
        &section.heading,
        (draft, &snapshot, &headings),
        cx,
    );
    Some((draft, snapshot, name, found))
}

/// What `heading` finds in a draft's words, by the draft's headings (read once per change of
/// the words), kept by the tile.
fn draft_found(
    root: &mut SplatRoot,
    key: &TabKey,
    heading: &str,
    (draft, snapshot, headings): (NoteDraft, &Snapshot, &Headings<'_>),
    cx: &mut gpui::App,
) -> Resolved {
    let of = Of {
        note: NoteId::Draft(draft),
        revision: Revision::Draft(snapshot.revision),
        heading: heading.to_owned(),
    };
    resolved(root, key, of, || resolve(headings, heading), cx)
}

/// What the tile's body shows now: one state, moved only by [`body_state`].
enum BodyState {
    /// Show the section's words without opening an editor.
    Preview {
        snapshot: Snapshot,
        range: std::ops::Range<usize>,
    },
    /// Two sections have the same name. Open the whole note through its owner.
    Repeated { draft: Option<NoteDraft> },
    /// No note to show.
    Stop(Stop),
    /// The note has no such heading: `Add the heading` on a draft, when Splat can add it.
    Missing {
        draft: Option<NoteDraft>,
        add: bool,
        name: Option<String>,
    },
    /// The heading has no words under it: `Write here` on a draft.
    Empty { draft: Option<NoteDraft> },
    /// The editor on the draft's words under the heading. While the DM writes in the tile it
    /// stays, whatever the words now give the heading (a heading typed on the section's first
    /// line ends the section there): its window keeps the caret's block until the caret leaves.
    Editing {
        draft: NoteDraft,
        snapshot: Snapshot,
        name: Option<String>,
        /// The heading the editor is of: the tile's, or the one a composition holds.
        heading: String,
    },
    /// A note with no draft, read: its file in the index, its words, and the bytes under the
    /// heading.
    Read {
        file: crate::lookup::NoteFile,
        name: String,
        text: SharedString,
        range: std::ops::Range<usize>,
    },
}

/// The tile's body state now: the one move of [`BodyState`]. The source and what the heading
/// finds in it decide it, except while the DM writes in the tile on that draft: then it stays
/// `Editing` until the keyboard leaves the tile or the heading is gone or repeated. An active
/// composition stays until it ends.
fn body_state(
    root: &mut SplatRoot,
    source: Source,
    key: &TabKey,
    section: &Section,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> BodyState {
    // A composition in this tile's editor holds it on its draft and heading, whatever the
    // source or the settings now name ([`Composing`]), while that draft answers.
    if let Some(held) = root
        .pages
        .screen
        .composing
        .clone()
        .filter(|held| held.key == *key)
    {
        let same = matches!(&source, Source::Draft { draft, .. } if *draft == held.draft);
        if !(same && held.heading == section.heading)
            && let Some((snapshot, _)) = held.draft.words(root)
        {
            let name = match &source {
                Source::Draft { name, .. } if same => name.clone(),
                _ => None,
            };
            return BodyState::Editing {
                draft: held.draft,
                snapshot,
                name,
                heading: held.heading,
            };
        }
    }
    let (draft, snapshot, name, found) = match source {
        Source::Stop(stop) => return BodyState::Stop(stop),
        Source::Played { session, snapshot } => {
            let found = draft_found(
                root,
                key,
                &section.heading,
                (NoteDraft::Session(session), &snapshot, &snapshot.headings()),
                cx,
            );
            return read_only(found, None, |range| BodyState::Preview { snapshot, range });
        }
        Source::Read {
            file, name, words, ..
        } => return read_state(root, key, section, (file, name, words), cx),
        Source::Draft {
            draft,
            snapshot,
            headings,
            name,
            ..
        } => {
            let found = draft_found(
                root,
                key,
                &section.heading,
                (draft, &snapshot, &headings),
                cx,
            );
            (draft, snapshot, name, found)
        }
    };
    // The DM writes in the tile: its editor of this draft and heading is kept, and the keyboard
    // is inside the tile but not on the tile itself (in the editor, or in the editor's `/` menu).
    // A heading that is gone ends it (the tile says so), but not while the input method holds a
    // composition in the editor: the editor is the composition's one owner, and its letters
    // reach the draft only when it ends, through that editor, where the DM composed them. A
    // reload never makes the tile a new editor (it is kept by its draft and heading), so the
    // composition stays in the view it began in.
    let of = (draft, section.heading.clone());
    let editor = root
        .pages
        .screen
        .tab_if(key)
        .and_then(|state| state.kind.section.editor.as_ref())
        .and_then(|editor| editor.get(&of))
        .cloned();
    // The editor's own focus counts too: an editor given the keyboard before it is drawn is not
    // in the tile's focus tree yet.
    let writing = editor.as_ref().is_some_and(|handle| {
        handle.focused(window, cx)
            || root.pages.screen.tab_if(key).is_some_and(|state| {
                state.focus.contains_focused(window, cx) && !state.focus.is_focused(window)
            })
    });
    let composing = writing
        && editor
            .as_ref()
            .is_some_and(|handle| handle.composing(window, cx));
    match found {
        Resolved::Repeated if !composing => BodyState::Repeated { draft: Some(draft) },
        Resolved::Missing { add } if !composing => BodyState::Missing {
            draft: Some(draft),
            add,
            name,
        },
        Resolved::Empty { .. } if !writing => BodyState::Empty { draft: Some(draft) },
        _ => BodyState::Editing {
            draft,
            snapshot,
            name,
            heading: section.heading.clone(),
        },
    }
}

/// Resolve and draw from the same revision, including after an edit or Undo.
fn read_state(
    root: &mut SplatRoot,
    key: &TabKey,
    section: &Section,
    (file, name, words): (NoteFile, String, ReadWords),
    cx: &mut gpui::App,
) -> BodyState {
    let revision = words.revision();
    let of = Of {
        note: NoteId::Read(file.clone()),
        revision,
        heading: section.heading.clone(),
    };
    let found = resolved(
        root,
        key,
        of,
        || resolve(&words.headings(), &section.heading),
        cx,
    );
    read_only(found, Some(name.clone()), |range| {
        let stamp = (file.clone(), revision);
        let kept = &mut root.pages.screen.tab(key, cx).kind.section.text;
        let text = match kept.as_ref().and_then(|kept| kept.get(&stamp)) {
            Some(text) => text.clone(),
            None => {
                let text = SharedString::from(words.body());
                *kept = Some(Stamped::new(stamp, text.clone()));
                text
            }
        };
        BodyState::Read {
            text,
            file,
            name,
            range,
        }
    })
}

fn read_only(
    found: Resolved,
    name: Option<String>,
    read: impl FnOnce(std::ops::Range<usize>) -> BodyState,
) -> BodyState {
    match found {
        Resolved::Repeated => BodyState::Repeated { draft: None },
        Resolved::Words(range) => read(range),
        Resolved::Missing { .. } => BodyState::Missing {
            draft: None,
            add: false,
            name,
        },
        Resolved::Empty { .. } => BodyState::Empty { draft: None },
    }
}

/// The body's scroll place, for the note and heading it shows: another note or heading starts
/// at the top.
fn scroll_for(
    root: &mut SplatRoot,
    key: &TabKey,
    now: Reading,
    cx: &mut gpui::App,
) -> gpui::ScrollHandle {
    let state = root.pages.screen.tab(key, cx);
    if state
        .kind
        .section
        .scroll
        .as_ref()
        .and_then(|kept| kept.get(&now))
        .is_none()
    {
        state
            .body
            .set_offset(gpui::point(gpui::px(0.0), gpui::px(0.0)));
        state.kind.section.scroll = Some(Stamped::new(now, ()));
    }
    state.body.clone()
}

/// Live and pinned readers share the tile's scroll lane, table width and link routing.
/// The session still handles its own Timeline links and reports unresolved names.
fn reader(
    root: &mut SplatRoot,
    key: &TabKey,
    reading: Reading,
    text: kit::TileProse,
    body: std::ops::Range<usize>,
    cx: &mut Context<SplatRoot>,
) -> gpui::AnyElement {
    use crate::lookup::card::Destination;
    let live = matches!(reading, Reading::Live(_));
    let scroll = scroll_for(root, key, reading, cx);
    let origin = key.clone();
    text.find(&root.pages.screen.tab(key, cx).find).section(
        body,
        &scroll,
        super::super::tile::on(root, key, cx, move |root, to: &Destination, window, cx| {
            if live && matches!(to, Destination::Timeline(_) | Destination::Nothing { .. }) {
                root.app.sessions.gv_open_destination(to);
            } else {
                super::super::lookup_for_link(root, &origin, window, cx, |root| {
                    root.app.lookup.open_destination(to);
                    root.ctx.request_repaint();
                });
            }
            cx.notify();
        }),
    )
}

/// A press comes from Markdown after it checked the item against the latest words.
fn tick_scene(
    root: &mut SplatRoot,
    session: Uuid,
    revision: BodyRevision,
    act: kit::markdown::TaskAct,
    cx: &mut Context<SplatRoot>,
) {
    use splat_content_ui::note_editor::history::Exact;
    let sessions = &mut root.app.sessions;
    let Some(seen) = sessions
        .gv_played_snapshot(session)
        .filter(|s| s.revision == revision)
    else {
        return;
    };
    // When Prep was showing a different note, opening the live editor creates
    // a new revision. The bytes must still be the ones the reader checked.
    if sessions.gv_open_played() != Some(session) || sessions.gv_conflict() {
        return;
    }
    let Some(now) = sessions
        .gv_note_snapshot()
        .filter(|s| s.revision == revision || s.words == seen.words)
    else {
        return;
    };
    let edit = Edit::Exact(Exact::SetTask {
        at: act.at(),
        done: !act.done(),
    });
    if let Some(answer) = NoteDraft::Session(session).edited(root, now.revision, edit, cx)
        && answer.now.revision != now.revision
        && let Some(loaded) = &mut root.pages.screen.loaded
    {
        loaded.task = Some(answer.now.revision);
    }
}

/// Current section follows the live draft. It has no pin or editor.
pub(super) fn current_scene(
    root: &mut SplatRoot,
    room: &Room,
    cx: &mut Context<SplatRoot>,
) -> View {
    let section = match planner::live_section(root, cx) {
        Ok(section) => section,
        Err(planner::LiveIssue::NoSession) => return stopped(root, &room.key, Stop::NoNote, cx),
        Err(planner::LiveIssue::Note(words)) => {
            return View::body(Body::Empty {
                words: words.into(),
                action: Some(open_session(root, &room.key, cx)),
            });
        }
        Err(planner::LiveIssue::Choice(words)) => {
            return View::body(Body::Empty {
                words: words.into(),
                action: None,
            });
        }
    };
    if room.arranging {
        return View::body(Body::Content(room.preview(&section.words[section.body])));
    }
    // A new session can start with the same template. Its rolls and folds are its own.
    let id = element(&room.key, &format!("scene-{}", section.scene.session));
    let mut prose = kit::TileProse::new(id, section.words);
    if let Some(note) = root.app.sessions.gv_note_of(section.scene.session)
        && let Some(file) =
            crate::gui::pages::sessions::note::document(&root.app.campaigns, &note.path)
    {
        prose = prose.note(note.label(), file);
    }
    let session = section.scene.session;
    let revision = section.revision;
    let tick = super::super::tile::on(
        root,
        &room.key,
        cx,
        move |root, act: &kit::markdown::TaskAct, _, cx| {
            tick_scene(root, session, revision, *act, cx);
        },
    );
    let prose = prose.on_task_press(move |act, window, cx| tick(&act, window, cx));
    let text = reader(
        root,
        &room.key,
        Reading::Live(section.scene),
        prose,
        section.body,
        cx,
    );
    let title = kit::target(
        kit::text::one_line(Type::Strong, theme::colors().text, section.label.clone())
            .min_w_0()
            .flex_1(),
        format!("Current scene · {}", section.label),
    );
    let mut header = kit::h_flex().gap(theme::S).child(title);
    if root
        .pages
        .screen
        .loaded
        .as_ref()
        .and_then(|loaded| loaded.task)
        == Some(revision)
    {
        let undo = kit::Undo::new(
            &super::super::tile::scope(&room.key),
            None,
            kit::Button::quiet(element(&room.key, "undo-task"), "Undo")
                .name("Undo task")
                .density(theme::Density::Read),
            super::super::tile::on_act(root, &room.key, cx, move |root, _, cx| {
                if root
                    .app
                    .sessions
                    .gv_played_snapshot(session)
                    .is_some_and(|s| s.revision == revision)
                {
                    NoteDraft::Session(session).stepped(root, true, cx);
                }
            }),
        )
        .fixed_width();
        header = header.child(undo);
    }
    let mut column = kit::v_flex().gap(theme::XS).child(header).child(text);
    if let Some(reminder) = section.reminder {
        column = column.child(kit::rule()).child(reminder);
    }
    View::body(Body::Content(column.into_any_element()))
}

/// The pinned Section tile.
pub(super) fn view(
    root: &mut SplatRoot,
    section: &Section,
    room: &Room,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> View {
    let active = writing(root, &room.key, section, window, cx);
    let mut current = source_while_writing(root, &section.target, active);
    // A composition still shows the preceding note until it lands.
    let held_elsewhere = root.pages.screen.composing.as_ref().is_some_and(|held| {
        held.key == room.key
            && !matches!(&current, Source::Draft { draft, .. } if *draft == held.draft)
    });
    let notice = match &mut current {
        _ if held_elsewhere => None,
        Source::Draft { notice, .. } | Source::Read { notice, .. } => notice.take(),
        _ => None,
    };
    let state = body_state(root, current, &room.key, section, window, cx);
    // The editor is drawn only while the state is `Editing`: a keyboard it had goes to the tile.
    if !room.arranging && !matches!(state, BodyState::Editing { .. }) {
        keyboard_to_tile(root, &room.key, window, cx);
    }
    let at = |what: &str| element(&room.key, what);
    // The draft the tile actually shows, including one held by a composition.
    let draft = match &state {
        BodyState::Editing { draft, .. } => Some(*draft),
        BodyState::Repeated { draft, .. }
        | BodyState::Missing { draft, .. }
        | BodyState::Empty { draft, .. } => *draft,
        BodyState::Stop(_) | BodyState::Read { .. } | BodyState::Preview { .. } => None,
    };
    let read_only = matches!(state, BodyState::Read { .. });
    let populated = matches!(state, BodyState::Read { .. } | BodyState::Editing { .. });
    let mut view = match state {
        BodyState::Stop(stop) => stopped(root, &room.key, stop, cx),
        BodyState::Repeated { .. } => View {
            actions: Vec::new(),
            warning: Some(REPEATED.into()),
            body: Body::Empty {
                words: REPEATED.into(),
                action: match draft {
                    Some(NoteDraft::Session(_)) => Some(open_session(root, &room.key, cx)),
                    _ => show_file(root, &room.key, &section.target),
                },
            },
        },
        BodyState::Missing { add, name, .. } => {
            let place = match &name {
                Some(name) => format!("“{name}”"),
                None => "this session’s note".to_owned(),
            };
            let action = match (draft.is_some(), add) {
                (true, true) => {
                    let (id, heading) = (room.key.clone(), section.clone());
                    Some(
                        kit::Link::new(at("add-heading"), "Add the heading")
                            .on_click(super::super::tile::on(
                                root,
                                &room.key,
                                cx,
                                move |root, _, window, cx| {
                                    open(root, &id, &heading, window, cx);
                                    cx.notify();
                                },
                            ))
                            .into_any_element(),
                    )
                }
                // The note's own reading would not find the heading at its end (an open code
                // block, a heading's words a line cannot hold): the note stays as it is.
                (true, false) => Some(
                    kit::text(
                        Type::Body,
                        theme::colors().muted,
                        "Splat cannot add it at the note’s end. Add it in the note by hand.",
                    )
                    .into_any_element(),
                ),
                (false, _) => change_section(root, &room.key, cx),
            };
            let action = if draft.is_some() && !root.app.screen.temporary() {
                let choose = kit::Link::new(at("choose-heading"), "Choose heading…").on_click(
                    super::super::settings::section_settings(root, &room.key, cx),
                );
                Some(
                    kit::wrapping_row()
                        .gap_x(theme::L)
                        .children(action)
                        .child(choose)
                        .into_any_element(),
                )
            } else {
                action
            };
            // The note is there and the heading is not: a wrong reference, so the title line
            // has its warning mark; the body keeps its way to mend it.
            let words: gpui::SharedString =
                format!("No “{}” heading in {place}.", section.heading).into();
            View {
                actions: Vec::new(),
                warning: Some(words.clone()),
                body: Body::Empty { words, action },
            }
        }
        BodyState::Empty { .. } => {
            let action = draft.map(|_| {
                let (id, heading) = (room.key.clone(), section.clone());
                kit::Link::new(at("write-here"), "Write here")
                    .on_click(super::super::tile::on(
                        root,
                        &room.key,
                        cx,
                        move |root, _, window, cx| {
                            open(root, &id, &heading, window, cx);
                            cx.notify();
                        },
                    ))
                    .into_any_element()
            });
            View {
                actions: Vec::new(),
                warning: None,
                body: Body::Empty {
                    words: if draft.is_some() {
                        format!("Nothing under “{}” yet.", section.heading)
                    } else {
                        format!("Nothing under “{}”. Read-only.", section.heading)
                    }
                    .into(),
                    action: action.or_else(|| change_section(root, &room.key, cx)),
                },
            }
        }
        BodyState::Preview { snapshot, range } => {
            return View::body(Body::Content(room.preview(&snapshot.words[range])));
        }
        BodyState::Read { text, range, .. } if room.arranging => {
            return View::body(Body::Content(room.preview(&text[range])));
        }
        BodyState::Editing {
            draft,
            snapshot,
            heading,
            ..
        } if room.arranging => {
            // Use the draft's cached section bounds. No editor, focus, history or
            // composition is attached to the preview.
            let words = draft.words(root).and_then(|(_, headings)| {
                match draft_found(root, &room.key, &heading, (draft, &snapshot, &headings), cx) {
                    Resolved::Words(range) => Some(&snapshot.words[range]),
                    _ => None,
                }
            });
            return View::body(Body::Content(room.preview(words.unwrap_or_default())));
        }
        BodyState::Read {
            file,
            name,
            text,
            range,
        } => {
            let text = reader(
                root,
                &room.key,
                Reading::Pin(NoteId::Read(file.clone()), section.heading.clone()),
                kit::TileProse::new(element(&room.key, "text"), text).note(name.clone(), file),
                range,
                cx,
            );
            View {
                actions: Vec::new(),
                warning: None,
                body: Body::Content(text),
            }
        }
        BodyState::Editing {
            draft,
            snapshot,
            name,
            heading,
        } => editing(root, room, (draft, snapshot, name, heading), window, cx),
    };
    if populated && !room.arranging && !matches!(notice, Some(Notice::Conflict(..))) {
        let from = room.key.clone();
        let target = section.clone();
        let name = "Open note";
        let tip = if read_only {
            "Read-only section. Open the note in Lookup."
        } else if matches!(draft, Some(NoteDraft::Session(_))) {
            "Open the note in Session"
        } else {
            "Open the note in Lookup"
        };
        view.actions.insert(
            0,
            kit::IconButton::new(at("open-note"), crate::gui::icons::OPEN_OUT, name)
                .hint(tip)
                .on_click(super::super::tile::on(
                    root,
                    &room.key,
                    cx,
                    move |root, _, window, cx| {
                        match source(root, &target.target) {
                            Source::Draft {
                                draft: NoteDraft::Session(id),
                                ..
                            } => {
                                if root.app.sessions.gv_selected() == Some(id) {
                                    if let Some((_, _, _, Resolved::Words(range))) =
                                        draft_resolved(root, &from, &target, cx)
                                    {
                                        root.app.sessions.gv_show_in_note(range.start);
                                    }
                                    root.show_page(crate::Page::Sessions, cx);
                                }
                            }
                            other => {
                                let id = match other {
                                    Source::Read { file, .. } => file.id(),
                                    Source::Draft {
                                        draft: NoteDraft::World { id, .. },
                                        ..
                                    } => id,
                                    _ => return,
                                };
                                if let Target::Note(path) = &target.target
                                    && let Some(index) = root.app.lookup.index()
                                    && let Some(at) = index.at_path(path)
                                    && index.items[at].entry.id == id
                                {
                                    let to = crate::lookup::card::Destination::Object {
                                        id,
                                        path: index.items[at].entry.path.clone(),
                                        heading: Some(target.heading.clone()),
                                    };
                                    super::super::lookup_for_link(
                                        root,
                                        &from,
                                        window,
                                        cx,
                                        |root| {
                                            root.app.lookup.open_destination(&to);
                                        },
                                    );
                                }
                            }
                        }
                        cx.notify();
                    },
                ))
                .into_any_element(),
        );
    }
    if !room.arranging
        && let Some(notice) = notice
    {
        let message = match notice {
            Notice::Conflict(file, name) => {
                view.warning = Some(format!("“{name}” changed on disk.").into());
                let review = stopped(root, &room.key, Stop::WorldConflict(file, name), cx);
                super::super::tile::body(review.body)
            }
            Notice::ReadOnly(words) => {
                view.warning = Some(words.into());
                kit::Message::new(kit::Tone::Warning, words)
                    .small()
                    .into_any_element()
            }
            Notice::Failed(reason) => {
                let retry = if populated && draft.is_some() {
                    "Retry with Ctrl+S in the note."
                } else {
                    "Retry with Ctrl+S in World or Lookup."
                };
                let words: SharedString = format!("{reason} {retry}").into();
                view.warning = Some(words.clone());
                kit::Message::new(kit::Tone::Error, words)
                    .small()
                    .into_any_element()
            }
        };
        view.body = Body::Content(
            kit::v_flex()
                .child(message)
                .child(super::super::tile::body(view.body))
                .into_any_element(),
        );
    }
    if !room.arranging
        && let Some(NoteDraft::Session(session)) = draft
        && root.app.sessions.gv_conflict()
        && let Some(note) = root.app.sessions.gv_note_of(session)
    {
        let words: SharedString = format!("“{}” changed on disk.", note.label()).into();
        view.warning.get_or_insert_with(|| words.clone());
        let panel = notes_panel_shown(root);
        let label = if panel {
            "Choose in Notes"
        } else {
            "Choose in Session"
        };
        let choose =
            kit::Link::new(at("choose"), label)
                .small()
                .wrap()
                .on_click(super::super::tile::on(
                    root,
                    &room.key,
                    cx,
                    move |root, _, _, cx| {
                        if panel {
                            root.app.lookup.open = false;
                            root.app.sessions.notes_open = true;
                            cx.notify();
                        } else {
                            root.show_page(crate::Page::Sessions, cx);
                        }
                    },
                ));
        // Let the warning scroll with the text in a short tile. The title keeps its mark.
        let warning = kit::wrapping_row()
            .gap_x(theme::S)
            .child(kit::text(Type::Small, theme::colors().result.warning, words).min_w_0())
            .child(choose);
        view.body = Body::Content(
            kit::v_flex()
                .child(warning)
                .child(super::super::tile::body(view.body))
                .into_any_element(),
        );
    }
    view
}

/// The tile's editor on the note's one draft (`BodyState::Editing`).
fn editing(
    root: &mut SplatRoot,
    room: &Room,
    (draft, snapshot, name, heading): (NoteDraft, Snapshot, Option<String>, String),
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> View {
    let handle = editor(root, &room.key, draft, &heading, window, cx);
    handle.follow(&snapshot, window, cx);
    let focused = handle.focused(window, cx);
    if let (true, NoteDraft::World { campaign, id }) = (focused, draft) {
        root.app.world_notes.texts().writing(campaign, id);
    }
    let scroll = scroll_for(
        root,
        &room.key,
        Reading::Pin(NoteId::Draft(draft), heading.clone()),
        cx,
    );
    let (on_edit, on_step) = (cx.weak_entity(), cx.weak_entity());
    let edits = room.key.clone();
    let presentation = super::super::tabs::presentation(root, &room.key).expect("selected editor");
    let steps = presentation.clone();
    // Resolve relative links from the same file as the full editor.
    let note_file = match draft {
        NoteDraft::World { id, .. } => root.app.lookup.index().and_then(|index| {
            let at = index.position(id)?;
            Some(crate::lookup::NoteFile::of(&index.items[at].entry))
        }),
        NoteDraft::Session(id) => root.app.sessions.gv_note_of(id).and_then(|note| {
            crate::gui::pages::sessions::note::document(&root.app.campaigns, &note.path)
        }),
    };
    let from = note_file.clone();
    let origin = room.key.clone();
    let mut editor = kit::TileProse::editor(
        element(&room.key, "note"),
        snapshot,
        crate::gui::links::note_links(
            root,
            cx,
            match draft {
                NoteDraft::World { id, .. } => crate::gui::links::Host::World(id),
                NoteDraft::Session(id) => crate::gui::links::Host::Session(Some(id)),
            },
        ),
    )
    .handle(&handle)
    .find(&root.pages.screen.tab(&room.key, cx).find)
    .document(note_file.clone())
    .name(heading.clone())
    .scroll_in(&scroll)
    .on_note_link(super::super::tile::on(
        root,
        &room.key,
        cx,
        move |root: &mut SplatRoot, note: &str, window, cx| {
            super::super::lookup_for_link(root, &origin, window, cx, |root| {
                root.app
                    .lookup
                    .open_note_link(note, from.as_ref(), &root.ctx);
            });
            cx.notify();
        },
    ))
    .on_edit(move |edit, base, window, cx| {
        on_edit
            .update(cx, |root, cx| {
                let live = super::super::tile::plays_on(root, window, cx, edits.grid())
                    && presentation.is_current(root);
                let composed_here = root
                    .pages
                    .screen
                    .composing
                    .as_ref()
                    .is_some_and(|held| held.key == edits && held.draft == draft);
                (live || composed_here)
                    .then(|| draft.edited(root, base, edit, cx))
                    .flatten()
            })
            .ok()
            .flatten()
    })
    .on_step(move |back, window, cx| {
        on_step
            .update(cx, |root, cx| {
                let live = super::super::tile::plays_on(root, window, cx, steps.key().grid())
                    && steps.is_current(root);
                live.then(|| draft.stepped(root, back, cx)).flatten()
            })
            .ok()
            .flatten()
    });
    // The next session starts with its own rolls.
    if let NoteDraft::Session(session) = draft {
        editor = editor.rolls_of(session);
    }
    // The note's file, where a pasted or dropped image is saved beside (`NoteEditor::file`).
    let file: Option<std::rc::Rc<std::path::Path>> = match draft {
        NoteDraft::Session(session) => root
            .app
            .sessions
            .gv_note_of(session)
            .map(|note| note.path.as_path().into()),
        NoteDraft::World { .. } => note_file
            .as_ref()
            .map(|file| std::path::Path::new(file.path()).into()),
    };
    if let Some(file) = file {
        editor = editor.file(file);
    }
    if let (NoteDraft::World { .. }, Some(name)) = (draft, name) {
        editor = editor
            .entry(name)
            .managed(crate::world::texts::managed_block);
    }
    View {
        actions: Vec::new(),
        warning: None,
        body: Body::Content(div().relative().child(editor).into_any_element()),
    }
}

/// The element id of a part of the tile `key` names: a tile's id is its own only inside its
/// grid. The Reader keeps a roll's result by it, so each tile on a table keeps its own.
fn element(key: &TabKey, what: &str) -> ElementId {
    ElementId::Name(format!("screen-{}-{what}", key.element_name()).into())
}

/// The tile's editor of `draft` under `heading`: the one kept with the tile while it is of them,
/// else a new one.
fn editor(
    root: &mut SplatRoot,
    id: &TabKey,
    draft: NoteDraft,
    heading: &str,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> kit::NoteHandle {
    let of = (draft, heading.to_owned());
    let kept = &mut root.pages.screen.tab(id, cx).kind.section;
    if let Some(handle) = kept.editor.as_ref().and_then(|editor| editor.get(&of)) {
        return handle.clone();
    }
    let handle = kit::NoteHandle::part("", window_of(heading.to_owned()), window, cx);
    kept.editor = Some(Stamped::new(of, handle.clone()));
    handle
}

/// While the tile's editor is not drawn, a keyboard it had goes to the tile, and the editor
/// goes.
fn keyboard_to_tile(
    root: &mut SplatRoot,
    id: &TabKey,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let state = root.pages.screen.tab(id, cx);
    // A disappearing editor can take its picker or a conflict link with it.
    if state.kind.section.editor.take().is_some()
        && state.focus.contains_focused(window, cx)
        && !state.focus.is_focused(window)
    {
        let focus = state.focus.clone();
        window.focus(&focus, cx);
    }
}

/// Whether the Notes panel is beside the page now: it shows the session note's comparison.
fn notes_panel_shown(root: &SplatRoot) -> bool {
    root.app.sessions.notes_open && root.app.page != crate::Page::Sessions && !root.app.lookup.open
}

const NO_NOTE: &str = "No session note is being played";
const UNSAVED_NOTE: &str = "The note open in Session has unsaved changes.";

/// Every tile that follows play offers one route back to Session.
pub(super) fn no_session(root: &SplatRoot, id: &TabKey, cx: &mut Context<SplatRoot>) -> Body {
    Body::Empty {
        words: NO_NOTE.into(),
        action: Some(open_session(root, id, cx)),
    }
}

/// Return to the Session page without replacing the note open there.
pub(super) fn open_session(
    root: &SplatRoot,
    id: &TabKey,
    cx: &mut Context<SplatRoot>,
) -> gpui::AnyElement {
    kit::Link::new(element(id, "open-sessions"), "Open Session")
        .on_click(super::super::tile::on(root, id, cx, |root, _, _, cx| {
            root.show_page(crate::Page::Sessions, cx);
        }))
        .into_any_element()
}

/// A saved path can omit the extension or use another case. Use the file the index found.
fn show_file(root: &SplatRoot, id: &TabKey, target: &Target) -> Option<gpui::AnyElement> {
    let Target::Note(path) = target else {
        return None;
    };
    let index = root.app.lookup.index()?;
    let file = &index.items[index.at_path(path)?].entry.path;
    let path = root.app.campaigns.active_campaign()?.path.join(file);
    Some(
        kit::OpenFile::Show(path)
            .footer_link(element(id, "show-file"), file)
            .into_any_element(),
    )
}

/// A missing note or heading can be fixed here, unless the grid is temporary.
fn change_section(
    root: &SplatRoot,
    key: &TabKey,
    cx: &Context<SplatRoot>,
) -> Option<gpui::AnyElement> {
    if root.app.screen.temporary() {
        return None;
    }
    let selected = key.clone();
    Some(
        kit::Link::new(element(key, "change-section"), "Change section…")
            .on_click(super::super::tile::on(
                root,
                key,
                cx,
                move |root, _, window, cx| {
                    use super::super::settings::{SectionFor, choose_section};
                    choose_section(root, SectionFor::Change(&selected), window, cx);
                },
            ))
            .into_any_element(),
    )
}

/// The body of a tile that shows no note.
fn stopped(root: &SplatRoot, id: &TabKey, stop: Stop, cx: &mut Context<SplatRoot>) -> View {
    let at = |what: &str| element(id, what);
    let body = match stop {
        Stop::NoNote => no_session(root, id, cx),
        Stop::Blocked => Body::Empty {
            words: UNSAVED_NOTE.into(),
            action: Some(open_session(root, id, cx)),
        },
        Stop::WorldConflict(file, name) => {
            let from = id.clone();
            let to = crate::lookup::card::Destination::Object {
                id: file.id(),
                path: file.path().to_owned(),
                heading: None,
            };
            let action = kit::Link::new(at("choose"), "Choose in Lookup")
                .on_click(super::super::tile::on(
                    root,
                    id,
                    cx,
                    move |root, _, window, cx| {
                        super::super::lookup_for_link(root, &from, window, cx, |root| {
                            root.app.lookup.open_destination(&to);
                        });
                        cx.notify();
                    },
                ))
                .into_any_element();
            Body::Empty {
                words: format!("“{name}” changed on disk.").into(),
                action: Some(action),
            }
        }
        Stop::NoFile(path) => {
            let words: SharedString = format!("No note at “{path}”.").into();
            let change = change_section(root, id, cx);
            let action = if let Some(campaign) = root.app.campaigns.active_id()
                && let Some(held) = root.app.world_notes.texts().waiting_at(campaign, &path)
            {
                let revision = held.revision;
                let copied = root
                    .pages
                    .screen
                    .tab_if(id)
                    .and_then(|tab| tab.kind.section.copied.as_ref()?.owner())
                    == Some(&revision);
                let key = id.clone();
                let copy = kit::Button::quiet(at("copy-draft"), "Copy draft text")
                    .copied(copied)
                    .on_click(super::super::tile::on(
                        root,
                        id,
                        cx,
                        move |root, _, window, cx| {
                            if root.app.campaigns.active_id() == Some(campaign)
                                && let Some(now) =
                                    root.app.world_notes.texts().waiting_at(campaign, &path)
                                && now.revision == revision
                            {
                                let receipt =
                                    kit::Copied::write(revision, now.words.to_string(), window, cx);
                                root.pages.screen.tab(&key, cx).kind.section.copied = Some(receipt);
                                cx.notify();
                            }
                        },
                    ));
                Some(
                    kit::v_flex()
                        .items_start()
                        .child(kit::button::flush_line([copy]))
                        .children(change)
                        .into_any_element(),
                )
            } else {
                change
            };
            return View::body(Body::Empty {
                words: words.clone(),
                action,
            })
            .warning(words);
        }
        Stop::NotOpened { label, path } => {
            let file = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let words: SharedString = format!("“{label}” could not be opened.").into();
            let action = kit::v_flex()
                .items_start()
                .child(kit::secondary_text(file.clone()))
                .child(kit::OpenFile::Show(path).footer_link(at("show-file"), &file));
            return View::body(Body::Empty {
                words: words.clone(),
                action: Some(action.into_any_element()),
            })
            .warning(words);
        }
        Stop::Unreadable(error) => Body::Missing {
            words: error.into(),
            next: None,
        },
    };
    View::body(body)
}

/// The tile's way into its words: `Add the heading` when the note has none (appended as a text
/// step of the note, so Ctrl+Z takes it back, only when the note's reading then finds it),
/// `Write here` when the section has no line yet (a line break under the heading, a text step
/// too); then the keyboard goes to the tile's editor.
fn open(
    root: &mut SplatRoot,
    id: &TabKey,
    section: &Section,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let Some((draft, snapshot, _, found)) = draft_resolved(root, id, section, cx) else {
        return;
    };
    let words = &snapshot.words;
    let caret = match found {
        Resolved::Repeated => return,
        Resolved::Missing { .. } => {
            let Some((added, caret)) = with_heading(words, &section.heading) else {
                return;
            };
            draft.own(root, added, caret);
            Some(caret)
        }
        Resolved::Empty { at, line: true } => Some(at),
        Resolved::Empty { at, line: false } => {
            let mut added = words.to_string();
            added.insert(at, '\n');
            // At the end of a note that ends with its heading, the new line is after the break.
            let caret = if at == words.len() { at + 1 } else { at };
            draft.own(root, added, caret);
            Some(caret)
        }
        Resolved::Words(_) => None,
    };
    take_editor_keyboard(root, id, section, caret, window, cx);
}

/// Give the keyboard to the tile's editor, the caret at `caret` (after the tile's own write), else
/// where it was, at the window's end the first time. False when the section has no line a caret
/// can stand on, or the tile shows no draft.
fn take_editor_keyboard(
    root: &mut SplatRoot,
    id: &TabKey,
    section: &Section,
    caret: Option<usize>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let Some((draft, snapshot, _, found)) = draft_resolved(root, id, section, cx) else {
        return false;
    };
    if !matches!(
        found,
        Resolved::Words(_) | Resolved::Empty { line: true, .. }
    ) {
        return false;
    }
    let handle = editor(root, id, draft, &section.heading, window, cx);
    handle.follow(&snapshot, window, cx);
    // The editor may have missed changes while the tile showed no words: a write's caret is
    // placed, never carried.
    match caret {
        Some(at) => handle.set_caret(at, window, cx),
        None if handle.at_rest(cx) => handle.move_to_end(window, cx),
        None => {}
    }
    handle.focus(window, cx);
    true
}

/// Prefer a selected log. Switch tabs only for an unambiguous hidden log.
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
    let mut hidden = Vec::new();
    let mut visible = Vec::new();
    for (key, tile) in grid.tiles() {
        let selected = super::super::selected(root, &key, tile).map(|s| s.tab().id());
        for tab in tile.tabs().as_slice() {
            if let crate::screen::Kind::Section(section) = tab.kind()
                && section.target == Target::ThisSession
                && HeadingKey::of(&section.heading) == log
            {
                let list = if Some(tab.id()) == selected {
                    &mut visible
                } else {
                    &mut hidden
                };
                list.push((key.tab_key(tab), section));
            }
        }
    }
    let switch = visible.is_empty() && hidden.len() == 1;
    for (id, section) in if switch { hidden } else { visible } {
        let Some((_, _, _, found)) = draft_resolved(root, &id, section, cx) else {
            continue;
        };
        if switch
            && (matches!(found, Resolved::Missing { .. } | Resolved::Repeated)
                || !super::super::tabs::choose(root, &id, window, cx))
        {
            return false;
        }
        match found {
            Resolved::Words(range) => {
                return take_editor_keyboard(root, &id, section, Some(range.end), window, cx);
            }
            Resolved::Empty { .. } => {
                open(root, &id, section, window, cx);
                return true;
            }
            _ => {}
        }
    }
    false
}

/// Ctrl+S while a section tile's editor has the keyboard: its note's draft saves now. False
/// when none has it.
pub(in crate::gui::pages::screen) fn save_key(
    root: &mut SplatRoot,
    tiles: &[(TileKey, &Tile)],
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    for (key, tile) in tiles {
        let Some(selected) = super::super::selected(root, key, tile) else {
            continue;
        };
        let tab = selected.tab();
        let crate::screen::Kind::Section(section) = tab.kind() else {
            continue;
        };
        let key = key.tab_key(tab);
        let Some(active) = writing(root, &key, section, window, cx) else {
            continue;
        };
        if let Source::Draft { draft, .. } =
            source_while_writing(root, &section.target, Some(active))
            && draft == active
        {
            draft.save(root);
            return true;
        }
    }
    false
}

/// Enter on the tile itself acts on its state: `Add the heading` or `Write here`, then the
/// keyboard goes to its words.
pub(super) fn key(
    root: &mut SplatRoot,
    held: &TabKey,
    section: &Section,
    key: &str,
    own: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    if key == "enter" && own {
        if matches!(&section.target, Target::Note(_))
            && matches!(source(root, &section.target), Source::Read { .. })
        {
            use crate::design::results::{Cause, FailedAct, Recovery, Refusal};
            root.app.screen.refused(
                held,
                Refusal::new(
                    FailedAct::SectionEditorNotOpened,
                    Cause::ReadOnlySection,
                    Recovery::OpenNoteInLookup,
                ),
            );
            cx.notify();
        } else {
            root.app.screen.end_tab_refusal(held);
            open(root, held, section, window, cx);
        }
        return true;
    }
    false
}

/// Where a section tile's heading is, as the settings form chooses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum On {
    ThisSession,
    Note,
}

/// A section tile's settings in progress (`tiles::Draft::Section`): this session's note or a
/// note by its path, and the heading, chosen from the note's headings or typed. The form edits
/// only this; `Save` writes the kind it makes (`Settings::kind`).
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Settings {
    on: On,
    /// The note's path, kept while `This session` is chosen, so a change of mind keeps it.
    path: String,
    heading: String,
}

/// The note a section settings form names, by the tile's one source ([`source`]), with its
/// headings' words: stamped with the target and the note's words they were read from, so they
/// are read once per change, never per frame. View state of the window (`screen::State`), not
/// of the draft, which holds only the DM's choices.
#[derive(Default)]
pub(crate) struct Offered(Option<Stamped<OfTarget, NoteHeadings>>);

/// What a settings form's offered headings were read from: the target, and the note and its
/// words' revision (none when the target names no note).
#[derive(PartialEq)]
struct OfTarget {
    target: Target,
    note: Result<(NoteId, Revision), Stop>,
    index: Option<u64>,
}

/// What the form says of the note its target names, and the note's headings' words.
#[derive(Clone)]
pub(in crate::gui::pages::screen) struct NoteHeadings {
    /// The note found (`Finds “Gate Mechanics”.`), or why none is.
    pub(in crate::gui::pages::screen) found: SharedString,
    pub(in crate::gui::pages::screen) headings: Option<Rc<Choices>>,
    paths: Vec<String>,
}

/// One row per heading name, in document order. Keep the repeated names for typed choices too.
#[derive(Default)]
pub(in crate::gui::pages::screen) struct Choices {
    pub(in crate::gui::pages::screen) names: Vec<String>,
    /// The row and whether more than one heading has its name.
    rows: HashMap<HeadingKey, (usize, bool)>,
}

impl Choices {
    fn of(headings: &Headings<'_>) -> Self {
        let mut choices = Self::default();
        for heading in headings.iter() {
            choices
                .rows
                .entry(heading.key.clone())
                .and_modify(|(_, repeated)| *repeated = true)
                .or_insert_with(|| {
                    choices.names.push(heading.words.clone());
                    (choices.names.len() - 1, false)
                });
        }
        choices
    }

    pub(in crate::gui::pages::screen) fn blocked(&self, name: &str) -> Option<&'static str> {
        self.rows
            .get(&HeadingKey::of(name))
            .and_then(|(_, repeated)| repeated.then_some(REPEATED))
    }
}

/// A pin, unlike a new section in settings, must name an existing heading.
pub(in crate::gui::pages::screen) fn pin_issue(
    root: &mut SplatRoot,
    section: &Section,
) -> Option<&'static str> {
    let offered = offered(root, section.target.clone());
    let Some(choices) = offered.headings else {
        return Some("Open the note again before pinning this section.");
    };
    if !choices.rows.contains_key(&HeadingKey::of(&section.heading)) {
        return Some(GONE);
    }
    choices.blocked(&section.heading)
}

/// A sync can change the note before Lookup reads it again.
pub(in crate::gui::pages::screen) fn check_pin(
    root: &mut SplatRoot,
    section: &Section,
) -> Result<(), String> {
    // A session-relative tile can be prepared before that session has the heading.
    let Target::Note(path) = &section.target else {
        return Ok(());
    };
    if let Some(reason) = pin_issue(root, section) {
        return Err(reason.into());
    }
    if let Some(campaign) = root.app.campaigns.active_campaign() {
        let note = crate::world::file_fault::read_indexed_note(&campaign, path)?;
        let name = root.app.lookup.index().and_then(|index| {
            index
                .at_path(path)
                .map(|at| index.items[at].entry.name.clone())
        });
        let body = crate::world::edit::split_text(&note, name.as_deref().unwrap_or_default())
            .map_or(note.as_str(), |(_, body)| body);
        if unique_section(&crate::sessions::headings(body), &section.heading)?.is_none()
            && !pending_heading(root, path, campaign.id)
        {
            return Err(GONE.into());
        }
    }
    Ok(())
}

/// The live words have one match and the file has none. Only a draft based on
/// the unchanged file can have added it. Use the same revision and file check as links.
fn pending_heading(root: &mut SplatRoot, path: &str, campaign: Uuid) -> bool {
    let Ok((owner, Revision::Draft(base))) = source(root, &Target::Note(path.to_owned())).of()
    else {
        return false;
    };
    let id = match owner {
        NoteId::Draft(NoteDraft::Session(_)) => {
            return root.app.sessions.has_unsaved_words()
                && root.app.sessions.gv_check_link(base).is_ok();
        }
        NoteId::Draft(NoteDraft::World { id, .. }) => id,
        NoteId::Read(file) => file.id(),
    };
    let texts = root.app.world_notes.texts();
    texts
        .waiting_at(campaign, path)
        .is_some_and(|draft| draft.revision == base)
        && texts.check_link(campaign, id, base).is_ok()
}

impl Settings {
    pub(in crate::gui::pages::screen) fn draft_words(&self) -> String {
        if self.path.is_empty() {
            self.heading.clone()
        } else {
            format!("{}\n{}", self.path, self.heading)
        }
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
        match self.on {
            On::ThisSession => Some(Target::ThisSession),
            On::Note if self.path.trim().is_empty() => None,
            On::Note => Some(Target::Note(self.path.trim().to_owned())),
        }
    }

    pub(in crate::gui::pages::screen) fn offered(
        &self,
        root: &mut SplatRoot,
    ) -> Option<NoteHeadings> {
        self.target().map(|target| offered(root, target))
    }

    /// A typed path can be useful before a sync arrives. Never treat the ordinary
    /// Save button as consent to keep an unresolved path.
    pub(in crate::gui::pages::screen) fn unresolved(&self, root: &mut SplatRoot) -> Option<String> {
        let target @ Target::Note(_) = self.target()? else {
            return None;
        };
        offered(root, target)
            .headings
            .is_none()
            .then(|| self.path.clone())
    }

    pub(in crate::gui::pages::screen) fn choose(&mut self, name: &str) {
        name.clone_into(&mut self.heading);
    }

    pub(in crate::gui::pages::screen) fn selected_heading(
        &self,
        choices: &Choices,
    ) -> Option<usize> {
        choices
            .rows
            .get(&HeadingKey::of(&self.heading))
            .map(|&(row, _)| row)
    }

    /// The settings to write using the picked heading or the form's words.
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
        if let Some(choices) = offered(root, target.clone()).headings
            && let Some(reason) = choices.blocked(heading)
        {
            return Err(reason);
        }
        Ok(Section {
            target,
            heading: heading.to_owned(),
        })
    }
}

/// Search the same index as the link picker. Only offer paths that open that exact file.
fn matching_notes(root: &SplatRoot, target: &Target) -> Vec<String> {
    let (Target::Note(query), Some(index)) = (target, root.app.lookup.index()) else {
        return Vec::new();
    };
    if query.trim().is_empty() || index.at_path(query).is_some() {
        return Vec::new();
    }
    let mut seen = std::collections::HashSet::new();
    index
        .search_best(&query.trim().to_lowercase(), 32)
        .0
        .into_iter()
        .map(|at| index.entry_of(at))
        .filter(|&at| seen.insert(at) && index.folder_of(at) == crate::lookup::Folder::Campaign)
        .filter_map(|at| {
            let path = &index.items[at].entry.path;
            (index.at_path(path) == Some(at)).then(|| path.clone())
        })
        .take(4)
        .collect()
}

/// The note `target` names, as a tile on it would show it ([`source`]), and its headings'
/// words: the window's kept value while the target and the note's words are as they were read,
/// else read once and kept.
fn offered(root: &mut SplatRoot, target: Target) -> NoteHeadings {
    let source = source(root, &target);
    let of = OfTarget {
        target,
        note: source.of(),
        index: root.app.lookup.index().map(|index| index.generation()),
    };
    if let Some(found) = root
        .pages
        .screen
        .offered
        .0
        .as_ref()
        .and_then(|offered| offered.get(&of))
    {
        return found.clone();
    }
    let found: SharedString = match &source {
        Source::Draft {
            name: Some(name), ..
        }
        | Source::Read { name, .. } => format!("Finds “{name}”.").into(),
        Source::Draft { name: None, .. } | Source::Played { .. } => "This session’s note.".into(),
        Source::Stop(Stop::WorldConflict(_, name)) => {
            format!("“{name}” changed on disk. Choose in Lookup.").into()
        }
        Source::Stop(Stop::NoFile(_)) => "No note at this path.".into(),
        Source::Stop(Stop::Unreadable(error)) => error.clone().into(),
        Source::Stop(Stop::NoNote) => NO_NOTE.into(),
        Source::Stop(Stop::Blocked) => UNSAVED_NOTE.into(),
        Source::Stop(Stop::NotOpened { label, .. }) => {
            format!("“{label}” could not be opened.").into()
        }
    };
    let found = NoteHeadings {
        found,
        paths: matching_notes(root, &of.target),
        headings: source.choices(),
    };
    root.pages.screen.offered = Offered(Some(Stamped::new(of, found.clone())));
    found
}

/// The section tile's settings form (`tiles::settings_form`): `This session` or `A note`; the
/// note's path, with the note it finds; the heading, typed or chosen from the note's headings
/// in one field.
pub(super) fn settings_form(
    root: &mut SplatRoot,
    settings: &Settings,
    cx: &mut Context<SplatRoot>,
) -> Option<gpui::AnyElement> {
    let (on, path, heading) = (settings.on, settings.path.clone(), settings.heading.clone());
    let found = settings.offered(root);
    let mut form = kit::v_flex();
    form = form.child(kit::field(
        "Heading of",
        None,
        None,
        kit::Segmented::new(
            "screen-section-on",
            ["This session", "A note"],
            usize::from(on == On::Note),
        )
        .on_select(super::super::settings::on_draft(
            root,
            cx,
            |draft, at: &usize| {
                if let super::super::settings::DraftMut::Section(settings) = draft {
                    settings.on = if *at == 1 { On::Note } else { On::ThisSession };
                }
            },
        )),
    ));
    if on == On::Note {
        let help: SharedString = found.as_ref().map_or_else(
            || "Search by name or type the path in the campaign folder.".into(),
            |found| {
                if found.paths.is_empty() {
                    found.found.clone()
                } else {
                    "Choose a matching note.".into()
                }
            },
        );
        form = form.child(kit::field(
            "Note",
            Some(help),
            None,
            kit::TextField::new("screen-section-note", path)
                .name("Note")
                .placeholder("Search notes or type Folder/Note.md…")
                .on_change(super::super::settings::on_draft(
                    root,
                    cx,
                    |draft, words: &str| {
                        if let super::super::settings::DraftMut::Section(settings) = draft {
                            words.clone_into(&mut settings.path);
                        }
                    },
                )),
        ));
        if let Some(note) = &found {
            for (at, file) in note.paths.iter().enumerate() {
                let file = file.clone();
                form = form.child(
                    div()
                        .pl(theme::S)
                        .child(kit::button::line([kit::Button::quiet(
                            format!("screen-note-option-{at}"),
                            file.clone(),
                        )
                        .density(theme::Density::Read)
                        .fit()
                        .hint(file.clone())
                        .on_click(super::super::settings::on_draft(
                            root,
                            cx,
                            move |draft, _| {
                                if let super::super::settings::DraftMut::Section(settings) = draft {
                                    settings.path = file.clone();
                                }
                            },
                        ))])),
                );
            }
        }
    }
    let unresolved = on == On::Note && found.as_ref().is_none_or(|note| note.headings.is_none());
    let choices = super::super::settings::headings_button(root, unresolved, cx);
    form = form.child(kit::field(
        "Heading",
        None,
        None,
        kit::TextField::new("screen-section-heading", heading)
            .name("Heading")
            .on_change(super::super::settings::on_draft(
                root,
                cx,
                |draft, words: &str| {
                    if let super::super::settings::DraftMut::Section(settings) = draft {
                        words.clone_into(&mut settings.heading);
                    }
                },
            ))
            .trailing(choices),
    ));
    Some(form.into_any_element())
}
