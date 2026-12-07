//! The session's plan (`Sessions::plan_pane`): its heading and count, the Add strip (Fight,
//! Group, Long rest and the rarer kinds under `⋯`), its rows (the session's events, the planned
//! fights with the scenes before them, the planned groups), the Scene field, and the plan's
//! message footer. The rows' words and acts are the plan's (`Sessions::gv_plan`,
//! `gv_plan_act`); the open row shows the event's fields, a journey's checks or how a played
//! fight ended.
//!
//! This view measures in each frame for the next (`Probes`):
//! the rows' heights for the scenes' fold (`Sessions::note_fold_measure`), and the rows' width
//! for a planned fight's line, which keeps the party's size while the row has room for it.
use super::{footer, with_plan};
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::lookup::card::Destination;
use crate::sessions::page::gpui_facade::{
    AddFile, EventRow, FightRow, GroupRow, ManyRow, PlanAct, PlanRow, PlanView, SceneRow,
    SecondLine,
};
use crate::sessions::page::{PlanMove, RowId, RowOrder};
use crate::timeline::Kind;
use gpui::{
    AnyElement, App, Context, Div, ElementId, IntoElement, ParentElement, Pixels, ScrollHandle,
    SharedString, Styled, Window, canvas, div, prelude::*, px,
};
use std::cell::RefCell;
use std::rc::Rc;
use theme::{Density, L, M, S, Type, XS, colors};

/// The plan's GPUI state: its scroll column and what its last frame measured.
#[derive(Default)]
pub(crate) struct State {
    pub(super) scroll: ScrollHandle,
    probes: Rc<RefCell<Probes>>,
    /// Each moving row's menu button keyboard, by the row (`RowId`): a moved row keeps it at
    /// its new place.
    pub(super) row_focus: std::collections::HashMap<RowId, gpui::FocusHandle>,
}

/// What this frame measures (`now`) and what the last frame did (`then`).
#[derive(Default)]
struct Probes {
    now: Probe,
    then: Probe,
}

/// Where an open row's details write their height: the probes and the row's place.
type DetailsProbe<'a> = (&'a Rc<RefCell<Probes>>, usize);

/// One frame's measures: the pane's height, the heading and Add strip's height above the rows,
/// the rows' width, each row's height and kind, and each open row's details.
#[derive(Clone, Default, PartialEq)]
struct Probe {
    pane: Option<Pixels>,
    header: Option<Pixels>,
    width: Option<Pixels>,
    rows: Vec<Option<(RowKind, Pixels)>>,
    details: Vec<Pixels>,
    folded: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RowKind {
    Scene,
    /// The next fight still to come: the plan's first planned fight.
    NextFight,
    Other,
}

impl Probe {
    /// The fold's measure (`fold::Measure`): the rows' room, the closed rows without the scenes,
    /// the scenes, the opened rows' details, and the next fight's bottom with the details and
    /// scenes above it. `None` until a whole frame was measured.
    #[allow(clippy::type_complexity)]
    fn fold(&self) -> Option<(f32, (f32, f32, f32), Option<(f32, f32, f32)>)> {
        let viewport = f32::from(self.pane? - self.header?);
        let (mut closed, mut scenes, mut details) = (0.0, 0.0, 0.0);
        let mut next = None;
        for (at, row) in self.rows.iter().enumerate() {
            let (kind, height) = (*row)?;
            let height = f32::from(height);
            let opened = f32::from(self.details.get(at).copied().unwrap_or_default());
            if kind == RowKind::NextFight && next.is_none() {
                next = Some((closed + height, details, scenes));
            }
            if kind == RowKind::Scene {
                scenes += height;
            } else {
                closed += height - opened;
                details += opened;
            }
        }
        Some((viewport, (closed, scenes, details), next))
    }
}

/// An invisible box over its parent that writes the parent's bounds into this frame's probe.
fn probe(
    probes: &Rc<RefCell<Probes>>,
    write: impl Fn(&mut Probe, gpui::Bounds<Pixels>) + 'static,
) -> impl IntoElement {
    let probes = probes.clone();
    canvas(
        move |bounds, _, _| write(&mut probes.borrow_mut().now, bounds),
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// A reveal of row `at`'s closed part, its title line and second line, not the open details under
/// it: a tall open row (a journey's checks) is not brought to the plan's top after each act on it.
/// The details' height comes from this frame's probe, which the row wrote before this box, its
/// later sibling, is laid out.
fn reveal_head(
    probes: &Rc<RefCell<Probes>>,
    at: usize,
    align: kit::reveal::Align,
) -> impl IntoElement {
    let probes = probes.clone();
    canvas(
        move |bounds, window: &mut Window, cx: &mut App| {
            let details = probes
                .borrow()
                .now
                .details
                .get(at)
                .copied()
                .unwrap_or_default();
            let head = gpui::Bounds::new(
                bounds.origin,
                gpui::size(
                    bounds.size.width,
                    (bounds.size.height - details).max(px(0.0)),
                ),
            );
            kit::reveal::ask(head, align, window, cx);
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// `element` with a probe that writes its bounds.
fn probed(
    element: impl IntoElement,
    probes: &Rc<RefCell<Probes>>,
    write: impl Fn(&mut Probe, gpui::Bounds<Pixels>) + 'static,
) -> AnyElement {
    div()
        .relative()
        .w_full()
        .child(element)
        .child(probe(probes, write))
        .into_any_element()
}

fn id(words: impl std::fmt::Display) -> ElementId {
    ElementId::Name(SharedString::from(words.to_string()))
}

/// Do a plan act through the page's state (the plan's controls, and the DM screen's encounter
/// tile, whose acts are the plan's).
pub(crate) fn act(root: &mut SplatRoot, act: PlanAct) {
    // A rest added to the session being played is the party's rest: it asks in the plan's
    // footer, and then goes on the Timeline and to D&D Beyond (`crate::rests`).
    if let PlanAct::Add(kind) = &act
        && let Some(rest) = crate::rests::Rest::of_kind(*kind)
        && root.app.plan_rest_asks()
    {
        root.app
            .ask_rest(rest, crate::rests::Who::Party, crate::rests::AskedIn::Plan);
        return;
    }
    let ctx = root.ctx.clone();
    let index = root.app.lookup.index();
    with_plan(root, |sessions, _, book, plan| {
        sessions.gv_plan_act(act, book, plan, index.as_deref(), &ctx);
    });
}

/// The rests' lines in the plan's footer: the ask pressed in the plan, and the party's rest's
/// result, while the plan shows the session being played (`Rests::lines`). Their presses carry
/// `SessionAct::Outside` back to the rests.
fn rest_lines(root: &mut SplatRoot) -> Vec<crate::sessions::page::gpui_facade::FooterLine> {
    if !root.app.plan_rest_asks() {
        return Vec::new();
    }
    let frame = crate::design::outcome::PaneFrame::new();
    let mut messages = crate::design::outcome::Messages::new();
    let campaign = root.app.campaigns.active_campaign().map(|c| c.path);
    let rests = root.app.rests.lines(
        &frame,
        campaign.as_deref(),
        &crate::rests::AskedIn::Plan,
        |press| crate::sessions::page::SessionAct::Outside(press.code()),
    );
    for line in rests.kept {
        messages.kept(line);
    }
    if let Some(fault) = rests.fault {
        messages.outcome(fault);
    }
    messages.into_plain()
}

/// A click handler that does `plan_act`.
fn on(
    cx: &mut Context<SplatRoot>,
    plan_act: PlanAct,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    cx.listener(move |root, _, _, cx| {
        act(root, plan_act.clone());
        cx.notify();
    })
}

/// The plan pane. `page_footer`: the plan is all the pane shows (the narrow Plan tab), so its
/// footer holds the page's messages too.
pub(super) fn render(
    root: &mut SplatRoot,
    page_footer: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let index = root.app.lookup.index();
    let editing_group = with_plan(root, |sessions, _, _, plan| {
        sessions.gv_editing_group_here(plan)
    })
    .unwrap_or(false);
    if editing_group {
        // The group being assembled takes the pane: the group editor, and on
        // the narrow Plan tab the page's messages keep their footer under it.
        let lines = if page_footer {
            with_plan(root, |sessions, settings, book, plan| {
                sessions.gv_session_footer(settings, book, plan)
            })
            .unwrap_or_default()
        } else {
            Vec::new()
        };
        let footer = footer::lines(
            "plan-footer",
            &plan_scope(),
            lines,
            super::session::on_session_press(),
            cx,
        );
        let editor = crate::gui::pages::encounters::render_group_in_plan(root, window, cx);
        return pane(editor, footer, None);
    }
    // The last frame's measures feed this frame's fold.
    let probes = root.pages.sessions.plan.probes.clone();
    let last = {
        let mut probes = probes.borrow_mut();
        probes.then = std::mem::take(&mut probes.now);
        probes.then.clone()
    };
    if let Some((viewport, rows, next)) = last.fold() {
        let changed = root
            .app
            .sessions
            .gv_fold_measure(last.folded, viewport, rows, next);
        if changed {
            cx.notify();
        }
    }
    let Some(mut view) = with_plan(root, |sessions, _, book, plan| {
        sessions.gv_plan(book, plan, index.as_deref())
    }) else {
        return div().into_any_element();
    };
    // Each moving row's menu button keyboard, by the row: kept from frame to frame, so a row
    // that moved keeps it at its new place; the row a move or its Undo moved takes it now.
    let orders = std::mem::take(&mut view.orders);
    let state = &mut root.pages.sessions.plan;
    let mut kept = std::mem::take(&mut state.row_focus);
    let focus: Vec<Option<gpui::FocusHandle>> = orders
        .iter()
        .map(|order| {
            let row = order.as_ref()?.row.clone();
            let handle = kept
                .remove(&row)
                .or_else(|| state.row_focus.get(&row).cloned())
                .unwrap_or_else(|| cx.focus_handle());
            state.row_focus.insert(row, handle.clone());
            Some(handle)
        })
        .collect();
    if let Some(row) = root.app.sessions.gv_take_plan_row_focus()
        && let Some(handle) = root.pages.sessions.plan.row_focus.get(&row)
    {
        window.focus(handle, cx);
    }
    {
        let mut probes = probes.borrow_mut();
        probes.now.rows = vec![None; view.rows.len()];
        probes.now.details = vec![px(0.0); view.rows.len()];
        probes.now.folded = view.folded;
    }
    let mut lines = rest_lines(root);
    lines.extend(
        with_plan(root, |sessions, settings, book, plan| {
            sessions.gv_plan_footer(settings, book, plan, index.as_deref(), page_footer)
        })
        .unwrap_or_default(),
    );
    let on_press: footer::OnPress = Rc::new(|root, press, _, _| {
        if let crate::sessions::page::SessionAct::Outside(code) = press.id {
            if let Some(pressed) = crate::rests::RestPress::from_code(code) {
                let ctx = root.ctx.clone();
                root.app.rest_press(pressed, press.ticket, &ctx);
            }
            return;
        }
        with_plan(root, |sessions, _, book, plan| {
            sessions.gv_plan_press(press, book, plan);
        });
    });
    let rest_blocked = root.app.plan_rest_blocker();
    let footer = footer::lines("plan-footer", &plan_scope(), lines, on_press, cx);
    let travel = travel_block(root, window, cx);
    let fight = fight_block(root, last.width, window, cx);
    let scroll = root.pages.sessions.plan.scroll.clone();
    // A new session is for prep: the keyboard starts at the Add strip's Fight.
    let fight_focus = root
        .pages
        .sessions
        .add_fight_focus
        .get_or_insert_with(|| cx.focus_handle())
        .clone();
    if root.app.sessions.gv_take_plan_focus() {
        window.focus(&fight_focus, cx);
    }
    let menus = [
        add_menu(root, AddMenu::FIGHT, &view, Some(&fight_focus), window, cx),
        add_menu(root, AddMenu::GROUP, &view, None, window, cx),
    ];
    let body = body(
        view,
        (orders, focus),
        Strip {
            menus,
            rest_blocked,
        },
        Opened { travel, fight },
        Measures {
            probes: &probes,
            scroll: &scroll,
            width: last.width,
        },
        window,
        cx,
    );
    pane(body, footer, Some(&probes))
}

/// The Undo scope of the plan's pane (`kit::undo_key`).
fn plan_scope() -> kit::UndoScope {
    kit::UndoScope::new("session-plan")
}

/// The plan's pane: its body, and its message footer under a rule when it has lines. With
/// `probes`, the plan's rows wrote their measures this frame (the fold's probe draws last).
fn pane(
    body: AnyElement,
    footer: Vec<AnyElement>,
    probes: Option<&Rc<RefCell<Probes>>>,
) -> AnyElement {
    let c = colors();
    // The pane's probe draws last: after every row wrote its measure, a frame that measured
    // other heights or another width than the last asks for one more (until the fold settles).
    let pane_probe = probes.map(|probes| {
        let probes = probes.clone();
        canvas(
            move |bounds, window, _| {
                let mut probes = probes.borrow_mut();
                probes.now.pane = Some(bounds.size.height);
                if probes.now != probes.then {
                    window.refresh();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    });
    plan_scope()
        .surface(div())
        .flex()
        .flex_col()
        .size_full()
        .child(div().flex_1().min_h_0().child(body))
        .when(!footer.is_empty(), |pane| {
            pane.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(S)
                    .pt(S)
                    .border_t(theme::HAIRLINE_WIDTH)
                    .border_color(c.hairline)
                    .children(footer),
            )
        })
        .children(pane_probe)
        .into_any_element()
}

/// What the open rows show besides their fields: a journey's checks, a played fight's block.
struct Opened {
    travel: Option<(String, AnyElement)>,
    fight: Option<(String, AnyElement)>,
}

/// Where the rows write their measures, the plan's scroll, and the rows' width as last measured.
struct Measures<'a> {
    probes: &'a Rc<RefCell<Probes>>,
    scroll: &'a ScrollHandle,
    width: Option<Pixels>,
}

fn body(
    view: PlanView,
    (orders, focus): (Vec<Option<RowOrder>>, Vec<Option<gpui::FocusHandle>>),
    strip: Strip,
    mut opened: Opened,
    measures: Measures<'_>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let probes = measures.probes;
    let heading = plan_heading(&view, cx);
    let strip = add_strip(&view, strip, cx);
    let primary_free = std::cell::Cell::new(view.primary_free);
    let mut rows: Vec<AnyElement> = Vec::new();
    let any = !view.rows.is_empty();
    // The reveal after an add or an act: the row after its target, or the target when it is
    // the last (`Reveal`); and an event row just opened, at the plan's top.
    let count = view.rows.len();
    let target = view.reveal.as_ref().and_then(|target| {
        view.rows
            .iter()
            .position(|row| matches!(row, PlanRow::Event(event) if event.id == *target))
            .map(|at| (at + 1).min(count - 1))
    });
    for (at, row) in view.rows.into_iter().enumerate() {
        let (kind, top) = match &row {
            PlanRow::Scene(_) => (RowKind::Scene, false),
            PlanRow::Fight(fight) if fight.position == 0 => (RowKind::NextFight, false),
            PlanRow::Event(event) => (
                RowKind::Other,
                view.reveal_open.as_deref() == Some(event.id.as_str()),
            ),
            _ => (RowKind::Other, false),
        };
        let order = orders.get(at).and_then(Option::as_ref);
        let moves = RowMoves {
            up: order.and_then(RowOrder::up),
            down: order.and_then(RowOrder::down),
            focus: focus.get(at).cloned().flatten(),
        };
        let element = match row {
            PlanRow::Event(row) => {
                let block = opened
                    .travel
                    .take_if(|(journey, _)| *journey == row.id)
                    .or_else(|| opened.fight.take_if(|(event, _)| *event == row.id))
                    .map(|(_, block)| block);
                event_row(
                    (at, row),
                    moves,
                    block,
                    (probes, at),
                    &primary_free,
                    window,
                    cx,
                )
            }
            PlanRow::Fight(row) => fight_row(
                row,
                moves,
                &primary_free,
                &view.fight_blocked,
                (probes, at, measures.width),
                window,
                cx,
            ),
            PlanRow::Group(row) => group_row(row, &view.group_blocked, cx),
            PlanRow::Many(row) => {
                let blocked = row.remove_blocked(&view.group_blocked);
                many_row(row, moves, blocked, cx)
            }
            PlanRow::Scene(row) => {
                scene_row(row, moves, &view.fight_blocked, measures.width, window, cx)
            }
        };
        let element = ordered(element, at, order, cx);
        let element = probed(element, probes, move |probe, bounds| {
            if let Some(row) = probe.rows.get_mut(at) {
                *row = Some((kind, bounds.size.height));
            }
        });
        let align = if top {
            Some(kit::reveal::Align::Top)
        } else {
            (target == Some(at)).then_some(kit::reveal::Align::Least)
        };
        rows.push(match align {
            Some(align) => div()
                .relative()
                .w_full()
                .child(element)
                .child(reveal_head(probes, at, align))
                .into_any_element(),
            None => element,
        });
    }
    let empty = (!any).then(|| {
        kit::empty_state(
            icons::SESSIONS,
            "Nothing planned yet",
            "A plan holds tonight’s fights, groups, scenes and events. Use Add to plan one.",
            None::<Div>,
        )
    });
    let scene = view
        .scene_field
        .map(|words| scene_field(words, view.scene_focus, view.scene_link_error, cx));
    let header = probed(
        div().flex().flex_col().child(heading).child(strip),
        probes,
        |probe, bounds| probe.header = Some(bounds.size.height),
    );
    let rows = probed(
        div().flex().flex_col().w_full().children(rows),
        probes,
        |probe, bounds| probe.width = Some(bounds.size.width),
    );
    kit::scroll::scroll_column_with(
        "session-plan",
        measures.scroll,
        div()
            .flex()
            .flex_col()
            .w_full()
            .pr(M)
            .child(header)
            .child(rows)
            .children(empty)
            .children(scene),
    )
    .into_any_element()
}

/// `Tonight 3`, and `N scenes` in the room after it while the scenes fold or the DM opened them:
/// the section caret and a link that opens the folded scenes in place and closes them again.
fn plan_heading(view: &PlanView, cx: &mut Context<SplatRoot>) -> AnyElement {
    let c = colors();
    let heading = kit::label(view.heading, view.count);
    let Some((count, folded)) = view.fold else {
        return heading.into_any_element();
    };
    let words = crate::design::count(count, "scene", "scenes");
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(L)
        .child(heading)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(XS)
                .child(kit::icon(
                    if folded { icons::NEXT } else { icons::DOWN },
                    Type::Body,
                    c.muted,
                ))
                .child(
                    kit::Link::new("plan-scene-fold", words)
                        .on_click(on(cx, PlanAct::SceneFold(folded))),
                ),
        )
        .into_any_element()
}

/// What the Add strip takes besides the plan's view: the Fight and Group menus, and why a rest
/// cannot go now while the Add of a rest is the party's (`Splat::plan_rest_blocker`).
struct Strip {
    menus: [AnyElement; 2],
    rest_blocked: Option<String>,
}

/// `Add`: Fight and Group (menus of what the campaign has), Scene, Long rest, and the rarer
/// kinds under `⋯`.
fn add_strip(
    view: &PlanView,
    Strip {
        menus: [fight, group],
        rest_blocked,
    }: Strip,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let blocked = view.add_blocked;
    let scene = kit::Button::quiet("plan-add-scene", "Scene")
        .icon(icons::CHECK_SQUARE)
        .name("Add a scene")
        .density(Density::Read)
        .on_click(on(cx, PlanAct::OpenScene));
    // A rest for the session being played is the party's rest, off with its reason.
    let rest_blocked: Option<SharedString> = blocked
        .map(SharedString::new_static)
        .or(rest_blocked.map(SharedString::from));
    let rest = kit::Button::quiet("plan-add-long-rest", Kind::LongRest.word())
        .icon(bridge_icon(Kind::LongRest))
        .name("Add Long rest")
        .density(Density::Read)
        .blocked(rest_blocked.clone())
        .on_click(on(cx, PlanAct::Add(Kind::LongRest)));
    let mut more = kit::MenuButton::new(
        "plan-add-more",
        kit::Button::quiet("plan-add-more-button", "")
            .icon(icons::EXPAND)
            .name("More to add")
            .density(Density::Read),
    );
    for kind in [Kind::Day, Kind::ShortRest, Kind::Travel, Kind::Event] {
        let blocked = if kind == Kind::ShortRest {
            rest_blocked.clone()
        } else {
            blocked.map(SharedString::new_static)
        };
        more = more.item(
            kit::MenuItem::new(kind.word())
                .icon(bridge_icon(kind))
                .blocked(blocked)
                .on_click(on(cx, PlanAct::Add(kind))),
        );
    }
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .py(XS)
        .child(kit::text(Type::Small, c.muted, "Add").pr(XS))
        .child(fight)
        .child(group)
        .child(scene)
        .child(rest)
        .child(more)
        .into_any_element()
}

/// One of the Add strip's menus.
pub(super) struct AddMenu {
    group: bool,
    id: &'static str,
    word: &'static str,
    /// The list of names' accessible name.
    list: &'static str,
    icon: &'static str,
    name: &'static str,
    new: &'static str,
    find: &'static str,
}

impl AddMenu {
    const FIGHT: Self = Self {
        group: false,
        id: "plan-add-fight",
        word: "Fight",
        list: "Fights",
        icon: icons::ENCOUNTERS,
        name: "Add a fight",
        new: "New encounter",
        find: "Find a fight",
    };
    const GROUP: Self = Self {
        group: true,
        id: "plan-add-group",
        word: "Group",
        list: "Groups",
        icon: icons::GROUP,
        name: "Add a group",
        new: "New group",
        find: "Find a group",
    };
}

/// The menu's width.
const MENU_WIDTH: gpui::Pixels = gpui::px(240.0);

/// An Add menu: the new one first, in a fixed place, with its reason under it
/// when it is blocked; a search once the campaign has more than `FIGHT_SEARCH_FROM`; then the
/// campaign's, those that hold the search's words, in a list that scrolls.
fn add_menu(
    root: &mut SplatRoot,
    menu: AddMenu,
    view: &PlanView,
    focus: Option<&gpui::FocusHandle>,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let group = menu.group;
    let menu_id = id(menu.id);
    // The search takes the keyboard once, as the menu opens.
    let open = kit::menu::is_open(&menu_id, window, cx);
    let was_open = std::mem::replace(
        &mut root.pages.sessions.add_menu_open[usize::from(group)],
        open,
    );
    let mut trigger = kit::Button::quiet(id(format!("{}-button", menu.id)), menu.word)
        .icon(menu.icon)
        .name(menu.name)
        .density(Density::Read);
    if let Some(focus) = focus {
        trigger = trigger.focus_handle(focus);
    }
    if !open {
        return kit::Popover::new(menu_id, trigger, div()).into_any_element();
    }
    let blocked = if group {
        &view.group_blocked
    } else {
        &view.fight_blocked
    };
    let at = usize::from(group);
    // The picker's search and list (`kit::picker::Hosted`), made new as the menu opens, so its
    // words start empty. It reads the lists from its own small view (`AddView`), which this
    // frame gives the plan view's lists. A pick is of the row's file, decided at once against
    // the newest lists (`gv_menu_choose`): a refusal keeps the menu, its words and its rows, and
    // the picker shows why.
    if !was_open || root.pages.sessions.add_menu[at].is_none() {
        let names = cx.new(|_| AddView { names: None });
        let host = cx.weak_entity();
        let picker = kit::picker::Hosted::new(
            id(format!("{}-picker", menu.id)),
            menu.list,
            (AddChoices { group }, names.clone()),
            None,
            move |_: &mut AddView, pick, window, cx| {
                let kit::picker::Pick::Row(file) = pick else {
                    return kit::Answer::Took;
                };
                let answer = host.update(cx, |root, cx| {
                    cx.notify();
                    with_plan(root, |sessions, _, _, plan| {
                        sessions.gv_menu_choose(group, &file, plan)
                    })
                });
                match answer {
                    Ok(Some(Err(why))) => kit::Answer::Refused(why.into()),
                    Ok(Some(Ok(()))) | Ok(None) | Err(_) => {
                        kit::menu::close_open_popup(window, cx);
                        kit::Answer::Took
                    }
                }
            },
            cx,
        );
        root.pages.sessions.add_menu[at] = Some((names, picker));
    }
    let Some((names, picker)) = root.pages.sessions.add_menu[at].clone() else {
        return kit::Popover::new(menu_id, trigger, div()).into_any_element();
    };
    let menus = std::sync::Arc::clone(&view.menus);
    names.update(cx, |names, cx| {
        if names
            .names
            .as_ref()
            .is_none_or(|names| names.revision() != menus.revision())
        {
            names.names = Some(menus);
            cx.notify();
        }
    });
    let new_act = if group {
        PlanAct::NewGroup
    } else {
        PlanAct::NewFight
    };
    let mut content = div().flex().flex_col().min_w(MENU_WIDTH).child(
        kit::Button::quiet(id(format!("{}-new", menu.id)), menu.new)
            .icon(icons::ADD)
            .density(Density::Read)
            .blocked(blocked.clone())
            .on_click(cx.listener(move |root, _, window, cx| {
                act(root, new_act.clone());
                kit::menu::close_open_popup(window, cx);
                cx.notify();
            })),
    );
    if let Some(note) = blocked {
        content =
            content.child(kit::text(Type::Small, c.muted, note.clone()).pl(S + theme::ICON_SLOT));
    }
    // A search once the menu lists more than a page of names; the list, rows in view only.
    if view.menus.choices(group).len() > crate::sessions::page::FIGHT_SEARCH_FROM {
        content = content.child(div().py(XS).w(MENU_WIDTH).child(picker.field(
            menu.find,
            open && !was_open,
            cx,
        )));
    }
    if let Some(list) = picker.list(cx) {
        content = content.child(kit::rule().my(XS)).child(list);
    }
    kit::Popover::new(menu_id, trigger, content).into_any_element()
}

/// An Add menu's picker: the view it reads, and the picker.
pub(in crate::gui::pages) type AddPicker = (
    gpui::Entity<AddView>,
    kit::picker::Hosted<AddView, AddChoices>,
);

/// The lists an Add menu's picker reads (`AddChoices`): the plan view's, as the last frame gave
/// them.
pub(in crate::gui::pages) struct AddView {
    names: Option<std::sync::Arc<crate::sessions::page::gpui_facade::AddNames>>,
}

/// An Add menu's rows: the campaign's fights, or its groups (`AddNames`), each by its file; two of
/// one name show their files.
pub(in crate::gui::pages) struct AddChoices {
    group: bool,
}

impl kit::PickerSource<AddView> for AddChoices {
    type Key = AddFile;
    type Matches = Option<splat_content::matching::choices::Found>;
    type Revision = Option<crate::design::memo::Revision>;

    fn revision(&self, view: &AddView) -> Self::Revision {
        view.names.as_ref().map(|names| names.revision())
    }

    fn find(&self, view: &AddView, words: &str) -> Self::Matches {
        let names = view.names.as_ref()?;
        Some(names.choices(self.group).find(words, &[]))
    }

    fn count(&self, found: &Self::Matches) -> usize {
        found
            .as_ref()
            .map_or(0, splat_content::matching::choices::Found::len)
    }

    fn rows(
        &self,
        view: &AddView,
        found: &Self::Matches,
        range: std::ops::Range<usize>,
    ) -> Vec<kit::PickerRow<AddFile>> {
        let (Some(names), Some(found)) = (view.names.as_ref(), found) else {
            return Vec::new();
        };
        names
            .choices(self.group)
            .rows(found, range)
            .into_iter()
            .map(|row| kit::PickerRow {
                key: row.key,
                words: row.words.into(),
                detail: row.detail.and_then(|detail| match detail {
                    splat_content::matching::choices::ChoiceDetail::File(path) => {
                        Some(kit::picker::Detail::Path(path.into()))
                    }
                    splat_content::matching::choices::ChoiceDetail::Place(_) => None,
                }),
            })
            .collect()
    }

    fn position(&self, view: &AddView, found: &Self::Matches, key: &AddFile) -> Option<usize> {
        let names = view.names.as_ref()?;
        names.choices(self.group).position(found.as_ref()?, key)
    }
}

/// A Timeline kind's icon in the plan.
fn bridge_icon(kind: Kind) -> &'static str {
    crate::timeline::kind_icon(kind)
}

/// One row: a lead (chevron, box or icon), its title and second line, and its actions at the
/// right; a rule under it.
fn row_frame(
    lead: Option<AnyElement>,
    title: AnyElement,
    second: Option<AnyElement>,
    actions: Vec<AnyElement>,
    details: Option<(AnyElement, DetailsProbe<'_>)>,
) -> AnyElement {
    let c = colors();
    // The title's line holds the lead, the title and the actions; the second line and the
    // open row's details run under the title to the row's right edge.
    div()
        .flex()
        .flex_col()
        .w_full()
        .py(S)
        .border_b(theme::HAIRLINE_WIDTH)
        .border_color(c.hairline)
        .child(
            div()
                .flex()
                .flex_row()
                .items_start()
                .gap(S)
                .child(
                    div()
                        .w(theme::ICON_SLOT)
                        .flex_none()
                        .flex()
                        .justify_center()
                        .pt(XS)
                        .children(lead),
                )
                .child(div().flex_1().min_w_0().child(title))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(S)
                        .flex_none()
                        .children(actions),
                ),
        )
        .children(second.map(|second| div().pl(theme::ICON_SLOT + S).child(second)))
        .children(details.map(|(details, (probes, at))| {
            // The open row's details, which the fold counts apart from the closed row.
            probed(
                div().pl(theme::ICON_SLOT + S).pt(S).child(details),
                probes,
                move |probe, bounds| {
                    if let Some(details) = probe.details.get_mut(at) {
                        *details = bounds.size.height;
                    }
                },
            )
        }))
        .into_any_element()
}

/// A row's title as a link that opens or reads it.
fn title_link(
    id_words: String,
    words: String,
    click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    kit::Link::new(id(id_words), words)
        .wrap()
        .on_click(click)
        .into_any_element()
}

/// A scene's words: its links underlined (each opens its entry in Lookup), the rest plain.
fn scene_words(line: usize, words: &str, cx: &mut Context<SplatRoot>) -> AnyElement {
    let c = colors();
    let mut row = div().flex().flex_row().flex_wrap().items_center().gap_x(XS);
    let mut rest = words;
    let mut at = 0;
    while let Some(start) = rest.find("[[") {
        let Some(end) = rest[start..].find("]]") else {
            break;
        };
        for word in rest[..start].split_whitespace() {
            row = row.child(kit::text(Type::Body, c.text, word.to_owned()));
        }
        let inner = &rest[start + 2..start + end];
        let inside = splat::content::links::Inside::of(inner);
        let shown = inside.label.unwrap_or(inner);
        // A scene's link goes where every note's links go, by the one link rule, with its whole
        // target (its heading, a Timeline event's id): the card shows that place and the click
        // opens it.
        let to = kit::markdown::link_index_of(cx).map(|index| index.note_link(inside.target, None));
        let opens = to.clone().unwrap_or_else(|| Destination::Nothing {
            words: inside.target.to_owned(),
        });
        let link = kit::Link::object(
            id(format!("plan-scene-link-{line}-{at}")),
            shown.to_owned(),
            to,
        )
        .wrap()
        .on_click(on(cx, PlanAct::OpenLink(opens)));
        at += 1;
        rest = &rest[start + end + 2..];
        // Words that touch the link (`[[Varra]]:`) follow it with no gap, as the note has them.
        let touching = rest
            .find(char::is_whitespace)
            .unwrap_or(rest.len())
            .min(rest.find("[[").unwrap_or(rest.len()));
        if touching > 0 {
            row = row.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .child(link)
                    .child(kit::text(Type::Body, c.text, rest[..touching].to_owned())),
            );
            rest = &rest[touching..];
        } else {
            row = row.child(link);
        }
    }
    for word in rest.split_whitespace() {
        row = row.child(kit::text(Type::Body, c.text, word.to_owned()));
    }
    row.into_any_element()
}

fn small(words: impl Into<SharedString>) -> AnyElement {
    kit::text(Type::Small, colors().muted, words).into_any_element()
}

fn in_notes() -> AnyElement {
    let c = colors();
    kit::status(&kit::Status::new(icons::OK, "In notes", c.document.saved)).into_any_element()
}

/// A row's menu. Its element ids are by `key`, the row's own identity (an event's id, a plan
/// line's kind and place), never by its name: two rows of one name (a fight played tonight and
/// planned again) each keep their own menu.
fn row_menu(
    key: &str,
    name: &str,
    mut items: Vec<kit::MenuItem>,
    moves: &RowMoves,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let mut button = kit::Button::quiet(id(format!("plan-menu-button-{key}")), "")
        .icon(icons::EXPAND)
        .name(format!("More actions for {name}"))
        .density(Density::Read);
    if let Some(focus) = &moves.focus {
        button = button.track(focus);
    }
    // `Move up` and `Move down` before the row's removal, which stays last.
    let at = items.len().saturating_sub(1);
    let move_items = [
        (moves.up.clone(), "Move up", icons::UP),
        (moves.down.clone(), "Move down", icons::DOWN),
    ]
    .into_iter()
    .filter_map(|(plan_move, words, icon)| {
        let plan_move = plan_move?;
        Some(
            kit::MenuItem::new(words)
                .icon(icon)
                .key(order_key_words(if plan_move.up() {
                    OrderKey::Up
                } else {
                    OrderKey::Down
                }))
                .on_click(on(cx, PlanAct::Move(plan_move))),
        )
    })
    .collect::<Vec<_>>();
    items.splice(at..at, move_items);
    let mut menu = kit::MenuButton::new(id(format!("plan-menu-{key}")), button);
    for item in items {
        menu = menu.item(item);
    }
    menu.into_any_element()
}

/// What a key of a plan row does: it moves the row (`Sessions::move_plan_row`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OrderKey {
    Up,
    Down,
}

/// The keys of a plan row while it holds the keyboard (its menu button, its links, its box):
/// the Keys panel lists them, the row acts on them (`ordered`), and its menu shows them.
pub(crate) const ORDER_KEYS: &[kit::KeyRow<OrderKey>] = &[
    kit::KeyRow {
        action: OrderKey::Up,
        chords: &[kit::Chord::Alt("up")],
        words: "Move the row up in the plan",
    },
    kit::KeyRow {
        action: OrderKey::Down,
        chords: &[kit::Chord::Alt("down")],
        words: "Move the row down in the plan",
    },
];

/// A row key's words, as its menu item shows them.
fn order_key_words(key: OrderKey) -> String {
    ORDER_KEYS
        .iter()
        .find(|row| row.action == key)
        .map(kit::KeyRow::keys)
        .unwrap_or_default()
}

/// What a drag of a plan row carries: its order (its identity and its place in its part).
#[derive(Clone)]
struct RowDrag {
    order: RowOrder,
}

/// A row in the plan's order (`RowOrder`): `Alt+Up` and `Alt+Down` while it holds the keyboard,
/// a drag of it (`kit::drag`), and a drop of another row of its part on it, which puts that
/// row in its place. One function does each (`PlanAct::Move`). A row with no order is as it was.
fn ordered(
    element: AnyElement,
    at: usize,
    order: Option<&RowOrder>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let Some(order) = order else {
        return element;
    };
    let keys = order.clone();
    let row = div()
        .id(id(format!("plan-order-{at}")))
        .w_full()
        .on_key_down(cx.listener(move |root, event: &gpui::KeyDownEvent, _, cx| {
            let keystroke = &event.keystroke;
            let ctrl = keystroke.modifiers.secondary(cx);
            let plan_move =
                match kit::key_table::find(ORDER_KEYS, &keystroke.key, keystroke.modifiers, ctrl) {
                    Some(OrderKey::Up) => keys.up(),
                    Some(OrderKey::Down) => keys.down(),
                    None => return,
                };
            cx.stop_propagation();
            if let Some(plan_move) = plan_move {
                act(root, PlanAct::Move(plan_move));
                cx.notify();
            }
        }))
        .child(element);
    let ghost = kit::drag::Ghost::new(icons::DRAG, order.name.clone());
    let row = kit::drag::source(
        row,
        Some((
            RowDrag {
                order: order.clone(),
            },
            ghost,
        )),
    );
    let (accepts, mark, drop) = (order.clone(), order.clone(), order.clone());
    kit::drag::target(
        row,
        move |drag: &RowDrag, _: &gpui::App| drag.order.lands_on(&accepts),
        move |drag| {
            if drag.order.lands_after(&mark) {
                kit::drag::Mark::After
            } else {
                kit::drag::Mark::Before
            }
        },
        cx.listener(move |root: &mut SplatRoot, drag: &RowDrag, _, cx| {
            if let Some(plan_move) = drag.order.onto(&drop) {
                act(root, PlanAct::Move(plan_move));
                cx.notify();
            }
        }),
    )
    .into_any_element()
}

/// A row's place in the plan's order, as its menu offers it (`RowOrder`): `Move up` and
/// `Move down`, and its menu button's keyboard, which the row keeps when it moves.
#[derive(Default)]
struct RowMoves {
    up: Option<PlanMove>,
    down: Option<PlanMove>,
    focus: Option<gpui::FocusHandle>,
}

fn primary_or_secondary(
    free: &std::cell::Cell<bool>,
    words_id: String,
    words: &'static str,
) -> kit::Button {
    if free.replace(false) {
        kit::Button::primary(id(words_id), words)
    } else {
        kit::Button::secondary(id(words_id), words)
    }
}

fn event_row(
    (at, row): (usize, EventRow),
    moves: RowMoves,
    checks: Option<AnyElement>,
    probe: (&Rc<RefCell<Probes>>, usize),
    primary_free: &std::cell::Cell<bool>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let EventRow {
        id: event,
        icon: _,
        label,
        facts,
        summary,
        warning,
        restores,
        open,
        running,
        saved,
        saved_fight,
        ended,
        listed,
        linked,
        reference,
        rolls,
        details,
    } = row;
    let lead = kit::IconButton::new(
        id(format!("plan-event-open-{event}")),
        if open { icons::DOWN } else { icons::NEXT },
        if open { "Close" } else { "Open" },
    )
    .on_click(on(cx, PlanAct::ToggleEvent(event.clone())))
    .into_any_element();
    let title = title_link(
        format!("plan-event-{event}"),
        label.clone(),
        on(cx, PlanAct::ToggleEvent(event.clone())),
    );
    let second = {
        let mut line = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_baseline()
            .gap_x(XS);
        // The facts first (the day, the kind, the length, the place), a warning in its tone.
        match warning
            .as_deref()
            .and_then(|w| facts.find(w).map(|i| (i, w.len())))
        {
            Some((start, len)) => {
                line = line
                    .child(small(facts[..start].to_owned()))
                    .child(kit::text(
                        Type::Small,
                        c.result.warning,
                        facts[start..start + len].to_owned(),
                    ))
                    .child(small(facts[start + len..].to_owned()));
            }
            None if !facts.is_empty() => line = line.child(small(facts.clone())),
            None => {}
        }
        // Then the state: an open run's leads back to it.
        if !summary.is_empty() && !facts.is_empty() {
            line = line.child(small("·"));
        }
        if running {
            line = line.child(
                kit::Button::quiet(id(format!("plan-back-{event}")), summary.clone())
                    .plain()
                    .on_click(on(cx, PlanAct::BackToRun)),
            );
        } else if !summary.is_empty() {
            line = line.child(small(summary.clone()));
        }
        if let Some(status) = restores {
            if !summary.is_empty() || !facts.is_empty() {
                line = line.child(small("·"));
            }
            line = line.child(kit::status(&kit::Status::of(&status)));
        }
        line.into_any_element()
    };
    let mut actions = Vec::new();
    if let Some(saved) = saved {
        let mut items = Vec::new();
        if let Some(path) = saved_fight {
            items.push(
                kit::MenuItem::new("Start a new run").on_click(on(cx, PlanAct::StartFight(path))),
            );
        }
        if let Some(run) = saved.id {
            items.push(
                kit::MenuItem::new("Delete the saved run")
                    .on_click(on(cx, PlanAct::DeleteRun(run))),
            );
        }
        items.push(
            kit::MenuItem::new("Delete event")
                .on_click(on(cx, PlanAct::RemoveEvent(event.clone()))),
        );
        actions.push(
            primary_or_secondary(primary_free, format!("plan-resume-{event}"), "Resume")
                .icon(icons::RUN)
                .name(format!("Resume: {label}"))
                .density(Density::Read)
                .on_click(on(cx, PlanAct::Resume(saved.path.clone())))
                .into_any_element(),
        );
        actions.push(row_menu(
            &format!("event-{event}"),
            &label,
            items,
            &moves,
            cx,
        ));
    } else {
        if let Some(run) = ended {
            actions.push(if listed {
                in_notes()
            } else {
                kit::Button::quiet(id(format!("plan-rewards-{event}")), "Add rewards")
                    .name(format!("Add rewards: {label}"))
                    .density(Density::Read)
                    .on_click(on(cx, PlanAct::AddRewards(event.clone(), run)))
                    .into_any_element()
            });
        }
        if let Some(link) = reference {
            actions.push(if linked {
                in_notes()
            } else {
                kit::Button::quiet(id(format!("plan-add-notes-{event}")), "Add to notes")
                    .name(format!("Add to notes: {label}"))
                    .density(Density::Read)
                    .on_click(on(cx, PlanAct::AddToNotes(link)))
                    .into_any_element()
            });
        }
        let mut items = Vec::new();
        if rolls {
            items.push(
                kit::MenuItem::new("Roll for encounters")
                    .on_click(on(cx, PlanAct::RollForEncounters(event.clone()))),
            );
        }
        items.push(
            kit::MenuItem::new("Delete event")
                .blocked(running.then_some("This run is open. Close it first."))
                .on_click(on(cx, PlanAct::RemoveEvent(event.clone()))),
        );
        actions.push(row_menu(
            &format!("event-{event}"),
            &label,
            items,
            &moves,
            cx,
        ));
    }
    let details = details.map(|details| {
        (
            event_details(at, &event, details, checks, window, cx),
            probe,
        )
    });
    row_frame(Some(lead), title, Some(second), actions, details)
}

/// The open journey's checks block (`travel_block`): **How long** with its range or help, then
/// the Timeline's checks view in the plan's hands (`timeline::checks::Host::Plan`). `None`
/// when the open row is not a journey.
fn travel_block(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<(String, AnyElement)> {
    use crate::gui::pages::timeline::checks::{Host, render_in};
    let index = root.app.lookup.index();
    let view = with_plan(root, |sessions, _, book, plan| {
        sessions.gv_travel(book, plan, index.as_deref())
    })
    .flatten()?;
    let tables = index
        .map(|index| index.loot_sources().tables.clone())
        .unwrap_or_default();
    let (typed, commit, blur) = (view.id.clone(), view.id.clone(), view.id.clone());
    let length = kit::TextField::new(
        id(format!("plan-travel-length-{}", view.id)),
        view.length.clone(),
    )
    .name("How long")
    .focus(view.focus_length)
    .on_change(cx.listener(move |root, words: &str, _, cx| {
        let book = &mut root.app.timeline;
        if let Some(event) = book.events().iter().find(|e| e.id == typed).cloned() {
            book.length.type_words(&event, words);
        }
        cx.notify();
    }))
    .on_enter(crate::gui::pages::trackers::act(cx, move |root| {
        crate::timeline::checks::commit_length(&mut root.app.timeline, &commit);
    }))
    .on_blur(crate::gui::pages::trackers::act(cx, move |root| {
        crate::timeline::checks::commit_length(&mut root.app.timeline, &blur);
    }));
    let block = render_in(
        root,
        Host::Plan,
        &view.id,
        view.index,
        (&view.length, view.start),
        (&tables, &|name: &str| view.plan.get(name)),
        window,
        cx,
    );
    let element = div()
        .flex()
        .flex_col()
        .pt(XS)
        .child(kit::field(
            "How long",
            view.help.map(Into::into),
            None,
            length,
        ))
        .child(block)
        .into_any_element();
    Some((view.id, element))
}

/// The open event's fields: Title and Notes (or a played fight's lines and Where), a long
/// rest's ruling, and `Timeline`. A journey's checks come first, under its row.
fn event_details(
    _at: usize,
    event: &str,
    details: crate::sessions::page::gpui_facade::EventDetails,
    checks: Option<AnyElement>,
    _window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let mut column = div().flex().flex_col().gap(XS);
    if details.fight.is_some() {
        // How the fight ended (`fight_block`), or, while it runs, where its HP will show.
        column = if details.running {
            column.child(kit::text(
                Type::Small,
                c.muted,
                "This fight is running. Its final HP shows here when it ends.",
            ))
        } else {
            column.children(checks)
        };
        let place = {
            let event = event.to_owned();
            kit::TextField::new(id(format!("plan-event-place-{event}")), details.place)
                .name("Where")
                .on_change(cx.listener(move |root, words: &str, _, cx| {
                    act(root, PlanAct::EventPlace(event.clone(), words.to_owned()));
                    cx.notify();
                }))
        };
        column = column.child(kit::field("Where", None, None, place));
    } else {
        column = column.children(checks);
        let title = {
            let event = event.to_owned();
            kit::TextField::new(id(format!("plan-event-title-{event}")), details.title)
                .name("Title")
                .on_change(cx.listener(move |root, words: &str, _, cx| {
                    act(root, PlanAct::EventTitle(event.clone(), words.to_owned()));
                    cx.notify();
                }))
        };
        let notes = {
            let event = event.to_owned();
            kit::TextEditor::new(id(format!("plan-event-notes-{event}")), details.notes)
                .name("Notes on this event")
                .rows(2)
                .on_change(cx.listener(move |root, words: &str, _, cx| {
                    act(root, PlanAct::EventNotes(event.clone(), words.to_owned()));
                    cx.notify();
                }))
        };
        column = column
            .child(kit::field("Title", None, None, title))
            .child(kit::field("Notes", None, None, notes));
        if let Some(restores) = details.rest {
            let status = crate::timeline::page::long_rest_status(restores);
            column = column.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(L)
                    .child(kit::status(&kit::Status::of(&status)))
                    .child(
                        kit::Button::quiet(
                            id(format!("plan-rest-ruling-{event}")),
                            if restores {
                                "Mark not at full"
                            } else {
                                "Mark everyone at full"
                            },
                        )
                        .density(Density::Read)
                        .on_click(on(cx, PlanAct::RestRuling(event.to_owned(), !restores))),
                    ),
            );
        }
    }
    // A played fight's block has its own `Timeline` among its links.
    let timeline = (details.fight.is_none()).then(|| {
        // A link under the open row that goes to another page.
        kit::Link::new(id(format!("plan-event-timeline-{event}")), "Timeline")
            .on_click(on(cx, PlanAct::OpenEventOnTimeline(event.to_owned())))
    });
    column.children(timeline).into_any_element()
}

/// The open played fight's block (`fight_block`): its players' final HP in the party's order,
/// two or three to a line, each with its whole line on hover; `Log · Whole run · Timeline`; and
/// the Log, newest first, one line an entry cut at a whole word, with what Whole run has more.
fn fight_block(
    root: &mut SplatRoot,
    width: Option<Pixels>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<(String, AnyElement)> {
    use crate::gui::pages::trackers::measure;
    use crate::sessions::page::gpui_facade::FightBlockView;
    let (event, view) = with_plan(root, |sessions, _, book, plan| {
        sessions.gv_fight_block(book, plan)
    })
    .flatten()?;
    let c = colors();
    let (cells, path, log) = match view {
        FightBlockView::Fault(line) => {
            let lines = kit::messages::lines(
                id(format!("plan-fight-fault-{event}")),
                &plan_scope(),
                vec![line],
                |_: &kit::messages::Pressed<()>, _: &mut Window, _: &mut gpui::App| {},
            );
            return Some((
                event,
                div().flex().flex_col().children(lines).into_any_element(),
            ));
        }
        FightBlockView::Ended { cells, path, log } => (cells, path, log),
    };
    // The details' room: the rows' width, less the row's lead and its gap.
    let room = width.map_or(theme::FORM_WIDTH, |width| width - theme::ICON_SLOT - S);
    let words = |cell: &crate::sessions::page::gpui_facade::FightCell| {
        let known = |n: Option<i64>| n.map_or_else(|| "?".to_owned(), |n| n.to_string());
        (
            cell.first.clone(),
            format!(
                " {}",
                crate::design::fraction(known(cell.hp), known(cell.max))
            ),
            (cell.temp > 0).then(|| format!(" {}", crate::design::temp_hp_text(cell.temp))),
        )
    };
    let widest = cells
        .iter()
        .map(|cell| {
            let (first, hp, temp) = words(cell);
            measure::width(
                window,
                Type::Small,
                &format!("{first}{hp}{}", temp.unwrap_or_default()),
            )
        })
        .fold(px(0.0), Pixels::max);
    let across = if widest * 3.0 + S * 2.0 <= room { 3 } else { 2 };
    let cell_width = (room - S * (across - 1) as f32) / across as f32;
    let grid = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap_x(S)
        .gap_y(XS)
        .children(cells.iter().enumerate().map(|(at, cell)| {
            let (first, hp, temp) = words(cell);
            let state = crate::design::hp_state(cell.hp, cell.max);
            let cell_div = div()
                .id(id(format!("plan-fight-cell-{event}-{at}")))
                .w(cell_width)
                .min_h(Type::Small.line())
                .flex()
                .flex_row()
                .flex_wrap()
                .child(kit::text(Type::Small, c.muted, first))
                .child(kit::text(Type::Small, kit::hp::hp_color(state), hp))
                .children(temp.map(|temp| kit::text(Type::Small, c.hp.temp, temp)))
                .tooltip(kit::tooltip::tip(cell.detail.clone().into()));
            kit::target(cell_div, cell.detail.clone())
        }));
    let dot = || kit::text(Type::Small, c.muted, "·");
    let mut links = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_x(XS)
        .child(
            kit::Link::new(id(format!("plan-fight-log-{event}")), "Log")
                .on_click(on(cx, PlanAct::FightLog)),
        )
        .child(dot());
    let whole = kit::Link::new(id(format!("plan-fight-run-{event}")), "Whole run");
    links = links.child(match path {
        Some(path) => whole.on_click(on(cx, PlanAct::WholeRun(path))),
        None => whole,
    });
    links = links.child(dot()).child(
        kit::Link::new(id(format!("plan-fight-timeline-{event}")), "Timeline")
            .on_click(on(cx, PlanAct::OpenEventOnTimeline(event.clone()))),
    );
    let mut block = div().flex().flex_col().gap(XS).child(grid).child(links);
    if let Some(log) = log {
        // A capped block, not a scroll column of its own: the plan is the scroll column.
        let fits = crate::sessions::page::gpui_facade::log_room(f32::from(Type::Small.line()), 0.0);
        let mut rows: Vec<(String, String)> = log
            .iter()
            .take(fits)
            .map(|entry| {
                let whole = entry.replace(['\n', '\r'], " ");
                (measure::fit_words(window, Type::Small, &whole, room), whole)
            })
            .collect();
        let cut = rows.iter().any(|(shown, whole)| shown != whole);
        let notice = (log.len() > rows.len() || cut).then(|| {
            rows.truncate(fits - 1);
            crate::sessions::page::gpui_facade::log_notice(log.len() - rows.len())
        });
        for (at, (shown, whole)) in rows.into_iter().enumerate() {
            let line = div()
                .id(id(format!("plan-fight-log-{event}-{at}")))
                .child(kit::text(Type::Small, c.muted, shown.clone()).whitespace_nowrap());
            block = block.child(if shown == whole {
                line.into_any_element()
            } else {
                line.tooltip(kit::tooltip::tip(whole.into()))
                    .into_any_element()
            });
        }
        if let Some(notice) = notice {
            block = block.child(kit::text(Type::Small, c.muted, notice));
        }
    }
    Some((event, block.into_any_element()))
}

fn fight_row(
    row: FightRow,
    moves: RowMoves,
    primary_free: &std::cell::Cell<bool>,
    blocked: &Option<String>,
    (probes, at, width): (&Rc<RefCell<Probes>>, usize, Option<Pixels>),
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let (position, path, row_id) = (row.position, row.path.clone(), row.id);
    let lead = kit::IconButton::new(
        id(format!("plan-fight-open-{path}-{position}")),
        if row.open { icons::DOWN } else { icons::NEXT },
        if row.open { "Close" } else { "Open" },
    )
    .on_click(on(cx, PlanAct::TogglePlanned(path.clone())))
    .into_any_element();
    let title = title_link(
        format!("plan-fight-{path}-{position}"),
        row.name.clone(),
        on(cx, PlanAct::TogglePlanned(path.clone())),
    );
    // The roster and the difficulty as one line that wraps between words, its word strong
    // (`FightRow::second`, the encounter tile's too). The form never adds a line to the
    // roster's own: where it would, the party's size gives way first (`5 party`, the same on
    // every row).
    let with_party = match (&row.roster_with_party, width) {
        (Some(with_party), Some(width)) => {
            let room = width - theme::ICON_SLOT - S;
            let form: String = row
                .difficulty
                .iter()
                .map(|(part, _)| part.as_str())
                .collect();
            let lines = |words: &str| {
                crate::gui::pages::trackers::measure::lines(window, Type::Small, words, room)
            };
            let whole = format!("{with_party} · {}", form.trim_start_matches(" · "));
            lines(&whole) <= lines(with_party)
        }
        _ => false,
    };
    // A paused run of the fight says its state in place of the roster; the whole saved-run record
    // stays in Encounters.
    let second: AnyElement = match row.second(with_party) {
        SecondLine::State(state) => {
            kit::status(&kit::Status::new(icons::RUN, state, c.muted)).into_any_element()
        }
        SecondLine::Words { words, strong } => {
            let highlights = strong.into_iter().map(|range| {
                (
                    range,
                    gpui::HighlightStyle {
                        color: Some(c.text),
                        font_weight: Some(gpui::FontWeight::SEMIBOLD),
                        ..Default::default()
                    },
                )
            });
            div()
                .ty_small()
                .text_color(c.muted)
                .child(gpui::StyledText::new(words).with_highlights(highlights))
                .into_any_element()
        }
    };
    let FightRow {
        position,
        name,
        path,
        id: encounter,
        running,
        saved,
        open,
        ..
    } = row;
    let mut items = vec![
        kit::MenuItem::new("Remove from tonight")
            .on_click(on(cx, PlanAct::RemoveFight(position, name.clone()))),
    ];
    if let Some(saved) = &saved {
        items.push(
            kit::MenuItem::new("Start a new run")
                .blocked(blocked.clone())
                .on_click(on(cx, PlanAct::StartFight(path.clone()))),
        );
        if let Some(run) = saved.id {
            items.push(
                kit::MenuItem::new("Delete the saved run")
                    .blocked(blocked.clone())
                    .on_click(on(cx, PlanAct::DeleteRun(run))),
            );
        }
    }
    items.push(
        kit::MenuItem::new("Edit encounter").on_click(on(cx, PlanAct::EditEncounter(encounter))),
    );
    let mut actions = Vec::new();
    if !running {
        let (words, act_now) = match &saved {
            Some(saved) => ("Resume", PlanAct::Resume(saved.path.clone())),
            None => ("Start fight", PlanAct::StartFight(path.clone())),
        };
        actions.push(
            primary_or_secondary(primary_free, format!("plan-start-{path}-{position}"), words)
                .icon(icons::RUN)
                .name(format!("{words}: {name}"))
                .density(Density::Read)
                .blocked(blocked.clone())
                .on_click(on(cx, act_now))
                .into_any_element(),
        );
    }
    actions.push(row_menu(
        &format!("fight-{position}"),
        &name,
        items,
        &moves,
        cx,
    ));
    let details = open.then(|| {
        (
            // A link under the open row: it opens the encounter in Lookup.
            div()
                .flex()
                .child(
                    kit::Link::object(
                        id(format!("plan-read-encounter-{path}")),
                        "Read encounter",
                        kit::markdown::link_index_of(cx)
                            .and_then(|index| index.destination_of(row_id)),
                    )
                    .on_click(on(cx, PlanAct::ReadEntry(row_id))),
                )
                .into_any_element(),
            (probes, at),
        )
    });
    row_frame(Some(lead), title, Some(second), actions, details)
}

trait SmallText {
    fn ty_small(self) -> Self;
}

impl SmallText for Div {
    fn ty_small(self) -> Self {
        use theme::TypeExt;
        self.ty(Type::Small)
    }
}

fn group_row(row: GroupRow, blocked: &Option<String>, cx: &mut Context<SplatRoot>) -> AnyElement {
    let second_words = row.second();
    let GroupRow {
        position,
        name,
        path,
        summary: _,
        edit_word,
        joins_fight,
        warnings,
        problems,
        refused,
    } = row;
    let lead = kit::icon(icons::GROUP, Type::Body, colors().muted).into_any_element();
    let title = title_link(
        format!("plan-group-{path}"),
        name.clone(),
        on(cx, PlanAct::ReadGroup(path.clone())),
    );
    let mut second = div().flex().flex_col().gap(XS).child(small(second_words));
    for words in warnings.into_iter().chain(problems) {
        second = second.child(kit::Message::new(kit::Tone::Warning, words).small());
    }
    if let Some(reason) = refused {
        second = second.child(kit::Message::new(kit::Tone::Warning, reason).small());
    }
    let mut items = vec![
        kit::MenuItem::new("Remove from tonight")
            .blocked(blocked.clone())
            .on_click(on(cx, PlanAct::RemoveGroup(position, name.clone()))),
    ];
    if joins_fight && edit_word == "Edit group" {
        items.push(
            kit::MenuItem::new("Edit group")
                .blocked(blocked.clone())
                .on_click(on(cx, PlanAct::EditGroup(path.clone()))),
        );
    }
    let action = if joins_fight {
        kit::Button::quiet(id(format!("plan-group-join-{path}")), "Add to fight…")
            .icon(icons::ADD)
            .name(format!("Add {name} to fight"))
            .density(Density::Read)
            .on_click(on(cx, PlanAct::AddToFight))
    } else {
        kit::Button::quiet(id(format!("plan-group-edit-{path}")), edit_word)
            .name(format!("Edit group {name}"))
            .density(Density::Read)
            .blocked(blocked.clone())
            .on_click(on(cx, PlanAct::EditGroup(path.clone())))
    };
    row_frame(
        Some(lead),
        title,
        Some(second.into_any_element()),
        vec![
            action.into_any_element(),
            row_menu(
                &format!("group-{position}"),
                &name,
                items,
                &RowMoves::default(),
                cx,
            ),
        ],
        None,
    )
}

/// A line whose link names several files: its name with no link (no file is the one), and
/// the files under a warning (`ManyRow::words`). It acts on neither; the line can still go.
/// Its removal is held back only by `blocked` (`ManyRow::remove_blocked`).
fn many_row(
    row: ManyRow,
    moves: RowMoves,
    blocked: Option<String>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let lead = kit::icon(icons::WARN, Type::Body, c.result.warning).into_any_element();
    let title = kit::text(Type::Body, c.text, row.name.clone()).into_any_element();
    let mut second = div()
        .flex()
        .flex_col()
        .gap(XS)
        .child(kit::Message::new(kit::Tone::Warning, row.words()).small());
    for path in &row.paths {
        second = second.child(small(path.clone()));
    }
    let remove = if row.group {
        PlanAct::RemoveGroup(row.position, row.name.clone())
    } else {
        PlanAct::RemoveFight(row.position, row.name.clone())
    };
    let items = vec![
        kit::MenuItem::new("Remove from tonight")
            .blocked(blocked)
            .on_click(on(cx, remove)),
    ];
    row_frame(
        Some(lead),
        title,
        Some(second.into_any_element()),
        vec![row_menu(
            &format!("many-{}-{}", row.group, row.position),
            &row.name,
            items,
            &moves,
            cx,
        )],
        None,
    )
}

fn scene_row(
    row: SceneRow,
    moves: RowMoves,
    blocked: &Option<String>,
    width: Option<Pixels>,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let SceneRow {
        slot,
        line,
        done,
        words,
        detail,
        not_found,
        start,
        log,
        ..
    } = row;
    let plain = crate::sessions::plain_links(&words);
    // Its name says the scene's state and words (`Open: …`, `Done: …`).
    let state = if done { "Done" } else { "Open" };
    let lead = kit::Checkbox::new(id(format!("plan-scene-box-{line}-{plain}")), "", done)
        .name(format!("{state}: {plain}"))
        .on_click(on(cx, PlanAct::SceneTick(line)))
        .into_any_element();
    let title = scene_words(line, &words, cx);
    let second = if let Some(detail) = detail {
        Some(small(detail))
    } else if not_found {
        Some(kit::text(Type::Small, c.result.warning, "Not found").into_any_element())
    } else {
        None
    };
    let mut items = Vec::new();
    if start.is_some() {
        items.push(
            kit::MenuItem::new("Start fight")
                .icon(icons::RUN)
                .blocked(blocked.clone())
                .on_click(on(cx, PlanAct::SceneStart(line))),
        );
    }
    let mut actions = Vec::new();
    // A done scene's `Add to Log` stands on its row while the scene's words keep their line
    // breaks beside it, else it is a line of the row's menu (`log_keeps_rows`): no word moves for
    // it.
    let on_row = log && log_keeps_rows(window, &plain, width);
    if on_row {
        actions.push(
            kit::Button::quiet(id(format!("plan-scene-log-{line}")), "Add to Log")
                .name(format!("Add to Log: {plain}"))
                .density(Density::Read)
                .on_click(on(cx, PlanAct::SceneLog(line)))
                .into_any_element(),
        );
    } else if log {
        items.push(
            kit::MenuItem::new("Add to Log")
                .icon(icons::ADD)
                .on_click(on(cx, PlanAct::SceneLog(line))),
        );
    }
    items.push(
        kit::MenuItem::new("Remove from tonight")
            .icon(icons::REMOVE)
            .on_click(on(cx, PlanAct::SceneRemove(line))),
    );
    actions.push(row_menu(
        &format!("scene-{}-{}", slot.0, slot.1),
        &plain,
        items,
        &moves,
        cx,
    ));
    row_frame(Some(lead), title, second, actions, None)
}

/// Whether a done scene's words keep their line breaks with `Add to Log` beside the row's
/// menu, as they break beside the menu alone. Before the rows' width is measured it stays off
/// the row.
fn log_keeps_rows(window: &Window, plain: &str, width: Option<Pixels>) -> bool {
    use crate::gui::pages::trackers::measure;
    let Some(width) = width else {
        return false;
    };
    // The words' room beside the action place: the row less its lead, and the gaps.
    let room = width - theme::ICON_SLOT - S * 2.0;
    let menu = Density::Read.control();
    let log = measure::width(window, Type::Strong, "Add to Log") + S * 2.0;
    let breaks = |action: Pixels| measure::breaks(window, Type::Body, plain, room - action);
    breaks(menu + S + log) == breaks(menu)
}

/// The Scene field: `Plan a scene`, with Add and Cancel; and `Link a person or a place`, the
/// note editor's link picker over the same notes (`links::Notes`): a pick puts the note's link
/// at the end of the scene's words, so the scene's row links it.
fn scene_field(
    words: String,
    focus: bool,
    link_error: Option<String>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let entity = cx.entity().downgrade();
    let typed = words.clone();
    let link = kit::Picker::new(
        "plan-scene-link",
        "Link a person or a place",
        crate::gui::links::Notes,
        cx,
    )
    .placeholder("Link a person or a place")
    .search_name("Find a note")
    .create("Create")
    .on_pick(move |root, pick, _, cx| {
        match crate::gui::links::picked(root, pick) {
            Ok(link) => {
                let words = match typed.trim_end() {
                    "" => link,
                    typed => format!("{typed} {link}"),
                };
                act(root, PlanAct::SceneWords(words));
            }
            // The typed words stay; the reason shows beside the field.
            Err(error) if !error.is_empty() => act(root, PlanAct::SceneLinkFailed(error)),
            Err(_) => {}
        }
        cx.notify();
        kit::Answer::Took
    });
    let field = kit::TextField::new("plan-scene-field", words)
        .focus(focus)
        .name("Plan a scene: words, a person or a place")
        .placeholder("Plan a scene")
        .on_change(cx.listener(|root, words: &str, _, cx| {
            act(root, PlanAct::SceneWords(words.to_owned()));
            cx.notify();
        }))
        .on_enter(move |_, cx| {
            let _ = entity.update(cx, |root, cx| {
                act(root, PlanAct::SceneAdd);
                cx.notify();
            });
        });
    div()
        .flex()
        .flex_col()
        .gap(XS)
        .pt(S)
        .child(field)
        .child(link)
        .children(link_error.map(|error| kit::Message::new(kit::Tone::Error, error).small()))
        .child(
            div()
                .flex()
                .flex_row()
                .gap(S)
                .child(
                    kit::Button::secondary("plan-scene-add", "Add")
                        .density(Density::Read)
                        .on_click(on(cx, PlanAct::SceneAdd)),
                )
                .child(
                    kit::Button::quiet("plan-scene-cancel", "Cancel")
                        .density(Density::Read)
                        .on_click(on(cx, PlanAct::SceneCancel)),
                ),
        )
        .into_any_element()
}
