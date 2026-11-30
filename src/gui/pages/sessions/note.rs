//! The session's note: words to write in an
//! editor that saves a moment after the DM stops (and at Ctrl+S), or the same words to read;
//! and, while the file changed on disk, the draft beside the file (`grouped_draft_comparison`).
//! The editor keeps one GPUI state per session and place (page or panel), so its caret and its
//! typing history are that note's.
use super::with_plan;
use crate::gui::{SplatRoot, kit, theme};
use gpui::{
    AnyElement, App, Context, ElementId, InteractiveElement, IntoElement, ParentElement,
    SharedString, Styled, Window, div,
};
use std::collections::HashMap;
use theme::{HAIRLINE_WIDTH, READER_MEASURE, S, Type, XS, colors};
use uuid::Uuid;

/// The note editors' GPUI state, by session and place (`true`: the Notes panel).
#[derive(Default)]
pub(crate) struct State {
    pub(super) editors: HashMap<(Option<Uuid>, bool), kit::NoteHandle>,
    /// The `/` menu, while it is open (`slash`).
    pub(super) slash: Option<super::slash::Open>,
    /// The `/` menu's keys (`slash::init`).
    slash_keys: Option<gpui::Subscription>,
    /// The `/` menu's place in the focus tree: its search field has the keyboard inside it.
    slash_focus: Option<gpui::FocusHandle>,
    /// The plan column's place in the focus tree: a plan control has the keyboard inside it.
    plan_focus: Option<gpui::FocusHandle>,
    /// The Read view's column: its links are Tab stops that come into its view.
    read_scroll: gpui::ScrollHandle,
}

/// The editor of the open note at this place, if it was drawn.
pub(super) fn handle(root: &SplatRoot, in_panel: bool) -> Option<kit::NoteHandle> {
    let session = root.app.sessions.gv_selected();
    root.pages
        .sessions
        .note
        .editors
        .get(&(session, in_panel))
        .cloned()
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

/// Whether the note's editor at this place has the keyboard and was drawn in the last frame (a
/// focus kept by an editor that is no longer drawn is not the note's).
pub(super) fn has_keyboard(root: &SplatRoot, in_panel: bool, window: &Window, cx: &App) -> bool {
    handle(root, in_panel).is_some_and(|handle| handle.focused(window, cx))
        && root.focus.contains_focused(window, cx)
}

/// The note's keys that are not the `/` menu's (`slash::init`'s interceptor):
/// - a correction key in the note means the DM goes on with the same line, so no new paragraph
///   waits (`gv_new_thought`);
/// - beside the Notes panel, words typed or pasted while no control has the keyboard belong in
///   the note: a stray click leaves the keyboard on nothing while the DM's eyes are on the table.
pub(super) fn keys(
    root: &mut SplatRoot,
    keystroke: &gpui::Keystroke,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    const CORRECTING: [&str; 8] = [
        "backspace",
        "delete",
        "left",
        "right",
        "up",
        "down",
        "home",
        "end",
    ];
    if CORRECTING.contains(&keystroke.key.as_str())
        && (has_keyboard(root, false, window, cx) || has_keyboard(root, true, window, cx))
    {
        root.app.sessions.gv_correcting();
        return;
    }
    let panel_drawn = root.app.sessions.notes_open && root.app.page != crate::Page::Sessions;
    let on_nothing = window
        .focused(cx)
        .is_none_or(|focused| page_keyboard(root).contains(&focused));
    if !panel_drawn || !on_nothing || root.modal_open(cx) {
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
    root.app.sessions.gv_stray_words(&words);
    cx.stop_propagation();
    cx.notify();
}

/// The focus handles that mean no control has the keyboard: the root's, and a page's own, which
/// a page takes from the root so its keys reach it.
fn page_keyboard(root: &SplatRoot) -> Vec<gpui::FocusHandle> {
    let pages = &root.pages;
    std::iter::once(Some(&root.focus))
        .chain([
            pages.timeline.focus.as_ref(),
            pages.run.focus.as_ref(),
            pages.encounters.focus.as_ref(),
            pages.library.focus.as_ref(),
            pages.campaigns.focus.as_ref(),
        ])
        .flatten()
        .cloned()
        .collect()
}

/// Where the note editor last drew the character at byte `at`, in window coordinates.
pub(super) fn bounds_at(
    root: &SplatRoot,
    in_panel: bool,
    at: usize,
    cx: &App,
) -> Option<gpui::Bounds<gpui::Pixels>> {
    handle(root, in_panel)?.bounds_at(at, cx)
}

/// The note editor's words and selection, from one read of its model.
pub(super) fn editor_read(root: &SplatRoot, in_panel: bool, cx: &App) -> Option<kit::NoteRead> {
    Some(handle(root, in_panel)?.read(cx))
}

/// Show the note's new words in its editor now, with the caret at character `at`, and give it
/// the keyboard (a command's link, the menu closed).
pub(super) fn show(
    root: &mut SplatRoot,
    in_panel: bool,
    words: &str,
    at: usize,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if let Some(handle) = handle(root, in_panel) {
        let byte = words
            .char_indices()
            .nth(at)
            .map_or(words.len(), |(byte, _)| byte);
        handle.show_words(words.to_owned(), byte..byte, false, window, cx);
        handle.focus(window, cx);
    }
}

/// Back to the note with the caret at character `at`.
pub(super) fn place_caret(
    root: &mut SplatRoot,
    in_panel: bool,
    at: usize,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let words = root
        .app
        .sessions
        .gv_note_words(in_panel)
        .unwrap_or_default();
    show(root, in_panel, &words, at, window, cx);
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
        editor(root, false, window, cx)
    }
}

/// The note's editor, on the page or in the Notes panel.
pub(super) fn editor(
    root: &mut SplatRoot,
    in_panel: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let session = root.app.sessions.gv_selected();
    // The words' history generation: words that change within it are the note's own write (one
    // Undo step); a reload, a discard or a page write that must end Undo is a new one.
    let load = root.app.sessions.gv_note_load().unwrap_or_default();
    let Some(words) = root.app.sessions.gv_note_words(in_panel) else {
        return kit::Message::new(kit::Tone::Error, "This note could not be opened.")
            .into_any_element();
    };
    // The whole note's words before the panel's part (empty on the page).
    let before_part = if in_panel {
        root.app.sessions.gv_panel_prefix()
    } else {
        String::new()
    };
    // Forget the editors of notes that are gone from the folder.
    let notes: Vec<Uuid> = root.app.sessions.gv_notes().iter().map(|n| n.id).collect();
    let state = &mut root.pages.sessions.note;
    state
        .editors
        .retain(|(id, _), _| id.is_none_or(|id| notes.contains(&id)) || *id == session);
    let handle = state
        .editors
        .entry((session, in_panel))
        .or_insert_with(|| kit::NoteHandle::new("", window, cx))
        .clone();
    // A program write changed the words the editor shows (rewards, a scene, the page's words in
    // the panel, a reload after an outside edit): the editor takes them in now, before the reads
    // below, and keeps the DM's selection against the words around the change. The same write
    // the editor makes when it is drawn.
    handle.follow(words.clone(), load, window, cx);
    // A request for the keyboard: a fresh line under What happened, or words typed elsewhere
    // put in at the caret.
    let mut words = words;
    if root.app.sessions.gv_wants_focus() {
        handle.focus(window, cx);
        if let Some(caret) = root.app.sessions.gv_take_focus(in_panel) {
            if let Some(now) = root.app.sessions.gv_note_words(in_panel) {
                words = now;
            }
            handle.show_words(words.clone(), caret..caret, false, window, cx);
        }
        let read = handle.read(cx);
        let caret = read.caret();
        words = read.words.to_string();
        if let Some((now, moved)) = root.app.sessions.gv_take_words(&words, caret) {
            // Words typed elsewhere go in at the caret. With none, the DM's selection stays as
            // it is (the notes came back after Lookup).
            if now != words || moved != caret {
                if now != words {
                    root.app.sessions.gv_note_edited(in_panel, &now);
                    words = now;
                }
                handle.show_words(words.clone(), moved..moved, false, window, cx);
            }
        }
    }
    // A place the plan wrote to (rewards under `Loot and rewards`) comes into view, focus or
    // not: the editor brings its caret into view.
    if let Some(caret) = root.app.sessions.gv_take_caret_to_show(in_panel) {
        handle.show_words(words.clone(), caret..caret, false, window, cx);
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
        .gv_note_has_focus(in_panel, focused, elsewhere);
    let id = ElementId::Name(SharedString::from(format!(
        "session-note-{}-{in_panel}",
        session.map_or_else(String::new, |id| id.to_string())
    )));
    let editor = kit::NoteEditor::new(id, words)
        .handle(&handle)
        .name("Note text")
        .fill()
        .load(load)
        // The Notes panel shows the note from What happened on: its links resolve against the
        // whole note.
        .before(before_part)
        .on_note_link(follow_link(cx))
        .on_change(cx.listener(move |root, read: &kit::NoteRead, window, cx| {
            let before = root
                .app
                .sessions
                .gv_note_words(in_panel)
                .unwrap_or_default();
            // The words and the caret of one read of the editor's model.
            let (words, caret) = (read.words.as_ref(), read.caret());
            // After a step of the run, the first words typed at the end of a line start a new
            // paragraph.
            if let Some((now, caret)) = root.app.sessions.gv_new_thought(&before, words, caret) {
                root.app.sessions.gv_note_edited(in_panel, &now);
                // The editor is inside its own change event: show the words after it.
                cx.defer_in(window, move |root, window, cx| {
                    if let Some(handle) = self::handle(root, in_panel) {
                        handle.show_words(now, caret..caret, false, window, cx);
                    }
                    cx.notify();
                });
                cx.notify();
                return;
            }
            root.app.sessions.gv_note_edited(in_panel, words);
            super::slash::follow(root, in_panel, &before, read);
            cx.notify();
        }));
    let menu = super::slash::render(root, in_panel, cx);
    div()
        .key_context("SessionNote")
        .relative()
        .size_full()
        // The page's note frame has the DM's width; the Notes panel's is its own (the natural
        // measure in the side panel).
        .max_w(if in_panel {
            natural_frame_width()
        } else {
            frame_width(cx)
        })
        .child(editor)
        .children(menu)
        .into_any_element()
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
        let scroll = root.pages.sessions.note.read_scroll.clone();
        column = column.children(parts(view.before, "before", &scroll, cx));
        if let Some(summary) = view.summary {
            column = column
                .child(kit::text(Type::Small, c.muted, summary))
                .children(parts(view.after, "after", &scroll, cx));
        }
    }
    kit::scroll::scroll_column_with(
        ElementId::Name(SharedString::from(format!(
            "session-reader-{}",
            root.app
                .sessions
                .gv_selected()
                .map_or_else(String::new, |id| id.to_string())
        ))),
        &root.pages.sessions.note.read_scroll,
        column,
    )
    .into_any_element()
}

fn parts(
    parts: Vec<crate::sessions::page::gpui_facade::ReadPart>,
    place: &str,
    scroll: &gpui::ScrollHandle,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    use crate::sessions::page::gpui_facade::ReadPart;
    let c = colors();
    parts
        .into_iter()
        .enumerate()
        .map(|(at, part)| {
            let id = format!("session-read-{place}-{at}");
            let link = follow_link(cx);
            match part {
                // The frame sets the measure (`frame_width`): the words fill it.
                ReadPart::Words(words) => {
                    kit::markdown::Markdown::new(ElementId::Name(id.into()), words)
                        .full_width()
                        .jump_in(scroll)
                        .on_note(link)
                        .into_any_element()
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
                                kit::Link::new(ElementId::Name(format!("{id}-from").into()), label)
                                    .small()
                                    .wrap()
                                    .on_click(cx.listener(move |root, _, _, cx| {
                                        root.app.sessions.gv_open_session(from);
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        kit::markdown::Markdown::new(ElementId::Name(id.into()), words)
                            .full_width()
                            .jump_in(scroll)
                            .on_note(link),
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
