//! The Session page, the notes panel beside other pages, and the session banner (state:
//! `src/sessions/`, `src/sessions.rs`, `src/sessions_ui/`, `src/session_records/`).
mod banner;
pub(crate) use banner::render as render_banner;
mod comparison;
mod form;
mod header;
mod list;
pub(crate) mod note;
pub(crate) mod panel;
mod plan;
mod selector;
pub(crate) use plan::in_notes;
pub(crate) mod planner;
mod recordings;
pub(crate) use recordings::{clip_status, preview_dialog as recording_preview};
mod session;
pub(crate) use session::navigate;
mod templates;
pub(crate) use crate::sessions::NoteView;
pub(crate) use note::{edited as note_edited, stepped as note_stepped};
#[cfg(test)]
pub(crate) mod tests;

use crate::encounter_run::{Run, SavedRunInfo};
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::processing::settings::ProcessingSettings;
use crate::sessions::page::{OpenFight, Plan, Sessions};
use crate::timeline::Book;
use gpui::{AnyElement, Context, IntoElement, ParentElement, Pixels, Styled, Window, div, px};
use std::ops::Range;

const LIST_WIDTH: Pixels = px(216.0);
const LIST_MIN: Pixels = px(170.0);
const NO_FOLDER: &str = "The session folder is not available.";
const SWITCH_BLOCKED: &str = "Other sessions wait until you choose what to keep.";
const LIST_MAX: Pixels = px(420.0);
const TWO_COLUMNS_FROM: Pixels = px(640.0);

#[derive(Default)]
pub struct State {
    pub(crate) planner: planner::State,
    comparison: comparison::State,
    pub(super) note: note::State,
    reading: [gpui::ScrollHandle; 5],
    recording_find: kit::FindHandle,
    recording_preview: Option<gpui::SharedString>,
    found_recording: gpui::ScrollHandle,
    recording_excerpt: [Option<(crate::lookup::NoteFile, kit::markdown::Excerpt)>; 5],
    pub(crate) focus_template: bool,
    pub(super) plan: plan::State,
    pub(super) list_keys: crate::gui::kit::KeyList,
    /// The list opened from the keyboard: its search takes it, with the open session in view.
    list_opens: bool,
    pub(super) template_keys: crate::gui::kit::KeyList,
    pub(super) list_index: crate::gui::kit::KeptIndex,
    form_origin: kit::pane_step::Detour<Option<uuid::Uuid>>,
    scene_origin: kit::pane_step::Detour<Option<uuid::Uuid>>,
    template_origin: kit::pane_step::Detour<Option<uuid::Uuid>>,
    saved_runs: Option<(SavedRunsKey, std::rc::Rc<crate::encounters::SavedRuns>)>,
}

type SavedRunsKey = (crate::design::memo::Revision, Option<SavedRunInfo>);

fn id(words: impl std::fmt::Display) -> gpui::ElementId {
    gpui::ElementId::Name(words.to_string().into())
}

/// Why no other session can open now.
fn locked(root: &SplatRoot) -> Option<&'static str> {
    root.app.sessions.gv_locked().then_some(SWITCH_BLOCKED)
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

pub(crate) fn init(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) {
    note::init(root, cx);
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
    if sessions.gv_templates_shown() {
        if !sessions.gv_new_template_open() {
            sessions.gv_new_template();
            root.pages.sessions.focus_template = true;
        }
    } else if !sessions.gv_locked() && !sessions.gv_form_open() {
        sessions.gv_open_form();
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

pub(crate) fn poll(root: &mut SplatRoot) {
    planner::follow_play(root);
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
    let kept_runs = &mut root.pages.sessions.saved_runs;
    let saved_runs = match kept_runs {
        Some((was, runs)) if *was == key => runs.clone(),
        _ => {
            let runs = std::rc::Rc::new(encounters.saved_runs());
            *kept_runs = Some((key, runs.clone()));
            runs
        }
    };
    let blocked = encounters.plan_blocked();
    let group_blocked = encounters.plan_group_blocked();
    let group_open = encounters.group_open_in_plan();
    let arrivals_open = encounters.run_takes_arrivals();
    let run_directory = encounters.run_directory(&campaign);
    let party = app.party.order();
    let sources = app.lookup.index().map(|index| index.loot_sources());
    let plan = Plan {
        party: &party,
        tables: sources.as_ref().map_or(&[], |sources| &sources.tables),
        targets: kept.names.clone(),
        fights,
        fight_of_run,
        fights_revision,
        saved_runs: &saved_runs,
        saved_runs_revision,
        groups,
        group_blocked,
        group_open,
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
    root.pages.sessions.form_origin.show(
        root.app.sessions.gv_selected(),
        root.app.sessions.gv_form_open(),
        &root.focus,
        window,
        cx,
    );
    root.pages.sessions.scene_origin.show(
        root.app.sessions.gv_selected(),
        root.app.sessions.scene_field().is_some(),
        &root.focus,
        window,
        cx,
    );
    root.pages.sessions.template_origin.show(
        root.app.campaigns.active_id(),
        root.app.sessions.gv_new_template_open(),
        &root.focus,
        window,
        cx,
    );
    root.app.sessions.note_had_focus = false;
    let width = root.page_width(window, cx);
    let sessions = &root.app.sessions;
    let content = content(sessions);
    let folder_missing = matches!(content, Content::Folder);
    let (body, columns) = match content {
        Content::Folder => (folder_fault(root, cx), Columns::single(width)),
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
    let results = acts(root, "session-acts", cx);
    let sessions = &root.app.sessions;
    let held = sessions
        .held_new()
        .filter(|_| {
            !sessions.gv_form_open()
                && !sessions.gv_templates_shown()
                && !folder_missing
                && !sessions.gv_locked()
        })
        .map(|form| {
            kit::pane_step::held_form(
                "session-held",
                "session",
                &form.title,
                kit::clicked(cx, new_item),
            )
        });
    let body = kit::Pane::form("session-page")
        .fixed()
        .child(body)
        .messages(results);
    kit::v_flex()
        .relative()
        .size_full()
        .child(room.w(column.end - column.start).child(start))
        .child(div().flex_none().child(header))
        .children(held)
        .child(div().flex_1().min_h_0().child(body))
        .child(kit::layer::room_end())
        .children(dialog)
        .into_any_element()
}

fn folder_fault(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let words = root.app.sessions.folder_problem();
    let words = words.unwrap_or_else(|| NO_FOLDER.to_owned());
    let edit = kit::Button::secondary("session-choose-folder", "Edit session folder");
    let edit = edit.on_click(kit::clicked(cx, |root| {
        root.pages.campaigns.focus_session_folder = true;
        root.app.open_campaign(crate::CampaignTab::Link);
    }));
    let message = kit::Message::new(kit::Tone::Warning, words).action(edit);
    let column = kit::v_flex().items_start().max_w(theme::READER_MEASURE);
    column.child(message).into_any_element()
}

fn notes_view(
    root: &mut SplatRoot,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, Columns) {
    let sessions = &root.app.sessions;
    let holding = sessions.gv_locked();
    if !sessions.gv_form_open() && !holding && sessions.gv_selected().is_none() {
        let content = if sessions.gv_none_yet() {
            let button = kit::Button::primary("session-empty-new", "New session")
                .opens_form()
                .hint(kit::new_key::hint("New session"))
                .on_click(kit::clicked(cx, new_item));
            super::page_empty(
                crate::Page::Sessions,
                icons::SESSIONS,
                "No session notes yet",
                Some("Start the first one from a template."),
                button,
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
            let words = format!("Previously selected · {} · {}", note.label(), note.date);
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
        let last = comparison::render(root, cx);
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

pub(crate) fn save_key(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) {
    let focused = form::owns_save(root);
    let group_focused = super::encounters::group_owns_save(root);
    let sessions = &mut root.app.sessions;
    if sessions.folder_missing() {
        return;
    }
    if sessions.gv_templates_shown() {
        if !sessions.gv_new_template_open() {
            sessions.gv_save_template();
        } else if focused {
            templates::create_template(root);
        }
    } else if focused && sessions.gv_form_open() {
        sessions.gv_form_create(&root.app.timeline);
    } else if !sessions.gv_form_open() || group_focused {
        if sessions.gv_editing_group_here(root.app.encounters.group_open_in_plan()) {
            super::encounters::save_key(root, cx);
        } else {
            sessions.gv_save_note();
        }
    }
}
