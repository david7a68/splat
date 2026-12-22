//! The encounter checks of a journey, in the Timeline and in a session's plan.
use crate::gui::theme::{Density, L, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::roll_table::Table;
use crate::timeline::checks::{self as logic, Act, Planned, View};
use crate::timeline::{Check, Kind, page::DetailReveal};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, Styled, Window, div, px,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Host {
    Timeline,
    Plan,
}

fn part(host: Host, id: &str, name: &str) -> ElementId {
    let place = match host {
        Host::Timeline => "timeline",
        Host::Plan => "plan",
    };
    ElementId::Name(format!("{place}-checks-{id}-{name}").into())
}

fn state(root: &mut SplatRoot, host: Host) -> &mut logic::State {
    match host {
        Host::Timeline => &mut root.app.timeline_page.checks,
        Host::Plan => root.app.sessions.gv_travel_block(),
    }
}

fn act(root: &mut SplatRoot, host: Host, id: &str, act: Act) {
    let app = &mut root.app;
    match host {
        Host::Timeline => {
            let (book, notes) = (&mut app.timeline, &mut app.sessions);
            app.timeline_page.act_on_checks(book, notes, id, act);
        }
        Host::Plan => crate::gui::pages::sessions::travel_act(
            root,
            crate::sessions::page::gpui_facade::PlanAct::Travel(id.to_owned(), act),
        ),
    }
}

fn press(
    host: Host,
    id: &str,
    action: Act,
    cx: &Context<SplatRoot>,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    let owner = id.to_owned();
    kit::clicked(cx, move |root| act(root, host, &owner, action.clone()))
}

/// How to get a table, for a journey in a campaign that has none.
pub(crate) fn setup_hint(root: &SplatRoot, id: &str) -> Option<gpui::Div> {
    let book = &root.app.timeline;
    let event = &book.events()[book.position(id)?];
    let index = root.app.lookup.index();
    let tables = index.is_some_and(|index| !index.loot_sources().tables.is_empty());
    let wanted = event.kind == Kind::Travel && !logic::shown(event) && !tables;
    wanted.then(|| {
        let help = kit::help("In World, open a table and choose Add to roll tables.");
        kit::field("Encounter checks", None, None, help)
    })
}

pub(super) fn render(
    root: &mut SplatRoot,
    id: &str,
    index: usize,
    start: Option<u64>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let app = &mut root.app;
    let (names, sources) = (
        &app.timeline_page.plan_names,
        app.timeline_page.tables.clone(),
    );
    let plan = app.sessions.journey_plan(&app.timeline, id, names);
    let tables = sources.as_ref().map_or(&[][..], |sources| &sources.tables);
    let sources: Sources<'_> = (tables, &|name| plan.get(name));
    render_in(root, Host::Timeline, id, index, start, sources, window, cx)
}

/// The tables, and whether the plan has an encounter.
pub(crate) type Sources<'a> = (&'a [Table], &'a dyn Fn(&str) -> Option<bool>);

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_in(
    root: &mut SplatRoot,
    host: Host,
    id: &str,
    index: usize,
    start: Option<u64>,
    (tables, planned): Sources<'_>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let event = root.app.timeline.events().get(index);
    let Some(event) = event.filter(|event| event.id == id).cloned() else {
        return div().into_any_element();
    };
    state(root, host).follow(id);
    let page = &mut root.app.timeline_page;
    let wanted = |(of, at): &mut (String, DetailReveal)| {
        host == Host::Timeline && of == id && matches!(at, DetailReveal::Check(_))
    };
    let reveal = page.reveal_detail.take_if(wanted).map(|(_, at)| at);
    let reveal = |check: &Check| {
        let at = event.checks.iter().position(|found| found == check);
        let show = at.is_some() && reveal == at.map(DetailReveal::Check);
        show.then_some(kit::reveal::Align::Least)
    };
    let view = View {
        event: &event,
        start,
        tables,
        planned,
    };
    let block = logic::block(&view);
    let mut column = kit::v_flex()
        .pb(L)
        .gap(XS)
        .child(kit::secondary_text("Encounter checks"))
        .child(table_field(host, &view, &block, cx));
    if let Some(table) = block.table {
        if let Some(fault) = table.fault() {
            let color = c.document.external;
            let status = kit::Status::new(icons::WARN, "Cannot roll", color);
            let fault = kit::secondary_text(fault.to_string());
            column = column.child(div().child(kit::status(&status)).child(fault));
        } else if let Some(warning) = table.per.warning() {
            column = column.child(kit::Message::new(kit::Tone::Warning, warning).small());
        }
    }
    if !logic::shown(&event) {
        return column.into_any_element();
    }
    let rows = block.rows.iter().map(|(label, _, _)| label);
    let labels = rows.chain(block.outside.iter().map(|(label, _)| label));
    let measure = |label| crate::gui::pages::trackers::measure::width(window, Type::Small, label);
    let label_width = labels
        .map(|label| measure(label))
        .fold(px(0.0), Pixels::max)
        + S;
    let line = |label: &str, inside: AnyElement| {
        let label = div()
            .w(label_width)
            .flex_none()
            .min_h(Density::Read.control())
            .flex()
            .items_center()
            .child(kit::secondary_text(label.to_owned()));
        kit::flex_row()
            .items_start()
            .gap(S)
            .child(label)
            .child(inside)
    };
    let problem = state(root, host).problem.clone();
    for (label, check, at) in &block.rows {
        column = match check {
            Some(check) => {
                let line = line(label, result(root, host, label, check, &view, cx));
                column.child(kit::reveal::revealed(line, reveal(check)))
            }
            None => column.child(line(
                label,
                roll(root, host, id, label, *at, block.blocked, cx),
            )),
        };
        if let Some((Some(place), words)) = &problem
            && check.is_none()
            && place == at
        {
            column = column.child(kit::Message::new(kit::Tone::Warning, words.clone()).small());
        }
    }
    if let Some(reason) = block.blocked.filter(|_| block.table.is_none()) {
        column = column.child(kit::secondary_text(reason));
    }
    if let Some(count) = block.too_many {
        let words = format!(
            "This journey has {count} checks. Split it into shorter journeys to roll them here."
        );
        column = column.child(kit::Message::new(kit::Tone::Info, words));
    }
    let empty = state(root, host).empty(&block.waiting);
    if block.waiting.len() > 1 && !empty.is_empty() {
        let words = match empty.len() == block.waiting.len() {
            true => format!("Roll all {}", empty.len()),
            false => format!("Roll empty rows ({})", empty.len()),
        };
        let button = kit::Button::secondary(part(host, id, "roll-all"), words)
            .icon(icons::DICE)
            .density(Density::Read)
            .blocked(block.blocked)
            .on_click(press(host, id, Act::Roll(empty), cx));
        column = column.child(div().pt(XS).child(button));
    }
    if !block.outside.is_empty() {
        column = column
            .child(kit::gap(XS))
            .child(kit::secondary_text("Outside this journey now"));
    }
    for (label, check) in &block.outside {
        let line = line(label, result(root, host, label, check, &view, cx));
        column = column.child(kit::reveal::revealed(line, reveal(check)));
    }
    if let Some((None, words)) = problem {
        column = column.child(kit::Message::new(kit::Tone::Warning, words).small());
    }
    column.into_any_element()
}

fn table_field(
    host: Host,
    view: &View<'_>,
    block: &logic::Block<'_>,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let id = &view.event.id;
    let (word, dice) = logic::table_words(view);
    let trigger = kit::Button::quiet(part(host, id, "table-button"), word)
        .density(Density::Read)
        .icon_after(icons::DOWN)
        .fit();
    let mut menu = kit::MenuButton::new(part(host, id, "table"), trigger);
    let labels = logic::table_labels(view.tables);
    let mut tables: Vec<_> = view.tables.iter().zip(labels).collect();
    tables.sort_by(|(a, _), (b, _)| a.name().cmp(b.name()).then(a.key.cmp(&b.key)));
    for (table, label) in tables {
        let chosen = block.table.is_some_and(|chosen| chosen.key == table.key);
        let item = kit::MenuItem::new(label).checked(chosen);
        menu = menu.item(item.on_click(press(host, id, Act::Choose(Some(table.key.clone())), cx)));
    }
    let has_results = !view.event.checks.is_empty();
    menu = menu.item(
        kit::MenuItem::new("No checks")
            .checked(!logic::shown(view.event))
            .blocked(has_results.then_some("Clear the results first."))
            .on_click(press(host, id, Act::Choose(None), cx)),
    );
    let dice = dice.map(|dice| kit::secondary_text(format!("· {dice}")));
    let line = kit::button::toolbar(menu).flex_wrap().pl(S).children(dice);
    let help = Some("Changing tables keeps earlier rolls.".into());
    kit::field("Table for new rolls", help, None, line).pb(XS)
}

/// A check with no result: roll it, or type the number of the dice on the table.
fn roll(
    root: &mut SplatRoot,
    host: Host,
    id: &str,
    label: &str,
    at: u64,
    blocked: Option<&'static str>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let owner = id.to_owned();
    let submit = move |root: &mut SplatRoot| {
        if let Some(action) = state(root, host).roll(at) {
            act(root, host, &owner, action);
        }
    };
    let typed = state(root, host).typed(at).to_owned();
    let words = kit::field::roll_label(&typed, "Roll");
    let press = submit.clone();
    let button = kit::Button::quiet(part(host, id, &format!("roll-{at}")), words.clone())
        .icon(icons::DICE)
        .name(format!("{words} for {label}"))
        .density(Density::Read)
        .blocked(blocked)
        .on_click(kit::clicked(cx, press));
    let field = kit::field::roll(part(host, id, &format!("enter-{at}")), typed, label)
        .disabled(blocked.is_some())
        .on_change(kit::on_edit(cx, move |root, words: &str| {
            state(root, host).set_typed(at, words);
        }))
        .on_enter(kit::on_window_act(cx, move |root, _, cx| {
            if !state(root, host).typed(at).trim().is_empty() {
                submit(root);
                cx.notify();
            }
        }));
    kit::h_flex()
        .gap(S)
        .child(button)
        .child(field)
        .into_any_element()
}

/// The words of a result, with the fights that it offers.
fn result(
    root: &SplatRoot,
    host: Host,
    label: &str,
    check: &Check,
    view: &View<'_>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let id = &view.event.id;
    let words = kit::body_text(crate::sessions::plain_links(&check.words));
    let mut column = kit::v_flex().flex_1().min_w_0().pt(XS).child(words);
    for (name, in_plan) in logic::offers(check, view) {
        if host == Host::Timeline && view.event.own_session().is_none() {
            column = column.child(assign(root, id, &check.label, cx));
            break;
        }
        column = if in_plan {
            let color = colors().document.saved;
            let status = kit::status(&kit::Status::new(icons::OK, "In the plan", color));
            let line = kit::h_flex().min_h(Density::Read.control());
            column.child(line.child(status))
        } else {
            let key = part(host, id, &format!("plan-{name}-{}", check.label));
            let button = kit::Button::quiet(key, format!("Plan “{name}”")).density(Density::Read);
            let check = check.clone();
            let button = button.on_click(press(host, id, Act::Plan(Planned { name, check }), cx));
            column.child(kit::button::line([button]))
        };
    }
    let clear = kit::Button::quiet(part(host, id, &format!("clear-{}", check.label)), "Clear")
        .name(format!("Clear the check for {label}"))
        .density(Density::Read)
        .on_click(press(host, id, Act::Clear(check.clone()), cx));
    let line = kit::flex_row().items_start().gap(S).flex_1().min_w_0();
    line.child(column).child(clear).into_any_element()
}

/// Give the journey a session first: the fight goes in its plan.
fn assign(root: &SplatRoot, id: &str, check: &str, cx: &mut Context<SplatRoot>) -> AnyElement {
    let key = part(Host::Timeline, id, &format!("assign-{check}"));
    if root.app.timeline_page.session_choices.is_empty() {
        let new = kit::clicked(cx, |root| root.app.sessions.gv_start_new_session());
        return kit::Link::new(key, "New session…")
            .on_click(new)
            .into_any_element();
    }
    let owner = id.to_owned();
    let choose = move |root: &mut SplatRoot, to| {
        root.app.timeline.set_session(&owner, to);
    };
    super::pickers::one_session(key, "Assign session", choose, cx)
        .placeholder("Assign session")
        .into_any_element()
}
