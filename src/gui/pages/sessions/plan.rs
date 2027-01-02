//! What the session's note cannot do in its own lines: the Add strip, the session's events, then
//! the fights and groups of its plan, in the order of the note.
use super::{id, with_plan};
use crate::encounter_run::{PlanPlace, RunTarget, SavedRunInfo, Standing};
use crate::gui::kit::WithTooltip as _;
use crate::gui::pages::timeline::{self, checks, detail, notes};
use crate::gui::theme::{self, Density, L, S, Type, TypeFace as _, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::rests::{AskedIn, Rest, Who};
use crate::sessions::page::{
    AddFile, Plan, PlanAct, PlannedFight, Reveal, RowId, Rows, Sessions, What, in_party_order,
    planned_fight,
};
use crate::timeline::{Book, FightStatus, Kind, checks as travel};
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, IntoElement, ParentElement, Pixels, ScrollHandle,
    SharedString, Styled, Window, div, prelude::*, px,
};
use std::rc::Rc;
use uuid::Uuid;

/// The most used of the names that `sessions::plan_section` reads.
const PLAN_HEADINGS: &str =
    "Splat reads the plan under “Plan for tonight”, “Plan”, “Prep”, “Scenes” or “Tonight”.";

/// A menu over the draft stops before the editor's scroll bar.
pub(super) fn menu_lane() -> Pixels {
    theme::SCROLL_BAR_WIDTH + kit::note_editor::frame_inset()
}

#[derive(Default)]
pub(crate) struct State {
    pub(super) scroll: ScrollHandle,
}

/// The plan as the page places it: beside the note, or above it with the rows on the note's page.
pub(super) struct Drawn {
    /// The Add strip, the rests of the play and the open Scene field.
    pub head: Div,
    pub rows: Div,
}

impl Drawn {
    pub(super) fn beside(self, scroll: &ScrollHandle) -> Div {
        let rows = kit::scroll_column("session-plan", self.rows)
            .fit()
            .on_page();
        let column = kit::v_flex().size_full().child(self.head);
        column.child(rows.tracked(scroll))
    }
}

type Press = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

fn go(cx: &Context<SplatRoot>, to: PlanAct) -> Press {
    Box::new(kit::clicked(cx, move |root| {
        super::fight::plan(root, to.clone())
    }))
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

fn delete_fight(root: &mut SplatRoot, run: &RunTarget) {
    let plan = with_plan(root, |sessions, _, book, plan| {
        sessions.run_deletion(run, book, plan)
    });
    if let Some(deletion) = plan.flatten() {
        let run = run.clone();
        root.delete_note(deletion, move |root, deletion| {
            with_plan(root, |sessions, _, book, plan| {
                sessions.delete_run(&run, deletion, book, plan)
            });
        });
    }
}

pub(super) fn action(key: impl std::fmt::Display, words: &'static str) -> kit::Button {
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

pub(crate) fn other_reward_notes(
    offer: &crate::sessions::page::RewardOffer,
    cx: &Context<SplatRoot>,
) -> Vec<AnyElement> {
    offer
        .other_notes()
        .map(|(note, words)| {
            let Some(note) = note else {
                return warning(words);
            };
            let key = id(format!("reward-note-{}-{note}", offer.run));
            kit::Link::new(key, words)
                .small()
                .wrap()
                .on_click(kit::clicked(cx, move |root| root.app.open_session(note)))
                .into_any_element()
        })
        .collect()
}

/// The lead holds a whole control at the scroll edge.
const LEAD: Pixels = Density::Read.control();
/// Narrow plans keep the labels of the Add strip and lose the icons.
const ICONS_FROM: Pixels = px(380.0);

/// In a narrow draft the Add heading uses the space around the strip.
pub(super) fn strip_gap(width: Pixels) -> Pixels {
    if width < theme::PANEL_MIN_WIDTH {
        px(0.)
    } else {
        XS
    }
}

pub(super) fn render(
    root: &mut SplatRoot,
    rows: &Rc<Rows>,
    carry: bool,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Drawn {
    let opening = std::mem::take(&mut root.app.sessions.plan_view().opens);
    let index = root.app.lookup.index();
    let details = event_details(root, rows, width, window, cx);
    let lines = plan_rows(root, rows, details, window, cx);

    let sessions = &mut root.app.sessions;
    let scene = scene_field(sessions, width, cx);
    let shown = sessions.plan_view().show_changes;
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
                    .strong()
                    .wrap()
                    .on_click(go(cx, PlanAct::ReadEntry(change.id)));
            let line = kit::wrapping_row().gap_x(S).child(link);
            line.child(kit::body_text(change.words.clone()))
        });
        kit::v_flex().child(heading).children(lines)
    });
    let empty = lines.is_empty() && scene.is_none() && rows.fight_warning().is_none();
    // The note scrolls to the new task on Enter. Its field stays at the Add
    // strip, even when Events and the note share a scroll.
    let head = head(root, rows, scene, width, window, cx);
    let empty = empty.then(|| {
        let first = match carry {
            true => "Choose Carry over to bring in last time’s notes.",
            false => "No fights or events yet.",
        };
        [first, PLAN_HEADINGS].map(kit::secondary_text)
    });
    let rows = kit::v_flex()
        .relative()
        .w_full()
        .children(changes)
        .children(lines)
        .children(rows.xp.clone().map(small))
        .children(empty.into_iter().flatten())
        // Events that open start at their first row.
        .children(opening.then(|| kit::reveal::reveal(kit::reveal::Align::Top)));
    Drawn { head, rows }
}

/// The Add strip and this plan's rest messages. They stay while **Events** is closed.
pub(super) fn head(
    root: &mut SplatRoot,
    rows: &Rows,
    scene: Option<AnyElement>,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let strip = add_strip(root, width, window, cx);
    let selected = root.app.sessions.gv_selected();
    let scope = kit::PaneStop::new("session-plan");
    let rests = selected.and_then(|id| {
        let lines = crate::gui::pages::party::rest_lines(root, &AskedIn::Plan(id), &scope, cx);
        // The Add strip has no fixed height. Limit the messages as for a session notice.
        let footer = kit::panes::message_footer("session-rests", lines)?;
        Some(footer.max_h(window.viewport_size().height / 3.0))
    });
    // Keep file and property names on their own line. A warning about a
    // repeated fight can sit beside Add and leave the first event in view.
    let mut problem = super::fight::warning(rows);
    let strip = if !rows.has_invalid_fight_links()
        && let Some(warning) = problem.take()
    {
        kit::wrapping_row()
            .gap_x(L)
            .child(strip)
            .child(warning)
            .into_any_element()
    } else {
        strip
    };
    kit::v_flex()
        .flex_none()
        .child(strip)
        .children(rests)
        .children(scene)
        .children(problem)
}

/// What the open plan says at the foot of the page.
pub(super) fn results(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Vec<AnyElement> {
    let session = root.app.sessions.gv_selected();
    let mut rows = Vec::new();
    rows.extend(timeline::file_messages(root, cx));
    rows.extend(timeline::acts(
        "plan-timeline-acts",
        root.app.timeline.acts_in(session),
        cx,
    ));
    rows
}

/// `Add`: Fight and Group (menus of what the campaign has), Scene, Rest, and the rarer kinds.
fn add_strip(
    root: &mut SplatRoot,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let icons = width >= ICONS_FROM;
    let button = |key: &'static str, word: &'static str, icon| {
        let button = action(key, word);
        match icons {
            true => button.icon(icon),
            false => button.compact(),
        }
    };
    let fight = button("plan-add-fight-button", "Fight", icons::ENCOUNTERS).name("Add a fight");
    let group = button("plan-add-group-button", "Group", icons::GROUP).name("Add a group");
    let fight = fight.when(!icons, kit::Button::flush);
    let fight = add_menu(root, false, fight, cx);
    let group = add_menu(root, true, group, cx);
    let scene = button("plan-add-scene", "Scene", icons::CHECK_SQUARE)
        .name("Add a scene")
        .on_click(cx.listener(|root, _, window, cx| {
            super::session::open_events(root, window, cx);
            root.app.sessions.open_scene_field();
            cx.notify();
        }));

    let blocked = root.app.timeline.add_blocked();
    let add = |kind| {
        cx.listener(move |root, _, window, cx| {
            super::session::open_events(root, window, cx);
            timeline::add_kind(root, kind, None, window, cx);
        })
    };
    let sends = root.app.rest_on_sheets(&Who::Party);
    let session = root.app.sessions.gv_selected();
    let play = format!("Now · {}", root.app.party_rest_goes());
    let icon = crate::timeline::kind_icon(Kind::LongRest);
    let mut rests = kit::MenuButton::new(
        "plan-add-rest",
        button("plan-add-rest-button", "Rest", icon),
    );
    // The reason needs each sheet, so a closed menu does not ask for it.
    let rest_blocked = rests
        .is_open(window, cx)
        .then(|| root.app.plan_rest_blocker())
        .flatten();
    for (part, heading) in [
        "Later · a task in the plan",
        "Already taken · Timeline",
        &play,
    ]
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
                Rest::Short => item.heading_before(heading.to_owned()),
                Rest::Long => item,
            };
            rests = rests.item(match part {
                0 => item.on_click(on(cx, move |sessions, _, _| {
                    sessions.plan_rest(rest.kind());
                })),
                1 => item.blocked(blocked).on_click(add(rest.kind())),
                // The result of the rest and its Undo are in Events.
                _ => item.blocked(rest_blocked.clone()).on_click(cx.listener(
                    move |root, _, window, cx| {
                        if let Some(session) = session {
                            super::session::open_events(root, window, cx);
                            root.app.ask_rest(rest, Who::Party, AskedIn::Plan(session));
                            cx.notify();
                        }
                    },
                )),
            });
        }
    }
    let more = kit::IconButton::overflow("plan-add-more-button", "More to add");
    let mut more = kit::MenuButton::new("plan-add-more", more);
    for kind in [Kind::Day, Kind::Travel, Kind::Event] {
        let label = match kind {
            Kind::Day => root.app.timeline.start_day_label(session),
            _ => kind.word().to_owned(),
        };
        let item = kit::MenuItem::new(label)
            .icon(crate::timeline::kind_icon(kind))
            .blocked(blocked)
            .on_click(add(kind));
        more = more.item(match kind {
            Kind::Day => item.heading_before("Add to Timeline now"),
            _ => item,
        });
    }
    // Keep the choices on one line. In the smallest draft Add stands above them.
    let choices = kit::h_flex()
        .flex_none()
        .child(fight)
        .child(group)
        .child(scene)
        .child(rests)
        .child(
            div()
                .relative()
                .child(more)
                .children(timeline::choices(root, window, cx)),
        );
    kit::wrapping_row()
        .pl(kit::note_editor::frame_inset())
        .py(strip_gap(width))
        .child(kit::secondary_text("Add").pr(XS).flex_none())
        .child(choices)
        .into_any_element()
}

impl kit::Identity<SplatRoot> for AddFile {}

type FilePicker = kit::picker::Hosted<
    SplatRoot,
    kit::picker::Indexed<SplatRoot, AddFile, crate::design::memo::Revision>,
>;

/// What an open Add menu holds: a new one first, with the reason under it when it is blocked,
/// then the campaign's. The field also names a new one.
struct AddMenu {
    key: &'static str,
    group: bool,
    blocked: Option<String>,
    root: gpui::Entity<SplatRoot>,
}

const MENU_WIDTH: Pixels = px(240.0);

fn add_menu(
    root: &mut SplatRoot,
    group: bool,
    trigger: kit::Button,
    cx: &Context<SplatRoot>,
) -> kit::MenuButton {
    let at = usize::from(group);
    let key = ["plan-add-fight", "plan-add-group"][at];
    let menu = with_plan(root, |sessions, _, _, plan| {
        // The picker reads the names of this plan.
        sessions.add_names(plan);
        AddMenu {
            key,
            group,
            blocked: [plan.blocked, plan.group_blocked][at].map(str::to_owned),
            root: cx.entity(),
        }
    });
    let Some(menu) = menu else {
        return kit::MenuButton::new(key, trigger);
    };
    let name = ["Find or name a fight", "Find or name a group"][at];
    kit::picker::menu(key, trigger, name, menu.header(), move |cx| menu.picker(cx))
}

impl AddMenu {
    fn picker(&self, cx: &mut App) -> FilePicker {
        use kit::picker::Proposal;
        let group = self.group;
        let (list, icon) = match group {
            true => ("Groups", icons::GROUP),
            false => ("Fights", icons::ENCOUNTERS),
        };
        let choices = kit::picker::Indexed::new(match group {
            true => |root: &SplatRoot| root.app.sessions.names_to_add(1),
            false => |root: &SplatRoot| root.app.sessions.names_to_add(0),
        });
        let choices = choices.row_at(match group {
            true => |root: &SplatRoot, at| add_row(root, 1, at),
            false => |root: &SplatRoot, at| add_row(root, 0, at),
        });
        // A refusal keeps the menu, its words and its rows, and the picker shows why.
        let pick = move |root: &mut SplatRoot,
                         pick,
                         _: &str,
                         window: &mut Window,
                         cx: &mut Context<SplatRoot>| {
            cx.notify();
            let added = match pick {
                kit::picker::Pick::Row(file) => with_plan(root, |sessions, _, _, plan| {
                    sessions.gv_menu_choose(group, &file, plan)
                }),
                // A group needs a creature before it can be saved, so its editor opens.
                kit::picker::Pick::Create(name) if group => {
                    if let Err(why) = root.app.encounters.check_new_name(&name) {
                        return kit::Answer::Refused(why.into());
                    }
                    root.app.plan_act(PlanAct::NewGroup(name));
                    None
                }
                kit::picker::Pick::Create(name) => Some(root.app.plan_new_fight(&name)),
                kit::picker::Pick::Clear => None,
            };
            if let Some(Err(why)) = added {
                return kit::Answer::Refused(why.into());
            }
            kit::menu::close_open_popup(window, cx);
            kit::Answer::Took
        };
        let source = (choices.icon(icon), self.root.clone());
        let key = id(format!("{}-picker", self.key));
        let create = ["Create encounter", "Create group"][usize::from(group)];
        let create = self.blocked.is_none().then(|| create.into());
        let picker = kit::picker::Hosted::new(key, list, source, create, pick, cx).stacked();
        picker.create_as(match group {
            true => |root, name| Proposal::Create(root.app.encounters.next_group_name(name)),
            false => |root, name| {
                let encounters = &root.app.encounters;
                match encounters.check_new_name(name) {
                    Ok(()) => Proposal::Create(name.to_owned()),
                    Err(_) if encounters.has_fight_name(name) => Proposal::Listed,
                    Err(why) => Proposal::Blocked(why),
                }
            },
        })
    }
}

fn add_row(root: &SplatRoot, list: usize, at: usize) -> kit::picker::PickerRow<AddFile> {
    use kit::picker::{Detail, PickerRow};
    let draft = |id| root.app.encounters.draft_fight(id);
    let row = root.app.sessions.name_to_add(list, at, draft);
    let (row, facts) = row.expect("a row of the list");
    let row = PickerRow::choice(row, None, Detail::Path);
    let detail = match row.detail {
        path if facts.is_empty() => path,
        Some(Detail::Path(path)) => Some(Detail::PathThen(path, facts.into())),
        _ => Some(Detail::Words(facts.into())),
    };
    PickerRow { detail, ..row }
}

impl AddMenu {
    fn header(&self) -> Div {
        let (key, group) = (self.key, self.group);
        let new = id(format!("{key}-new"));
        let (label, hint, act) = match group {
            true => {
                let act = PlanAct::NewGroup(String::new());
                ("New group", "Open Encounters to create a group", act)
            }
            false => {
                let hint = "Open Encounters to create a fight";
                ("New encounter", hint, PlanAct::NewFight)
            }
        };
        let new = kit::Button::quiet(new, label);
        let new = new.icon_after(icons::NEXT).hint(hint);
        let root = self.root.clone();
        let new = new
            .density(Density::Read)
            .blocked(self.blocked.clone())
            .on_click(move |_, window, cx| {
                root.update(cx, |root, cx| {
                    root.app.plan_act(act.clone());
                    cx.notify();
                });
                kit::menu::close_open_popup(window, cx);
            });
        let why = self.blocked.clone().map(kit::secondary_text);
        kit::v_flex()
            .flex_none()
            .child(new)
            .children(why.map(|why| why.pl(S + theme::ICON_SLOT)))
    }
}

/// The place of a row among the rows that it can change places with, as they were drawn.
#[derive(Clone)]
struct Place {
    name: String,
    ids: Rc<[RowId]>,
    at: usize,
    link: usize,
    rows: Rc<Rows>,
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
            sessions.move_row(
                book,
                &self.rows,
                &self.name,
                &self.ids,
                (self.at, to, self.link),
            );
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
        // A row alone in its part has no other place, so it starts no drag.
        let drag = (self.ids.len() > 1).then(|| {
            let ghost = kit::drag::Ghost::new(icons::DRAG, self.name.clone());
            (self.clone(), ghost)
        });
        let row = kit::drag::source(row, drag);
        // A row of the other kind, or of another order, is no place for the drop.
        let onto = |drag: &Self, here: &Self| {
            let to = drag.ids.iter().position(|id| *id == here.ids[here.at]);
            to.filter(|to| *to != drag.at)
        };
        let here = self.clone();
        let mark = move |drag: &Self, _: &App| {
            let down = onto(drag, &here)? > drag.at;
            Some([kit::drag::Mark::Before, kit::drag::Mark::After][usize::from(down)])
        };
        let drop = cx.listener(move |root: &mut SplatRoot, drag: &Self, _, cx| {
            if let Some(to) = onto(drag, &self) {
                drag.go(root, to);
                cx.notify();
            }
        });
        kit::drag::target_with_feedback(row, mark, drop).into_any_element()
    }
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
        let button = kit::IconButton::more(id(format!("plan-menu-button-{key}")), &self.name);
        if let Some(place) = &place {
            for up in [true, false] {
                if let Some(to) = place.beside(up) {
                    let place = place.clone();
                    let click = kit::clicked(cx, move |root| place.go(root, to));
                    self.items
                        .push(kit::key_list::move_item(up).on_click(click));
                }
            }
        }
        let menu = kit::MenuButton::new(id(format!("plan-menu-{key}")), button);
        let menu = self.items.into_iter().fold(menu, kit::MenuButton::item);
        self.actions.push(menu.into_any_element());
        // The words stand on the line of the lead and the buttons.
        let words = self.title.map(|title| {
            let title = div().min_w_0().child(title);
            let line = kit::h_flex().min_h(Density::Scan.control());
            line.child(title).into_any_element()
        });
        let title = words.unwrap_or_else(|| {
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
        let actions = kit::h_flex().gap(S).children(self.actions);
        let named = kit::list::with_actions(title, actions).min_w_0();
        let row = if self.day && !self.open && self.second.is_empty() {
            kit::h_flex()
                .gap(S)
                .child(named)
                .child(kit::rule().flex_1())
        } else {
            let lead = self.lead.map(|lead| {
                let slot = div().w(LEAD).flex_none().flex().justify_center();
                slot.pt(XS).child(lead)
            });
            let first = kit::flex_row()
                .items_start()
                .children(lead)
                .child(named.items_start());
            let under = |part| div().pl(LEAD).child(part);
            let second = match self.second.len() {
                0 | 1 => self.second.pop(),
                _ => Some(kit::fact::dotted_facts(self.second).into_any_element()),
            };
            kit::v_flex()
                .w_full()
                .pt(XS)
                .child(first)
                .children(second.map(under))
                .children(self.details.map(|details| under(details).pt(S)))
                .child(kit::target(kit::scroll::row_rule().mt(XS), "Plan row rule"))
        };
        let row = kit::menu::row_shortcuts(row, id(format!("plan-menu-{key}")));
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
}

impl Draw<'_> {
    fn is_open(&self, key: &str) -> bool {
        self.open.as_deref() == Some(key)
    }

    fn fight_button(
        &mut self,
        key: &str,
        name: &str,
        to: PlanAct,
        cx: &Context<SplatRoot>,
    ) -> kit::Button {
        let words = match (&to, &self.plan.open_fight) {
            (PlanAct::Resume(..), _) => crate::encounters::RESUME_FIGHT,
            (PlanAct::BackToRun, Some(open)) => open.back,
            _ => "Start fight",
        };
        let first = std::mem::take(&mut self.primary);
        kit::Button::primary_when(first, id(format!("plan-action-{key}")), words)
            .icon(icons::RUN)
            .name(format!("{words}: {name}"))
            .density(Density::Read)
            .on_click(go(cx, to))
    }

    fn start(path: &str, place: Option<PlanPlace>) -> PlanAct {
        match place {
            Some(place) => PlanAct::StartPlanned(path.to_owned(), place),
            None => PlanAct::StartFight(path.to_owned()),
        }
    }

    /// `Start another fight` and `Delete the saved fight`.
    fn saved_items(
        &self,
        saved: &SavedRunInfo,
        path: Option<&str>,
        place: Option<PlanPlace>,
        cx: &Context<SplatRoot>,
    ) -> Vec<kit::MenuItem> {
        let another = path.map(|path| {
            kit::MenuItem::new(crate::encounters::START_ANOTHER_FIGHT)
                .icon(icons::RUN)
                .blocked((self.plan.fight_blocked)(saved.source, None))
                .on_click(go(cx, Self::start(path, place)))
        });
        let delete = saved.id.map(|id| {
            let run = saved.target();
            let runs = self.plan.saved_runs;
            let blocked = self.plan.blocked.map(str::to_owned).or_else(|| {
                let why = run.duplicate_reason(runs)?;
                let paths = runs.with_id(id).map(|file| runs.display_path(&file.path));
                Some(format!("{why} {}", paths.collect::<Vec<_>>().join(", ")))
            });
            kit::MenuItem::new(crate::encounters::DELETE_FIGHT)
                .blocked(blocked)
                .removal()
                .on_click(kit::clicked(cx, move |root| delete_fight(root, &run)))
        });
        another.into_iter().chain(delete).collect()
    }

    fn event(
        &mut self,
        (slot, at): (usize, usize),
        sessions: &mut Sessions,
        book: &Book,
        cx: &mut Context<SplatRoot>,
    ) -> Line {
        let event = &book.events()[at];
        let (key, shape) = (event.id.clone(), book.shape());
        let label = event.label(shape.days[at]);
        let open = self.is_open(&key);
        let status = book.fight_status(event, self.plan.saved_runs);
        let running = matches!(status, FightStatus::Live(_));
        let file = match status {
            FightStatus::Saved(file) => Some(file),
            _ => None,
        };
        let saved = file.filter(|file| file.standing == Standing::Unfinished);
        let ended = file.filter(|file| file.standing == Standing::Ended);

        let own = event.facts("");
        let start = shape.times[at].filter(|_| event.kind != Kind::Day);
        let facts = start
            .map(|time| time.words())
            .into_iter()
            .chain((!own.is_empty()).then_some(own));
        let mut second: Vec<AnyElement> = facts.map(small).collect();
        if event.run.is_none() {
            second.extend(crate::timeline::time_warning(event).map(warning));
        }
        let summary = match event.run {
            Some(_) => status.summary(),
            None => event.result.trim().to_owned(),
        };
        if !summary.is_empty() {
            second.push(small(summary));
        }
        if event.kind == Kind::LongRest && saved.is_none() && !running {
            let restores = crate::timeline::page::long_rest_status(event.restores);
            second.push(kit::status(&kit::Status::of(&restores)).into_any_element());
        }

        let mut items = Vec::new();
        let mut actions = Vec::new();
        if running {
            let back = self.fight_button(&key, &label, PlanAct::BackToRun, cx);
            actions.push(back.into_any_element());
        } else if let Some(saved) = saved {
            let fight = event.run.and_then(|run| self.plan.fight_of_run.get(&run));
            let path = fight.map(|&at| self.plan.fights[at].path.as_str());
            items.extend(self.saved_items(saved, path, None, cx));
            let target = saved.target();
            let why = (self.plan.fight_blocked)(saved.source, Some(&target));
            let resume = self
                .fight_button(&key, &label, PlanAct::Resume(target, None), cx)
                .blocked(why);
            actions.push(resume.into_any_element());
        } else if let Some((file, run)) = ended.and_then(|file| Some((file, file.id?))) {
            match sessions.plan_offer(&key, run, book) {
                Some(mut offer) => {
                    offer.file = Some(file.target());
                    second.extend(offer.review().map(small));
                    second.extend(other_reward_notes(&offer, cx));
                    second.extend(offer.xp_warning().map(small));
                    // Use the open reader’s cached answer. Closed rows need no file read.
                    let blocked = (open && sessions.played_fight(run, self.plan).is_err())
                        .then_some("Splat cannot check these rewards. Press F5 to reload the saved fights.");
                    let xp = id(format!("plan-xp-{key}"));
                    let xp = crate::gui::pages::run::xp_choice(xp, &offer, cx).blocked(blocked);
                    actions.push(xp.name(format!("Include XP: {label}")).into_any_element());
                    let words = offer.action();
                    let add = action(format!("plan-rewards-{key}"), words)
                        .name(format!("{words}: {label}"))
                        .blocked(blocked)
                        .on_click(on(cx, move |sessions, book, plan| {
                            sessions.add_plan_rewards(&offer, book, plan)
                        }));
                    actions.push(add.into_any_element());
                }
                None => actions.push(in_notes()),
            }
        }
        if event.run.is_none() {
            let in_note = self.rows.in_note.contains(&key);
            let link = crate::timeline::reference(event, shape.days[at]);
            let name = label.clone();
            let add = on(cx, move |sessions, _, _| {
                sessions.add_to_note(&link, name.clone());
            });
            if matches!(event.kind, Kind::Day | Kind::Travel) {
                let item = kit::MenuItem::new("Add to notes").icon(icons::ADD);
                let item = item.blocked(in_note.then_some("Already in the notes."));
                items.push(item.on_click(add));
            } else if in_note {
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
                .blocked(book.delete_blocked(&key))
                .on_click(on(cx, move |sessions, book, _| {
                    sessions.remove_event(&gone, book, slot);
                })),
        );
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

    fn planned(&mut self, (slot, at): (usize, usize), cx: &Context<SplatRoot>) -> Line {
        let rows = self.rows;
        let row = &rows.list[at];
        let pressed = rows.clone();
        let remove = kit::MenuItem::new("Remove from plan").removal();
        let remove = remove.on_click(on(cx, move |sessions, _, _| {
            sessions.remove_row(&pressed.list[at]);
            sessions.plan_view().reveal = Some(Reveal::AfterRemoval(slot));
        }));
        let key = row.id.key(row.number);
        let line = Line {
            open: self.is_open(&key),
            key,
            name: row.name.clone(),
            ..Line::default()
        };
        match &row.what {
            What::Fight(at, day) => {
                let shown = planned_fight(rows, row, (*at, day.as_deref()), self.plan);
                self.fight(line, *at, shown, remove, cx)
            }
            What::Group(at) => self.group(line, *at, remove, cx),
            What::Rest(rest) => {
                let icon = crate::timeline::kind_icon(*rest);
                let lead = kit::icon(icon, Type::Body, colors().muted);
                Line {
                    lead: Some(lead.into_any_element()),
                    title: Some(kit::body_text(line.name.clone()).into_any_element()),
                    second: vec![small("Planned rest · tick its task when it is taken")],
                    items: vec![remove],
                    ..line
                }
            }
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
        shown: PlannedFight<'_>,
        remove: kit::MenuItem,
        cx: &Context<SplatRoot>,
    ) -> Line {
        let plan = self.plan;
        let fight = &plan.fights[at];
        let running = shown.open.is_some();
        let line = Line {
            name: shown.name,
            ..line
        };
        let saved = shown.saved;
        // An encounter with only its party is not ready: its next step is the editor.
        let bare = fight.revision.is_some() && saved.is_none() && !running;
        let bare = bare && shown.members.is_empty();
        let (words, strong) = match bare && shown.words.is_empty() {
            true => ("No creatures yet.".to_owned(), Vec::new()),
            false => (shown.words, shown.strong),
        };
        let second = if saved.is_some() && !running {
            kit::status(&kit::Status::new(icons::RUN, words, colors().muted)).into_any_element()
        } else {
            kit::text::with_strong(words, strong).into_any_element()
        };
        let path = fight.path.as_str();
        let mut items = saved.map_or_else(Vec::new, |saved| {
            self.saved_items(saved, Some(path), shown.place.clone(), cx)
        });
        let edit = kit::MenuItem::new("Edit encounter").icon(icons::EDIT);
        items.push(edit.on_click(go(cx, PlanAct::EditEncounter(fight.id))));
        items.push(remove);
        let target = saved.map(SavedRunInfo::target);
        let why = (plan.fight_blocked)(fight.id, target.as_ref());
        let to = match target {
            _ if running => PlanAct::BackToRun,
            Some(target) => PlanAct::Resume(target, shown.place.map(|place| place.session)),
            None => Self::start(path, shown.place),
        };
        let button = if bare {
            let start = kit::MenuItem::new("Start fight").icon(icons::RUN);
            items.insert(0, start.blocked(why).on_click(go(cx, to)));
            action(format!("plan-action-{}", line.key), "Edit")
                .name(format!("Edit encounter {}", line.name))
                .on_click(go(cx, PlanAct::EditEncounter(fight.id)))
        } else {
            let button = self.fight_button(&line.key, &line.name, to, cx);
            button.blocked(why.filter(|_| !running))
        };
        let details = line.open.then(|| {
            let members = shown.members.iter();
            let to =
                kit::markdown::link_index_of(cx).and_then(|index| index.destination_of(fight.id));
            let read = id(format!("plan-read-encounter-{}", line.key));
            let read = kit::Link::object(read, "Read encounter", to)
                .act()
                .on_click(go(cx, PlanAct::ReadEntry(fight.id)));
            let members = members.map(|member| kit::body_text(member.words()));
            kit::v_flex()
                .children(members)
                .child(read)
                .into_any_element()
        });
        Line {
            second: vec![second],
            actions: vec![button.always_show_focus().into_any_element()],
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
        let warnings = warnings.chain(problems);
        let warnings = warnings.map(|words| kit::Message::new(kit::Tone::Warning, words).small());
        let second = kit::v_flex()
            .gap(XS)
            .child(small(format!("Group · {}", group.summary())))
            .children(warnings)
            .children(join_blocked.filter(|_| joins).map(small));
        let edit = go(cx, PlanAct::EditGroup(group.id));
        let mut items = vec![remove.blocked(blocked.clone())];
        let act = if joins {
            let item = kit::MenuItem::new("Edit group").icon(icons::EDIT);
            items.push(item.blocked(blocked).on_click(edit));
            action(format!("plan-action-{key}"), "Add to fight…")
                .icon(icons::ADD)
                .name(format!("Add {name} to fight"))
                .blocked(join_blocked)
                .on_click(go(cx, PlanAct::AddToFight(group.id)))
        } else {
            let word = match group.warnings.is_empty() {
                true => "Edit",
                false => "Edit group",
            };
            action(format!("plan-action-{key}"), word)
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
            actions: vec![act.always_show_focus().into_any_element()],
            items,
            details,
            ..line
        }
    }
}

/// The rows of the events, then of the fights and groups.
fn plan_rows(
    root: &mut SplatRoot,
    rows: &Rc<Rows>,
    details: Option<AnyElement>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    with_plan(root, |sessions, _, book, plan| {
        let session = sessions.gv_selected();
        let primary = !sessions.asks_to_record;
        let shape = book.shape();
        let events = shape.of_session(session);

        let row_of = |file: Uuid| {
            let mut list = rows.list.iter();
            let row = list.find(|row| match row.what {
                What::Fight(at, _) => plan.fights[at].id == file,
                What::Group(at) => plan.groups[at].id == file,
                _ => false,
            });
            row.map(|row| Reveal::Focus(row.id.key(row.number)))
        };
        let reveal = match sessions.plan_view().reveal.take() {
            Some(Reveal::File(file)) => row_of(file),
            reveal => reveal,
        };
        let command = match &reveal {
            Some(Reveal::Check(name, mark)) => rows.check_key(name, mark),
            Some(Reveal::Retry(line)) => {
                let key = rows.retry_key(plan, line);
                if key.is_none() {
                    sessions
                        .acts
                        .refuse("The plan line changed. Choose a fight in Events.");
                }
                key
            }
            _ => None,
        };
        let count = events.len() + rows.list.len();
        if matches!(reveal, Some(Reveal::AfterRemoval(_))) && count == 0 {
            kit::pane_step::request(id("plan-add-fight-button"), window, cx);
        }

        let mut draw = Draw {
            rows,
            plan,
            open: sessions.plan_view().open.clone(),
            details,
            primary,
        };
        let place = |ids: &Rc<[RowId]>, at: usize, name: &str, link| {
            ids.get(at).map(|_| Place {
                name: name.to_owned(),
                ids: ids.clone(),
                at,
                link,
                rows: rows.clone(),
            })
        };
        let show = |line: Line, place: Option<Place>, slot: usize, cx: &mut Context<SplatRoot>| {
            let asked = match &reveal {
                Some(Reveal::Row(key) | Reveal::Focus(key)) => *key == line.key,
                Some(Reveal::Added) => slot + 1 == count,
                Some(Reveal::File(_)) => false,
                Some(Reveal::Check(..) | Reveal::Retry(_)) => command.as_ref() == Some(&line.key),
                Some(Reveal::AfterRemoval(at)) => {
                    kit::pane_step::neighbor(*at, count) == Some(slot)
                }
                None => false,
            };
            if asked && !matches!(reveal, Some(Reveal::Row(_))) {
                // An ambiguous file has a static title and only a menu.
                let part = if command.is_some() {
                    "action"
                } else if line.title.is_some() {
                    "menu-button"
                } else {
                    "row"
                };
                kit::pane_step::request(id(format!("plan-{part}-{}", line.key)), window, cx);
            }
            // An open row has its own field to show, sometimes far below its heading.
            let reveal = if line.open {
                asked
            } else {
                kit::results::follow_row(
                    crate::Page::Sessions as usize,
                    &line.key,
                    asked,
                    window,
                    cx,
                )
            };
            let row = line.render(place, cx);
            if reveal { wanted(row) } else { row }
        };
        let mut out = Vec::new();
        // The two parts have orders of their own, so a line between them says which is which.
        let part = |words: &'static str| kit::secondary_text(words).pt(XS).into_any_element();
        let parts = !events.is_empty() && !rows.list.is_empty();
        if parts {
            out.push(part("On the Timeline"));
        }

        let ids = events.iter().filter(|_| book.unreadable().is_none());
        let ids: Rc<[RowId]> = ids
            .map(|at| RowId::Event(book.events()[*at].id.clone()))
            .collect();
        for (at, event) in events.iter().enumerate() {
            let line = draw.event((at, *event), sessions, book, cx);
            let place = place(&ids, at, &line.name, 0);
            out.push(show(line, place, at, cx));
        }
        if parts {
            out.push(part("In the plan"));
        }
        let ids = rows.list.iter();
        let mut ids: Vec<RowId> = ids
            .filter(|row| row.moves)
            .map(|row| row.id.clone())
            .collect();
        ids.dedup();
        let ids: Rc<[RowId]> = ids.into();
        // The rows of one line of the note follow each other and move together.
        let mut nth = 0;
        for (at, row) in rows.list.iter().enumerate() {
            let place = if row.moves {
                nth += usize::from(ids[nth] != row.id);
                place(&ids, nth, &row.name, row.number)
            } else {
                None
            };
            let slot = events.len() + at;
            out.push(show(draw.planned((slot, at), cx), place, slot, cx));
        }
        out
    })
    .unwrap_or_default()
}

/// The open event's fields: how a played fight ended, the checks of a journey, its words.
fn event_details(
    root: &mut SplatRoot,
    rows: &Rows,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let key = root.app.sessions.plan_view().open.clone()?;
    let book = &root.app.timeline;
    let at = book.position(&key)?;
    let event = book.events()[at].clone();
    if let Some(run) = event.run {
        let mut column = kit::v_flex().gap(XS);
        column = if book.open_id() == Some(run) {
            column.child(small(
                "This fight is running. Its final HP shows here when it ends.",
            ))
        } else {
            column.children(fight_block(root, &key, run, window, cx))
        };
        let place = detail::event_field(&key, "Where", |event| &mut event.place, event.place, cx);
        column = column.child(kit::field("Where", None, None, place));
        return Some(column.into_any_element());
    }
    let hint = checks::setup_hint(root, &event);
    let journey = travel::shown(&event);
    // A journey can fill the view from the duration through the title. Leave a
    // separate column for results when the form has its full reading width.
    let beside = journey && width >= theme::READER_MEASURE + L + MENU_WIDTH;
    let form = if beside { theme::READER_MEASURE } else { width };
    let block = journey.then(|| travel_block(root, rows, at, form, cx));
    let title = detail::event_field(&key, "Title", |event| &mut event.title, event.title, cx);
    let notes = id(format!("plan-event-notes-{key}"));
    let notes = notes::field(root, &key, notes, 2, window, cx);
    let ruling = (event.kind == Kind::LongRest).then(|| {
        let (rest, restores) = (key.clone(), event.restores);
        let press = on(cx, move |sessions, book, _| {
            sessions.count_rest(book, &rest, !restores);
        });
        detail::rest_ruling(id(format!("plan-rest-ruling-{key}")), restores, true, press).pb(XS)
    });
    let to = PlanAct::OpenEventOnTimeline(key.clone());
    let link = id(format!("plan-event-timeline-{key}"));
    // The fields and the journey checks already leave L before the next control.
    let column = kit::v_flex()
        .when(journey, |column| {
            column.relative().child(kit::results::keep_clear())
        })
        .children(hint)
        .children(block)
        .child(kit::field("Title", None, None, title))
        .child(notes)
        .children(ruling)
        .child(
            div()
                .relative()
                .child(kit::Link::new(link, "Timeline").on_click(go(cx, to)))
                .child(kit::results::keep_clear()),
        );
    if beside {
        let room = div()
            .flex_1()
            .relative()
            .child(kit::results::prefer_column());
        return Some(
            kit::flex_row()
                .gap(L)
                .child(column.w(form))
                .child(room)
                .into_any_element(),
        );
    }
    Some(column.into_any_element())
}

/// **How long** of the open journey, then its checks.
fn travel_block(
    root: &mut SplatRoot,
    rows: &Rows,
    at: usize,
    width: Pixels,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let tables = root.app.lookup.index();
    let tables = tables.map(|index| index.loot_sources().tables.clone());
    let tables = tables.unwrap_or_default();
    let book = &root.app.timeline;
    let (event, start) = (&book.events()[at], book.shape().times[at]);
    let (key, length) = (event.id.clone(), event.duration.clone());
    let focus = std::mem::take(&mut root.app.sessions.travel().focus_length);
    let field =
        detail::event_field(&key, "How long", |event| &mut event.duration, length, cx).focus(focus);
    let length = detail::length_field(field, &event.duration, travel::span(start, &event.duration));
    let block = checks::render_in(root, checks::Host::Plan, &key, (&tables, rows), width, cx);
    kit::v_flex()
        .pt(XS)
        .child(length)
        .child(block)
        .into_any_element()
}

/// The end of a played fight: its players' HP in the order of the party, and its Log, newest
/// first.
fn fight_block(
    root: &mut SplatRoot,
    key: &str,
    run: Uuid,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let (fight, party, action) = with_plan(root, |sessions, _, _, plan| {
        let action = plan.saved_runs.unique(run).map(|row| match row.standing {
            Standing::Unfinished => PlanAct::Resume(row.target(), None),
            Standing::Ended => PlanAct::WholeRun(row.path.clone()),
        });
        let fight = sessions.played_fight(run, plan);
        (fight, plan.party.to_vec(), action)
    })?;
    let fight = match &*fight {
        Ok(fight) => fight,
        Err((tone, why)) => {
            let message = kit::Message::new(*tone, why.clone());
            return Some(message.into_any_element());
        }
    };
    let c = colors();
    let known = crate::design::or_unknown;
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
    let widest = widths.fold(px(0.0), Pixels::max).ceil();
    let cells = cells.into_iter().enumerate();
    let cells = cells.map(|(at, (first, hp, temp, ink, whole))| {
        let cell = kit::flex_row()
            .id(id(format!("plan-fight-cell-{key}-{at}")))
            .w(widest)
            .flex_none()
            .child(small(first))
            .child(kit::text(Type::Small, ink, hp))
            .child(kit::text(Type::Small, c.hp.temp, temp))
            .with_tooltip(whole.clone());
        kit::target(cell, whole)
    });
    let grid = kit::flex_row()
        .flex_wrap()
        .gap_x(L)
        .gap_y(XS)
        .children(cells);

    let open = root.app.sessions.plan_view().show_log;
    let log = kit::FoldHeading::new(id(format!("plan-fight-log-{key}")), "Log", open)
        .child(kit::body_text("Log"))
        .on_toggle(kit::on_edit(cx, |root: &mut SplatRoot, open: &bool| {
            root.app.sessions.plan_view().show_log = *open;
        }));
    let whole =
        kit::Link::new(id(format!("plan-fight-run-{key}")), "Whole run").on_click(go(cx, action?));
    let line = kit::Link::new(id(format!("plan-fight-timeline-{key}")), "Timeline")
        .on_click(go(cx, PlanAct::OpenEventOnTimeline(key.to_owned())));
    let links = [log.into_any_element(), whole.into_any_element()];
    let links = links.into_iter().chain([line.into_any_element()]);
    let links = kit::fact::dotted_facts(links);
    // A third of the reader's measure.
    let fits = (theme::READER_MEASURE / 3. / Type::Small.line_px()) as usize;
    let entries = fight.log.iter().take(fits).filter(|_| open);
    let entries = entries.map(|entry| {
        let entry = entry.replace(['\n', '\r'], " ");
        kit::text::one_line(Type::Small, c.muted, entry)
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
fn scene_field(
    sessions: &mut Sessions,
    width: Pixels,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let (session, words) = sessions.scene_field()?;
    let words = words.to_owned();
    let view = sessions.plan_view();
    let focus = std::mem::take(&mut view.focus_now);
    let blocked = words.trim().is_empty().then_some("Type the scene first.");
    let notes = crate::gui::links::Notes(session);
    let link = kit::Picker::new("plan-scene-link", "Link a note", notes, cx)
        .placeholder("Link a note")
        .search_name("Find a note")
        .create("Create")
        .on_pick(move |root, pick, _, cx| {
            let field = root.app.sessions.scene_field();
            let typed = field.filter(|(owner, _)| *owner == session);
            let Some(typed) = typed.map(|(_, words)| words.to_owned()) else {
                return kit::Answer::Took;
            };
            match crate::gui::links::picked_scene(root, pick, session, typed) {
                Ok(words) => root.app.sessions.type_scene(session, words),
                Err(why) if !why.is_empty() => {
                    return kit::Answer::Refused(why.into());
                }
                Err(_) => {}
            }
            cx.notify();
            kit::Answer::Took
        });
    // Equal words in two sessions still have their own field.
    let field = kit::TextField::new(id(format!("plan-scene-field-{session}")), words)
        .focus(focus)
        .name("Plan a scene: words, a person or a place")
        .placeholder("Plan a scene")
        .on_change(kit::on_edit(
            cx,
            move |root: &mut SplatRoot, words: &str| {
                root.app.sessions.type_scene(session, words.to_owned());
            },
        ))
        .on_enter(kit::on_act(cx, move |root: &mut SplatRoot| {
            root.app.sessions.add_typed_scene(session)
        }));
    let close = action("plan-scene-cancel", "Close")
        .on_click(on(cx, |sessions, _, _| sessions.close_scene_field()));
    let add = kit::Button::secondary("plan-scene-add", "Add")
        .blocked(blocked)
        .density(Density::Read)
        .on_click(on(cx, move |sessions, _, _| {
            sessions.add_typed_scene(session)
        }));
    // Only the title grows with the DM's words. Give it the larger share while
    // keeping Link a note and Add together, even when they wrap to their own row.
    let field = div()
        .flex_1()
        .flex_grow(2.)
        .min_w(MENU_WIDTH.min(width))
        .child(field);
    let link = kit::h_flex()
        .flex_1()
        .min_w(super::LIST_MIN)
        .gap(S)
        .child(div().flex_1().min_w_0().child(link))
        .child(add);
    let line = kit::wrapping_row().gap(S).child(field).child(link);
    let leave = kit::on_act(cx, |root: &mut SplatRoot| {
        root.app.sessions.close_scene_field()
    });
    let column = kit::pane_step::form(Default::default(), leave)
        .relative()
        .max_w(theme::READER_MEASURE)
        .gap(XS)
        .pt(S)
        .child(line)
        .child(kit::button::toolbar(close).children(blocked.map(small)));
    Some(column.into_any_element())
}
