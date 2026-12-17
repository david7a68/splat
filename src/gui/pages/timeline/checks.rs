//! A journey's encounter checks in the open event's form: `Encounter checks` over the table menu and its dice words, the result of the last
//! act with its Undo, one line for each check (`Roll`, a typed roll, or its result with its plan
//! offers and `Clear`), `Roll all`, and the results that are no longer on a line. The rows come
//! from `checks::block`.
//!
//! Two places draw the block (`Host`): the
//! Timeline's open event, whose presses go through `TimelinePage::apply_detail`, and an open
//! Travel row of the session plan, whose presses go through the plan's `travel_act`. Each keeps
//! its own typed rolls and fault. Both read the same result from the book.
use super::detail::apply;
use crate::gui::theme::{Density, L, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::timeline::Check;
use crate::timeline::checks::{self as logic, Act, OnTable, Planned, Roll, View};
use crate::timeline::page::{DetailAct, DetailReveal};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, Styled, Window, div,
    prelude::*, px,
};

/// Where the block is drawn: whose typed rolls and fault it shows, and where its
/// presses go.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Host {
    /// The Timeline's open event (`TimelinePage::apply_detail`).
    Timeline,
    /// An open Travel row of the session plan (`Sessions::travel_act`).
    Plan,
}

fn part(host: Host, id: &str, name: &str) -> ElementId {
    let place = match host {
        Host::Timeline => "timeline",
        Host::Plan => "plan",
    };
    ElementId::Name(format!("{place}-checks-{id}-{name}").into())
}

/// The block's typed rolls and its last fault.
fn state(root: &mut SplatRoot, host: Host) -> &mut logic::State {
    match host {
        Host::Timeline => &mut root.app.timeline_page.checks,
        Host::Plan => root.app.sessions.gv_travel_block(),
    }
}

/// Do a checks act on the journey `id`.
fn act(root: &mut SplatRoot, host: Host, id: &str, act: Act, cx: &mut Context<SplatRoot>) {
    match host {
        Host::Timeline => {
            let action = DetailAct::Checks(act);
            apply(root, id, action, cx);
        }
        Host::Plan => {
            crate::gui::pages::sessions::travel_act(
                root,
                crate::sessions::page::gpui_facade::PlanAct::Travel(id.to_owned(), act),
            );
            cx.notify();
        }
    }
}

/// The first step is in World, even when a journey is open in Session.
pub(crate) fn setup_hint(root: &SplatRoot, id: &str) -> Option<gpui::Div> {
    let book = &root.app.timeline;
    let event = &book.events()[book.position(id)?];
    if event.kind != crate::timeline::Kind::Travel
        || logic::shown(event)
        || root
            .app
            .lookup
            .index()
            .is_some_and(|index| !index.loot_sources().tables.is_empty())
    {
        return None;
    }
    Some(kit::field(
        "Encounter checks",
        None,
        None,
        kit::help("In World, open a table and choose Add to roll tables."),
    ))
}

/// The same ticketed message under the table on either page. When the DM
/// turns checks off, their Undo stays where the table was.
pub(crate) fn result_message(
    root: &SplatRoot,
    host: Host,
    id: &str,
    scope: &kit::UndoScope,
    cx: &Context<SplatRoot>,
) -> Option<AnyElement> {
    let (line, short) = logic::result_line(&root.app.timeline, id)?;
    let order = line.ticket_order();
    let undo = line.undo.as_ref()?;
    let button = kit::Button::quiet(part(host, id, &format!("undo-{order:?}")), short)
        .name(undo.label.clone())
        .density(Density::Read);
    let message = kit::Message::new(line.tone, line.words.clone());
    let locked = undo.lock.reason().map(str::to_owned);
    let press = cx.listener(move |root, _: &(), _, cx| {
        if let Some(ticket) = line.press_undo().and_then(|press| press.ticket) {
            root.app.timeline.undo_checks(ticket);
            cx.notify();
        }
    });
    let action = kit::Undo::new(scope, order, button, move |window, cx| {
        press(&(), window, cx);
    })
    .blocked(locked);
    Some(
        div()
            // A wrapped Undo hangs its icon to the left of the message text.
            .pl(XS)
            .py(XS)
            .child(message.action(action))
            .into_any_element(),
    )
}

/// The block of the journey `id` on the Timeline, at `index` in the book, with `length` as the
/// DM typed it.
pub(crate) fn render(
    root: &mut SplatRoot,
    id: &str,
    index: usize,
    length: &str,
    start: Option<u64>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let app = &mut root.app;
    let plan = app
        .sessions
        .journey_plan(&app.timeline, id, &app.timeline_page.plan_names);
    let tables = app
        .timeline_page
        .tables
        .clone()
        .map(|sources| sources.tables.clone())
        .unwrap_or_default();
    render_in(
        root,
        Host::Timeline,
        id,
        index,
        (length, start),
        (&tables, &|name: &str| plan.get(name)),
        window,
        cx,
    )
}

/// The tables a journey can roll on, and what a result's names are to the journey's plan.
pub(crate) type Sources<'a> = (
    &'a [crate::roll_table::Table],
    &'a dyn Fn(&str) -> Option<bool>,
);

/// The block of the journey `id` in `host`: at `index` in the book, with its length as the DM
/// typed it and its start on the clock, the tables it can roll on and what a result's names
/// are to the journey's plan.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_in(
    root: &mut SplatRoot,
    host: Host,
    id: &str,
    index: usize,
    (length, start): (&str, Option<u64>),
    (tables, planned): Sources<'_>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let Some(event) = root
        .app
        .timeline
        .events()
        .get(index)
        .filter(|event| event.id == id)
        .cloned()
    else {
        return div().into_any_element();
    };
    state(root, host).follow(OnTable::of(&event));
    // Only this journey may take its menu jump or a roll's request to show its result.
    let reveal = match host {
        Host::Timeline => {
            let page = &mut root.app.timeline_page;
            page.reveal_detail
                .take_if(|(journey, _)| journey == id)
                .map(|(_, at)| at)
        }
        Host::Plan => None,
    };
    let tables = tables.to_vec();
    let view = View {
        event: &event,
        start,
        length,
        tables: &tables,
        planned,
        reveal: None,
    };
    let (word, dice) = logic::table_words(&view);
    let block = logic::block(&view);
    // The block is its own Undo scope: Ctrl+Z with the keyboard in it presses its result's Undo.
    let scope = kit::UndoScope::new(part(host, id, "block"));
    // The table trigger starts the line in either host's scroll view.
    let mut column = scope.column().pb(L).gap(XS);
    // The label, then the table menu and the dice words.
    let trigger = kit::Button::quiet(part(host, id, "table-button"), word).density(Density::Read);
    let trigger = trigger.icon_after(icons::DOWN).fit();
    let mut menu = kit::MenuButton::new(part(host, id, "table"), trigger);
    let mut names: Vec<_> = tables.iter().zip(logic::table_labels(&tables)).collect();
    names.sort_by(|(a, _), (b, _)| a.name().cmp(b.name()).then(a.key.cmp(&b.key)));
    for (table, label) in names {
        let (key, owner) = (table.key.clone(), id.to_owned());
        menu = menu.item(
            kit::MenuItem::new(label)
                .checked(block.table.is_some_and(|chosen| chosen.key == table.key))
                .on_click(cx.listener(move |root, _, _, cx| {
                    act(root, host, &owner, Act::Choose(Some(key.clone())), cx);
                })),
        );
    }
    let owner = id.to_owned();
    menu = menu.item(
        kit::MenuItem::new("No checks")
            .checked(!logic::shown(&event))
            .blocked((!event.checks.is_empty()).then_some("Clear the results first."))
            .on_click(
                cx.listener(move |root, _, _, cx| act(root, host, &owner, Act::Choose(None), cx)),
            ),
    );
    let mut line = kit::button::toolbar(menu).flex_wrap().pl(S);
    if let Some(dice) = dice {
        line = line.child(kit::secondary_text(format!("· {dice}")));
    }
    let mut table = kit::field(
        "Table for new rolls",
        Some("Changing tables keeps earlier rolls.".into()),
        None,
        line,
    )
    .pb(XS);
    column = column.child(kit::secondary_text("Encounter checks"));
    if host == Host::Timeline {
        let visible = root.pages.timeline.checks_visible.clone();
        table = table.relative().child(super::watch_visibility(visible));
    }
    let align = (reveal == Some(DetailReveal::Table)).then_some(kit::reveal::Align::Top);
    column = column.child(kit::reveal::revealed(table, align));
    if let Some(table) = block.table {
        if let Some(fault) = table.fault() {
            column = column.child(
                div()
                    .id(part(host, id, "cannot-roll"))
                    .child(kit::status(&kit::Status::new(
                        icons::WARN,
                        "Cannot roll",
                        c.document.external,
                    )))
                    .child(kit::secondary_text(fault.to_string())),
            );
        } else if let Some(warning) = table.per.warning() {
            column = column.child(kit::Message::new(kit::Tone::Warning, warning).small());
        }
    }
    let mut result = result_message(root, host, id, &scope, cx);
    if !logic::shown(&event) {
        return column.children(result).into_any_element();
    }
    // The label column: as wide as the widest name, and `S`.
    let names = block
        .rows
        .iter()
        .map(|(label, _, _)| label.as_str())
        .chain(block.outside.iter().map(|(label, _)| label.as_str()));
    let label_width = names
        .map(|label| crate::gui::pages::trackers::measure::width(window, Type::Small, label))
        .fold(px(0.0), Pixels::max)
        + S;
    let problem = state(root, host)
        .problem()
        .map(|(at, words)| (at, words.to_owned()));
    let saved = |check: &Check| {
        matches!(reveal, Some(DetailReveal::SavedCheck(index))
            if event.checks.get(index).is_some_and(|found| std::ptr::eq(found, check)))
    };
    for (label, check, at) in &block.rows {
        let line = check_line(
            root,
            host,
            id,
            label,
            *check,
            Some(*at),
            &view,
            block.blocked,
            label_width,
            cx,
        )
        .into_any_element();
        let align = (reveal == Some(DetailReveal::Result(*at)) || check.is_some_and(saved))
            .then_some(kit::reveal::Align::Least);
        // When Undo immediately follows the rolled day, reveal the two together.
        // Ctrl+Z otherwise has to scroll the unseen button into view before it acts.
        let line = if align.is_some()
            && block.rows.last().is_some_and(|last| last.2 == *at)
            && block.waiting.len() <= 1
            && block.outside.is_empty()
        {
            kit::v_flex()
                .gap(XS)
                .child(line)
                .children(result.take())
                .into_any_element()
        } else {
            line
        };
        column = column.child(kit::reveal::revealed(line, align));
        if check.is_none()
            && let Some((Some(place), words)) = &problem
            && place == at
        {
            column = column.child(kit::Message::new(kit::Tone::Warning, words.clone()).small());
        }
    }
    if block.table.is_none()
        && let Some(reason) = block.blocked
    {
        column = column.child(kit::secondary_text(reason));
    }
    if let Some(count) = block.too_many {
        column = column.child(kit::Message::new(
            kit::Tone::Info,
            format!(
                "This journey has {count} checks. Split it into shorter journeys to roll them here."
            ),
        ));
    }
    if let Some(batch) = state(root, host).batch(&block.waiting) {
        let owner = id.to_owned();
        let table = OnTable::of(&event);
        let waiting = block.waiting;
        let count = batch.offsets().len();
        column = column.child(
            div().pt(XS).child(
                kit::Button::secondary(
                    part(host, id, "roll-all"),
                    if count == waiting.len() {
                        format!("Roll all {count}")
                    } else {
                        format!("Roll empty rows ({count})")
                    },
                )
                .icon(icons::DICE)
                .density(Density::Read)
                .blocked(block.blocked)
                .on_click(cx.listener(move |root, _, _, cx| {
                    if let Some(batch) = state(root, host).batch(&waiting) {
                        act(root, host, &owner, Act::Roll(table.clone(), batch), cx);
                    }
                })),
            ),
        );
    }
    if !block.outside.is_empty() {
        column = column
            .child(kit::gap(XS))
            .child(kit::secondary_text("Outside this journey now"));
        for (label, check) in &block.outside {
            let line = check_line(
                root,
                host,
                id,
                label,
                Some(check),
                None,
                &view,
                block.blocked,
                label_width,
                cx,
            );
            column = column.child(kit::reveal::revealed(
                line,
                saved(check).then_some(kit::reveal::Align::Least),
            ));
        }
    }
    if let Some((None, words)) = &problem {
        column = column.child(kit::Message::new(kit::Tone::Warning, words.clone()).small());
    }
    column.children(result).into_any_element()
}

/// One line: its name, then its result, or `Roll` and a field for a player's own roll.
#[allow(clippy::too_many_arguments)]
fn check_line(
    root: &mut SplatRoot,
    host: Host,
    id: &str,
    label: &str,
    check: Option<&Check>,
    at: Option<u64>,
    view: &View<'_>,
    blocked: Option<&'static str>,
    label_width: Pixels,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let name = div()
        .w(label_width)
        .flex_none()
        .min_h(Density::Read.control())
        .flex()
        .items_center()
        .child(kit::secondary_text(label.to_owned()));
    let line = kit::flex_row().items_start().gap(S).child(name);
    match check {
        Some(check) => line.child(result(root, host, id, label, check, view, cx)),
        None => {
            let at = at.unwrap_or_default();
            let owner = id.to_owned();
            let table = OnTable::of(view.event);
            let submit = move |root: &mut SplatRoot, cx: &mut Context<SplatRoot>| {
                let field = state(root, host);
                let action = if field.typed(at).trim().is_empty() {
                    Some(Act::Roll(table.clone(), Roll::One(at, None)))
                } else {
                    field.enter(&table, at)
                };
                if let Some(action) = action {
                    act(root, host, &owner, action, cx);
                }
                state(root, host).submitted(&table, at);
                cx.notify();
            };
            let typed = state(root, host).typed(at).to_owned();
            let label_words = kit::field::roll_label(&typed, "Roll");
            let roll =
                kit::Button::quiet(part(host, id, &format!("roll-{at}")), label_words.clone())
                    .icon(icons::DICE)
                    .name(format!("{label_words} for {label}"))
                    .density(Density::Read)
                    .blocked(blocked)
                    .on_click(cx.listener({
                        let submit = submit.clone();
                        move |root, _, _, cx| submit(root, cx)
                    }));
            let editing = OnTable::of(view.event);
            let field = kit::field::roll(part(host, id, &format!("enter-{at}")), typed, label)
                .focus_selected(state(root, host).select_error(at))
                .disabled(blocked.is_some())
                .on_change(kit::on_edit(cx, move |root, words: &str| {
                    state(root, host).set_typed(&editing, at, words);
                }))
                .on_enter({
                    let root = cx.entity().downgrade();
                    move |_, cx| {
                        let _ = root.update(cx, |root, cx| {
                            if !state(root, host).typed(at).trim().is_empty() {
                                submit(root, cx);
                            }
                        });
                    }
                });
            line.items_center().child(roll).child(field)
        }
    }
}

/// A result: its words, an offer for each encounter or group it links (or `In the plan`), and
/// `Clear` at the line's end.
fn result(
    root: &SplatRoot,
    host: Host,
    id: &str,
    label: &str,
    check: &Check,
    view: &View<'_>,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let c = colors();
    let mut words = kit::v_flex()
        .flex_1()
        .min_w_0()
        .pt(crate::gui::theme::XS)
        .child(kit::body_text(crate::sessions::plain_links(&check.words)));
    for (name, in_plan) in logic::offers(check, view) {
        if host == Host::Timeline && view.event.own_session().is_none() {
            let key = part(host, id, &format!("assign-{}", check.label));
            if root.app.timeline_page.session_choices.is_empty() {
                words = words.child(
                    kit::Link::new(key, "New session…").on_click(kit::clicked(cx, |root| {
                        root.app.sessions.gv_start_new_session()
                    })),
                );
            } else {
                let owner = root.app.timeline.of_event(id);
                words = words.child(
                    kit::Picker::new(
                        key,
                        "Assign session",
                        super::pickers::sessions()
                            .excluding(crate::timeline::page::Session::Unassigned),
                        cx,
                    )
                    .search_name("Find a session")
                    .placeholder("Assign session")
                    .on_pick(move |root, pick, _, cx| {
                        if let kit::Pick::Row(session) = pick {
                            root.app.timeline.choose(
                                &owner,
                                crate::timeline::EventChoice::Session {
                                    from: None,
                                    to: session.id(),
                                },
                            );
                            cx.notify();
                        }
                        kit::Answer::Took
                    }),
                );
            }
            break;
        } else if in_plan {
            words = words.child(
                div()
                    .min_h(Density::Read.control())
                    .flex()
                    .items_center()
                    .child(kit::status(&kit::Status::new(
                        icons::OK,
                        "In the plan",
                        c.document.saved,
                    ))),
            );
        } else {
            let owner = id.to_owned();
            let planned = Planned {
                name: name.clone(),
                check: (check.label.clone(), check.words.clone()),
            };
            words = words.child(kit::button::line([kit::Button::quiet(
                part(host, id, &format!("plan-{name}-{}", check.label)),
                format!("Plan “{name}”"),
            )
            .density(Density::Read)
            .on_click(cx.listener(move |root, _, _, cx| {
                act(root, host, &owner, Act::Plan(planned.clone()), cx);
            }))]));
        }
    }
    let owner = id.to_owned();
    let (check_label, check_words) = (check.label.clone(), check.words.clone());
    kit::flex_row()
        .items_start()
        .gap(S)
        .flex_1()
        .min_w_0()
        .child(words)
        .child(
            kit::Button::quiet(part(host, id, &format!("clear-{}", check.label)), "Clear")
                .name(format!("Clear the check for {label}"))
                .density(Density::Read)
                .on_click(cx.listener(move |root, _, _, cx| {
                    act(
                        root,
                        host,
                        &owner,
                        Act::Clear(check_label.clone(), check_words.clone()),
                        cx,
                    );
                })),
        )
}
