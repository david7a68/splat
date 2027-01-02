//! The Session page, the notes panel beside other pages, and the session banner (state:
//! `src/sessions/`, `src/sessions.rs`, `src/sessions_ui/`, `src/session_records/`).
mod banner;
pub(crate) use banner::render as render_banner;
mod comparison;
pub(crate) mod fight;
mod form;
mod header;
mod list;
pub(crate) mod note;
pub(crate) mod panel;
mod plan;
mod selector;
pub(crate) use plan::{in_notes, other_reward_notes};
pub(crate) mod planner;
mod recordings;
pub(crate) use recordings::{clip_status, preview_dialog as recording_preview};
mod session;
pub(crate) use session::navigate;
mod templates;
pub(crate) use crate::sessions::NoteView;
pub(crate) use note::{edited as note_edited, init, stepped as note_stepped};
#[cfg(test)]
pub(crate) mod tests;

use crate::design::Acts;
use crate::encounter_run::{Run, SavedRunInfo};
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::processing::settings::ProcessingSettings;
use crate::sessions::page::{OldNote, OpenFight, Plan, Sessions};
use crate::timeline::Book;
use gpui::{AnyElement, Context, IntoElement, ParentElement, Pixels, Styled, Window, div, px};
use std::ops::Range;

const LIST_WIDTH: Pixels = px(216.0);
const LIST_MIN: Pixels = px(170.0);
const NO_FOLDER: &str = "The session folder is not available.";
const LIST_MAX: Pixels = px(420.0);
const TWO_COLUMNS_FROM: Pixels = px(640.0);

#[derive(Default)]
pub struct State {
    fight: Option<fight::Pending>,
    pub(crate) planner: planner::State,
    /// The reason the selected note blocked other sessions on the last frame.
    waiting: Option<&'static str>,
    comparison: comparison::State,
    pub(super) note: note::State,
    reading: [gpui::ScrollHandle; 5],
    recording_find: kit::FindHandle,
    recording_preview: Option<gpui::SharedString>,
    found_recording: gpui::ScrollHandle,
    recording_excerpt: [Option<(crate::lookup::NoteFile, kit::markdown::Excerpt)>; 5],
    pub(crate) focus_template: bool,
    /// The World note that `Link a note` of a scene made last. Its result stands here too.
    pub(crate) made_note: Option<uuid::Uuid>,
    pub(super) plan: plan::State,
    pub(super) list_keys: crate::gui::kit::KeyList,
    /// The list opened from the keyboard: its search takes it, with the open session in view.
    list_opens: bool,
    pub(super) template_keys: crate::gui::kit::KeyList,
    old_keys: crate::gui::kit::KeyList,
    old_index: crate::gui::kit::KeptIndex,
    saved_runs: Option<(SavedRunsKey, std::rc::Rc<crate::encounters::SavedRuns>)>,
}

type SavedRunsKey = (crate::design::memo::Revision, Option<SavedRunInfo>);

fn id(words: impl std::fmt::Display) -> gpui::ElementId {
    gpui::ElementId::Name(words.to_string().into())
}

pub(crate) fn poll(root: &mut SplatRoot) {
    // An unrelated refusal or shortcut may have taken the place of the wait.
    fn end_wait<W>(acts: &mut Acts<W>, why: &str) {
        if acts.refusal() == Some(why) {
            acts.take_refusal();
        }
    }
    if root.app.sessions.used_old_notes().is_some() {
        let why = crate::timeline::RemovingSessions::WAIT;
        let app = &mut root.app;
        end_wait(&mut app.sessions.acts, why);
        end_wait(&mut app.timeline.acts, why);
        root.undo
            .notice
            .take_if(|words| *words == crate::gui::keys::nothing_recording(why));
        // A late fight press can report the same wait on the page that sent it.
        let fight = crate::sessions::page::play::fight_refusal(why);
        end_wait(&mut app.sessions.acts, &fight);
        end_wait(&mut app.screen.acts, &fight);
        end_wait(&mut app.encounters.acts, &fight);
        if let Some(run) = app.encounters.run_mut() {
            run.notice.take_if(|words| *words == fight);
        }
    }
    planner::follow_play(root);
    let now = locked(root);
    let previous = std::mem::replace(&mut root.pages.sessions.waiting, now);
    if let Some(why) = previous.filter(|_| now.is_none()) {
        end_wait(&mut root.app.sessions.acts, why);
        end_wait(&mut root.app.screen.acts, why);
    }
}

/// Why no other session can open now.
pub(super) fn locked(root: &SplatRoot) -> Option<&'static str> {
    root.app.sessions.others_wait()
}

/// Why the open session cannot be renamed or deleted now.
fn busy(root: &SplatRoot) -> Option<&'static str> {
    let form = root.app.sessions.gv_form_open();
    locked(root).or(form.then_some("Finish editing the session details first."))
}

/// F2 on the page: the details of the open session, or why they wait.
pub(super) fn rename(root: &mut SplatRoot) -> bool {
    let blocked = busy(root);
    let sessions = &mut root.app.sessions;
    if sessions.gv_templates_shown() || sessions.gv_selected().is_none() {
        return false;
    }
    match blocked {
        Some(why) => sessions.acts.refuse(why),
        None => sessions.gv_edit_details(),
    }
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SessionKey {
    List,
    Panel,
    Events,
    Draft,
    Compare,
    Older,
    Newer,
}

const KEYS: &[kit::KeyRow<SessionKey>] = &[
    kit::KeyRow {
        action: SessionKey::List,
        chords: &[kit::Chord::Ctrl("\\")],
        words: "Show or hide the session list",
    },
    kit::KeyRow::new(
        SessionKey::Panel,
        &[kit::Chord::CtrlShift("\\")],
        "Show or hide the left panel",
    ),
    kit::KeyRow::new(
        SessionKey::Events,
        &[kit::Chord::CtrlShift("e")],
        "Show or hide the events above the note",
    ),
    kit::KeyRow::new(
        SessionKey::Draft,
        &[kit::Chord::CtrlShift("o")],
        "Find a session",
    ),
    kit::KeyRow::new(
        SessionKey::Compare,
        &[kit::Chord::CtrlShift("p")],
        "Find a session to compare",
    ),
    kit::KeyRow::new(
        SessionKey::Older,
        &[kit::Chord::Alt("pageup")],
        "Compare an older session",
    ),
    kit::KeyRow::new(
        SessionKey::Newer,
        &[kit::Chord::Alt("pagedown")],
        "Compare a newer session",
    ),
];

pub(crate) fn bindings(cx: &gpui::App) -> Vec<gpui::KeyBinding> {
    kit::key_table::bindings(
        KEYS,
        |key| match key {
            SessionKey::Panel | SessionKey::List => {
                let list = key == SessionKey::List;
                vec![(Box::new(crate::gui::ToggleSessionPane { list }), None)]
            }
            _ => Vec::new(),
        },
        cx,
    )
}

/// Ctrl+\\ and Ctrl+Shift+\\, also from Templates. The keyboard goes to the search of the list that
/// opens, and from a list that closes to the open form or the note.
pub(crate) fn pane_key(root: &mut SplatRoot, list: bool, window: &Window) {
    root.app.sessions.gv_show_notes();
    let busy = busy(root);
    let sessions = &mut root.app.sessions;
    if !sessions.panel_available() {
        if let Some(why) = busy {
            sessions.acts.refuse(why);
        }
        return;
    }
    let was_open = sessions.list_open();
    match list {
        true => sessions.toggle_list(),
        false => sessions.gv_toggle_panel(),
    }
    let opens = list && !was_open;
    if was_open && list::has_keyboard(window) {
        sessions.gv_focus_words();
    }
    root.pages.sessions.list_opens = opens;
}

pub(super) fn new_item(root: &mut SplatRoot) {
    let sessions = &mut root.app.sessions;
    if sessions.folder_missing() {
        return sessions.acts.refuse(NO_FOLDER);
    }
    // On Templates the header has the key, for its menu.
    if !sessions.gv_templates_shown() && !sessions.gv_form_open() {
        match sessions.others_wait() {
            Some(why) => sessions.acts.refuse(why),
            None => sessions.gv_open_form(),
        }
    }
}

pub(crate) fn key_sections() -> Vec<kit::key_table::Section> {
    vec![
        kit::key_table::Section::new("On the Session page", KEYS),
        kit::key_table::Section::in_mode(
            "On a row of Events",
            "a row of Events has the keyboard",
            kit::key_list::ORDER_KEYS,
        ),
    ]
}

/// Escape leaves Templates for the note.
pub(crate) fn escape(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> bool {
    let sessions = &mut root.app.sessions;
    let leaves = sessions.gv_templates_shown() && !sessions.gv_new_template_open();
    if leaves {
        sessions.gv_show_notes();
        cx.notify();
    }
    leaves
}

fn acts(root: &SplatRoot, id: &'static str, cx: &Context<SplatRoot>) -> Vec<AnyElement> {
    kit::acts(
        id,
        root.app.sessions.acts_here(),
        cx,
        |root| &mut root.app.sessions,
        |sessions| &mut sessions.acts,
    )
}

pub(crate) fn with_plan<R>(
    root: &mut SplatRoot,
    act: impl FnOnce(&mut Sessions, &ProcessingSettings, &mut Book, &Plan<'_>) -> R,
) -> Option<R> {
    let app = &mut root.app;
    let campaign = app.campaigns.active_campaign()?.clone();
    let kept = app.encounters.plan_kept();
    let (fights, groups, fight_of_run) = (&kept.fights, &kept.groups, &kept.fight_of_run);
    let fights_revision = app.encounters.plan_fights_revision();
    let saved_runs_revision = app.encounters.saved_runs_revision();
    let encounters = &app.encounters;
    let key = (
        saved_runs_revision,
        encounters.run().and_then(Run::live_info),
    );
    let find = |_: &_| std::rc::Rc::new(encounters.saved_runs());
    let saved_runs = crate::design::memo::kept(&mut root.pages.sessions.saved_runs, key, find);
    let blocked = encounters.plan_blocked();
    let group_blocked = encounters.plan_group_blocked();
    let arrivals_open = encounters.run_takes_arrivals();
    let run_directory = encounters.run_directory(&campaign);
    let party = app.party.order();
    let sources = app.lookup.index().map(|index| index.loot_sources());
    let plan = Plan {
        party: &party,
        tables: splat_campaign::loot::Tables::of(sources.as_deref()),
        targets: kept.names.clone(),
        fights,
        fight_of_run,
        fights_revision,
        saved_runs,
        saved_runs_revision,
        groups,
        group_blocked,
        initiative_blocked: encounters.initiative_blocked(),
        arrivals_open,
        arrivals_source: encounters.run().map(|run| run.source),
        blocked,
        draft_fight: &|id| encounters.draft_fight(id),
        fight_blocked: &|id, target| encounters.fight_blocked(id, target),
        run_directory,
        open_fight: app.timeline.open_id().and_then(|id| {
            let run = encounters.run()?;
            let has_event = app.timeline.of_run(id).next().is_some();
            let planned = kept.names.run_fight(run.source);
            Some(OpenFight {
                planned: planned.filter(|_| !has_event),
                words: run.state_words(false),
                back: super::run::back_label(run),
            })
        }),
    };
    let (sessions, settings) = (&mut app.sessions, &app.processing);
    Some(act(sessions, settings, &mut app.timeline, &plan))
}

fn choose_draft(root: &mut SplatRoot, id: uuid::Uuid) {
    if locked(root).is_none() && root.app.sessions.gv_note_of(id).is_some() {
        root.app.sessions.open(id);
        // Flushing the previous note can reveal a conflict on this press.
        if let Some(why) = locked(root) {
            root.app.sessions.acts.refuse(why);
        }
    }
}

struct Columns {
    first: Pixels,
    draft: Range<Pixels>,
}

impl Columns {
    fn single(width: Pixels) -> Self {
        Self {
            first: width,
            draft: px(0.)..width,
        }
    }

    fn menu_columns(&self, width: Pixels) -> [Range<Pixels>; 4] {
        let lane = plan::menu_lane();
        let draft = &self.draft;
        let mut after = draft.end + theme::L..width - lane;
        if after.end - after.start < LIST_MIN {
            after.end = after.start;
        }
        [
            px(0.)..self.first.min(draft.start) - lane,
            self.first + theme::S + theme::L..draft.start - theme::L - lane,
            draft.start..draft.end - lane,
            after,
        ]
    }
}

enum Content {
    Folder,
    Templates,
    New,
    Notes,
}

fn content(sessions: &Sessions) -> Content {
    if sessions.folder_missing() {
        Content::Folder
    } else if sessions.gv_templates_shown() {
        Content::Templates
    } else if sessions.gv_form_open() && !sessions.gv_editing_details() {
        Content::New
    } else {
        Content::Notes
    }
}

/// The notebook shares what is left after the rail. Keep this split when the DM
/// shows or hides the left panel, so Lookup and the session title stay put.
pub(crate) fn lookup_width(root: &SplatRoot, room: Pixels) -> Option<Pixels> {
    (root.app.page == crate::Page::Sessions && root.app.sessions.gv_has_draft())
        .then(|| px(crate::design::side_panel_width(f32::from(room))))
}

pub(crate) fn beside_draft(sessions: &Sessions) -> (crate::sessions::page::Panel, bool) {
    let (panel, shown) = sessions.gv_left_panel();
    (
        panel,
        shown
            && matches!(content(sessions), Content::Notes)
            && sessions.gv_selected_note().is_some(),
    )
}

pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    root.pages.sessions.note.page_visible = false;
    root.app.sessions.gv_follow_context();
    root.app.sessions.note_had_focus = false;
    let width = root.page_width(window, cx);
    let sessions = &root.app.sessions;
    let content = content(sessions);
    let folder_missing = matches!(content, Content::Folder);
    if matches!(content, Content::New | Content::Notes) {
        note::opens(root, window, cx);
    }
    let (body, columns) = match content {
        Content::Folder => folder_fault(root, width, window, cx),
        Content::Templates => (templates::render(root, window, cx), Columns::single(width)),
        Content::New | Content::Notes => notes_view(root, width, window, cx),
    };
    let home = if root.app.sessions.gv_templates_shown() {
        root.pages.sessions.template_keys.focus_handle(cx)
    } else {
        root.pages.sessions.list_keys.focus_handle(cx)
    };
    kit::pane_step::home(home, window, cx);
    let live = root.app.sessions.recording();
    kit::results::beside_editor(columns.draft.start, window, cx);
    let header = header::render(root, &columns, width, folder_missing, window, cx);
    let column = if kit::menu::is_open(&selector::MENU.into(), window, cx) {
        px(0.)..columns.first
    } else if live
        || header::menu_open(root, window, cx)
        || kit::menu::is_open(&header::PICKER.into(), window, cx)
    {
        px(0.)..width
    } else {
        columns.draft
    };
    let dialog = recordings::delete_dialog(root, window, cx)
        .or_else(|| form::delete_dialog(root, window, cx));
    let room = div().absolute().top_0().h_full().left(column.start);
    let start = kit::layer::scroll_room_start(kit::note_editor::frame_inset());
    // One place for the results, so that no view of the page leaves one out.
    let mut results = acts(root, "session-acts", cx);
    let made = root.pages.sessions.made_note;
    let files = super::world::file_acts;
    results.extend(files(root, "session-made-note", made, false, cx));
    let body = kit::Pane::new("session-page")
        .fixed()
        .child(body)
        .messages(results);
    kit::v_flex()
        .relative()
        .size_full()
        .child(room.w(column.end - column.start).child(start))
        .child(div().flex_none().child(header))
        .child(div().flex_1().min_h_0().child(body))
        .child(kit::layer::room_end())
        .children(dialog)
        .into_any_element()
}

fn folder_fault(
    root: &mut SplatRoot,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, Columns) {
    let sessions = &root.app.sessions;
    let words = sessions.folder_fault().unwrap_or_else(|| {
        format!(
            "Restore the session folder at “{}”.",
            sessions.saved_folder()
        )
    });
    let mut message = kit::Message::new(kit::Tone::Warning, words);
    // A note lost with its folder needs the same folder back. A note
    // already absent from the list keeps its separate file choices.
    if !sessions.has_unsaved_words() || sessions.gv_selected_note().is_none() {
        message = message.action(edit_folder(root, cx));
    }
    if sessions.gv_form_open() && !sessions.gv_templates_shown() {
        let fields = form::fields(root, cx);
        let measure = kit::FormLayout::new(width).groups_width();
        let warning = div().max_w(measure).child(message);
        let body = kit::v_flex().gap(theme::L).child(warning).child(fields);
        let scroll = kit::scroll_column("session-form", body);
        return (scroll.into_any_element(), Columns::single(width));
    }
    if !sessions.notebook_visible() || !sessions.gv_has_draft() {
        return (message.into_any_element(), Columns::single(width));
    }
    note::opens(root, window, cx);
    session::offline(root, message, width, window, cx)
}

fn edit_folder(root: &SplatRoot, cx: &Context<SplatRoot>) -> kit::Button {
    let locked = root.app.blocked_campaign_edit().is_some();
    let label = if locked {
        "View session folder settings"
    } else {
        "Edit session folder"
    };
    let repair = root.app.sessions.folder_refusal().is_some();
    let edit = kit::Button::primary_when(repair, "session-choose-folder", label);
    edit.on_click(kit::clicked(cx, move |root| {
        root.pages.campaigns.focus_session_folder = !locked;
        root.app.open_campaign(crate::CampaignTab::Link);
    }))
}

/// One line of the old notes: the number, the date, the title and the file. The number and the date
/// have the room of their longest words, and the file has the most of the rest.
fn old_note_line(row: gpui::Div, [number, date, title, file]: [gpui::Div; 4]) -> gpui::Div {
    row.w_full()
        .gap(theme::S)
        .child(number.w(theme::L * 8.).flex_none())
        .child(date.w(theme::L * 5.).flex_none())
        .child(title.flex_1().min_w_0())
        .child(file.flex_1().flex_grow(2.).min_w_0())
}

pub(super) fn new_label(sessions: &Sessions) -> &'static str {
    // Switching pages can leave the form open. Escape parks it in held_new.
    let open = sessions.form.as_ref();
    if sessions.gv_none_yet()
        && (sessions.held_new().is_some()
            || open.is_some_and(|form| form.owner().is_none() && form.changed()))
    {
        "Continue session draft"
    } else if sessions.folder_refusal().is_some() {
        "Check session folder"
    } else {
        "New session"
    }
}

fn first_session(sessions: &Sessions, primary: bool, cx: &Context<SplatRoot>) -> kit::Button {
    let label = new_label(sessions);
    kit::Button::primary_when(primary, "session-empty-new", label)
        .opens_form()
        .hint(kit::new_key::hint(label))
        .on_click(kit::clicked(cx, new_item))
}

/// The folder has notes from before Splat. The button uses the rows the DM saw.
fn old_notes(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) -> AnyElement {
    let old = root.app.sessions.old_notes().clone();
    let (rows, count) = (&old.rows, old.count());
    let total = rows.len();
    let writing = root.app.sessions.using_old_notes();
    let folder = std::path::Path::new(root.app.sessions.saved_folder());
    let folder = crate::sessions::path_name(folder);
    let ids = |rows: &[OldNote]| {
        rows.iter()
            .map(|row| Some(row.file.clone().into()))
            .collect()
    };
    let index = root.pages.sessions.old_index.of(rows, ids);
    let height = theme::Density::Scan.row();
    // The introduction can wrap. Measure the space between the headings and the
    // actions, then give Page Down and the list the same number of whole rows.
    let page = window.use_keyed_state("old-notes-page", cx, move |window, _| {
        (window.viewport_size().height / height) as usize
    });
    let keys = kit::Keys::new(
        total,
        *page.read(cx),
        |root: &mut SplatRoot| &mut root.pages.sessions.old_keys,
        move |_| std::rc::Rc::clone(&index),
        |_, _, _, _| true,
    );
    let visible = std::sync::Arc::clone(rows);
    let draw = move |_: &mut SplatRoot, at: usize, _: &mut Window, _: &mut Context<_>| {
        let row = visible.get(at)?;
        let (c, file) = (theme::colors(), row.file.clone());
        let (number, face, ink) = match (row.number, row.uses) {
            (None, _) => ("World note".to_owned(), theme::Type::Small, c.muted),
            (Some(n), 2) => (format!("{n} · twice"), theme::Type::Body, c.result.warning),
            (Some(n), count) if count > 2 => (
                format!("{n} · {count} files"),
                theme::Type::Body,
                c.result.warning,
            ),
            (Some(n), _) => (n.to_string(), theme::Type::Body, c.text),
        };
        let date = row.date.as_deref().unwrap_or("No date");
        let detail = match row.number {
            None => number.clone(),
            Some(_) if row.title.is_empty() => format!("Session {number} · {date}"),
            Some(_) => format!("Session {number} · {date} · {}", row.title),
        };
        let number = kit::text::one_line(face, ink, number);
        let date = kit::text::one_line(theme::Type::Small, c.muted, date.to_owned());
        let title = kit::text::one_line(theme::Type::Body, c.text, row.title.clone());
        // A long folder leaves the name of the file in view.
        let path = kit::text::path_line(theme::Type::Small, c.muted, file.clone());
        let cells = [number, date, title, path];
        let line = old_note_line(kit::h_flex(), cells);
        Some(
            kit::Row::new(id(format!("old-note:{file}")), file)
                .detail(detail, false)
                .child(line),
        )
    };
    let list = keys.list(
        "old-notes",
        "Notes in the session folder",
        root,
        height,
        draw,
        cx,
    );
    let list = kit::v_flex()
        .relative()
        .flex_1()
        .min_h_0()
        .max_h(kit::KeyList::height_for_rows(height, total))
        .child(kit::on_prepaint(move |bounds, window, cx| {
            let room = bounds.size.height - kit::KeyList::height_for_rows(height, 0);
            let whole = ((room / height).floor() as usize).max(1);
            if *page.read(cx) != whole {
                page.update(cx, |page, _| *page = whole);
                kit::refresh_next_frame(window);
            }
        }))
        .child(list);
    let words = ["Number", "Date", "Title", "File"].map(kit::secondary_text);
    // The cells stand in a row, inside the focus frame and the scroll bar of the list.
    let edge = theme::S + theme::FOCUS_WIDTH;
    let heads = kit::h_flex().pl(edge).pr(edge + theme::SCROLL_BAR_WIDTH);
    let heads = old_note_line(heads, words);

    let new = first_session(&root.app.sessions, count == 0, cx);
    let scope = crate::design::count(
        count,
        "numbered note as a session",
        "numbered notes as sessions",
    );
    let use_them =
        kit::Button::primary("session-use-old", format!("Use {scope}"))
            .on_click(kit::clicked(cx, move |root| {
                root.app.sessions.use_reviewed(old.clone())
            }));
    let acts = match (writing, count) {
        (true, _) => kit::secondary_text(format!("Making {count} sessions…")),
        (_, 0) => kit::button::line([new]),
        _ => kit::button::line([use_them, new]),
    };
    let notes = |n| crate::design::count(n, "note", "notes");
    let (title, then) = match count {
        0 => (
            format!("{} in {folder}, and no session number", notes(total)),
            "Splat can use a note as a session when the name of the file starts with the number: \
             “Session 12 - The Mill” or “12 - The Mill”.",
        ),
        1 => (
            format!("1 note in {folder} is not a session yet"),
            OLD_NOTES,
        ),
        n => (
            format!("{} in {folder} are not sessions yet", notes(n)),
            OLD_NOTES,
        ),
    };
    let detail = crate::Page::Sessions.says(Some(then));
    let intro = kit::empty_state(icons::SESSIONS, title, detail, None::<gpui::Div>);
    kit::v_flex()
        .size_full()
        .gap(theme::XS)
        .child(intro.pb(theme::S))
        .child(heads)
        .child(list)
        .child(
            acts.relative()
                .flex_none()
                .pt(theme::S)
                .min_h(theme::Density::Read.control())
                .child(kit::results::keep_tools_clear()),
        )
        .into_any_element()
}

const OLD_NOTES: &str = "Splat adds the number, the date and the title in this list to each note as \
    properties, and changes no other word. Check the numbers first. A World note stays as it is.";

fn notes_view(
    root: &mut SplatRoot,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, Columns) {
    let sessions = &root.app.sessions;
    let holding = sessions.gv_locked();
    if !sessions.gv_form_open() && !holding && sessions.gv_selected().is_none() {
        let content = if sessions.gv_none_yet() && !sessions.old_notes().rows.is_empty() {
            old_notes(root, window, cx)
        } else if sessions.gv_none_yet() {
            let repair = sessions.folder_refusal().is_some();
            let button = (!repair || sessions.held_new().is_some())
                .then(|| first_session(sessions, !repair, cx));
            let folder = sessions.saved_folder();
            let (title, detail) = match sessions.known_empty() {
                true if sessions.held_new().is_some() => (
                    "No session notes yet",
                    format!("Splat reads them from {folder}. Your first session is still a draft."),
                ),
                true => (
                    "No session notes yet",
                    format!("Splat reads them from {folder}. Start the first one from a template."),
                ),
                false => (
                    "No session notes found",
                    format!(
                        "Splat cannot read everything in {folder}, so your notes can be there."
                    ),
                ),
            };
            super::page_empty(
                crate::Page::Sessions,
                icons::SESSIONS,
                title,
                Some(&detail),
                kit::button::line(button.into_iter().chain([edit_folder(root, cx)])),
            )
            .into_any_element()
        } else {
            list::render(root, false, cx)
        };
        return (content, Columns::single(width));
    }
    if matches!(content(sessions), Content::New) {
        let beside = comparison::available(root) && width >= TWO_COLUMNS_FROM;
        let previous = sessions.gv_selected_note().filter(|_| !beside);
        let previous = previous.map(|note| {
            let mut words = format!("Previously selected · {}", sessions.distinct_label(note));
            if !note.date.is_empty() {
                words.push_str(&format!(" · {}", note.date));
            }
            kit::secondary_text(words).pb(theme::S)
        });
        let form = div().h_full().ml(-theme::S).child(kit::scroll_column(
            "session-form",
            kit::v_flex()
                .pl(theme::S)
                .children(previous)
                .child(form::fields(root, cx)),
        ));
        if !beside {
            return (form.into_any_element(), Columns::single(width));
        }
        let left = session::left_column(width, width);
        let last = comparison::render(root, left.width(width, cx) - theme::S, cx);
        let last = div().size_full().pr(theme::S).child(last);
        let body = kit::flex_row()
            .size_full()
            .gap(theme::L)
            .child(left.render(width, last, window, cx))
            .child(div().flex_1().min_w_0().h_full().child(form));
        return (body.into_any_element(), Columns::single(width));
    }
    comparison::form_closed(root);
    session::render(root, width, window, cx)
}

pub(crate) fn save_key(root: &mut SplatRoot, _: &mut Context<SplatRoot>) {
    let focused = form::owns_save(root);
    let sessions = &mut root.app.sessions;
    if sessions.folder_missing() {
        if sessions.notebook_visible() {
            sessions.gv_save_note();
        }
        return;
    }
    if sessions.gv_templates_shown() {
        if !sessions.gv_new_template_open() {
            sessions.gv_save_template();
        } else if focused {
            templates::create_template(root);
        }
    } else if focused && sessions.gv_form_open() {
        form::submit(root);
    } else if !sessions.gv_form_open() {
        sessions.gv_save_note();
    }
}
