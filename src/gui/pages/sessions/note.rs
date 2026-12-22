//! The session's note saves a moment after the DM stops and at Ctrl+S. If the file
//! changes on disk, show the draft beside the file (`grouped_draft_comparison`).
use super::NoteView;
use super::with_plan;
use crate::design::memo::{Memo, Revised, Revision};
use crate::gui::{SplatRoot, kit, theme};
use crate::sessions::page::gpui_facade::{EmbedFrom, PreviewContent};
use gpui::{
    AnyElement, App, Context, ElementId, InputHandler as _, InteractiveElement, IntoElement,
    ParentElement, SharedString, Styled, Window, div,
};
use splat_content_ui::note_editor::history::{BodyRevision, Snapshot};
use std::{collections::HashMap, sync::Arc};
use theme::{HAIRLINE_WIDTH, READER_MEASURE, S};
use uuid::Uuid;

#[derive(Default)]
pub(crate) struct State {
    editors: HashMap<(Option<Uuid>, Option<Uuid>, NoteView), kit::NoteHandle>,
    checked_notes: Option<(Option<Uuid>, Revision)>,
    held_missing: Option<Uuid>,
    typed_keys: Option<gpui::Subscription>,
    pub(super) page_visible: bool,
    previews: Memo<Revision, PreviewRows>,
    comparison: kit::comparison::Review,
    template_comparison: kit::comparison::Review,
    page_text: Option<NoteText>,
    #[cfg(test)]
    pub(crate) platform_text: Option<NoteText>,
}

impl State {
    fn retain_editors(&mut self, campaign: Option<Uuid>, sessions: &mut super::Sessions) {
        let session = sessions.gv_selected();
        let revision = (campaign, sessions.gv_notes_revision());
        if self.checked_notes != Some(revision) {
            self.editors.retain(|(owner, id, _), _| {
                *owner != campaign
                    || *id == session
                    || id.is_none_or(|id| sessions.gv_note_of(id).is_some())
            });
            self.checked_notes = Some(revision);
        } else if let Some(previous) = self.held_missing
            && Some(previous) != session
        {
            for view in [NoteView::Page, NoteView::Left, NoteView::Panel] {
                self.editors.remove(&(campaign, Some(previous), view));
            }
        }
        self.held_missing = session.filter(|id| sessions.gv_note_of(*id).is_none());
    }
}

#[derive(Clone)]
pub(crate) struct NoteText(kit::NoteHandle);

impl NoteText {
    fn input(&self, window: &mut Window, cx: &mut App) -> impl gpui::InputHandler {
        if !self.0.focused(window, cx) {
            self.0.focus(window, cx);
        }
        self.0.input_handler(cx)
    }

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
        self.0.paste_from_page(Some(item), window, cx);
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

pub(crate) fn set_page_text(root: &mut SplatRoot, text: Option<NoteText>) {
    root.pages.sessions.note.page_text = text;
    #[cfg(test)]
    {
        root.pages.sessions.note.platform_text = None;
    }
}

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

pub(crate) fn page_text(root: &SplatRoot) -> Option<NoteText> {
    root.pages.sessions.note.page_text.clone()
}

pub(super) fn handle(root: &SplatRoot, view: NoteView) -> Option<kit::NoteHandle> {
    let session = root.app.sessions.gv_selected();
    root.pages
        .sessions
        .note
        .editors
        .get(&(root.app.campaigns.active_id(), session, view))
        .cloned()
}

pub(super) fn page_editor(root: &SplatRoot) -> Option<kit::NoteHandle> {
    handle(root, NoteView::Page)
}

pub(in crate::gui::pages) fn visible_editor(root: &SplatRoot) -> Option<kit::NoteHandle> {
    root.pages
        .sessions
        .note
        .page_visible
        .then(|| page_editor(root))
        .flatten()
}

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
            text.0.paste_from_page(clipboard, window, cx);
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

pub(crate) fn edited(
    root: &mut SplatRoot,
    edit: splat_content_ui::note_editor::history::Edit,
    base: splat_content_ui::note_editor::history::BodyRevision,
    cx: &mut Context<SplatRoot>,
) -> Option<kit::EditAnswer> {
    let applied = root.app.sessions.gv_note_edit(base, edit);
    let now = root.app.sessions.gv_note_snapshot()?;
    cx.notify();
    Some(kit::EditAnswer { applied, now })
}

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
    let this = cx.entity().downgrade();
    root.pages.sessions.note.typed_keys =
        Some(cx.intercept_keystrokes(move |event, window, cx| {
            let _ = this.update(cx, |root, cx| keys(root, &event.keystroke, window, cx));
        }));
}

fn frame_edges() -> gpui::Pixels {
    (S + HAIRLINE_WIDTH) * 2.0
}

pub(super) fn natural_frame_width() -> gpui::Pixels {
    READER_MEASURE + frame_edges()
}

pub(super) fn render(
    root: &mut SplatRoot,
    view: NoteView,
    beside: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let (editor, note) = drawn_editor(root, view, beside, window, cx);
    if view == NoteView::Page {
        root.pages.sessions.note.page_visible = note.is_some();
    }
    editor
}

pub(super) fn panel_editor(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, Option<NoteText>) {
    let (editor, handle) = drawn_editor(root, NoteView::Panel, false, window, cx);
    (editor, handle.map(NoteText))
}

pub(crate) fn document(
    campaigns: &crate::campaigns::Campaigns,
    file: &std::path::Path,
) -> Option<crate::lookup::NoteFile> {
    Some(crate::lookup::NoteFile::session(
        &campaigns.active_campaign()?.path,
        file,
    ))
}

fn drawn_editor(
    root: &mut SplatRoot,
    view: NoteView,
    beside: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, Option<kit::NoteHandle>) {
    let session = root.app.sessions.gv_selected();
    let Some(mut now) = root.app.sessions.gv_note_snapshot() else {
        let name = root
            .app
            .sessions
            .gv_selected_note()
            .map_or_else(|| "the session".to_owned(), crate::sessions::Note::label);
        let fault = kit::Message::new(
            kit::Tone::Error,
            format!("Splat could not open {name}. The file changed or is unreadable."),
        )
        .action(
            kit::Button::secondary("retry-session-note", "Try again").on_click(kit::clicked(
                cx,
                move |root| {
                    let sessions = &mut root.app.sessions;
                    if sessions.gv_selected() == session && !sessions.gv_has_draft() {
                        sessions.refresh();
                        if sessions.gv_selected() == session {
                            sessions.select(session);
                        }
                    }
                },
            )),
        );
        return (fault.into_any_element(), None);
    };
    let state = &mut root.pages.sessions.note;
    let campaign = root.app.campaigns.active_id();
    state.retain_editors(campaign, &mut root.app.sessions);
    let slot = match view {
        NoteView::Page => "page",
        NoteView::Left => "left",
        NoteView::Panel => "panel",
    };
    let in_panel = view == NoteView::Panel;
    let handle = state
        .editors
        .entry((campaign, session, view))
        .or_insert_with(|| {
            match view {
                NoteView::Panel => kit::NoteHandle::part(
                    "",
                    splat_content_ui::note_editor::PartRule::ToTheEnd(
                        crate::sessions::notes_part_start,
                    ),
                    window,
                    cx,
                ),
                NoteView::Page | NoteView::Left => kit::NoteHandle::new("", window, cx),
            }
        })
        .clone();
    let find = handle.search(cx);
    handle.follow(&now, window, cx);
    if view != NoteView::Left && root.app.sessions.gv_wants_focus() {
        handle.focus(window, cx);
        if let Some(line) = root.app.sessions.gv_take_focus() {
            handle.open_line(line, window, cx);
        }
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
    if let Some(caret) = root.app.sessions.gv_take_caret_to_show(&view) {
        handle.jump_to(caret, window, cx);
    }
    let focused = handle.focused(window, cx);
    if focused || in_panel {
        root.app.sessions.gv_note_has_focus(focused);
    }
    let id = ElementId::Name(SharedString::from(format!(
        "session-note-{}-{slot}",
        session.map_or_else(String::new, |id| id.to_string()),
    )));
    let (on_edit, on_step, on_move) = (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
    let typed_here = in_panel && root.focus.is_focused(window);
    let file = session.and_then(|session| {
        let note = root.app.sessions.gv_note_of(session)?;
        Some(std::rc::Rc::<std::path::Path>::from(note.path.as_path()))
    });
    let from = file
        .as_deref()
        .and_then(|file| document(&root.app.campaigns, file));
    if view == NoteView::Page
        && let Some(source) = from.as_ref()
    {
        super::super::world::repair_link(root, source, &handle, window, cx);
    }
    let revision = now.revision;
    let editor = kit::NoteEditor::new(
        id,
        now,
        crate::gui::links::note_links(root, cx, crate::gui::links::Host::Session(session)),
    )
    .handle(&handle)
    .name(match view {
        NoteView::Left => "Left note text",
        NoteView::Page | NoteView::Panel => "Note text",
    })
    .typed_here(typed_here)
    .fill()
    .document(from.clone())
    .on_note_link(follow_link(from, cx))
    .on_edit(move |edit, base, _, cx| {
        on_edit
            .update(cx, |root, cx| edited(root, edit, base, cx))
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
    let editor = editor.search_in(&find, !in_panel);
    let editor = if !in_panel && let Some(items) = previews(root) {
        let targets = Arc::clone(&items.targets);
        editor
            .previews(
                kit::markdown::Previews::new(revision, items.rows.clone())
                    .after_header(items.body_start),
            )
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
    let drawn = host()
        .child(find.region())
        .relative()
        .size_full()
        .flex()
        .flex_col()
        .child(div().flex_1().min_h_0().child(editor))
        .into_any_element();
    (
        if view == NoteView::Left {
            drawn
        } else {
            with_comparison(
                root,
                drawn,
                revision,
                if view == NoteView::Panel {
                    CompareIn::Panel
                } else if beside {
                    CompareIn::Beside
                } else {
                    CompareIn::Page
                },
                cx,
            )
        },
        Some(handle),
    )
}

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

pub(super) fn toggle_note_source(
    root: &mut SplatRoot,
    view: NoteView,
    window: &mut Window,
    cx: &mut App,
) {
    if (view == NoteView::Panel && root.app.sessions.notes_open
        || view == NoteView::Page && root.pages.sessions.note.page_visible)
        && let Some(editor) = handle(root, view)
    {
        root.app.sessions.gv_cancel_note_jump();
        editor.focus(window, cx);
        editor.toggle_source(window, cx);
    }
}

struct PreviewRows {
    body_start: usize,
    rows: Revised<Arc<[kit::markdown::Preview]>>,
    targets: Arc<HashMap<crate::lookup::NoteFile, EmbedFrom>>,
}

fn previews(root: &mut SplatRoot) -> Option<&PreviewRows> {
    let index = root.app.lookup.index();
    let items = with_plan(root, |sessions, _, book, plan| {
        let events = book.shape().of_session(sessions.gv_selected()).len();
        sessions.gv_note_previews(index.as_deref(), plan, sessions.agenda_open(), events)
    })??;
    let kept = &mut root.pages.sessions.note.previews;
    Some(kept.get_or(items.revision(), || {
        use kit::markdown::PreviewContent as Show;
        let mut targets = HashMap::new();
        let mut body_start = 0;
        let rows = items
            .iter()
            .filter_map(|item| {
                Some(kit::markdown::Preview {
                    range: item.range.clone(),
                    content: match &item.content {
                        PreviewContent::Header => {
                            body_start = item.range.end;
                            return None;
                        }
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
            })
            .collect();
        PreviewRows {
            body_start,
            rows: Revised::new(rows),
            targets: Arc::new(targets),
        }
    }))
}

pub(super) fn versions(root: &SplatRoot, beside: bool) -> Option<AnyElement> {
    comparison_view(root, false, beside)
}

fn comparison_view(root: &SplatRoot, template: bool, beside: bool) -> Option<AnyElement> {
    let (seen_at, _, disk) = root.app.sessions.gv_conflict_texts(template)?;
    let state = &root.pages.sessions.note;
    let view = if template {
        &state.template_comparison
    } else {
        &state.comparison
    }
    .shown(seen_at)?;
    let frame = if beside {
        div().size_full()
    } else {
        div().flex_1().min_h_0().max_h(view.max_height)
    };
    Some(
        kit::target(
            frame.child(kit::DraftComparison::new(
                ElementId::Name(format!("session-conflict-{template}-{seen_at}").into()),
                view.draft.clone(),
                disk,
            )),
            if template {
                "Template comparison"
            } else {
                "Session note comparison"
            },
        )
        .into_any_element(),
    )
}

pub(super) enum CompareIn {
    Page,
    Beside,
    Panel,
    Template,
}

impl State {
    fn comparison_mut(&mut self, template: bool) -> &mut kit::comparison::Review {
        if template {
            &mut self.template_comparison
        } else {
            &mut self.comparison
        }
    }
}

pub(super) fn with_comparison(
    root: &mut SplatRoot,
    editor: AnyElement,
    revision: BodyRevision,
    host: CompareIn,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let template = matches!(host, CompareIn::Template);
    let beside = matches!(host, CompareIn::Beside);
    let panel = matches!(host, CompareIn::Panel);
    let comparison = root.pages.sessions.note.comparison_mut(template);
    let Some((seen_at, draft, disk)) = root.app.sessions.gv_conflict_texts(template) else {
        *comparison = Default::default();
        return editor;
    };
    let action = comparison.action(seen_at, revision);
    let shown = action != kit::comparison::Compare::Show;
    let stale = action == kit::comparison::Compare::Refresh;
    let versions = if beside {
        None
    } else {
        comparison_view(root, template, false)
    };
    let toggle =
        action
            .button("session-draft-compare")
            .on_click(cx.listener(move |root, _, _, cx| {
                if root
                    .app
                    .sessions
                    .gv_conflict_texts(template)
                    .is_none_or(|(current, _, _)| current != seen_at)
                {
                    return;
                }
                *root.pages.sessions.note.comparison_mut(template) =
                    action.apply(seen_at, revision, draft.clone(), &disk);
                cx.notify();
            }));
    let tools = kit::button::toolbar(toggle).flex_none().child(kit::label(
        if stale { "Out of date" } else { "Local draft" },
        0,
    ));
    let column = kit::v_flex().size_full().gap(theme::XS);
    let draft = div().flex_1().min_h_0().child(editor);
    if panel {
        column
            .child(draft)
            .children(shown.then(kit::rule))
            .children(versions)
            .child(tools)
    } else {
        column
            .children(versions)
            .children((shown && !beside).then(kit::rule))
            .child(draft)
            .child(tools)
    }
    .into_any_element()
}
