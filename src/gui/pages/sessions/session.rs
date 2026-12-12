//! The session pane (`Sessions::session_pane`): the title line with the note's state, Details and
//! the record control; the record line; Last time; the tabs; and the shown tab's body: the plan
//! and the note side by side, the plan, the note, the recordings, or a conflict's choice. The
//! page's own results and notices sit in the pane's footer (`session_messages`).
use super::planner::Pane;
use super::{
    PLAN_BESIDE_NOTE_FROM, PLAN_MAX_WIDTH, PLAN_WIDTH, TWO_COLUMNS_FROM, footer, with_plan,
};
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::sessions::page::gpui_facade::{LastTimeView, RecordControl, RecordLine};
use gpui::{
    AnyElement, Context, IntoElement, ParentElement, Pixels, Styled, Window, div, prelude::*, px,
};
use std::rc::Rc;
use theme::{Density, L, LIST_MEASURE, READER_MEASURE, S, Type, XS, colors};

/// What the pane shows, worked out before anything draws.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Shown {
    Plan,
    Note,
    Recordings,
}

/// The session pane's footer press: the page's `gv_session_press`.
pub(super) fn on_session_press() -> footer::OnPress {
    Rc::new(|root, press, _, _| {
        with_plan(root, |sessions, _, book, plan| {
            sessions.gv_session_press(press, book, plan);
        });
    })
}

pub(super) fn render(
    root: &mut SplatRoot,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let Some(note) = root
        .app
        .sessions
        .gv_selected()
        .and_then(|id| root.app.sessions.gv_note_of(id))
        .cloned()
    else {
        return gone(root, window, cx);
    };
    let index = root.app.lookup.index();
    let conflict = root.app.sessions.gv_conflict();
    let editing_group_here = with_plan(root, |sessions, _, _, plan| {
        sessions.gv_editing_group_here(plan)
    })
    .unwrap_or(false);
    let beside_from = if editing_group_here {
        LIST_MEASURE + L + READER_MEASURE
    } else {
        PLAN_BESIDE_NOTE_FROM
    };
    let expanded = matches!(root.pages.sessions.planner.pane, Pane::Outline);
    let beside = width >= beside_from || (expanded && width >= super::LIST_WIDTH + L + PLAN_WIDTH);
    let tab = match root.app.sessions.gv_tab() {
        0 => Shown::Plan,
        1 => Shown::Note,
        _ => Shown::Recordings,
    };
    let shown = if beside && tab == Shown::Note {
        Shown::Plan
    } else {
        tab
    };
    // The session's content edge: the title line and the tabs end where the note does. Beside the
    // plan, at the note column's right edge (inside its splitter gutter); the note alone (its tab,
    // a conflict), at the note frame's. The plan alone and the recordings keep the whole pane.
    let plan_width = if expanded {
        (width * 0.28).clamp(super::LIST_WIDTH, PLAN_WIDTH)
    } else if editing_group_here {
        LIST_MEASURE
    } else {
        (width * 0.4).clamp(PLAN_WIDTH, PLAN_MAX_WIDTH)
    };
    let note_room = (width - plan_width - L).max(px(0.0));
    let edge = if conflict || shown == Shown::Note {
        super::note::frame_width(cx)
    } else if shown == Shown::Plan && beside {
        plan_width + L + super::note::column().width(note_room, cx) - super::note::splitter_gutter()
    } else {
        width
    }
    .min(width);
    let title_on_own_line = edge < TWO_COLUMNS_FROM;
    let c = colors();

    // The title line: the title and its date, then the note's state, Details and the record
    // control at the right.
    let settings_blocked;
    let record = {
        let control = root.app.sessions.gv_record_control(&root.app.processing);
        settings_blocked = match &control {
            RecordControl::Record { blocked } => blocked.clone(),
            _ => None,
        };
        record_control(control, cx)
    };
    let title_details = (!title_on_own_line || conflict).then(|| details(root, cx));
    let title = kit::flex_row()
        .flex_wrap()
        .items_baseline()
        .gap_x(S)
        .flex_1()
        .min_w_0()
        // The title wraps inside its box, so it never runs under the note's state beside it.
        .child(kit::text(Type::Title, c.text, note.label()).max_w_full())
        .child(kit::secondary_text(note.date.clone()));
    let title_line = kit::h_flex()
        .min_h(Density::Scan.control())
        .gap(L)
        .child(title)
        .children(title_details)
        .children(record);
    let blocked_line = settings_blocked.map(|reason| {
        div()
            .flex()
            .justify_end()
            .pb(L)
            .child(kit::secondary_text(reason))
    });
    let record_line = record_line(root, cx);
    let last = with_plan(root, |sessions, _, book, plan| {
        sessions.gv_last_time(book, plan)
    })
    .flatten();
    let carry = matches!(
        last.as_ref().and_then(|last| last.carry.as_ref()),
        Some(Ok((1.., _)))
    );
    let last_time = last.and_then(|last| last_time(root, last, edge, window, cx));

    let previous = match root.pages.sessions.planner.pane {
        Pane::Previous(owner)
            if owner == note.id
                && shown != Shown::Recordings
                && !conflict
                && last_time.is_some() =>
        {
            root.app.sessions.gv_previous_body()
        }
        _ => None,
    };
    // The tabs, the Read toggle and (narrow) Details.
    let count = root.app.sessions.gv_recording_count();
    let recordings = if count == 0 {
        "Recordings".to_owned()
    } else {
        format!("Recordings {count}")
    };
    let notes_tab = if previous.is_some() {
        "Notes and last time"
    } else if !beside {
        "Note"
    } else if expanded {
        "Outline and notes"
    } else {
        "Plan and notes"
    };
    let (options, chosen) = if beside {
        (
            vec![notes_tab.to_owned(), recordings],
            usize::from(shown == Shown::Recordings),
        )
    } else {
        (
            vec!["Plan".to_owned(), notes_tab.to_owned(), recordings],
            match shown {
                Shown::Plan => 0,
                Shown::Note => 1,
                Shown::Recordings => 2,
            },
        )
    };
    let tabs = kit::Segmented::new("session-tabs", options, chosen).on_select(kit::on_edit(
        cx,
        move |root, at: &usize| {
            let tab = match (beside, *at) {
                (true, 0) | (false, 0) => 0,
                (false, 1) => 1,
                _ => 2,
            };
            if tab == 0 && matches!(root.pages.sessions.planner.pane, Pane::Previous(_)) {
                root.pages.sessions.planner.pane = Pane::Plan;
            }
            root.app.sessions.gv_set_tab(tab);
        },
    ));
    let tabs = if title_on_own_line {
        tabs.small()
    } else {
        tabs
    };
    let spare = width - edge - super::note::splitter_gutter() - L;
    let right_plan = expanded
        && spare
            >= if editing_group_here {
                LIST_MEASURE
            } else {
                PLAN_WIDTH
            };
    // An expanded outline can displace the plan. Only omit it from Read when
    // the same plan is actually visible in another column.
    let plan_visible =
        shown == Shown::Plan && beside && previous.is_none() && (!expanded || right_plan);
    let offers_read = (shown == Shown::Note || (shown == Shown::Plan && beside))
        && with_plan(root, |sessions, _, _, plan| {
            sessions.gv_offers_read(plan, index.as_deref(), plan_visible)
        })
        .unwrap_or(false);
    let mut read = offers_read.then(|| {
        let (word, icon) = if root.app.sessions.gv_reading_note() {
            ("Write", icons::EDIT)
        } else {
            ("Read", icons::DOCUMENT)
        };
        kit::Button::quiet("session-read-toggle", word)
            .icon(icon)
            .density(Density::Read)
            .on_click(cx.listener(|root, _, _, cx| {
                super::note::toggle_reading(root, cx);
                cx.notify();
            }))
    });
    root.pages.sessions.note.read_toggle = offers_read.then_some(plan_visible);
    let draft_read = if previous.is_some() {
        read.take()
    } else {
        None
    };
    let narrow_details = title_on_own_line.then(|| details(root, cx));
    let tab_row = (!conflict).then(|| {
        kit::wrapping_row()
            .gap(S)
            .child(div().flex_1().child(tabs))
            .child(
                kit::IconButton::new("planner-toggle", icons::SESSION_LIST, "Scene outline")
                    .toggled(expanded)
                    .on_click(kit::clicked(cx, move |root| {
                        root.pages.sessions.planner.pane =
                            if expanded { Pane::Plan } else { Pane::Outline };
                        root.app.sessions.gv_set_tab(if expanded { 0 } else { 1 });
                    })),
            )
            .children(read)
            .children(narrow_details)
    });

    // The body, and the footer that holds the page's messages.
    let plan_footer = shown == Shown::Plan && !beside && !conflict && previous.is_none();
    let body = if conflict {
        super::note::conflict(root, window, cx)
    } else if let Some((title, text)) = previous {
        let header = |label: String| {
            kit::h_flex().gap(S).child(
                kit::text::one_line(Type::Strong, c.text, label)
                    .flex_1()
                    .min_w_0(),
            )
        };
        let previous_header = header(title)
            .child(kit::secondary_text("Read only").flex_none())
            .child(
                kit::IconButton::new("last-close", icons::CLOSE, "Close previous session")
                    .on_click(kit::clicked(cx, |root| {
                        root.pages.sessions.planner.pane = Pane::Plan;
                    })),
            );
        let draft_header = header(note.label()).children(draft_read);
        let previous = kit::scroll::scroll_column(
            "last-time-reader",
            kit::markdown::Markdown::new("last-time-text", text).on_note(kit::on_edit(
                cx,
                |root, to: &crate::lookup::card::Destination| {
                    root.app.sessions.gv_open_destination(to)
                },
            )),
        );
        let pair = if width >= TWO_COLUMNS_FROM {
            kit::flex_row()
        } else {
            kit::v_flex()
        };
        let pane = |header, content: AnyElement| {
            kit::v_flex()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .child(header)
                .child(div().flex_1().min_h_0().child(content))
        };
        pair.size_full()
            .gap(L)
            .child(pane(
                draft_header,
                super::note::render(root, plan_visible, window, cx),
            ))
            .child(pane(previous_header, previous.into_any_element()))
            .into_any_element()
    } else {
        match shown {
            Shown::Plan if beside => {
                // Wherever the plan fits, it has one focus owner and one set of controls.
                let plan_column =
                    |root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>| {
                        let focus = super::note::plan_focus(root, cx);
                        div()
                            .size_full()
                            .track_focus(&focus)
                            .child(super::plan::render(root, false, carry, window, cx))
                    };
                let left = if expanded {
                    super::planner::outline(root, cx)
                } else {
                    let outline = (window.viewport_size().height >= px(960.)
                        && !editing_group_here)
                        .then(|| {
                            div()
                                .h(window.viewport_size().height * 0.24)
                                .pb(S)
                                .child(super::planner::outline(root, cx))
                        });
                    kit::v_flex()
                        .size_full()
                        .children(outline)
                        .child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .child(plan_column(root, window, cx)),
                        )
                        .into_any_element()
                };
                let note = super::note::render(root, plan_visible, window, cx);
                let right = right_plan.then(|| {
                    div()
                        .pl(L)
                        .h_full()
                        .w(spare.min(PLAN_MAX_WIDTH) + L)
                        .child(plan_column(root, window, cx))
                });
                // The plan has its own width; the DM drags the note's edge into the room beside
                // it.
                kit::flex_row()
                    .size_full()
                    .child(div().w(plan_width).flex_none().h_full().child(left))
                    .child(div().w(L).flex_none())
                    .child(
                        super::note::column().render(
                            note_room,
                            div()
                                .size_full()
                                .pr(super::note::splitter_gutter())
                                .child(note),
                            window,
                            cx,
                        ),
                    )
                    .children(right)
                    .into_any_element()
            }
            Shown::Plan => {
                let plan_focus = super::note::plan_focus(root, cx);
                div()
                    .size_full()
                    .track_focus(&plan_focus)
                    .child(super::plan::render(root, true, carry, window, cx))
                    .into_any_element()
            }
            Shown::Note if expanded => kit::v_flex()
                .size_full()
                .child(
                    div()
                        .h(window.viewport_size().height * 0.23)
                        .child(super::planner::outline(root, cx)),
                )
                .child(div().flex_1().min_h_0().child(super::note::render(
                    root,
                    plan_visible,
                    window,
                    cx,
                )))
                .into_any_element(),
            Shown::Note => super::note::render(root, plan_visible, window, cx),
            Shown::Recordings => super::recordings::render(root, window, cx),
        }
    };

    let footer_lines = if plan_footer {
        Vec::new()
    } else {
        with_plan(root, |sessions, settings, book, plan| {
            sessions.gv_session_footer(settings, book, plan)
        })
        .unwrap_or_default()
    };
    let scope = kit::UndoScope::new("session");
    let footer = footer::lines(
        "session-footer",
        &scope,
        footer_lines,
        on_session_press(),
        cx,
    );
    // The surface's key context is the Undo scope's; the tabs' scope is the column inside it.
    let page = kit::tabs::scope(kit::v_flex(), "session-tabs")
        .size_full()
        .min_h_0()
        .child(
            kit::v_flex()
                .w(edge)
                .child(title_line)
                .children(blocked_line)
                .children(record_line)
                .children(last_time)
                .children(tab_row),
        )
        .child(kit::gap(XS))
        // Rows of recordings end where their content does, and the footer follows them `S`
        // below (pinned only when the rows fill the pane); the plan and note fill the pane.
        .child(if shown == Shown::Recordings && !conflict {
            div().flex_shrink(1.0).min_h_0().child(body)
        } else {
            div().flex_1().min_h_0().child(body)
        })
        .children(footer::section(footer));
    scope.column().size_full().child(page).into_any_element()
}

/// `Details`, with the note's outline (its word count and headings) and its state before it.
fn details(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let status = root
        .app
        .sessions
        .gv_note_status()
        .map(|status| kit::target(kit::status(&kit::Status::of(&status)), "Note state"));
    // The note's outline: how many words it shows (read once per revision of its words), and
    // its headings, a choice putting the caret on one in Write. One icon wide, so the tab row
    // keeps its room.
    let editor = super::note::page_editor(root).filter(|_| !root.app.sessions.gv_reading_note());
    let menu =
        root.app
            .sessions
            .gv_note_outline()
            .zip(editor)
            .map(|((headings, words), editor)| {
                let noun = if words == 1 { "word" } else { "words" };
                let menu = kit::MenuButton::icon(
                    "session-outline",
                    kit::IconButton::new("session-outline-button", icons::OUTLINE, "Headings")
                        .hint("Headings and word count"),
                )
                .heading(format!(
                    "{} {noun}",
                    crate::design::components::grouped_number(words)
                ));
                // The headings' items are made only while the menu is open.
                menu.items_when_open(move || {
                    let order = super::planner::HeadingOrder::new(&headings);
                    headings
                        .iter()
                        .enumerate()
                        .map(|(at, heading)| {
                            let (editor, start) = (editor.clone(), heading.text.start);
                            kit::MenuItem::keyed(format!("heading-{at}"), order.label(at, heading))
                                .on_click(move |_, window, cx| {
                                    editor.set_caret(start, window, cx);
                                    editor.focus(window, cx);
                                })
                        })
                        .collect()
                })
            });
    kit::h_flex()
        .gap(S)
        .children(menu)
        .children(status)
        .child(
            kit::Button::quiet("session-details", "Details")
                .name("Edit session details")
                .on_click(kit::clicked(cx, |root| {
                    root.app.sessions.gv_edit_details();
                })),
        )
        .into_any_element()
}

/// The record control: `Record` or `Stop recording`.
pub(super) fn record_control(
    control: RecordControl,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    match control {
        RecordControl::None => None,
        RecordControl::Stop { name } => Some(
            kit::Button::secondary("session-stop-recording", "Stop recording")
                .icon(icons::STOP_RECORDING)
                .name(name.clone())
                .hint(name)
                .on_click(kit::clicked(cx, |root| {
                    let ctx = root.ctx.clone();
                    root.app.sessions.gv_stop_recording(&ctx);
                }))
                .into_any_element(),
        ),
        RecordControl::Record { blocked } => Some(
            kit::Button::secondary("session-record", "Record")
                .icon(icons::RECORD)
                .name("Record this session")
                .blocked(blocked)
                .on_click(kit::clicked(cx, |root| {
                    root.app.sessions.gv_ask_to_record();
                }))
                .into_any_element(),
        ),
    }
}

/// The live recording's state, or the step before it.
pub(super) fn record_line(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    match root.app.sessions.gv_record_line() {
        RecordLine::None => None,
        RecordLine::Live {
            status,
            words,
            detail,
            silent,
        } => {
            let check = silent.then(|| {
                kit::Button::quiet("session-check-input", "Check the input in Settings")
                    .density(Density::Read)
                    .on_click(kit::clicked(cx, |root| {
                        root.app.sessions.wants_processing_settings = true;
                    }))
            });
            Some(
                kit::wrapping_row()
                    .gap(S)
                    .min_h(Density::Read.control() + XS)
                    .child(
                        kit::h_flex()
                            .gap(XS)
                            .child(kit::icon(
                                status.icon,
                                Type::Strong,
                                theme::color(status.icon_color()),
                            ))
                            .child(kit::text(
                                Type::Strong,
                                theme::color(status.word_color()),
                                words,
                            )),
                    )
                    .child(kit::secondary_text(detail))
                    .children(check)
                    .into_any_element(),
            )
        }
        RecordLine::Confirm {
            words,
            tone,
            play_this_one,
            start_primary,
        } => {
            let mut message = kit::Message::new(tone, words);
            if play_this_one {
                message = message.action(
                    kit::Button::secondary("record-play-this-one", "Play this one")
                        .density(Density::Read)
                        .on_click(kit::clicked(cx, |root| {
                            root.app.sessions.gv_play_this_one();
                        })),
                );
            }
            let start = kit::Button::primary_when(start_primary, "record-start", "Start recording");
            message = message
                .action(
                    start
                        .density(Density::Read)
                        .on_click(kit::clicked(cx, |root| {
                            let app = &mut root.app;
                            app.sessions.gv_start_recording(&app.processing);
                        })),
                )
                .action(
                    kit::Button::secondary("record-not-now", "Not now")
                        .density(Density::Read)
                        .on_click(kit::clicked(cx, |root| {
                            root.app.sessions.gv_not_now();
                        })),
                );
            Some(div().pb(S).child(message).into_any_element())
        }
    }
}

/// `Last time: <link> — <first line>`, and `Carry over` while this session is prepared.
fn last_time(
    root: &mut SplatRoot,
    last: LastTimeView,
    width: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let c = colors();
    let id = last.id;
    let owner = root.app.sessions.gv_selected()?;
    let opened = matches!(root.pages.sessions.planner.pane, Pane::Previous(id) if id == owner);
    let beside = kit::IconButton::new(
        "last-beside",
        icons::LIBRARY,
        "Read last time beside this note",
    )
    .toggled(opened)
    .on_click(kit::clicked(cx, move |root| {
        root.pages.sessions.planner.pane = if opened {
            Pane::Plan
        } else {
            Pane::Previous(owner)
        };
        if !opened {
            root.app.sessions.gv_set_tab(1);
        }
    }));
    let link = kit::Link::new("last-time-link", last.label.clone())
        .cut()
        .hint(last.full)
        .on_click(kit::clicked(cx, move |root| {
            root.app.sessions.gv_open_session(id);
        }));
    let carry = last.carry.map(|carry| {
        let button = |label: String| {
            kit::Button::quiet("carry-over", label)
                .name("Carry over")
                .density(Density::Read)
        };
        let button = match carry {
            Ok((0, hover)) => button("Carry over".into()).hint(hover),
            Ok((count, hover)) => button(format!("Carry over {count}")).hint(hover),
            Err(reason) => button("Carry over".into()).blocked(Some(reason)),
        };
        button.on_click(cx.listener(move |root, _, _, cx| {
            with_plan(root, |sessions, _, book, plan| {
                sessions.gv_carry_over(id, plan, book);
            });
            cx.notify();
        }))
    });
    // Reserve the actions first. Lose the preview before shortening the linked title.
    let fixed = Density::Read.control()
        + XS * 2.0
        + kit::measure::width(window, Type::Small, "Last time:")
        + carry
            .as_ref()
            .map_or(px(0.), |button| L + button.width(window));
    let room = width - fixed - kit::measure::width(window, Type::Body, &last.label) - XS;
    let preview = (!last.preview.is_empty() && room >= Density::Read.control()).then(|| {
        kit::text::one_line(Type::Small, c.muted, format!("— {}", last.preview))
            .max_w(READER_MEASURE.min(room))
            .flex_shrink_1()
            .min_w_0()
            .overflow_hidden()
    });
    Some(
        kit::h_flex()
            .gap(XS)
            .min_w_0()
            .child(beside)
            .child(kit::secondary_text("Last time:").flex_none())
            .child(link)
            .children(preview)
            .children(carry.map(|carry| div().flex_none().pl(L - XS).child(carry)))
            .into_any_element(),
    )
}

/// The open note's file went from the folder while its words are still here: the same header
/// as a note (the file's name and the draft's state), the record line, and the editor with the
/// draft's choices in its footer.
fn gone(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) -> AnyElement {
    let c = colors();
    let control = root.app.sessions.gv_record_control(&root.app.processing);
    let record = record_control(control, cx);
    let name = root.app.sessions.gv_draft_name();
    let status = root
        .app
        .sessions
        .gv_note_status()
        .map(|status| kit::status(&kit::Status::of(&status)));
    let title = kit::h_flex()
        .gap(L)
        .flex_1()
        .children(name.map(|name| kit::text(Type::Title, c.text, name)))
        .children(status);
    let record_line = record_line(root, cx);
    let has_draft = root.app.sessions.gv_has_draft();
    let editor = has_draft.then(|| super::note::render(root, false, window, cx));
    let lines = if has_draft {
        root.app.sessions.gv_draft_footer(false)
    } else {
        Vec::new()
    };
    let scope = kit::UndoScope::new("session-gone");
    let footer = footer::lines(
        "session-gone-footer",
        &scope,
        lines,
        Rc::new(|root, press, _, _| root.app.sessions.gv_draft_press(press, false)),
        cx,
    );
    scope
        .column()
        .size_full()
        .child(
            kit::h_flex()
                .min_h(Density::Scan.control())
                .child(title)
                .children(record),
        )
        .children(record_line)
        .child(div().flex_1().min_h_0().children(editor))
        .children(footer::section(footer))
        .into_any_element()
}
