//! The open event's form: its title line (the kind, the title, Copy
//! link, the save state and the `⋯` menu with `Roll for encounters` and `Remove`), its Title, then
//! the form that scrolls: Kind, How long (with a journey's encounter checks under it), the rest
//! ruling, Starts and Ends, Where (with the locations it could be), Session, From the run,
//! Notes, the file's other fields, Link text, the notes that mention it, and Place after.
use super::checks;
use crate::gui::theme::{Density, L, M, S, Type, TypeExt, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::timeline::page::{DetailActs, PlaceHelp, saving_blocked, saving_now, saving_states};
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
pub(crate) fn apply(root: &mut SplatRoot, id: &str, acts: DetailActs, cx: &mut Context<SplatRoot>) {
    let sessions = root.app.sessions.links();
    let app = &mut root.app;
    app.timeline_page
        .apply_detail(&mut app.timeline, &mut app.sessions, &sessions, id, acts);
    cx.notify();
}

/// Change the open event `id` with `edit`, as a field's edit (`Book::edit_event`): the book
/// saves after its pause. Place after's list makes only this event's entry again
/// (`follow_event_edit`).
fn edit(root: &mut SplatRoot, id: &str, edit: impl FnOnce(&mut crate::timeline::Event)) {
    let book = &mut root.app.timeline;
    let before = book.revision();
    let Some(kind) = book.position(id).map(|at| book.events()[at].kind) else {
        return;
    };
    if !book.edit_event(id, edit) {
        return;
    }
    root.app
        .timeline_page
        .follow_event_edit(before, kind, &root.app.timeline, id);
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
    page.checks_done.follow(&root.app.timeline);
    page.copied = page
        .copied
        .take()
        .filter(|(_, at)| at.elapsed() < COPIED_FOR);
    let copied = page.copied.as_ref().is_some_and(|(copied, _)| copied == id);
    if std::mem::take(&mut page.reset_detail) || std::mem::take(&mut root.pages.timeline.form_top) {
        root.pages
            .timeline
            .form
            .set_offset(gpui::point(px(0.0), px(0.0)));
    }
    let focus_title = std::mem::take(&mut root.app.timeline_page.focus_title);
    let focus_length = std::mem::take(&mut root.app.timeline_page.focus_length);
    let book = &root.app.timeline;
    let shape = book.shape();
    let days = shape.days();
    let event = &book.events()[index];
    let title = event.label(days[index]);
    let link = reference(event, days[index]);
    let open_run = event.run.is_some() && event.run == root.app.timeline_page.open_run;
    let tables = root
        .app
        .timeline_page
        .tables
        .clone()
        .map(|sources| sources.tables.clone())
        .unwrap_or_default();
    // The title line: the kind before the title, Copy link, the save state, the `⋯` menu.
    let saving = saving_states();
    let now = kit::Status::of(&saving[saving_now(book, id)]);
    let copy = {
        let link = link.clone();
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
    if crate::timeline::checks::offered(event, &tables) {
        let owner = id.to_owned();
        menu = menu.item(
            kit::MenuItem::new("Roll for encounters").on_click(cx.listener(
                move |root, _, _, cx| {
                    let acts = DetailActs {
                        checks: Some(crate::timeline::checks::Act::Start),
                        ..DetailActs::default()
                    };
                    apply(root, &owner, acts, cx);
                },
            )),
        );
    }
    let owner = id.to_owned();
    menu = menu.item(
        kit::MenuItem::new("Remove")
            .blocked(open_run.then_some("This run is open. Close it first."))
            .on_click(cx.listener(move |root, _, _, cx| {
                let acts = DetailActs {
                    removed: true,
                    ..DetailActs::default()
                };
                apply(root, &owner, acts, cx);
            })),
    );
    // The kind before the title: its icon alone for a day or an untitled event.
    let kind_word = crate::timeline::page::header_kind(event);
    let kind_icon = crate::timeline::kind_icon(event.kind);
    // The title line keeps its title, its save state and its menu on one line; Copy link takes
    // a line of its own under them when the column has no room for it there.
    let measure = crate::gui::pages::trackers::measure::width;
    // The title's mark: the one answer its list row reads too (issue #1155).
    let unsaved = book.event_unsaved(id);
    let status_room = saving
        .iter()
        .map(|state| measure(window, Type::Small, state.word))
        .fold(px(0.0), gpui::Pixels::max)
        + crate::gui::theme::ICON_SLOT;
    let need = measure(window, Type::Small, kind_word)
        + crate::gui::theme::ICON_SLOT
        + measure(window, Type::Heading, &title)
        + crate::gui::pages::trackers::measure::button_width(
            window,
            if copied { "Copied" } else { "Copy link" },
            true,
        )
        + status_room
        + if unsaved {
            crate::gui::theme::ICON_SLOT
        } else {
            px(0.0)
        }
        + Density::Read.control()
        + S * 5.0;
    let (copy_inline, copy_below) = if need > width - M {
        (None, Some(copy))
    } else {
        (Some(copy), None)
    };
    let heading = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(S)
        .min_h(Density::Read.control())
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(XS)
                .min_w_0()
                .flex_1()
                .child(kit::icon(kind_icon, Type::Small, c.muted))
                .when(!kind_word.is_empty(), |line| {
                    line.child(kit::text(Type::Small, c.muted, kind_word).flex_none())
                })
                .child(kit::text::one_line(Type::Heading, c.text, title.clone()).min_w_0())
                .when(unsaved, |line| {
                    line.child(kit::unsaved_mark(part(id, "unsaved")))
                }),
        )
        .children(copy_inline)
        .child(div().flex_none().w(status_room).child(kit::status(&now)))
        .child(menu);
    let mut header = div().flex().flex_col().gap(XS).pr(M).child(heading);
    if let Some(copy) = copy_below {
        header = header.child(div().flex().flex_row().child(copy));
    }
    if let Some(reason) = saving_blocked(book) {
        header = header.child(kit::text(Type::Small, c.muted, reason));
    }
    let owner = id.to_owned();
    let title_field = kit::TextField::new(part(id, "title"), event.title.clone())
        .name("Title")
        .focus(focus_title)
        .on_change(cx.listener(move |root, words: &str, _, cx| {
            let words = words.to_owned();
            edit(root, &owner, |event| event.title = words);
            cx.notify();
        }));
    header = header
        .child(kit::rule())
        .child(kit::gap(XS))
        .child(kit::field(
            "Title",
            (event.kind == Kind::Day)
                .then(|| "Optional. Days number themselves, so a name is extra.".into()),
            None,
            title_field,
        ))
        .child(kit::rule());
    let form = form(root, id, index, focus_length, window, cx);
    // Review of #817 (P3): the title line stays above the form only while it leaves the form at
    // least one control row; below that it scrolls with the form, so the form always has room.
    // Its height and the column's are the last frame's.
    let room = root.pages.timeline.detail_room.clone();
    let (header_height, column_height) = room.get();
    let scrolls =
        column_height > px(0.0) && column_height - header_height < Density::Read.control();
    let header = {
        let room = room.clone();
        div().relative().child(header).child(
            gpui::canvas(
                move |bounds, window, _| {
                    let (old, column) = room.get();
                    if old != bounds.size.height {
                        room.set((bounds.size.height, column));
                        window.refresh();
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
    };
    let column_probe = gpui::canvas(
        move |bounds, window, _| {
            let (header, old) = room.get();
            if old != bounds.size.height {
                room.set((header, bounds.size.height));
                window.refresh();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full();
    let column = div().relative().flex().flex_col().size_full();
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

/// The form under the title line, which scrolls.
fn form(
    root: &mut SplatRoot,
    id: &str,
    index: usize,
    focus_length: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let sessions = root.app.sessions.links();
    let book = &root.app.timeline;
    let event = &book.events()[index];
    let starts = book.shape().starts()[index];
    let mut form = div()
        .flex()
        .flex_col()
        .w_full()
        .max_w(crate::gui::theme::FORM_WIDTH);
    // Kind.
    let day_start = starts
        .filter(|_| event.kind == Kind::Day)
        .map(|start| SharedString::from(format!("Starts: {}", clock_words(start))));
    let owner = id.to_owned();
    form = form.child(kit::field(
        "Kind",
        day_start,
        None,
        kit::Dropdown::new(
            part(id, "kind"),
            "Kind of event",
            Kind::ALL.iter().map(|kind| kind.word()),
            Kind::ALL.iter().position(|kind| *kind == event.kind),
        )
        .on_select(cx.listener(move |root, at: &usize, _, cx| {
            if let Some(kind) = Kind::ALL.get(*at).copied() {
                edit(root, &owner, |event| event.kind = kind);
            }
            cx.notify();
        })),
    ));
    // How long, with the checks to follow it or not.
    let length = book.length.words(event);
    if event.kind != Kind::Day {
        let hint = match event.kind {
            Kind::LongRest => "8 hours",
            Kind::ShortRest => "1 hour",
            _ => "",
        };
        let owner = id.to_owned();
        let field = if crate::timeline::checks::shown(event) {
            let (enter, blur) = (owner.clone(), owner.clone());
            kit::TextField::new(part(id, "length"), length.clone())
                .placeholder(hint)
                .name("How long")
                .focus(focus_length)
                .on_change(cx.listener(move |root, words: &str, _, cx| {
                    let book = &mut root.app.timeline;
                    if let Some(event) = book.events().iter().find(|e| e.id == owner).cloned() {
                        book.length.type_words(&event, words);
                    }
                    cx.notify();
                }))
                .on_enter(crate::gui::pages::trackers::act(cx, move |root| {
                    crate::timeline::checks::commit_length(&mut root.app.timeline, &enter);
                }))
                .on_blur(crate::gui::pages::trackers::act(cx, move |root| {
                    crate::timeline::checks::commit_length(&mut root.app.timeline, &blur);
                }))
        } else {
            // With no checks to follow it, the event changes as the DM types.
            kit::TextField::new(part(id, "length"), event.duration.clone())
                .placeholder(hint)
                .name("How long")
                .focus(focus_length)
                .on_change(cx.listener(move |root, words: &str, _, cx| {
                    let words = words.to_owned();
                    edit(root, &owner, |event| event.duration = words);
                    cx.notify();
                }))
        };
        form = form.child(kit::field(
            "How long",
            Some(crate::timeline::LENGTH_HELP.into()),
            None,
            field,
        ));
    }
    // The rest ruling: the status now in force and the action that changes it.
    if event.kind == Kind::LongRest {
        let status = kit::Status::of(&crate::timeline::page::long_rest_status(event.restores));
        let restores = event.restores;
        let owner = id.to_owned();
        form = form.child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(L)
                .pb(S)
                .child(kit::status(&status))
                .child(
                    kit::Button::quiet(
                        part(id, "ruling"),
                        if restores {
                            "Mark not at full"
                        } else {
                            "Mark everyone at full"
                        },
                    )
                    .density(Density::Read)
                    .on_click(cx.listener(move |root, _, _, cx| {
                        let acts = DetailActs {
                            ruling: Some(crate::timeline::page::RestRulingAction::Set(!restores)),
                            ..DetailActs::default()
                        };
                        apply(root, &owner, acts, cx);
                    })),
                ),
        );
    }
    // Starts and Ends; a length the clock cannot count takes Ends' place with its warning.
    if let Some(start) = starts.filter(|_| event.kind != Kind::Day) {
        let mut line = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(S)
            .pb(M)
            .child(kit::text(
                Type::Small,
                c.muted,
                format!("Starts: {}", clock_words(start)),
            ));
        line = match event.time_warning() {
            Some(warning) => line.child(
                div()
                    .id(part(id, "time-warning"))
                    .child(kit::text(Type::Small, c.result.warning, warning))
                    .tooltip(kit::tooltip::tip(crate::timeline::TIME_REPAIR.into())),
            ),
            None => line.child(kit::text(
                Type::Small,
                c.muted,
                format!(
                    "Ends: {}",
                    clock_words(start.saturating_add(event.minutes()))
                ),
            )),
        };
        form = form.child(line);
    }
    // A journey's encounter checks, under its own How long.
    if crate::timeline::checks::shown(event) {
        form = form.child(checks::render(root, id, index, &length, starts, window, cx));
    }
    let book = &root.app.timeline;
    let event = &book.events()[index];
    // Where, and the locations it could be.
    let owner = id.to_owned();
    form = form.child(
        kit::field(
            "Where",
            None,
            None,
            kit::TextField::new(part(id, "place"), event.place.clone())
                .name("Where")
                .on_change(cx.listener(move |root, words: &str, _, cx| {
                    let words = words.to_owned();
                    edit(root, &owner, |event| event.place = words);
                    cx.notify();
                })),
        )
        .pb(px(0.0)),
    );
    let mut help = div().flex().flex_row().flex_wrap().gap(S).pb(L);
    match root.app.timeline_page.place_help_of(&event.place) {
        PlaceHelp::None => {}
        PlaceHelp::Exact(place, name) => {
            help = help.child(
                kit::Link::object(
                    part(id, "read-place"),
                    format!("Read {name}"),
                    kit::markdown::link_index_of(cx).and_then(|index| index.destination_of(place)),
                )
                .on_click(cx.listener(move |root, _, _, cx| {
                    root.app.timeline_page.open_place = Some(place);
                    cx.notify();
                })),
            );
        }
        PlaceHelp::Close(names) => {
            for (at, name) in names.into_iter().enumerate() {
                let owner = id.to_owned();
                help = help.child(
                    kit::Link::new(part(id, &format!("place-{at}")), name.clone()).on_click(
                        cx.listener(move |root, _, _, cx| {
                            let name = name.clone();
                            edit(root, &owner, |event| event.place = name);
                            cx.notify();
                        }),
                    ),
                );
            }
        }
    }
    form = form.child(help);
    // Session, and a way to its page while its note is there.
    let own = event.own_session();
    let own_words = own.map(|session| super::pickers::session_words(root, session));
    let mut session = kit::Picker::new(
        part(id, "session"),
        "Session of this event",
        super::pickers::Sessions,
        cx,
    )
    .search_name("Find a session")
    .clear("No session")
    .placeholder("Not in the session list");
    session = match (own, own_words.clone()) {
        (None, _) => session.chosen("No session", None),
        (Some(own), Some(Some(words))) => session.chosen(words, Some(own)),
        (Some(_), _) => session,
    };
    let owner = id.to_owned();
    form = form.child(
        kit::field(
            "Session",
            None,
            None,
            session.on_pick(move |root, pick, _, cx| {
                let session = match pick {
                    kit::Pick::Row(session) => Some(session),
                    kit::Pick::Clear | kit::Pick::Create(_) => None,
                };
                edit(root, &owner, |event| event.set_own_session(session));
                cx.notify();
                kit::Answer::Took
            }),
        )
        .pb(XS),
    );
    if let Some(session) = own.filter(|_| matches!(own_words, Some(Some(_)))) {
        form = form.child(
            kit::Link::new(part(id, "open-session"), "Open this session").on_click(cx.listener(
                move |root, _, _, cx| {
                    root.app.timeline_page.open_session = Some(session);
                    cx.notify();
                },
            )),
        );
    }
    form = form.child(kit::gap(L));
    if !event.result.is_empty() {
        let open = event.run.is_some() && event.run == root.app.timeline_page.open_run;
        form = form.child(kit::field(
            "From the run",
            None,
            None,
            kit::text(
                Type::Body,
                c.text,
                crate::timeline::played_fight_summary(event, open),
            ),
        ));
    }
    let owner = id.to_owned();
    form = form.child(kit::field(
        "Notes",
        None,
        None,
        kit::TextEditor::new(part(id, "notes"), event.notes.clone())
            .name("Notes on this event")
            .rows(3)
            .on_change(cx.listener(move |root, words: &str, _, cx| {
                let words = words.to_owned();
                edit(root, &owner, |event| event.notes = words);
                cx.notify();
            })),
    ));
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
    let mentions: Vec<_> = sessions
        .iter()
        .filter(|session| session.mentions.iter().any(|m| m == id))
        .collect();
    if !mentions.is_empty() {
        let mut links = div().flex().flex_col().items_start();
        for session in mentions {
            let target = session.id;
            links = links.child(
                kit::Link::new(
                    part(id, &format!("mention-{target}")),
                    session.label.clone(),
                )
                .on_click(cx.listener(move |root, _, _, cx| {
                    root.app.timeline_page.open_session = Some(target);
                    cx.notify();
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
            let acts = DetailActs {
                placed: Some(place),
                ..DetailActs::default()
            };
            apply(root, &owner, acts, cx);
            kit::Answer::Took
        }),
    ));
    form.into_any_element()
}
