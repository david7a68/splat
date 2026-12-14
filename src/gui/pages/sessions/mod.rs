//! The Session page, the notes panel beside other pages, and the session banner (state:
//! `src/sessions/`, `src/sessions.rs`, `src/sessions_ui/`, `src/session_records/`).
//!
//! The page's state is `root.app.sessions` (`crate::sessions::page::Sessions`). The view reads
//! it through `Sessions::gv_*` (`src/sessions/gpui_facade.rs`) and acts through its methods; this
//! folder keeps only GPUI state.
mod banner;
pub(crate) use banner::{prepare as prepare_banner, render as render_banner};
mod comparison;
mod footer;
mod form;
pub(crate) use form::editing_field;
mod header;
mod list;
pub(crate) mod note;
mod panel;
mod plan;
mod selector;
pub(crate) use plan::in_notes;
pub(crate) mod planner;
mod recordings;
mod session;
pub(crate) use session::navigate;
mod templates;
pub(crate) use crate::sessions::NoteView;
pub(crate) use note::{edited as note_edited, stepped as note_stepped};
#[cfg(test)]
pub(crate) mod tests;

use crate::encounter_run::SavedRunInfo;
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::processing::settings::ProcessingSettings;
use crate::sessions::page::{Plan, Sessions};
use crate::timeline::Book;
use gpui::{AnyElement, Context, IntoElement, ParentElement, Pixels, Styled, Window, div, px};
use std::ops::Range;

// The DM screen's encounter tile reads the plan as the plan does and acts through its acts.
pub(crate) use plan::act as plan_act;

/// The list's default width and the widths the DM can drag it to (`LIST_WIDTH`, `LIST_WIDTHS`).
const LIST_WIDTH: Pixels = px(216.0);
const LIST_MIN: Pixels = px(170.0);
const SWITCH_BLOCKED: &str = "Other sessions wait until you choose what to keep.";
const LIST_MAX: Pixels = px(420.0);
/// Templates use a separate list and editor above this width.
const TWO_COLUMNS_FROM: Pixels = px(640.0);

/// This area's GPUI-only state, kept in `root.pages.sessions`.
#[derive(Default)]
pub struct State {
    pub(crate) planner: planner::State,
    comparison: comparison::State,
    /// Prepared before the panes draw and consumed by the footer in the same frame.
    banner: Option<crate::sessions::page::gpui_facade::Banner>,
    /// Brief confirmation on the Copy button, only for the words actually copied.
    copied_draft: Option<kit::Copied<splat_content_ui::note_editor::history::BodyRevision>>,
    /// The note editor's last words as the editor sent them, by session, so a change the
    /// program made (a load, an act) replaces the editor's words and the DM's typing never does.
    pub(super) note: note::State,
    copied_folder: Option<kit::Copied<String>>,
    /// Summary, clean, review and raw keep separate places for one open recording.
    reading: [gpui::ScrollHandle; 4],
    /// Focus the template editor or name field once (New template or Keep editing).
    pub(crate) focus_template: bool,
    /// The plan's scroll and what its last frame measured.
    pub(super) plan: plan::State,
    /// The plan's Add menus (Fight, Group) were open last frame: a search takes the keyboard
    /// as its menu opens.
    pub(super) add_menu_open: [bool; 2],
    /// Each Add menu's picker (Fight, Group): its words, scroll and active row, made new as its
    /// menu opens.
    pub(super) add_menu: [Option<plan::AddPicker>; 2],
    /// The session list's scroll, its active row and its keyboard (`list::render`).
    pub(super) list_keys: crate::gui::kit::KeyList,
    /// The templates list's keys (`kit::Keys`).
    pub(super) template_keys: crate::gui::kit::KeyList,
    /// The list's rows by their sessions, for its keys (`list::keys`).
    pub(super) list_index: crate::gui::kit::KeptIndex,
    /// The Add strip’s Fight button takes focus when the DM expands scenes and events.
    pub(super) add_fight_focus: Option<gpui::FocusHandle>,
    /// The campaign's saved runs as the plan reads them, kept while they and the open run's
    /// facts stay the same (`with_plan`).
    saved_runs: Option<(SavedRunsKey, std::rc::Rc<crate::encounters::SavedRuns>)>,
}

/// What the plan's copy of the saved runs follows: the run list's revision, and the open run's
/// facts as the list shows them (its words change with each round).
#[derive(PartialEq)]
struct SavedRunsKey {
    revision: crate::design::memo::Revision,
    open: Option<OpenRunKey>,
}

/// The open run's facts that its row in the saved runs shows.
type OpenRunKey = (
    std::path::PathBuf,
    Option<uuid::Uuid>,
    String,
    String,
    crate::encounter_run::Standing,
    bool,
    Option<u64>,
    Vec<String>,
);

fn open_run_key(run: &SavedRunInfo) -> OpenRunKey {
    (
        run.path.clone(),
        run.id,
        run.encounter.clone(),
        run.label.clone(),
        run.standing,
        run.setup,
        run.saved_at,
        run.unsent.clone(),
    )
}

#[cfg(test)]
thread_local! {
    /// How many times the plan copied the campaign's saved runs (tests).
    pub(super) static SAVED_RUNS_COPIED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Once, when the root is built.
pub(crate) fn init(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) {
    note::init(root, cx);
    form::init(cx);
}

/// What a key of the Session page does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SessionKey {
    List,
    Panel,
    Draft,
    Compare,
    Older,
    Newer,
}

/// The Session page's keys: GPUI binds each row to its action (`bindings`).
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

/// GPUI's bindings of the page's keys (`gui::keys::bind`). The action acts only on this page
/// (`SplatRoot::toggle_session_list`).
pub(crate) fn bindings(cx: &gpui::App) -> Vec<gpui::KeyBinding> {
    kit::key_table::bindings(
        KEYS,
        |key| match key {
            // Local to the notebook, including its editor.
            SessionKey::Draft | SessionKey::Compare | SessionKey::Older | SessionKey::Newer => {
                Vec::new()
            }
            SessionKey::Panel => vec![(
                Box::new(crate::gui::ToggleSessionPanel) as Box<dyn gpui::Action>,
                None,
            )],
            SessionKey::List => vec![(
                Box::new(crate::gui::ToggleSessionList) as Box<dyn gpui::Action>,
                None,
            )],
        },
        cx,
    )
}

/// The header and the first session use the same forms.
pub(super) fn new_item(root: &mut SplatRoot) {
    let sessions = &mut root.app.sessions;
    if sessions.folder_missing() {
        return;
    }
    if sessions.gv_templates_shown() {
        if !sessions.gv_new_template_open() {
            sessions.gv_new_template();
            root.pages.sessions.focus_template = true;
        }
    } else if !sessions.gv_locked() && (!sessions.gv_form_open() || sessions.gv_date_only()) {
        sessions.leave_form();
        sessions.gv_open_form();
    }
}

/// The page's keys as the Keys panel shows them.
pub(crate) fn key_sections() -> Vec<kit::key_table::Section> {
    vec![
        kit::key_table::Section::new("On the Session page", KEYS),
        kit::key_table::Section::in_mode(
            "On a row of the plan",
            "a row of the plan has the keyboard",
            kit::key_list::ORDER_KEYS,
        ),
    ]
}

/// Once per frame, before anything draws.
pub(crate) fn poll(root: &mut SplatRoot) {
    planner::follow_play(root);
}

/// Run `act` with the page's state and what the rest of the app tells it about fights
/// (`sessions::page::Plan`). `None` without a campaign. A frame calls it from each part that
/// reads the plan, so the inputs are cheap to make: the saved runs are copied only when their
/// list or the open run changes.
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
    let live = encounters
        .run()
        .and_then(crate::encounter_run::Run::live_info);
    let key = SavedRunsKey {
        revision: saved_runs_revision,
        open: live.as_ref().map(open_run_key),
    };
    let kept_runs = &mut root.pages.sessions.saved_runs;
    let saved_runs = match kept_runs {
        Some((was, runs)) if *was == key => runs.clone(),
        _ => {
            #[cfg(test)]
            SAVED_RUNS_COPIED.with(|copied| copied.set(copied.get() + 1));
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
    let open_state = live
        .map(|run| crate::encounters::run_state_word(&run, false))
        .unwrap_or_default();
    // The group editor in the plan is the Encounters page area's view; the GPUI plan draws its
    // own place for it (`plan::group_editor`), so this one draws nothing.
    let group_discard: &crate::sessions::page::GroupDiscardLine<'_> =
        &|frame| encounters.group_discard_line(frame);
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
        group_discard,
        arrivals_open,
        arrivals_source: encounters.run().and_then(crate::encounter_run::Run::source),
        blocked,
        run_directory,
        open_run: app.run_fact.as_ref().map(|fact| fact.id),
        open_state,
        open_encounter: app.run_fact.as_ref().and_then(|fact| {
            let source = encounters.run().and_then(crate::encounter_run::Run::source);
            kept.names
                .run_fight(source, &fact.name)
                .map(|at| fights[at].id)
        }),
    };
    Some(act(
        &mut app.sessions,
        &app.processing,
        &mut app.timeline,
        &plan,
    ))
}

/// A row and the title picker switch drafts without changing the left panel.
fn choose_draft(root: &mut SplatRoot, id: uuid::Uuid) {
    if !root.app.sessions.gv_locked() && root.app.sessions.gv_note_of(id).is_some() {
        root.app.sessions.gv_choose(id);
    }
}

/// The heading and its menus use the same columns, even as a picker opens.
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

    /// Reserve the clock's line before recording starts, including when
    /// the DM drags a single draft narrower than its usual reading width.
    fn header_width(&self, page: Pixels) -> Pixels {
        if self.draft.start > px(0.) || self.draft.end < theme::PANEL_MIN_WIDTH * 2. {
            self.draft.end
        } else {
            page
        }
    }

    fn menu_columns(&self, width: Pixels) -> [Range<Pixels>; 4] {
        let lane = plan::menu_lane();
        let draft = &self.draft;
        // A sliver left beside a resized editor cannot hold a list of choices.
        let mut after = draft.end + note::splitter_gutter() + theme::L..width - lane;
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

/// The page.
pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    root.pages.sessions.note.page_visible = false;
    root.app.sessions.gv_follow_context();
    // The page can show two views of the same note.
    root.app.sessions.gv_note_has_focus(false);
    let width = root.page_width(window, cx);
    let sessions = &root.app.sessions;
    let folder_missing = sessions.folder_missing();
    let templates = sessions.gv_templates_shown();
    let inset = if !folder_missing && !templates && sessions.gv_selected().is_some() {
        session::inset(root, width, window, cx)
    } else {
        px(0.)
    };
    let width = width - inset;
    let (body, columns) = if folder_missing {
        (folder_fault(root, cx), Columns::single(width))
    } else if templates {
        (templates::render(root, window, cx), Columns::single(width))
    } else {
        notes_view(root, width, window, cx)
    };
    // Keep the live clock and Stop in the page header, independent of the
    // panel below. The line break always comes from the same draft width.
    let page = width - inset;
    let wrap = columns.header_width(page);
    let live = root.app.sessions.recording();
    // With no left panel, Record starts at the draft's left edge on its
    // own line. The title can use the full page even above a narrow draft.
    let right = if !live && columns.draft.start > px(0.) {
        width - wrap
    } else {
        inset
    };
    let header = header::render(root, wrap, &columns, page, folder_missing, window, cx);
    let column = if kit::menu::is_open(&header::PICKER.into(), window, cx)
        || kit::menu::is_open(&selector::MENU.into(), window, cx)
    {
        px(0.)..columns.first
    } else if live {
        px(0.)..page
    } else {
        columns.draft
    };
    let dialog = recordings::delete_dialog(root, window, cx)
        .or_else(|| form::delete_dialog(root, window, cx));
    // The page and notebook headers sit above the columns. Their menus may
    // use the full page height, but only the width of the column below.
    kit::v_flex()
        .relative()
        .size_full()
        .child(
            div()
                .absolute()
                .top_0()
                .h_full()
                .left(inset + column.start)
                .w(column.end - column.start)
                .child(kit::layer::scroll_room_start(
                    kit::note_editor::frame_inset(),
                )),
        )
        .child(kit::v_flex().flex_none().pl(inset).pr(right).child(header))
        .child(div().pl(inset).flex_1().min_h_0().child(body))
        .child(kit::layer::room_end())
        .children(dialog)
        .into_any_element()
}

/// The session folder cannot be used: the page says why, with `Edit session folder`.
fn folder_fault(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let words = root.app.sessions.gv_folder_fault();
    kit::v_flex()
        .items_start()
        .max_w(theme::READER_MEASURE)
        .child(kit::Message::new(kit::Tone::Warning, words).action(
            kit::Button::secondary("session-choose-folder", "Edit session folder").on_click(
                kit::clicked(cx, |root| {
                    root.pages.campaigns.focus_session_folder = true;
                    root.app.sessions.wants_campaign_link = true;
                }),
            ),
        ))
        .into_any_element()
}

/// Without a draft, show the empty state, the form or the list on its own.
fn notes_view(
    root: &mut SplatRoot,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, Columns) {
    let sessions = &root.app.sessions;
    let holding = sessions.gv_locked();
    if !sessions.gv_form_open()
        && !holding
        && (sessions.gv_notes().is_empty() || sessions.gv_selected().is_none())
    {
        let content = if sessions.gv_notes().is_empty() {
            let button = kit::Button::primary("session-empty-new", "New session")
                .opens_form()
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
            list::render(root, width, cx)
        };
        // Deleting the last note or the last search match keeps Undo in view.
        // Ctrl+Z on the empty page (its New session, or an Undo) presses the newest Undo.
        let scope = kit::UndoScope::new("session-empty");
        let lines = root.app.sessions.gv_deleted_footer();
        let footer = footer::lines(
            "session-empty-footer",
            &scope,
            lines,
            std::rc::Rc::new(|root, press, _, _| root.app.sessions.gv_deleted_press(press)),
            cx,
        );
        let pane = kit::Pane::form("session-empty", &scope)
            .fixed()
            .child(div().flex_1().min_h_0().child(content))
            .messages(footer);
        return (pane.into_any_element(), Columns::single(width));
    }
    if sessions.gv_form_open() && !sessions.gv_editing_details() {
        let has_notes = !sessions.gv_notes().is_empty();
        let previous = sessions.gv_selected_note().map(|note| {
            kit::secondary_text(format!("{} · {}", note.label(), note.date)).pb(theme::S)
        });
        // Include the quiet Cancel button's hanging target in the scroll area.
        let form = div().h_full().ml(-theme::S).child(kit::scroll_column(
            "session-form",
            kit::v_flex()
                .pl(theme::S)
                .children(previous)
                .child(form::fields(root, cx)),
        ));
        if !has_notes || width < TWO_COLUMNS_FROM {
            return (form.into_any_element(), Columns::single(width));
        }
        let left = session::left_column(width, width);
        let list = list::render(root, left.width(width, cx) - theme::S, cx);
        let body = kit::flex_row()
            .size_full()
            .gap(theme::L)
            .child(left.render(
                width,
                div().size_full().pr(theme::S).child(list),
                window,
                cx,
            ))
            .child(div().flex_1().min_w_0().h_full().child(form));
        return (body.into_any_element(), Columns::single(width));
    }
    session::render(root, width, window, cx)
}

/// Only the focused form may create. Use the same validation as its primary button.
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
        } else if focused && sessions.gv_new_template_name().is_some() {
            templates::create_template(root);
        }
    } else if focused && sessions.gv_form_open() {
        sessions.gv_form_create();
    } else if !sessions.gv_form_open() || group_focused {
        if sessions.gv_editing_group_here(root.app.encounters.group_open_in_plan()) {
            super::encounters::save_key(root, cx);
        } else {
            sessions.gv_save_note();
        }
    }
}

/// An act of the session plan from outside its rows: an open journey's checks block, which the
/// Timeline's view draws for the plan (`timeline::checks::Host::Plan`).
pub(crate) fn travel_act(root: &mut SplatRoot, act: crate::sessions::page::gpui_facade::PlanAct) {
    plan::act(root, act);
}

/// The note in the side panel beside another page (`Sessions::notes_panel`), with the
/// `NoteText` of the note it drew when it drew an editable note (`note::set_page_text`).
pub(crate) fn render_notes_panel(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, Option<note::NoteText>) {
    panel::render(root, window, cx)
}
