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
use crate::sessions::page::gpui_facade::{ReadPart, ReadPlace};
use gpui::{
    AnyElement, App, Context, ElementId, InputHandler as _, InteractiveElement, IntoElement,
    ParentElement, SharedString, Styled, Window, div,
};
use splat_content_ui::note_editor::history::Snapshot;
use std::collections::HashMap;
use theme::{HAIRLINE_WIDTH, READER_MEASURE, S, Type, XS, colors};
use uuid::Uuid;

/// The note editors' GPUI state, by session and view: the page's and the Notes panel's (a
/// section tile keeps its own editor, `screen::tiles`).
#[derive(Default)]
pub(crate) struct State {
    pub(super) editors: HashMap<(Option<Uuid>, NoteView), kit::NoteHandle>,
    /// The `/` menu, while it is open (`slash`).
    pub(super) slash: super::slash::Menu,
    /// The `/` menu's keys (`slash::init`).
    slash_keys: Option<gpui::Subscription>,
    /// The `/` menu's place in the focus tree: its search field has the keyboard inside it.
    slash_focus: Option<gpui::FocusHandle>,
    /// The plan column's place in the focus tree: a plan control has the keyboard inside it.
    plan_focus: Option<gpui::FocusHandle>,
    /// The Read view's column: its links are Tab stops that come into its view.
    read_scroll: gpui::ScrollHandle,
    /// Read's jump to the line Write's caret was on (`toggle_reading`), and the part of Read's
    /// words it is in: only that part's reader lands it.
    read_jump: kit::markdown::PaneJump<Uuid>,
    read_jump_part: usize,
    /// Each of Read's parts, `before` then `after`: a word part's source byte at a point of its
    /// last layout, for the line at Read's top (`toggle_reading`).
    read_probes: Vec<kit::markdown::SourceProbe>,
    /// The session page drew `Read` or `Write` in the last frame, beside the plan or not
    /// (`session::render`): what Ctrl+E acts on.
    pub(super) read_toggle: Option<bool>,
    /// The find in the page's note, in Write and in Read, and in the Notes panel's (`kit::find`).
    find: kit::FindHandle,
    panel_find: kit::FindHandle,
    /// Where words typed or pasted while the keyboard is with the page go in this frame: the
    /// Notes panel's editor, only while the panel drew an editable note (`panel::render`). The
    /// shell writes it once a frame (`set_page_text`), so it never outlives the editor it names.
    page_text: Option<NoteText>,
    /// The `NoteText` the page area gave GPUI as the window's text input in the last frame:
    /// what the platform sends an input method's composition to (tests).
    #[cfg(test)]
    pub(crate) platform_text: Option<NoteText>,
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
        if let Some(words) = item.text() {
            self.put(&words, window, cx);
        }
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

/// The `/` menu's focus handle, made once.
pub(super) fn menu_focus(root: &mut SplatRoot, cx: &mut App) -> gpui::FocusHandle {
    root.pages
        .sessions
        .note
        .slash_focus
        .get_or_insert_with(|| cx.focus_handle())
        .clone()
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

/// Whether the keyboard is in the `/` menu (its search field), as last drawn.
pub(super) fn menu_has_keyboard(root: &SplatRoot, window: &Window, cx: &App) -> bool {
    root.pages
        .sessions
        .note
        .slash_focus
        .as_ref()
        .is_some_and(|focus| focus.contains_focused(window, cx))
}

/// Whether the note's editor in this view has the keyboard and was drawn in the last frame (a
/// focus kept by an editor that is no longer drawn is not the note's).
pub(super) fn has_keyboard(root: &SplatRoot, view: &NoteView, window: &Window, cx: &App) -> bool {
    // The focused element's key contexts are those of the last frame: a note editor's only
    // while it was drawn.
    handle(root, view).is_some_and(|handle| handle.focused(window, cx))
        && window
            .context_stack()
            .iter()
            .any(|context| context.contains("NoteEditor"))
}

/// The note's keys that are not the `/` menu's (`slash::init`'s interceptor): beside the Notes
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
    if !on_nothing || root.modal_open(cx) {
        return;
    }
    let modifiers = keystroke.modifiers;
    let words = if modifiers.secondary(cx) && !modifiers.alt && keystroke.key == "v" {
        cx.read_from_clipboard().and_then(|item| item.text())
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

/// Where the note editor last drew the character at byte `at` of the whole note, in window
/// coordinates.
pub(super) fn bounds_at(
    root: &SplatRoot,
    view: &NoteView,
    at: usize,
    cx: &App,
) -> Option<gpui::Bounds<gpui::Pixels>> {
    handle(root, view)?.bounds_at(at, cx)
}

/// What the note's editors follow: the draft's snapshot.
fn snapshot(root: &SplatRoot) -> Option<Snapshot> {
    root.app.sessions.gv_note_snapshot()
}

/// The draft's note in its editor now (a command's write), and the keyboard to it.
pub(super) fn show(
    root: &mut SplatRoot,
    view: &NoteView,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if let (Some(handle), Some(now)) = (handle(root, view), snapshot(root)) {
        handle.follow(&now, window, cx);
        handle.focus(window, cx);
    }
}

/// Back to the note with the caret at byte `at` of the whole note.
pub(super) fn place_caret(
    root: &mut SplatRoot,
    view: &NoteView,
    at: usize,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if let (Some(handle), Some(now)) = (handle(root, view), snapshot(root)) {
        handle.follow(&now, window, cx);
        handle.set_caret(at, window, cx);
        handle.focus(window, cx);
    }
}

/// The DM's edit in the note's editor in `view`, in bytes of the whole note, from words of
/// revision `base`: the draft takes it (or refuses it, when it moved on) and answers in the same
/// call; the `/` menu follows it. Every view of the note calls it, so none can leave the menu
/// behind. It never calls the editor's handle (the editor is updating).
pub(crate) fn edited(
    root: &mut SplatRoot,
    view: &NoteView,
    edit: splat_content_ui::note_editor::history::Edit,
    base: splat_content_ui::note_editor::history::BodyRevision,
    cx: &mut Context<SplatRoot>,
) -> Option<kit::EditAnswer> {
    let typed = edit.clone();
    let applied = root.app.sessions.gv_note_edit(base, edit);
    let now = snapshot(root)?;
    // The menu follows what the draft accepted: the DM's typed words, and the caret the edit
    // left, or the one the draft's write states when it carried or changed the edit.
    let caret = applied
        .filter(|applied| applied.revision == now.revision)
        .and_then(|applied| match applied.carried {
            true => now.log.last().and_then(|logged| logged.selection),
            false => typed.after(),
        });
    match caret {
        Some(caret) => {
            super::slash::follow(root, view, typed.typed(), caret.head.get(), &now);
        }
        None => root.pages.sessions.note.slash.close(),
    }
    cx.notify();
    Some(kit::EditAnswer { applied, now })
}

/// Ctrl+Z (`back`) or Ctrl+Y in the note's editor in any view: a step of the note's one typing
/// history. The `/` menu's place is of the words before the step, so a step closes it.
pub(crate) fn stepped(
    root: &mut SplatRoot,
    back: bool,
    cx: &mut Context<SplatRoot>,
) -> Option<Snapshot> {
    if root.app.sessions.gv_note_step(back) {
        root.pages.sessions.note.slash.close();
    }
    cx.notify();
    snapshot(root)
}

pub(super) fn init(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    root.pages.sessions.note.slash_keys = Some(super::slash::init(window, cx));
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
    // Forget the editors of notes that are gone from the folder.
    let notes: Vec<Uuid> = root.app.sessions.gv_notes().iter().map(|n| n.id).collect();
    let state = &mut root.pages.sessions.note;
    state
        .editors
        .retain(|(id, _), _| id.is_none_or(|id| notes.contains(&id)) || *id == session);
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
    let editor = kit::NoteEditor::new(id, now)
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
    let menu = super::slash::render(root, view, cx);
    let find = match frame {
        Frame::Page => root.pages.sessions.note.find.clone(),
        Frame::Panel => root.pages.sessions.note.panel_find.clone(),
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
        .children(menu)
        .into_any_element();
    (drawn, Some(handle))
}

/// A pressed note link, by the note it names (the Reader's typed routing, `on_note`): the one
/// routing for Read and for the editor's drawn blocks and source, so they cannot differ. Every
/// other link keeps the Reader's own (a web link opens the browser).
fn follow_link(cx: &mut Context<SplatRoot>) -> impl Fn(&str, &mut Window, &mut App) + 'static {
    cx.listener(|root, target: &str, _, cx| {
        root.app.sessions.gv_open_link(target);
        cx.notify();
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
    let caret = handle(root, &NoteView::Page)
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
        let place = view
            .zip(caret)
            .and_then(|(view, caret)| view.read_place(caret));
        let note = &mut root.pages.sessions.note;
        match (place, root.app.sessions.gv_selected()) {
            (Some(ReadPlace { part, at }), Some(session)) => {
                note.read_jump_part = part;
                note.read_jump
                    .ask_line(session, None, at, &note.read_scroll);
            }
            // Read opens at its top.
            _ => note
                .read_scroll
                .set_offset(gpui::point(gpui::px(0.), gpui::px(0.))),
        }
    }
}

/// Whether Read's column shows Read's line of the note's byte `at`, from its parts' last layout.
fn read_shows(
    state: &State,
    view: &crate::sessions::page::gpui_facade::ReadView,
    at: usize,
) -> bool {
    let column = state.read_scroll.bounds();
    view.read_place(at)
        .and_then(|place| state.read_probes.get(place.part)?.point(place.at))
        .is_some_and(|point| column.top() <= point.y && point.y < column.bottom())
}

/// The note's byte at the top of Read's column, from its parts' last layout: the line of the
/// first part that reaches below the column's top.
fn read_top(state: &State, view: &crate::sessions::page::gpui_facade::ReadView) -> Option<usize> {
    let column = state.read_scroll.bounds();
    state
        .read_probes
        .iter()
        .enumerate()
        .find_map(|(part, probe)| {
            let (top, bottom) = probe.document_extent()?;
            if bottom <= column.top() {
                return None;
            }
            let y = top.max(column.top()) + gpui::px(1.);
            let at = probe.at(gpui::point(column.left(), y))?;
            view.note_byte(ReadPlace { part, at })
        })
}

/// The note's Read view: its words as prose, `Nothing written yet.` with `Write` when empty.
fn read(root: &mut SplatRoot, beside: bool, cx: &mut Context<SplatRoot>) -> AnyElement {
    let c = colors();
    let index = root.app.lookup.index();
    let Some(view) = with_plan(root, |sessions, _, book, plan| {
        sessions.gv_read(index.as_deref(), plan, beside, book)
    })
    .flatten() else {
        return div().into_any_element();
    };
    let measure = frame_width(cx) - frame_edges();
    let find = root.pages.sessions.note.find.clone();
    let mut column = div().flex().flex_col().gap(S).max_w(measure);
    if !view.written {
        column = column.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(S)
                .child(kit::text(Type::Small, c.muted, "Nothing written yet."))
                .child(
                    kit::Link::new("note-read-write", "Write").on_click(cx.listener(
                        |root, _, _, cx| {
                            root.app.sessions.gv_write();
                            cx.notify();
                        },
                    )),
                ),
        );
    } else {
        let note = &mut root.pages.sessions.note;
        note.read_jump
            .shown(root.app.sessions.gv_selected().as_ref());
        note.read_probes
            .resize_with(view.before.len() + view.after.len(), Default::default);
        let read = Read {
            scroll: note.read_scroll.clone(),
            find: find.clone(),
            probes: note.read_probes.clone(),
            landing: (note.read_jump_part, note.read_jump.landing().clone()),
        };
        let after = view.before.len();
        column = column.children(parts(view.before, "before", 0, &read, cx));
        if let Some(summary) = view.summary {
            column = column
                .child(kit::text(Type::Small, c.muted, summary))
                .children(parts(view.after, "after", after, &read, cx));
        }
    }
    let column = kit::scroll::scroll_column_with(
        ElementId::Name(SharedString::from(format!(
            "session-reader-{}",
            root.app
                .sessions
                .gv_selected()
                .map_or_else(String::new, |id| id.to_string())
        ))),
        &root.pages.sessions.note.read_scroll,
        column,
    );
    // Ctrl+F with the keyboard on the page opens the bar (`kit::find::fallback`).
    div()
        .relative()
        .size_full()
        .flex()
        .flex_col()
        .on_action(find.on_find())
        .child(find.region())
        .child(kit::FindBar::new("session-read-find", &find).placeholder("Find in note"))
        .child(div().flex_1().min_h_0().child(column))
        .into_any_element()
}

/// Where a link in the note's words goes, as its press opens it: a note link by the session's
/// rule (`sessions::note_link_destination`), a bold name by the link index's.
fn session_destination(
    target: &crate::markdown_view::LinkTarget,
    _: Option<uuid::Uuid>,
    cx: &gpui::App,
) -> Option<crate::lookup::card::Destination> {
    let index = kit::markdown::link_index_of(cx)?;
    match target {
        crate::markdown_view::LinkTarget::Note(note) => {
            Some(crate::sessions::note_link_destination(&index, note))
        }
        crate::markdown_view::LinkTarget::Lookup(words) => Some(index.bold_name(words)),
        _ => None,
    }
}

/// What each of Read's documents is drawn with.
struct Read {
    scroll: gpui::ScrollHandle,
    find: kit::FindHandle,
    /// One per part, in Read's order.
    probes: Vec<kit::markdown::SourceProbe>,
    /// The part that lands Read's jump, and the jump's landing.
    landing: (usize, kit::markdown::Landing),
}

/// Read's parts from part `first` on (`ReadPlace::part`).
fn parts(
    parts: Vec<ReadPart>,
    place: &str,
    first: usize,
    read: &Read,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    use crate::sessions::page::gpui_facade::EmbedFrom;
    let c = colors();
    let (scroll, find) = (&read.scroll, &read.find);
    parts
        .into_iter()
        .enumerate()
        .map(|(at, part)| {
            let id = format!("session-read-{place}-{at}");
            let link = follow_link(cx);
            match part {
                // The frame sets the measure (`frame_width`): the words fill it.
                ReadPart::Words { words, .. } => {
                    let mut document =
                        kit::markdown::Markdown::new(ElementId::Name(id.into()), words)
                            .full_width()
                            .jump_in(scroll)
                            .find(find)
                            .on_note(link)
                            .destinations(session_destination);
                    if let Some(probe) = read.probes.get(first + at) {
                        document = document.source_probe(probe);
                    }
                    if read.landing.0 == first + at {
                        document = document.lands(&read.landing.1);
                    }
                    document.into_any_element()
                }
                ReadPart::Embed { from, label, words } => div()
                    .flex()
                    .flex_col()
                    .gap(XS)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(S)
                            .child(kit::text(Type::Small, c.muted, "From"))
                            .child(
                                {
                                    let link_id = ElementId::Name(format!("{id}-from").into());
                                    let object = match &from {
                                        EmbedFrom::Session(object) | EmbedFrom::Note(object) => {
                                            *object
                                        }
                                    };
                                    kit::Link::object(
                                        link_id,
                                        label,
                                        kit::markdown::link_index_of(cx)
                                            .and_then(|index| index.destination_of(object)),
                                    )
                                }
                                .small()
                                .wrap()
                                .on_click(cx.listener(
                                    move |root, _, _, cx| {
                                        match &from {
                                            EmbedFrom::Session(session) => {
                                                root.app.sessions.gv_open_session(*session);
                                            }
                                            EmbedFrom::Note(note) => {
                                                root.app.sessions.gv_open_entry(*note);
                                            }
                                        }
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .child(
                        kit::markdown::Markdown::new(ElementId::Name(id.into()), words)
                            .full_width()
                            .jump_in(scroll)
                            .find(find)
                            .on_note(link)
                            .destinations(session_destination),
                    )
                    .into_any_element(),
                ReadPart::Gone(words) => kit::Message::new(kit::Tone::Warning, words)
                    .small()
                    .into_any_element(),
            }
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
