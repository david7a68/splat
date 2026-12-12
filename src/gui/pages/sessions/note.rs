//! The session's note: words to write in an
//! editor that saves a moment after the DM stops (and at Ctrl+S), or the same words to read;
//! and, while the file changed on disk, the draft beside the file (`grouped_draft_comparison`).
//! Each view of the note (`NoteView`: the page, the Notes panel, a DM screen section tile) has
//! its own editor, so each keeps its own caret; the words and their one typing history are the
//! draft's (`NoteBody`), whichever view is drawn: Ctrl+Z in the panel steps the same history as
//! on the page. Every view's edit goes through [`edited`], so the `/` menu follows each.
use super::NoteView;
use super::with_plan;
use crate::gui::{SplatRoot, kit, theme};
use crate::sessions::page::gpui_facade::{LineAt, ReadPart, ReadPlace, ReadView};
use gpui::{
    AnyElement, App, Context, ElementId, InputHandler as _, InteractiveElement, IntoElement,
    ParentElement, SharedString, Styled, Window, div,
};
use splat_content_ui::note_editor::history::Snapshot;
use std::collections::HashMap;
use theme::{HAIRLINE_WIDTH, READER_MEASURE, S};
use uuid::Uuid;

/// The note editors' GPUI state, by session and view: the page's and the Notes panel's (a
/// section tile keeps its own editor, `screen::tiles`).
#[derive(Default)]
pub(crate) struct State {
    pub(super) editors: HashMap<(Option<Uuid>, NoteView), kit::NoteHandle>,
    /// The folder this set of editors was checked against. A missing note keeps
    /// its editors until the DM leaves it.
    checked_notes: Option<crate::design::memo::Revision>,
    held_missing: Option<Uuid>,
    /// Words typed while no control has the keyboard (`keys`): the root's interceptor.
    typed_keys: Option<gpui::Subscription>,
    /// The plan column's place in the focus tree: a plan control has the keyboard inside it.
    plan_focus: Option<gpui::FocusHandle>,
    /// The Read view's column: its links are Tab stops that come into its view.
    read_scroll: gpui::ScrollHandle,
    /// The jump from Write or the outline. Only the part containing the line lands it.
    read_jump: kit::markdown::PaneJump<Uuid>,
    read_jump_part: usize,
    /// Visibility and source probes for the last layout of Session Read.
    read_folds: Option<ReadFolds>,
    /// The session page drew `Read` or `Write` in the last frame, beside the plan or not
    /// (`session::render`): what Ctrl+E acts on.
    pub(super) read_toggle: Option<bool>,
    /// The find in the page's note, in Write and in Read, and in the Notes panel's (`kit::find`),
    /// each owned by the session note it is drawn on.
    find: OwnedFind,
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

/// A find bar and its owner: one session's note in one view (the page's, or the Notes
/// panel's). Its words, current match, held place and the replace of its matches are that
/// note's only: when the view draws another session's note, the bar is that note's, a new one,
/// so nothing found in one note can replace words in another.
#[derive(Default)]
struct OwnedFind {
    owner: Option<Uuid>,
    find: kit::FindHandle,
}

impl State {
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
    let page_editor = || {
        let session = root.app.sessions.gv_selected();
        root.pages
            .sessions
            .note
            .editors
            .get(&(session, view.clone()))
            .cloned()
    };
    match view {
        NoteView::Tile(key) => crate::gui::pages::screen::session_editor(root, key),
        NoteView::Page | NoteView::Panel => page_editor(),
    }
}

/// The page's editor of the open note, if it was drawn (the outline's caret, Ctrl+E).
pub(super) fn page_editor(root: &SplatRoot) -> Option<kit::NoteHandle> {
    let session = root.app.sessions.gv_selected();
    root.pages
        .sessions
        .note
        .editors
        .get(&(session, NoteView::Page))
        .cloned()
}

/// The plan column's focus handle, made once (`session::render` tracks it on the plan).
pub(super) fn plan_focus(root: &mut SplatRoot, cx: &mut App) -> gpui::FocusHandle {
    root.pages
        .sessions
        .note
        .plan_focus
        .get_or_insert_with(|| cx.focus_handle())
        .clone()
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

/// What the note's editors follow: the draft's snapshot.
fn snapshot(root: &SplatRoot) -> Option<Snapshot> {
    root.app.sessions.gv_note_snapshot()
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
    let now = snapshot(root)?;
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
    snapshot(root)
}

pub(super) fn init(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let _ = window;
    // Words typed while no control has the keyboard go to the Notes panel's note (`keys`),
    // before any key binding.
    let this = cx.entity().downgrade();
    root.pages.sessions.note.typed_keys =
        Some(cx.intercept_keystrokes(move |event, window, cx| {
            let _ = this.update(cx, |root, cx| keys(root, &event.keystroke, window, cx));
        }));
    super::form::init(cx);
}

/// The note's column beside the plan, whose edge the DM drags.
const NOTE_COLUMN: &str = "session_note_frame";
/// The note frame's padding and hairline, on both sides.
fn frame_edges() -> gpui::Pixels {
    (S + HAIRLINE_WIDTH) * 2.0
}

/// The note frame's natural width: the reader's measure and the frame's edges.
fn natural_frame_width() -> gpui::Pixels {
    READER_MEASURE + frame_edges()
}

/// The note frame's width: the width the DM dragged the note's column to, else the reader's measure
/// and the frame's edges. Write and Read share it, in every layout, so a switch moves no line end.
pub(super) fn frame_width(cx: &gpui::App) -> gpui::Pixels {
    kit::edge::column_width(NOTE_COLUMN, cx).map_or_else(natural_frame_width, gpui::px)
}

/// Room kept free at the note column's right edge for its splitter's inner half, so the note's
/// scroll bar and frame never lie under the splitter.
pub(super) fn splitter_gutter() -> gpui::Pixels {
    theme::SPLITTER_WIDTH / 2.0
}

/// The note's column beside the plan: until the DM drags its edge it has the frame's natural width,
/// and the room beside it stays empty. A drag keeps it at least `PANEL_MIN_WIDTH`, and it may take
/// the whole room (`page_keeps(0)`). Home on its splitter gives the natural width back.
pub(super) fn column() -> kit::EdgeColumn {
    kit::EdgeColumn::new(
        NOTE_COLUMN,
        kit::edge::Side::Left,
        natural_frame_width(),
        theme::PANEL_MIN_WIDTH..=gpui::px(f32::MAX),
    )
    .page_keeps(gpui::px(0.0))
    .name(kit::edge::column_words(NOTE_COLUMN))
}

/// The note: its editor, or its Read view.
pub(super) fn render(
    root: &mut SplatRoot,
    beside: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    if root.app.sessions.gv_reading_note() {
        read(root, beside, cx)
    } else {
        editor(root, Frame::Page, window, cx)
    }
}

/// The two views of the note that Sessions draws: a tile draws its own (`NoteView::Tile`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Frame {
    Page,
    Panel,
}

impl Frame {
    fn view(self) -> NoteView {
        match self {
            Self::Page => NoteView::Page,
            Self::Panel => NoteView::Panel,
        }
    }
}

/// The note's editor, on the page or in the Notes panel (`frame`).
pub(super) fn editor(
    root: &mut SplatRoot,
    frame: Frame,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    drawn_editor(root, frame, window, cx).0
}

/// The Notes panel's editor, with the `NoteText` of the note it drew: words typed or pasted
/// beside the page go there in this frame (`set_page_text`). None when no editor was drawn.
pub(super) fn panel_editor(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, Option<NoteText>) {
    let (editor, handle) = drawn_editor(root, Frame::Panel, window, cx);
    (editor, handle.map(NoteText))
}

/// The note's editor and its handle, or a message and none when the note cannot be opened.
fn drawn_editor(
    root: &mut SplatRoot,
    frame: Frame,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, Option<kit::NoteHandle>) {
    let view = &frame.view();
    let session = root.app.sessions.gv_selected();
    let Some(now) = snapshot(root) else {
        let fault = kit::Message::new(kit::Tone::Error, "This note could not be opened.");
        return (fault.into_any_element(), None);
    };
    // Use the list's id index only when the folder changes. Page and panel
    // share this check even when they draw the same note together.
    let state = &mut root.pages.sessions.note;
    let sessions = &mut root.app.sessions;
    let revision = sessions.gv_notes_revision();
    if state.checked_notes != Some(revision) {
        state.editors.retain(|(id, _), _| {
            *id == session || id.is_none_or(|id| sessions.gv_note_of(id).is_some())
        });
        state.checked_notes = Some(revision);
    } else if let Some(previous) = state.held_missing
        && Some(previous) != session
    {
        for view in [NoteView::Page, NoteView::Panel] {
            state.editors.remove(&(Some(previous), view));
        }
    }
    state.held_missing = session.filter(|id| sessions.gv_note_of(*id).is_none());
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
                Frame::Page => kit::NoteHandle::new("", window, cx),
            }
        })
        .clone();
    // The draft's note, now: the editor follows it (by its logged changes, the DM's selection
    // with them) before the reads below. The same catch-up the editor makes when it is drawn.
    handle.follow(&now, window, cx);
    // A request for the keyboard: a fresh line under What happened, or words typed elsewhere
    // put in at the caret. Each is the draft's own write; the editor follows it.
    if root.app.sessions.gv_wants_focus() {
        handle.focus(window, cx);
        if let Some(caret) = root.app.sessions.gv_take_focus()
            && let Some(now) = snapshot(root)
        {
            handle.follow(&now, window, cx);
            handle.set_caret(caret, window, cx);
        }
        // The caret the editor shows, of the draft's words now (else the words wait).
        let caret = handle.read(cx).whole_caret();
        if root.app.sessions.gv_take_words(caret) == Some(true)
            && let Some(now) = snapshot(root)
        {
            handle.follow(&now, window, cx);
        }
    }
    // A place the plan wrote to (rewards under `Loot and rewards`) comes into view, focus or
    // not: the editor brings its caret into view. The place is read against the draft.
    if let Some(caret) = root.app.sessions.gv_take_caret_to_show(view) {
        handle.set_caret(caret, window, cx);
    }
    let focused = handle.focused(window, cx);
    // Elsewhere is a plan control: not the note's own `/` search field, the tabs or a control
    // outside the plan, which in the tab layout would swap the note (and its menu) for the plan.
    let elsewhere = root
        .pages
        .sessions
        .note
        .plan_focus
        .as_ref()
        .is_some_and(|plan| plan.contains_focused(window, cx));
    root.app
        .sessions
        .gv_note_has_focus(view, focused, elsewhere);
    let id = ElementId::Name(SharedString::from(format!(
        "session-note-{}-{}",
        session.map_or_else(String::new, |id| id.to_string()),
        match frame {
            Frame::Panel => "panel",
            Frame::Page => "page",
        }
    )));
    let now = snapshot(root).unwrap_or(now);
    let (on_edit, on_step, on_move) = (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
    let edits = view.clone();
    // The Notes panel takes the words typed while the page area has the keyboard
    // (`NoteText`): its ring shows then, so the DM sees where they go.
    let typed_here = matches!(frame, Frame::Panel) && root.focus.is_focused(window);
    let file = session.and_then(|session| {
        let note = root.app.sessions.gv_note_of(session)?;
        Some(std::rc::Rc::<std::path::Path>::from(note.path.as_path()))
    });
    let editor = kit::NoteEditor::new(
        id,
        now,
        crate::gui::links::note_links(root, cx, crate::gui::links::Host::Session(session)),
    )
    .handle(&handle)
    .name("Note text")
    .typed_here(typed_here)
    .fill()
    .on_note_link(follow_link(cx))
    .on_edit(move |edit, base, _, cx| {
        on_edit
            .update(cx, |root, cx| edited(root, &edits, edit, base, cx))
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
    let find = match frame {
        Frame::Page => root.pages.sessions.note.find.of(session),
        Frame::Panel => root.pages.sessions.note.panel_find.of(session),
    };
    let editor = editor.find(&find);
    let drawn = div()
        .key_context("SessionNote")
        .on_action(find.on_find())
        .on_action(find.on_replace())
        .child(find.region())
        .relative()
        .size_full()
        .flex()
        .flex_col()
        // The page's note frame has the DM's width; the Notes panel's is its own (the natural
        // measure in the side panel).
        .max_w(match frame {
            Frame::Panel => natural_frame_width(),
            Frame::Page => frame_width(cx),
        })
        .child(
            kit::FindBar::new(
                match frame {
                    Frame::Page => "session-note-find",
                    Frame::Panel => "session-panel-find",
                },
                &find,
            )
            .placeholder("Find in note"),
        )
        .child(div().flex_1().min_h_0().child(editor))
        .into_any_element();
    (drawn, Some(handle))
}

/// A pressed note link, by the note it names (the Reader's typed routing, `on_note`): the one
/// routing for Read and for the editor's drawn blocks and source, so they cannot differ. Every
/// other link keeps the Reader's own (a web link opens the browser).
pub(super) fn follow_link(
    cx: &mut Context<SplatRoot>,
) -> impl Fn(&str, &mut Window, &mut App) + 'static {
    kit::on_edit(cx, |root, target: &str| {
        let index = root.app.lookup.index();
        root.app.sessions.gv_open_link(index.as_deref(), target);
    })
}

/// Read or Write, by the tab row's button or Ctrl+E, while the page offers it: the other view
/// opens at the DM's place. Write to Read: Read's line of the note's line the caret is on comes
/// to Read's top (`ReadView::read_place`, Read's jump). Read to Write: the caret goes to the
/// note's line at Read's top (`ReadView::note_byte`), and the editor shows it.
pub(crate) fn toggle_reading(root: &mut SplatRoot, cx: &mut App) {
    let Some(beside) = root.pages.sessions.note.read_toggle else {
        return;
    };
    let index = root.app.lookup.index();
    let view = with_plan(root, |sessions, _, book, plan| {
        sessions.gv_read(index.as_deref(), plan, beside, book)
    })
    .flatten();
    let caret = page_editor(root)
        .and_then(|handle| handle.read(cx).whole_caret())
        .map(|(_, caret)| caret);
    if root.app.sessions.gv_reading_note() {
        // The caret stays while Read shows its line: the DM read where they wrote.
        let state = &root.pages.sessions.note;
        let top = view
            .filter(|view| caret.is_none_or(|caret| !read_shows(state, view, caret)))
            .and_then(|view| read_top(state, &view));
        root.app.sessions.gv_toggle_reading();
        if let Some(byte) = top {
            root.app.sessions.gv_show_in_write(byte);
        }
    } else {
        root.app.sessions.gv_toggle_reading();
        if !view
            .zip(caret)
            .is_some_and(|(view, byte)| jump_in_read(root, view, byte))
        {
            root.pages
                .sessions
                .note
                .read_scroll
                .set_offset(gpui::point(gpui::px(0.), gpui::px(0.)));
        }
    }
}

pub(super) fn jump(root: &mut SplatRoot, byte: usize) {
    if root.app.sessions.gv_reading_note() {
        let index = root.app.lookup.index();
        let beside = root.pages.sessions.note.read_toggle.unwrap_or(false);
        let view = with_plan(root, |sessions, _, book, plan| {
            sessions.gv_read(index.as_deref(), plan, beside, book)
        })
        .flatten();
        if view.is_some_and(|view| jump_in_read(root, view, byte)) {
            return;
        }
        root.app.sessions.gv_toggle_reading();
    }
    root.app.sessions.gv_show_in_write(byte);
}

fn jump_in_read(root: &mut SplatRoot, view: ReadView, byte: usize) -> bool {
    let (Some(id), Some(ReadPlace { part, at })) =
        (root.app.sessions.gv_selected(), view.read_place(byte))
    else {
        return false;
    };
    // An embed can put the target in a wholly hidden part with no reader to land the jump.
    let snapshot = &view.snapshot;
    snapshot.folds.update(|folds| {
        folds.follow(snapshot);
        let len = snapshot.words.len();
        folds.open_at(byte..byte, len, &(0..len));
    });
    let note = &mut root.pages.sessions.note;
    note.read_jump_part = part;
    note.read_jump.ask_line(id, None, at, &note.read_scroll);
    true
}

/// Whether Read's column shows Read's line of the note's byte `at`, from its parts' last layout.
fn read_shows(
    state: &State,
    view: &crate::sessions::page::gpui_facade::ReadView,
    at: usize,
) -> bool {
    let column = state.read_scroll.bounds();
    view.read_place(at)
        .and_then(|place| {
            state
                .read_folds
                .as_ref()?
                .parts
                .get(place.part)?
                .probe()?
                .point(place.at)
        })
        .is_some_and(|point| column.top() <= point.y && point.y < column.bottom())
}

/// The note's byte at the top of Read's column, from its parts' last layout: the line of the
/// first part that reaches below the column's top.
fn read_top(state: &State, view: &crate::sessions::page::gpui_facade::ReadView) -> Option<usize> {
    let column = state.read_scroll.bounds();
    state
        .read_folds
        .as_ref()?
        .parts
        .iter()
        .enumerate()
        .find_map(|(part, shown)| {
            let probe = shown.probe()?;
            let (top, bottom) = probe.document_extent()?;
            if bottom <= column.top() {
                return None;
            }
            let y = top.max(column.top()) + gpui::px(1.);
            let at = probe.at(gpui::point(column.left(), y))?;
            view.note_byte(ReadPlace { part, at })
        })
}

/// A note link pressed in Read, by where it goes, as the reader of its words found it
/// (`kit::markdown::OnNote`): an embedded note's own links go where that note says.
fn follow_destination(
    cx: &mut Context<SplatRoot>,
) -> impl Fn(&crate::lookup::card::Destination, &mut Window, &mut App) + 'static {
    kit::on_edit(cx, |root, to: &crate::lookup::card::Destination| {
        root.app.sessions.gv_open_destination(to);
    })
}

/// Read splits one draft at each embed and at the plan summary. Project
/// its folded bodies into these parts once when either the view or folds change.
struct ReadFolds {
    key: (crate::design::memo::Revision, u64),
    parts: Vec<PartFold>,
    summary_hidden: bool,
}

enum PartFold {
    Text(kit::markdown::HiddenSections, kit::markdown::SourceProbe),
    Inset,
    Hidden(usize),
}

impl PartFold {
    /// Map the draft's ranges to a single part. Only nonblank lines have
    /// source positions. Each text part has at least one such line.
    fn text(
        lines: &[LineAt],
        len: usize,
        hidden: &[&splat_content_ui::note_editor::folds::Fold],
    ) -> Self {
        use crate::design::memo::Revised;
        use std::rc::Rc;
        let start = lines[0].note;
        let last = lines[lines.len() - 1].note;
        if let Some(fold) = hidden.first()
            && fold.body.start <= start
            && last < fold.body.end
        {
            // The first line may be in an unrelated child. Open only
            // this parent and let the visible part find the exact match.
            return PartFold::Hidden(fold.body.start);
        }
        let local = |at| {
            if at < start {
                return 0;
            }
            lines
                .get(lines.partition_point(|line| line.note < at))
                .map_or(len, |line| line.read)
        };
        let ranges = hidden
            .iter()
            .take_while(|fold| fold.line.start <= last)
            .filter_map(|fold| {
                // A heading removed with an empty section or the plan
                // must not give its arrow state to the following line.
                let line = if fold.line.start < start {
                    0
                } else {
                    let at = lines
                        .binary_search_by_key(&fold.line.start, |line| line.note)
                        .ok()?;
                    lines[at].read
                };
                Some((line, local(fold.body.start)..local(fold.body.end)))
            })
            .collect();
        PartFold::Text(Rc::new(Revised::new(ranges)), Default::default())
    }

    fn probe(&self) -> Option<&kit::markdown::SourceProbe> {
        match self {
            Self::Text(_, probe) => Some(probe),
            _ => None,
        }
    }
}

impl ReadFolds {
    fn of<'a>(view: &ReadView, kept: &'a mut Option<Self>) -> &'a Self {
        view.snapshot.folds.update(|folds| {
            folds.follow(&view.snapshot);
            let key = (view.revision, folds.revision());
            if kept.as_ref().is_some_and(|old| old.key == key) {
                return;
            }
            let parts = || view.before.iter().chain(&view.after);
            // The session title is outside Read. Its fold in Write must not
            // hide the entire document without a control to open it.
            let first = parts()
                .find_map(|part| match part {
                    ReadPart::Words { lines, .. } => lines.first().map(|line| line.note),
                    _ => None,
                })
                .unwrap_or(view.snapshot.words.len());
            let hidden = folds.hidden(&(first..view.snapshot.words.len()));
            let from = |at| &hidden[hidden.partition_point(|fold| fold.body.end <= at)..];
            let hides = |at| from(at).first().is_some_and(|fold| fold.body.contains(&at));
            let parts = parts()
                .map(|part| {
                    let (words, lines) = match part {
                        ReadPart::Words { words, lines } => (words, lines),
                        ReadPart::Embed { note, .. } | ReadPart::Gone(note, _) => {
                            return if hides(*note) {
                                PartFold::Hidden(*note)
                            } else {
                                PartFold::Inset
                            };
                        }
                    };
                    PartFold::text(lines, words.len(), from(lines[0].note))
                })
                .collect();
            *kept = Some(Self {
                key,
                parts,
                summary_hidden: view.summary.as_ref().is_some_and(|(at, _)| hides(*at)),
            });
        });
        kept.as_ref().expect("just prepared")
    }
}

/// The note's Read view: its words as prose, `Nothing written yet.` with `Write` when empty.
fn read(root: &mut SplatRoot, beside: bool, cx: &mut Context<SplatRoot>) -> AnyElement {
    let index = root.app.lookup.index();
    let Some(view) = with_plan(root, |sessions, _, book, plan| {
        sessions.gv_read(index.as_deref(), plan, beside, book)
    })
    .flatten() else {
        return div().into_any_element();
    };
    let measure = frame_width(cx) - frame_edges();
    let session = root.app.sessions.gv_selected();
    let find = root.pages.sessions.note.find.of(session);
    let owner = ElementId::Name(
        format!(
            "session-reader-{}",
            session.map_or_else(String::new, |id| id.to_string())
        )
        .into(),
    );
    let mut column = kit::v_flex()
        .gap(S)
        .max_w(measure)
        .relative()
        .child(kit::markdown::select::entry(owner.clone(), None));
    if !view.written {
        column = column.child(
            kit::h_flex()
                .gap(S)
                .child(kit::secondary_text("Nothing written yet."))
                .child(
                    kit::Link::new("note-read-write", "Write").on_click(kit::clicked(cx, |root| {
                        root.app.sessions.gv_write();
                    })),
                ),
        );
    } else {
        let note = &mut root.pages.sessions.note;
        note.read_jump
            .shown(root.app.sessions.gv_selected().as_ref());
        let read = Read {
            folds: ReadFolds::of(&view, &mut note.read_folds),
            sections: kit::markdown::ReadSections::new(view.snapshot),
            scroll: note.read_scroll.clone(),
            find: find.clone(),
            landing: (note.read_jump_part, note.read_jump.landing().clone()),
        };
        let after = view.before.len();
        column = column.children(parts(
            view.before,
            "before",
            0,
            view.summary.is_some(),
            &read,
            cx,
        ));
        if let Some((_, summary)) = view.summary {
            if !read.folds.summary_hidden {
                column = column.child(kit::secondary_text(summary));
            }
            column = column.children(parts(view.after, "after", after, false, &read, cx));
        }
    }
    let column = kit::scroll::scroll_column_with(
        owner,
        &root.pages.sessions.note.read_scroll,
        column.child(kit::markdown::select::end()),
    );
    // Ctrl+F with the keyboard on the page opens the bar (`kit::find::fallback`).
    kit::v_flex()
        .relative()
        .size_full()
        .on_action(find.on_find())
        .child(find.region())
        .child(kit::FindBar::new("session-read-find", &find).placeholder("Find in note"))
        .child(div().flex_1().min_h_0().child(column))
        .into_any_element()
}

/// What each of Read's documents is drawn with.
struct Read<'a> {
    sections: kit::markdown::ReadSections,
    folds: &'a ReadFolds,
    scroll: gpui::ScrollHandle,
    find: kit::FindHandle,
    /// The part that lands Read's jump, and the jump's landing.
    landing: (usize, kit::markdown::Landing),
}

/// Read's parts from part `first` on (`ReadPlace::part`).
fn parts(
    parts: Vec<ReadPart>,
    place: &str,
    first: usize,
    summary_follows: bool,
    read: &Read<'_>,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    use crate::sessions::page::gpui_facade::EmbedFrom;
    let (scroll, find) = (&read.scroll, &read.find);
    let count = parts.len();
    parts
        .into_iter()
        .enumerate()
        .filter_map(|(at, part)| {
            let folded = &read.folds.parts[first + at];
            let id = format!("session-read-{place}-{at}");
            let link = follow_destination(cx);
            Some(match part {
                // The frame sets the measure (`frame_width`): the words fill it.
                ReadPart::Words { words, lines } => {
                    let mut document =
                        kit::markdown::Markdown::new(ElementId::Name(id.into()), words)
                            .spelling(Default::default())
                            .full_width()
                            .jump_in(scroll)
                            .find(find)
                            .on_note(link);
                    let (hidden, probe) = match folded {
                        PartFold::Hidden(at) => return Some(document.folded(&read.sections, *at)),
                        PartFold::Text(hidden, probe) => (hidden, probe),
                        PartFold::Inset => unreachable!("a text part is never an embed"),
                    };
                    document = document
                        .source_probe(probe)
                        .heading_folds(read.sections.part(
                            hidden.clone(),
                            at + 1 < count || summary_follows,
                            move |at| {
                                lines[lines
                                    .partition_point(|line| line.read <= at)
                                    .saturating_sub(1)]
                                .note
                            },
                        ));
                    if read.landing.0 == first + at {
                        document = document.lands(&read.landing.1);
                    }
                    document.into_any_element()
                }
                ReadPart::Embed {
                    from,
                    file,
                    label,
                    words,
                    ..
                } => {
                    let object = match &from {
                        EmbedFrom::Session(object) | EmbedFrom::Note(object) => *object,
                    };
                    // The reader's state is the embedded note's: its key holds the note's
                    // id, so another note embedded at this place starts as written.
                    let document = kit::markdown::Markdown::new(
                        ElementId::Name(format!("{id}-{object}").into()),
                        words,
                    )
                    // Its links resolve from the embedded note's file.
                    .document(file)
                    .spelling(Default::default())
                    .full_width()
                    .jump_in(scroll)
                    .find(find)
                    .on_note(link);
                    if let PartFold::Hidden(at) = folded {
                        return Some(document.folded(&read.sections, *at));
                    }
                    kit::markdown::embedded(
                        {
                            let link_id = ElementId::Name(format!("{id}-from").into());
                            kit::Link::object(
                                link_id,
                                label,
                                kit::markdown::link_index_of(cx)
                                    .and_then(|index| index.destination_of(object)),
                            )
                        }
                        .small()
                        .wrap()
                        .on_click(kit::clicked(
                            cx,
                            move |root| match &from {
                                EmbedFrom::Session(session) => {
                                    root.app.sessions.gv_open_session(*session);
                                }
                                EmbedFrom::Note(note) => {
                                    root.app.sessions.gv_open_entry(*note);
                                }
                            },
                        )),
                        document,
                    )
                }
                ReadPart::Gone(_, words) => {
                    if matches!(folded, PartFold::Hidden(_)) {
                        return None;
                    }
                    kit::Message::new(kit::Tone::Warning, words)
                        .small()
                        .into_any_element()
                }
            })
        })
        .collect()
}

/// The file changed on disk during an edit: the draft beside the file, until the DM chooses in
/// the banner (`Overwrite with my draft`, `Reload and lose my draft`). The note's grouped
/// comparison (`design::grouped_draft_comparison`, in the note's prose face).
pub(super) fn conflict(
    root: &mut SplatRoot,
    _window: &mut Window,
    _cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let session = root.app.sessions.gv_selected();
    let Some((draft, disk)) = root.app.sessions.gv_conflict_texts() else {
        return div().into_any_element();
    };
    let id = ElementId::Name(SharedString::from(format!(
        "session-conflict-{}",
        session.map_or_else(String::new, |id| id.to_string())
    )));
    div()
        .size_full()
        .child(kit::DraftComparison::new(id, draft, disk))
        .into_any_element()
}
