//! The session's note saves a moment after the DM stops and at Ctrl+S. If the file
//! changes on disk, show the draft beside the file (`with_comparison`).
use super::NoteView;
use crate::design::memo::{Memo, Revised, Revision};
use crate::gui::{SplatRoot, icons, kit, theme, theme::TypeFace as _};
use crate::requests::{Ask, SceneLog};
use crate::sessions::page::{EmbedFrom, Panel, PreviewContent, scene_logs};
use gpui::{
    AnyElement, App, Context, ElementId, InteractiveElement, IntoElement, ParentElement,
    SharedString, Styled, Window, div,
};
use splat_content_ui::note_editor::history::Snapshot;
use std::{collections::HashMap, rc::Rc, sync::Arc};
use uuid::Uuid;

/// How the left editor stands to the keyboard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum LeftKeys {
    /// Another editor had it last.
    #[default]
    No,
    /// It was the last editor with the keyboard.
    Last,
    /// It takes the keyboard in the next frame.
    Next,
}

/// Where the keyboard was when the DM left the page of this session.
#[derive(Default)]
pub(crate) enum Was {
    InNote,
    /// In the left editor of the note.
    InLeft,
    /// In a field or a text beside the note, or on a control of the canvas.
    At(kit::pane_step::Origin),
    /// On a button or a row, or nowhere: the first visit, and a new start of Splat.
    #[default]
    Elsewhere,
}

/// A warning about a second edit belongs to exactly one version of the file.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Comparison {
    #[default]
    Hidden,
    Viewing(u64),
    ChangedAgain(u64),
}

impl Comparison {
    pub(super) fn shows(self, file: u64) -> bool {
        matches!(self, Self::Viewing(at) | Self::ChangedAgain(at) if at == file)
    }

    pub(super) fn open(file: u64, previous: Option<u64>) -> Self {
        if previous.is_some_and(|was| was != file) {
            Self::ChangedAgain(file)
        } else {
            Self::Viewing(file)
        }
    }
}

#[derive(Default)]
pub(crate) struct State {
    was: Was,
    /// `Prep` or `End play` opened the page. Until the first edit of the note, Ctrl+Z goes on as on
    /// the page, also when the note has older edits.
    act_first: bool,
    editors: HashMap<(Option<Uuid>, Option<Uuid>, NoteView), kit::NoteHandle>,
    pub(super) template_editor: Memo<Revision, kit::NoteHandle>,
    checked_notes: Option<(Option<Uuid>, Option<Uuid>, Revision)>,
    typed_keys: Option<gpui::Subscription>,
    pub(super) page_visible: bool,
    left_keys: LeftKeys,
    previews: Memo<Revision, PreviewRows>,
    /// The conflicts that show a comparison: the note's and the template's.
    pub(super) compared: [Comparison; 2],
    /// The editor reports the file version it drew to this frame's banner.
    pub(super) comparison_drawn: Option<u64>,
    page_text: Option<PageText>,
    #[cfg(test)]
    pub(crate) platform_text: Option<kit::NoteHandle>,
}

impl State {
    /// The words of the note changed, so Ctrl+Z is for them.
    pub(super) fn letters_first(&mut self) {
        self.act_first = false;
    }

    fn retain_editors(&mut self, campaign: Option<Uuid>, sessions: &mut super::Sessions) {
        let session = sessions.gv_selected();
        let checked = (campaign, session, sessions.gv_notes_revision());
        if self.checked_notes != Some(checked) {
            self.editors.retain(|(owner, id, _), _| {
                *owner != campaign
                    || *id == session
                    || id.is_none_or(|id| sessions.gv_note_of(id).is_some())
            });
            self.checked_notes = Some(checked);
        }
    }
}

struct PageText {
    note: kit::NoteHandle,
    chosen: bool,
}

/// Only a press on empty page space offers the next words to this note.
pub(crate) fn press_page(root: &mut SplatRoot, window: &mut Window, cx: &mut App) -> bool {
    let run = root.app.page == crate::Page::Run;
    let Some(text) = &mut root.pages.sessions.note.page_text else {
        return run;
    };
    text.chosen = !kit::field::composing(window) && !text.note.composing(window, cx);
    text.chosen
}

pub(crate) fn leave_page_text(root: &mut SplatRoot) {
    if let Some(text) = &mut root.pages.sessions.note.page_text {
        text.chosen = false;
    }
}

pub(crate) fn set_page_text(root: &mut SplatRoot, text: Option<kit::NoteHandle>) {
    let current = &mut root.pages.sessions.note.page_text;
    if current.as_ref().map(|text| &text.note) != text.as_ref() {
        *current = text.map(|note| PageText {
            note,
            chosen: false,
        });
    }
    #[cfg(test)]
    {
        root.pages.sessions.note.platform_text = None;
    }
}

pub(crate) fn text_input(
    root: &gpui::WeakEntity<SplatRoot>,
    text: kit::NoteHandle,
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
    window.handle_input(area, text.input_handler(cx), cx);
}

pub(crate) fn page_text(root: &SplatRoot, window: &Window) -> Option<kit::NoteHandle> {
    let text = root.pages.sessions.note.page_text.as_ref()?;
    (text.chosen && root.focus.is_focused(window)).then(|| text.note.clone())
}

pub(crate) fn handle(root: &SplatRoot, view: NoteView) -> Option<kit::NoteHandle> {
    let session = root.app.sessions.gv_selected();
    root.pages
        .sessions
        .note
        .editors
        .get(&(root.app.campaigns.active_id(), session, view))
        .cloned()
}

/// The DM goes on writing at the caret, in the editor that had the keyboard last.
pub(super) fn go_on_writing(root: &mut SplatRoot) {
    let sessions = &mut root.app.sessions;
    let keys = &mut root.pages.sessions.note.left_keys;
    if *keys == LeftKeys::Last
        && sessions.notebook_visible()
        && sessions.gv_left_panel() == (Panel::Editor, true)
    {
        *keys = LeftKeys::Next;
    } else if sessions.note_visible() {
        sessions.gv_focus_words();
    }
}

/// The page of a session opens in this frame: [`opens`] places the keyboard.
pub(crate) fn opens_from(
    root: &mut SplatRoot,
    was: Was,
    by_act: bool,
    window: &Window,
    cx: &mut App,
) {
    let state = &mut root.pages.sessions.note;
    (state.was, state.act_first) = (was, by_act);
    kit::pane_step::opens(window, cx);
}

/// Who gets the keyboard when the page of a session opens, by each way in:
///
/// | It was | No form | A form is open |
/// | --- | --- | --- |
/// | in the note | the note | the note |
/// | in the left editor of the note | that editor | the title in the form |
/// | at a field, or on the canvas | the same control | the same control |
/// | elsewhere, or that control is gone | the note | the title in the form |
///
/// A control that goes away later gives the keyboard to `session-reading`, so that Ctrl+Z takes the
/// act. Call this before the panels draw, because the first home of a frame has the keyboard.
pub(super) fn opens(root: &SplatRoot, window: &Window, cx: &mut Context<SplatRoot>) {
    let sessions = &root.app.sessions;
    let form = sessions.gv_form_open();
    let note = sessions.gv_selected_note().is_some() && sessions.gv_has_draft();
    if !kit::pane_step::opening(window, cx) {
        return;
    }
    let was = &root.pages.sessions.note.was;
    if let Was::At(origin) = was {
        origin.clone().resume(&root.focus, window, cx);
    }
    let left = matches!(was, Was::InLeft) && super::beside_draft(sessions) == (Panel::Editor, true);
    let form = form && !(note && matches!(was, Was::InNote));
    if !(form || note) {
        return;
    }
    let root = cx.entity().downgrade();
    let caret = move |window: &mut Window, cx: &mut App| {
        let note = root.update(cx, |root, cx| {
            if form {
                root.app.sessions.gv_focus_words();
                cx.notify();
                return None;
            }
            let left = left_editor(root).filter(|_| left);
            let note = left.or_else(|| page_editor(root))?;
            Some((note, root.app.sessions.gv_first_line()))
        });
        if let Ok(Some((note, first))) = note {
            note.focus_in_place(first, window, cx);
        }
    };
    kit::pane_step::home_action(caret, window, cx);
}

/// An editor of the note has the keyboard, and Ctrl+Z is still for the act that opened the page.
pub(crate) fn act_first(root: &SplatRoot, window: &Window, cx: &App) -> bool {
    let mut editors = [page_editor(root), left_editor(root)].into_iter().flatten();
    root.pages.sessions.note.act_first && editors.any(|note| note.focused(window, cx))
}

pub(crate) fn page_editor(root: &SplatRoot) -> Option<kit::NoteHandle> {
    handle(root, NoteView::Page)
}

pub(crate) fn left_editor(root: &SplatRoot) -> Option<kit::NoteHandle> {
    handle(root, NoteView::Left)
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
    let Some(text) = page_text(root, window) else {
        return;
    };
    if root.modal_open(window, cx) {
        return;
    }
    let modifiers = keystroke.modifiers;
    let paste = modifiers.secondary(cx) && !modifiers.alt && keystroke.key == "v";
    let words = if paste {
        let clipboard = cx.read_from_clipboard();
        if !modifiers.shift {
            text.paste_from_page(clipboard, window, cx);
            cx.stop_propagation();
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
    text.focus(window, cx);
    let words = splat_content_ui::note_editor::normalise_line_endings(&words);
    gpui::InputHandler::replace_text_in_range(
        &mut text.input_handler(cx),
        None,
        &words,
        window,
        cx,
    );
    cx.stop_propagation();
}

pub(crate) fn edited(
    root: &mut SplatRoot,
    edit: splat_content_ui::note_editor::history::Edit,
    base: splat_content_ui::note_editor::history::BodyRevision,
    cx: &mut Context<SplatRoot>,
) -> Option<kit::EditAnswer> {
    root.pages.sessions.note.letters_first();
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

pub(crate) fn init(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) {
    let this = cx.entity().downgrade();
    root.pages.sessions.note.typed_keys =
        Some(cx.intercept_keystrokes(move |event, window, cx| {
            let _ = this.update(cx, |root, cx| keys(root, &event.keystroke, window, cx));
        }));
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

/// `above`: what stands above the text on one page with it.
pub(super) fn render(
    root: &mut SplatRoot,
    view: NoteView,
    above: Option<gpui::Div>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, Option<kit::NoteHandle>) {
    let session = root.app.sessions.gv_selected();
    let Some(mut now) = root.app.sessions.gv_note_snapshot() else {
        let note = root.app.sessions.gv_selected_note();
        let name = note.map_or_else(
            || "the session".to_owned(),
            |note| root.app.sessions.distinct_label(note),
        );
        let ways = note.map(|note| kit::OpenFile::links("session-note-fault", &note.path));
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
        let fault = ways.into_iter().flatten().fold(fault, kit::Message::action);
        // The buttons are taller than their line, so they need room at the edge of the scroll area.
        let page = kit::v_flex().children(above).child(fault).py(theme::XS);
        let page = kit::scroll_column("session-note-fault", page);
        return (page.into_any_element(), None);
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
        .or_insert_with(|| match view {
            NoteView::Panel => kit::NoteHandle::part(
                splat_note_editor::PartRule::ToTheEnd(crate::sessions::notes_part_start),
                window,
                cx,
            ),
            NoteView::Page | NoteView::Left => kit::NoteHandle::new("", window, cx),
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
    let left = view == NoteView::Left;
    if left && root.pages.sessions.note.left_keys == LeftKeys::Next {
        handle.focus(window, cx);
    }
    if let Some(caret) = root.app.sessions.gv_take_caret_to_show(&view) {
        handle.jump_to(caret, window, cx);
    }
    let focused = handle.focused(window, cx);
    if focused {
        root.pages.sessions.note.left_keys = match left {
            true => LeftKeys::Last,
            false => LeftKeys::No,
        };
    }
    if focused || in_panel {
        root.app.sessions.note_had_focus = focused;
    }
    let id = ElementId::Name(SharedString::from(format!(
        "session-note-{}-{slot}",
        session.map_or_else(String::new, |id| id.to_string()),
    )));
    let (on_edit, on_step, on_move) = (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
    let typed_here = in_panel && page_text(root, window).as_ref() == Some(&handle);
    if typed_here && handle.composing(window, cx) {
        handle.focus(window, cx);
    }
    let typed = handle.clone();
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
    let turn_key = root.app.page == crate::Page::Run && root.app.running_fight().is_some();
    let logs = session.filter(|_| !in_panel);
    let logs = logs.and_then(|session| log_ends(root, session, &id, cx));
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
    .page_takes_ctrl_enter(in_panel && turn_key)
    .fill()
    .document(from.clone())
    .task_end(logs)
    .on_note_link(follow_link(from, cx))
    .on_edit(move |edit, base, window, cx| {
        if typed_here {
            let typed = typed.clone();
            window.defer(cx, move |window, cx| typed.focus(window, cx));
        }
        on_edit
            .update(cx, |root, cx| edited(root, edit, base, cx))
            .ok()
            .flatten()
    })
    .on_move(move |_, cx| {
        let _ = on_move.update(cx, |root, _| root.app.sessions.break_before_words = None);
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
    let editor = editor.search_in(&find);
    let editor = match above {
        Some(above) => editor.above(above),
        None => editor,
    };
    let editor = if !in_panel && let Some(items) = previews(root) {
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
                    Some(EmbedFrom::Session(id)) => root.app.sessions.open(*id),
                    Some(EmbedFrom::Note(id)) => root.app.sessions.asks.push(Ask::Entry(*id)),
                    None => {}
                },
            ))
    } else {
        editor
    };
    let mut note = div();
    if view == NoteView::Page {
        // Reading must not start an edit or give Undo to the text.
        let focus = kit::focus::own_handle(&"session-reading".into(), window, cx);
        kit::pane_step::home(focus.clone(), window, cx);
        let finds = |replace| {
            let (reading, edit) = (focus.clone(), handle.clone());
            move |window: &mut Window, cx: &mut App| match reading.is_focused(window) {
                true => edit.find(replace, window, cx),
                false => cx.propagate(),
            }
        };
        let (find, replace) = (finds(false), finds(true));
        let edit = handle.clone();
        let note_stop = kit::focus::tab_stop(note, &focus, kit::focus::Ring::Edge, window, cx);
        note = note_stop
            .on_action(move |_: &kit::find::Find, window, cx| find(window, cx))
            .on_action(move |_: &kit::find::FindReplace, window, cx| replace(window, cx))
            .on_key_down(move |event, window, cx| {
                if focus.is_focused(window)
                    && !event.keystroke.modifiers.modified()
                    && matches!(event.keystroke.key.as_str(), "enter" | "up" | "down")
                {
                    edit.focus(window, cx);
                    cx.stop_propagation();
                }
            });
    }
    let drawn = note
        .key_context("SessionNote")
        .on_action(find.on_find())
        .on_action(find.on_replace())
        .child(find.region())
        .relative()
        .size_full()
        .flex()
        .flex_col()
        .child(div().flex_1().min_h_0().child(editor))
        .into_any_element();
    let drawn = match view {
        NoteView::Left => drawn,
        _ => with_comparison(root, drawn, false),
    };
    root.pages.sessions.note.page_visible |= view == NoteView::Page;
    (drawn, Some(handle))
}

/// `Add to Log` at the end of each done task that links a World entry. A task that is not done
/// keeps the room for it, so a tick wraps no words again.
fn log_ends(
    root: &mut SplatRoot,
    session: Uuid,
    editor: &ElementId,
    cx: &mut Context<SplatRoot>,
) -> Option<kit::markdown::TaskEnd> {
    let index = root.app.lookup.index()?;
    let session = root.app.sessions.scene_session(session)?;
    let editor = editor.clone();
    let log = Rc::new(kit::on_edit(cx, |root: &mut SplatRoot, log: &SceneLog| {
        root.app.sessions.asks.push(Ask::SceneLog(log.clone()));
    }));
    Some(Rc::new(move |task, window, _| {
        use kit::markdown::AtEnd;
        let mut logs = scene_logs(task.words, &task.links, &session, &index);
        if logs.is_empty() {
            return None;
        }
        let to = logs.iter().map(|(_, log)| log.entry.to_string());
        let to = to.collect::<Vec<_>>().join("-");
        let id = format!("{editor}-log-{}-{}-{to}", task.start, task.words);
        let button = kit::Button::quiet(ElementId::Name(id.clone().into()), "Add to Log")
            .in_line()
            .name(format!("Add to Log: {}", task.words.trim_end()))
            .track(&task.focus);
        let one = logs.len() == 1;
        let button = if one {
            button
        } else {
            button.icon_after(icons::DOWN)
        };
        if !task.done {
            return Some(AtEnd::Room(button.width(window)));
        }
        let press = |to: SceneLog| {
            let log = log.clone();
            move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| log(&to, window, cx)
        };
        if one {
            let button = button.on_click(press(logs.remove(0).1));
            return Some(AtEnd::Control(button.into_any_element()));
        }
        let menu = kit::MenuButton::new(ElementId::Name(format!("{id}-entries").into()), button);
        let menu = logs.into_iter().fold(menu, |menu, (choice, log)| {
            menu.item(kit::MenuItem::keyed(log.name.clone(), choice).on_click(press(log)))
        });
        Some(AtEnd::Control(menu.into_any_element()))
    }))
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
    rows: Revised<Arc<[kit::markdown::Preview]>>,
    targets: Arc<HashMap<crate::lookup::NoteFile, EmbedFrom>>,
}

fn previews(root: &mut SplatRoot) -> Option<&PreviewRows> {
    let index = root.app.lookup.index();
    let items = root.app.sessions.note_previews(index.as_deref())?;
    let kept = &mut root.pages.sessions.note.previews;
    Some(kept.get_or(items.revision(), || {
        use kit::markdown::PreviewContent as Show;
        let mut targets = HashMap::new();
        let rows = items
            .iter()
            .map(|item| kit::markdown::Preview {
                range: item.range.clone(),
                content: match &item.content {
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

pub(super) fn with_comparison(
    root: &mut SplatRoot,
    editor: AnyElement,
    template: bool,
) -> AnyElement {
    let at = usize::from(template);
    let compared = &mut root.pages.sessions.note.compared[at];
    let Some((seen_at, draft, disk)) = root.app.sessions.gv_conflict_texts(template) else {
        *compared = Comparison::Hidden;
        return editor;
    };
    if !compared.shows(seen_at) {
        return editor;
    }
    root.pages.sessions.note.comparison_drawn = Some(seen_at);
    let lines = draft.lines().count().max(disk.lines().count()) + 4;
    let id = format!("session-conflict-{template}-{seen_at}");
    let view = kit::DraftComparison::new(ElementId::Name(id.into()), draft, disk);
    let room = theme::Type::Prose.line_px() * lines as f32;
    let frame = div().flex_1().min_h_0().max_h(room).child(view);
    let name = match template {
        true => "Template comparison",
        false => "Session note comparison",
    };
    kit::v_flex()
        .size_full()
        .gap(theme::XS)
        .child(kit::target(frame, name))
        .child(kit::rule())
        .child(div().flex_1().min_h_0().child(editor))
        .into_any_element()
}
