//! The open event: its fields, its notes and what links to it.
use super::{checks, notes, pickers};
use crate::gui::theme::{
    Density, FORM_WIDTH, L, M, S, SCROLL_BAR_WIDTH, Type, TypeFace, XS, colors,
};
use crate::gui::{SplatRoot, icons, kit};
use crate::timeline::page::{DetailReveal, PlaceHelp, Session, saving};
use crate::timeline::{
    Event, FightStatus, Kind, Moment, TIME_REPAIR, duration_words, read_duration,
};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, Styled, Window, div,
    prelude::*, px,
};

/// The width from which the notes have a column of their own.
pub(super) const SIDE_NOTES: Pixels = px(crate::design::tokens::FORM_WIDTH
    + crate::design::tokens::READER_MEASURE
    + 3. * crate::design::tokens::L);

fn part(id: &str, name: &str) -> ElementId {
    ElementId::Name(format!("timeline-event-{id}-{name}").into())
}

pub(super) fn place(
    root: &mut SplatRoot,
    id: &str,
    after: Option<&str>,
    cx: &mut Context<SplatRoot>,
) {
    let app = &mut root.app;
    let refused = app.timeline.place(id, after).err();
    if refused.is_none() {
        app.timeline_page.scroll_to = app.timeline.position(id);
    }
    app.timeline_page.place_refused = refused.map(|words| (id.to_owned(), words));
    cx.notify();
}

pub(crate) fn event_field(
    id: &str,
    name: &'static str,
    field: fn(&mut Event) -> &mut String,
    words: String,
    cx: &Context<SplatRoot>,
) -> kit::TextField {
    let owner = id.to_owned();
    kit::TextField::new(part(id, name), words)
        .name(name)
        .on_change(kit::on_edit(cx, move |root, words: &str| {
            let edit = |event: &mut Event| words.clone_into(field(event));
            root.app.timeline.edit_event(&owner, edit);
        }))
}

/// The event form and a journey in the plan both keep the DM’s words in the field.
pub(crate) fn length_field(field: kit::TextField, words: &str, span: Option<String>) -> gpui::Div {
    let (warning, help) = if words.trim().is_empty() {
        (None, Some("3h, 90 min or half a day".into()))
    } else if let Some(minutes) = read_duration(words) {
        let mut meaning = format!("= {}", duration_words(minutes));
        if let Some(span) = span {
            meaning.push_str(&format!(" · {span}"));
        }
        (None, Some(meaning.into()))
    } else {
        (Some(TIME_REPAIR.into()), None)
    };
    field.field("How long", warning, help)
}

pub(super) fn render(
    root: &mut SplatRoot,
    id: &str,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let Some(index) = root.app.timeline.position(id) else {
        return div().into_any_element();
    };
    let header = header(root, id, index, window, cx);
    let side = width >= SIDE_NOTES;
    let text = &root.app.timeline.events()[index].notes;
    let rows = if side {
        let room = window.viewport_size().height - px(300.0);
        (room / Type::Prose.line_px()).max(6.0) as usize
    } else {
        let lines = text.lines().take(12).map(|line| 1 + line.len() / 60);
        lines.sum::<usize>().clamp(3, 12)
    };
    let notes = notes::field(root, id, part(id, "notes"), rows, window, cx);
    let (notes, aside) = match side {
        true => (None, Some(notes)),
        false => (Some(notes), None),
    };
    let field_width = (width - SCROLL_BAR_WIDTH - M).min(FORM_WIDTH);
    let form = form(root, id, index, field_width, notes, window, cx);
    let inside = div().pr(M).pt(M).child(form);
    let scroll = &root.pages.timeline.form;
    let scroller = kit::scroll_column(part(id, "form"), inside).tracked(scroll);
    let aside_width = width - FORM_WIDTH - SCROLL_BAR_WIDTH - L - M;
    let aside = aside.map(|notes| div().w(aside_width).flex_none().pt(M).child(notes));
    let body = kit::flex_row()
        .flex_1()
        .min_h_0()
        .gap(L)
        .child(div().flex_1().min_w_0().h_full().child(scroller))
        .children(aside);
    let column = kit::v_flex().size_full().child(header).child(body);
    kit::layer::scroll_room(column, px(0.)).into_any_element()
}

fn header(
    root: &mut SplatRoot,
    id: &str,
    index: usize,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let c = colors();
    let more = part(id, "more");
    let menu_focus = kit::focus::own_handle(&more, window, cx);
    root.pages.timeline.menu_focus = Some(menu_focus.clone());
    let book = &root.app.timeline;
    let (event, day) = (&book.events()[index], book.shape().days[index]);
    let open_run = event.run.is_some() && event.run == book.open_id();
    let (copied, removed) = (id.to_owned(), id.to_owned());
    let more = kit::IconButton::more(more, &event.label(day)).track(&menu_focus);
    let menu = kit::MenuButton::icon(part(id, "menu"), more)
        .item(
            kit::MenuItem::new(super::copy_words(false, event.kind))
                .detail(crate::timeline::reference(event, day))
                .on_click(cx.listener(move |root, _, window, cx| {
                    super::copy_event(root, &copied, window, cx);
                })),
        )
        .item(
            kit::MenuItem::new("Delete event")
                .removal()
                .blocked(open_run.then_some("This fight is open. Close it first."))
                .on_click(cx.listener(move |root, _, window, cx| {
                    super::list::delete_event(root, &removed, window, cx);
                })),
        );
    let caption = match event.kind {
        Kind::Day => format!("Day {day}"),
        kind => kind.word().to_owned(),
    };
    let state = match super::copied(root, id) {
        true => kit::secondary_text(super::copy_words(true, event.kind)).into_any_element(),
        false => kit::status(&kit::Status::of(&saving(book, id))).into_any_element(),
    };
    let close = kit::IconButton::new(part(id, "close"), icons::CLOSE, "Close details")
        .on_click(cx.listener(|root, _, window, cx| super::close_details(root, window, cx)));
    let caption = kit::text::one_line(Type::Heading, c.text, caption);
    let icon = crate::timeline::kind_icon(event.kind);
    let unsaved = book.event_unsaved(id);
    kit::h_flex()
        .gap(S)
        .min_h(Density::Read.control())
        .pr(SCROLL_BAR_WIDTH + M)
        .child(kit::icon(icon, Type::Small, c.muted))
        .child(div().flex_1().min_w_0().child(caption))
        .when(unsaved, |line| {
            line.child(kit::unsaved_mark(part(id, "unsaved")))
        })
        .child(state)
        .child(menu)
        .when(!root.app.timeline_page.narrow, |line| line.child(close))
}

fn pair(first: gpui::Div, second: gpui::Div) -> gpui::Div {
    kit::flex_row()
        .gap(M)
        .child(first.flex_1().min_w_0())
        .child(second.flex_1().min_w_0())
}

fn form(
    root: &mut SplatRoot,
    id: &str,
    index: usize,
    width: Pixels,
    notes: Option<gpui::Div>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let c = colors();
    let focus_title = std::mem::take(&mut root.app.timeline_page.focus_title);
    let event = root.app.timeline.events()[index].clone();
    let start = root.app.timeline.shape().times[index];
    let words = event.title.clone();
    let title = event_field(id, "Title", |event| &mut event.title, words, cx)
        .focus(focus_title)
        .on_enter(kit::on_window_act(cx, super::leave_field));
    let numbered = (event.kind == Kind::Day).then(|| "Optional. Days number themselves.".into());
    let mut form = kit::v_flex()
        .w_full()
        .max_w(FORM_WIDTH)
        .child(kit::field("Title", numbered, None, title));
    let runs = &root.app.timeline_page.plan_names.saved_runs;
    let status = root.app.timeline.fight_status(&event, runs);
    let result = status.summary(false);
    if !result.is_empty() {
        let key = part(id, "log");
        let words = "Open the log";
        let result = kit::body_text(format!("Result: {result}"));
        let mut line = kit::h_flex().flex_wrap().gap(S).pb(M).child(result);
        let mut entries = Vec::new();
        match (status, event.run) {
            (FightStatus::Live(_), Some(run)) => {
                line = line.child(live_log(run, key, words.into(), cx))
            }
            (FightStatus::Saved(_), Some(run)) => {
                let state = window.use_keyed_state(key.clone(), cx, |_, _| false);
                let open = *state.read(cx);
                let label = if open { "Close the log" } else { words };
                let log = kit::FoldHeading::new(key, label, open)
                    .child(kit::secondary_text(label))
                    .on_toggle(move |open, window, cx| {
                        state.update(cx, |state, _| *state = *open);
                        window.refresh();
                    });
                line = line.child(log);
                if open
                    && let Some(fight) =
                        super::super::sessions::with_plan(root, |sessions, _, _, plan| {
                            sessions.played_fight(run, plan)
                        })
                {
                    match &*fight {
                        Ok(fight) => {
                            entries.extend(fight.log.iter().cloned().map(kit::secondary_text))
                        }
                        Err(why) => entries.push(kit::secondary_text(why.clone())),
                    }
                }
            }
            _ => {}
        }
        form = form.child(line).children(entries);
    }
    let kind = kind_field(root, &event, cx);
    if event.kind == Kind::Day {
        form = form.child(kind);
    } else {
        let wanted = (id.to_owned(), DetailReveal::Length);
        let reveal = &mut root.app.timeline_page.reveal_detail;
        let focus = reveal.take_if(|at| *at == wanted).is_some();
        let usual = match event.kind {
            Kind::LongRest => "8 hours",
            Kind::ShortRest => "1 hour",
            _ => "",
        };
        let words = event.duration.clone();
        let length = event_field(id, "How long", |event| &mut event.duration, words, cx)
            .placeholder(usual)
            .focus(focus)
            .on_enter(kit::on_window_act(cx, super::leave_field));
        let length = length_field(length, &event.duration, None);
        let align = focus.then_some(kit::reveal::Align::Top);
        let line = if event.run.is_some() {
            kit::v_flex().child(kind.pb(M)).child(length.pb(XS))
        } else {
            pair(kind.pb(XS), length.pb(XS))
        };
        form = form.child(kit::reveal::revealed(line, align));
    }
    form = form.children(clock(root, &event, index, start, cx));
    if event.kind == Kind::LongRest {
        let (owner, restores) = (id.to_owned(), event.restores);
        let assigned = event.session.is_some();
        let press = kit::clicked(cx, move |root| {
            root.app.timeline.set_restores(&owner, !restores);
        });
        let ruling = rest_ruling(part(id, "ruling"), restores, assigned, press);
        form = form.child(div().pb(M).child(ruling));
    }
    let session = session_field(root, &event, cx);
    let after = after_field(root, id, index, cx);
    form = form.children(notes);
    form = form.child(place_field(root, id, &event.place, window, cx));
    form = match width < crate::gui::theme::READER_MEASURE {
        true => form.child(session).child(after),
        false => form.child(pair(session, after)),
    };
    let tables = root.app.timeline_page.tables.as_ref();
    let offered = |tables: &std::sync::Arc<splat_campaign::loot::Sources>| {
        crate::timeline::checks::offered(&event, &tables.tables)
    };
    if crate::timeline::checks::shown(&event) || tables.is_some_and(offered) {
        form = form.child(checks::render(root, id, cx));
    } else {
        form = form.children(checks::setup_hint(root, id));
    }
    let mentions = root.app.sessions.mentioning(id);
    if !mentions.is_empty() {
        let links = mentions.iter().map(|(target, label)| {
            let key = part(id, &format!("mention-{target}"));
            open_session(key, label.clone(), *target, cx).wrap()
        });
        let links = kit::v_flex().items_start().children(links);
        let links = kit::field("Mentioned in", None, None, links);
        form = form.child(kit::gap(M)).child(links);
    }
    let extra = event.extra.iter();
    let extra = extra.filter_map(|(label, value)| Some((label.as_str()?, value.as_str()?)));
    let extra: Vec<_> = extra
        .map(|(label, value)| kit::text(Type::Body, c.muted, format!("{label}: {value}")))
        .collect();
    if !extra.is_empty() {
        let extra = kit::v_flex().gap(XS).children(extra);
        form = form.child(kit::field("Other fields in Timeline.md", None, None, extra));
    }
    form
}

fn kind_field(root: &mut SplatRoot, event: &Event, cx: &mut Context<SplatRoot>) -> gpui::Div {
    let owner = event.id.clone();
    if event.run.is_none() {
        let kinds = Kind::ALL.iter().map(|kind| (*kind, kind.word()));
        let key = part(&owner, "kind");
        let choice = kit::Dropdown::keyed(key, "Kind of event", kinds, Some(event.kind)).on_select(
            kit::on_edit(cx, move |root, kind: &Kind| {
                root.app.timeline.set_kind(&owner, *kind);
            }),
        );
        return kit::field("Kind", None, None, choice);
    }
    let continued = event.sessions().nth(1).is_some();
    let session = match continued {
        true => root.app.sessions.timeline_destination(),
        false => event.session,
    };
    let rest = kit::Button::quiet(part(&owner, "rest"), "Add long rest after this fight")
        .name("Add long rest after fight")
        .density(Density::Read)
        .on_click(kit::clicked(cx, move |root| {
            let rest = root.app.timeline.rest_after_fight(&owner, session);
            super::added(root, rest);
        }));
    kit::button::flush_line([rest])
}

pub(super) fn live_log(
    id: uuid::Uuid,
    key: ElementId,
    words: String,
    cx: &Context<SplatRoot>,
) -> kit::Link {
    kit::link(key, words)
        .small()
        .wrap()
        .on_click(kit::clicked(cx, move |root| {
            if let Some(run) = root.app.encounters.run_mut().filter(|run| run.id() == id) {
                run.page.show(crate::encounter_run::Panel::Log);
                run.page.wants_side_closed = true;
                root.app.page = crate::Page::Run;
            }
        }))
}

/// When the event starts and ends, or how to start the clock before it.
fn clock(
    root: &SplatRoot,
    event: &Event,
    index: usize,
    start: Option<Moment>,
    cx: &mut Context<SplatRoot>,
) -> Option<gpui::Div> {
    let (day, id) = (event.kind == Kind::Day, event.id.clone());
    if let Some(start) = start.filter(|_| !day) {
        let starts = kit::secondary_text(format!("Starts: {}", start.words()));
        let minutes = event.minutes();
        if minutes == 0 {
            return Some(starts.pb(L));
        }
        let end = start.after(minutes).words();
        let line = kit::flex_row().flex_wrap().gap(S).pb(L);
        return Some(
            line.child(starts)
                .child(kit::secondary_text(format!("Ends: {end}"))),
        );
    }
    if day && (index == 0 || start != Some(Moment::Day(1))) {
        return None;
    }
    let book = &root.app.timeline;
    let link = if day {
        let words = "Move day 1 before the first event";
        Some(
            kit::link(part(&id, "move-clock"), words)
                .on_click(cx.listener(move |root, _, _, cx| place(root, &id, None, cx))),
        )
    } else if book.shape().now.is_none() && book.unreadable().is_none() {
        let words = "Add day 1 before the first event";
        Some(
            kit::link(part(&id, "start-clock"), words).on_click(kit::clicked(cx, |root| {
                let session = root.app.sessions.timeline_destination();
                let day = root.app.timeline.start_clock(session);
                super::added(root, day);
            })),
        )
    } else {
        None
    };
    let help = kit::help("The clock skips events before the first day.");
    Some(kit::v_flex().gap(XS).pb(L).child(help).children(link))
}

pub(crate) fn rest_ruling(
    id: ElementId,
    restores: bool,
    assigned: bool,
    on_press: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> gpui::Div {
    let name = match restores {
        true => "Ignore for starting HP",
        false => "Count for starting HP",
    };
    let choice = kit::Checkbox::new(id, "Count for starting HP", restores)
        .name(name)
        .hint("Start everyone at full HP in this session. Sheets stay as they are.")
        .on_click(on_press);
    let unassigned = "This rest has no session, so it does not change starting HP.";
    kit::v_flex()
        .gap(XS)
        .children((!assigned).then(|| kit::help(unassigned)))
        .children((assigned || restores).then_some(choice))
}

fn open_session(
    id: ElementId,
    words: String,
    target: uuid::Uuid,
    cx: &Context<SplatRoot>,
) -> kit::Link {
    kit::Link::new(id, words).on_click(kit::clicked(cx, move |root| {
        root.app.open_session(target);
    }))
}

fn session_field(root: &SplatRoot, event: &Event, cx: &mut Context<SplatRoot>) -> gpui::Div {
    let (id, own) = (event.id.as_str(), event.session);
    if own.is_none() && root.app.timeline_page.session_choices.is_empty() {
        let none = kit::secondary_text("No sessions yet");
        return kit::field("Session", None, None, none);
    }
    let owner = id.to_owned();
    let choose = move |root: &mut SplatRoot, to: Option<Session>| {
        let to = to.and_then(Session::id);
        root.app.timeline.set_session(&owner, to);
    };
    let name = "Session of this event";
    let mut picker = pickers::session(part(id, "session"), name, false, choose, cx)
        .clear("No session")
        .placeholder("Not in the session list");
    let words = own.and_then(|own| Some((own, pickers::session_words(root, own)?)));
    if let Some((own, words)) = &words {
        picker = picker.chosen(words.clone(), Some(Session::Named(*own)));
    } else if own.is_none() {
        picker = picker.chosen("No session", None);
    }
    let link = words.map(|(own, words)| {
        let key = part(id, "open-session");
        open_session(key, "Open this session".into(), own, cx).hint(words)
    });
    let continued: Vec<_> = event.sessions().skip(1).flatten().collect();
    let label = match continued.is_empty() {
        true => "Session",
        false => "Started in",
    };
    let mut field = kit::field(label, None, None, picker).children(link);
    for target in continued {
        field = match pickers::session_words(root, target) {
            Some(words) => {
                let key = part(id, &format!("continued-{target}"));
                field.child(open_session(key, format!("Continued in {words}"), target, cx).wrap())
            }
            None => field.child(kit::secondary_text("Continued in a missing session")),
        };
    }
    field
}

pub(super) fn place_link(
    key: ElementId,
    words: String,
    place: uuid::Uuid,
    cx: &Context<SplatRoot>,
) -> kit::Link {
    let to = kit::markdown::link_index_of(cx).and_then(|index| index.destination_of(place));
    kit::Link::object(key, words, to).on_click(kit::clicked(cx, move |root| {
        root.app.open_in_lookup(place);
    }))
}

fn place_field(
    root: &mut SplatRoot,
    id: &str,
    words: &str,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let lookup = root.app.lookup.index();
    let page = &mut root.app.timeline_page;
    let help = page.place_help_of(words, lookup.as_deref());
    let (names, link) = match help {
        PlaceHelp::None => (Vec::new(), None),
        PlaceHelp::Close(names) => (names, None),
        PlaceHelp::Exact(place, name) => {
            let link = place_link(part(id, "read-place"), format!("Read {name}"), place, cx).wrap();
            (Vec::new(), Some(link.into_any_element()))
        }
    };
    let mut field = event_field(id, "Where", |event| &mut event.place, words.to_owned(), cx)
        .on_enter(kit::on_window_act(cx, super::leave_field));
    // Keep one input and its Undo when the suggestions appear or disappear.
    let edit = field.search_edit(window, cx);
    if names.is_empty() {
        return kit::field("Where", None, None, field).children(link);
    }
    let more = kit::IconButton::overflow(part(id, "place-more"), "Similar places");
    let menu = kit::MenuButton::icon(part(id, "place-names"), more).in_field(field);
    let menu = names.into_iter().fold(menu, |menu, name| {
        let input = edit.clone();
        let item = kit::MenuItem::new(name.clone());
        menu.item(item.on_click(move |_, window, cx| input.replace(name.clone(), window, cx)))
    });
    kit::field("Where", None, None, menu)
}

fn after_field(root: &SplatRoot, id: &str, index: usize, cx: &mut Context<SplatRoot>) -> gpui::Div {
    const START: &str = "Start of the timeline";
    let page = &root.app.timeline_page;
    let before = index.checked_sub(1);
    let before = before.map(|before| root.app.timeline.events()[before].id.clone());
    let words = match &before {
        None => START.to_owned(),
        Some(before) => {
            let row = page.event_choices.get(before);
            row.map_or(String::new(), |row| row.words)
        }
    };
    let refused = page.place_refused.as_ref();
    let refused = refused.filter(|(of, _)| of == id);
    let refused = refused.map(|(_, words)| (*words).into());
    let owner = id.to_owned();
    let source = pickers::place_after(id.to_owned());
    let key = part(id, "place-after");
    let picker = kit::Picker::new(key, "Place this event after", source, cx)
        .search_name("Find an event")
        .clear(START)
        .chosen(words, before.clone())
        .on_pick(move |root, pick, _, cx| {
            let after = match pick {
                kit::Pick::Row(after) => Some(after),
                kit::Pick::Clear | kit::Pick::Create(_) => None,
            };
            if after != before {
                place(root, &owner, after.as_deref(), cx);
            }
            kit::Answer::Took
        });
    kit::field("Place after", None, refused, picker)
}
