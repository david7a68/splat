//! The plan of a session: the Add strip, the session's events, then its fights, scenes and
//! groups in the order of the note.
use super::with_plan;
use crate::encounter_run::{SavedRunInfo, Standing};
use crate::gui::pages::timeline::{self, checks, detail, notes};
use crate::gui::theme::{self, Density, L, S, Type, TypeExt as _, TypeFace as _, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::lookup::{ContentIndex, NoteFile};
use crate::rests::{AskedIn, Rest, Who};
use crate::sessions::page::{
    AddFile, AddNames, Item, Plan, PlanAct, Reveal, Row, RowId, Rows, Scene, Sessions, What,
    fight_words, in_party_order,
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
    /// The plan opened: it goes to its first open scene when its height is known.
    to_first: bool,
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

type Press = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

fn go(cx: &Context<SplatRoot>, to: PlanAct) -> Press {
    Box::new(kit::clicked(cx, move |root| root.app.plan_act(to.clone())))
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

fn action(key: String, words: &'static str) -> kit::Button {
    kit::Button::quiet(id(key), words).density(Density::Read)
}

fn warning(words: impl Into<SharedString>) -> AnyElement {
    kit::text(Type::Small, colors().result.warning, words).into_any_element()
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
    let empty = lines.rows.is_empty()
        && changes.is_none()
        && scene.is_none()
        && footer.is_empty()
        && rests.is_empty()
        && rows.list.is_empty()
        && rows.xp.is_none();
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
    let header = kit::v_flex()
        .children(lines.fold)
        .child(strip)
        .children(rests);
    let content = kit::v_flex()
        .w_full()
        .children(changes)
        .children(lines.rows)
        .children(rows.xp.clone().map(small))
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
            root.app.plan_act(match group {
                true => PlanAct::NewGroup,
                false => PlanAct::NewFight,
            });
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

/// The place of a row among the rows that it can change places with, as they were drawn.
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
        let to = if up {
            self.at.checked_sub(1)?
        } else {
            self.at + 1
        };
        (to < self.ids.len()).then_some(to)
    }

    fn go(&self, root: &mut SplatRoot, to: usize) {
        with_plan(root, |sessions, _, book, _| {
            sessions.move_row(book, &self.rows, &self.name, &self.ids, (self.at, to));
        });
    }

    /// `row` moves by `Alt+Up`, `Alt+Down` and a drag. A drop puts it in this row's place.
    fn ordered(self, row: AnyElement, key: &str, cx: &Context<SplatRoot>) -> AnyElement {
        let keys = self.clone();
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
            .child(row);
        let ghost = kit::drag::Ghost::new(icons::DRAG, self.name.clone());
        let row = kit::drag::source(row, Some((RowDrag(self.clone()), ghost)));
        // A row of the other kind, or of another order, is no place for the drop.
        let from = |drag: &RowDrag, here: &Self| {
            let there = drag.0.ids.iter().position(|id| *id == here.ids[here.at]);
            there
                .map(|to| (drag.0.at, to))
                .filter(|(from, to)| from != to)
        };
        let (accepts, mark) = (self.clone(), self.clone());
        let accepts = move |drag: &RowDrag, _: &App| from(drag, &accepts).is_some();
        let mark = move |drag: &RowDrag| match from(drag, &mark) {
            Some((at, to)) if at < to => kit::drag::Mark::After,
            _ => kit::drag::Mark::Before,
        };
        let drop = cx.listener(move |root: &mut SplatRoot, drag: &RowDrag, _, cx| {
            if let Some((_, to)) = from(drag, &self) {
                drag.0.go(root, to);
                cx.notify();
            }
        });
        kit::drag::target(row, accepts, mark, drop).into_any_element()
    }
}

/// What a drag of a row carries: the row and the order that it was drawn in.
#[derive(Clone)]
struct RowDrag(Place);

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

/// One row: its lead, title and actions on one line, then its facts and the open details.
#[derive(Default)]
struct Line {
    key: String,
    name: String,
    lead: Option<AnyElement>,
    /// `None` for a row that opens: its name is its title.
    title: Option<AnyElement>,
    open: bool,
    second: Vec<AnyElement>,
    actions: Vec<AnyElement>,
    /// Its menu. The kit puts the removals last.
    items: Vec<kit::MenuItem>,
    details: Option<AnyElement>,
    /// A day with nothing to say is a line between the events.
    day: bool,
}

impl Line {
    fn render(mut self, place: Option<Place>, cx: &Context<SplatRoot>) -> AnyElement {
        let key = self.key;
        let mut button = kit::IconButton::more(id(format!("plan-menu-button-{key}")), &self.name);
        if let Some(place) = &place {
            button = button.track(&place.focus);
            for up in [true, false] {
                if let Some(to) = place.beside(up) {
                    let place = place.clone();
                    let click = kit::clicked(cx, move |root| place.go(root, to));
                    self.items
                        .push(kit::key_list::move_item(up).on_click(click));
                }
            }
        }
        let menu = kit::MenuButton::icon(id(format!("plan-menu-{key}")), button);
        let menu = self.items.into_iter().fold(menu, kit::MenuButton::item);
        self.actions.push(row_menu_room(menu));
        let title = self.title.unwrap_or_else(|| {
            // The arrow and the title of a row that opens are one key stop.
            let toggle = key.clone();
            let words = kit::body_text(self.name.clone()).min_w_0();
            kit::FoldHeading::new(id(format!("plan-row-{key}")), self.name, self.open)
                .child(words.pl(LEAD - theme::ICON_SLOT))
                .on_toggle(cx.listener(move |root, _, _, cx| {
                    root.app.sessions.toggle_row(toggle.clone());
                    cx.notify();
                }))
                .into_any_element()
        });
        let row = if self.day && !self.open && self.second.is_empty() {
            kit::h_flex()
                .gap(S)
                .child(title)
                .child(kit::rule().flex_1())
                .children(self.actions)
        } else {
            let lead = self.lead.map(|lead| {
                let slot = div().w(LEAD).flex_none().flex().justify_center();
                slot.pt(XS).child(lead)
            });
            let first = kit::flex_row()
                .items_start()
                .children(lead)
                .child(div().flex_1().min_w_0().mr(S).child(title))
                .child(kit::h_flex().gap(S).flex_none().children(self.actions));
            let under = |part| div().pl(LEAD).child(part);
            let second = match self.second.len() {
                0 => None,
                1 => self.second.pop(),
                _ => {
                    let line = kit::flex_row().flex_wrap().items_baseline().gap_x(XS);
                    let parts = self.second.into_iter().enumerate();
                    let line = parts.fold(line, |line, (at, part)| {
                        line.children((at > 0).then(|| small("·"))).child(part)
                    });
                    Some(line.into_any_element())
                }
            };
            kit::v_flex()
                .w_full()
                .pt(XS)
                .child(first)
                .children(second.map(under))
                .children(self.details.map(|details| under(details).pt(S)))
                .child(kit::target(kit::scroll::row_rule().mt(XS), "Plan row rule"))
        };
        match place {
            Some(place) => place.ordered(row.into_any_element(), &key, cx),
            None => row.into_any_element(),
        }
    }
}

/// A `wanted` row comes into view: its head and the first field under it, not all of a tall open
/// row.
fn wanted(row: AnyElement) -> AnyElement {
    let head = LEAD + Type::Small.line_px() + Density::Scan.control() * 2.;
    let reveal = kit::on_prepaint(move |mut bounds, window, cx| {
        bounds.size.height = bounds.size.height.min(head);
        kit::reveal::ask(bounds, kit::reveal::Align::Least, window, cx);
    });
    let row = div().relative().w_full().child(row).child(reveal);
    row.into_any_element()
}

/// What every row reads.
struct Draw<'a> {
    rows: &'a Rc<Rows>,
    plan: &'a Plan<'a>,
    open: Option<String>,
    /// The fields of the open event.
    details: Option<AnyElement>,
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
    fn is_open(&self, key: &str) -> bool {
        self.open.as_deref() == Some(key)
    }

    fn fight_button(
        &mut self,
        key: &str,
        name: &str,
        (words, to): (&'static str, PlanAct),
        cx: &Context<SplatRoot>,
    ) -> kit::Button {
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
        let another = path.map(|path| {
            kit::MenuItem::new(crate::encounters::START_ANOTHER_FIGHT)
                .icon(icons::RUN)
                .on_click(go(cx, PlanAct::StartFight(path.to_owned())))
        });
        let delete = saved.id.map(|_| {
            let run = saved.target();
            kit::MenuItem::new("Delete the saved run")
                .removal()
                .on_click(on(cx, move |sessions, book, plan| {
                    sessions.delete_run(&run, book, plan)
                }))
        });
        let items = another.into_iter().chain(delete);
        items
            .map(|item| item.blocked(blocked.map(str::to_owned)))
            .collect()
    }

    fn event(
        &mut self,
        at: usize,
        sessions: &mut Sessions,
        book: &Book,
        cx: &mut Context<SplatRoot>,
    ) -> Line {
        let event = &book.events()[at];
        let (key, day) = (event.id.clone(), book.shape().days[at]);
        let label = event.label(day);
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
        if event.run.is_none() {
            second.extend(crate::timeline::time_warning(event).map(warning));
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
        if let Some(saved) = saved {
            let fight = event.run.and_then(|run| self.plan.fight_of_run.get(&run));
            let path = fight.map(|&at| self.plan.fights[at].path.as_str());
            items.extend(Self::saved_items(saved, path, None, cx));
            let to = (
                crate::encounters::RESUME_FIGHT,
                PlanAct::Resume(saved.target()),
            );
            let resume = self.fight_button(&key, &label, to, cx);
            actions.push(resume.into_any_element());
        } else if let Some((file, run)) = ended.and_then(|file| Some((file, file.id?))) {
            match sessions.plan_offer(&key, run, book) {
                Some(mut offer) => {
                    offer.file = Some(file.target());
                    second.extend(offer.review().map(small));
                    let xp = id(format!("plan-xp-{key}"));
                    let xp = crate::gui::pages::run::xp_choice(xp, &offer, cx);
                    actions.push(xp.name(format!("Include XP: {label}")).into_any_element());
                    let add = action(format!("plan-rewards-{key}"), "Add rewards")
                        .name(format!("Add rewards: {label}"))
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
                let button = action(format!("plan-add-notes-{key}"), "Add to notes");
                let button = button.name(format!("Add to notes: {label}")).on_click(add);
                actions.push(button.into_any_element());
            }
        }
        if travel::offered(event, self.plan.tables) {
            let journey = key.clone();
            let roll = action(format!("plan-roll-{key}"), "Roll for encounters").on_click(on(
                cx,
                move |sessions, book, plan| {
                    sessions.travel_act(book, &journey, travel::Act::Start, plan)
                },
            ));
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
        let open = self.is_open(&key);
        Line {
            key,
            name: label,
            open,
            second,
            actions,
            items,
            details: self.details.take_if(|_| open),
            day: event.kind == Kind::Day,
            ..Line::default()
        }
    }

    fn planned(&mut self, at: usize, cx: &Context<SplatRoot>) -> Line {
        let rows = self.rows;
        let row = &rows.list[at];
        let pressed = rows.clone();
        let remove = kit::MenuItem::new("Remove from plan").removal();
        let remove = remove.on_click(on(cx, move |sessions, _, _| {
            sessions.remove_row(&pressed.list[at])
        }));
        let line = Line {
            key: row.key.clone(),
            name: row.name.clone(),
            open: self.is_open(&row.key),
            ..Line::default()
        };
        match &row.what {
            What::Scene(scene) => self.scene(line, scene, at, remove, cx),
            What::Fight(at, day) => self.fight(line, *at, day.as_deref(), remove, cx),
            What::Group(at) => self.group(line, *at, remove, cx),
            What::Many(paths, group) => {
                let words = format!("{} files match:", paths.len());
                let second = kit::v_flex()
                    .gap(XS)
                    .child(kit::Message::new(kit::Tone::Warning, words).small())
                    .children(paths.iter().map(|path| small(path.clone())));
                let warn = kit::icon(icons::WARN, Type::Body, colors().result.warning);
                let blocked = self.plan.group_blocked.filter(|_| *group);
                Line {
                    lead: Some(warn.into_any_element()),
                    title: Some(kit::body_text(line.name.clone()).into_any_element()),
                    second: vec![second.into_any_element()],
                    items: vec![remove.blocked(blocked.map(str::to_owned))],
                    ..line
                }
            }
        }
    }

    fn fight(
        &mut self,
        line: Line,
        at: usize,
        day: Option<&str>,
        remove: kit::MenuItem,
        cx: &Context<SplatRoot>,
    ) -> Line {
        let (c, plan) = (colors(), self.plan);
        let fight = &plan.fights[at];
        let running = plan.open_encounter == Some(fight.id);
        let (words, strong) = fight_words(fight, day, running);
        let saved = fight.saved.as_ref();
        let second = if saved.is_some() && !running {
            kit::status(&kit::Status::new(icons::RUN, words, c.muted)).into_any_element()
        } else {
            let strong = strong.into_iter().map(|range| {
                let style = gpui::HighlightStyle {
                    color: Some(c.text),
                    font_weight: Some(gpui::FontWeight::SEMIBOLD),
                    ..Default::default()
                };
                (range, style)
            });
            let words = gpui::StyledText::new(words).with_highlights(strong);
            let line = div().ty(Type::Small).text_color(c.muted);
            line.child(words).into_any_element()
        };
        let path = fight.path.as_str();
        let mut items = saved.map_or_else(Vec::new, |saved| {
            Self::saved_items(saved, Some(path), plan.blocked, cx)
        });
        let edit = kit::MenuItem::new("Edit encounter").icon(icons::EDIT);
        items.push(edit.on_click(go(cx, PlanAct::EditEncounter(fight.id))));
        items.push(remove);
        let start = (!running).then(|| {
            let to = match saved {
                Some(saved) => (
                    crate::encounters::RESUME_FIGHT,
                    PlanAct::Resume(saved.target()),
                ),
                None => ("Start fight", PlanAct::StartFight(path.to_owned())),
            };
            let button = self.fight_button(&line.key, &line.name, to, cx);
            button
                .blocked(plan.blocked.map(str::to_owned))
                .into_any_element()
        });
        let details = line.open.then(|| {
            let members = fight.summary.members.iter();
            let to =
                kit::markdown::link_index_of(cx).and_then(|index| index.destination_of(fight.id));
            let read = id(format!("plan-read-encounter-{}", line.key));
            let read = kit::Link::object(read, "Read encounter", to)
                .on_click(go(cx, PlanAct::ReadEntry(fight.id)));
            let members = members.map(|member| kit::body_text(member.words()));
            kit::v_flex()
                .children(members)
                .child(read)
                .into_any_element()
        });
        Line {
            second: vec![second],
            actions: start.into_iter().collect(),
            items,
            details,
            ..line
        }
    }

    fn group(&self, line: Line, at: usize, remove: kit::MenuItem, cx: &Context<SplatRoot>) -> Line {
        let (key, name, group) = (&line.key, &line.name, &self.plan.groups[at]);
        let blocked = self.plan.group_blocked.map(str::to_owned);
        let joins = self.plan.arrivals_open && !group.members.is_empty();
        let join_blocked = group.blocked_for(self.plan.arrivals_source);
        let warnings = group.warnings.iter().map(|warning| warning.text.clone());
        let problems = group.own_problems().into_iter().map(str::to_owned);
        let refused = blocked.clone().filter(|_| self.refused == Some(group.id));
        let warnings = warnings.chain(problems).chain(refused);
        let warnings = warnings.map(|words| kit::Message::new(kit::Tone::Warning, words).small());
        let second = kit::v_flex()
            .gap(XS)
            .child(small(format!("Group · {}", group.summary())))
            .children(warnings)
            .children(join_blocked.filter(|_| joins).map(small));
        let edit = go(cx, PlanAct::EditGroup(group.path.clone()));
        let mut items = vec![remove.blocked(blocked.clone())];
        let act = if joins {
            let item = kit::MenuItem::new("Edit group").icon(icons::EDIT);
            items.push(item.blocked(blocked).on_click(edit));
            action(format!("plan-group-join-{key}"), "Add to fight…")
                .icon(icons::ADD)
                .name(format!("Add {name} to fight"))
                .blocked(join_blocked)
                .on_click(go(cx, PlanAct::AddToFight(group.id)))
        } else {
            let word = match group.warnings.is_empty() {
                true => "Edit",
                false => "Edit group",
            };
            action(format!("plan-group-edit-{key}"), word)
                .name(format!("Edit group {name}"))
                .blocked(blocked)
                .on_click(edit)
        };
        let details = line.open.then(|| {
            let members = group
                .members
                .iter()
                .map(|member| kit::body_text(format!("{} × {}", member.count, member.entry.name)));
            let none = group.members.is_empty();
            kit::v_flex()
                .children(none.then(|| small("No available members.")))
                .children(members)
                .into_any_element()
        });
        Line {
            second: vec![second.into_any_element()],
            actions: vec![act.into_any_element()],
            items,
            details,
            ..line
        }
    }

    fn scene(
        &self,
        line: Line,
        scene: &Scene,
        at: usize,
        remove: kit::MenuItem,
        cx: &Context<SplatRoot>,
    ) -> Line {
        let (key, name, task) = (&line.key, &line.name, scene.task.clone());
        let done = task.done;
        let state = if done { "Done" } else { "Not done" };
        let ticked = task.clone();
        let lead = kit::Checkbox::new(id(format!("plan-scene-box-{key}")), "", done)
            .name(format!("{state}: {name}"))
            .on_click(on(cx, move |sessions, _, _| sessions.tick(&ticked)));
        let title = kit::markdown(id(format!("plan-scene-{key}")), task.words.clone())
            .row_words(done)
            .document(self.from.clone())
            .jump_in(self.scroll)
            .on_note(kit::on_edit(cx, |root: &mut SplatRoot, to| {
                root.app.sessions.gv_open_destination(to)
            }));
        let not_found = scene.not_found.then(|| warning("Not found"));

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
                let fight = crate::requests::Ask::StartFight(fight.clone());
                sessions.asks.push(fight);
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
            let button = action(format!("plan-scene-log-{key}"), "Add to Log")
                .name(format!("Add to Log: {name}"));
            actions.push(match scene.logs.len() {
                1 => button.on_click(log(0)).into_any_element(),
                _ => {
                    let button = button.icon_after(icons::DOWN);
                    let menu = kit::MenuButton::new(id(format!("scene-log-choice-{key}")), button);
                    let choices = scene.logs.iter().enumerate();
                    row_menu_room(choices.fold(menu, |menu, (at, (_, name))| {
                        menu.item(kit::MenuItem::new(name.clone()).on_click(log(at)))
                    }))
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
        let item = kit::MenuItem::new("Edit scene").icon(icons::EDIT);
        items.push(item.on_click(edit));
        let nested = self.rows.list[at].item.as_ref();
        items.push(match nested.map_or(0, Item::nested_lines) {
            0 => remove,
            nested => {
                let lines = crate::design::count(nested, "nested line", "nested lines");
                remove.detail(format!("Includes {lines}"))
            }
        });
        Line {
            lead: Some(lead.into_any_element()),
            title: Some(title.into_any_element()),
            second: scene
                .detail
                .clone()
                .map(small)
                .into_iter()
                .chain(not_found)
                .collect(),
            actions,
            items,
            ..line
        }
    }
}

/// The heading over the scenes when they can fold, and the rows.
struct Lines {
    fold: Option<AnyElement>,
    rows: Vec<AnyElement>,
}

fn plan_rows(
    root: &mut SplatRoot,
    details: Option<AnyElement>,
    (opening, room): (bool, Option<Pixels>),
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<(Rc<Rows>, Lines)> {
    let index = root.app.lookup.index();
    let state = &mut root.pages.sessions.plan;
    let scroll = state.scroll.clone();
    state.to_first |= opening;
    let opening = room.is_some() && std::mem::take(&mut state.to_first);
    let mut focus = std::mem::take(&mut state.row_focus);
    let note = root.app.sessions.gv_selected_note();
    let from = note.and_then(|note| super::note::document(&root.app.campaigns, &note.path));
    let index: Option<&ContentIndex> = index.as_deref();
    let drawn = with_plan(root, |sessions, _, book, plan| {
        let rows = sessions.open_plan(book, plan, index);
        let session = sessions.gv_selected();
        let (primary, field) = (!sessions.asks_to_record, sessions.scene_field().is_some());
        let refused = sessions.plan_group_refused;
        let view = sessions.plan_view();
        let shape = book.shape();
        let events = shape.of_session(session);

        // The scenes fold when all rows do not fit, unless the DM chose.
        let height = |row: &Row| match &row.what {
            What::Scene(scene) if scene.detail.is_none() && !scene.not_found => LEAD + XS * 2.,
            _ => LEAD + XS * 2. + Type::Small.line_px(),
        };
        let event = LEAD + XS * 2. + Type::Small.line_px();
        let all = rows.list.iter().map(height);
        let all = all.fold(event * events.len() as f32, |sum, row| sum + row);
        let overflow = room.is_some_and(|room| all > room);
        let scenes = rows.scenes();
        let folds = scenes > 0 && events.len() + rows.list.len() > scenes;
        let reveal = view.reveal.take();
        let last = rows.list.iter().rposition(|row| row.item.is_some());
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
            details,
            primary,
            live: book.open_id().is_some(),
            refused: refused.and_then(|(at, group)| (at == session).then_some(group)),
            from,
            scroll: &scroll,
        };
        let mut handles = HashMap::new();
        let mut place = |ids: &Rc<[RowId]>, id: &RowId, name: &str, cx: &mut Context<SplatRoot>| {
            let at = ids.iter().position(|other| other == id)?;
            let kept = handles.entry(id.clone());
            let kept =
                kept.or_insert_with(|| focus.remove(id).unwrap_or_else(|| cx.focus_handle()));
            Some(Place {
                name: name.to_owned(),
                ids: ids.clone(),
                at,
                rows: rows.clone(),
                focus: kept.clone(),
            })
        };
        let show = |line: Line, place, added: bool, cx: &Context<SplatRoot>| {
            let asked = match &reveal {
                Some(Reveal::Row(key)) => *key == line.key,
                Some(Reveal::Added) => added,
                None => false,
            };
            let row = line.render(place, cx);
            if asked { wanted(row) } else { row }
        };
        let mut out = Vec::new();

        let ids = events.iter().filter(|_| book.unreadable().is_none());
        let ids: Rc<[RowId]> = ids
            .map(|at| RowId::Event(book.events()[*at].id.clone()))
            .collect();
        for at in events {
            let line = draw.event(*at, sessions, book, cx);
            let place = place(&ids, &RowId::Event(line.key.clone()), &line.name, cx);
            out.push(show(line, place, false, cx));
        }
        let shown = |row: &Row| !(folded && row.is_scene());
        let ids = rows.list.iter().filter(|row| shown(row));
        let mut ids: Vec<RowId> = ids.filter_map(|row| row.id.clone()).collect();
        ids.dedup();
        let ids: Rc<[RowId]> = ids.into();
        let unfinished = |row: &Row| matches!(&row.what, What::Scene(scene) if !scene.task.done);
        let first = rows.list.iter().position(unfinished);
        let first = first.filter(|_| opening && !folds);
        for (at, row) in rows.list.iter().enumerate().filter(|(_, row)| shown(row)) {
            let place = row
                .id
                .as_ref()
                .and_then(|id| place(&ids, id, &row.name, cx));
            let row = show(draw.planned(at, cx), place, last == Some(at), cx);
            out.push(match first == Some(at) {
                true => kit::reveal::revealed(row, Some(kit::reveal::Align::Top)),
                false => row,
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

/// The open event's fields: how a played fight ended, the checks of a journey, its words.
fn event_details(
    root: &mut SplatRoot,
    room: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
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
        return Some(column.into_any_element());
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
    Some(column.into_any_element())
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
        .on_enter(kit::on_act(cx, move |root: &mut SplatRoot| {
            root.app.sessions.add_typed_scene(session)
        }));
    let close = kit::Button::quiet("plan-scene-cancel", "Close")
        .density(Density::Read)
        .on_click(on(cx, |sessions, _, _| sessions.close_scene_field()));
    let add = kit::Button::secondary("plan-scene-add", "Add")
        .blocked(blocked)
        .density(Density::Read)
        .on_click(on(cx, move |sessions, _, _| {
            sessions.add_typed_scene(session)
        }));
    // Equal words in two sessions still have their own field.
    let column = kit::v_flex()
        .id(id(format!("plan-scene-{session}")))
        .relative()
        .gap(XS)
        .pt(S)
        .child(field)
        .child(link)
        .children(error.map(|error| kit::Message::new(kit::Tone::Error, error).small()))
        .child(kit::button::form_with_hint(
            Some(close),
            blocked.map(small),
            add,
        ))
        .children(focus.then(|| kit::reveal::reveal(kit::reveal::Align::Least)));
    Some(column.into_any_element())
}
