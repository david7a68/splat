//! The encounter checks of a journey, in the Timeline and in a session's plan.
use crate::gui::theme::{CONTROL_HEIGHT, Density, FORM_WIDTH, L, READER_MEASURE, S, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::timeline::checks::{self as logic, Act, Offer, Planned, View};
use crate::timeline::{Check, Event, Kind, page::DetailReveal, page::Session};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, Styled, Window, div, px,
};
use splat_campaign::loot::Tables;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Host {
    Timeline,
    Plan,
}

// One column for the day. Reserve two for the roll button and its field, or the table name.
const COLUMN: Pixels = px(96.);

fn narrow(width: Pixels) -> bool {
    width < COLUMN * 3. + S
}

fn controls(content: impl IntoElement) -> gpui::Div {
    div()
        .flex_basis(COLUMN * 2.)
        .flex_grow(1.)
        .min_w_0()
        .child(content)
}

fn part(host: Host, id: &str, name: &str) -> ElementId {
    let place = match host {
        Host::Timeline => "timeline",
        Host::Plan => "plan",
    };
    ElementId::Name(format!("{place}-checks-{id}-{name}").into())
}

fn state<'a>(root: &'a mut SplatRoot, id: &str) -> &'a mut logic::State {
    root.app.sessions.travel().checks(id)
}

fn act(root: &mut SplatRoot, host: Host, id: &str, act: Act) {
    let app = &mut root.app;
    match host {
        Host::Timeline => {
            if matches!(&act, Act::Plan(_)) {
                super::refresh_plan_names(app);
            }
            let (book, notes) = (&mut app.timeline, &mut app.sessions);
            app.timeline_page.act_on_checks(book, notes, id, act);
        }
        Host::Plan => {
            crate::gui::pages::sessions::with_plan(root, |sessions, _, book, plan| {
                sessions.travel_act(book, id, act, plan);
            });
        }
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

pub(crate) fn setup_hint(root: &SplatRoot, event: &Event) -> Option<gpui::Div> {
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
    width: Pixels,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let app = &mut root.app;
    let page = &app.timeline_page;
    let (names, sources) = (&page.plan_names, page.tables.clone());
    let plan = app.sessions.journey_plan(&app.timeline, id, names.files());
    let tables = Tables::of(sources.as_deref());
    render_in(root, Host::Timeline, id, (tables, &plan), width, cx)
}

pub(crate) fn render_in(
    root: &mut SplatRoot,
    host: Host,
    id: &str,
    (tables, rows): (&Tables, &crate::sessions::page::Rows),
    width: Pixels,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let book = &root.app.timeline;
    let Some(at) = book.position(id) else {
        return div().into_any_element();
    };
    let (event, start) = (book.events()[at].clone(), book.shape().times[at]);
    state(root, id).follow(&event);
    let page = &mut root.app.timeline_page;
    let wanted = |(of, at): &mut (String, DetailReveal)| {
        host == Host::Timeline && of == id && matches!(at, DetailReveal::Check(_))
    };
    let reveal = page.reveal_detail.take_if(wanted).map(|(_, at)| at);
    let reveal = |check: &Check| {
        let at = event.checks.iter().position(|found| found == check)?;
        (reveal == Some(DetailReveal::Check(at))).then_some(kit::reveal::Align::Least)
    };
    let view = View {
        event: &event,
        start,
        tables,
        planned: &|name, mark| rows.offer(name, mark),
    };
    let block = logic::block(&view);
    let mut column = kit::v_flex()
        .pb(L)
        .gap(XS)
        .child(kit::secondary_text("Encounter checks"))
        .child(table_field(host, &view, &block, width, cx));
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
    let missing = block.table.is_none() && logic::saved_key(&event).is_some();
    if missing && let Some(reason) = &block.blocked {
        column = column.child(kit::Message::new(kit::Tone::Warning, reason.clone()).small());
    }
    if host == Host::Timeline
        && let Some(warning) = crate::gui::pages::sessions::fight::warning(rows)
    {
        column = column.child(warning);
    }
    let line = |label: &str, inside: AnyElement| {
        let label = div()
            .min_w(COLUMN)
            .flex_none()
            .min_h(Density::Read.control())
            .flex()
            .items_center()
            .child(kit::secondary_text(label.to_owned()));
        kit::wrapping_row()
            .items_start()
            .gap_x(S)
            .child(label)
            .child(controls(inside).min_h(CONTROL_HEIGHT))
    };
    let fields = state(root, id);
    let problem = fields.problem.clone();
    let refused = fields.take_reveal();
    let empty = fields.empty(&block.waiting);
    let help = (!event.checks.is_empty())
        .then(|| kit::help("Changing tables keeps earlier rolls.").min_w_0());
    if block.waiting.len() > 1 {
        // Keep the fields below this row still while the DM types the last roll.
        let blocked = block.blocked.clone().or_else(|| {
            empty
                .is_empty()
                .then(|| "Every row is filled. Clear a field to roll it.".to_owned())
        });
        let words = match empty.len() == block.waiting.len() {
            true => format!("Roll all {}", empty.len()),
            false => format!("Roll empty rows ({})", empty.len()),
        };
        let button = kit::Button::secondary(part(host, id, "roll-all"), words)
            .density(Density::Read)
            .blocked(blocked)
            .on_click(press(host, id, Act::Roll(empty.clone()), cx));
        let button = if narrow(width) {
            button.compact()
        } else {
            button.icon(icons::DICE)
        };
        column = column.child(
            kit::button::toolbar(button.fit())
                .flex_wrap()
                .gap_y(px(0.))
                .pb(XS)
                .children(help),
        );
    } else if let Some(help) = help {
        // The advice takes the batch button’s place. A short result then
        // replaces just its own field, leaving the last roll where it was.
        let advice = kit::h_flex().min_h(Density::Read.control() + XS).pb(XS);
        column = column.child(advice.child(help));
    }
    for (label, check, at) in &block.rows {
        column = match check {
            Some(check) => {
                let line = line(label, result(root, host, label, check, &view, cx));
                column.child(kit::reveal::revealed(line, reveal(check)))
            }
            None => {
                let fields = state(root, id);
                let roll = roll(
                    fields,
                    host,
                    id,
                    label,
                    (*at, &empty),
                    block.blocked.clone(),
                    cx,
                );
                let row = line(label, roll);
                if let Some(words) = fields.warning(*at) {
                    let warning = kit::Message::new(kit::Tone::Warning, words.to_owned()).small();
                    let group = kit::v_flex().gap(XS).child(row).child(warning);
                    let align = (refused == Some(*at)).then_some(kit::reveal::Align::Least);
                    column.child(kit::reveal::revealed(group, align))
                } else {
                    column.child(row)
                }
            }
        };
    }
    if let Some(reason) = block.blocked.filter(|_| block.table.is_none() && !missing) {
        column = column.child(kit::secondary_text(reason));
    }
    if let Some(count) = block.too_many {
        let words = format!(
            "This journey has {count} checks. Split it into shorter journeys to roll them here."
        );
        column = column.child(kit::Message::new(kit::Tone::Info, words));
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
    if let Some(words) = problem {
        column = column.child(kit::Message::new(kit::Tone::Warning, words).small());
    }
    column.into_any_element()
}

// Duplicate headings need both the file and the table key.
fn table_row(root: &SplatRoot, at: usize) -> kit::PickerRow<String> {
    let sources = root
        .app
        .lookup
        .index()
        .expect("a table choice")
        .loot_sources();
    let choices = sources.tables.choices();
    let key = choices.key_at(at).expect("a row of the list");
    let row = choices.get(key).expect("a listed table");
    let detail = row.detail.map(|_| {
        let file = &sources.tables.table(key).expect("a listed table").path;
        kit::picker::Detail::FileKey {
            file: file.clone().into(),
            key: key.clone().into(),
            differences: sources.tables.key_differences(at).to_vec(),
        }
    });
    kit::PickerRow {
        key: row.key,
        words: row.words.into(),
        detail,
    }
}

fn table_field(
    host: Host,
    view: &View<'_>,
    block: &logic::Block<'_>,
    width: Pixels,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let id = view.event.id.clone();
    let (word, dice) = logic::table_words(view);
    let choices =
        kit::picker::Indexed::new(|root: &SplatRoot| root.app.lookup.roll_table_choices())
            .row_at(table_row);
    let picker = kit::Picker::new(
        part(host, &id, "table-button"),
        "Table for new rolls",
        choices,
        cx,
    )
    .search_name("Find a roll table")
    .clear("No checks")
    .on_pick(move |root, pick, _, _| {
        let key = match pick {
            kit::Pick::Row(key) => Some(key),
            kit::Pick::Clear => None,
            kit::Pick::Create(_) => unreachable!(),
        };
        act(root, host, &id, Act::Choose(key));
        match state(root, &id).problem.take() {
            Some(why) => kit::Answer::Refused(why.into()),
            None => kit::Answer::Took,
        }
    });
    // The controls can fit together before there is room for a heading and a long key.
    let picker = if narrow(width) {
        picker.choices_width(FORM_WIDTH)
    } else if width < FORM_WIDTH {
        picker.stacked_rows(FORM_WIDTH)
    } else {
        picker.wide_rows(FORM_WIDTH)
    };
    let picker = match block.table {
        Some(table) => picker.chosen(word, Some(table.key.clone())),
        None if !logic::shown(view.event) => picker.chosen(word, None),
        None => picker.placeholder(word),
    };
    let line = match dice {
        Some(dice) => {
            kit::fact::dotted_after(controls(picker), kit::secondary_text(dice).min_w_0())
        }
        None => kit::wrapping_row().child(controls(picker)),
    };
    kit::field("Table for new rolls", None, None, line).pb(XS)
}

/// A check with no result: roll it, or type the number of the dice on the table.
fn roll(
    fields: &logic::State,
    host: Host,
    id: &str,
    label: &str,
    (at, empty): (u64, &[(u64, Option<i64>)]),
    blocked: Option<String>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let owner = id.to_owned();
    let field_id = |at| part(host, id, &format!("enter-{at}"));
    let next = empty.partition_point(|(offset, _)| *offset <= at);
    let next = empty
        .get(next)
        .or_else(|| empty.first())
        .map(|(at, _)| field_id(*at));
    let submit = move |root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>| {
        if let Some(action) = state(root, &owner).roll(at) {
            act(root, host, &owner, action);
            if state(root, &owner).warning(at).is_none()
                && let Some(next) = &next
            {
                kit::pane_step::request(next.clone(), window, cx);
            }
        }
        cx.notify();
    };
    let typed = fields.typed(at).to_owned();
    let words = kit::field::roll_label(&typed, "Roll");
    let press = submit.clone();
    let disabled = blocked.is_some();
    let button = kit::Button::quiet(part(host, id, &format!("roll-{at}")), words.clone())
        .icon(icons::DICE)
        .reserve_label("Use roll")
        .name(format!("{words} for {label}"))
        .density(Density::Read)
        .blocked(blocked)
        .on_click(cx.listener(move |root, _, window, cx| press(root, window, cx)));
    let edit = id.to_owned();
    let enter = edit.clone();
    let field = kit::field::roll(field_id(at), typed, label)
        .disabled(disabled)
        .warning(fields.warning(at).map(|words| words.to_owned().into()))
        .on_change(kit::on_edit(cx, move |root, words: &str| {
            state(root, &edit).set_typed(at, words);
        }))
        .on_enter(kit::on_window_act(cx, move |root, window, cx| {
            if !state(root, &enter).typed(at).trim().is_empty() {
                submit(root, window, cx);
            }
        }));
    kit::button::flush_toolbar(button)
        .flex_wrap()
        .child(field)
        .into_any_element()
}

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
    let mut offers = logic::offers(check, view);
    if host == Host::Timeline && view.event.session.is_none() && !offers.is_empty() {
        column = column.child(assign(root, id, &check.label, cx));
        offers.clear();
    }
    let result = std::rc::Rc::new(check.clone());
    let session = view.event.session;
    let choose = |name: String, picked: Option<logic::Picked>| {
        let owner = id.clone();
        let check = result.clone();
        kit::clicked(cx, move |root| {
            let planned = Planned {
                name: name.clone(),
                picked: picked.clone(),
                check: (*check).clone(),
                session,
            };
            act(root, host, &owner, Act::Plan(planned));
        })
    };
    let plan_item = |item: kit::MenuItem, name: &str, planned: bool| {
        item.accessible_name(format!("Plan “{name}” for {label}"))
            .blocked(planned.then_some("Already in the plan."))
    };
    let file_prompt = |name: &str| format!("Choose a file for “{name}”");
    let files = |mut menu: kit::MenuButton, name: String, choices: Vec<(logic::Picked, bool)>| {
        for (at, (pick, planned)) in choices.into_iter().enumerate() {
            let path = pick.file.path.to_string();
            let key = format!("{name}-{}-{path}", pick.file.id);
            let mut item = plan_item(kit::MenuItem::keyed(key, path.clone()), &path, planned);
            if at == 0 {
                item = item.heading_before(file_prompt(&name));
            }
            menu = menu.item(item.on_click(choose(name.clone(), Some(pick))));
        }
        menu
    };
    let key = |what: &str| part(host, id, &format!("{what}-{}", check.label));
    let several = offers.len() > 1;
    let mut offers = offers.into_iter().peekable();
    for (name, offer) in offers.by_ref().take(3) {
        column = match offer {
            Offer::One(true) => {
                let color = colors().document.saved;
                let words = if several {
                    format!("“{name}” is in the plan")
                } else {
                    "In the plan".to_owned()
                };
                let status = kit::status(&kit::Status::new(icons::OK, words, color));
                let line = kit::h_flex().min_h(Density::Read.control());
                column.child(line.child(status))
            }
            Offer::One(false) => {
                let key = key(&format!("plan-{name}"));
                let button = kit::Button::quiet(key, format!("Plan “{name}”"))
                    .density(Density::Read)
                    .name(format!("Plan “{name}” for {label}"))
                    .on_click(choose(name, None));
                column.child(kit::button::line([button]))
            }
            Offer::Choose(choices) => {
                let words = file_prompt(&name);
                let trigger = kit::Button::quiet(key(&format!("pick-{name}")), name.clone())
                    .density(Density::Read)
                    .name(format!("{label} · {words}"))
                    .hint(words)
                    .icon_after(icons::DOWN)
                    .fit();
                let menu = kit::MenuButton::new(key(&format!("files-{name}")), trigger);
                column.child(kit::button::toolbar(files(menu, name, choices)))
            }
        };
    }
    if offers.peek().is_some() {
        let more = kit::Button::quiet(key("more"), "More")
            .density(Density::Read)
            .icon_after(icons::DOWN)
            .name(format!("More to plan for {label}"));
        let mut menu = kit::MenuButton::new(key("choices"), more);
        let mut after_files = false;
        for (name, offer) in offers {
            menu = match offer {
                Offer::One(in_plan) => {
                    let item = kit::MenuItem::new(format!("Plan “{name}”"));
                    let item = if after_files {
                        item.rule_before()
                    } else {
                        item
                    };
                    after_files = false;
                    let item = plan_item(item, &name, in_plan);
                    menu.item(item.on_click(choose(name, None)))
                }
                Offer::Choose(choices) => {
                    after_files = true;
                    files(menu, name, choices)
                }
            };
        }
        column = column.child(kit::button::toolbar(menu));
    }
    let clear = kit::Button::quiet(part(host, id, &format!("clear-{}", check.label)), "Clear")
        .name(format!("Clear the check for {label}"))
        .density(Density::Read)
        .on_click(press(host, id, Act::Clear(check.clone()), cx));
    let line = kit::flex_row()
        .items_start()
        .gap(S)
        .max_w(READER_MEASURE)
        .min_w_0();
    line.child(column).child(clear).into_any_element()
}

/// Give the journey a session first: the fight goes in its plan.
fn assign(root: &SplatRoot, id: &str, check: &str, cx: &mut Context<SplatRoot>) -> AnyElement {
    let key = part(Host::Timeline, id, &format!("assign-{check}"));
    if root.app.timeline_page.session_choices.is_empty() {
        if let Some(warning) = root.pages.timeline.missing_folder {
            return kit::secondary_text(warning).into_any_element();
        }
        return super::pickers::new_session(key, root, cx).into_any_element();
    }
    let owner = id.to_owned();
    let choose = move |root: &mut SplatRoot, to: Option<Session>| {
        let to = to.and_then(Session::id);
        super::detail::set_session(root, &owner, to);
    };
    super::pickers::session(key, "Assign session", false, choose, cx)
        .placeholder("Assign session")
        .into_any_element()
}
