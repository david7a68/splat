//! The header keeps the event type, save status and actions visible.
//! Title scrolls with the fields. The session and place links stay with their fields.
use super::{checks, notes};
use crate::gui::kit::WithTooltip as _;
use crate::gui::theme::{
    Density, FORM_WIDTH, L, M, S, SCROLL_BAR_WIDTH, Type, TypeFace, XS, colors,
};
use crate::gui::{SplatRoot, icons, kit};
use crate::timeline::page::{
    DetailAct, DetailReveal, PlaceHelp, Session, saving_blocked, saving_now, saving_states,
};
use crate::timeline::{EventDisplay as _, Kind, Place, clock_words, reference};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, SharedString, Styled, Window, div,
    prelude::*, px,
};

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
    let app = &mut root.app;
    app.timeline_page
        .apply_detail(&mut app.timeline, &mut app.sessions, id, action);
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

/// At this width Notes has a full reading column beside the rest of the form.
pub(super) const SIDE_NOTES: gpui::Pixels = px(crate::design::tokens::FORM_WIDTH
    + crate::design::tokens::READER_MEASURE
    + 3. * crate::design::tokens::L);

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
    if std::mem::take(&mut page.reset_detail) {
        root.pages.timeline.title_visible.set(true);
        root.pages
            .timeline
            .form
            .set_offset(gpui::point(px(0.0), px(0.0)));
    }
    let focus_title = std::mem::take(&mut page.focus_title);
    let side = (width >= SIDE_NOTES).then_some(width - FORM_WIDTH - SCROLL_BAR_WIDTH - L - M);
    let field_width = (width - SCROLL_BAR_WIDTH - M).min(FORM_WIDTH);
    let book = &root.app.timeline;
    let shape = book.shape();
    let days = shape.days();
    let event = &book.events()[index];
    let title = event.label(days[index]);
    let link = reference(event, days[index]);
    let open_run = event.run.is_some() && event.run == page.open_run;
    let saving = saving_states();
    let now = kit::Status::of(&saving[saving_now(book, id)]);
    let owner = book.of_event(id);
    let copy = kit::MenuItem::new(super::copy_label(event.kind))
        .detail(link.clone())
        .on_click(cx.listener(move |root, _, window, cx| {
            super::copy_link(root, &owner, &link, window, cx);
        }));
    let more = part(id, "more");
    let menu_focus = kit::focus::own_handle(&more, window, cx);
    root.pages.timeline.menu_focus = Some(menu_focus.clone());
    let mut menu = kit::MenuButton::icon(
        part(id, "menu"),
        kit::IconButton::more(more, &title).track(&menu_focus),
    );
    menu = menu.item(copy);
    if crate::timeline::checks::shown(event) && !root.pages.timeline.checks_visible.get() {
        let owner = id.to_owned();
        menu = menu.item(
            kit::MenuItem::new("Jump to encounter checks").on_click(kit::clicked(
                cx,
                move |root| {
                    root.app.timeline_page.reveal_detail =
                        Some((owner.clone(), DetailReveal::Table));
                },
            )),
        );
    }
    let owner = book.of_event(id);
    menu = menu.item(
        kit::MenuItem::new("Delete event")
            .removal()
            .blocked(open_run.then_some("This fight is open. Close it first."))
            .on_click(cx.listener(move |root, _, window, cx| {
                super::list::delete_event(root, &owner, None, window, cx);
            })),
    );
    let session = session_field(root, id, event, cx);
    let kind = crate::timeline::page::header_kind(event);
    let full = if kind.is_empty() {
        title
    } else {
        format!("{kind} · {title}")
    };
    let visible = root.pages.timeline.title_visible.clone();
    let caption = if !visible.get() {
        full.clone()
    } else if event.kind == Kind::Day {
        format!("Day {}", days[index])
    } else {
        event.kind.word().to_owned()
    };
    let close = kit::IconButton::new(part(id, "close"), icons::CLOSE, "Close details")
        .on_click(cx.listener(|root, _, window, cx| super::close_details(root, window, cx)));
    let heading = kit::h_flex()
        .gap(S)
        .min_h(Density::Read.control())
        .child(kit::icon(
            crate::timeline::kind_icon(event.kind),
            Type::Small,
            c.muted,
        ))
        .child(
            div()
                .id(part(id, "heading"))
                .flex_1()
                .min_w_0()
                .with_tooltip(full)
                .child(kit::text::one_line(Type::Heading, c.text, caption)),
        )
        .when(book.event_unsaved(id), |line| {
            line.child(kit::unsaved_mark(part(id, "unsaved")))
        })
        .child(if super::copied(root, id) {
            kit::secondary_text(super::copy_done(event.kind))
        } else {
            kit::status(&now)
        })
        .child(menu)
        .when(!root.app.timeline_page.narrow, |line| line.child(close));
    let mut header = kit::v_flex()
        .gap(XS)
        .w(width - SCROLL_BAR_WIDTH - M)
        .child(heading);
    if let Some(reason) = saving_blocked(book) {
        header = header.child(kit::secondary_text(reason));
    }
    let view = cx.weak_entity();
    let title_field = event_field(book.of_event(id), EventLine::Title(event.title.clone()), cx)
        .focus(focus_title)
        .on_enter(move |window, cx| {
            let _ = view.update(cx, |root, cx| {
                if root.app.timeline_page.narrow {
                    super::close_details(root, window, cx);
                } else {
                    let focus = root.pages.timeline.list.focus_handle(cx, true);
                    window.focus(&focus, cx);
                }
            });
        });
    let title_field = kit::field(
        "Title",
        (event.kind == Kind::Day).then(|| "Optional. Days number themselves.".into()),
        None,
        div()
            .relative()
            .child(title_field)
            .child(super::watch_visibility(visible)),
    );
    let (form, aside, rows) = form(root, id, index, (field_width, side), session, window, cx);
    let measured = root.pages.timeline.form_room.clone();
    let form = div()
        .relative()
        .max_w(FORM_WIDTH)
        .child(title_field)
        .child(form)
        .when(side.is_none(), |form| {
            form.child(kit::on_prepaint(move |bounds, window, _| {
                // Subtract just the flexible lines. This includes the measured heights of
                // wrapped pickers, help, checks, mentions, and the editor's own frame.
                let fixed = bounds.size.height - Type::Prose.line_px() * rows as f32;
                if measured.replace(fixed) != fixed {
                    window.refresh();
                }
            }))
        });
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
    let (header, moving) = if scrolls {
        (None, Some(header))
    } else {
        (Some(header), None)
    };
    let inside = div().children(moving).child(div().pr(M).pt(M).child(form));
    let scroller =
        kit::scroll::scroll_column_with(part(id, "form"), &root.pages.timeline.form, inside);
    let body = kit::flex_row()
        .flex_1()
        .min_h_0()
        .gap(L)
        .child(div().flex_1().min_w_0().h_full().child(scroller))
        .children(aside);
    let column = column.children(header).child(body);
    kit::layer::scroll_room(column.child(column_probe), px(0.)).into_any_element()
}

const OPEN_SESSION: &str = "Open this session";

/// Only a listed session has a link. A missing note keeps its own assignment and placeholder.
fn session_field(
    root: &SplatRoot,
    id: &str,
    event: &crate::timeline::Event,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let own = event.own_session();
    if own.is_none() && root.app.timeline_page.session_choices.is_empty() {
        return kit::field(
            "Session",
            None,
            None,
            kit::secondary_text("No sessions yet"),
        );
    }
    let mut continued = event.sessions().skip(1).flatten().peekable();
    let multiple = continued.peek().is_some();
    let mut session = kit::Picker::new(
        part(id, "session"),
        "Session of this event",
        super::pickers::sessions().excluding(Session::Unassigned),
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
            session = session.chosen(words, Some(Session::Named(target)));
        }
    } else {
        session = session.chosen("No session", None);
    }
    let owner = root.app.timeline.of_event(id);
    let mut field = kit::field(
        if multiple { "Started in" } else { "Session" },
        None,
        None,
        session.on_pick(move |root, pick, _, cx| {
            let session = match pick {
                kit::Pick::Row(session) => session.id(),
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
    field = field.children(source);
    for target in continued {
        if let Some(words) = super::pickers::session_words(root, target) {
            field = field.child(
                kit::Link::new(
                    part(id, &format!("continued-{target}")),
                    format!("Continued in {words}"),
                )
                .wrap()
                .on_click(kit::clicked(cx, move |root| {
                    root.app.timeline_page.open_session = Some(target);
                })),
            );
        } else {
            field = field.child(kit::secondary_text("Continued in a missing session"));
        }
    }
    field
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
    let mut row = kit::v_flex().gap(XS);
    if !assigned {
        row = row.child(kit::help(
            "This rest has no session, so it does not change starting HP.",
        ));
    }
    if assigned || restores {
        row = row.child(
            kit::Checkbox::new(id, "Count for starting HP", restores)
                .name(if restores {
                    "Ignore for starting HP"
                } else {
                    "Count for starting HP"
                })
                .hint("Start everyone at full HP in this session. Sheets stay as they are.")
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
    let input = event_field(owner.clone(), EventLine::Place(value.to_owned()), cx);
    let mut names = Vec::new();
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
        PlaceHelp::Close(choices) => names = choices,
    }
    div().child(input.suggestion_field("Where", names, help.map(IntoElement::into_any_element)))
}

/// The form under the title line, which scrolls.
fn form(
    root: &mut SplatRoot,
    id: &str,
    index: usize,
    (width, side): (gpui::Pixels, Option<gpui::Pixels>),
    session: gpui::Div,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, Option<gpui::Div>, usize) {
    let c = colors();
    let (header, height) = root.pages.timeline.detail_room.get();
    let fixed = if side.is_some() {
        Type::Small.line_px() + XS + S + L
    } else {
        root.pages.timeline.form_room.get().max(px(0.))
    };
    let available = ((height - header - M - fixed) / Type::Prose.line_px())
        .floor()
        .max(3.) as usize;
    let columns = (side.unwrap_or(width) / (Type::Prose.size_px() * 0.5))
        .floor()
        .max(1.) as usize;
    let mut rows = 0;
    for line in root.app.timeline.events()[index]
        .notes
        .lines()
        .take(available)
    {
        rows += line
            .chars()
            .take(columns * available)
            .count()
            .max(1)
            .div_ceil(columns);
        if rows >= available {
            break;
        }
    }
    let rows = rows.clamp(3, available);
    let notes = notes::field(root, id, part(id, "notes"), rows, window, cx);
    let book = &root.app.timeline;
    let event = &book.events()[index];
    let starts = book.shape().starts()[index];
    let hint = root
        .app
        .timeline_page
        .place_help_of(&event.place, root.app.lookup.index().as_deref());
    let where_field = place_field(book.of_event(id), &event.place, hint, cx);
    let mut form = kit::v_flex().w_full().max_w(FORM_WIDTH);
    // Kind.
    let day_start = starts
        .filter(|_| event.kind == Kind::Day)
        .map(|start| SharedString::from(format!("Starts: {}", clock_words(start))));
    let owner = book.of_event(id);
    let from = event.kind;
    let kind = if event.run.is_some() {
        let continued = event.sessions().nth(1).is_some();
        let session = if continued {
            root.app.sessions.timeline_destination()
        } else {
            event.own_session()
        };
        let name = session.and_then(|id| super::pickers::session_words(root, id));
        let destination = name
            .as_deref()
            .map(crate::timeline::page::short_session)
            .unwrap_or(if session.is_some() {
                "Missing session"
            } else {
                "No session"
            });
        kit::field(
            "Linked fight",
            Some(format!("Rest · {destination}").into()),
            None,
            kit::button::flush_line([kit::Button::quiet(part(id, "rest"), "Add long rest")
                .name("Add long rest after fight")
                .density(Density::Read)
                .on_click(kit::clicked(cx, move |root| {
                    let app = &mut root.app;
                    if let Some(id) = app.timeline.rest_after_fight(&owner, session) {
                        app.timeline_page.record_added(id, &mut app.timeline);
                    }
                }))]),
        )
    } else {
        kit::field(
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
        )
    };
    // settle_length keeps a draft only for a journey with checks.
    let length = book.length.words(event);
    let with_checks = crate::timeline::checks::shown(event)
        || root
            .app
            .timeline_page
            .tables
            .as_ref()
            .is_some_and(|sources| crate::timeline::checks::offered(event, &sources.tables));
    if event.kind != Kind::Day {
        let focus_length = matches!(
            root.app.timeline_page.reveal_detail,
            Some((_, DetailReveal::Length))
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
            kind.pb(XS),
            kit::field(
                "How long",
                Some("4 hours, 1 day or half a day".into()),
                None,
                field,
            )
            .pb(XS),
        );
        form = form.child(kit::reveal::revealed(
            controls,
            focus_length.then_some(kit::reveal::Align::Top),
        ));
    } else {
        form = form.child(kind);
    }
    // Starts and Ends; a length the clock cannot count takes Ends' place with its warning.
    if let Some(start) = starts.filter(|_| event.kind != Kind::Day) {
        let mut line = kit::flex_row()
            .flex_wrap()
            .gap(S)
            .pb(L)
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
    } else if event.kind != Kind::Day || (index > 0 && starts == Some(0)) {
        let mut clock = kit::v_flex()
            .gap(XS)
            .pb(L)
            .child(kit::help("The clock skips events before the first day."));
        if event.kind == Kind::Day {
            let owner = id.to_owned();
            clock = clock.child(
                kit::link(part(id, "move-clock"), "Move day 1 before the first event").on_click(
                    cx.listener(move |root, _, _, cx| {
                        apply(root, &owner, DetailAct::Place(Place::Start), cx);
                    }),
                ),
            );
        } else if book.shape().now().is_none() && book.unreadable().is_none() {
            clock = clock.child(
                kit::link(part(id, "start-clock"), "Add day 1 before the first event").on_click(
                    kit::clicked(cx, |root| {
                        let app = &mut root.app;
                        let session = app.sessions.timeline_destination();
                        if let Some(id) = app.timeline.start_clock(session) {
                            app.timeline_page.record_added(id, &mut app.timeline);
                        }
                    }),
                ),
            );
        }
        form = form.child(clock);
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
    // Place after: the event before this one, in a picker of every other event.
    let before = index
        .checked_sub(1)
        .map(|before| book.events()[before].id.clone());
    let mut place = kit::Picker::new(
        part(id, "place-after"),
        "Place this event after",
        super::pickers::place_after(id.to_owned()),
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
    let after = kit::field(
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
    );
    // On short windows, keep the note and the rest ruling
    // together above the controls for arranging the event.
    let mut notes = Some(notes);
    if side.is_none() && window.viewport_size().height <= px(700.) {
        form = form.children(notes.take());
    }
    form = form.child(where_field);
    form = if width < crate::gui::theme::READER_MEASURE {
        form.child(session).child(after)
    } else {
        form.child(pair(session, after))
    };
    if !event.result.is_empty() {
        let open = event.run.is_some() && event.run == root.app.timeline_page.open_run;
        form = form.child(kit::field(
            "From the run",
            None,
            None,
            kit::body_text(crate::timeline::played_fight_summary(event, open)),
        ));
    }
    let aside = if let Some(width) = side {
        Some(div().w(width).flex_none().pt(M).children(notes))
    } else {
        form = form.children(notes);
        None
    };
    // Checks are offered on the form before the DM chooses a table.
    if with_checks {
        form = form.child(checks::render(root, id, index, &length, starts, window, cx));
    } else {
        form = form
            .children(checks::setup_hint(root, id))
            .children(checks::result_message(
                root,
                checks::Host::Timeline,
                id,
                &super::detail_scope(),
                cx,
            ));
    }
    let book = &root.app.timeline;
    let event = &book.events()[index];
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
    let mut extra = kit::v_flex().gap(XS);
    let mut any = false;
    for (label, value) in &event.extra {
        if let (Some(label), Some(value)) = (label.as_str(), value.as_str()) {
            any = true;
            extra = extra.child(kit::text(Type::Body, c.muted, format!("{label}: {value}")));
        }
    }
    if any {
        form = form.child(kit::field("Other fields in Timeline.md", None, None, extra));
    }
    (form.into_any_element(), aside, rows)
}
