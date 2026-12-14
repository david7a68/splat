//! The notebook. One panel can sit to the left of the draft. Lookup belongs
//! to the window on the right.
use super::{NoteView, SessionKey, comparison, footer, with_plan};
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::sessions::page::Panel;
use crate::sessions::page::gpui_facade::{LastTimeView, RecordControl, RecordLine};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Pixels, Styled, Window, div, px};
use std::rc::Rc;
use theme::{Density, L, LIST_MEASURE, READER_MEASURE, S, Type, XS, colors};

/// The session pane's footer press: the page's `gv_session_press`.
pub(super) fn on_session_press() -> footer::OnPress {
    Rc::new(|root, press, _, _| {
        with_plan(root, |sessions, _, book, plan| {
            sessions.gv_session_press(press, book, plan);
        });
    })
}

/// Every view uses the same splitter and the same saved width. The list’s
/// existing key also keeps widths chosen before the other views were resizable.
fn left_column(width: Pixels, limit: Pixels) -> kit::EdgeColumn {
    let natural = (limit * 0.37).clamp(super::LIST_MIN, px(640.));
    kit::EdgeColumn::new(
        kit::edge::SESSIONS,
        kit::edge::Side::Left,
        natural,
        super::LIST_MIN..=theme::PANEL_DRAG_MAX_WIDTH,
    )
    .page_keeps((width - super::LIST_MIN).min(theme::PANEL_MIN_WIDTH + L))
}

pub(super) fn render(
    root: &mut SplatRoot,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let Some(date) = root
        .app
        .sessions
        .gv_selected_note()
        .map(|note| note.date.clone())
    else {
        return gone(root, window, cx);
    };
    let locked = root.app.sessions.gv_locked();
    let editing = root.app.sessions.gv_editing_details();
    // Reserve Lookup’s footprint when all three columns fit comfortably.
    // The window size determines the initial view only.
    let lookup = root.side_width(window, cx).unwrap_or_default();
    let with_lookup = width + lookup - root.lookup_width(window, cx);
    let reader = super::note::natural_frame_width();
    let triple = with_lookup >= reader + theme::PANEL_MIN_WIDTH + L;
    let limit = if triple {
        with_lookup.min(width)
    } else {
        width
    };
    root.app
        .sessions
        .gv_init_panel(triple || width >= reader * 2. + theme::PANEL_MIN_WIDTH / 2.);
    let (panel, open) = root.app.sessions.gv_left_panel();
    // A failed save leaves the list available for its unsaved mark, but
    // its rows wait for a decision. A conflict needs the full page width.
    let conflict = root.app.sessions.gv_conflict();
    let read_list = panel == Panel::List && !conflict;
    let shown = open && (!locked || read_list);
    let expanded = root.app.sessions.agenda_open();
    let left = left_column(width, limit);
    let left_width = left.width(width, cx);
    let offset = if shown { left_width + L } else { px(0.) };
    // The draft can use Lookup’s space while Lookup is closed. Its left
    // edge stays put on the first drag and when Lookup returns.
    let available = width - offset;
    let natural = if shown {
        LIST_MEASURE + (width - limit)
    } else {
        LIST_MEASURE
    };
    let column = super::note::column(natural);
    let gutter = super::note::splitter_gutter();
    let frame = column.width(available, cx);
    let pad = if conflict {
        px(0.)
    } else {
        ((available - natural) / 2.)
            .clamp(px(0.), (available - frame).max(px(0.)))
            .round()
    };
    let start = offset + pad;
    let edge = frame - gutter;
    let last = if editing || locked {
        None
    } else {
        with_plan(root, |sessions, _, book, plan| {
            sessions.gv_last_time(book, plan)
        })
        .flatten()
    };
    let carry = matches!(
        last.as_ref().and_then(|last| last.carry.as_ref()),
        Some(Ok((1.., _)))
    );
    let blocked = match root.app.sessions.gv_record_control(&root.app.processing) {
        RecordControl::Record { blocked } if !editing => blocked.map(kit::secondary_text),
        _ => None,
    };
    let recording = record_line(root, cx);
    let mut toolbar = kit::wrapping_row().gap_x(S).gap_y(XS).flex_none();
    if !locked {
        toolbar = if editing {
            toolbar.pl(start)
        } else {
            toolbar.child(
                kit::h_flex()
                    .flex_none()
                    .min_w((start - S).max(px(0.)))
                    .child(super::selector::render(root, panel, shown, cx)),
            )
        };
        let events = (!editing).then(|| {
            kit::FoldHeading::new("draft-events", "Scenes and events", expanded)
                .child(kit::body_text("Scenes and events"))
                .on_toggle(cx.listener(|root, _, _, cx| {
                    root.app.sessions.toggle_agenda();
                    cx.notify();
                }))
        });
        toolbar = toolbar.child(
            kit::h_flex()
                .flex_1()
                .min_w_0()
                .gap(S)
                .child(super::form::metadata(root, date, cx))
                .children(events),
        );
    }
    let top = kit::v_flex()
        .flex_none()
        .w(start + edge)
        .child(toolbar)
        .children(blocked)
        .children(recording);
    // The recap and note tools belong to the draft as a whole. Keep both
    // editors in one row between them, including when the agenda is open.
    let paired = shown && panel == Panel::Editor;
    let content_width = left_width - S;
    let mut searches = paired.then(|| super::note::SearchRow::new(content_width));
    let inset = if shown { px(0.) } else { pad };
    let last = last.map(|last| {
        let comparing = panel == Panel::Compare && open && comparison::showing(root, last.id);
        div().flex_none().w(start + edge).pl(inset).child(last_time(
            root,
            last,
            start + edge - inset,
            comparing,
            window,
            cx,
        ))
    });
    let mut body = kit::flex_row().flex_1().min_h_0().gap(L);
    if shown {
        let content = match panel {
            Panel::Compare => comparison::render(root, cx),
            Panel::Editor => {
                super::note::render(root, NoteView::Left, searches.as_mut(), window, cx)
            }
            Panel::Outline => super::planner::outline(root, cx),
            Panel::Recordings => super::recordings::render(root, content_width, window, cx),
            Panel::List => super::list::render(root, window, cx),
        };
        body = body.child(left.render(width, div().size_full().pr(S).child(content), window, cx));
    }
    let mut events = expanded.then(|| {
        let share = if root.app.sessions.gv_event_open() {
            0.82
        } else {
            0.62
        };
        super::plan::render(root, carry, window, cx)
            .h(gpui::relative(share))
            .flex_none()
    });
    let shared_events = if paired {
        events.take().map(|events| events.w(start + edge))
    } else {
        None
    };
    let note = super::note::render(root, NoteView::Page, searches.as_mut(), window, cx);
    let draft = kit::v_flex()
        .size_full()
        .pr(gutter)
        .gap(XS)
        .children(events)
        .child(div().flex_1().min_h_0().child(note));
    let body = if conflict {
        body.child(draft)
    } else {
        body.child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .pl(pad)
                .child(column.render(available - pad, draft, window, cx)),
        )
    };
    // With two editors the plan is above both columns. Its Add menus can use
    // the left editor's height, staying clear of its splitter and scroll bar.
    // Otherwise the note column already supplies the enclosing room.
    let shared_room =
        paired.then(|| kit::layer::room_start(width - content_width + theme::SCROLL_BAR_WIDTH));
    let body = kit::v_flex()
        .size_full()
        .gap(XS)
        .children(last)
        .children(searches.and_then(|row| row.render(start, edge)))
        .child(
            kit::v_flex()
                .flex_1()
                .min_h_0()
                .gap(XS)
                .relative()
                .children(shared_room)
                .children(shared_events)
                .child(body)
                .children(paired.then(kit::layer::room_end)),
        )
        .child(note_tools(root, window, cx).w(start + edge).pl(inset));
    let lines = with_plan(root, |sessions, settings, book, plan| {
        sessions.gv_session_footer(settings, book, plan)
    })
    .unwrap_or_default();
    let scope = kit::UndoScope::new("session");
    let footer = footer::lines("session-footer", &scope, lines, on_session_press(), cx);
    scope
        .column()
        .size_full()
        .child(top)
        .child(kit::gap(S))
        .child(div().min_h_0().flex_1().child(body))
        .children(footer::section(footer))
        .into_any_element()
}

fn note_tools(root: &SplatRoot, window: &Window, cx: &mut Context<SplatRoot>) -> gpui::Div {
    let status = root.app.sessions.gv_note_status().map(|mut status| {
        // Keep the outline and Source still through an autosave. Warnings can grow.
        use crate::design::save_row::SaveWord;
        let saved = if root.app.sessions.gv_editing_details() {
            "Note saved"
        } else {
            SaveWord::Saved.words()
        };
        if status.word == SaveWord::Saved.words() {
            status.word = saved;
        }
        let room = [SaveWord::Saving, SaveWord::Saved].map(|word| {
            let state = word.status();
            let label = if word == SaveWord::Saved {
                saved
            } else {
                state.word
            };
            kit::measure::icon_width(window, Type::Small, state.icon)
                + XS
                + kit::measure::width(window, Type::Small, label)
        });
        kit::target(
            kit::status(&kit::Status::of(&status)).min_w(room[0].max(room[1])),
            "Note state",
        )
    });
    // The note's outline: how many words it shows (read once per revision of its words), and
    // its headings, a choice putting the caret on one.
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
    let source = (!root.app.sessions.gv_conflict()).then(|| {
        let raw = super::note::page_editor(root).is_some_and(|editor| editor.is_source(cx));
        let (label, hint) = if raw {
            ("Formatted", "Show formatted text (Ctrl+E)")
        } else {
            (
                "Source",
                "Show Markdown for the whole session note (Ctrl+E)",
            )
        };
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
    kit::h_flex()
        .flex_none()
        .gap(S)
        .children(status)
        .child(div().flex_1())
        .children(menu)
        .children(source)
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
    match root.app.sessions.gv_record_line(&root.app.processing) {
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
            request,
            storage,
        } => {
            let mut message = kit::Message::new(tone, words)
                .detail(kit::secondary_text(storage))
                .action(
                    kit::Button::secondary("record-not-now", "Not now")
                        .density(Density::Read)
                        .on_click(kit::clicked(cx, |root| root.app.sessions.gv_not_now())),
                );
            if play_this_one {
                message = message.action(
                    kit::Button::secondary("record-play-this-one", "Play this one")
                        .density(Density::Read)
                        .on_click(kit::clicked(cx, |root| {
                            root.app.sessions.gv_play_this_one();
                        })),
                );
            }
            if let Some(owner) = request.switch_from {
                let shown = request.clone();
                message = message.action(
                    kit::Button::secondary("record-playing", "Record active session")
                        .density(Density::Read)
                        .blocked(
                            root.app
                                .sessions
                                .gv_note_of(owner)
                                .is_none()
                                .then_some("Splat cannot find this note."),
                        )
                        .on_click(kit::clicked(cx, move |root| {
                            let app = &mut root.app;
                            app.sessions
                                .gv_start_recording(&app.processing, &shown, owner);
                        })),
                );
            }
            if let Some(fight) = request.fight.filter(|_| request.switch_from.is_some()) {
                message = message.action(
                    kit::Button::secondary("record-pause", "Pause fight")
                        .density(Density::Read)
                        .blocked(root.app.encounters.run().and_then(|run| run.close_block()))
                        .on_click(cx.listener(move |root, _, _, cx| {
                            if root
                                .app
                                .sessions
                                .record_request(&root.app.processing)
                                .as_ref()
                                == Some(&request)
                            {
                                super::super::run::pause_for_recording(root, fight, cx);
                            }
                        })),
                );
            } else {
                let label = if request.switch_from.is_some() {
                    "Switch and record"
                } else {
                    "Start recording"
                };
                message = message.action(
                    kit::Button::primary("record-start", label)
                        .density(Density::Read)
                        .on_click(kit::clicked(cx, move |root| {
                            let app = &mut root.app;
                            app.sessions.gv_start_recording(
                                &app.processing,
                                &request,
                                request.session,
                            );
                        })),
                );
            }
            Some(div().pb(S).child(message).into_any_element())
        }
    }
}

pub(crate) fn navigate(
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
    if root.modal_open(window, cx) || !root.app.sessions.panel_available() {
        return;
    }
    match action {
        SessionKey::Draft => kit::picker::open("draft-session", window, cx),
        SessionKey::Compare | SessionKey::Older | SessionKey::Newer
            if comparison::available(root) =>
        {
            root.app.sessions.gv_choose_panel(Panel::Compare);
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

/// Carry over always uses last time, even while comparing another session.
fn last_time(
    root: &mut SplatRoot,
    last: LastTimeView,
    width: Pixels,
    comparing: bool,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let id = last.id;
    let label = if comparing {
        "Open previous draft".to_owned()
    } else {
        root.app
            .sessions
            .gv_note_of(id)
            .filter(|note| note.label() == last.label)
            .map_or_else(|| last.label.clone(), super::header::label)
    };
    let link = kit::Link::new("last-time-link", label.clone())
        .name(last.label)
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
    let fixed = XS
        + kit::measure::width(window, Type::Small, "Last time:")
        + carry
            .as_ref()
            .map_or(px(0.), |button| L + button.width(window));
    let room = width - fixed - kit::measure::width(window, Type::Body, &label) - XS;
    let preview =
        (!comparing && !last.preview.is_empty() && room >= Density::Read.control()).then(|| {
            kit::text::one_line(Type::Small, c.muted, format!("— {}", last.preview))
                .max_w(READER_MEASURE.min(room))
                .flex_shrink_1()
                .min_w_0()
                .overflow_hidden()
        });
    kit::h_flex()
        .gap(XS)
        .min_w_0()
        .children((!comparing).then(|| kit::secondary_text("Last time:").flex_none()))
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
    let editor = has_draft.then(|| super::note::render(root, NoteView::Page, None, window, cx));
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
        .child(kit::h_flex().min_h(Density::Scan.control()).child(title))
        .children(record_line)
        .child(div().flex_1().min_h_0().children(editor))
        .children(footer::section(footer))
        .into_any_element()
}
