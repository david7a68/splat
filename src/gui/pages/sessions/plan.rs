//! The plan of a session: the Add strip, the session's events, then its fights, scenes and
//! groups in the order of the note.
use super::with_plan;
use crate::encounter_run::{SavedRunInfo, Standing};
use crate::gui::pages::timeline::{self, checks, detail, notes};
use crate::gui::theme::{self, Density, L, S, Type, TypeFace as _, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::lookup::{ContentIndex, NoteFile};
use crate::rests::{AskedIn, Rest, Who};
use crate::sessions::page::{
    AddFile, AddNames, Plan, PlanAct, Reveal, Row, RowId, Rows, Scene, Sessions, What, fight_words,
    in_party_order,
};
use crate::timeline::{Book, FightStatus, Kind, checks as travel};
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, ElementId, FocusHandle, IntoElement, ParentElement,
    Pixels, ScrollHandle, SharedString, Styled, Window, div, prelude::*, px,
};
use std::{cell::Cell, collections::HashMap, rc::Rc, sync::Arc};
use uuid::Uuid;

/// A menu over the draft stops before the editor's scroll bar.
pub(super) fn menu_lane() -> Pixels {
    theme::SCROLL_BAR_WIDTH + kit::note_editor::frame_inset()
}

#[derive(Default)]
pub(crate) struct State {
    pub(super) scroll: ScrollHandle,
    /// The DM gave the draft more height.
    pub(super) more_note: bool,
    /// The height of the place that the plan shares with the note, as last drawn.
    height: Rc<Cell<Option<Pixels>>>,
    /// The menu button's keyboard of each row that can move: a moved row keeps it.
    pub(super) row_focus: HashMap<RowId, FocusHandle>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Placement {
    Above,
    Beside,
}

impl Placement {
    /// The most height that the plan takes. Above the note it leaves ten lines of prose, and
    /// keeps the Add strip and four short rows.
    fn limit(self, height: Pixels, more_note: bool) -> Pixels {
        if self == Self::Beside {
            return height;
        }
        let writing = Type::Prose.line_px() * 10. + L;
        let share = if more_note { 0.48 } else { 0.62 };
        let least = Density::Scan.control() * 8.;
        (height - writing).max(least).min(height * share)
    }

    /// Reads the height of its parent.
    pub(super) fn available(self, state: &State) -> impl IntoElement + use<> {
        let height = state.height.clone();
        kit::on_prepaint(move |bounds, window, _| {
            if height.replace(Some(bounds.size.height)) != Some(bounds.size.height) {
                window.refresh();
            }
        })
    }
}

fn id(words: impl std::fmt::Display) -> ElementId {
    ElementId::Name(SharedString::from(words.to_string()))
}

fn plan_scope() -> kit::UndoScope {
    kit::UndoScope::new("session-plan")
}

/// A press in a plan that another page answers.
pub(crate) fn act(root: &mut SplatRoot, act: PlanAct) {
    let sessions = &mut root.app.sessions;
    match act {
        PlanAct::StartFight(path) => sessions.wants_fight = Some(path),
        PlanAct::Resume(run) => sessions.wants_resume = Some(run),
        PlanAct::ContinueFight(run) => sessions.wants_continue = Some(run),
        PlanAct::WholeRun(path) => sessions.wants_saved_run = Some(path),
        PlanAct::NewFight => sessions.wants_new_fight = true,
        PlanAct::NewGroup => {
            sessions.wants_new_group = true;
            sessions.group_session = sessions.gv_selected();
        }
        PlanAct::EditGroup(path) => {
            sessions.wants_group = Some(path);
            sessions.group_session = sessions.gv_selected();
        }
        PlanAct::EditEncounter(id) => sessions.wants_edit_encounter = Some(id),
        PlanAct::AddToFight(id) => sessions.wants_arrivals = Some(id),
        PlanAct::BackToRun => sessions.wants_back_to_run = true,
        PlanAct::ReadEntry(id) => sessions.wants_lookup_id = Some(id),
        PlanAct::OpenEventOnTimeline(id) => sessions.wants_event = Some(id),
    }
}

type Press = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

fn go(cx: &Context<SplatRoot>, to: PlanAct) -> Press {
    Box::new(kit::clicked(cx, move |root| act(root, to.clone())))
}

/// A click that changes the plan.
fn on(
    cx: &Context<SplatRoot>,
    change: impl Fn(&mut Sessions, &mut Book, &Plan<'_>) + 'static,
) -> Press {
    Box::new(kit::clicked(cx, move |root| {
        with_plan(root, |sessions, _, book, plan| change(sessions, book, plan));
    }))
}

fn small(words: impl Into<SharedString>) -> AnyElement {
    kit::secondary_text(words).into_any_element()
}

pub(crate) fn in_notes() -> AnyElement {
    let saved = colors().document.saved;
    kit::status(&kit::Status::new(icons::OK, "In notes", saved)).into_any_element()
}

/// The lead holds a whole control at the scroll edge.
const LEAD: Pixels = Density::Read.control();
/// Narrow plans keep the labels of the Add strip and lose the icons.
const ICONS_FROM: Pixels = px(380.0);

pub(super) fn render(
    root: &mut SplatRoot,
    carry: bool,
    placement: Placement,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let state = &root.pages.sessions.plan;
    let (scroll, height, more) = (state.scroll.clone(), state.height.get(), state.more_note);
    let limit = |more| height.map(|height| placement.limit(height, more));
    let group_open = root.app.encounters.group_open_in_plan();
    if root.app.sessions.gv_editing_group_here(group_open) {
        let editor = crate::gui::pages::encounters::render_group_in_plan(root, window, cx);
        let section = plan_scope().surface(div()).flex().flex_col();
        return section
            .h(limit(false).unwrap_or(theme::FORM_WIDTH))
            .child(div().flex_1().min_h_0().child(editor));
    }
    let opening = root.app.sessions.gv_take_plan_focus();
    let details = event_details(root, width - LEAD, window, cx);
    let strip = add_strip(root, width >= ICONS_FROM, opening, window, cx);
    let room = limit(false).map(|limit| limit - LEAD - XS * 2.);
    let Some((rows, lines)) = plan_rows(root, details, (opening, room), window, cx) else {
        return div();
    };
    let footer = footer(root, cx);
    let played = root.app.plan_in_play();
    let rests = played.map(|id| {
        crate::gui::pages::party::rest_lines(root, &AskedIn::Plan(id), &plan_scope(), cx)
    });
    let rests: Vec<_> = rests.into_iter().flatten().map(|(_, line)| line).collect();

    let sessions = &mut root.app.sessions;
    let scene = scene_field(sessions, cx);
    let shown = sessions.plan_view().show_changes;
    let index = root.app.lookup.index();
    let changes = (!rows.changes.is_empty()).then(|| {
        let heading = kit::FoldHeading::new("session-log-changes", "World changes", shown)
            .child(kit::text::group_label("World changes", rows.changes.len()))
            .on_toggle(kit::on_edit(cx, |root: &mut SplatRoot, show: &bool| {
                root.app.sessions.plan_view().show_changes = *show;
            }));
        let lines = rows.changes.iter().enumerate().filter(|_| shown);
        let lines = lines.map(|(at, change)| {
            let to = index
                .as_ref()
                .and_then(|index| index.destination_of(change.id));
            let link =
                kit::Link::object(id(format!("plan-log-owner-{at}")), change.name.clone(), to)
                    .wrap()
                    .on_click(go(cx, PlanAct::ReadEntry(change.id)));
            let line = kit::wrapping_row().gap_x(S).child(link);
            line.child(kit::body_text(change.words.clone()))
        });
        kit::v_flex().child(heading).children(lines)
    });
    let empty = lines.is_empty()
        && changes.is_none()
        && scene.is_none()
        && footer.is_empty()
        && rests.is_empty()
        && rows.list.is_empty();
    let empty = empty.then(|| {
        kit::secondary_text(match carry {
            true => "Choose Carry over to bring in last time’s notes.",
            false => "Nothing planned yet.",
        })
    });
    let shares = placement == Placement::Above && root.app.sessions.gv_event_open();
    let share = shares.then(|| {
        let label = ["More note space", "More plan space"][usize::from(more)];
        kit::Button::quiet("plan-share", label)
            .density(Density::Read)
            .on_click(kit::clicked(cx, move |root| {
                root.pages.sessions.plan.more_note = !more;
            }))
    });
    let strip = kit::wrapping_row()
        .gap_x(S)
        .justify_between()
        .child(strip)
        .children(share);
    let Lines { fold, rows, .. } = lines;
    let header = kit::v_flex().children(fold).child(strip).children(rests);
    let content = kit::v_flex()
        .w_full()
        .children(changes)
        .children(rows)
        .children(empty)
        .children(scene);
    let column = kit::scroll::fitting_column_with("session-plan", &scroll, content);
    let footer =
        (!footer.is_empty()).then(|| kit::v_flex().flex_none().gap(S).pt(S).children(footer));
    let section = plan_scope()
        .surface(div())
        .flex()
        .flex_col()
        .child(header.flex_none())
        .child(kit::layer::scroll_room_start(px(0.)))
        .child(column)
        .child(kit::layer::room_end())
        .children(footer);
    match limit(shares && more) {
        Some(limit) => section.max_h(limit),
        None => section.max_h_full(),
    }
}

fn footer(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Vec<AnyElement> {
    let scope = plan_scope();
    let group_open = root.app.encounters.group_open_in_plan();
    let sessions = &mut root.app.sessions;
    let session = sessions.gv_selected();
    let mut footer = Vec::new();
    if group_open && sessions.gv_list_playing() == session {
        let group = sessions
            .group_session
            .and_then(|id| sessions.gv_note_of(id));
        let place = group.map_or("another session".to_owned(), |note| {
            format!("“{}”", note.label())
        });
        let words = format!("A group is being assembled in the plan of {place}.");
        let open = kit::Button::secondary("plan-group-open", "Open in Session")
            .density(Density::Read)
            .on_click(kit::clicked(cx, |root| root.app.sessions.show_group_plan()));
        let message = kit::Message::new(kit::Tone::Info, words).action(open);
        footer.push(message.into_any_element());
    }
    let own = Sessions::act_here;
    footer.extend(super::acts(root, "session-plan-acts", &scope, own, cx));
    if root.app.sessions.group_session == session {
        footer.extend(kit::acts(
            "plan-group-discard",
            &scope,
            root.app.encounters.group_discard_in_plan(),
            cx,
            |root| &mut root.app.encounters,
            |page| &mut page.acts,
        ));
    }
    footer.extend(timeline::file_messages(root, cx));
    let mine: Vec<_> = root
        .app
        .timeline
        .acts_in(session)
        .map(|act| act.id)
        .collect();
    let shown = |act: &crate::design::acts::Act<_>| mine.contains(&act.id);
    footer.extend(timeline::acts(
        root,
        "plan-timeline-acts",
        &scope,
        shown,
        cx,
    ));
    footer
}

/// `Add`: Fight and Group (menus of what the campaign has), Scene, Rest, and the rarer kinds.
fn add_strip(
    root: &mut SplatRoot,
    icons: bool,
    opening: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    // A new session is for prep: the keyboard starts at Fight.
    let focus = root.pages.sessions.add_fight_focus.as_ref();
    let focus = focus.cloned().unwrap_or_else(|| cx.focus_handle());
    root.pages.sessions.add_fight_focus = Some(focus.clone());
    if opening {
        window.focus(&focus, cx);
    }
    let button = |key: &'static str, word: &'static str, icon| {
        let button = kit::Button::quiet(key, word).density(Density::Read);
        match icons {
            true => button.icon(icon),
            false => button.compact(),
        }
    };
    let fight = button("plan-add-fight-button", "Fight", icons::ENCOUNTERS)
        .name("Add a fight")
        .focus_handle(&focus);
    let group = button("plan-add-group-button", "Group", icons::GROUP).name("Add a group");
    let fight = add_menu(root, false, fight, window, cx);
    let group = add_menu(root, true, group, window, cx);
    let scene = button("plan-add-scene", "Scene", icons::CHECK_SQUARE)
        .name("Add a scene")
        .on_click(on(cx, |sessions, _, _| sessions.open_scene_field()));

    let unreadable = root.app.timeline.unreadable();
    let blocked = unreadable.map(|_| "The timeline file must be repaired first.");
    let add = |kind| {
        on(cx, move |sessions, book, plan| {
            sessions.add_event(kind, book, plan.saved_runs)
        })
    };
    let rest_blocked = root.app.plan_rest_blocker();
    let sends = root.app.rest_on_sheets(&Who::Party);
    let session = root.app.sessions.gv_selected();
    let play = match sends {
        true => "In play · D&D Beyond",
        false => "In play · Splat only",
    };
    let icon = crate::timeline::kind_icon(Kind::LongRest);
    let mut rests = kit::MenuButton::new(
        "plan-add-rest",
        button("plan-add-rest-button", "Rest", icon),
    );
    for (part, heading) in ["Reminder in the plan", "Timeline only", play]
        .into_iter()
        .enumerate()
    {
        for rest in Rest::BOTH {
            let labels = [
                rest.plan_label(),
                rest.record_label(),
                rest.party_label(sends),
            ];
            let item = kit::MenuItem::new(labels[part]).icon(rest.icon());
            let item = match rest {
                Rest::Short => item.heading_before(heading),
                Rest::Long => item,
            };
            rests = rests.item(match part {
                0 => item.on_click(on(cx, move |sessions, _, _| {
                    sessions.add_scene(rest.title(), "reminder");
                })),
                1 => item.blocked(blocked).on_click(add(rest.kind())),
                _ => item
                    .blocked(rest_blocked.clone())
                    .on_click(kit::clicked(cx, move |root| {
                        if let Some(session) = session {
                            root.app.ask_rest(rest, Who::Party, AskedIn::Plan(session));
                        }
                    })),
            });
        }
    }
    let more = kit::IconButton::overflow("plan-add-more-button", "More to add");
    let mut more = kit::MenuButton::icon("plan-add-more", more);
    for kind in [Kind::Day, Kind::Travel, Kind::Event] {
        let item = kit::MenuItem::new(kind.word())
            .icon(crate::timeline::kind_icon(kind))
            .blocked(blocked)
            .on_click(add(kind));
        more = more.item(match kind {
            Kind::Day => item.heading_before("Add to Timeline now"),
            _ => item,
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

/// The picker of an Add menu, and the names that it reads.
pub(in crate::gui::pages) type AddPicker = (
    gpui::Entity<AddView>,
    kit::picker::Hosted<
        AddView,
        kit::picker::Indexed<AddView, AddFile, crate::design::memo::Revision>,
    >,
);

pub(in crate::gui::pages) struct AddView {
    group: bool,
    names: Arc<AddNames>,
}

const MENU_WIDTH: Pixels = px(240.0);

/// An Add menu: a new one first, with the reason under it when it is blocked, then the
/// campaign's, with a search when they are many.
fn add_menu(
    root: &mut SplatRoot,
    group: bool,
    trigger: kit::Button,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let at = usize::from(group);
    let key = ["plan-add-fight", "plan-add-group"][at];
    let open = kit::menu::is_open(&key.into(), window, cx);
    let was_open = std::mem::replace(&mut root.pages.sessions.add_menu_open[at], open);
    let read = with_plan(root, |sessions, _, _, plan| {
        let blocked = if group {
            plan.group_blocked
        } else {
            plan.blocked
        };
        (sessions.add_names(plan), blocked.map(str::to_owned))
    });
    let Some((names, blocked)) = read.filter(|_| open) else {
        return kit::Popover::new(key, trigger, div()).into_any_element();
    };
    let icon = [icons::ENCOUNTERS, icons::GROUP][at];
    let kept = root.pages.sessions.add_menu[at].take();
    let (view, picker) = kept.filter(|_| was_open).unwrap_or_else(|| {
        let names = names.clone();
        let view = cx.new(|_| AddView { group, names });
        let choices = kit::picker::Indexed::new(|view: &AddView| {
            let names = &view.names;
            Some((names.revision, &names.lists[usize::from(view.group)]))
        });
        let host = cx.weak_entity();
        // A refusal keeps the menu, its words and its rows, and the picker shows why.
        let pick = move |_: &mut AddView, pick, window: &mut Window, cx: &mut Context<AddView>| {
            let kit::picker::Pick::Row(file) = pick else {
                return kit::Answer::Took;
            };
            let answer = host.update(cx, |root, cx| {
                cx.notify();
                with_plan(root, |sessions, _, _, plan| {
                    sessions.gv_menu_choose(group, &file, plan)
                })
            });
            if let Ok(Some(Err(why))) = answer {
                return kit::Answer::Refused(why.into());
            }
            kit::menu::close_open_popup(window, cx);
            kit::Answer::Took
        };
        let list = ["Fights", "Groups"][at];
        let key = id(format!("{key}-picker"));
        let source = (choices.icon(icon), view.clone());
        let picker = kit::picker::Hosted::new(key, list, source, None, pick, cx);
        (view, picker)
    });
    view.update(cx, |view, cx| {
        if view.names.revision != names.revision {
            view.names = names.clone();
            cx.notify();
        }
    });
    let new = kit::Button::quiet(id(format!("{key}-new")), ["New encounter", "New group"][at]);
    let new = match group {
        true => new.icon(icons::ADD),
        false => new
            .icon_after(icons::NEXT)
            .hint("Open Encounters to create a fight"),
    };
    let new = new
        .density(Density::Read)
        .blocked(blocked.clone())
        .on_click(cx.listener(move |root, _, window, cx| {
            act(
                root,
                if group {
                    PlanAct::NewGroup
                } else {
                    PlanAct::NewFight
                },
            );
            kit::menu::close_open_popup(window, cx);
            cx.notify();
        }));
    let why = blocked.map(|why| kit::secondary_text(why).pl(S + theme::ICON_SLOT));
    let many = names.lists[at].len() > crate::sessions::page::FIGHT_SEARCH_FROM;
    let search = many.then(|| {
        let field = picker.field(["Find a fight", "Find a group"][at], !was_open, cx);
        div().py(XS).w(MENU_WIDTH).child(field)
    });
    let list = picker.list(cx);
    let content = kit::v_flex()
        .min_w(MENU_WIDTH)
        .child(new)
        .children(why)
        .children(search)
        .children(list.map(|list| kit::v_flex().child(kit::rule().my(XS)).child(list)));
    root.pages.sessions.add_menu[at] = Some((view, picker));
    kit::Popover::new(key, trigger, content).into_any_element()
}

/// The place of a row among the rows that it can change places with.
#[derive(Clone)]
struct Place {
    name: String,
    ids: Rc<[RowId]>,
    at: usize,
    rows: Rc<Rows>,
    focus: FocusHandle,
}

impl Place {
    fn beside(&self, up: bool) -> Option<usize> {
        let to = match up {
            true => self.at.checked_sub(1)?,
            false => self.at + 1,
        };
        (to < self.ids.len()).then_some(to)
    }

    fn go(&self, root: &mut SplatRoot, to: usize) {
        with_plan(root, |sessions, _, book, _| {
            let (row, onto) = (&self.ids[self.at], &self.ids[to]);
            sessions.move_row(book, &self.rows, &self.name, row, onto);
        });
    }

    fn of(&self, id: &RowId) -> Option<usize> {
        self.ids.iter().position(|other| other == id)
    }
}

/// What a drag of a row carries.
#[derive(Clone)]
struct RowDrag(RowId, String);

/// A row that moves by `Alt+Up`, `Alt+Down` and a drag. A drop puts it in this row's place.
fn ordered(element: AnyElement, key: &str, place: Place, cx: &Context<SplatRoot>) -> AnyElement {
    let keys = place.clone();
    let row = div()
        .id(id(format!("plan-order-{key}")))
        .w_full()
        .on_key_down(cx.listener(move |root, event: &gpui::KeyDownEvent, _, cx| {
            let Some(up) = kit::key_list::move_up(event, cx) else {
                return;
            };
            cx.stop_propagation();
            if let Some(to) = keys.beside(up) {
                keys.go(root, to);
                cx.notify();
            }
        }))
        .child(element);
    let ghost = kit::drag::Ghost::new(icons::DRAG, place.name.clone());
    let drag = RowDrag(place.ids[place.at].clone(), place.name.clone());
    let row = kit::drag::source(row, Some((drag, ghost)));
    let (accepts, mark, to) = (place.clone(), place.clone(), place.at);
    let accepts = move |drag: &RowDrag, _: &App| accepts.of(&drag.0).is_some_and(|at| at != to);
    let mark = move |drag: &RowDrag| match mark.of(&drag.0) < Some(to) {
        true => kit::drag::Mark::After,
        false => kit::drag::Mark::Before,
    };
    let drop = cx.listener(move |root: &mut SplatRoot, drag: &RowDrag, _, cx| {
        if let Some(at) = place.of(&drag.0) {
            let name = drag.1.clone();
            Place {
                at,
                name,
                ..place.clone()
            }
            .go(root, to);
            cx.notify();
        }
    });
    kit::drag::target(row, accepts, mark, drop).into_any_element()
}

/// A row's menu. The kit puts the removals last.
fn row_menu(
    key: &str,
    name: &str,
    items: Vec<kit::MenuItem>,
    place: Option<&Place>,
    cx: &Context<SplatRoot>,
) -> AnyElement {
    let mut button = kit::IconButton::more(id(format!("plan-menu-button-{key}")), name);
    let mut moves = Vec::new();
    if let Some(place) = place {
        button = button.track(&place.focus);
        for up in [true, false] {
            if let Some(to) = place.beside(up) {
                let place = place.clone();
                let click = kit::clicked(cx, move |root| place.go(root, to));
                moves.push(kit::key_list::move_item(up).on_click(click));
            }
        }
    }
    let menu = kit::MenuButton::icon(id(format!("plan-menu-{key}")), button);
    let menu = items
        .into_iter()
        .chain(moves)
        .fold(menu, kit::MenuButton::item);
    row_menu_room(menu)
}

/// A short plan may have one row. Its menu can use the draft below that row.
fn row_menu_room(menu: kit::MenuButton) -> AnyElement {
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

/// One row: its lead, title and actions on one line, then the second line and the open details.
struct Line {
    lead: Option<AnyElement>,
    title: AnyElement,
    second: Option<AnyElement>,
    actions: Vec<AnyElement>,
    details: Option<AnyElement>,
}

impl Line {
    fn render(self) -> AnyElement {
        let lead = self.lead.map(|lead| {
            let slot = div().w(LEAD).flex_none().flex().justify_center();
            slot.pt(XS).child(lead)
        });
        let first = kit::flex_row()
            .items_start()
            .children(lead)
            .child(div().flex_1().min_w_0().mr(S).child(self.title))
            .child(kit::h_flex().gap(S).flex_none().children(self.actions));
        let under = |part| div().pl(LEAD).child(part);
        kit::v_flex()
            .w_full()
            .pt(XS)
            .child(first)
            .children(self.second.map(under))
            .children(self.details.map(|details| under(details).pt(S)))
            .child(kit::target(kit::scroll::row_rule().mt(XS), "Plan row rule"))
            .into_any_element()
    }
}

/// The arrow and the title of a row that opens are one key stop.
fn row_title(
    kind: &str,
    key: &str,
    words: &str,
    open: bool,
    cx: &Context<SplatRoot>,
) -> AnyElement {
    let toggle = key.to_owned();
    kit::FoldHeading::new(id(format!("plan-{kind}-{key}")), words.to_owned(), open)
        .child(
            kit::body_text(words.to_owned())
                .min_w_0()
                .pl(LEAD - theme::ICON_SLOT),
        )
        .on_toggle(cx.listener(move |root, _, _, cx| {
            root.app.sessions.toggle_row(toggle.clone());
            cx.notify();
        }))
        .into_any_element()
}

/// What every row reads.
struct Draw<'a> {
    rows: &'a Rc<Rows>,
    plan: &'a Plan<'a>,
    open: Option<String>,
    /// The first Start or Resume of the plan is its primary action.
    primary: bool,
    /// Whether a fight is open.
    live: bool,
    /// Why a group's editor did not open.
    refused: Option<Uuid>,
    from: Option<NoteFile>,
    scroll: &'a ScrollHandle,
}

impl Draw<'_> {
    fn fight_button(
        &mut self,
        key: &str,
        name: &str,
        saved: Option<&SavedRunInfo>,
        path: &str,
        cx: &Context<SplatRoot>,
    ) -> kit::Button {
        let (words, to) = match saved {
            Some(saved) => (
                crate::encounters::RESUME_FIGHT,
                PlanAct::Resume(saved.target()),
            ),
            None => ("Start fight", PlanAct::StartFight(path.to_owned())),
        };
        let first = std::mem::take(&mut self.primary);
        kit::Button::primary_when(first, id(format!("plan-start-{key}")), words)
            .icon(icons::RUN)
            .name(format!("{words}: {name}"))
            .density(Density::Read)
            .on_click(go(cx, to))
    }

    /// `Start another fight` and `Delete the saved run`.
    fn saved_items(
        saved: &SavedRunInfo,
        path: Option<&str>,
        blocked: Option<&str>,
        cx: &Context<SplatRoot>,
    ) -> Vec<kit::MenuItem> {
        let blocked = blocked.map(str::to_owned);
        let another = path.map(|path| {
            kit::MenuItem::new(crate::encounters::START_ANOTHER_FIGHT)
                .icon(icons::RUN)
                .blocked(blocked.clone())
                .on_click(go(cx, PlanAct::StartFight(path.to_owned())))
        });
        let delete = saved.id.map(|_| {
            let run = saved.target();
            kit::MenuItem::new("Delete the saved run")
                .removal()
                .blocked(blocked)
                .on_click(on(cx, move |sessions, book, plan| {
                    sessions.delete_run(&run, book, plan)
                }))
        });
        another.into_iter().chain(delete).collect()
    }

    fn event(
        &mut self,
        at: usize,
        sessions: &mut Sessions,
        book: &Book,
        details: &mut Option<AnyElement>,
        place: Option<&Place>,
        cx: &mut Context<SplatRoot>,
    ) -> AnyElement {
        let c = colors();
        let event = &book.events()[at];
        let (key, day) = (event.id.clone(), book.shape().days[at]);
        let label = event.label(day);
        let open = self.open.as_ref() == Some(&key);
        let status = book.fight_status(event, self.plan.saved_runs);
        let running = matches!(status, FightStatus::Live(_));
        let file = match status {
            FightStatus::Saved(file) => Some(file),
            _ => None,
        };
        let saved = file.filter(|file| file.standing == Standing::Unfinished);
        let ended = file.filter(|file| file.standing == Standing::Ended);

        let own = event.facts("");
        let day = (event.kind != Kind::Day && day > 0).then(|| format!("Day {day}"));
        let facts = day.into_iter().chain((!own.is_empty()).then_some(own));
        let mut second: Vec<AnyElement> = facts.map(small).collect();
        if event.run.is_none()
            && let Some(warning) = crate::timeline::time_warning(event)
        {
            let warning = kit::text(Type::Small, c.result.warning, warning);
            second.push(warning.into_any_element());
        }
        let summary = match event.run {
            Some(_) => status.summary(self.rows.continues == Some(at)),
            None => event.result.trim().to_owned(),
        };
        if running {
            let back = kit::Button::quiet(id(format!("plan-back-{key}")), summary)
                .on_click(go(cx, PlanAct::BackToRun));
            second.push(back.into_any_element());
        } else if !summary.is_empty() {
            second.push(small(summary));
        }
        if event.kind == Kind::LongRest && saved.is_none() && !running {
            let restores = crate::timeline::page::long_rest_status(event.restores);
            second.push(kit::status(&kit::Status::of(&restores)).into_any_element());
        }

        let mut items = Vec::new();
        let mut actions = Vec::new();
        let run = ended.and_then(|file| file.id).filter(|_| saved.is_none());
        if let Some(saved) = saved {
            let fight = event.run.and_then(|run| self.plan.fight_of_run.get(&run));
            let path = fight.map(|&at| self.plan.fights[at].path.as_str());
            items.extend(Self::saved_items(saved, path, None, cx));
            let resume = self.fight_button(&key, &label, Some(saved), "", cx);
            actions.push(resume.into_any_element());
        } else if let Some(run) = run {
            match sessions.plan_offer(&key, run, book) {
                Some(mut offer) => {
                    offer.file = file.map(SavedRunInfo::target);
                    if let Some(review) = offer.review() {
                        second.push(small(review));
                    }
                    let xp = id(format!("plan-xp-{key}"));
                    let xp = crate::gui::pages::run::xp_choice(xp, &offer, cx);
                    actions.push(xp.name(format!("Include XP: {label}")).into_any_element());
                    let add = kit::Button::quiet(id(format!("plan-rewards-{key}")), "Add rewards")
                        .name(format!("Add rewards: {label}"))
                        .density(Density::Read)
                        .on_click(on(cx, move |sessions, book, plan| {
                            sessions.add_plan_rewards(&offer, book, plan)
                        }));
                    actions.push(add.into_any_element());
                }
                None => actions.push(in_notes()),
            }
        }
        if event.run.is_none() {
            let linked = self.rows.linked.contains(&key);
            let link = crate::timeline::reference(event, book.shape().days[at]);
            let name = label.clone();
            let add = on(cx, move |sessions, _, _| {
                sessions.add_to_note(&link, name.clone());
            });
            if matches!(event.kind, Kind::Day | Kind::Travel) {
                let item = kit::MenuItem::new("Add to notes").icon(icons::ADD);
                let item = item.blocked(linked.then_some("Already in the notes."));
                items.push(item.on_click(add));
            } else if linked {
                actions.push(in_notes());
            } else {
                let button =
                    kit::Button::quiet(id(format!("plan-add-notes-{key}")), "Add to notes")
                        .name(format!("Add to notes: {label}"))
                        .density(Density::Read);
                actions.push(button.on_click(add).into_any_element());
            }
        }
        if travel::offered(event, self.plan.tables) {
            let journey = key.clone();
            let roll = kit::Button::quiet(id(format!("plan-roll-{key}")), "Roll for encounters")
                .density(Density::Read)
                .on_click(on(cx, move |sessions, book, plan| {
                    sessions.travel_act(book, &journey, travel::Act::Start, plan)
                }));
            actions.push(roll.into_any_element());
        }
        let gone = key.clone();
        items.push(
            kit::MenuItem::new("Delete event")
                .removal()
                .blocked(running.then_some("This fight is open. Close it first."))
                .on_click(on(cx, move |sessions, book, _| {
                    sessions.remove_event(&gone, book)
                })),
        );
        actions.push(row_menu(&format!("event-{key}"), &label, items, place, cx));

        let title = row_title("event", &key, &label, open, cx);
        if event.kind == Kind::Day && !open && second.is_empty() {
            return kit::h_flex()
                .gap(S)
                .child(title)
                .child(kit::rule().flex_1())
                .children(actions)
                .into_any_element();
        }
        let mut line = kit::flex_row().flex_wrap().items_baseline().gap_x(XS);
        for (at, part) in second.into_iter().enumerate() {
            line = line.children((at > 0).then(|| small("·"))).child(part);
        }
        Line {
            lead: None,
            title,
            second: Some(line.into_any_element()),
            actions,
            details: details.take_if(|_| open),
        }
        .render()
    }

    fn planned(
        &mut self,
        row: &Row,
        at: usize,
        place: Option<&Place>,
        cx: &mut Context<SplatRoot>,
    ) -> AnyElement {
        let c = colors();
        let (key, name) = (&row.key, &row.name);
        let rows = self.rows.clone();
        let remove = kit::MenuItem::new("Remove from plan").removal();
        let remove = remove.on_click(on(cx, move |sessions, _, _| {
            sessions.remove_row(&rows.list[at])
        }));
        match &row.what {
            What::Scene(scene) => self.scene(row, scene, remove, at, place, cx),
            What::Fight(at, day) => {
                let fight = &self.plan.fights[*at];
                let open_key = open_key(row, &fight.path);
                let open = self.open.as_ref() == Some(&open_key);
                let running = self.plan.open_encounter == Some(fight.id);
                let (words, strong) = fight_words(fight, day.as_deref(), running);
                let saved = fight.saved.as_ref();
                let second = match saved.filter(|_| !running) {
                    Some(_) => kit::status(&kit::Status::new(icons::RUN, words, c.muted))
                        .into_any_element(),
                    None => {
                        let strong = strong.into_iter().map(|range| {
                            let style = gpui::HighlightStyle {
                                color: Some(c.text),
                                font_weight: Some(gpui::FontWeight::SEMIBOLD),
                                ..Default::default()
                            };
                            (range, style)
                        });
                        let words = gpui::StyledText::new(words).with_highlights(strong);
                        kit::secondary_text("").child(words).into_any_element()
                    }
                };
                let mut items = Vec::new();
                if let Some(saved) = saved {
                    let path = Some(fight.path.as_str());
                    items = Self::saved_items(saved, path, self.plan.blocked, cx);
                }
                let edit = kit::MenuItem::new("Edit encounter").icon(icons::EDIT);
                items.push(edit.on_click(go(cx, PlanAct::EditEncounter(fight.id))));
                items.push(remove);
                let mut actions = Vec::new();
                if !running {
                    let button = self.fight_button(&open_key, name, saved, &fight.path, cx);
                    let blocked = self.plan.blocked.map(str::to_owned);
                    actions.push(button.blocked(blocked).into_any_element());
                }
                actions.push(row_menu(key, name, items, place, cx));
                let details = open.then(|| {
                    let members = fight.summary.members.iter();
                    let to = kit::markdown::link_index_of(cx)
                        .and_then(|index| index.destination_of(fight.id));
                    let read = id(format!("plan-read-encounter-{key}"));
                    let read = kit::Link::object(read, "Read encounter", to)
                        .on_click(go(cx, PlanAct::ReadEntry(fight.id)));
                    kit::v_flex()
                        .children(members.map(|member| kit::body_text(member.words())))
                        .child(read)
                        .into_any_element()
                });
                Line {
                    lead: None,
                    title: row_title("fight-open", &open_key, name, open, cx),
                    second: Some(second),
                    actions,
                    details,
                }
                .render()
            }
            What::Group(at) => {
                let group = &self.plan.groups[*at];
                let blocked = self.plan.group_blocked.map(str::to_owned);
                let open_key = open_key(row, &group.path);
                let open = self.open.as_ref() == Some(&open_key);
                let joins = self.plan.arrivals_open && !group.members.is_empty();
                let join_blocked = group.blocked_for(self.plan.arrivals_source);
                let warnings = group.warnings.iter().map(|warning| {
                    let words = crate::design::outcome::fault_words(warning);
                    words.as_str().to_owned()
                });
                let problems = group.own_problems().into_iter().map(str::to_owned);
                let refused = blocked.clone().filter(|_| self.refused == Some(group.id));
                let warnings = warnings.chain(problems).chain(refused);
                let warnings =
                    warnings.map(|words| kit::Message::new(kit::Tone::Warning, words).small());
                let second = kit::v_flex()
                    .gap(XS)
                    .child(small(format!("Group · {}", group.summary())))
                    .children(warnings)
                    .children(join_blocked.filter(|_| joins).map(small));
                let edit = go(cx, PlanAct::EditGroup(group.path.clone()));
                let mut items = vec![remove.blocked(blocked.clone())];
                let action = if joins {
                    let item = kit::MenuItem::new("Edit group").icon(icons::EDIT);
                    items.push(item.blocked(blocked).on_click(edit));
                    kit::Button::quiet(id(format!("plan-group-join-{key}")), "Add to fight…")
                        .icon(icons::ADD)
                        .name(format!("Add {name} to fight"))
                        .blocked(join_blocked)
                        .on_click(go(cx, PlanAct::AddToFight(group.id)))
                } else {
                    let word = match group.warnings.is_empty() {
                        true => "Edit",
                        false => "Edit group",
                    };
                    kit::Button::quiet(id(format!("plan-group-edit-{key}")), word)
                        .name(format!("Edit group {name}"))
                        .blocked(blocked)
                        .on_click(edit)
                };
                let details = open.then(|| {
                    let members = group.members.iter();
                    let members = members.map(|member| {
                        kit::body_text(format!("{} × {}", member.count, member.entry.name))
                    });
                    let none = group.members.is_empty();
                    kit::v_flex()
                        .children(none.then(|| small("No available members.")))
                        .children(members)
                        .into_any_element()
                });
                Line {
                    lead: None,
                    title: row_title("group", &open_key, name, open, cx),
                    second: Some(second.into_any_element()),
                    actions: vec![
                        action.density(Density::Read).into_any_element(),
                        row_menu(key, name, items, place, cx),
                    ],
                    details,
                }
                .render()
            }
            What::Many(paths, group) => {
                let warn = kit::icon(icons::WARN, Type::Body, c.result.warning);
                let words = format!("{} files match:", paths.len());
                let second = kit::v_flex()
                    .gap(XS)
                    .child(kit::Message::new(kit::Tone::Warning, words).small())
                    .children(paths.iter().map(|path| small(path.clone())));
                let blocked = self.plan.group_blocked.filter(|_| *group);
                let items = vec![remove.blocked(blocked.map(str::to_owned))];
                Line {
                    lead: Some(warn.into_any_element()),
                    title: kit::body_text(name.clone()).into_any_element(),
                    second: Some(second.into_any_element()),
                    actions: vec![row_menu(key, name, items, place, cx)],
                    details: None,
                }
                .render()
            }
        }
    }

    fn scene(
        &self,
        row: &Row,
        scene: &Scene,
        remove: kit::MenuItem,
        at: usize,
        place: Option<&Place>,
        cx: &mut Context<SplatRoot>,
    ) -> AnyElement {
        let (key, name, task) = (&row.key, &row.name, scene.task.clone());
        let done = task.done;
        let state = if done { "Done" } else { "Not done" };
        let ticked = task.clone();
        let lead = kit::Checkbox::new(id(format!("plan-scene-box-{}-{name}", task.at)), "", done)
            .name(format!("{state}: {name}"))
            .on_click(on(cx, move |sessions, _, _| sessions.tick(&ticked)));
        let title = kit::markdown(id(format!("plan-scene-{}", task.at)), task.words.clone())
            .row_words(done)
            .document(self.from.clone())
            .jump_in(self.scroll)
            .on_note(kit::on_edit(cx, |root: &mut SplatRoot, to| {
                root.app.sessions.gv_open_destination(to)
            }));
        let warning = colors().result.warning;
        let not_found = scene
            .not_found
            .then(|| kit::text(Type::Small, warning, "Not found").into_any_element());
        let second = scene.detail.clone().map(small).or(not_found);

        let mut items = Vec::new();
        for (fight, label) in scene.fights.iter().filter(|_| !self.live) {
            let one = scene.fights.len() == 1 && (!done || scene.logs.len() <= 1);
            let words = match one {
                true => "Start fight".to_owned(),
                false => format!("Start fight with {label}"),
            };
            let fight = fight.clone();
            let start = kit::MenuItem::new(words)
                .icon(icons::RUN)
                .blocked(self.plan.blocked.map(str::to_owned));
            items.push(start.on_click(on(cx, move |sessions, _, _| {
                sessions.wants_start_fight = Some(fight.clone());
            })));
        }
        let mut actions = Vec::new();
        if done && !scene.logs.is_empty() {
            let log = |which: usize| {
                let rows = self.rows.clone();
                on(cx, move |sessions, _, _| {
                    if let What::Scene(scene) = &rows.list[at].what {
                        sessions.log_scene(scene, which);
                    }
                })
            };
            let button = kit::Button::quiet(id(format!("plan-scene-log-{key}")), "Add to Log")
                .name(format!("Add to Log: {name}"))
                .density(Density::Read);
            actions.push(match scene.logs.len() {
                1 => button.on_click(log(0)).into_any_element(),
                _ => {
                    let choices = scene.logs.iter().enumerate();
                    let choices = choices
                        .map(|(at, (_, name))| kit::MenuItem::new(name.clone()).on_click(log(at)));
                    let button = button.icon_after(icons::DOWN);
                    let menu = kit::MenuButton::new(id(format!("scene-log-choice-{key}")), button);
                    row_menu_room(choices.fold(menu, kit::MenuButton::item))
                }
            });
        }
        let edit = cx.listener(move |root, _, window, cx| {
            let words = root.app.sessions.gv_note_snapshot();
            let words = words.and_then(|snapshot| task.edit_in(&snapshot.words));
            if let Some((note, words)) = super::note::page_editor(root).zip(words) {
                note.focus(window, cx);
                note.select(words, window, cx);
                cx.notify();
            }
        });
        items.push(
            kit::MenuItem::new("Edit scene")
                .icon(icons::EDIT)
                .on_click(edit),
        );
        items.push(match scene.nested {
            0 => remove,
            nested => {
                let lines = crate::design::count(nested, "nested line", "nested lines");
                remove.detail(format!("Includes {lines}"))
            }
        });
        actions.push(row_menu(key, name, items, place, cx));
        Line {
            lead: Some(lead.into_any_element()),
            title: title.into_any_element(),
            second,
            actions,
            details: None,
        }
        .render()
    }
}

/// The key of a planned row while it is open.
fn open_key(row: &Row, path: &str) -> String {
    let nth = row.key.rsplit('-').next().unwrap_or_default();
    format!("{path}-{nth}")
}

/// The heading over the scenes when they can fold, and the rows.
struct Lines {
    fold: Option<AnyElement>,
    rows: Vec<AnyElement>,
}

impl Lines {
    fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

fn plan_rows(
    root: &mut SplatRoot,
    mut details: Option<(String, AnyElement)>,
    (opening, room): (bool, Option<Pixels>),
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<(Rc<Rows>, Lines)> {
    let index = root.app.lookup.index();
    let state = &mut root.pages.sessions.plan;
    let scroll = state.scroll.clone();
    let mut focus = std::mem::take(&mut state.row_focus);
    let note = root.app.sessions.gv_selected_note();
    let from = note.and_then(|note| super::note::document(&root.app.campaigns, &note.path));
    let index: Option<&ContentIndex> = index.as_deref();
    let drawn = with_plan(root, |sessions, _, book, plan| {
        let rows = sessions.open_plan(book, plan, index);
        let session = sessions.gv_selected();
        let (primary, field) = (!sessions.asks_to_record, sessions.scene_field().is_some());
        let refused = sessions.plan_group_refused;
        let refused = refused.and_then(|(at, group)| (at == session).then_some(group));
        let view = sessions.plan_view();
        let shape = book.shape();
        let events = shape.of_session(session);

        // The scenes fold when all rows do not fit, unless the DM chose.
        let lines = |row: &Row| match &row.what {
            What::Scene(scene) => scene.detail.is_some() || scene.not_found,
            _ => true,
        };
        let height = |second| match second {
            true => LEAD + XS * 2. + Type::Small.line_px(),
            false => LEAD + XS * 2.,
        };
        let planned = rows.list.iter().map(|row| height(lines(row)));
        let all = planned.fold(height(true) * events.len() as f32, |sum, row| sum + row);
        let overflow = room.is_some_and(|room| all > room);
        let scenes = rows.scenes();
        let folds = scenes > 0 && events.len() + rows.list.len() > scenes;
        let folded = folds && view.folded.unwrap_or(overflow && !field);
        let fold = (folds && (overflow || view.folded.is_some())).then(|| {
            let words = crate::design::count(scenes, "scene", "scenes");
            kit::FoldHeading::new("plan-scene-fold", words.clone(), !folded)
                .child(kit::body_text(words))
                .on_toggle(kit::on_edit(cx, |root: &mut SplatRoot, open: &bool| {
                    root.app.sessions.plan_view().folded = Some(!open);
                }))
                .into_any_element()
        });

        let mut draw = Draw {
            rows: &rows,
            plan,
            open: view.open.clone(),
            primary,
            live: book.open_id().is_some(),
            refused,
            from,
            scroll: &scroll,
        };
        let reveal = view.reveal.take();
        let mut out = Vec::new();
        let mut handles = HashMap::new();
        let event_id = |at: &usize| RowId::Event(book.events()[*at].id.clone());
        let readable = book.unreadable().is_none();
        let event_ids: Rc<[RowId]> = events.iter().filter(|_| readable).map(event_id).collect();
        let shown = |row: &&Row| !(folded && row.is_scene());
        let mut item_ids: Vec<_> = rows.list.iter().filter(shown).collect::<Vec<_>>();
        item_ids.retain(|row| row.id.is_some());
        let mut item_ids: Vec<_> = item_ids.iter().filter_map(|row| row.id.clone()).collect();
        item_ids.dedup();
        let item_ids: Rc<[RowId]> = item_ids.into();
        let mut place = |ids: &Rc<[RowId]>, id: &RowId, name: &str| {
            let at = ids.iter().position(|other| other == id)?;
            let kept = handles
                .entry(id.clone())
                .or_insert_with(|| focus.remove(id).unwrap_or_else(|| cx.focus_handle()));
            Some(Place {
                name: name.to_owned(),
                ids: ids.clone(),
                at,
                rows: rows.clone(),
                focus: kept.clone(),
            })
        };
        let mut places: Vec<_> = Vec::new();
        for at in events {
            let event = &book.events()[*at];
            let name = event.label(book.shape().days[*at]);
            places.push(place(&event_ids, &event_id(at), &name));
        }
        for row in rows.list.iter().filter(shown) {
            let id = row.id.as_ref();
            places.push(id.and_then(|id| place(&item_ids, id, &row.name)));
        }
        let mut places = places.into_iter();

        for at in events {
            let place = places.next().flatten();
            let key = book.events()[*at].id.clone();
            let mut mine = details
                .take_if(|(open, _)| *open == key)
                .map(|(_, part)| part);
            let row = draw.event(*at, sessions, book, &mut mine, place.as_ref(), cx);
            let wanted = reveal == Some(Reveal::Event(key.clone()));
            out.push(finish(row, &key, place, wanted, cx));
        }
        let last = rows.list.iter().rposition(|row| row.at.is_some());
        let unfinished = |row: &Row| matches!(&row.what, What::Scene(scene) if !scene.task.done);
        let first = rows.list.iter().position(unfinished);
        let first = first.filter(|_| opening && !folds);
        for (at, row) in rows.list.iter().enumerate() {
            if !shown(&row) {
                continue;
            }
            let place = places.next().flatten();
            let element = draw.planned(row, at, place.as_ref(), cx);
            let path = match row.what {
                What::Fight(at, _) => plan.fights[at].path.as_str(),
                What::Group(at) => plan.groups[at].path.as_str(),
                _ => "",
            };
            let wanted = match &reveal {
                Some(Reveal::Added) => last == Some(at),
                Some(Reveal::Event(key)) => *key == open_key(row, path),
                None => false,
            };
            let element = finish(element, &row.key, place, wanted, cx);
            out.push(match first == Some(at) {
                true => kit::reveal::revealed(element, Some(kit::reveal::Align::Top)),
                false => element,
            });
        }
        if let Some(row) = sessions.gv_take_plan_row_focus()
            && let Some(handle) = handles.get(&row)
        {
            window.focus(handle, cx);
        }
        (rows.clone(), Lines { fold, rows: out }, handles)
    });
    let (rows, lines, handles) = drawn?;
    root.pages.sessions.plan.row_focus = handles;
    Some((rows, lines))
}

/// The row with its place in the order. A `wanted` row comes into view: its head and the first
/// field under it, not all of a tall open row.
fn finish(
    row: AnyElement,
    key: &str,
    place: Option<Place>,
    wanted: bool,
    cx: &Context<SplatRoot>,
) -> AnyElement {
    let row = match place {
        Some(place) => ordered(row, key, place, cx),
        None => row,
    };
    if !wanted {
        return row;
    }
    let head = LEAD + Type::Small.line_px() + Density::Scan.control() * 2.;
    let reveal = kit::on_prepaint(move |mut bounds, window, cx| {
        bounds.size.height = bounds.size.height.min(head);
        kit::reveal::ask(bounds, kit::reveal::Align::Least, window, cx);
    });
    let row = div().relative().w_full().child(row).child(reveal);
    row.into_any_element()
}

/// The open event's fields: how a played fight ended, the checks of a journey, its words.
fn event_details(
    root: &mut SplatRoot,
    room: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<(String, AnyElement)> {
    let key = root.app.sessions.plan_view().open.clone()?;
    let book = &root.app.timeline;
    let at = book.position(&key)?;
    let event = book.events()[at].clone();
    let mut column = kit::v_flex().gap(XS);
    if let Some(run) = event.run {
        column = if book.open_id() == Some(run) {
            column.child(small(
                "This fight is running. Its final HP shows here when it ends.",
            ))
        } else {
            column.children(fight_block(root, &key, run, room, window, cx))
        };
        let place = detail::event_field(&key, "Where", |event| &mut event.place, event.place, cx);
        column = column.child(kit::field("Where", None, None, place));
        return Some((key, column.into_any_element()));
    }
    let hint = checks::setup_hint(root, &key);
    let block = travel::shown(&event).then(|| travel_block(root, at, cx));
    let title = detail::event_field(&key, "Title", |event| &mut event.title, event.title, cx);
    let notes = id(format!("plan-event-notes-{key}"));
    let notes = notes::field(root, &key, notes, 2, window, cx);
    let ruling = (event.kind == Kind::LongRest).then(|| {
        let (rest, restores) = (key.clone(), event.restores);
        let press = on(cx, move |_, book, _| book.set_restores(&rest, !restores));
        detail::rest_ruling(id(format!("plan-rest-ruling-{key}")), restores, true, press)
    });
    let to = PlanAct::OpenEventOnTimeline(key.clone());
    let link = id(format!("plan-event-timeline-{key}"));
    let column = column
        .children(hint)
        .children(block)
        .child(kit::field("Title", None, None, title))
        .child(notes)
        .children(ruling)
        .child(kit::Link::new(link, "Timeline").on_click(go(cx, to)));
    Some((key, column.into_any_element()))
}

/// **How long** of the open journey, then its checks.
fn travel_block(root: &mut SplatRoot, at: usize, cx: &mut Context<SplatRoot>) -> AnyElement {
    let index = root.app.lookup.index();
    let rows = with_plan(root, |sessions, _, book, plan| {
        sessions.open_plan(book, plan, index.as_deref())
    });
    let rows = rows.unwrap_or_default();
    let tables = index.map(|index| index.loot_sources().tables.clone());
    let tables = tables.unwrap_or_default();
    let book = &root.app.timeline;
    let (event, start) = (&book.events()[at], book.shape().starts[at]);
    let (key, length) = (event.id.clone(), event.duration.clone());
    let help = travel::span(start, &length).or_else(|| {
        let unread = crate::timeline::read_duration(&length).is_none();
        unread.then(|| crate::timeline::LENGTH_HELP.to_owned())
    });
    let focus = std::mem::take(&mut root.app.sessions.travel().focus_length);
    let length =
        detail::event_field(&key, "How long", |event| &mut event.duration, length, cx).focus(focus);
    let plans = |name: &str| rows.plans(name);
    let block = checks::render_in(root, checks::Host::Plan, &key, (&tables, &plans), cx);
    kit::v_flex()
        .pt(XS)
        .child(kit::field("How long", help.map(Into::into), None, length))
        .child(block)
        .into_any_element()
}

/// The end of a played fight: its players' HP in the order of the party, and its Log, newest
/// first.
fn fight_block(
    root: &mut SplatRoot,
    key: &str,
    run: Uuid,
    room: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let (fight, party, path) = with_plan(root, |sessions, _, _, plan| {
        let path = plan.saved_runs.unique(run).map(|row| row.path.clone());
        (sessions.played_fight(run, plan), plan.party.to_vec(), path)
    })?;
    let fight = match &*fight {
        Ok(fight) => fight,
        Err(why) => {
            let message = kit::Message::new(kit::Tone::Warning, why.clone());
            return Some(message.into_any_element());
        }
    };
    let c = colors();
    let known = |n: Option<i64>| n.map_or_else(|| "?".to_owned(), |n| n.to_string());
    let cells: Vec<_> = in_party_order(&fight.rows, &party)
        .into_iter()
        .map(|row| {
            let first = row.name.split_whitespace().next().unwrap_or(&row.name);
            let hp = crate::design::fraction(known(row.hp), known(row.max_hp));
            let temp =
                (row.temporary_hp > 0).then(|| crate::design::temp_hp_text(row.temporary_hp));
            let absent = (!row.present).then(|| "Absent".to_owned());
            let conditions = row
                .conditions
                .iter()
                .map(|condition| condition.words().to_string());
            let facts = temp.iter().cloned().chain(absent).chain(conditions);
            let whole = facts.fold(format!("{}: {hp} HP", row.name), |all, fact| {
                format!("{all} · {fact}")
            });
            let ink = kit::hp::hp_color(crate::design::hp_state(row.hp, row.max_hp));
            let temp = temp.map_or_else(String::new, |temp| format!(" {temp}"));
            (first.to_owned(), format!(" {hp}"), temp, ink, whole)
        })
        .collect();
    let widths = cells.iter().map(|(first, hp, temp, ..)| {
        kit::measure::width(window, Type::Small, &format!("{first}{hp}{temp}"))
    });
    let widest = widths.fold(px(0.0), Pixels::max);
    let across = if widest * 3. + S * 2. <= room { 3. } else { 2. };
    let cells = cells.into_iter().enumerate();
    let cells = cells.map(|(at, (first, hp, temp, ink, whole))| {
        let cell = kit::flex_row()
            .id(id(format!("plan-fight-cell-{key}-{at}")))
            .w((room - S * (across - 1.)) / across)
            .flex_wrap()
            .child(small(first))
            .child(kit::text(Type::Small, ink, hp))
            .child(kit::text(Type::Small, c.hp.temp, temp))
            .tooltip(kit::tooltip::tip(whole.clone().into()));
        kit::target(cell, whole)
    });
    let grid = kit::flex_row()
        .flex_wrap()
        .gap_x(S)
        .gap_y(XS)
        .children(cells);

    let open = root.app.sessions.plan_view().show_log;
    let log = kit::FoldHeading::new(id(format!("plan-fight-log-{key}")), "Log", open)
        .child(kit::body_text("Log"))
        .on_toggle(kit::on_edit(cx, |root: &mut SplatRoot, open: &bool| {
            root.app.sessions.plan_view().show_log = *open;
        }));
    let whole = kit::Link::new(id(format!("plan-fight-run-{key}")), "Whole run");
    let whole = match path {
        Some(path) => whole.on_click(go(cx, PlanAct::WholeRun(path))),
        None => whole,
    };
    let line = kit::Link::new(id(format!("plan-fight-timeline-{key}")), "Timeline")
        .on_click(go(cx, PlanAct::OpenEventOnTimeline(key.to_owned())));
    let links = kit::wrapping_row()
        .gap_x(XS)
        .child(log)
        .child(small("·"))
        .child(whole)
        .child(small("·"))
        .child(line);
    // A third of the reader's measure.
    let fits = (theme::READER_MEASURE / 3. / Type::Small.line_px()) as usize;
    let entries = fight.log.iter().take(fits).enumerate().filter(|_| open);
    let entries = entries.map(|(at, entry)| {
        let entry = entry.replace(['\n', '\r'], " ");
        kit::text::one_line(Type::Small, c.muted, entry.clone())
            .id(id(format!("plan-fight-log-{key}-{at}")))
            .tooltip(kit::tooltip::tip(entry.into()))
    });
    let more = fight.log.len().saturating_sub(fits);
    let more = (open && more > 0).then(|| {
        let lines = crate::design::count(more, "more line", "more lines");
        small(format!("Whole run has {lines}."))
    });
    let block = kit::v_flex().gap(XS).child(grid).child(links);
    Some(block.children(entries).children(more).into_any_element())
}

/// The Scene field, and `Link a note`, which puts the link at the end of the words.
fn scene_field(sessions: &mut Sessions, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let (session, words) = sessions.scene_field()?;
    let words = words.to_owned();
    let view = sessions.plan_view();
    let (focus, error) = (std::mem::take(&mut view.focus_now), view.link_error.clone());
    let blocked = words.trim().is_empty().then_some("Type the scene first.");
    let notes = crate::gui::links::Notes;
    let link = kit::Picker::new("plan-scene-link", "Link a note", notes, cx)
        .placeholder("Link a note")
        .search_name("Find a note")
        .create("Create")
        .on_pick(move |root, pick, _, cx| {
            let field = root.app.sessions.scene_field();
            let typed = field.filter(|(owner, _)| *owner == session);
            let Some(typed) = typed.map(|(_, words)| words.trim_end().to_owned()) else {
                return kit::Answer::Took;
            };
            match crate::gui::links::picked(root, pick) {
                Ok(link) => {
                    let words = format!("{typed} {link}").trim_start().to_owned();
                    root.app.sessions.type_scene(session, words);
                }
                Err(why) if !why.is_empty() => {
                    root.app.sessions.plan_view().link_error = Some(why);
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
        .on_escape(kit::on_act(cx, |root: &mut SplatRoot| {
            root.app.sessions.close_scene_field()
        }))
        .on_change(kit::on_edit(
            cx,
            move |root: &mut SplatRoot, words: &str| {
                root.app.sessions.type_scene(session, words.to_owned());
            },
        ))
        .on_enter(kit::on_act(cx, |root: &mut SplatRoot| {
            root.app.sessions.add_typed_scene()
        }));
    let close = kit::Button::quiet("plan-scene-cancel", "Close")
        .density(Density::Read)
        .on_click(on(cx, |sessions, _, _| sessions.close_scene_field()));
    let add = kit::Button::secondary("plan-scene-add", "Add")
        .blocked(blocked)
        .density(Density::Read)
        .on_click(on(cx, |sessions, _, _| sessions.add_typed_scene()));
    // Equal words in two sessions still have their own field.
    let column = kit::v_flex()
        .id(id(format!("plan-scene-{session}")))
        .gap(XS)
        .pt(S)
        .child(field)
        .child(link)
        .children(error.map(|error| kit::Message::new(kit::Tone::Error, error).small()))
        .children(blocked.map(small))
        .child(kit::button::form_actions(close, add));
    Some(column.into_any_element())
}
