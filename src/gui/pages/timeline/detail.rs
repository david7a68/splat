//! The event header keeps the source session, Copy link, save state and menu with the title.
//! Session, Where and Notes precede timing and encounter checks in the scrolling form.
use super::{checks, notes};
use crate::gui::theme::{
    Density, FORM_WIDTH, ICON_SLOT, L, M, READER_MEASURE, S, SCROLL_BAR_WIDTH, Type, TypeExt, XS,
    colors,
};
use crate::gui::{SplatRoot, icons, kit};
use crate::timeline::page::{
    CheckReveal, DetailAct, PlaceHelp, saving_blocked, saving_now, saving_states,
};
use crate::timeline::{EventDisplay as _, Kind, Place, clock_words, reference};
use gpui::{
    AnyElement, ClipboardItem, Context, ElementId, IntoElement, ParentElement, SharedString,
    Styled, Window, div, prelude::*, px,
};
use std::time::{Duration, Instant};

/// How long `Copied` shows after Copy link.
pub(super) const COPIED_FOR: Duration = Duration::from_secs(2);

/// An element id of a part of the form of the event `id`.
fn part(id: &str, name: &str) -> ElementId {
    ElementId::Name(format!("timeline-event-{id}-{name}").into())
}

/// Apply what the form did (`TimelinePage::apply_detail`), then draw again.
pub(crate) fn apply(
    root: &mut SplatRoot,
    id: &str,
    action: DetailAct,
    cx: &mut Context<SplatRoot>,
) {
    let sessions = root.app.sessions.links();
    let app = &mut root.app;
    app.timeline_page
        .apply_detail(&mut app.timeline, &mut app.sessions, &sessions, id, action);
    cx.notify();
}

/// A single-line edit on Timeline or in a session plan. Notes have their own editor.
pub(crate) enum EventLine {
    Title(String),
    Place(String),
    Duration(String),
}

/// The same field owns typing, a suggestion and Undo. The owner includes the file so
/// opening a copy of a campaign cannot give an event the other copy's text history.
pub(crate) fn event_field(
    owner: crate::timeline::OfEvent,
    line: EventLine,
    cx: &Context<SplatRoot>,
) -> kit::TextField {
    use crate::timeline::EventText;
    let (name, field, words) = match line {
        EventLine::Title(words) => ("Title", EventText::Title, words),
        EventLine::Place(words) => ("Where", EventText::Place, words),
        EventLine::Duration(words) => ("How long", EventText::Duration, words),
    };
    let file = ElementId::Path(owner.file.0.as_path().into());
    let key = ElementId::NamedChild(file.into(), format!("{}-{name}", owner.id).into());
    let mut input = kit::TextField::new(key, words).name(name);
    if matches!(field, EventText::Duration) {
        // Only a journey with checks can have a pending length.
        let commit = || {
            let owner = owner.clone();
            crate::gui::pages::trackers::act(cx, move |root| {
                let book = &mut root.app.timeline;
                if book.file() == owner.file {
                    crate::timeline::checks::commit_length(book, &owner.id);
                }
            })
        };
        input = input.on_enter(commit()).on_blur(commit());
    }
    input.on_replace(cx, move |root, before, after| {
        root.app.timeline.replace_text(&owner, field, before, after)
    })
}

/// The form of the open event `id`.
pub(crate) fn render(
    root: &mut SplatRoot,
    id: &str,
    width: gpui::Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let Some(index) = root.app.timeline.position(id) else {
        return div().into_any_element();
    };
    crate::timeline::checks::settle_length(&mut root.app.timeline, Some(index));
    let page = &mut root.app.timeline_page;
    page.copied = page
        .copied
        .take()
        .filter(|(_, at)| at.elapsed() < COPIED_FOR);
    let copied = page.copied.as_ref().is_some_and(|(copied, _)| copied == id);
    if std::mem::take(&mut page.reset_detail) {
        root.pages
            .timeline
            .form
            .set_offset(gpui::point(px(0.0), px(0.0)));
    }
    let focus_title = std::mem::take(&mut page.focus_title);
    let field_width = (width - SCROLL_BAR_WIDTH - M).min(FORM_WIDTH);
    let book = &root.app.timeline;
    let shape = book.shape();
    let days = shape.days();
    let event = &book.events()[index];
    let title = event.label(days[index]);
    let link = reference(event, days[index]);
    let open_run = event.run.is_some() && event.run == page.open_run;
    let tables = page
        .tables
        .as_ref()
        .map_or(&[][..], |sources| &sources.tables);
    // The title line: the kind before the title, Copy link, the save state, the `⋯` menu.
    let saving = saving_states();
    let now = kit::Status::of(&saving[saving_now(book, id)]);
    let copy = {
        let owner = id.to_owned();
        kit::Button::secondary(
            part(id, "copy"),
            if copied { "Copied" } else { "Copy link" },
        )
        .icon(if copied { icons::OK } else { icons::COPY })
        .density(Density::Read)
        .on_click(cx.listener(move |root, _, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(link.clone()));
            root.app.timeline_page.copied = Some((owner.clone(), Instant::now()));
            root.ctx.request_repaint_after(COPIED_FOR);
            cx.notify();
        }))
    };
    let mut menu = kit::MenuButton::new(
        part(id, "menu"),
        kit::Button::quiet(part(id, "more"), "")
            .icon(icons::EXPAND)
            .name(format!("More actions for {title}"))
            .density(Density::Read),
    );
    if crate::timeline::checks::offered(event, tables) {
        let owner = id.to_owned();
        menu = menu.item(
            kit::MenuItem::new("Roll for encounters").on_click(cx.listener(
                move |root, _, _, cx| {
                    let action = DetailAct::Checks(crate::timeline::checks::Act::Start);
                    apply(root, &owner, action, cx);
                },
            )),
        );
    } else if crate::timeline::checks::shown(event) {
        let owner = id.to_owned();
        menu = menu.item(
            kit::MenuItem::new("Show encounter checks").on_click(kit::clicked(cx, move |root| {
                root.app.timeline_page.reveal_checks = Some((owner.clone(), CheckReveal::Table));
            })),
        );
    }
    let owner = id.to_owned();
    menu = menu.item(
        kit::MenuItem::new("Remove")
            .destructive()
            .blocked(open_run.then_some("This run is open. Close it first."))
            .on_click(cx.listener(move |root, _, _, cx| {
                let action = DetailAct::Remove;
                apply(root, &owner, action, cx);
            })),
    );
    let (session, source) = session_field(root, id, event.own_session(), cx);
    // The kind before the title: its icon alone for a day or an untitled event.
    let kind_word = crate::timeline::page::header_kind(event);
    let kind_icon = crate::timeline::kind_icon(event.kind);
    // Reserve the full actions and status even while Copied or Saving… shows.
    let measure = kit::measure::width;
    // The title's mark: the one answer its list row reads too (issue #1155).
    let unsaved = book.event_unsaved(id);
    let status_room = saving
        .iter()
        .map(|state| measure(window, Type::Small, state.word))
        .fold(px(0.0), gpui::Pixels::max)
        + ICON_SLOT;
    let source_width = if source.is_some() {
        measure(window, Type::Body, OPEN_SESSION) + L
    } else {
        px(0.0)
    };
    let need = measure(window, Type::Small, kind_word)
        + ICON_SLOT
        + measure(window, Type::Heading, &title)
        + ICON_SLOT // the unsaved mark
        + source_width
        + crate::gui::pages::trackers::measure::button_width(window, "Copy link", true)
        + status_room
        + Density::Read.control()
        + S * 5.0;
    let actions = kit::h_flex()
        .gap(L)
        .justify_end()
        .flex_none()
        .children(source)
        .child(copy);
    let (inline, below) = if need > field_width {
        (None, Some(actions))
    } else {
        (Some(actions), None)
    };
    let heading = kit::h_flex()
        .gap(S)
        .min_h(Density::Read.control())
        .child(
            kit::h_flex()
                .gap(XS)
                .min_w_0()
                .flex_1()
                .child(kit::icon(kind_icon, Type::Small, c.muted))
                .when(!kind_word.is_empty(), |line| {
                    line.child(kit::secondary_text(kind_word).flex_none())
                })
                .child(kit::text::one_line(Type::Heading, c.text, title.clone()).min_w_0())
                .when(unsaved, |line| {
                    line.child(kit::unsaved_mark(part(id, "unsaved")))
                }),
        )
        .children(inline)
        .child(div().flex_none().w(status_room).child(kit::status(&now)))
        .child(menu);
    let mut header = kit::v_flex()
        .gap(XS)
        .w(field_width)
        .child(heading)
        .children(below);
    if let Some(reason) = saving_blocked(book) {
        header = header.child(kit::secondary_text(reason));
    }
    let title_field = event_field(book.of_event(id), EventLine::Title(event.title.clone()), cx)
        .focus(focus_title);
    header = header
        .child(kit::rule())
        .child(kit::gap(XS))
        .child(
            kit::field(
                "Title",
                (event.kind == Kind::Day).then(|| "Optional. Days number themselves.".into()),
                None,
                title_field,
            )
            .pb(XS),
        )
        .child(kit::rule());
    let form = form(root, id, index, field_width, session, window, cx);
    // Review of #817 (P3): the title line stays above the form only while it leaves the form at
    // least one control row; below that it scrolls with the form, so the form always has room.
    // Its height and the column's are the last frame's.
    let room = root.pages.timeline.detail_room.clone();
    let (header_height, column_height) = room.get();
    let scrolls =
        column_height > px(0.0) && column_height - header_height < Density::Read.control();
    let header = {
        let room = room.clone();
        div()
            .relative()
            .child(header)
            .child(kit::on_prepaint(move |bounds, window, _| {
                let (old, column) = room.get();
                if old != bounds.size.height {
                    room.set((bounds.size.height, column));
                    window.refresh();
                }
            }))
    };
    let column_probe = kit::on_prepaint(move |bounds, window, _| {
        let (header, old) = room.get();
        if old != bounds.size.height {
            room.set((header, bounds.size.height));
            window.refresh();
        }
    });
    let column = kit::v_flex().relative().size_full();
    let column =
        if scrolls {
            column.child(kit::scroll::scroll_column_with(
                part(id, "form"),
                &root.pages.timeline.form,
                div().child(header).child(div().pr(M).pt(M).child(form)),
            ))
        } else {
            column.child(header).child(div().flex_1().min_h_0().child(
                kit::scroll::scroll_column_with(
                    part(id, "form"),
                    &root.pages.timeline.form,
                    div().pr(M).pt(M).child(form),
                ),
            ))
        };
    column.child(column_probe).into_any_element()
}

const OPEN_SESSION: &str = "Open this session";

/// Only a listed session has a link. A missing note keeps its own assignment and placeholder.
fn session_field(
    root: &SplatRoot,
    id: &str,
    own: Option<uuid::Uuid>,
    cx: &mut Context<SplatRoot>,
) -> (gpui::Div, Option<kit::Link>) {
    let mut session = kit::Picker::new(
        part(id, "session"),
        "Session of this event",
        super::pickers::Sessions,
        cx,
    )
    .search_name("Find a session")
    .clear("No session")
    .placeholder("Not in the session list");

    let mut source = None;
    if let Some(target) = own {
        if let Some(words) = super::pickers::session_words(root, target) {
            source = Some(
                kit::Link::new(part(id, "open-session"), OPEN_SESSION)
                    .hint(words.clone())
                    .on_click(kit::clicked(cx, move |root| {
                        root.app.timeline_page.open_session = Some(target)
                    })),
            );
            session = session.chosen(words, Some(target));
        }
    } else {
        session = session.chosen("No session", None);
    }
    let owner = root.app.timeline.of_event(id);
    let field = kit::field(
        "Session",
        None,
        None,
        session.on_pick(move |root, pick, _, cx| {
            let session = match pick {
                kit::Pick::Row(session) => Some(session),
                kit::Pick::Clear | kit::Pick::Create(_) => None,
            };
            root.app.timeline.choose(
                &owner,
                crate::timeline::EventChoice::Session {
                    from: own,
                    to: session,
                },
            );
            cx.notify();
            kit::Answer::Took
        }),
    );
    (field, source)
}

/// Two equal columns. A long value wraps within its own field.
fn pair(first: gpui::Div, second: gpui::Div) -> gpui::Div {
    kit::flex_row()
        .gap(M)
        .child(first.flex_1().min_w_0())
        .child(second.flex_1().min_w_0())
}

/// The same starting HP choice on the session plan and the Timeline. An event
/// outside a session cannot supply a fight's HP, even if it once had a ruling.
pub(crate) fn rest_ruling(
    id: ElementId,
    restores: bool,
    assigned: bool,
    on_press: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let status = crate::timeline::page::long_rest_status(assigned && restores);
    let mut row = kit::wrapping_row()
        .gap(L)
        .child(kit::status(&kit::Status::of(&status)));
    if !assigned {
        row = row.child(kit::help(if restores {
            "Assign a session to apply the full HP ruling."
        } else {
            "Assign a session to count this rest for starting HP."
        }));
    }
    if assigned || restores {
        row = row.child(
            kit::Button::quiet(id, if restores {
                "Ignore for starting HP"
            } else {
                "Count for starting HP"
            })
            .density(Density::Read)
            .hint("A long rest can start everyone at full HP in this session. Sheets stay as they are.")
            .on_click(on_press),
        );
    }
    row
}

/// Where, and the locations it could be.
fn place_field(
    owner: crate::timeline::OfEvent,
    value: &str,
    hint: PlaceHelp,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let mut input = event_field(owner.clone(), EventLine::Place(value.to_owned()), cx);
    let mut help = None;
    match hint {
        PlaceHelp::None => {}
        PlaceHelp::Exact(place, name) => {
            help = Some(
                kit::Link::object(
                    part(&owner.id, "read-place"),
                    format!("Read {name}"),
                    kit::markdown::link_index_of(cx).and_then(|index| index.destination_of(place)),
                )
                .wrap()
                .on_click(cx.listener(move |root, _, _, cx| {
                    root.app.timeline_page.open_place = Some(place);
                    cx.notify();
                })),
            );
        }
        PlaceHelp::Close(names) => input = input.suggestions(names),
    }
    kit::field("Where", None, None, input).children(help)
}

/// The form under the title line, which scrolls.
fn form(
    root: &mut SplatRoot,
    id: &str,
    index: usize,
    width: gpui::Pixels,
    session: gpui::Div,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let notes = notes::field(root, id, part(id, "notes"), 3, window, cx);
    let book = &root.app.timeline;
    let event = &book.events()[index];
    let starts = book.shape().starts()[index];
    let hint = root
        .app
        .timeline_page
        .place_help_of(&event.place, root.app.lookup.index().as_deref());
    let place = place_field(book.of_event(id), &event.place, hint, cx);
    let mut form = kit::v_flex().w_full().max_w(FORM_WIDTH);
    form = if width >= READER_MEASURE {
        form.child(pair(session, place))
    } else {
        form.child(session).child(place)
    };
    form = form.child(notes);
    if !event.result.is_empty() {
        let open = event.run.is_some() && event.run == root.app.timeline_page.open_run;
        form = form.child(kit::field(
            "From the run",
            None,
            None,
            kit::body_text(crate::timeline::played_fight_summary(event, open)),
        ));
    }
    // Kind.
    let day_start = starts
        .filter(|_| event.kind == Kind::Day)
        .map(|start| SharedString::from(format!("Starts: {}", clock_words(start))));
    let owner = book.of_event(id);
    let from = event.kind;
    let kind = kit::field(
        "Kind",
        day_start,
        None,
        kit::Dropdown::keyed(
            part(id, "kind"),
            "Kind of event",
            Kind::ALL.iter().map(|kind| (*kind, kind.word())),
            Some(event.kind),
        )
        .on_select(kit::on_edit(cx, move |root, kind: &Kind| {
            root.app.timeline.choose(
                &owner,
                crate::timeline::EventChoice::Kind { from, to: *kind },
            );
        })),
    );
    // settle_length keeps a draft only for a journey with checks.
    let length = book.length.words(event);
    let with_checks = crate::timeline::checks::shown(event);
    if event.kind != Kind::Day {
        let focus_length = matches!(
            root.app.timeline_page.reveal_checks,
            Some((_, CheckReveal::Length))
        );
        let hint = match event.kind {
            Kind::LongRest => "8 hours",
            Kind::ShortRest => "1 hour",
            _ => "",
        };
        let field = event_field(book.of_event(id), EventLine::Duration(length.clone()), cx)
            .placeholder(hint)
            .focus(focus_length);
        let controls = pair(
            kind.pb(px(0.0)),
            kit::field("How long", None, None, field).pb(px(0.0)),
        );
        form = form
            .child(kit::reveal::revealed(
                controls,
                focus_length.then_some(kit::reveal::Align::Top),
            ))
            .child(
                kit::secondary_text("For example, 4 hours, 1 day or half a day.")
                    .pt(XS)
                    .pb(S),
            );
    } else {
        form = form.child(kind);
    }
    // Starts and Ends; a length the clock cannot count takes Ends' place with its warning.
    if let Some(start) = starts.filter(|_| event.kind != Kind::Day) {
        let mut line = kit::flex_row()
            .flex_wrap()
            .gap(S)
            .pb(S)
            .child(kit::secondary_text(format!(
                "Starts: {}",
                clock_words(start)
            )));
        line = match event.time_warning() {
            Some(warning) => line.child(
                div()
                    .id(part(id, "time-warning"))
                    .child(kit::text(Type::Small, c.result.warning, warning))
                    .tooltip(kit::tooltip::tip(crate::timeline::TIME_REPAIR.into())),
            ),
            None => line.child(kit::secondary_text(format!(
                "Ends: {}",
                clock_words(start.saturating_add(event.minutes()))
            ))),
        };
        form = form.child(line);
    }
    // The rest ruling: the status now in force and the action that changes it.
    if event.kind == Kind::LongRest {
        let restores = event.restores;
        let owner = id.to_owned();
        form = form.child(div().pb(M).child(rest_ruling(
            part(id, "ruling"),
            restores,
            event.own_session().is_some(),
            cx.listener(move |root, _, _, cx| {
                let action =
                    DetailAct::Ruling(crate::timeline::page::RestRulingAction::Set(!restores));
                apply(root, &owner, action, cx);
            }),
        )));
    }
    // A journey's encounter checks, under its own How long.
    if with_checks {
        form = form.child(checks::render(root, id, index, &length, starts, window, cx));
    } else {
        form = form.children(checks::result_message(
            root,
            checks::Host::Timeline,
            id,
            &super::detail_scope(),
            cx,
        ));
    }
    let book = &root.app.timeline;
    let event = &book.events()[index];
    for (label, value) in &event.extra {
        if let (Some(label), Some(value)) = (label.as_str(), value.as_str()) {
            form = form.child(kit::text(Type::Body, c.muted, format!("{label}: {value}")));
        }
    }
    // Link text, folded.
    let link = reference(event, book.shape().days()[index]);
    let link_open = root.pages.timeline.link_open;
    form = form.child(crate::gui::pages::trackers::section_heading(
        part(id, "link-text"),
        "Link text",
        0,
        link_open,
        cx.listener(|root, _, _, cx| {
            root.pages.timeline.link_open = !root.pages.timeline.link_open;
            cx.notify();
        }),
    ));
    if link_open {
        form = form.child(div().ty(Type::Mono).text_color(c.muted).pb(S).child(link));
    }
    // The session notes that mention it.
    let mentions = root.app.sessions.mentioning(id);
    if !mentions.is_empty() {
        let mut links = kit::v_flex().items_start();
        for (target, label) in mentions {
            let target = *target;
            links = links.child(
                kit::Link::new(part(id, &format!("mention-{target}")), label.clone())
                    .wrap()
                    .on_click(kit::clicked(cx, move |root| {
                        root.app.timeline_page.open_session = Some(target);
                    })),
            );
        }
        form = form
            .child(kit::gap(M))
            .child(kit::field("Mentioned in", None, None, links));
    }
    // Place after: the event before this one, in a picker of every other event.
    let before = index
        .checked_sub(1)
        .map(|before| book.events()[before].id.clone());
    let mut place = kit::Picker::new(
        part(id, "place-after"),
        "Place this event after",
        super::pickers::PlaceAfter(id.to_owned()),
        cx,
    )
    .search_name("Find an event")
    .clear("Start of the timeline");
    place = match before.clone() {
        None => place.chosen("Start of the timeline", None),
        Some(before) => {
            let words = super::pickers::event_words(root, &before).unwrap_or_default();
            place.chosen(words, Some(before))
        }
    };
    let owner = id.to_owned();
    let refused = root
        .app
        .timeline_page
        .place_refused(id)
        .map(SharedString::from);
    let before = before.map_or(Place::Start, Place::After);
    form = form.child(kit::gap(M)).child(kit::field(
        "Place after",
        None,
        refused,
        place.on_pick(move |root, pick, _, cx| {
            let place = match pick {
                kit::Pick::Row(after) => Place::After(after),
                kit::Pick::Clear => Place::Start,
                kit::Pick::Create(_) => return kit::Answer::Took,
            };
            if place == before {
                return kit::Answer::Took;
            }
            let action = DetailAct::Place(place);
            apply(root, &owner, action, cx);
            kit::Answer::Took
        }),
    ));
    form.into_any_element()
}
