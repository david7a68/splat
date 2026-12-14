//! The session's plan. Its heading and count, the Add strip (Fight, Group, Scene,
//! Rest and other choices under `⋯`), its rows (session events followed by
//! fights, scenes and groups in note order), the Scene field, and the plan's
//! message footer. The rows' words and acts are the plan's (`Sessions::gv_plan`,
//! `gv_plan_act`); the open row shows the event's fields, a journey's checks or how a played
//! fight ended.
//!
//! This view measures in each frame for the next (`Probes`):
//! the rows' heights for the scenes' fold (`Sessions::note_fold_measure`), and the rows' width
//! for a planned fight's line, which keeps the party's size while the row has room for it.
use super::{footer, with_plan};
use crate::gui::pages::timeline::detail::{EventLine, event_field};
use crate::gui::pages::timeline::notes;
use crate::gui::theme::TypeFace;
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::lookup::card::Destination;
use crate::rests::{AskedIn, Rest, Who};
use crate::sessions::page::gpui_facade::{
    AddFile, EventRow, FightRow, GroupRow, ManyRow, PlanAct, PlanRead, PlanRow, PlanView,
    SceneEdit, SceneInput, SceneRow, SecondLine,
};
use crate::sessions::page::{PlanMove, RowId, RowOrder};
use crate::timeline::Kind;
use gpui::{
    AnyElement, Context, Div, ElementId, IntoElement, ParentElement, Pixels, ScrollHandle,
    SharedString, Styled, Window, div, prelude::*, px,
};
use std::cell::RefCell;
use std::rc::Rc;
use theme::{Density, L, S, Type, XS, colors};

/// A menu over the draft stops before the editor's scroll bar.
pub(super) fn menu_lane() -> Pixels {
    theme::SCROLL_BAR_WIDTH + kit::note_editor::frame_inset()
}

/// The plan's GPUI state: its scroll column and what its last frame measured.
#[derive(Default)]
pub(crate) struct State {
    pub(super) scroll: ScrollHandle,
    /// The DM can put more height into the draft while copying event details.
    pub(super) more_note: bool,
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
    available: Option<Pixels>,
    content: Option<Pixels>,
    header: Option<Pixels>,
    footer: Pixels,
    width: Option<Pixels>,
    rows: Vec<Option<(RowKind, Pixels)>>,
    details: Vec<Pixels>,
    folded: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RowKind {
    Scene,
    Other,
}

impl Probe {
    /// A row counts at its closed height. Reading a Log must not hide the scenes.
    fn fold(&self) -> Option<(f32, f32, f32)> {
        let viewport = f32::from(self.available? - self.header?);
        let (mut closed, mut scenes) = (0.0, 0.0);
        for (at, row) in self.rows.iter().enumerate() {
            let (kind, height) = (*row)?;
            let opened = self.details.get(at).copied().unwrap_or_default();
            if kind == RowKind::Scene {
                scenes += f32::from(height);
            } else {
                closed += f32::from(height - opened);
            }
        }
        Some((viewport, closed, scenes))
    }
}

/// An invisible box over its parent that writes the parent's bounds into this frame's probe.
fn probe(
    probes: &Rc<RefCell<Probes>>,
    write: impl Fn(&mut Probe, gpui::Bounds<Pixels>) + 'static,
) -> impl IntoElement {
    let probes = probes.clone();
    kit::on_prepaint(move |bounds, _, _| write(&mut probes.borrow_mut().now, bounds))
}

/// Above the note, leave ten prose lines and its inset when the window can
/// also fit the plan's controls. Beside the note the plan has its own height.
#[derive(Clone, Copy)]
pub(super) enum Placement {
    Above,
    Beside,
}

impl Placement {
    pub(super) fn share(self, more_note: bool) -> f32 {
        match self {
            Self::Beside => 1.,
            Self::Above if more_note => 0.48,
            Self::Above => 0.62,
        }
    }

    fn limit(self, height: Pixels) -> Pixels {
        match self {
            Self::Beside => height,
            Self::Above => {
                let writing = Type::Prose.line_px() * 10. + L;
                // At minimum height keep the Add strip, four short rows
                // and the result accessible. The rest scrolls.
                let plan = Density::Scan.control() * 8.;
                (height - writing).max(plan).min(height * self.share(false))
            }
        }
    }

    pub(super) fn available(self, state: &State) -> impl IntoElement + use<> {
        let probes = state.probes.clone();
        kit::on_prepaint(move |bounds, _, _| {
            probes.borrow_mut().now.available = Some(self.limit(bounds.size.height))
        })
    }
}

/// A reveal of row `at`'s closed part, its title line and second line, not the open details under
/// it: a tall open row (a journey's checks) is not brought to the plan's top after each act on it.
/// The details' height comes from this frame's probe, which the row wrote before this box, its
/// later sibling, is laid out.
fn reveal_head(probes: &Rc<RefCell<Probes>>, at: usize, opening: bool) -> impl IntoElement {
    let probes = probes.clone();
    kit::on_prepaint(move |bounds, window, cx| {
        let details = probes
            .borrow()
            .now
            .details
            .get(at)
            .copied()
            .unwrap_or_default();
        // When opening an event, show its first field with its title.
        // Leave the Add strip in place when both are already visible.
        let preview = if opening {
            details.min(Density::Scan.control() * 2.)
        } else {
            px(0.)
        };
        let head = gpui::Bounds::new(
            bounds.origin,
            gpui::size(
                bounds.size.width,
                (bounds.size.height - details + preview).max(px(0.0)),
            ),
        );
        kit::reveal::ask(head, kit::reveal::Align::Least, window, cx);
    })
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
    let ctx = root.ctx.clone();
    let index = root.app.lookup.index();
    with_plan(root, |sessions, _, book, plan| {
        sessions.gv_plan_act(act, book, plan, index.as_deref(), &ctx);
    });
}

/// The rests' lines in the plan's footer: the ask pressed in the plan, and the party's rest's
/// result, while the plan shows the session being played (`Rests::lines`). Their presses carry
/// `SessionAct::Outside` back to the rests.
fn rest_lines(
    root: &mut SplatRoot,
    footer: &mut Vec<crate::sessions::page::gpui_facade::FooterLine>,
) -> Vec<crate::sessions::page::gpui_facade::FooterLine> {
    let Some(session) = root.app.plan_in_play() else {
        return Vec::new();
    };
    let frame = crate::design::outcome::PaneFrame::new();
    let mut messages = crate::design::outcome::Messages::new();
    let campaign = root.app.campaigns.active_campaign().map(|c| c.path);
    let rests = root.app.rests.lines(
        &frame,
        campaign.as_deref(),
        &AskedIn::Plan(session),
        |press| crate::sessions::page::SessionAct::Outside(press.code()),
        |ticket| {
            // Only this rest's own Add line moves to the result. Keep its
            // warning about fights with saved HP and leave other events alone.
            let at = footer.iter().position(|line| {
                line.press_undo().and_then(|press| press.ticket).as_ref() == Some(ticket)
            })?;
            Some(footer.remove(at).words)
        },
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

/// The expanded scenes and events section above the draft.
pub(super) fn render(
    root: &mut SplatRoot,
    carry: bool,
    placement: Placement,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let beside = matches!(placement, Placement::Beside);
    let index = root.app.lookup.index();
    let editing_group = root
        .app
        .sessions
        .gv_editing_group_here(root.app.encounters.group_open_in_plan());
    if editing_group {
        let editor = crate::gui::pages::encounters::render_group_in_plan(root, window, cx);
        return div().child(pane(editor, Vec::new(), None));
    }
    // The last frame's measures feed this frame's fold.
    let probes = root.pages.sessions.plan.probes.clone();
    let last = {
        let mut probes = probes.borrow_mut();
        probes.then = std::mem::take(&mut probes.now);
        probes.then.clone()
    };
    if let Some((viewport, closed, scenes)) = last.fold() {
        let changed = root
            .app
            .sessions
            .gv_fold_measure(last.folded, viewport, closed, scenes);
        if changed {
            cx.notify();
        }
    }
    let Some(mut view) = with_plan(root, |sessions, _, book, plan| {
        sessions.gv_plan(book, plan, index.as_deref())
    }) else {
        return div();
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
    let mut lines = with_plan(root, |sessions, _, book, plan| {
        sessions.gv_plan_footer(book, plan, index.as_deref())
    })
    .unwrap_or_default();
    let on_press: footer::OnPress = Rc::new(|root, press, _, cx| {
        if let crate::sessions::page::SessionAct::Outside(code) = press.id {
            if let Some(pressed) = crate::rests::RestPress::from_code(code) {
                crate::gui::pages::party::press_rest(root, pressed, press.ticket, cx);
            }
            return;
        }
        with_plan(root, |sessions, _, book, plan| {
            sessions.gv_plan_press(press, book, plan);
        });
    });
    let rest_blocked = root.app.plan_rest_blocker();
    let rests = footer::lines(
        "plan-rest",
        &plan_scope(),
        rest_lines(root, &mut lines),
        on_press.clone(),
        cx,
    );
    let footer = footer::lines("plan-footer", &plan_scope(), lines, on_press, cx);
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
    // Narrow plans keep all four labels. Use compact buttons without icons.
    const ICONS_FROM: Pixels = px(380.0);
    let icons = last.width.is_some_and(|width| width >= ICONS_FROM);
    let menus = [
        add_menu(
            root,
            AddMenu::FIGHT,
            &view,
            Some(&fight_focus),
            icons,
            window,
            cx,
        ),
        add_menu(root, AddMenu::GROUP, &view, None, icons, window, cx),
    ];
    // Count the strip, rows, open fields and Undo when sharing space with the note.
    let empty = (view.rows.is_empty()
        && view.scene_field.is_none()
        && footer.is_empty()
        && rests.is_empty())
    .then_some(if carry {
        "Choose Carry over to bring in last time’s notes."
    } else {
        "Nothing planned yet."
    });
    // On opening a row, give the reveal its actual room. The last measurement
    // still holds the closed row and would scroll away the day above it.
    let same_rows = view.rows.len() == last.rows.len() && view.reveal_open.is_none();
    let body = body(
        view,
        (orders, focus),
        Strip {
            menus,
            rest_blocked,
            session: root.app.sessions.gv_selected(),
            sends: root.app.rest_on_sheets(&Who::Party),
            icons,
            rests,
            empty,
        },
        root,
        Measures {
            beside,
            probes: &probes,
            scroll: &scroll,
            width: last.width,
        },
        window,
        cx,
    );
    let mut section = div().child(pane(body, footer, Some(&probes)));
    // Folding and layout use the same height. The optional tighter split
    // only affects layout, so asking for more note space cannot fold scenes.
    if let Some(mut limit) = last.available {
        if same_rows && let (Some(header), Some(content)) = (last.header, last.content) {
            limit = limit.min(header + content + last.footer + XS);
        }
        section = section.max_h(limit);
    }
    section
}

/// The Undo scope of the plan's pane (`kit::undo_key`).
fn plan_scope() -> kit::UndoScope {
    kit::UndoScope::new("session-plan")
}

/// The plan's pane: its body and its message footer. The last row carries the rule. With
/// `probes`, the plan's rows wrote their measures this frame (the fold's probe draws last).
fn pane(
    body: AnyElement,
    footer: Vec<AnyElement>,
    probes: Option<&Rc<RefCell<Probes>>>,
) -> AnyElement {
    // The pane's probe draws last: after every row wrote its measure, a frame that measured
    // other heights or another width than the last asks for one more (until the fold settles).
    let pane_probe = probes.map(|probes| {
        let probes = probes.clone();
        kit::on_prepaint(move |_, window, _| {
            let probes = probes.borrow();
            if probes.now != probes.then {
                window.refresh();
            }
        })
    });
    let footer = (!footer.is_empty())
        .then(|| kit::v_flex().gap(S).pt(S).children(footer))
        .map(|section| match probes {
            Some(probes) => probed(section.flex_none(), probes, |probe, bounds| {
                probe.footer = bounds.size.height;
            }),
            None => section.into_any_element(),
        });
    plan_scope()
        .surface(div())
        .flex()
        .flex_col()
        .size_full()
        .child(div().flex_1().min_h_0().child(body))
        .children(footer)
        .children(pane_probe)
        .into_any_element()
}

/// Where the rows write their measures, the plan's scroll, and the rows' width as last measured.
struct Measures<'a> {
    beside: bool,
    probes: &'a Rc<RefCell<Probes>>,
    scroll: &'a ScrollHandle,
    width: Option<Pixels>,
}

fn body(
    view: PlanView,
    (orders, focus): (Vec<Option<RowOrder>>, Vec<Option<gpui::FocusHandle>>),
    mut strip: Strip,
    root: &mut SplatRoot,
    measures: Measures<'_>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let mut travel = travel_block(root, window, cx);
    let mut fight = fight_block(root, measures.width, window, cx);
    let probes = measures.probes;
    let split = (!measures.beside && root.app.sessions.gv_event_open()).then(|| {
        let more = root.pages.sessions.plan.more_note;
        let label = if more {
            "More plan space"
        } else {
            "More note space"
        };
        kit::Button::quiet("plan-share", label)
            .density(Density::Read)
            .on_click(kit::clicked(cx, move |root| {
                root.pages.sessions.plan.more_note = !more
            }))
    });
    let heading = view.fold.map(|fold| scene_fold(fold, cx));
    let empty = strip.empty;
    let rests = std::mem::take(&mut strip.rests);
    // Share the Add row when possible. A dedicated row for one height
    // control used to scroll the first day out of a short travel plan.
    let strip = kit::wrapping_row()
        .gap_x(S)
        .justify_between()
        .child(add_strip(&view, strip, cx))
        .children(split);
    let primary_free = std::cell::Cell::new(view.primary_free);
    let mut rows: Vec<AnyElement> = Vec::new();
    // The reveal after an add or an act: the row after its target, or the target when it is
    // the last (`Reveal`); and the start of an event just opened.
    let count = view.rows.len();
    let target = view.reveal.as_ref().and_then(|target| {
        view.rows
            .iter()
            .position(|row| matches!(row, PlanRow::Event(event) if event.id == *target))
            .map(|at| (at + 1).min(count - 1))
    });
    for (at, row) in view.rows.into_iter().enumerate() {
        let (kind, opening) = match &row {
            PlanRow::Scene(_) => (RowKind::Scene, false),
            PlanRow::Event(event) => (
                RowKind::Other,
                view.reveal_open.as_deref() == Some(event.id.as_str()),
            ),
            _ => (RowKind::Other, false),
        };
        let order = orders.get(at).and_then(Option::as_ref);
        let moves = RowMoves {
            read: view.read,
            up: order.and_then(RowOrder::up),
            down: order.and_then(RowOrder::down),
            focus: focus.get(at).cloned().flatten(),
        };
        let element = match row {
            PlanRow::Event(mut row) => {
                let block = travel
                    .take_if(|(journey, _)| *journey == row.id)
                    .or_else(|| fight.take_if(|(event, _)| *event == row.id))
                    .map(|(_, block)| block);
                let details = row.details.take().map(|details| {
                    (
                        event_details(root, &row.id, details, block, window, cx),
                        (probes, at),
                    )
                });
                event_row(row, moves, details, &primary_free, cx)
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
            PlanRow::Group(row) => group_row(row, moves, &view.group_blocked, (probes, at), cx),
            PlanRow::Many(row) => {
                let blocked = row.remove_blocked(&view.group_blocked);
                many_row(row, moves, blocked, cx)
            }
            PlanRow::Scene(row) => scene_row(row, moves, &view.fight_blocked, cx),
        };
        let element = ordered(element, at, order, cx);
        let element = probed(element, probes, move |probe, bounds| {
            if let Some(row) = probe.rows.get_mut(at) {
                *row = Some((kind, bounds.size.height));
            }
        });
        rows.push(
            if opening || target == Some(at) || view.reveal_added == Some(at) {
                div()
                    .relative()
                    .w_full()
                    .child(element)
                    .child(reveal_head(probes, at, opening))
                    .into_any_element()
            } else {
                element
            },
        );
    }
    let empty = empty.map(kit::secondary_text);
    let scene = view
        .scene_field
        .map(|words| scene_field(words, view.scene_focus, view.scene_link_error, cx));
    let header = probed(
        kit::v_flex().children(heading).child(strip).children(rests),
        probes,
        |probe, bounds| probe.header = Some(bounds.size.height),
    );
    let rows = probed(
        kit::v_flex().w_full().children(rows),
        probes,
        |probe, bounds| probe.width = Some(bounds.size.width),
    );
    let scroll = kit::scroll::scroll_column_with(
        "session-plan",
        measures.scroll,
        kit::v_flex()
            .w_full()
            .child(rows)
            .children(empty)
            .children(scene)
            .relative()
            .child(probe(probes, |probe, bounds| {
                probe.content = Some(bounds.size.height)
            })),
    );
    kit::v_flex()
        .size_full()
        .child(div().flex_none().child(header))
        .child(div().flex_1().min_h_0().child(scroll))
        .into_any_element()
}

/// Only the scenes have a second fold. The toolbar owns the plan heading and its count.
fn scene_fold((count, folded): (usize, bool), cx: &mut Context<SplatRoot>) -> AnyElement {
    let c = colors();
    let words = crate::design::count(count, "scene", "scenes");
    kit::h_flex()
        .gap(L)
        .child(
            kit::h_flex()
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

/// What the Add strip takes besides the plan's view. A block on Rest party leaves
/// reminders and recorded rests available.
struct Strip {
    menus: [AnyElement; 2],
    rest_blocked: Option<String>,
    session: Option<uuid::Uuid>,
    sends: bool,
    icons: bool,
    rests: Vec<AnyElement>,
    empty: Option<&'static str>,
}

/// `Add`: Fight and Group (menus of what the campaign has), Scene, Rest, and the rarer
/// kinds under `⋯`.
fn add_strip(
    view: &PlanView,
    Strip {
        menus: [fight, group],
        rest_blocked,
        session,
        sends,
        icons,
        ..
    }: Strip,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let blocked = view.add_blocked;
    let scene = kit::Button::quiet("plan-add-scene", "Scene")
        .name("Add a scene")
        .density(Density::Read)
        .on_click(on(cx, PlanAct::OpenScene));
    let rest = kit::Button::quiet("plan-add-rest-button", "Rest").density(Density::Read);
    let (scene, rest) = if icons {
        (
            scene.icon(icons::CHECK_SQUARE),
            rest.icon(bridge_icon(Kind::LongRest)),
        )
    } else {
        (scene.compact(), rest.compact())
    };
    let mut rests = kit::MenuButton::new("plan-add-rest", rest);
    let choice = |rest: Rest, label: &'static str, heading: &'static str| {
        let item = kit::MenuItem::new(label).icon(rest.icon());
        match rest {
            Rest::Short => item.heading_before(heading),
            Rest::Long => item,
        }
    };
    for rest in Rest::BOTH {
        rests = rests.item(
            choice(rest, rest.plan_label(), "Reminder in the plan")
                .on_click(on(cx, PlanAct::PlanRest(rest.title()))),
        );
    }
    for rest in Rest::BOTH {
        rests = rests.item(
            choice(rest, rest.record_label(), "Timeline only")
                .blocked(blocked)
                .on_click(on(cx, PlanAct::Add(rest.kind()))),
        );
    }
    for rest in Rest::BOTH {
        rests = rests.item(
            choice(
                rest,
                rest.party_label(sends),
                if sends {
                    "In play · D&D Beyond"
                } else {
                    "In play · Splat only"
                },
            )
            .blocked(rest_blocked.clone())
            .on_click(kit::clicked(cx, move |root| {
                if let Some(session) = session {
                    root.app.ask_rest(rest, Who::Party, AskedIn::Plan(session));
                }
            })),
        );
    }
    let mut more = kit::MenuButton::new(
        "plan-add-more",
        kit::Button::quiet("plan-add-more-button", "")
            .icon(icons::EXPAND)
            .name("More to add")
            .when(!icons, |button| button.compact())
            .density(Density::Read),
    );
    for (at, kind) in [Kind::Day, Kind::Travel, Kind::Event]
        .into_iter()
        .enumerate()
    {
        let item = kit::MenuItem::new(kind.word())
            .icon(bridge_icon(kind))
            .blocked(blocked)
            .on_click(on(cx, PlanAct::Add(kind)));
        more = more.item(if at == 0 {
            item.heading_before("Add to Timeline now")
        } else {
            item
        });
    }
    kit::h_flex()
        .py(XS)
        .children(icons.then(|| kit::secondary_text("Add").pr(XS)))
        .child(fight)
        .child(group)
        .child(scene)
        .child(rests)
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
    icons: bool,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let group = menu.group;
    let menu_id = id(menu.id);
    // The search takes the keyboard once, as the menu opens.
    let open = kit::menu::is_open(&menu_id, window, cx);
    let was_open = std::mem::replace(
        &mut root.pages.sessions.add_menu_open[usize::from(group)],
        open,
    );
    let mut trigger = kit::Button::quiet(id(format!("{}-button", menu.id)), menu.word)
        .name(menu.name)
        .density(Density::Read);
    if icons {
        trigger = trigger.icon(menu.icon);
    } else {
        trigger = trigger.compact();
    }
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
    let mut content = kit::v_flex().min_w(MENU_WIDTH).child(
        kit::Button::quiet(id(format!("{}-new", menu.id)), menu.new)
            .when_else(
                group,
                |button| button.icon(icons::ADD),
                |button| {
                    button
                        .icon_after(icons::NEXT)
                        .hint("Open Encounters to create a fight")
                },
            )
            .density(Density::Read)
            .blocked(blocked.clone())
            .on_click(cx.listener(move |root, _, window, cx| {
                act(root, new_act.clone());
                kit::menu::close_open_popup(window, cx);
                cx.notify();
            })),
    );
    if let Some(note) = blocked {
        content = content.child(kit::secondary_text(note.clone()).pl(S + theme::ICON_SLOT));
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

    fn row_icon(&self) -> Option<&'static str> {
        Some(if self.group {
            icons::GROUP
        } else {
            icons::ENCOUNTERS
        })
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

/// The lead holds a whole control at the scroll edge, including its hit area.
const LEAD: Pixels = Density::Read.control();

/// One row: a lead (chevron, box or icon), its title and second line, and its actions at the
/// right; a rule under it.
fn row_frame(
    lead: Option<AnyElement>,
    title: AnyElement,
    second: Option<AnyElement>,
    actions: Vec<AnyElement>,
    details: Option<(AnyElement, DetailsProbe<'_>)>,
) -> AnyElement {
    // The title's line holds the lead, the title and the actions; the second line and the
    // open row's details run under the title to the row's right edge.
    kit::v_flex()
        .w_full()
        .pt(XS)
        .child(
            kit::flex_row()
                .items_start()
                .children(lead.map(|lead| {
                    div()
                        .w(LEAD)
                        .flex_none()
                        .flex()
                        .justify_center()
                        .pt(XS)
                        .child(lead)
                }))
                .child(div().flex_1().min_w_0().mr(S).child(title))
                .child(kit::h_flex().gap(S).flex_none().children(actions)),
        )
        .children(second.map(|second| div().pl(LEAD).child(second)))
        .children(details.map(|(details, (probes, at))| {
            // The open row's details, which the fold counts apart from the closed row.
            probed(
                div().pl(LEAD).pt(S).child(details),
                probes,
                move |probe, bounds| {
                    if let Some(details) = probe.details.get_mut(at) {
                        *details = bounds.size.height;
                    }
                },
            )
        }))
        .child(kit::target(kit::scroll::row_rule().mt(XS), "Plan row rule"))
        .into_any_element()
}

/// The arrow and title together are one key stop and one toggle. Leave
/// the same space for the arrow as a scene leaves for its checkbox.
fn row_title(
    key: String,
    words: String,
    open: bool,
    toggle: PlanAct,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    kit::FoldHeading::new(id(key), words.clone(), open)
        .child(kit::body_text(words).min_w_0().pl(LEAD - theme::ICON_SLOT))
        .on_toggle(cx.listener(move |root, _, _, cx| {
            act(root, toggle.clone());
            cx.notify();
        }))
        .into_any_element()
}

/// A scene's words: its links underlined (each opens its entry in Lookup), the rest plain.
fn scene_words(line: usize, words: &str, cx: &mut Context<SplatRoot>) -> AnyElement {
    let mut row = kit::wrapping_row().gap_x(XS);
    let mut rest = words;
    let mut at = 0;
    while let Some(start) = rest.find("[[") {
        let Some(end) = rest[start..].find("]]") else {
            break;
        };
        for word in rest[..start].split_whitespace() {
            row = row.child(kit::body_text(word.to_owned()));
        }
        let inner = &rest[start + 2..start + end];
        let inside = splat::content::links::Inside::of(inner);
        let shown = inside.label.unwrap_or(inner);
        // A scene's link goes where every note's links go, by the one link rule, with its whole
        // target (its heading, a Timeline event's id): the card shows that place and the click
        // opens it.
        let index = kit::markdown::link_index_of(cx);
        let opens = Destination::of_link(index.as_deref(), inside.target);
        let to = index.is_some().then(|| opens.clone());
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
                kit::h_flex()
                    .child(link)
                    .child(kit::body_text(rest[..touching].to_owned())),
            );
            rest = &rest[touching..];
        } else {
            row = row.child(link);
        }
    }
    for word in rest.split_whitespace() {
        row = row.child(kit::body_text(word.to_owned()));
    }
    row.into_any_element()
}

fn small(words: impl Into<SharedString>) -> AnyElement {
    kit::secondary_text(words).into_any_element()
}

pub(crate) fn in_notes() -> AnyElement {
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
    edit: Option<kit::MenuItem>,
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
    // The menu puts every removal last, including Delete the saved run.
    let move_items = [moves.up.clone(), moves.down.clone()]
        .into_iter()
        .flatten()
        .map(|plan_move| {
            kit::key_list::move_item(plan_move.up()).on_click(on(cx, PlanAct::Move(plan_move)))
        });
    items.extend(move_items);
    items.extend(edit);
    let mut menu = kit::MenuButton::new(id(format!("plan-menu-{key}")), button);
    for item in items {
        menu = menu.item(item);
    }
    // A short, scrolling plan may have only one row. Its actions can use the
    // draft below that row, including the right draft in a pair of editors.
    div()
        .relative()
        .child(kit::layer::body_height_start_inset(
            S + L + menu_lane(),
            kit::note_editor::frame_inset(),
        ))
        .child(menu)
        .child(kit::layer::room_end())
        .into_any_element()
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
            let plan_move = match kit::key_list::move_up(event, cx) {
                Some(true) => keys.up(),
                Some(false) => keys.down(),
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
struct RowMoves {
    read: PlanRead,
    up: Option<PlanMove>,
    down: Option<PlanMove>,
    focus: Option<gpui::FocusHandle>,
}

fn primary_or_secondary(
    free: &std::cell::Cell<bool>,
    words_id: String,
    words: &'static str,
) -> kit::Button {
    kit::Button::primary_when(free.replace(false), id(words_id), words)
}

fn event_row(
    row: EventRow,
    moves: RowMoves,
    details: Option<(AnyElement, DetailsProbe<'_>)>,
    primary_free: &std::cell::Cell<bool>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let EventRow {
        id: event,
        kind,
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
        details: _,
    } = row;
    let title = row_title(
        format!("plan-event-{event}"),
        label.clone(),
        open,
        PlanAct::ToggleEvent(event.clone()),
        cx,
    );
    let second = {
        let mut line = kit::flex_row().flex_wrap().items_baseline().gap_x(XS);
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
                kit::MenuItem::new(crate::encounters::START_ANOTHER_FIGHT)
                    .icon(icons::RUN)
                    .on_click(on(cx, PlanAct::StartFight(path))),
            );
        }
        if let Some(run) = saved.id {
            items.push(
                kit::MenuItem::new("Delete the saved run")
                    .removal()
                    .on_click(on(cx, PlanAct::DeleteRun(run))),
            );
        }
        items.push(
            kit::MenuItem::new("Delete event")
                .removal()
                .on_click(on(cx, PlanAct::RemoveEvent(event.clone()))),
        );
        actions.push(
            primary_or_secondary(
                primary_free,
                format!("plan-resume-{event}"),
                crate::encounters::RESUME_FIGHT,
            )
            .icon(icons::RUN)
            .name(format!("{}: {label}", crate::encounters::RESUME_FIGHT))
            .density(Density::Read)
            .on_click(on(cx, PlanAct::Resume(saved.path.clone())))
            .into_any_element(),
        );
        actions.push(row_menu(
            &format!("event-{event}"),
            &label,
            items,
            None,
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
        let mut items = Vec::new();
        if let Some(link) = reference {
            if matches!(kind, Kind::Day | Kind::Travel) {
                items.push(
                    kit::MenuItem::new("Add to notes")
                        .icon(icons::ADD)
                        .blocked(linked.then_some("Already in the notes."))
                        .on_click(on(cx, PlanAct::AddToNotes(link, label.clone()))),
                );
            } else {
                actions.push(if linked {
                    in_notes()
                } else {
                    kit::Button::quiet(id(format!("plan-add-notes-{event}")), "Add to notes")
                        .name(format!("Add to notes: {label}"))
                        .density(Density::Read)
                        .on_click(on(cx, PlanAct::AddToNotes(link, label.clone())))
                        .into_any_element()
                });
            }
        }
        if rolls {
            actions.push(
                kit::Button::quiet(id(format!("plan-roll-{event}")), "Roll for encounters")
                    .density(Density::Read)
                    .on_click(on(cx, PlanAct::RollForEncounters(event.clone())))
                    .into_any_element(),
            );
        }
        items.push(
            kit::MenuItem::new("Delete event")
                .removal()
                .blocked(running.then_some("This fight is open. Close it first."))
                .on_click(on(cx, PlanAct::RemoveEvent(event.clone()))),
        );
        actions.push(row_menu(
            &format!("event-{event}"),
            &label,
            items,
            None,
            &moves,
            cx,
        ));
    }
    if kind == Kind::Day && !open && facts.is_empty() && summary.is_empty() {
        return kit::h_flex()
            .gap(S)
            .child(title)
            .child(kit::rule().flex_1())
            .children(actions)
            .into_any_element();
    }
    row_frame(None, title, Some(second), actions, details)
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
    let length = event_field(
        root.app.timeline.of_event(&view.id),
        EventLine::Duration(view.length.clone()),
        cx,
    )
    .focus(view.focus_length);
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
    let element = kit::v_flex()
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
    root: &mut SplatRoot,
    event: &str,
    details: crate::sessions::page::gpui_facade::EventDetails,
    checks: Option<AnyElement>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let mut column = kit::v_flex().gap(XS);
    if details.fight.is_some() {
        // How the fight ended (`fight_block`), or, while it runs, where its HP will show.
        column = if details.running {
            column.child(kit::secondary_text(
                "This fight is running. Its final HP shows here when it ends.",
            ))
        } else {
            column.children(checks)
        };
        let place = event_field(
            root.app.timeline.of_event(event),
            EventLine::Place(details.place),
            cx,
        );
        column = column.child(kit::field("Where", None, None, place));
    } else {
        // No checks hides the table, but its Undo stays on the open event.
        use crate::gui::pages::timeline::checks::{Host, result_message};
        column = column.children(
            checks.or_else(|| result_message(root, Host::Plan, event, &plan_scope(), cx)),
        );
        let title = event_field(
            root.app.timeline.of_event(event),
            EventLine::Title(details.title),
            cx,
        );
        column = column
            .child(kit::field("Title", None, None, title))
            .child(notes::field(
                root,
                event,
                id(format!("plan-event-notes-{event}")),
                2,
                window,
                cx,
            ));
        if let Some(restores) = details.rest {
            column = column.child(crate::gui::pages::timeline::detail::rest_ruling(
                id(format!("plan-rest-ruling-{event}")),
                restores,
                true,
                on(cx, PlanAct::RestRuling(event.to_owned(), !restores)),
            ));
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
                vec![*line],
                |_, _, _| {},
            );
            return Some((event, kit::v_flex().children(lines).into_any_element()));
        }
        FightBlockView::Ended { cells, path, log } => (cells, path, log),
    };
    // The details use the full row after the lead.
    let room = width.map_or(theme::FORM_WIDTH, |width| width - LEAD);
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
    let grid =
        kit::flex_row()
            .flex_wrap()
            .gap_x(S)
            .gap_y(XS)
            .children(cells.iter().enumerate().map(|(at, cell)| {
                let (first, hp, temp) = words(cell);
                let state = crate::design::hp_state(cell.hp, cell.max);
                let cell_div = div()
                    .id(id(format!("plan-fight-cell-{event}-{at}")))
                    .w(cell_width)
                    .min_h(Type::Small.line_px())
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .child(kit::secondary_text(first))
                    .child(kit::text(Type::Small, kit::hp::hp_color(state), hp))
                    .children(temp.map(|temp| kit::text(Type::Small, c.hp.temp, temp)))
                    .tooltip(kit::tooltip::tip(cell.detail.clone().into()));
                kit::target(cell_div, cell.detail.clone())
            }));
    let dot = || kit::secondary_text("·");
    let mut links = kit::wrapping_row()
        .gap_x(XS)
        .child(
            kit::FoldHeading::new(id(format!("plan-fight-log-{event}")), "Log", log.is_some())
                .child(kit::body_text("Log"))
                .on_toggle(cx.listener(|root, _, _, cx| {
                    act(root, PlanAct::FightLog);
                    cx.notify();
                })),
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
    let mut block = kit::v_flex().gap(XS).child(grid).child(links);
    if let Some(log) = log {
        // A capped block, not a scroll column of its own: the plan is the scroll column.
        let fits =
            crate::sessions::page::gpui_facade::log_room(f32::from(Type::Small.line_px()), 0.0);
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
                .child(kit::secondary_text(shown.clone()).whitespace_nowrap());
            block = block.child(if shown == whole {
                line.into_any_element()
            } else {
                line.tooltip(kit::tooltip::tip(whole.into()))
                    .into_any_element()
            });
        }
        if let Some(notice) = notice {
            block = block.child(kit::secondary_text(notice));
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
    let title = row_title(
        format!("plan-fight-open-{path}-{position}"),
        row.name.clone(),
        row.open,
        PlanAct::TogglePlanned(moves.read.at(position), path.clone()),
        cx,
    );
    // The roster and the difficulty as one line that wraps between words, its word strong
    // (`FightRow::second`, the encounter tile's too). The form never adds a line to the
    // roster's own: where it would, the party's size gives way first (`5 party`, the same on
    // every row).
    let with_party = match (&row.roster_with_party, width) {
        (Some(with_party), Some(width)) => {
            let room = width - LEAD;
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
    let mut items = Vec::new();
    if let Some(saved) = &saved {
        items.push(
            kit::MenuItem::new(crate::encounters::START_ANOTHER_FIGHT)
                .icon(icons::RUN)
                .blocked(blocked.clone())
                .on_click(on(cx, PlanAct::StartFight(path.clone()))),
        );
        if let Some(run) = saved.id {
            items.push(
                kit::MenuItem::new("Delete the saved run")
                    .removal()
                    .blocked(blocked.clone())
                    .on_click(on(cx, PlanAct::DeleteRun(run))),
            );
        }
    }
    let edit = kit::MenuItem::new("Edit encounter")
        .icon(icons::EDIT)
        .on_click(on(cx, PlanAct::EditEncounter(encounter)));
    items.push(
        kit::MenuItem::new("Remove from plan")
            .removal()
            .on_click(on(
                cx,
                PlanAct::RemoveFight(moves.read.at(position), name.clone()),
            )),
    );
    let mut actions = Vec::new();
    if !running {
        let (words, act_now) = match &saved {
            Some(saved) => (
                crate::encounters::RESUME_FIGHT,
                PlanAct::Resume(saved.path.clone()),
            ),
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
        Some(edit),
        &moves,
        cx,
    ));
    let details = open.then(|| {
        (
            kit::v_flex()
                .children(row.members.into_iter().map(kit::body_text))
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
    row_frame(None, title, Some(second), actions, details)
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

fn group_row(
    row: GroupRow,
    moves: RowMoves,
    blocked: &Option<String>,
    probe: DetailsProbe<'_>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let second_words = row.second();
    let GroupRow {
        id: group_id,
        join_blocked,
        members,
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
    let title = row_title(
        format!("plan-group-{path}-{position}"),
        name.clone(),
        members.is_some(),
        PlanAct::TogglePlanned(moves.read.at(position), path.clone()),
        cx,
    );
    let details = members.map(|members| {
        let mut roster = kit::v_flex();
        if members.is_empty() {
            roster = roster.child(kit::secondary_text("No available members."));
        }
        (
            roster
                .children(members.into_iter().map(kit::body_text))
                .into_any_element(),
            probe,
        )
    });
    let mut second = kit::v_flex().gap(XS).child(small(second_words));
    for words in warnings.into_iter().chain(problems) {
        second = second.child(kit::Message::new(kit::Tone::Warning, words).small());
    }
    if let Some(reason) = refused {
        second = second.child(kit::Message::new(kit::Tone::Warning, reason).small());
    }
    let items = vec![
        kit::MenuItem::new("Remove from plan")
            .removal()
            .blocked(blocked.clone())
            .on_click(on(
                cx,
                PlanAct::RemoveGroup(moves.read.at(position), name.clone()),
            )),
    ];
    if joins_fight && let Some(why) = join_blocked {
        second = second.child(kit::secondary_text(why));
    }
    let edit = joins_fight.then(|| {
        kit::MenuItem::new("Edit group")
            .icon(icons::EDIT)
            .blocked(blocked.clone())
            .on_click(on(cx, PlanAct::EditGroup(path.clone())))
    });
    let action = if joins_fight {
        kit::Button::quiet(id(format!("plan-group-join-{path}")), "Add to fight…")
            .icon(icons::ADD)
            .name(format!("Add {name} to fight"))
            .density(Density::Read)
            .blocked(join_blocked)
            .on_click(on(cx, PlanAct::AddToFight(group_id)))
    } else {
        kit::Button::quiet(id(format!("plan-group-edit-{path}")), edit_word)
            .name(format!("Edit group {name}"))
            .density(Density::Read)
            .blocked(blocked.clone())
            .on_click(on(cx, PlanAct::EditGroup(path.clone())))
    };
    row_frame(
        None,
        title,
        Some(second.into_any_element()),
        vec![
            action.into_any_element(),
            row_menu(&format!("group-{position}"), &name, items, edit, &moves, cx),
        ],
        details,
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
    let title = kit::body_text(row.name.clone()).into_any_element();
    let mut second = kit::v_flex()
        .gap(XS)
        .child(kit::Message::new(kit::Tone::Warning, row.words()).small());
    for path in &row.paths {
        second = second.child(small(path.clone()));
    }
    let remove = if row.group {
        PlanAct::RemoveGroup(moves.read.at(row.position), row.name.clone())
    } else {
        PlanAct::RemoveFight(moves.read.at(row.position), row.name.clone())
    };
    let items = vec![
        kit::MenuItem::new("Remove from plan")
            .removal()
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
            None,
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
    // Its name says the scene's state and words (`Not done: …`, `Done: …`).
    let state = if done { "Done" } else { "Not done" };
    let lead = kit::Checkbox::new(id(format!("plan-scene-box-{line}-{plain}")), "", done)
        .name(format!("{state}: {plain}"))
        .on_click(on(cx, PlanAct::SceneTick(moves.read.at(line))))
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
                .on_click(on(cx, PlanAct::SceneStart(moves.read.at(line)))),
        );
    }
    let mut actions = Vec::new();
    // Keep the action in one place, even when a longer scene needs another line.
    if log {
        actions.push(
            kit::Button::quiet(id(format!("plan-scene-log-{line}")), "Add to Log")
                .name(format!("Add to Log: {plain}"))
                .density(Density::Read)
                .on_click(on(cx, PlanAct::SceneLog(moves.read.at(line))))
                .into_any_element(),
        );
    }
    let task = row.task;
    let read = moves.read;
    let edit = Some(
        kit::MenuItem::new("Edit scene")
            .icon(icons::EDIT)
            .on_click(cx.listener(move |root, _, window, cx| {
                let Some(snapshot) = root.app.sessions.gv_note_snapshot() else {
                    return;
                };
                let Some(note) = super::note::page_editor(root) else {
                    return;
                };
                let index = root.app.lookup.index();
                if with_plan(root, |sessions, _, book, plan| {
                    sessions.gv_plan_current(read, book, plan, index.as_deref())
                }) != Some(true)
                {
                    return;
                }
                let Some(words) = task.edit_in(&snapshot.words) else {
                    return;
                };
                note.focus(window, cx);
                note.select(words, window, cx);
                cx.notify();
            })),
    );
    items.push(
        kit::MenuItem::new("Remove from plan")
            .removal()
            .on_click(on(cx, PlanAct::SceneRemove(moves.read.at(line)))),
    );
    actions.push(row_menu(
        &format!("scene-{}-{}", slot.0, slot.1),
        &plain,
        items,
        edit,
        &moves,
        cx,
    ));
    row_frame(Some(lead), title, second, actions, None)
}

/// The Scene field: `Plan a scene`, with Add and Close; and `Link a note`, the
/// note editor's link picker over the same notes (`links::Notes`): a pick puts the note's link
/// at the end of the scene's words, so the scene's row links it.
fn scene_field(
    (input, words): (SceneInput, String),
    focus: bool,
    link_error: Option<String>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let entity = cx.entity().downgrade();
    let close = entity.clone();
    let blocked = words.trim().is_empty().then_some("Type the scene first.");
    let link = kit::Picker::new(
        "plan-scene-link",
        "Link a note",
        crate::gui::links::Notes,
        cx,
    )
    .placeholder("Link a note")
    .search_name("Find a note")
    .create("Create")
    .on_pick(move |root, pick, _, cx| {
        let Some(typed) = root.app.sessions.gv_scene_words(input).map(str::to_owned) else {
            return kit::Answer::Took;
        };
        match crate::gui::links::picked(root, pick) {
            Ok(link) => {
                let words = match typed.trim_end() {
                    "" => link,
                    typed => format!("{typed} {link}"),
                };
                act(root, PlanAct::Scene(input, SceneEdit::Words(words)));
            }
            // The typed words stay; the reason shows beside the field.
            Err(error) if !error.is_empty() => {
                act(root, PlanAct::Scene(input, SceneEdit::LinkFailed(error)))
            }
            Err(_) => {}
        }
        cx.notify();
        kit::Answer::Took
    });
    let field = kit::TextField::new("plan-scene-field", words)
        .focus(focus)
        .name("Plan a scene: words, a person or a place")
        .placeholder("Plan a scene")
        .on_escape(move |_, cx| {
            let _ = close.update(cx, |root, cx| {
                act(root, PlanAct::Scene(input, SceneEdit::Close));
                cx.notify();
            });
        })
        .on_change(kit::on_edit(cx, move |root, words: &str| {
            act(
                root,
                PlanAct::Scene(input, SceneEdit::Words(words.to_owned())),
            );
        }))
        .on_enter(move |_, cx| {
            let _ = entity.update(cx, |root, cx| {
                act(root, PlanAct::Scene(input, SceneEdit::Add));
                cx.notify();
            });
        });
    // Equal words on two sessions still need separate text history and picker state.
    kit::v_flex()
        .id(id(format!("plan-scene-{}", input.session)))
        .gap(XS)
        .pt(S)
        .child(field)
        .child(link)
        .children(link_error.map(|error| kit::Message::new(kit::Tone::Error, error).small()))
        .children(blocked.map(kit::secondary_text))
        .child(
            kit::flex_row()
                .gap(S)
                .child(
                    kit::Button::quiet("plan-scene-cancel", "Close")
                        .line_start()
                        .density(Density::Read)
                        .on_click(on(cx, PlanAct::Scene(input, SceneEdit::Close))),
                )
                .child(
                    kit::Button::secondary("plan-scene-add", "Add")
                        .blocked(blocked)
                        .density(Density::Read)
                        .on_click(on(cx, PlanAct::Scene(input, SceneEdit::Add))),
                ),
        )
        .into_any_element()
}
