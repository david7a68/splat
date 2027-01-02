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
mod log;
mod measure;
mod panel;
mod roster {
    pub(crate) use splat_roster_view::roster::*;
    #[cfg(test)]
    mod tests;
}
mod setup;
mod stat_block;
mod strip;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
pub(crate) mod tests_open;

use crate::encounter_run::{Command, NotesBeside, Panel, Run};
use crate::encounters::Reveal;
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::{Page, design};
use gpui::{
    AnyElement, App, Context, InteractiveElement, IntoElement, ParentElement, Pixels, Styled,
    Window, div, prelude::*, px,
};

pub(crate) use header::turn_reminder;
pub(crate) use keys::{KeySource, key_listener, note_keyboard, sections as key_sections};
pub(crate) use live::{beside, beside_has_keyboard};
pub(crate) use measure::fit_name;
pub(crate) use roster::{hp_mark, turn_mark};
pub(crate) use splat_roster_view::is_running;
use splat_roster_view::{Ask, Host, OnClick, OnPlain, named, run_field};
pub(crate) use strip::{back_label, render_strip, strip_height};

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

#[derive(Default)]
pub struct State {
    copied: Option<kit::Copied<(uuid::Uuid, u64, usize, CopyOf)>>,
    roster_scroll: gpui::ScrollHandle,
    roster_place: Option<live::Place>,
    roster_focus: Option<gpui::FocusHandle>,
    card: std::cell::RefCell<crate::gui::pages::reader::entry::combat::Reading>,
    panel_scrolls: std::cell::RefCell<std::collections::HashMap<String, gpui::ScrollHandle>>,
    final_scroll: gpui::ScrollHandle,
    show_rewards: Option<uuid::Uuid>,
    log: std::cell::RefCell<log::Shown>,
    /// The fight field that lent the keyboard to Lookup, Trackers or Notes.
    side_field: Option<(uuid::Uuid, kit::pane_step::Origin)>,
    beside_focus: Option<gpui::FocusHandle>,
    begin_focus: Option<gpui::FocusHandle>,
    conditions_focus: Vec<gpui::FocusHandle>,
}

impl State {
    /// A press on the page gives it the fight keys, even if the page already
    /// held them while Notes hid the opener.
    pub(crate) fn pressed_page(&mut self) {
        self.side_field = None;
    }

    /// The DM did not see this panel yet, and nothing asked for a place in it.
    fn new_panel(&self, id: &str) -> bool {
        !self.panel_scrolls.borrow().contains_key(id)
    }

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

fn compact(available: Pixels, whole: Pixels) -> bool {
    f32::from(available) - design::side_panel_width(f32::from(whole)) < theme::RUN_COMPACT.max_width
}

pub(crate) fn poll(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    if root.app.page != Page::Run {
        root.pages.run.side_field = None;
        return;
    }
    stat_block::poll(root, cx);
    root.app.run_page_end(false);
    // A request can come from another page, before Run has seen the current panel.
    if let Some(run) = root.app.encounters.run_mut()
        && std::mem::take(&mut run.page.wants_side_closed)
        && root.side_width(window, cx).is_some()
        && compact(root.page_width(window, cx), window.viewport_size().width)
    {
        root.app.close_notes();
        root.app.lookup.make_room_for_run();
    }
    // The window uncovers waiting Notes after this poll. A switch between panels
    // is still one visit. Only the last close gives the keyboard back.
    let side_open = root.app.lookup.place() == crate::lookup::Place::Panel
        || root.app.sessions.notes_open
        || root.app.notes_waiting();
    let Some(run) = root.app.encounters.run_mut() else {
        root.pages.run.side_field = None;
        return;
    };
    let field = &mut root.pages.run.side_field;
    let in_fight = kit::field::in_context(kit::pane_step::RUN_PAGE, window);
    // With no editor in Notes the page can hold focus while the compact head
    // hides Dice. A deliberate press clears the opener in pressed_page.
    let empty_notes = run.page.notes == NotesBeside::NoNote && root.focus.is_focused(window);
    let control = in_fight && !empty_notes;
    if side_open && (!run.page.lookup_open || control) {
        // A deliberate move back into the fight changes the opener, also in
        // the compact head. A button must never take Enter from an attack.
        *field = kit::pane_step::Origin::fight_field(window, cx).map(|here| (run.id(), here));
    } else if !side_open {
        let from = field.take();
        if run.page.lookup_open && !control {
            let here = from.filter(|(id, _)| *id == run.id()).map(|(_, here)| here);
            kit::pane_step::return_from_panel(here, &root.focus, window, cx);
        }
    }
    run.refresh_portraits();
    run.autosave();
    if let Some(row) = run.asking().map(|asking| asking.row)
        && let Some(p) = run.state().participants.get(row)
    {
        let id = roster::row_menu_id(&p.key);
        if run.page.focus.is_some() {
            // Amount takes the keyboard first, so it gets it back when the menu closes.
            root.ctx.request_repaint();
        } else if run.take_ask_menu() {
            kit::menu::open_popup(id, window, cx);
        } else if !kit::menu::is_open(&id, window, cx) {
            run.cancel_question();
        }
    }
}

pub(crate) fn page_keys(
    area: gpui::Stateful<gpui::Div>,
    cx: &mut Context<SplatRoot>,
) -> gpui::Stateful<gpui::Div> {
    kit::PaneStop::new("run-page")
        .surface_in(area, kit::pane_step::RUN_PAGE)
        .on_key_down(key_listener(cx, KeySource::Page))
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
        || !root.app.run_page_begin(compact(available, whole))
    {
        root.app.page = Page::Encounters;
        cx.notify();
        return div().into_any_element();
    }
    let at = keys::keyboard_at(root, window, cx);
    let Some(run) = root.app.encounters.run_mut() else {
        return div().into_any_element();
    };
    run.page.show_keys_at(at);
    let ended = run.ended();
    let running = is_running(run);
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

/// The page is drawn, and the head beside Lookup or Notes too: what asked for the keyboard has it.
pub(crate) fn end_draw(root: &mut SplatRoot) {
    if root.app.page == crate::Page::Run
        && let Some(run) = root.app.encounters.run_mut()
    {
        run.page.focus_given();
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Live,
    Setup,
    Ended,
}

impl Side {
    fn column(self, room: Pixels, window: Pixels) -> kit::EdgeColumn {
        let share = px(design::side_panel_width(f32::from(window)));
        let wide = share.max(room - px(theme::RUN_LARGE.max_width) - theme::M);
        let (id, natural) = match self {
            Self::Live => (kit::edge::RUN, share),
            Self::Setup => (kit::edge::SETUP, wide),
            Self::Ended => (kit::edge::LOG, wide),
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

fn list_width(run: &Run, side: Side, room: Pixels, window: &Window, cx: &App) -> Pixels {
    if run.page.hide_panel {
        (room - theme::M).min(px(theme::RUN_LARGE.max_width))
    } else {
        room - side.width(room, window.viewport_size().width, cx) - theme::M
    }
}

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
    let Some(run) = root.app.encounters.run().filter(|run| !run.page.hide_panel) else {
        return page.into_any_element();
    };
    let whole = window.viewport_size().width;
    let shown = match run.page.panel {
        Panel::Log | Panel::Encounter if reading.is_some() => Panel::Reference,
        panel => panel,
    };
    let width = side.width(room, whole, cx);
    let panel = panel::render(root, run, shown, width, window, cx);
    page.child(div().w(theme::M).flex_none())
        .child(side.column(room, whole).render(room, panel, window, cx))
        .when_some(reading, |page, width| {
            page.child(div().w(theme::M).flex_none())
                .child(panel::reading_column(root, run, width, window, cx))
        })
        .into_any_element()
}

fn roster_host(ctx: &crate::state_context::StateContext, cx: &Context<SplatRoot>) -> Host {
    let view = cx.weak_entity();
    let asked = view.clone();
    let run = move |change: &dyn Fn(&mut Run, &mut Window, &mut App),
                    window: &mut Window,
                    cx: &mut App| {
        view.update(cx, |root, cx| {
            cx.notify();
            if let Some(run) = root.app.encounters.run_mut() {
                change(run, window, cx);
            }
        })
        .ok();
    };
    let ask = move |key: &str, ask: &Ask, window: &mut Window, cx: &mut App| {
        asked
            .update(cx, |root, cx| {
                cx.notify();
                let run = root.app.encounters.run();
                if run.and_then(|run| run.row_of(key)).is_none() {
                    return;
                }
                match ask {
                    Ask::Conflict => review_conflict(root, Some(key)),
                    Ask::SyncError => review(root, |run| run.review_error(Some(key))),
                    Ask::Rule(rule) => {
                        let _ = root.app.open_entry_file(rule);
                        if let Some(handle) = super::lookup::shown_focus(root) {
                            window.focus(&handle, cx);
                        }
                    }
                }
            })
            .ok();
    };
    Host::new(ctx.clone(), run, ask)
}

fn in_run(act: impl Fn(&mut Run)) -> impl Fn(&mut SplatRoot) {
    move |root| {
        if let Some(run) = root.app.encounters.run_mut() {
            act(run);
        }
    }
}

fn on_run(cx: &Context<SplatRoot>, act: impl Fn(&mut Run) + 'static) -> OnClick {
    Box::new(kit::clicked(cx, in_run(act)))
}

fn on_run_plain(cx: &Context<SplatRoot>, act: impl Fn(&mut Run) + 'static) -> OnPlain {
    Box::new(kit::on_act(cx, in_run(act)))
}

fn on_command(cx: &Context<SplatRoot>, command: Command) -> OnClick {
    on_run(cx, move |run| run.run_command(command.clone()))
}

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

fn cut(
    id: impl Into<gpui::ElementId>,
    words: gpui::Div,
    whole: String,
) -> gpui::Stateful<gpui::Div> {
    kit::WithTooltip::with_tooltip(div().id(id).min_w_0().child(words), whole)
}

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

fn loses_draft(root: &SplatRoot) -> bool {
    root.app.encounters.run().is_some_and(Run::has_inputs)
        && root
            .app
            .recovery
            .campaign
            .as_ref()
            .is_none_or(|file| file.drafts.changed())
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
        let ended = root.app.encounters.run().is_some_and(Run::ended);
        root.app.close_shown_run(&campaign);
        if ended {
            // Enter in the list resumes the fight that closed. After its end, it resumes no other.
            root.app.encounters.reveal = Some(Reveal::NoRow);
        }
    }
    root.pages.run.copied = None;
    root.app.run_page_end(true);
}

fn save_status(run: &Run) -> impl IntoElement {
    let mut shown = kit::Status::of(&run.save_state().status());
    if let Some(copy) = &run.copy_label {
        shown.word = format!("{} · {copy}", shown.word).into();
    }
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

/// The result of an arrival that the page `from` made.
pub(crate) fn added(
    root: &SplatRoot,
    id: &'static str,
    from: &'static str,
    cx: &Context<SplatRoot>,
) -> Vec<gpui::AnyElement> {
    let run = root.app.encounters.run();
    kit::acts::guarded(
        id,
        run.into_iter()
            .flat_map(|run| run.added.shown(|owner| owner == from)),
        cx,
        |root| {
            let run = root.app.encounters.run_mut();
            run.expect("the fight that shows its result")
        },
        |run| &mut run.added,
        kit::acts::Guard {
            blocked: None,
            allow: |root| root.app.encounters.run().is_some(),
        },
    )
}
