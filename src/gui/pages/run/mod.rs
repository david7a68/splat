//! The run page and the strip on other pages. The state is `encounter_run::Run`; each phase has its
//! own body (`setup`, `live`, `ended`) with the run's panel (`panel`) beside it.
mod arrivals;
#[cfg(test)]
mod captures;
mod correct;
mod dock;
mod ended;
pub(crate) use ended::{loot_line, reward_row, xp_choice};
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

use crate::encounter_run::{Command, Panel, Phase, Run};
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::{Page, design};
use gpui::{
    AnyElement, App, ClickEvent, Context, InteractiveElement, IntoElement, ParentElement, Pixels,
    Styled, Window, div, prelude::*, px,
};

pub(crate) use header::turn_reminder;
pub(crate) use keys::{KeySource, key_listener};
pub(crate) use strip::{back_label, render_strip, strip_height};

/// Open Correct or the card that `find` chooses, at its top.
fn review(root: &mut SplatRoot, find: impl FnOnce(&mut Run) -> Option<usize>) {
    if let Some(run) = root.app.encounters.run_mut()
        && let Some(index) = find(run)
    {
        let id = panel::body_id(run, run.page.panel, index);
        root.pages
            .run
            .panel_scroll(&id)
            .set_offset(Default::default());
    }
}

pub(crate) fn review_conflict(root: &mut SplatRoot, key: Option<&str>) {
    review(root, |run| run.review_conflict(key));
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CopyOf {
    Log,
    Rewards,
    Loot,
}

/// What the window keeps of the page: `root.pages.run`.
#[derive(Default)]
pub struct State {
    copied: Option<kit::Copied<(uuid::Uuid, u64, usize, CopyOf)>>,
    roster_scroll: gpui::ScrollHandle,
    roster_focus: Option<gpui::FocusHandle>,
    card: std::cell::RefCell<crate::gui::pages::reader::entry::combat::Reading>,
    panel_scrolls: std::cell::RefCell<std::collections::HashMap<String, gpui::ScrollHandle>>,
    final_scroll: gpui::ScrollHandle,
    /// The rows' room of the last frame: a new one brings the turn into view.
    roster_room: f32,
    side_open: bool,
    begin_focus: Option<gpui::FocusHandle>,
    conditions_focus: Vec<gpui::FocusHandle>,
    creature_keys: kit::KeyList,
    creature_index: kit::KeptIndex,
}

impl State {
    fn panel_scroll(&self, id: &str) -> gpui::ScrollHandle {
        let mut scrolls = self.panel_scrolls.borrow_mut();
        scrolls.entry(id.to_owned()).or_default().clone()
    }

    fn copy_button(&self, run: &Run, what: CopyOf, cx: &mut Context<SplatRoot>) -> kit::Button {
        let (id, label) = match what {
            CopyOf::Log => ("run-log-copy", "Copy log"),
            CopyOf::Loot => ("run-loot-copy", "Copy loot"),
            CopyOf::Rewards => ("run-rewards-copy", "Copy rewards"),
        };
        let owner = move |run: &Run| (run.id(), **run.revision(), run.state().log.len(), what);
        let copied = self.copied.as_ref().and_then(kit::Copied::owner) == Some(&owner(run));
        kit::Button::quiet(id, label)
            .copied(copied)
            .icon(icons::COPY)
            .density(theme::Density::Read)
            .on_click(cx.listener(move |root: &mut SplatRoot, _, window, cx| {
                let Some(run) = root.app.encounters.run() else {
                    return;
                };
                let text = match what {
                    CopyOf::Log => run.log_text(),
                    CopyOf::Rewards => run.rewards().copy_text(),
                    CopyOf::Loot => run.loot_markdown(&run.reward_holders()),
                };
                if !text.is_empty() {
                    root.pages.run.copied = Some(kit::Copied::write(owner(run), text, window, cx));
                    cx.notify();
                }
            }))
    }
}

pub(crate) fn init(root: &mut SplatRoot, _window: &mut Window, cx: &mut Context<SplatRoot>) {
    root.pages.run.begin_focus = Some(cx.focus_handle());
    root.pages.run.conditions_focus = splat_party::combat_sync::CONDITIONS
        .iter()
        .map(|_| cx.focus_handle())
        .collect();
}

pub(crate) fn key_sections() -> Vec<kit::key_table::Section> {
    keys::sections()
}

/// Once per frame before anything draws: the last frame's requests, the save and the keyboard.
pub(crate) fn poll(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    if root.app.page != Page::Run {
        return;
    }
    stat_block::poll(root, cx);
    root.app.run_page_end(false);
    let side_open =
        root.app.lookup.place() == crate::lookup::Place::Panel || root.app.sessions.notes_open;
    if std::mem::replace(&mut root.pages.run.side_open, side_open) && !side_open {
        window.focus(&root.focus, cx);
    }
    let Some(run) = root.app.encounters.run_mut() else {
        return;
    };
    run.refresh_portraits();
    run.autosave();
    // A question opens its row's menu once; closing that menu cancels the question.
    if let Some(row) = run.asking().map(|asking| asking.row)
        && let Some(p) = run.state().participants.get(row)
    {
        let id = roster::row_menu_id(&p.key);
        if run.take_ask_menu() {
            kit::menu::open_popup(id, window, cx);
        } else if !kit::menu::is_open(&id, window, cx) {
            run.cancel_question();
        }
    }
}

/// The run's keys, on the page area.
pub(crate) fn page_keys(
    root: &SplatRoot,
    area: gpui::Stateful<gpui::Div>,
    cx: &mut Context<SplatRoot>,
) -> gpui::Stateful<gpui::Div> {
    // A running fight takes Ctrl+Z itself (`keys::take`).
    let running = root.app.encounters.run().is_some_and(is_running);
    page_scope()
        .surface_claimed(area, "RunPage", running)
        .on_key_down(key_listener(cx, KeySource::Page))
}

fn is_running(run: &Run) -> bool {
    run.state().phase == Phase::Running
}

pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let whole = window.viewport_size().width;
    let available = root.page_width(window, cx);
    let room = available.min(px(theme::RUN_LARGE.max_width * 2.0) + theme::PANEL_MAX_WIDTH);
    if root.app.campaigns.active_campaign().is_none()
        || !root.app.run_page_begin(f32::from(room), f32::from(whole))
    {
        root.app.page = Page::Encounters;
        cx.notify();
        return div().into_any_element();
    }
    let Some(run) = root.app.encounters.run_mut() else {
        return div().into_any_element();
    };
    let ended = run.ended();
    let running = is_running(run);
    // A wide window gives the Log or Prep a column of its own, past the roster and the card.
    let card = Side::Live.width(room, whole, cx);
    let spare = available
        - px(theme::RUN_LARGE.max_width)
        - theme::SCROLL_BAR_WIDTH
        - card
        - theme::M * 2.0;
    let reading =
        (!ended && spare >= theme::PANEL_MIN_WIDTH).then(|| spare.min(theme::PANEL_MAX_WIDTH));
    run.page.reading_column = reading.is_some() && !run.page.hide_panel;
    let room = reading.map_or(room, |column| room.min(available - column - theme::M));
    let body = if ended {
        ended::render(root, room, window, cx)
    } else if running {
        live::render(root, room, reading, window, cx)
    } else {
        setup::render(root, room, reading, window, cx)
    };
    let dialog = footer::dialog(root, window, cx);
    if let Some(run) = root.app.encounters.run_mut() {
        run.page.focus = None;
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

/// The run panel's column, by the id its width is saved under.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Live,
    Setup,
    Ended,
}

impl Side {
    fn column(self, room: Pixels, window: Pixels) -> kit::EdgeColumn {
        let share = px(design::side_panel_width(f32::from(window)));
        let (id, natural) = match self {
            Self::Live => (kit::edge::RUN, share),
            Self::Setup => (kit::edge::SETUP, share),
            Self::Ended => (kit::edge::LOG, share),
        };
        let natural = match self {
            Self::Live => natural,
            _ => natural.max(room - px(theme::RUN_LARGE.max_width) - theme::M),
        };
        kit::EdgeColumn::new(
            id,
            kit::edge::Side::Right,
            natural,
            theme::PANEL_MIN_WIDTH..=theme::PANEL_DRAG_MAX_WIDTH,
        )
        .page_keeps(theme::RUN_LIST_KEEPS)
    }

    fn width(self, room: Pixels, window: Pixels, cx: &App) -> Pixels {
        self.column(room, window).width(room, cx)
    }
}

/// The list's width beside the panel.
fn list_width(run: &Run, side: Side, room: Pixels, window: &Window, cx: &App) -> Pixels {
    if run.page.hide_panel {
        (room - theme::M).min(px(theme::RUN_LARGE.max_width))
    } else {
        room - side.width(room, window.viewport_size().width, cx) - theme::M
    }
}

/// The list with the run's panel, and the reading column of a wide window.
fn with_panel(
    root: &mut SplatRoot,
    side: Side,
    main: impl IntoElement,
    (room, reading): (Pixels, Option<Pixels>),
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let page = kit::flex_row().size_full().child(main);
    if let Some(run) = root.app.encounters.run_mut()
        && run.page.panel == Panel::Groups
    {
        run.refresh_arrivals();
    }
    let creatures = arrivals::creature_list(root, cx);
    let Some(run) = root.app.encounters.run().filter(|run| !run.page.hide_panel) else {
        return page.into_any_element();
    };
    let whole = window.viewport_size().width;
    let shown = match run.page.panel {
        Panel::Log | Panel::Encounter if reading.is_some() => Panel::Reference,
        panel => panel,
    };
    let width = side.width(room, whole, cx);
    let panel = panel::render(root, run, shown, creatures, width, window, cx);
    page.child(div().w(theme::M).flex_none())
        .child(side.column(room, whole).render(room, panel, window, cx))
        .when_some(reading, |page, width| {
            page.child(div().w(theme::M).flex_none())
                .child(panel::reading_column(root, run, width, window, cx))
        })
        .into_any_element()
}

/// Look up the run at the press.
fn in_run(act: impl Fn(&mut Run)) -> impl Fn(&mut SplatRoot) {
    move |root| {
        if let Some(run) = root.app.encounters.run_mut() {
            act(run);
        }
    }
}

type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type OnPlain = Box<dyn Fn(&mut Window, &mut App)>;

fn on_run(cx: &Context<SplatRoot>, act: impl Fn(&mut Run) + 'static) -> OnClick {
    Box::new(kit::clicked(cx, in_run(act)))
}

fn on_run_plain(cx: &Context<SplatRoot>, act: impl Fn(&mut Run) + 'static) -> OnPlain {
    Box::new(kit::on_act(cx, in_run(act)))
}

fn on_command(cx: &Context<SplatRoot>, command: Command) -> OnClick {
    on_run(cx, move |run| run.run_command(command.clone()))
}

/// A control's new value goes to the run.
fn on_value<E: ?Sized + 'static>(
    cx: &Context<SplatRoot>,
    act: impl Fn(&mut Run, &E) + 'static,
) -> impl Fn(&E, &mut Window, &mut App) + 'static {
    kit::on_edit(cx, move |root: &mut SplatRoot, value: &E| {
        if let Some(run) = root.app.encounters.run_mut() {
            act(run, value);
        }
    })
}

/// A field outside Amount: the run's letters are its words.
fn run_field(field: impl IntoElement) -> gpui::Div {
    div().key_context("RunField").min_w_0().child(field)
}

/// A small line of words that the row cuts, whole on hover.
fn cut(
    id: impl Into<gpui::ElementId>,
    words: gpui::Div,
    whole: String,
) -> gpui::Stateful<gpui::Div> {
    kit::WithTooltip::with_tooltip(div().id(id).min_w_0().child(words), whole)
}

/// Pause by the normal path, back at the session that asks to record.
pub(crate) fn pause_for_recording(
    root: &mut SplatRoot,
    id: uuid::Uuid,
    cx: &mut Context<SplatRoot>,
) {
    let ready = |run: &Run| run.id() == id && is_running(run) && run.close_block().is_none();
    if root.app.encounters.run().is_some_and(ready) {
        root.app.run_origin = Page::Sessions;
        root.show_page(Page::Run, cx);
        footer::request_close(root, cx);
    }
}

/// The run has words that its file cannot keep, and the draft file does not have them either.
fn loses_draft(root: &SplatRoot) -> bool {
    root.app.encounters.run().is_some_and(Run::has_inputs)
        && root
            .app
            .recovery
            .campaign
            .as_ref()
            .is_none_or(|file| file.drafts.changed() || file.drafts.invalid())
}

fn closed(root: &mut SplatRoot, discard: bool, cx: &mut Context<SplatRoot>) {
    root.checkpoint();
    cx.notify();
    if !discard
        && loses_draft(root)
        && let Some(run) = root.app.encounters.run_mut()
    {
        run.ask_close();
        return;
    }
    if let Some(campaign) = root.app.campaigns.active_campaign() {
        root.app.close_shown_run(&campaign);
    }
    root.pages.run.copied = None;
    root.app.run_page_end(true);
}

/// The save state with the file's path or the problem on hover.
fn save_status(run: &Run) -> impl IntoElement {
    let value = run.save_status_value();
    let mut words = value.word.to_string();
    if let Some(copy) = &run.copy_label {
        words = format!("{words} · {copy}");
    }
    let shown = kit::Status::new(value.icon, words, theme::color(value.color));
    let hover = run
        .save_problem()
        .or_else(|| run.path().map(|path| path.display().to_string()));
    let status = div()
        .id("run-save-status")
        .flex_none()
        .child(kit::status(&shown));
    match hover {
        Some(hover) => kit::WithTooltip::with_tooltip(status, hover),
        None => status,
    }
}

fn page_scope() -> kit::UndoScope {
    kit::UndoScope::new("run-page")
}
