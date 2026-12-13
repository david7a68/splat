//! The session's note saves a moment after the DM stops and at Ctrl+S. If the file
//! changes on disk, show the draft beside the file (`grouped_draft_comparison`).
//! Each view has its own editor and caret. The main draft, left editor, Notes panel and
//! DM screen tiles share the draft's words and typing history (`NoteBody`). Every view's
//! edit goes through [`edited`], so the `/` menu follows each.
use super::NoteView;
use super::with_plan;
use crate::design::memo::{Memo, Revised, Revision};
use crate::gui::{SplatRoot, kit, theme};
use crate::sessions::page::gpui_facade::{EmbedFrom, PreviewContent};
use gpui::{
    AnyElement, App, Context, ElementId, InputHandler as _, InteractiveElement, IntoElement,
    ParentElement, SharedString, Styled, Window, div, prelude::FluentBuilder as _,
};
use splat_content_ui::note_editor::history::{BodyRevision, Snapshot};
use std::{collections::HashMap, sync::Arc};
use theme::{HAIRLINE_WIDTH, READER_MEASURE, S};
use uuid::Uuid;

/// The note editors' GPUI state, by session and view: both page editors and the Notes panel (a
/// section tile keeps its own editor, `screen::tiles`).
#[derive(Default)]
pub(crate) struct State {
    editors: HashMap<(Option<Uuid>, NoteView), kit::NoteHandle>,
    checked_notes: Option<Revision>,
    held_missing: Option<Uuid>,
    /// Words typed while no control has the keyboard (`keys`): the root's interceptor.
    typed_keys: Option<gpui::Subscription>,
    /// The session note was drawn in the page. Ctrl+E outside an editor acts only here.
    pub(super) page_visible: bool,
    previews: Memo<Revision, PreviewRows>,
    /// Open once for each outside version. Typing closes the comparison so we
    /// never align and measure the whole note on each keystroke.
    comparison: Option<Comparison>,
    /// Each view searches its own session note independently.
    find: OwnedFind,
    left_find: OwnedFind,
    panel_find: OwnedFind,
    /// Where words typed or pasted while the keyboard is with the page go in this frame: the
    /// Notes panel's editor, only while the panel drew an editable note (`panel::render`). The
    /// shell writes it once a frame (`set_page_text`), so it never outlives the editor it names.
    page_text: Option<NoteText>,
    /// The `NoteText` the page area gave GPUI as the window's text input in the last frame:
    /// what the platform sends an input method's composition to (tests).
    #[cfg(test)]
    pub(crate) platform_text: Option<NoteText>,
}

struct Comparison {
    seen_at: u64,
    shown_at: Option<BodyRevision>,
}

/// A find bar belongs to one session's note in one view. Changing notes resets
/// the search and its matches so a replace cannot affect another note.
#[derive(Default)]
struct OwnedFind {
    owner: Option<Uuid>,
    find: kit::FindHandle,
}

impl State {
    /// Check all cached editors only when the folder changes. If the open
    /// note disappears, keep its editors until the DM leaves the draft.
    fn retain_editors(&mut self, sessions: &mut super::Sessions) {
        let session = sessions.gv_selected();
        let revision = sessions.gv_notes_revision();
        if self.checked_notes != Some(revision) {
            self.editors.retain(|(id, _), _| {
                *id == session || id.is_none_or(|id| sessions.gv_note_of(id).is_some())
            });
            self.checked_notes = Some(revision);
        } else if let Some(previous) = self.held_missing
            && Some(previous) != session
        {
            for view in [NoteView::Page, NoteView::Left, NoteView::Panel] {
                self.editors.remove(&(Some(previous), view));
            }
        }
        self.held_missing = session.filter(|id| sessions.gv_note_of(*id).is_none());
    }

    /// The page's find bar, for the note drawn in the page now (tests).
    #[cfg(test)]
    pub(super) fn page_find(&self) -> kit::FindHandle {
        self.find.find.clone()
    }
}

impl OwnedFind {
    /// The bar of `owner`'s note: this one while it is that note's, else a new one.
    fn of(&mut self, owner: Option<Uuid>) -> kit::FindHandle {
        if self.owner != owner {
            *self = Self {
                owner,
                find: kit::FindHandle::default(),
            };
        }
        self.find.clone()
    }
}

/// The words the DM types or pastes while the keyboard is with the page (the shell's page area,
/// no control holding it), beside the Notes panel: they go in the panel's note. One path for
/// every way words come: a key's character and a paste from the root's interceptor (`keys`),
/// and an input method's composition, from its first marked text to its commit, through the
/// platform (the page area registers this as its text input, `SplatRoot::page_area`). Each
/// write first gives the note's editor the keyboard, then goes through the editor's own text
/// input (`NoteHandle::input_handler`), so the editor owns a composition and the next words
/// come to it directly. Made only from an editable note the panel drew, and only for this frame.
#[derive(Clone)]
pub(crate) struct NoteText(kit::NoteHandle);

impl NoteText {
    /// The note's editor takes the keyboard, then its text input.
    fn input(&self, window: &mut Window, cx: &mut App) -> impl gpui::InputHandler {
        if !self.0.focused(window, cx) {
            self.0.focus(window, cx);
        }
        self.0.input_handler(cx)
    }

    /// The host is updating. Wait until the draft can take an attachment, then
    /// give the editor first choice and send remaining text through normal input.
    fn paste_item(&self, mut item: Option<gpui::ClipboardItem>, window: &mut Window, cx: &mut App) {
        let note = self.clone();
        window.defer(cx, move |window, cx| {
            if !note.0.paste_from_page(&mut item, window, cx)
                && let Some(words) = item.and_then(|item| item.text())
            {
                note.put(&words, window, cx);
            }
        });
    }

    /// Words typed or pasted, at the note's caret. Text from outside enters the note here: its
    /// line endings become `\n` first.
    fn put(&self, words: &str, window: &mut Window, cx: &mut App) {
        let words = splat_content_ui::note_editor::normalise_line_endings(words);
        self.input(window, cx)
            .replace_text_in_range(None, &words, window, cx);
    }
}

impl gpui::InputHandler for NoteText {
    fn selected_text_range(
        &mut self,
        ignore_disabled_input: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<gpui::UTF16Selection> {
        self.0
            .input_handler(cx)
            .selected_text_range(ignore_disabled_input, window, cx)
    }

    fn marked_text_range(
        &mut self,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<std::ops::Range<usize>> {
        self.0.input_handler(cx).marked_text_range(window, cx)
    }

    fn text_for_range(
        &mut self,
        range_utf16: std::ops::Range<usize>,
        adjusted_range: &mut Option<std::ops::Range<usize>>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<String> {
        self.0
            .input_handler(cx)
            .text_for_range(range_utf16, adjusted_range, window, cx)
    }

    fn replace_text_in_range(
        &mut self,
        replacement_range: Option<std::ops::Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.input(window, cx)
            .replace_text_in_range(replacement_range, text, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<std::ops::Range<usize>>,
        new_text: &str,
        new_selected_range: Option<std::ops::Range<usize>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.input(window, cx).replace_and_mark_text_in_range(
            range_utf16,
            new_text,
            new_selected_range,
            window,
            cx,
        );
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut App) {
        self.0.input_handler(cx).unmark_text(window, cx);
    }

    fn paste(&mut self, item: gpui::ClipboardItem, window: &mut Window, cx: &mut App) {
        self.paste_item(Some(item), window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: std::ops::Range<usize>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<gpui::Bounds<gpui::Pixels>> {
        self.0
            .input_handler(cx)
            .bounds_for_range(range_utf16, window, cx)
    }

    fn character_index_for_point(
        &mut self,
        point: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<usize> {
        self.0
            .input_handler(cx)
            .character_index_for_point(point, window, cx)
    }
}

/// The shell's one write of this frame's `NoteText` (`SplatRoot::render`): the Notes panel's
/// editor when the panel drew an editable note, else none.
pub(crate) fn set_page_text(root: &mut SplatRoot, text: Option<NoteText>) {
    root.pages.sessions.note.page_text = text;
    #[cfg(test)]
    {
        root.pages.sessions.note.platform_text = None;
    }
}

/// The page area's text input, at paint (`SplatRoot::page_area`): GPUI gives it to the platform
/// only while `area` (the page area's handle) holds the keyboard, and the platform sends it an
/// input method's composition and commit.
pub(crate) fn text_input(
    root: &gpui::WeakEntity<SplatRoot>,
    text: NoteText,
    area: &gpui::FocusHandle,
    window: &mut Window,
    cx: &mut App,
) {
    #[cfg(test)]
    if area.is_focused(window) {
        let given = text.clone();
        let _ = root.update(cx, |root, _| {
            root.pages.sessions.note.platform_text = Some(given);
        });
    }
    #[cfg(not(test))]
    let _ = root;
    window.handle_input(area, text, cx);
}

/// This frame's `NoteText`, for the page area's text input (`SplatRoot::page_area`).
pub(crate) fn page_text(root: &SplatRoot) -> Option<NoteText> {
    root.pages.sessions.note.page_text.clone()
}

/// The editor of the open note in this view, if it was drawn: a tile's is the tile's own, while
/// it shows this session's note.
#[cfg(test)]
pub(super) fn handle(root: &SplatRoot, view: &NoteView) -> Option<kit::NoteHandle> {
    match view {
        NoteView::Tile(key) => crate::gui::pages::screen::session_editor(root, key),
        _ => editor_handle(root, view.clone()),
    }
}

fn editor_handle(root: &SplatRoot, view: NoteView) -> Option<kit::NoteHandle> {
    let session = root.app.sessions.gv_selected();
    root.pages
        .sessions
        .note
        .editors
        .get(&(session, view))
        .cloned()
}

/// The page's editor of the open note, if it was drawn (the outline's caret, Ctrl+E).
pub(super) fn page_editor(root: &SplatRoot) -> Option<kit::NoteHandle> {
    editor_handle(root, NoteView::Page)
}

/// The note's keys (`init`'s interceptor): beside the Notes
/// panel, words typed or pasted while no control has the keyboard belong in the note: a stray
/// click leaves the keyboard on nothing while the DM's eyes are on the table. A key's character
/// and a paste are taken here, before the page's own keys (the Library's Space, the run's
/// letters), because a text input hears only a key that nothing else took; they then go the one
/// way of `NoteText`. A composition never comes here: the platform gives it to the page area's
/// text input, the same `NoteText`. (A caret the DM moves, by a key or a press, ends a pending
/// new thought: the editor's `on_move`.)
pub(super) fn keys(
    root: &mut SplatRoot,
    keystroke: &gpui::Keystroke,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let Some(text) = page_text(root) else {
        return;
    };
    let on_nothing = window
        .focused(cx)
        .is_none_or(|focused| focused == root.focus);
    if !on_nothing || root.modal_open(window, cx) {
        return;
    }
    let modifiers = keystroke.modifiers;
    let paste = modifiers.secondary(cx) && !modifiers.alt && keystroke.key == "v";
    let words = if paste {
        let clipboard = cx.read_from_clipboard();
        if !modifiers.shift {
            text.paste_item(clipboard, window, cx);
            cx.stop_propagation();
            cx.notify();
            return;
        }
        clipboard.and_then(|item| item.text())
    } else if !modifiers.control && !modifiers.alt && !modifiers.platform && !modifiers.function {
        keystroke
            .key_char
            .clone()
            .filter(|words| !words.is_empty() && !words.chars().any(char::is_control))
    } else {
        None
    };
    let Some(words) = words.filter(|words| !words.is_empty()) else {
        return;
    };
    text.put(&words, window, cx);
    cx.stop_propagation();
    cx.notify();
}

/// The DM's edit in the note's editor in `view`, in bytes of the whole note, from words of
/// revision `base`: the draft takes it (or refuses it, when it moved on) and answers in the same
/// call. Every view of the note calls it. It never calls the editor's handle (the editor is
/// updating).
pub(crate) fn edited(
    root: &mut SplatRoot,
    view: &NoteView,
    edit: splat_content_ui::note_editor::history::Edit,
    base: splat_content_ui::note_editor::history::BodyRevision,
    cx: &mut Context<SplatRoot>,
) -> Option<kit::EditAnswer> {
    let _ = view;
    let applied = root.app.sessions.gv_note_edit(base, edit);
    let now = root.app.sessions.gv_note_snapshot()?;
    cx.notify();
    Some(kit::EditAnswer { applied, now })
}

/// Ctrl+Z (`back`) or Ctrl+Y in the note's editor in any view: a step of the note's one typing
/// history.
pub(crate) fn stepped(
    root: &mut SplatRoot,
    back: bool,
    cx: &mut Context<SplatRoot>,
) -> Option<Snapshot> {
    root.app.sessions.gv_note_step(back);
    cx.notify();
    root.app.sessions.gv_note_snapshot()
}

pub(super) fn init(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) {
    // Words typed while no control has the keyboard go to the Notes panel's note (`keys`),
    // before any key binding.
    let this = cx.entity().downgrade();
    root.pages.sessions.note.typed_keys =
        Some(cx.intercept_keystrokes(move |event, window, cx| {
            let _ = this.update(cx, |root, cx| keys(root, &event.keystroke, window, cx));
        }));
}

/// The right edge of the draft can be dragged.
const NOTE_COLUMN: &str = "session_note_frame";
/// The note frame's padding and hairline, on both sides.
fn frame_edges() -> gpui::Pixels {
    (S + HAIRLINE_WIDTH) * 2.0
}

/// The note frame's natural width: the reader's measure and the frame's edges.
pub(super) fn natural_frame_width() -> gpui::Pixels {
    READER_MEASURE + frame_edges()
}

/// Room kept free at the note column's right edge for its splitter's inner half, so the note's
/// scroll bar and frame never lie under the splitter.
pub(super) fn splitter_gutter() -> gpui::Pixels {
    theme::SPLITTER_WIDTH / 2.0
}

/// A saved width wins over the space the page offers the draft.
pub(super) fn column(natural: gpui::Pixels) -> kit::EdgeColumn {
    kit::EdgeColumn::new(
        NOTE_COLUMN,
        kit::edge::Side::Left,
        natural,
        theme::PANEL_MIN_WIDTH..=gpui::px(f32::MAX),
    )
    .page_keeps(gpui::px(0.0))
    .name(kit::edge::column_words(NOTE_COLUMN))
}

/// Both searches stay with their own editor, but take up one row above
/// the pair. A single editor keeps its bar inside its own column.
#[derive(Default)]
pub(super) struct SearchRow {
    left: Option<AnyElement>,
    main: Option<AnyElement>,
}

impl SearchRow {
    pub(super) fn render(
        self,
        left: gpui::Pixels,
        start: gpui::Pixels,
        width: gpui::Pixels,
    ) -> Option<gpui::Div> {
        (self.left.is_some() || self.main.is_some()).then(|| {
            kit::flex_row()
                .flex_none()
                .gap(start - left)
                .child(div().w(left).children(self.left))
                .child(div().w(width).children(self.main))
        })
    }
}

pub(super) fn render(
    root: &mut SplatRoot,
    searches: Option<&mut SearchRow>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let (editor, note) = drawn_editor(root, Frame::Page, searches, window, cx);
    root.pages.sessions.note.page_visible = note.is_some();
    editor
}

pub(super) fn left_editor(
    root: &mut SplatRoot,
    width: gpui::Pixels,
    searches: &mut SearchRow,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    drawn_editor(root, Frame::Left(width), Some(searches), window, cx).0
}

#[derive(Clone, Copy)]
enum Frame {
    Page,
    Left(gpui::Pixels),
    Panel,
}

/// The Notes panel's editor, with the `NoteText` of the note it drew: words typed or pasted
/// beside the page go there in this frame (`set_page_text`). None when no editor was drawn.
pub(super) fn panel_editor(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, Option<NoteText>) {
    let (editor, handle) = drawn_editor(root, Frame::Panel, None, window, cx);
    (editor, handle.map(NoteText))
}

/// Lookup indexes a session note by its file path, independent of session_id.
pub(crate) fn document(
    campaigns: &crate::campaigns::Campaigns,
    file: &std::path::Path,
) -> Option<crate::lookup::NoteFile> {
    let path = crate::world::indexed_path(&campaigns.active_campaign()?.path, file);
    Some(crate::lookup::NoteFile::new(
        crate::world::note_id(&path),
        &path,
    ))
}

/// The note's editor and its handle, or a message and none when the note cannot be opened.
fn drawn_editor(
    root: &mut SplatRoot,
    frame: Frame,
    searches: Option<&mut SearchRow>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, Option<kit::NoteHandle>) {
    let session = root.app.sessions.gv_selected();
    let Some(mut now) = root.app.sessions.gv_note_snapshot() else {
        let fault = kit::Message::new(kit::Tone::Error, "This note could not be opened.");
        return (fault.into_any_element(), None);
    };
    let state = &mut root.pages.sessions.note;
    state.retain_editors(&mut root.app.sessions);
    // Keep each editor and its search tied to the same view.
    let (view, slot, find_id, find) = match frame {
        Frame::Page => (NoteView::Page, "page", "session-note-find", &mut state.find),
        Frame::Left(_) => (
            NoteView::Left,
            "left",
            "session-left-find",
            &mut state.left_find,
        ),
        Frame::Panel => (
            NoteView::Panel,
            "panel",
            "session-panel-find",
            &mut state.panel_find,
        ),
    };
    let find = find.of(session);
    let in_panel = matches!(frame, Frame::Panel);
    let handle = state
        .editors
        .entry((session, view.clone()))
        .or_insert_with(|| {
            // The Notes panel shows the note's part: from its `What happened` heading on, as the
            // words now give it (`notes_part_start`), or from the caret's block while that is
            // higher. Every byte the editor takes and gives stays a byte of the whole note.
            match frame {
                Frame::Panel => kit::NoteHandle::part(
                    "",
                    splat_content_ui::note_editor::PartRule::ToTheEnd(
                        crate::sessions::notes_part_start,
                    ),
                    window,
                    cx,
                ),
                Frame::Page | Frame::Left(_) => kit::NoteHandle::new("", window, cx),
            }
        })
        .clone();
    // The draft's note, now: the editor follows it (by its logged changes, the DM's selection
    // with them) before the reads below. The same catch-up the editor makes when it is drawn.
    handle.follow(&now, window, cx);
    // Opening a line places the caret only. Words typed elsewhere can use
    // the same line and spacing as the editor's own first keystroke.
    if view != NoteView::Left && root.app.sessions.gv_wants_focus() {
        handle.focus(window, cx);
        if let Some(line) = root.app.sessions.gv_take_focus() {
            handle.open_line(line, window, cx);
        }
        // The caret the editor shows, of the draft's words now (else the words wait).
        let taken = root
            .app
            .sessions
            .gv_take_words(|revision, words| handle.at_caret(revision, words, window, cx));
        if taken == Some(true)
            && let Some(updated) = root.app.sessions.gv_note_snapshot()
        {
            now = updated;
            handle.follow(&now, window, cx);
        }
    }
    // A place the plan wrote to (rewards under `Loot and rewards`) comes into view, focus or
    // not: the editor brings its caret into view. The place is read against the draft.
    if let Some(caret) = root.app.sessions.gv_take_caret_to_show(&view) {
        handle.set_caret(caret, window, cx);
    }
    // The page resets this before drawing both editors. Either one can own
    // Ctrl+S. On other pages the Notes panel is the only editor of this note.
    let focused = handle.focused(window, cx);
    if focused || in_panel {
        root.app.sessions.gv_note_has_focus(focused);
    }
    let id = ElementId::Name(SharedString::from(format!(
        "session-note-{}-{slot}",
        session.map_or_else(String::new, |id| id.to_string()),
    )));
    let (on_edit, on_step, on_move) = (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
    // The Notes panel takes the words typed while the page area has the keyboard
    // (`NoteText`): its ring shows then, so the DM sees where they go.
    let typed_here = in_panel && root.focus.is_focused(window);
    let file = session.and_then(|session| {
        let note = root.app.sessions.gv_note_of(session)?;
        Some(std::rc::Rc::<std::path::Path>::from(note.path.as_path()))
    });
    let from = file
        .as_deref()
        .and_then(|file| document(&root.app.campaigns, file));
    let revision = now.revision;
    let editor = kit::NoteEditor::new(
        id,
        now,
        crate::gui::links::note_links(root, cx, crate::gui::links::Host::Session(session)),
    )
    .handle(&handle)
    .name(match frame {
        Frame::Left(_) => "Left note text",
        Frame::Page | Frame::Panel => "Note text",
    })
    .typed_here(typed_here)
    .fill()
    .document(from.clone())
    .on_note_link(follow_link(from, cx))
    .on_edit(move |edit, base, _, cx| {
        on_edit
            .update(cx, |root, cx| edited(root, &view, edit, base, cx))
            .ok()
            .flatten()
    })
    .on_move(move |_, cx| {
        let _ = on_move.update(cx, |root, _| root.app.sessions.gv_caret_moved());
    })
    .on_step(move |back, _, cx| {
        on_step
            .update(cx, |root, cx| stepped(root, back, cx))
            .ok()
            .flatten()
    });
    let editor = match file {
        Some(file) => editor.file(file),
        None => editor,
    };
    let editor = editor.find(&find);
    let editor = if !in_panel
        && !handle.is_source(cx)
        && let Some(items) = previews(root)
    {
        let targets = Arc::clone(&items.targets);
        editor
            .previews(kit::markdown::Previews::new(revision, items.rows.clone()))
            .on_destination(kit::on_edit(
                cx,
                |root, to: &crate::lookup::card::Destination| {
                    root.app.sessions.gv_open_destination(to);
                },
            ))
            .on_embed(kit::on_edit(
                cx,
                move |root, file: &crate::lookup::NoteFile| match targets.get(file) {
                    Some(EmbedFrom::Session(id)) => root.app.sessions.gv_open_session(*id),
                    Some(EmbedFrom::Note(id)) => root.app.sessions.gv_open_entry(*id),
                    None => {}
                },
            ))
    } else {
        editor
    };
    let host = || {
        div()
            .key_context("SessionNote")
            .on_action(find.on_find())
            .on_action(find.on_replace())
    };
    let mut bar = find.is_open().then(|| {
        kit::FindBar::new(find_id, &find)
            .placeholder("Find in note")
            .stacked(matches!(frame, Frame::Left(width) if width < theme::PANEL_MIN_WIDTH))
    });
    if let Some(searches) = searches
        && let Some(bar) = bar.take()
    {
        let search = host().w_full().child(bar).into_any_element();
        if matches!(frame, Frame::Left(_)) {
            searches.left = Some(search);
        } else {
            searches.main = Some(search);
        }
    }
    let drawn = host()
        .child(find.region())
        .relative()
        .size_full()
        .flex()
        .flex_col()
        // The page's column owns the width. Only the separate Notes panel
        // needs a measure here.
        .when(in_panel, |panel| panel.max_w(natural_frame_width()))
        .children(bar)
        .child(div().flex_1().min_h_0().child(editor))
        .into_any_element();
    (
        with_comparison(root, drawn, &handle, revision, cx),
        Some(handle),
    )
}

/// A pressed note link, by the note it names (the Reader's typed routing, `on_note`): the one
/// routing for the editor's drawn blocks and source, so they cannot differ. Every
/// other link keeps the Reader's own (a web link opens the browser).
pub(crate) fn follow_link(
    from: Option<crate::lookup::NoteFile>,
    cx: &mut Context<SplatRoot>,
) -> impl Fn(&str, &mut Window, &mut App) + 'static {
    kit::on_edit(cx, move |root, target: &str| {
        let index = root.app.lookup.index();
        root.app
            .sessions
            .gv_open_link(index.as_deref(), target, from.as_ref());
    })
}

/// Ctrl+E on the page, or Source below the draft. No change to the draft.
pub(crate) fn toggle_note_source(root: &mut SplatRoot, window: &mut Window, cx: &mut App) {
    if root.pages.sessions.note.page_visible
        && let Some(editor) = page_editor(root)
    {
        root.app.sessions.gv_cancel_note_jump();
        editor.focus(window, cx);
        editor.toggle_source(window, cx);
    }
}

/// Convert the session's preview data to GPUI strings once per change. The
/// link target belongs to the file shown at preparation time, even after a rename.
struct PreviewRows {
    rows: Revised<Arc<[kit::markdown::Preview]>>,
    targets: Arc<HashMap<crate::lookup::NoteFile, EmbedFrom>>,
}

fn previews(root: &mut SplatRoot) -> Option<&PreviewRows> {
    let index = root.app.lookup.index();
    let items = with_plan(root, |sessions, _, _, plan| {
        sessions.gv_note_previews(index.as_deref(), plan, sessions.agenda_open())
    })??;
    let kept = &mut root.pages.sessions.note.previews;
    Some(kept.get_or(items.revision(), || {
        use kit::markdown::PreviewContent as Show;
        let mut targets = HashMap::new();
        let rows = items
            .iter()
            .map(|item| kit::markdown::Preview {
                range: item.range.clone(),
                content: match &item.content {
                    PreviewContent::Hidden => Show::Hidden,
                    PreviewContent::EmptySection => Show::EmptySection,
                    PreviewContent::Summary(line) => Show::Summary(line.clone().into()),
                    PreviewContent::Warning(line) => Show::Warning(line.clone().into()),
                    PreviewContent::Embed {
                        file,
                        label,
                        words,
                        from,
                    } => {
                        targets.insert(file.clone(), from.clone());
                        Show::Embed {
                            file: file.clone(),
                            label: label.clone().into(),
                            words: words.clone().into(),
                        }
                    }
                },
            })
            .collect();
        PreviewRows {
            rows: Revised::new(rows),
            targets: Arc::new(targets),
        }
    }))
}

/// A conflict stops disk writes. Keep this view's editor, caret and input target alive
/// below the two versions while the DM continues writing in the local draft.
fn with_comparison(
    root: &mut SplatRoot,
    editor: AnyElement,
    handle: &kit::NoteHandle,
    revision: BodyRevision,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let Some((seen_at, draft, disk)) = root.app.sessions.gv_conflict_texts() else {
        return editor;
    };
    let session = root.app.sessions.gv_selected();
    let comparison = &mut root.pages.sessions.note.comparison;
    if comparison
        .as_ref()
        .is_none_or(|view| view.seen_at != seen_at)
    {
        handle.reveal_caret(cx);
        *comparison = Some(Comparison {
            seen_at,
            shown_at: Some(revision),
        });
    }
    let shown = comparison
        .as_ref()
        .is_some_and(|view| view.shown_at == Some(revision));
    let id = ElementId::Name(SharedString::from(format!(
        "session-conflict-{}",
        session.map_or_else(String::new, |id| id.to_string())
    )));
    kit::v_flex()
        .size_full()
        .gap(S)
        .children(super::banner::take_note_warning(root, cx))
        .children(shown.then(|| {
            kit::target(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(kit::DraftComparison::new(id, draft, disk)),
                "Session note comparison",
            )
        }))
        .children(shown.then(kit::rule))
        .child(
            kit::flex_row()
                .gap(S)
                .items_center()
                .child(kit::label("Local draft", 0))
                .child(
                    kit::Button::quiet(
                        "session-draft-compare",
                        if shown {
                            "Hide comparison"
                        } else {
                            "Compare changes"
                        },
                    )
                    .on_click(kit::clicked(cx, move |root| {
                        if let Some(view) = &mut root.pages.sessions.note.comparison {
                            view.shown_at = (!shown).then_some(revision);
                        }
                    })),
                ),
        )
        .child(div().flex_1().min_h_0().child(editor))
        .into_any_element()
}
