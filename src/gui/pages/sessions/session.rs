//! The notebook. One reference can sit to the left of the draft. Lookup belongs
//! to the window on the right. The Plan and Recordings tabs are explicit choices.
use super::planner::Pane;
use super::{
    PLAN_BESIDE_NOTE_FROM, PLAN_MAX_WIDTH, PLAN_WIDTH, TWO_COLUMNS_FROM, footer, with_plan,
};
use super::{SessionKey, comparison};
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::sessions::page::gpui_facade::{LastTimeView, RecordControl, RecordLine};
use gpui::{
    AnyElement, Context, IntoElement, ParentElement, Pixels, Styled, Window, div, prelude::*, px,
};
use std::rc::Rc;
use theme::{Density, L, LIST_MEASURE, READER_MEASURE, S, Type, XS, colors};

/// Keep lines of the previous note easy to scan even on a full 4K screen.
const COMPARISON_DEFAULT_MAX: Pixels = px(640.);
const COMPARISON_COLUMN: &str = "session_comparison";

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

/// The comparison, leading margin and room for the draft. The margin yields to
/// both columns and stays fixed as the reader is dragged.
fn comparison_columns(
    full: Pixels,
    limit: Pixels,
    centre: Pixels,
    draft: Pixels,
    cx: &gpui::App,
) -> (Option<kit::EdgeColumn>, Pixels, Pixels) {
    let target = (full / 3.)
        .round()
        .clamp(READER_MEASURE, COMPARISON_DEFAULT_MAX);
    let preferred = (limit - draft - L).clamp(theme::PANEL_MIN_WIDTH, target);
    let reader = kit::EdgeColumn::new(
        COMPARISON_COLUMN,
        kit::edge::Side::Left,
        preferred,
        theme::PANEL_MIN_WIDTH..=theme::PANEL_DRAG_MAX_WIDTH,
    )
    .page_keeps(theme::PANEL_MIN_WIDTH + L)
    .name("comparison");
    let pad = (centre - preferred - L)
        .min(limit - theme::PANEL_DRAG_MAX_WIDTH - L - draft)
        .max(px(0.))
        .round();
    // A draft drag can shrink an automatic reader and use the margin.
    let room = if kit::edge::column_width(COMPARISON_COLUMN, cx).is_some() {
        limit - reader.width(limit - pad, cx) - L
    } else {
        limit - theme::PANEL_MIN_WIDTH - L
    };
    (Some(reader), pad, room)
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
    let conflict = root.app.sessions.gv_conflict();
    let editing_group_here = root
        .app
        .sessions
        .gv_editing_group_here(root.app.encounters.group_open_in_plan());
    let beside_from = if editing_group_here {
        LIST_MEASURE + L + READER_MEASURE
    } else {
        PLAN_BESIDE_NOTE_FROM
    };
    let pane = root.pages.sessions.planner.pane;
    let shown = match root.app.sessions.gv_tab() {
        0 => Shown::Plan,
        1 => Shown::Note,
        _ => Shown::Recordings,
    };
    let beside = width >= beside_from;
    let plan_visible = shown == Shown::Plan && beside && !conflict;
    let notebook = shown == Shown::Note && !conflict;
    let expanded = notebook && pane == Pane::Outline;
    let lookup = root.side_width(window, cx);
    let full = width + lookup.unwrap_or_default();
    let gutter = super::note::splitter_gutter();
    let natural = super::note::natural_frame_width();
    let minimum = natural + theme::PANEL_MIN_WIDTH + L;
    // With Lookup closed, keep its actual footprint free where all three fit.
    // The draft's left edge then stays put when a link opens Lookup.
    let with_lookup = full - root.lookup_width(window, cx);
    let triple = with_lookup >= minimum;
    let limit = if triple {
        with_lookup.min(width)
    } else {
        width
    };
    let available = comparison::available(root);
    let previous = notebook
        && available
        && match pane {
            Pane::Auto => {
                !root.app.sessions.list_open
                    && (triple
                        || (lookup.is_none()
                            && width >= natural * 2.0 + theme::PANEL_MIN_WIDTH / 2.0))
            }
            Pane::Previous => true,
            _ => false,
        };
    let stacked = previous && width < minimum;
    let pair = previous && !stacked;
    let outline_beside = expanded && width >= super::LIST_WIDTH + L + PLAN_WIDTH;
    let column = super::note::column();
    let left = if plan_visible {
        if editing_group_here {
            LIST_MEASURE
        } else {
            (width * 0.4).clamp(PLAN_WIDTH, PLAN_MAX_WIDTH)
        }
    } else if outline_beside {
        (width * 0.28).clamp(super::LIST_WIDTH, PLAN_WIDTH)
    } else {
        px(0.)
    };
    let offset = if left > px(0.) { left + L } else { px(0.) };
    let centre = (if triple { full } else { width } - natural) / 2.;
    let (reader, pad, room) = if pair {
        comparison_columns(full, limit, centre, column.width(limit, cx), cx)
    } else if notebook && !expanded {
        let pad = centre
            .min(limit - column.width(limit, cx))
            .max(px(0.))
            .round();
        (None, pad, width - pad)
    } else {
        (None, px(0.), width - offset)
    };
    let frame = column.width(room, cx);
    let edge = if notebook || plan_visible {
        offset + frame - gutter
    } else {
        width
    };
    let title_on_own_line = edge < TWO_COLUMNS_FROM;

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
    let title_details = (!title_on_own_line || conflict).then(|| details(root, window, cx));
    let title = if root.app.sessions.gv_locked() {
        kit::text(Type::Title, colors().text, note.label())
            .max_w_full()
            .into_any_element()
    } else {
        kit::Picker::new(
            "draft-session",
            "Draft session",
            comparison::choices(root, None),
            cx,
        )
        .chosen(note.label(), Some(note.id))
        .search_name("Find a draft")
        .on_pick(|root, pick, _, cx| {
            if let kit::Pick::Row(id) = pick
                && !root.app.sessions.gv_locked()
                && root.app.sessions.gv_note_of(id).is_some()
            {
                root.app.sessions.gv_choose(id);
                cx.notify();
            }
            kit::Answer::Took
        })
        .into_any_element()
    };
    let title = kit::h_flex()
        .gap(S)
        .flex_1()
        .min_w_0()
        .child(div().min_w_0().flex_1().child(title))
        .children(
            (edge >= READER_MEASURE).then(|| kit::secondary_text(note.date.clone()).flex_none()),
        );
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
    let compare = available.then(|| {
        kit::IconButton::new(
            "last-beside",
            icons::LIBRARY,
            "Read last time beside this note",
        )
        .toggled(previous)
        .on_click(kit::clicked(cx, move |root| {
            if previous {
                close_previous(root);
            } else {
                root.pages.sessions.planner.pane = Pane::Previous;
                root.app.sessions.gv_set_tab(1);
            }
        }))
    });
    let (last_time, compare) = match last {
        Some(last) => (Some(last_time(last, edge, compare, window, cx)), None),
        None => (None, compare),
    };
    // The tabs, the source button and (narrow) Details.
    let count = root.app.sessions.gv_recording_count();
    let recordings = if count == 0 {
        "Recordings".to_owned()
    } else {
        format!("Recordings {count}")
    };
    let tabs = kit::Segmented::new(
        "session-tabs",
        vec!["Plan".to_owned(), "Note".to_owned(), recordings],
        root.app.sessions.gv_tab() as usize,
    )
    .on_select(kit::on_edit(cx, |root, at: &usize| {
        root.app.sessions.gv_set_tab(*at as u8);
    }));
    let tabs = if title_on_own_line {
        tabs.small()
    } else {
        tabs
    };
    let source = (notebook || plan_visible).then(|| {
        let raw = super::note::page_editor(root).is_some_and(|editor| editor.is_source(cx));
        let (label, hint) = if raw {
            ("Formatted", "Show formatted text (Ctrl+E)")
        } else {
            (
                "Source",
                "Show Markdown for the whole session note (Ctrl+E)",
            )
        };
        // Reserve the longer label in both views so the tabs stay still.
        let button =
            |text: &'static str| kit::Button::quiet("session-source", text).density(Density::Read);
        let width = button("Formatted").width(window);
        div()
            .flex_none()
            .w(width)
            .child(button(label).hint(hint).full_width().on_click(cx.listener(
                |root, _, window, cx| {
                    super::note::toggle_note_source(root, window, cx);
                    cx.notify();
                },
            )))
    });
    let narrow_details = title_on_own_line.then(|| details(root, window, cx));
    let tab_row = (!conflict).then(|| {
        kit::wrapping_row()
            // Beside Lookup at minimum width, use the controls' own padding
            // so Recordings still fits on the same line in both views.
            .when(edge >= READER_MEASURE, |row| row.gap(S))
            .child(div().flex_1().child(tabs))
            .children(compare)
            .child(
                kit::IconButton::new("planner-toggle", icons::SESSION_LIST, "Scene outline")
                    .toggled(expanded)
                    .on_click(kit::clicked(cx, move |root| {
                        root.pages.sessions.planner.pane =
                            if expanded { Pane::Auto } else { Pane::Outline };
                        root.app.sessions.gv_set_tab(1);
                    })),
            )
            .children(source)
            .children(narrow_details)
    });

    // The body, and the footer that holds the page's messages.
    let plan_footer = shown == Shown::Plan && !beside && !conflict;
    let body = if conflict {
        super::note::render(root, false, window, cx)
    } else if shown == Shown::Recordings {
        super::recordings::render(root, window, cx)
    } else if plan_footer {
        super::plan::render(root, true, carry, window, cx)
    } else {
        let reference = if stacked {
            Some(comparison::render(root, false, cx))
        } else if expanded {
            Some(super::planner::outline(root, cx))
        } else if plan_visible {
            Some(super::plan::render(root, false, carry, window, cx))
        } else {
            None
        };
        let note = super::note::render(root, plan_visible, window, cx);
        let draft = column.render(room, div().size_full().pr(gutter).child(note), window, cx);
        if let Some(reference) = reference {
            if left > px(0.) {
                kit::flex_row()
                    .size_full()
                    .gap(L)
                    .child(div().w(left).flex_none().h_full().child(reference))
                    .child(draft)
                    .into_any_element()
            } else {
                let share = if stacked { 0.4 } else { 0.25 };
                kit::v_flex()
                    .size_full()
                    .gap(S)
                    .child(div().h(gpui::relative(share)).w(edge).child(reference))
                    .child(div().min_h_0().flex_1().child(draft))
                    .into_any_element()
            }
        } else {
            draft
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
    let draft = kit::v_flex()
        .flex_1()
        .min_w_0()
        .h_full()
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
    let page = kit::tabs::scope(kit::flex_row(), "session-tabs")
        .size_full()
        .capture_key_down(cx.listener(navigate))
        .pl(pad)
        .gap(L)
        .children(reader.map(|column| {
            column.render(
                limit - pad,
                div()
                    .size_full()
                    .pr(gutter)
                    .child(comparison::render(root, true, cx)),
                window,
                cx,
            )
        }))
        .child(draft);
    scope.column().size_full().child(page).into_any_element()
}

/// `Details`, with the note's outline (its word count and headings) and its state before it.
fn details(root: &SplatRoot, window: &Window, cx: &mut Context<SplatRoot>) -> AnyElement {
    let status = root.app.sessions.gv_note_status().map(|status| {
        // Keep the outline and Source still through an autosave. Warnings can grow.
        use crate::design::save_row::SaveWord;
        let room = [SaveWord::Saving, SaveWord::Saved].map(|word| {
            let state = word.status();
            kit::measure::icon_width(window, Type::Small, state.icon)
                + XS
                + kit::measure::width(window, Type::Small, state.word)
        });
        kit::target(
            kit::status(&kit::Status::of(&status)).min_w(room[0].max(room[1])),
            "Note state",
        )
    });
    // The note's outline: how many words it shows (read once per revision of its words), and
    // its headings, a choice putting the caret on one. One icon wide, so the tab row
    // keeps its room.
    let entity = cx.weak_entity();
    let menu = root
        .app
        .sessions
        .gv_note_outline()
        .filter(|_| super::note::page_editor(root).is_some())
        .map(|(snapshot, words)| {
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
                let headings = snapshot.headings();
                let base = snapshot.revision;
                let order = super::planner::HeadingOrder::new(&headings);
                headings
                    .iter()
                    .enumerate()
                    .map(|(at, heading)| {
                        let entity = entity.clone();
                        kit::MenuItem::keyed(format!("heading-{at}"), order.label(at, heading))
                            .on_click(move |_, window, cx| {
                                let _ = entity.update(cx, |root, cx| {
                                    super::planner::jump_to_heading(root, base, at, window, cx);
                                });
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

fn navigate(
    root: &mut SplatRoot,
    event: &gpui::KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let key = &event.keystroke;
    let ctrl = key.modifiers.secondary(cx);
    let Some(action) = kit::key_table::find(super::KEYS, &key.key, key.modifiers, ctrl) else {
        return;
    };
    if root.modal_open(window, cx) || root.app.sessions.gv_locked() {
        return;
    }
    match action {
        SessionKey::Draft => kit::picker::open("draft-session", window, cx),
        SessionKey::Compare | SessionKey::Older | SessionKey::Newer
            if comparison::available(root) =>
        {
            root.pages.sessions.planner.pane = Pane::Previous;
            root.app.sessions.gv_set_tab(1);
            if action == SessionKey::Compare {
                kit::picker::open("comparison-session", window, cx);
            } else {
                comparison::step(root, action == SessionKey::Older);
            }
        }
        _ => return,
    }
    cx.stop_propagation();
    cx.notify();
}

pub(super) fn close_previous(root: &mut SplatRoot) {
    root.pages.sessions.planner.pane = Pane::Draft;
}

/// Carry over always uses last time, even while comparing another session.
fn last_time(
    last: LastTimeView,
    width: Pixels,
    compare: Option<kit::IconButton>,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let id = last.id;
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
    let fixed = compare
        .as_ref()
        .map_or(px(0.), |_| Density::Read.control() + XS)
        + XS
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
    kit::h_flex()
        .gap(XS)
        .min_w_0()
        .children(compare)
        .child(kit::secondary_text("Last time:").flex_none())
        .child(link)
        .children(preview)
        .children(carry.map(|carry| div().flex_none().pl(L - XS).child(carry)))
        .into_any_element()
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
