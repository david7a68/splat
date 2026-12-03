//! The section tile (`docs/design-system.md`, Section tile): the words under one heading, this
//! session's (by its words, in the note of the session being played) or a note's (by its path).
//! Its title is the heading's words; a fixed note's name follows in muted `Small` while the line
//! holds it.
//!
//! - **One more view of the note's one draft.** The body is the note editor (`kit::NoteEditor`)
//!   as a window on the whole note with a start and an end (`NoteModel::window`): the words
//!   under the heading, read again from the words at each change (`sessions::section`). The
//!   tile reads and writes the words only through the note's one draft ([`NoteDraft`]): the
//!   Sessions draft for this session's note, World's draft (`world::texts`) for a note of the
//!   campaign. The draft owns the words, their autosave and their one typing history.
//! - **One editor for one note and one heading** ([`Editor`]): another note (the next session)
//!   or another heading makes a new one, so no caret is carried from one note into another.
//! - **A wrong reference stops only this tile**: a note that is gone, a heading that is not
//!   there (`Add the heading`, a text step of the note), a section with no line yet (`Write
//!   here`), a note that changed on disk under unsaved words (the choice is where the draft's
//!   comparison is). An old session's words are never shown.
//! - **Keys.** Enter on the tile acts on its state (`Add the heading`, `Write here`); Ctrl+J
//!   gives the keyboard to the first section tile on this session's note (`take_keyboard`);
//!   Ctrl+S saves the note of the tile that has the keyboard (`save_key`).
//! - **This session's note is one more view of it** (`NoteView::Tile`): its edits and steps go
//!   through the Sessions note's own (`sessions::note_edited`), so the note's `/` menu opens in
//!   the tile and acts on the one draft. A note of the campaign has no `/` menu (World has none).
use super::super::tile::{Body, Room, Stamped, View};
use crate::gui::pages::sessions::NoteView;
use crate::gui::theme::Type;
use crate::gui::{SplatRoot, kit, theme};
use crate::screen::{Section, Target, Tile, TileKey};
use crate::sessions::Headings;
use gpui::{Context, ElementId, IntoElement, ParentElement, SharedString, Styled, Window, div};
use splat_content_ui::note_editor::history::{BodyRevision, Edit, Snapshot};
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
    fn words(self, root: &SplatRoot) -> Option<(Snapshot, Arc<Headings>)> {
        match self {
            Self::Session(session) => (root.app.sessions.gv_selected() == Some(session))
                .then(|| root.app.sessions.gv_note_headings())
                .flatten(),
            Self::World { campaign, id } => world_texts(root).headings(campaign, id),
        }
    }

    fn snapshot(self, root: &SplatRoot) -> Option<Snapshot> {
        self.words(root).map(|(snapshot, _)| snapshot)
    }

    /// The DM's edit in tile `key`, from words of revision `base`, and the draft after it. This
    /// session's note takes it as the Sessions note takes every view's edit, `/` menu and all.
    fn edited(
        self,
        root: &mut SplatRoot,
        key: &TileKey,
        base: BodyRevision,
        edit: Edit,
        cx: &mut Context<SplatRoot>,
    ) -> Option<kit::EditAnswer> {
        match self {
            Self::Session(session) => (root.app.sessions.gv_selected() == Some(session))
                .then(|| {
                    crate::gui::pages::sessions::note_edited(
                        root,
                        &NoteView::Tile(key.clone()),
                        edit,
                        base,
                        cx,
                    )
                })
                .flatten(),
            Self::World { campaign, id } => {
                let applied = world_texts(root).edit(
                    campaign,
                    id,
                    crate::world::texts::Place::World,
                    base,
                    edit,
                );
                cx.notify();
                Some(kit::EditAnswer {
                    applied,
                    now: self.snapshot(root)?,
                })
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
                world_texts(root).step(campaign, id, crate::world::texts::Place::World, back);
                cx.notify();
                self.snapshot(root)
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
            Self::World { campaign, id } => world_texts(root).own(
                campaign,
                id,
                crate::world::texts::Place::World,
                words,
                caret,
            ),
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
            Self::World { campaign, id } => world_texts(root).save_now(campaign, id),
        }
    }
}

/// The app's one store of world note drafts: World's reader's, which Lookup's reader shares
/// (`world::texts`).
fn world_texts(root: &SplatRoot) -> crate::world::texts::Texts {
    root.app.world_page.reader.texts().clone()
}

/// What a section tile keeps with its state (`tiles::Kept`): view state only, each value
/// stamped with what it was made from (`tile::Stamped`), so it reads as nothing once that
/// changed. The draft owns the words, their autosave and their history; the tile keeps none.
#[derive(Default)]
pub(crate) struct Kept {
    /// The editor of the note's one draft under one heading: kept, so a change of grid keeps
    /// its caret, its selection and its scroll place. Another note (the next session) or
    /// another heading reads none, so no caret is carried from one note into another.
    editor: Option<Stamped<(NoteDraft, String), kit::NoteHandle>>,
    /// A note with no draft (a plain note, a package's entry): the section's bytes in the
    /// index's words (none when it has no such heading); read once per load of the index.
    read: Option<Stamped<ReadOf, Option<std::ops::Range<usize>>>>,
}

/// What a read note's window was made from: the note, the index's load and the heading.
#[derive(PartialEq)]
struct ReadOf {
    id: Uuid,
    generation: u64,
    heading: String,
}

/// Tile `key`'s editor of this session's note, while the tile shows it: the note's view
/// `NoteView::Tile`, where the `/` menu reads its caret and draws.
pub(crate) fn session_editor(root: &SplatRoot, key: &TileKey) -> Option<kit::NoteHandle> {
    let crate::screen::Kind::Section(section) = &root.app.screen.tile(key)?.kind else {
        return None;
    };
    if section.target != Target::ThisSession {
        return None;
    }
    let now = (
        NoteDraft::Session(root.app.sessions.gv_selected()?),
        section.heading.clone(),
    );
    root.pages
        .screen
        .tile_if(key)?
        .kind
        .section
        .editor
        .as_ref()?
        .get(&now)
        .cloned()
}

/// Tile `key`'s editor of its section's note as it is now, if it has one (tests).
#[cfg(test)]
pub(crate) fn editor_of(
    root: &mut SplatRoot,
    key: &TileKey,
    section: &Section,
) -> Option<kit::NoteHandle> {
    let Found::Words { draft, .. } = find(root, section) else {
        return None;
    };
    let now = (draft, section.heading.clone());
    root.pages
        .screen
        .tile_if(key)?
        .kind
        .section
        .editor
        .as_ref()?
        .get(&now)
        .cloned()
}

/// What a section tile finds of its note this frame.
enum Found {
    /// The note's words, by its draft, and the heading's section in them.
    Words {
        draft: NoteDraft,
        snapshot: Snapshot,
        section: Option<crate::sessions::Section>,
        /// The note's name, for a note of the campaign.
        name: Option<String>,
    },
    /// A note of the campaign that has no draft: Splat writes only the DM's own world notes
    /// (`world::edit::editable`), so the tile reads it.
    Read {
        id: Uuid,
        name: String,
        /// The note's words as the index read them, and that read's generation.
        words: String,
        generation: u64,
    },
    /// Nothing to write in: what is wrong, by name, with at most one way on.
    Stop(Stop),
}

/// Why a section tile shows no words.
enum Stop {
    /// No session's note is played (a fight is open, or a recording is live, with no note).
    NoNote,
    /// The open note on Sessions holds words that could not be saved: they come first.
    Blocked,
    /// The note's file changed on disk under unsaved words: the choice is where the draft's
    /// comparison is, on Sessions or in Lookup.
    Conflict { name: String, session: bool },
    /// No note at the tile's path.
    NoFile(String),
    /// The note cannot be read.
    Unreadable(String),
}

/// Find the tile's note and its section now. Each step reads a cache made once per change: the
/// played session, the index's map of paths, the draft's headings.
fn find(root: &mut SplatRoot, section: &Section) -> Found {
    match &section.target {
        Target::ThisSession => {
            let Some(session) = root.app.sessions.gv_open_played() else {
                return Found::Stop(
                    if matches!(
                        root.app.sessions.played_session(),
                        crate::sessions::page::Played::Session(_)
                    ) {
                        Stop::Blocked
                    } else {
                        Stop::NoNote
                    },
                );
            };
            if root.app.sessions.gv_conflict() {
                let name = root
                    .app
                    .sessions
                    .gv_selected_note()
                    .map_or_else(String::new, crate::sessions::Note::label);
                return Found::Stop(Stop::Conflict {
                    name,
                    session: true,
                });
            }
            let draft = NoteDraft::Session(session);
            match draft.words(root) {
                Some((snapshot, headings)) => Found::Words {
                    section: headings.section(&snapshot.words, &section.heading),
                    draft,
                    snapshot,
                    name: None,
                },
                None => Found::Stop(Stop::NoNote),
            }
        }
        Target::Note(path) => {
            let (Some(index), Some(campaign)) = (
                root.app.lookup.index(),
                root.app.campaigns.active_campaign(),
            ) else {
                return Found::Stop(Stop::NoFile(path.clone()));
            };
            let Some(item) = index.at_path(path).map(|at| &index.items[at]) else {
                return Found::Stop(Stop::NoFile(path.clone()));
            };
            if !crate::world::edit::editable(item, &index) {
                return Found::Read {
                    id: item.entry.id,
                    name: item.entry.name.clone(),
                    words: item.entry.body.clone(),
                    generation: index.generation(),
                };
            }
            let view =
                match world_texts(root).view(&campaign, item, crate::world::texts::Place::World) {
                    Ok(view) => view,
                    Err(error) => return Found::Stop(Stop::Unreadable(error)),
                };
            let name = item.entry.name.clone();
            if let crate::world::texts::TextState::Conflict { .. } = view.state {
                return Found::Stop(Stop::Conflict {
                    name,
                    session: false,
                });
            }
            let draft = NoteDraft::World {
                campaign: campaign.id,
                id: item.entry.id,
            };
            match draft.words(root) {
                Some((snapshot, headings)) => Found::Words {
                    section: headings.section(&snapshot.words, &section.heading),
                    draft,
                    snapshot,
                    name: Some(name),
                },
                None => Found::Stop(Stop::NoFile(path.clone())),
            }
        }
    }
}

/// Whether the section has a line a caret can stand on: words under the heading, or the empty
/// last line of a note that ends with its heading.
fn writable(words: &str, section: &crate::sessions::Section) -> bool {
    !section.words.is_empty() || (section.words.start == words.len() && words.ends_with('\n'))
}

/// The bytes a section tile's window shows of `words`: the words under `heading`, or none when
/// it has no such heading. The editor reads it again at each change of the words.
fn window_of(heading: String) -> splat_content_ui::note_editor::PartRule {
    splat_content_ui::note_editor::PartRule::Bounded(std::rc::Rc::new(move |words: &str| {
        crate::sessions::section(words, &heading).map_or(words.len()..words.len(), |section| {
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

/// The tile.
pub(super) fn view(
    root: &mut SplatRoot,
    tile: &Tile,
    section: &Section,
    room: &Room,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> View {
    let found = find(root, section);
    let (draft, snapshot, found_section, name) = match found {
        Found::Stop(stop) => {
            keyboard_to_tile(root, &room.key, window, cx);
            return View::body(stopped(&room.key, stop, cx));
        }
        Found::Read {
            id,
            name,
            words,
            generation,
        } => {
            keyboard_to_tile(root, &room.key, window, cx);
            return read_only(
                root,
                section,
                room,
                (id, name, words, generation),
                window,
                cx,
            );
        }
        Found::Words {
            draft,
            snapshot,
            section,
            name,
        } => (draft, snapshot, section, name),
    };
    let actions = name
        .filter(|name| kit::measure::width(window, Type::Small, name) <= room.actions)
        .map(|name| kit::text::one_line(Type::Small, theme::colors().muted, name))
        .map(IntoElement::into_any_element)
        .into_iter()
        .collect();
    let at = |what: &str| element(&room.key, what);
    if found_section
        .as_ref()
        .is_none_or(|found| !writable(&snapshot.words, found))
    {
        keyboard_to_tile(root, &room.key, window, cx);
        let missing = found_section.is_none();
        let (words, link) = if missing {
            let place = match &section.target {
                Target::ThisSession => "this session’s note".to_owned(),
                Target::Note(_) => format!("“{}”", note_name(root, section)),
            };
            (
                format!("No “{}” heading in {place}.", section.heading),
                "Add the heading",
            )
        } else {
            (
                format!("Nothing under “{}” yet.", section.heading),
                "Write here",
            )
        };
        let (id, heading) = (room.key.clone(), section.clone());
        let action = kit::Link::new(at(if missing { "add-heading" } else { "write-here" }), link)
            .on_click(cx.listener(move |root, _, window, cx| {
                open(root, &id, &heading, window, cx);
                cx.notify();
            }));
        return View {
            actions,
            body: Body::Empty {
                words: words.into(),
                action: Some(action.into_any_element()),
            },
        };
    };
    let handle = editor(root, &room.key, draft, &section.heading, window, cx);
    handle.follow(&snapshot, window, cx);
    let focused = handle.focused(window, cx);
    if let (true, NoteDraft::World { campaign, id }) = (focused, draft) {
        world_texts(root).writing(campaign, id);
    }
    let scroll = root.pages.screen.tile(&room.key, cx).body.clone();
    let (on_edit, on_step) = (cx.weak_entity(), cx.weak_entity());
    let edits = room.key.clone();
    let mut editor = kit::NoteEditor::new(at("note"), snapshot)
        .handle(&handle)
        .name(tile.kind.title())
        .scroll_in(&scroll)
        .marked_by_caller()
        .on_note_link(cx.listener(move |root: &mut SplatRoot, note: &str, _, cx| {
            let from = match draft {
                NoteDraft::World { id, .. } => Some(id),
                NoteDraft::Session(_) => None,
            };
            root.app.lookup.open_note_link(note, from, &root.ctx);
            cx.notify();
        }))
        .on_edit(move |edit, base, _, cx| {
            on_edit
                .update(cx, |root, cx| draft.edited(root, &edits, base, edit, cx))
                .ok()
                .flatten()
        })
        .on_step(move |back, _, cx| {
            on_step
                .update(cx, |root, cx| draft.stepped(root, back, cx))
                .ok()
                .flatten()
        });
    if let (NoteDraft::World { id, .. }, Some(name)) = (draft, note_title(root, section)) {
        editor = editor
            .document(id)
            .entry(name)
            .managed(crate::world::texts::managed_block);
    }
    // The `/` menu of this session's note, while it is open in this tile.
    let menu = match draft {
        NoteDraft::Session(_) => {
            crate::gui::pages::sessions::slash_menu(root, &NoteView::Tile(room.key.clone()), cx)
        }
        NoteDraft::World { .. } => None,
    };
    View {
        actions,
        body: Body::Content(
            div()
                .relative()
                .child(editor)
                .children(menu)
                .into_any_element(),
        ),
    }
}

/// The element id of a part of the tile `key` names: a tile's id is its own only inside its
/// grid. The Reader keeps a roll's result by it, so each tile on a table keeps its own.
fn element(key: &TileKey, what: &str) -> ElementId {
    ElementId::Name(format!("screen-{}-{}-{what}", key.grid().0, key.tile().0).into())
}

/// The note's name, for a note of the campaign: as the index names it, else its path.
fn note_name(root: &SplatRoot, section: &Section) -> String {
    note_title(root, section).unwrap_or_else(|| match &section.target {
        Target::Note(path) => path.trim_end_matches(".md").to_owned(),
        Target::ThisSession => String::new(),
    })
}

fn note_title(root: &SplatRoot, section: &Section) -> Option<String> {
    let Target::Note(path) = &section.target else {
        return None;
    };
    let index = root.app.lookup.index()?;
    Some(index.items[index.at_path(path)?].entry.name.clone())
}

/// The tile's editor of `draft` under `heading`: the one kept with the tile while it is of them,
/// else a new one.
fn editor(
    root: &mut SplatRoot,
    id: &TileKey,
    draft: NoteDraft,
    heading: &str,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> kit::NoteHandle {
    let of = (draft, heading.to_owned());
    let kept = &mut root.pages.screen.tile(id, cx).kind.section;
    if let Some(handle) = kept.editor.as_ref().and_then(|editor| editor.get(&of)) {
        return handle.clone();
    }
    let handle = kit::NoteHandle::part("", window_of(heading.to_owned()), window, cx);
    kept.editor = Some(Stamped::new(of, handle.clone()));
    kept.read = None;
    handle
}

/// A note with no draft, read: the words under the heading, as the reader draws a note (a roll
/// table rolls in the tile, whose own reader keeps its result), with no caret. The section's
/// bytes are read once per load of the index.
fn read_only(
    root: &mut SplatRoot,
    section: &Section,
    room: &Room,
    (id, name, words, generation): (Uuid, String, String, u64),
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> View {
    let of = ReadOf {
        id,
        generation,
        heading: section.heading.clone(),
    };
    let state = root.pages.screen.tile(&room.key, cx);
    let kept = &mut state.kind.section;
    let found = match kept.read.as_ref().and_then(|read| read.get(&of)) {
        Some(found) => found.clone(),
        None => {
            let found = crate::sessions::section(&words, &section.heading)
                .map(|found| shown(&words, found.words))
                .filter(|found| !words[found.clone()].trim().is_empty());
            kept.read = Some(Stamped::new(of, found.clone()));
            found
        }
    };
    let scroll = state.body.clone();
    let actions = (kit::measure::width(window, Type::Small, &name) <= room.actions)
        .then(|| kit::text::one_line(Type::Small, theme::colors().muted, name.clone()))
        .map(IntoElement::into_any_element)
        .into_iter()
        .collect();
    let Some(found) = found else {
        let words = if crate::sessions::section(&words, &section.heading).is_some() {
            format!("Nothing under “{}” yet.", section.heading)
        } else {
            format!("No “{}” heading in “{name}”.", section.heading)
        };
        return View {
            actions,
            body: Body::Empty {
                words: words.into(),
                action: None,
            },
        };
    };
    let text = kit::markdown::Markdown::new(element(&room.key, "text"), words)
        .document(id)
        .start(found.start)
        .end(found.end)
        .jump_in(&scroll)
        .on_note(cx.listener(move |root: &mut SplatRoot, note: &str, _, cx| {
            root.app.lookup.open_note_link(note, Some(id), &root.ctx);
            cx.notify();
        }));
    View {
        actions,
        body: Body::Content(text.into_any_element()),
    }
}

/// While the tile shows no words, a keyboard its editor had goes to the tile: the editor is not
/// drawn.
fn keyboard_to_tile(
    root: &mut SplatRoot,
    id: &TileKey,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let state = root.pages.screen.tile(id, cx);
    // The editor drawn last is not drawn now: it goes. What had the keyboard inside the tile
    // was the editor (no other control is drawn with it).
    if state.kind.section.editor.take().is_some()
        && state.focus.contains_focused(window, cx)
        && !state.focus.is_focused(window)
    {
        let focus = state.focus.clone();
        window.focus(&focus, cx);
    }
}

/// The body of a tile that shows no words.
fn stopped(id: &TileKey, stop: Stop, cx: &mut Context<SplatRoot>) -> Body {
    let at = |what: &str| element(id, what);
    match stop {
        Stop::NoNote => Body::Empty {
            words: "No session note is being played.".into(),
            action: None,
        },
        Stop::Blocked => Body::Empty {
            words: "The note open on Sessions has words that are not saved yet.".into(),
            action: Some(
                kit::Link::new(at("open-sessions"), "Open Sessions")
                    .on_click(cx.listener(|root, _, _, cx| {
                        root.show_page(crate::Page::Sessions, cx);
                    }))
                    .into_any_element(),
            ),
        },
        Stop::Conflict { name, session } => {
            let words: SharedString =
                format!("“{name}” changed on disk under your words. Choose which to keep.").into();
            let action = if session {
                kit::Link::new(at("choose"), "Choose on Sessions")
                    .on_click(cx.listener(|root, _, _, cx| {
                        root.show_page(crate::Page::Sessions, cx);
                    }))
                    .into_any_element()
            } else {
                let target = name.clone();
                kit::Link::new(at("choose"), "Choose in Lookup")
                    .on_click(cx.listener(move |root, _, _, cx| {
                        root.app.lookup.open_note_link(&target, None, &root.ctx);
                        cx.notify();
                    }))
                    .into_any_element()
            };
            Body::Empty {
                words,
                action: Some(action),
            }
        }
        Stop::NoFile(path) => Body::Missing(format!("No note at “{path}”.").into()),
        Stop::Unreadable(error) => Body::Missing(error.into()),
    }
}

/// The tile's way into its words: `Add the heading` when the note has none (appended as a text
/// step of the note, so Ctrl+Z takes it back), `Write here` when the section has no line yet (a
/// line break under the heading, a text step too); then the keyboard goes to the tile's editor.
fn open(
    root: &mut SplatRoot,
    id: &TileKey,
    section: &Section,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let Found::Words {
        draft,
        snapshot,
        section: found,
        ..
    } = find(root, section)
    else {
        return;
    };
    let words = &snapshot.words;
    match found {
        None => {
            let before = if words.is_empty() || words.ends_with("\n\n") {
                ""
            } else if words.ends_with('\n') {
                "\n"
            } else {
                "\n\n"
            };
            let added = format!("{words}{before}## {}\n", section.heading.trim());
            let caret = added.len();
            draft.own(root, added, caret);
            take_editor_keyboard(root, id, section, Some(caret), window, cx);
        }
        Some(found) if !writable(words, &found) => {
            let at = found.words.start;
            let mut added = words.to_string();
            added.insert(at, '\n');
            // At the end of a note that ends with its heading, the new line is after the break.
            let caret = if at == words.len() { at + 1 } else { at };
            draft.own(root, added, caret);
            take_editor_keyboard(root, id, section, Some(caret), window, cx);
        }
        Some(_) => {
            take_editor_keyboard(root, id, section, None, window, cx);
        }
    }
}

/// Give the keyboard to the tile's editor, the caret at `caret` (after the tile's own write), else
/// where it was, at the window's end the first time. False when the tile shows no words.
fn take_editor_keyboard(
    root: &mut SplatRoot,
    id: &TileKey,
    section: &Section,
    caret: Option<usize>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let Found::Words {
        draft,
        snapshot,
        section: Some(found),
        ..
    } = find(root, section)
    else {
        return false;
    };
    if !writable(&snapshot.words, &found) {
        return false;
    }
    let handle = editor(root, id, draft, &section.heading, window, cx);
    handle.follow(&snapshot, window, cx);
    // The editor may have missed changes while the tile showed no words: a write's caret is
    // placed, never carried.
    match caret {
        Some(at) => handle.set_caret(at, window, cx),
        None if handle.at_rest(cx) => handle.set_caret(snapshot.words.len(), window, cx),
        None => {}
    }
    handle.focus(window, cx);
    true
}

/// Ctrl+J on a grid with a section tile on this session's note: the first of them in reading
/// order takes the keyboard, with the caret where it was (at the window's end the first time),
/// or, when it shows no words, the tile itself. False when the grid has none: Notes is the side
/// panel, as on every page.
pub(in crate::gui::pages::screen) fn take_keyboard(
    root: &mut SplatRoot,
    tiles: &[(TileKey, &Tile)],
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let Some((key, section)) = tiles.iter().find_map(|(key, tile)| match &tile.kind {
        crate::screen::Kind::Section(section) if section.target == Target::ThisSession => {
            Some((key, section))
        }
        _ => None,
    }) else {
        return false;
    };
    if !take_editor_keyboard(root, key, section, None, window, cx) {
        let focus = root.pages.screen.tile(key, cx).focus.clone();
        window.focus(&focus, cx);
    }
    true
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
        let crate::screen::Kind::Section(section) = &tile.kind else {
            continue;
        };
        let Found::Words { draft, .. } = find(root, section) else {
            continue;
        };
        let now = (draft, section.heading.clone());
        let focused = root
            .pages
            .screen
            .tile_if(key)
            .and_then(|state| state.kind.section.editor.as_ref()?.get(&now))
            .is_some_and(|handle| handle.focused(window, cx));
        if focused {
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
    held: &TileKey,
    section: &Section,
    key: &str,
    own: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    if key == "enter" && own {
        open(root, held, section, window, cx);
        return true;
    }
    false
}

/// Where a section tile's heading is, as the settings form chooses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum On {
    ThisSession,
    Note,
}

/// A section tile's settings in progress (`tiles::Draft::Section`): this session's note or a
/// note by its path, and the heading, chosen from the note's headings or typed. The form edits
/// only this; `Save` writes the kind it makes (`Settings::kind`).
pub(crate) struct Settings {
    on: On,
    /// The note's path, kept while `This session` is chosen, so a change of mind keeps it.
    path: String,
    heading: String,
}

/// The note a section settings form's path names, with its headings' words, stamped with the
/// path and the index load they were read from: read once per change of either, never per
/// frame. View state of the window (`screen::State`), not of the draft, which holds only the
/// DM's choices.
#[derive(Default)]
pub(crate) struct Offered(Option<Stamped<OfPath, Option<NoteHeadings>>>);

/// What a settings form's offered headings were read from: the path and the index load.
#[derive(PartialEq)]
struct OfPath {
    path: String,
    generation: u64,
}

/// A note of the campaign, as the index names it, and its headings' words.
#[derive(Clone)]
struct NoteHeadings {
    name: String,
    headings: Vec<String>,
}

impl Settings {
    pub(super) fn of(section: &Section) -> Self {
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

    /// The kind to write, or why `Save` waits.
    pub(super) fn kind(&self) -> Result<crate::screen::Kind, &'static str> {
        let heading = self.heading.trim();
        if heading.is_empty() {
            return Err("Choose or type a heading.");
        }
        let target = match self.on {
            On::ThisSession => Target::ThisSession,
            On::Note if self.path.trim().is_empty() => return Err("Type the note’s path."),
            On::Note => Target::Note(self.path.trim().to_owned()),
        };
        Ok(crate::screen::Kind::Section(Section {
            target,
            heading: heading.to_owned(),
        }))
    }
}

/// The section settings open in the page's dialog, for the form to draw.
fn settings(root: &SplatRoot) -> Option<&Settings> {
    match super::super::settings::draft(root)? {
        super::Draft::Section(settings) => Some(settings),
    }
}

/// The section settings open in the page's dialog at this event, for a field to change.
fn settings_mut<'r>(root: &'r mut SplatRoot, window: &Window) -> Option<&'r mut Settings> {
    match super::super::settings::draft_mut(root, window)? {
        super::Draft::Section(settings) => Some(settings),
    }
}

/// The note at `path`, as the index names it, and its headings' words.
fn note_headings(root: &SplatRoot, path: &str) -> Option<NoteHeadings> {
    let index = root.app.lookup.index()?;
    let item = &index.items[index.at_path(path)?];
    let body = &item.entry.body;
    let headings = crate::sessions::headings(body)
        .iter()
        .map(|heading| body[heading.text.clone()].to_owned())
        .collect();
    Some(NoteHeadings {
        name: item.entry.name.clone(),
        headings,
    })
}

/// The section tile's settings form (`tiles::settings_form`): `This session` or `A note`; the
/// note's path, with the note it names; the heading, chosen from the note's headings or typed.
pub(super) fn settings_form(
    root: &mut SplatRoot,
    cx: &mut Context<SplatRoot>,
) -> Option<gpui::AnyElement> {
    let settings = settings(root)?;
    let (on, path, heading) = (settings.on, settings.path.clone(), settings.heading.clone());
    // The headings offered: this session's note's (read once per change of its words), or the
    // note's at the path (read once per path and load of the index).
    let (named, offered) = match on {
        On::ThisSession => {
            root.app.sessions.gv_open_played();
            let names = root
                .app
                .sessions
                .gv_note_headings()
                .map(|(snapshot, headings)| {
                    headings
                        .iter()
                        .map(|heading| snapshot.words[heading.text.clone()].to_owned())
                        .collect()
                })
                .unwrap_or_default();
            (None, names)
        }
        On::Note => {
            let key = OfPath {
                path: path.trim().to_owned(),
                generation: root
                    .app
                    .lookup
                    .index()
                    .map_or(0, |index| index.generation()),
            };
            let kept = root
                .pages
                .screen
                .offered
                .0
                .as_ref()
                .and_then(|offered| offered.get(&key))
                .cloned();
            let found = match kept {
                Some(found) => found,
                None => {
                    let found = note_headings(root, &key.path);
                    root.pages.screen.offered = Offered(Some(Stamped::new(key, found.clone())));
                    found
                }
            };
            match found {
                Some(NoteHeadings { name, headings }) => (Some(Some(name)), headings),
                None => (Some(None), Vec::new()),
            }
        }
    };
    let mut form = div().flex().flex_col();
    form = form.child(kit::field(
        "Heading of",
        None,
        None,
        kit::Segmented::new(
            "screen-section-on",
            ["This session", "A note"],
            usize::from(on == On::Note),
        )
        .on_select(cx.listener(|root: &mut SplatRoot, at: &usize, window, cx| {
            if let Some(settings) = settings_mut(root, window) {
                settings.on = if *at == 1 { On::Note } else { On::ThisSession };
            }
            cx.notify();
        })),
    ));
    if let Some(found) = named {
        let help: Option<SharedString> = match found {
            Some(name) => Some(format!("“{name}”").into()),
            None if path.trim().is_empty() => Some("A note’s path in the campaign folder.".into()),
            None => Some(format!("No note at “{}” yet.", path.trim()).into()),
        };
        form = form.child(kit::field(
            "Note",
            help,
            None,
            kit::TextField::new("screen-section-note", path)
                .name("Note")
                .placeholder("Folder/Note.md")
                .on_change(
                    cx.listener(|root: &mut SplatRoot, words: &str, window, cx| {
                        if let Some(settings) = settings_mut(root, window) {
                            words.clone_into(&mut settings.path);
                        }
                        cx.notify();
                    }),
                ),
        ));
    }
    let chosen = offered
        .iter()
        .position(|name| name.trim().eq_ignore_ascii_case(heading.trim()));
    let choose = kit::Dropdown::new(
        "screen-section-headings",
        "Heading",
        offered.clone(),
        chosen,
    )
    .placeholder(if offered.is_empty() {
        "The note has no headings"
    } else {
        "Choose a heading"
    })
    .blocked((offered.is_empty()).then_some("The note has no headings yet."))
    .on_select(
        cx.listener(move |root: &mut SplatRoot, at: &usize, window, cx| {
            if let (Some(name), Some(settings)) =
                (offered.get(*at).cloned(), settings_mut(root, window))
            {
                settings.heading = name;
            }
            cx.notify();
        }),
    );
    form = form.child(kit::field(
        "Heading",
        Some("Choose one, or type a heading the note does not have yet.".into()),
        None,
        div().flex().flex_col().gap(theme::XS).child(choose).child(
            kit::TextField::new("screen-section-heading", heading)
                .name("Heading")
                .on_change(
                    cx.listener(|root: &mut SplatRoot, words: &str, window, cx| {
                        if let Some(settings) = settings_mut(root, window) {
                            words.clone_into(&mut settings.heading);
                        }
                        cx.notify();
                    }),
                ),
        ),
    ));
    Some(form.into_any_element())
}
