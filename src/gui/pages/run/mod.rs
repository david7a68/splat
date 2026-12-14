//! The live run: the Run page and the run strip on other pages (state: `src/encounter_run.rs`,
//! `src/encounter_run/`, `src/combat_sync.rs`, `src/rolls.rs`, `src/roll_table.rs`).
//!
//! The run's state is `encounter_run::Run` in `root.app.encounters`; this view reads it and calls
//! its methods. Each phase has its own body: `setup` (Setup), `live`
//! (Running) and `ended` (Ended), with the run's own panel (`panel`) beside them. The keys are in
//! `keys`; the footer's second steps and the close dialog are in `footer`.
//!
//! Each frame: `poll` takes the requests the last frame's acts left (`Splat::run_page_end`),
//! saves the run (`Run::autosave`) and gives the page the keyboard when nothing has it; `render`
//! tells the run the app's facts (`Splat::run_page_begin`) and draws the phase.
#[cfg(test)]
mod captures;
mod dock;
mod ended;
pub(crate) use ended::reward_row;
mod footer;
mod header;
mod keys;
mod live;
mod measure;
mod panel;
mod roster;
mod setup;
mod stat_block;
mod strip;
#[cfg(test)]
pub(crate) mod test_open;
#[cfg(test)]
pub(crate) mod tests;

use crate::encounter_run::{Command, Phase, Run, view};
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::{Page, design};
use gpui::{
    AnyElement, App, ClickEvent, Context, InteractiveElement, IntoElement, ParentElement, Pixels,
    Styled, Window, div, prelude::*, px,
};

pub(crate) use keys::{KeySource, key_listener};
pub(crate) use strip::turn_reminder;
pub(crate) use strip::{render_strip, strip_height};

/// All conflict links reveal the choices at the start of the right character's card.
pub(crate) fn review_conflict(root: &mut SplatRoot, key: Option<&str>) {
    if let Some(run) = root.app.encounters.run_mut()
        && let Some(index) = run.review_conflict(key)
    {
        let id = panel::body_id(run, run.page.panel, index);
        root.pages
            .run
            .panel_scroll(&id)
            .set_offset(Default::default());
    }
}

/// The strip, setup and live header all open the same sheet at its first problem.
fn review_error(root: &mut SplatRoot) {
    if let Some(run) = root.app.encounters.run_mut()
        && let Some(index) = run.review_error()
    {
        let id = panel::body_id(run, run.page.panel, index);
        root.pages
            .run
            .panel_scroll(&id)
            .set_offset(Default::default());
    }
}

impl State {
    /// The scroll of the side panel body `id` (made once).
    pub(super) fn panel_scroll(&self, id: &str) -> gpui::ScrollHandle {
        self.panel_scrolls
            .borrow_mut()
            .entry(id.to_owned())
            .or_default()
            .clone()
    }

    /// Arrivals' list of `count` items, laid out again when the offer's rows changed (`serial`).
    pub(super) fn arrivals_list(&self, serial: u64, count: usize) -> gpui::ListState {
        let mut kept = self.arrivals.borrow_mut();
        match kept.as_mut() {
            Some((at, state)) if *at == serial && state.item_count() == count => state.clone(),
            Some((at, state)) => {
                let old = state.item_count();
                state.splice(0..old, count);
                *at = serial;
                state.clone()
            }
            None => {
                let state = gpui::ListState::new(count, gpui::ListAlignment::Top, px(400.0));
                *kept = Some((serial, state.clone()));
                state
            }
        }
    }
}

/// Copy feedback belongs to the version of the fight that reached the clipboard.
/// A dice roll can add a Log entry without changing the fight's revision.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CopyOf {
    Log(usize),
    Loot,
}

impl State {
    fn copy_button(&self, run: &Run, what: CopyOf, cx: &mut Context<SplatRoot>) -> kit::Button {
        let (id, label) = match what {
            CopyOf::Log(_) => ("run-log-copy", "Copy log"),
            CopyOf::Loot => ("run-loot-copy", "Copy loot"),
        };
        let owner = (run.id(), **run.revision(), what);
        let copied = self.copied.as_ref().and_then(kit::Copied::owner) == Some(&owner);
        kit::Button::quiet(id, if copied { "Copied" } else { label })
            .name(label)
            .reserve_label(label)
            .icon(icons::COPY)
            .density(theme::Density::Read)
            .on_click(cx.listener(move |root: &mut SplatRoot, _, window, cx| {
                if let Some(run) = root.app.encounters.run().filter(|run| {
                    run.id() == owner.0
                        && **run.revision() == owner.1
                        && !matches!(what, CopyOf::Log(count) if count != run.state().log.len())
                }) {
                    let text = match what {
                        CopyOf::Log(_) => run.log_text(),
                        CopyOf::Loot => run.loot_markdown(&run.reward_holders()),
                    };
                    if !text.is_empty() {
                        root.pages.run.copied = Some(kit::Copied::write(owner, text, window, cx));
                        cx.notify();
                    }
                }
            }))
    }
}

/// This area's GPUI-only state, kept in `root.pages.run`.
#[derive(Default)]
pub struct State {
    copied: Option<kit::Copied<(uuid::Uuid, u64, CopyOf)>>,
    /// The live roster's scroll, kept so the selected row can be brought into view and the
    /// overflow line can say what is out of it.
    roster_scroll: gpui::ScrollHandle,
    roster_focus: Option<gpui::FocusHandle>,
    /// Each side panel body's scroll, by the body's id: the stat block's controls come into its
    /// view when Tab reaches them (`EntryView::jump_in`). A handful: one per panel and row seen.
    card: std::cell::RefCell<crate::gui::pages::reader::entry::combat::Reading>,
    panel_scrolls: std::cell::RefCell<std::collections::HashMap<String, gpui::ScrollHandle>>,
    /// The ended view's final state and loot, so only the rows in view are built.
    final_scroll: gpui::ScrollHandle,
    /// The live roster's last plan, kept while nothing it reads changes.
    plan_cache: roster::PlanCache,
    /// The ended view's last plan of its final state, kept the same way.
    final_plan_cache: roster::PlanCache,
    /// The window height the roster was last laid out for: a new one scrolls to the selection.
    roster_room: Option<Pixels>,
    /// The height the live roster's box had when it was last laid out (its rows and the
    /// overflow line), which the next frame fits its rows to.
    roster_box: std::rc::Rc<std::cell::Cell<f32>>,
    /// The rows' box with the notice and messages under it, as last laid out.
    roster_whole: std::rc::Rc<std::cell::Cell<f32>>,
    /// Lookup or Notes was open beside the run last frame.
    side_open: bool,
    /// Begin combat's keyboard place: Enter after the last initiative total goes there.
    begin_focus: Option<gpui::FocusHandle>,
    /// The Conditions tab's first toggle: `C` puts the keyboard there.
    conditions_focus: Option<gpui::FocusHandle>,
    /// Arrivals' list, with the offer's `serial` it was laid out for.
    arrivals: std::cell::RefCell<Option<(u64, gpui::ListState)>>,
    /// The Groups panel's creature matches, a key list (`panel::creature_list`), and their
    /// index by the search they were found for.
    creature_keys: kit::KeyList,
    creature_index: kit::KeptIndex,
}

/// Once, when the root is built.
pub(crate) fn init(root: &mut SplatRoot, _window: &mut Window, cx: &mut Context<SplatRoot>) {
    root.pages.run.begin_focus = Some(cx.focus_handle());
    root.pages.run.conditions_focus = Some(cx.focus_handle());
}

/// The run's keys as the Keys panel shows them (`gui::keys`).
pub(crate) fn key_sections() -> Vec<kit::key_table::Section> {
    keys::sections()
}

/// Once per frame, before anything draws: the requests the last frame's acts left, the save,
/// and the keyboard for the page when nothing else has it.
pub(crate) fn poll(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    if root.app.page != Page::Run {
        return;
    }
    stat_block::poll(root, cx);
    root.app.run_page_end(false);
    // When a side panel gives way, release its field before focusing the
    // requested control. Otherwise this fallback steals focus from Conditions.
    let side_open =
        root.app.lookup.place() == crate::lookup::Place::Panel || root.app.sessions.notes_open;
    if std::mem::replace(&mut root.pages.run.side_open, side_open) && !side_open {
        window.focus(&root.focus, cx);
    }
    if let Some(run) = root.app.encounters.run_mut() {
        run.refresh_portraits();
        run.autosave();
        // A question opens its row's menu once; when that menu closes (Escape, a press outside,
        // another menu) the question is cancelled.
        let asked = run.asking().map(|asking| asking.row).and_then(|row| {
            let key = run.state().participants.get(row)?.key.clone();
            Some(roster::row_menu_id(&key))
        });
        if let Some(id) = asked {
            if run.take_ask_menu() {
                kit::menu::open_popup(id, window, cx);
            } else if !kit::menu::is_open(&id, window, cx) {
                run.cancel_question();
            }
        }
        // A key asked for the keyboard on Begin combat or on the Conditions tab.
        let begin = std::mem::take(&mut run.page.focus_begin);
        let conditions = std::mem::take(&mut run.page.focus_conditions);
        let pages = &root.pages.run;
        if let Some(handle) = begin.then_some(pages.begin_focus.as_ref()).flatten() {
            window.focus(handle, cx);
        } else if let Some(handle) = conditions
            .then_some(pages.conditions_focus.as_ref())
            .flatten()
        {
            window.focus(handle, cx);
        }
    }
}

/// The run's keys, on the shell's page area (`pages::keys`): they hear a key while the page area
/// or any control of the run holds the keyboard.
pub(crate) fn page_keys(
    root: &SplatRoot,
    area: gpui::Stateful<gpui::Div>,
    cx: &mut Context<SplatRoot>,
) -> gpui::Stateful<gpui::Div> {
    page_scope()
        .surface_claimed(area, "RunPage", claims_undo_key(root))
        .on_key_down(key_listener(cx, KeySource::Page))
}

/// The page.
pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    if root.app.campaigns.active_campaign().is_none() {
        root.app.page = Page::Encounters;
        cx.notify();
        return div().into_any_element();
    }
    let window_width = window.viewport_size().width;
    // The room as it is now, from the window and the panels' state (`SplatRoot::page_width`).
    let room = page_width(root, window, cx);
    if !root
        .app
        .run_page_begin(f32::from(room), f32::from(window_width))
    {
        root.app.page = Page::Encounters;
        cx.notify();
        return div().into_any_element();
    }
    let Some(phase) = root
        .app
        .encounters
        .run()
        .map(|run| run.state().phase.clone())
    else {
        return div().into_any_element();
    };
    // The live reading column takes only room beyond the roster and card. Resizing
    // across its threshold must not move a control or change the saved card width.
    let spare = root.page_width(window, cx) - room - theme::M;
    let reading = (phase == Phase::Running && spare >= theme::PANEL_MIN_WIDTH)
        .then(|| spare.min(theme::PANEL_MAX_WIDTH));
    if let Some(run) = root.app.encounters.run_mut() {
        run.page.reading_column = reading.is_some();
    }
    let body = match phase {
        Phase::Setup => setup::render(root, window, cx),
        Phase::Running => live::render(root, room, reading, window, cx),
        Phase::Ended { .. } => ended::render(root, window, cx),
    };
    let dialog = footer::close_dialog(root, window, cx).or_else(|| {
        let pending = root.app.encounters.run()?.stopping()?;
        Some(super::party::sync_editor::stop_dialog(
            pending,
            "Stop sync for this fight?",
            |root, stop| {
                if let Some(run) = root.app.encounters.run_mut() {
                    run.answer_stop(stop);
                }
            },
            window,
            cx,
        ))
    });
    // Each focus request is for the frame that drew its field.
    if let Some(run) = root.app.encounters.run_mut() {
        run.page.focus_amount = false;
        run.page.focus_outcome = false;
        run.page.focus_field = None;
        run.page.focus_other_effect = false;
        run.page.focus_heal = false;
        run.page.focus_tag = false;
        run.page.focus_note = false;
        for field in run.effect_fields.values_mut() {
            field.focus = false;
        }
    }
    div()
        .id("run-page")
        .flex()
        .flex_col()
        .size_full()
        .max_w(room + reading.map_or(px(0.0), |width| theme::M + width))
        .child(body)
        .children(dialog)
        .into_any_element()
}

/// Even with a narrow saved panel, keep the roster and its actions within one glance.
fn page_width(root: &SplatRoot, window: &Window, cx: &gpui::App) -> Pixels {
    let limit = px(theme::RUN_LARGE.max_width * 2.0) + theme::PANEL_MAX_WIDTH;
    root.page_width(window, cx).min(limit)
}

/// The live roster uses spare width for conditions. Setup and Ended
/// keep their list width and give the rest to the panel.
fn panel_width(side: Side, room: Pixels, window: Pixels) -> Pixels {
    let share = px(design::side_panel_width(f32::from(window)));
    match side {
        Side::Live => share,
        Side::Setup | Side::Ended => share.max(room - px(theme::RUN_LARGE.max_width) - theme::M),
    }
}

/// The run panel's columns, by the ids their widths are saved under (`ui_state`).
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Side {
    /// The live view's panel.
    Live,
    /// Setup's panel.
    Setup,
    /// The ended view's Log.
    Ended,
}

impl Side {
    fn id(self) -> kit::edge::ColumnId {
        match self {
            Self::Live => kit::edge::RUN,
            Self::Setup => kit::edge::SETUP,
            Self::Ended => kit::edge::LOG,
        }
    }
}

/// The run panel's column (`page_keeps(RUN_LIST_KEEPS)`): at least
/// `PANEL_MIN_WIDTH`, at most `PANEL_DRAG_MAX_WIDTH`, and the run's list keeps 454 px. The DM's
/// width is kept with the other columns' (`kit::edge`), here and after a restart; its splitter
/// takes a drag, Left and Right (`L` a press) and Home (the natural width again).
pub(super) fn side_column(side: Side, room: Pixels, window: Pixels) -> kit::EdgeColumn {
    kit::EdgeColumn::new(
        side.id(),
        kit::edge::Side::Right,
        panel_width(side, room, window),
        theme::PANEL_MIN_WIDTH..=theme::PANEL_DRAG_MAX_WIDTH,
    )
    .page_keeps(theme::RUN_LIST_KEEPS)
}

/// The panel's width in `room`: the DM's dragged width, else the natural width, inside its
/// range and the page.
pub(super) fn side_width(side: Side, room: Pixels, window: Pixels, cx: &App) -> Pixels {
    side_column(side, room, window).width(room, cx)
}

/// Before a phase draws its panel: Arrivals' kept fight words (`arrival_words`) and its
/// footer's lines (`arrival_lines`), which the run works out and keeps as it reads them.
fn arrivals_prepare(
    root: &mut SplatRoot,
) -> Vec<crate::design::outcome::plain::PlainLine<view::ArrivalPress>> {
    let Some(run) = root.app.encounters.run_mut().filter(|run| {
        run.page.panel == crate::encounter_run::Panel::Groups && !run.page.hide_panel
    }) else {
        return Vec::new();
    };
    run.keep_offered_lines();
    run.keep_arrival_offer();
    let _ = run.arrival_words();
    if run.arrival_now() == Some(crate::encounter_run::Arrival::Creature) {
        return Vec::new();
    }
    arrival_result(run)
}

fn arrival_result(
    run: &mut Run,
) -> Vec<crate::design::outcome::plain::PlainLine<view::ArrivalPress>> {
    let frame = design::outcome::PaneFrame::new();
    let mut messages = design::outcome::Messages::new();
    run.arrival_lines(&mut messages, &frame);
    messages.into_plain()
}

/// A click handler that acts on the run, then draws again.
fn on_run(cx: &mut Context<SplatRoot>, act: impl Fn(&mut Run) + 'static) -> OnClick {
    Box::new(
        cx.listener(move |root: &mut SplatRoot, _: &ClickEvent, _, cx| {
            if let Some(run) = root.app.encounters.run_mut() {
                act(run);
            }
            cx.notify();
        }),
    )
}

/// A boxed handler with no event (a field's Enter, a dialog's Escape).
type OnPlain = Box<dyn Fn(&mut Window, &mut App)>;

/// A boxed click handler: it borrows nothing, so a builder can make several in one chain.
type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// A click handler that runs one command (`run_command`).
fn on_command(cx: &mut Context<SplatRoot>, command: Command) -> OnClick {
    on_run(cx, move |run| run.run_command(command.clone()))
}

/// Use the normal Pause path, including its draft and sync checks. Return
/// to the consent step, where the DM still has to choose Switch and record.
pub(crate) fn pause_for_recording(
    root: &mut SplatRoot,
    id: uuid::Uuid,
    cx: &mut Context<SplatRoot>,
) {
    if root.app.encounters.run().is_some_and(|run| {
        run.id() == id && run.state().phase == Phase::Running && run.close_block().is_none()
    }) {
        root.app.run_origin = Page::Sessions;
        root.show_page(Page::Run, cx);
        footer::request_close(root, cx);
    }
}

/// Pause fight and Close fight must also protect inputs the run file cannot store.
fn loses_draft(root: &SplatRoot) -> bool {
    root.app.encounters.run().is_some_and(Run::has_inputs)
        && root
            .app
            .recovery
            .campaign
            .as_ref()
            .is_none_or(|file| file.drafts.changed() || file.drafts.invalid())
}

/// The DM closed the run: it goes, and the page goes back to where the run was opened.
fn closed(root: &mut SplatRoot, discard: bool, cx: &mut Context<SplatRoot>) {
    // The next poll can no longer see these fields. This also takes the new
    // id when Save as a new run and close made a recovery copy.
    root.checkpoint();
    if !discard
        && loses_draft(root)
        && let Some(run) = root.app.encounters.run_mut()
    {
        run.ask_close();
        cx.notify();
        return;
    }
    if let Some(campaign) = root.app.campaigns.active_campaign() {
        root.app.encounters.close_shown_run(&campaign);
    }
    root.pages.run.copied = None;
    root.app.run_page_end(true);
    cx.notify();
}

/// A participant's picture (`kit::portrait`); absent participants are dimmed.
fn portrait(path: Option<std::path::PathBuf>, name: &str, size: Pixels, dim: bool) -> gpui::Div {
    kit::portrait(path.as_deref(), name, size).when(dim, |circle| circle.opacity(0.5))
}

/// The design status as the kit's.
fn status(status: &design::Status<'_>) -> kit::Status {
    kit::Status::of(status)
}

/// The save state at the end of each footer (`Saved`, `Unsaved`, `Not saved`), the copy's
/// label, and the file's path on hover (`save_status`).
fn save_status(run: &Run) -> impl IntoElement {
    let value = run.save_status_value();
    let word = run.copy_label.as_ref().map_or_else(
        || value.word.to_owned(),
        |copy| format!("{} · {copy}", value.word),
    );
    let hover = run
        .save_problem()
        .or_else(|| run.path().map(|path| path.display().to_string()));
    let shown = kit::Status::new(value.icon, word, theme::color(value.color));
    let mut element = div()
        .id("run-save-status")
        .flex_none()
        .child(kit::status(&shown));
    if let Some(hover) = hover {
        element = kit::WithTooltip::with_tooltip(element, hover);
    }
    element
}

/// The Undo scope of the Run page (`kit::undo_key`): the page area is its surface
/// (`page_keys`), and the run's Undo controls on the page are in it.
fn page_scope() -> kit::UndoScope {
    kit::UndoScope::new("run-page")
}

/// The run claims Ctrl+Z on its page while it runs: its key handler (`keys::take`) presses the
/// run's one Undo, and no other Undo control there takes the key (`kit::undo_key`).
fn claims_undo_key(root: &SplatRoot) -> bool {
    root.app
        .encounters
        .run()
        .is_some_and(|run| matches!(run.state().phase, Phase::Running))
}

/// The run's Undo (`kit::Undo`, in `scope`) with the run's rules: its key while the keys work,
/// blocked with the reason when there is nothing to undo (`undo_action`). `press` runs on a
/// click, and on Ctrl+Z where the run does not claim the key.
fn undo_button(
    run: &Run,
    scope: &kit::UndoScope,
    (id, words): (&'static str, String),
    density: theme::Density,
    press: OnPlain,
) -> kit::Undo {
    undo_button_keyed(run, scope, (id, words), (density, true), press)
}

/// `undo_button`, whose key letter may give up its room (`key` false) before its words shorten.
fn undo_button_keyed(
    run: &Run,
    scope: &kit::UndoScope,
    (id, words): (&'static str, String),
    (density, key): (theme::Density, bool),
    press: OnPlain,
) -> kit::Undo {
    let label = run.undo_label();
    let button = kit::Button::secondary(id, words)
        .density(density)
        .name(label.clone())
        .hint(label);
    let button = if key
        && run.step_count() > 0
        && matches!(run.state().phase, Phase::Running)
        && !run.page.lookup_open
    {
        button.key(kit::undo_key::KEY)
    } else {
        button
    };
    kit::Undo::new(scope, None, button, press)
        .blocked((run.step_count() == 0).then(|| run.empty_undo_reason().to_owned()))
}

/// A handler with no event that acts on the run, as `on_run` does for a click.
fn on_run_plain(cx: &mut Context<SplatRoot>, act: impl Fn(&mut Run) + 'static) -> OnPlain {
    plain(cx, move |root, _, cx| {
        if let Some(run) = root.app.encounters.run_mut() {
            act(run);
        }
        cx.notify();
    })
}

/// A handler with no event (a field's Enter, a dialog's Escape) that acts on the root.
fn plain(
    cx: &mut Context<SplatRoot>,
    act: impl Fn(&mut SplatRoot, &mut Window, &mut Context<SplatRoot>) + 'static,
) -> OnPlain {
    let listener =
        cx.listener(move |root: &mut SplatRoot, _: &(), window, cx| act(root, window, cx));
    Box::new(move |window, cx| listener(&(), window, cx))
}
