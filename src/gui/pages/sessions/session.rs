//! The notebook. One panel can sit to the left of the draft. Lookup belongs
//! to the window on the right.
use super::{NoteView, SessionKey, comparison, footer, with_plan};
use crate::gui::kit::WithTooltip as _;
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::sessions::page::Panel;
use crate::sessions::page::gpui_facade::{LastTimeView, RecordControl, RecordLine};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Pixels, Styled, Window,
    div, px,
};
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

/// The ordinary notebook views share a saved width. A spatial canvas has its own.
pub(super) fn left_column(width: Pixels, limit: Pixels) -> kit::EdgeColumn {
    // Keep the picker’s full minimum beside both arrows. The other views
    // share that minimum so switching them never shifts the draft.
    let least = super::LIST_MIN + Density::Read.control() * 2. + XS;
    let natural = ((limit - L) * 0.375).clamp(least, px(640.));
    kit::EdgeColumn::new(
        kit::edge::SESSIONS,
        kit::edge::Side::Left,
        natural,
        least..=theme::PANEL_DRAG_MAX_WIDTH,
    )
    .page_keeps((width - least).min((width * 0.56).min(theme::PANEL_MIN_WIDTH + L)))
}

pub(super) fn render(
    root: &mut SplatRoot,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, super::Columns) {
    let Some(date) = root
        .app
        .sessions
        .gv_selected_note()
        .map(|note| note.date.clone())
    else {
        return (gone(root, window, cx), super::Columns::single(width));
    };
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
    let shown = open;
    let expanded = root.app.sessions.agenda_open();
    let temporary_list =
        shown && panel == Panel::List && width < theme::PANEL_MIN_WIDTH * 2. + S + L;
    let paired = shown && panel == Panel::Editor;
    let canvas = shown && panel == Panel::Canvas;
    // At a narrow width, two full-width views are easier to read than two
    // columns in which even a short sentence wraps four times.
    let stacked = paired && width < theme::PANEL_MIN_WIDTH * 2. + S + L;
    let left = if canvas {
        let least = super::LIST_MIN + Density::Read.control() * 2. + XS;
        kit::EdgeColumn::new(
            kit::edge::CANVAS,
            kit::edge::Side::Left,
            ((width - L) * (2. / 3.)).max(least),
            least..=width,
        )
        .page_keeps((width - least).min(theme::PANEL_MIN_WIDTH + L))
    } else if paired && !stacked {
        let least = theme::PANEL_MIN_WIDTH + S;
        kit::EdgeColumn::new(
            kit::edge::SESSIONS,
            kit::edge::Side::Left,
            ((limit - L) * 0.375).clamp(least, px(640.)),
            least..=theme::PANEL_DRAG_MAX_WIDTH,
        )
        .page_keeps(theme::PANEL_MIN_WIDTH + L)
    } else {
        left_column(width, limit)
    };
    let left_width = left.width(width, cx);
    let offset = if shown && !stacked {
        left_width + L
    } else {
        px(0.)
    };
    let available = width - offset;
    // Give the plan or disk comparison its own column only if the draft can
    // keep a full measure. All remaining space belongs to the draft.
    let spare = (available - LIST_MEASURE - L).min(LIST_MEASURE);
    let versions = (spare >= READER_MEASURE)
        .then(|| super::note::versions(root, true))
        .flatten();
    let comparing = versions.is_some();
    let beside = expanded && !paired && !canvas && !comparing && spare >= READER_MEASURE;
    let start = offset + if beside { spare + L } else { px(0.) };
    let edge = width - start - if comparing { spare + L } else { px(0.) };
    let last = with_plan(root, |sessions, _, book, plan| {
        sessions.gv_last_time(book, plan)
    })
    .flatten();
    let events = {
        let index = root.app.lookup.index();
        let count = with_plan(root, |sessions, _, book, plan| {
            sessions.gv_plan_count(book, plan, index.as_deref())
        })
        .unwrap_or_default();
        kit::FoldHeading::new("draft-events", "Plan", expanded)
            .child(kit::text::group_label("Plan", count))
            .on_toggle(cx.listener(move |root, _, _, cx| {
                if temporary_list && !expanded {
                    root.app.sessions.gv_hide_panel();
                }
                root.app.sessions.toggle_agenda();
                cx.notify();
            }))
            .into_any_element()
    };
    let toolbar = kit::wrapping_row()
        .gap_x(S)
        .gap_y(XS)
        .flex_none()
        .min_h(Density::Scan.control())
        .child(
            kit::h_flex()
                .flex_none()
                .min_w((offset - S).max(px(0.)))
                .child(super::selector::render(root, panel, shown, cx)),
        )
        .child(div().pr(S).child(events))
        .child(super::form::metadata(root, date, cx));
    let top = kit::v_flex().flex_none().w(start + edge).child(toolbar);
    let content_width = if stacked { edge } else { left_width - S };
    // The pickers start above the first column. Recording consent uses
    // the draft even with a plan or reference beside it.
    let columns = super::Columns {
        first: if offset > px(0.) {
            content_width
        } else if beside {
            spare
        } else {
            edge
        },
        draft: start..start + edge,
    };
    let carry = matches!(
        last.as_ref().and_then(|last| last.carry.as_ref()),
        Some(Ok((summary, _))) if !summary.is_empty()
    );
    let mut last = last.map(|last| {
        div()
            .flex_none()
            .w(edge)
            .child(last_time(root, last, edge, window, cx))
    });
    let mut body = kit::flex_row().flex_1().min_h_0().gap(L);
    let mut upper = None;
    if shown {
        let content = match panel {
            Panel::Compare => comparison::render(root, cx),
            Panel::Editor => super::note::render(root, NoteView::Left, false, window, cx),
            Panel::Outline => super::planner::outline(root, cx),
            Panel::Canvas => crate::gui::pages::canvas::render(root, content_width, window, cx),
            Panel::Recordings => super::recordings::render(root, content_width, window, cx),
            Panel::List => super::list::render(root, content_width, temporary_list, cx),
        };
        if stacked {
            upper = Some(div().flex_1().min_h_0().child(content));
        } else {
            body =
                body.child(left.render(width, div().size_full().pr(S).child(content), window, cx));
        }
    }
    let placement = if beside {
        super::plan::Placement::Beside
    } else {
        super::plan::Placement::Above
    };
    let mut events = expanded.then(|| {
        let more_note = root.app.sessions.gv_event_open() && root.pages.sessions.plan.more_note;
        super::plan::render(root, carry, placement, window, cx)
            .h(gpui::relative(placement.share(more_note)))
            .flex_none()
    });
    if beside {
        body = body.child(
            kit::v_flex()
                .w(spare)
                .flex_none()
                .h_full()
                .relative()
                .child(placement.available(&root.pages.sessions.plan))
                .child(kit::layer::room_start(super::plan::menu_lane()))
                .children(events.take())
                .child(kit::layer::room_end()),
        );
    }
    let shared_events = if paired {
        events.take().map(|events| events.w(start + edge))
    } else {
        None
    };
    let shared_last = if paired {
        last.take().map(|line| div().pl(start).child(line))
    } else {
        None
    };
    let note = super::note::render(root, NoteView::Page, comparing, window, cx);
    let mut source = paired
        .then(|| {
            let left = super::note::handle(root, NoteView::Left)?;
            let label = if left.is_source(cx) {
                "Formatted"
            } else {
                "Source"
            };
            let side = if stacked { "Top" } else { "Left" };
            Some(kit::button::line([kit::Button::quiet(
                "session-left-source",
                format!("{side} · {label}"),
            )
            .name(format!("{label} in left editor"))
            .hint("Switch between Source and Formatted (Ctrl+E)")
            .density(Density::Read)
            .on_click(move |_, window, cx| {
                left.focus(window, cx);
                left.toggle_source(window, cx);
            })]))
        })
        .flatten();
    // Measure only the space below Last time. A carry-over summary
    // can wrap, and does not belong to either the plan or the draft.
    let writing = kit::v_flex()
        .flex_1()
        .min_h_0()
        .relative()
        .gap(XS)
        .children(
            (expanded && !paired && !beside)
                .then(|| placement.available(&root.pages.sessions.plan)),
        )
        .child(kit::layer::room_start(super::plan::menu_lane()))
        .children(events)
        .child(kit::layer::room_end())
        .children(upper)
        .children(if stacked { source.take() } else { None })
        .child(div().flex_1().min_h_0().child(note));
    let draft = kit::v_flex()
        .size_full()
        .gap(XS)
        .children(last)
        .child(writing);
    let draft = kit::Pane::new("session-draft")
        .flush()
        .fixed()
        .child(draft)
        .note_column();
    let body = body
        .child(draft)
        .children(versions.map(|versions| div().flex_none().w(spare).h_full().child(versions)));
    // With two editors the plan is above both columns. Its Add menus can use
    // the left editor's height, staying clear of its splitter and scroll bar.
    let shared_room =
        paired.then(|| kit::layer::room_start(width - content_width + super::plan::menu_lane()));
    let body = kit::v_flex()
        .size_full()
        .gap(XS)
        .children(shared_last)
        .child(
            kit::v_flex()
                .flex_1()
                .min_h_0()
                .gap(XS)
                .relative()
                .children(
                    (expanded && paired).then(|| placement.available(&root.pages.sessions.plan)),
                )
                .children(shared_room)
                .children(shared_events)
                .child(body)
                .children(paired.then(kit::layer::room_end)),
        )
        .child(
            kit::h_flex()
                .w(start + edge)
                .child(div().w(start).flex_none().children(source))
                .child(
                    note_tools(root, NoteView::Page, window, cx)
                        .flex_1()
                        .min_w_0(),
                ),
        );
    let history = kit::messages::Footer::new("session-footer", window, cx);
    let lines = with_plan(root, |sessions, settings, book, plan| {
        sessions.gv_session_footer(&history.frame, settings, book, plan)
    })
    .unwrap_or_default();
    let scope = kit::UndoScope::new("session");
    let footer = footer::lines(history, &scope, lines, on_session_press(), cx);
    let pane = kit::Pane::editor("session", &scope, top.pb(S), body).messages(footer);
    (pane.into_any_element(), columns)
}

pub(super) fn note_tools(
    root: &SplatRoot,
    view: NoteView,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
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
            if view == NoteView::Panel {
                "Notes panel state"
            } else {
                "Note state"
            },
        )
    });
    // The note's outline: how many words it shows (read once per revision of its words), and
    // its headings, a choice putting the caret on one.
    let entity = cx.weak_entity();
    let menu = root
        .app
        .sessions
        .gv_note_outline()
        .filter(|_| super::note::handle(root, view).is_some())
        .map(|(snapshot, words)| {
            let noun = if words == 1 { "word" } else { "words" };
            let menu = kit::MenuButton::icon(
                "session-outline",
                kit::IconButton::new("session-outline-button", icons::OUTLINE, "Sections")
                    .hint("Sections and word count"),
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
                                    super::planner::jump_to_heading(
                                        root, view, base, at, window, cx,
                                    );
                                });
                            })
                    })
                    .collect()
            })
        });
    let source = super::note::handle(root, view).map(|editor| {
        let raw = editor.is_source(cx);
        let (label, hint) = if raw {
            ("Formatted", "Show formatted text (Ctrl+E)")
        } else {
            ("Source", "Show this editor’s Markdown (Ctrl+E)")
        };
        let button =
            |text: &'static str| kit::Button::quiet("session-source", text).density(Density::Read);
        let width = button("Formatted").width(window);
        div()
            .flex_none()
            .w(width)
            .child(button(label).hint(hint).full_width().on_click(cx.listener(
                move |root, _, window, cx| {
                    super::note::toggle_note_source(root, view, window, cx);
                    cx.notify();
                },
            )))
    });
    kit::h_flex()
        .flex_none()
        .pl(theme::HAIRLINE_WIDTH)
        .gap(S)
        .children(status)
        .child(div().flex_1())
        .children(menu)
        .children(source)
}

pub(super) fn record_button() -> kit::Button {
    kit::Button::secondary("session-record", "Record")
        .icon(icons::RECORD)
        .name("Record this session")
}

pub(super) fn stop_button(compact: bool) -> kit::Button {
    kit::Button::secondary(
        "session-stop-recording",
        if compact { "Stop" } else { "Stop recording" },
    )
    .when(compact, |button| button.compact())
    .icon(icons::STOP_RECORDING)
}

pub(super) fn settings_link() -> kit::Link {
    kit::Link::new("record-settings", "Recording settings")
}

/// The record control: `Record` or `Stop recording`.
pub(super) fn record_control(
    root: &mut SplatRoot,
    control: RecordControl,
    narrow_page: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    match control {
        RecordControl::Finishing { restart } => kit::h_flex()
            .gap(S)
            .min_w_0()
            .children(record_line(root, window, false, cx))
            .children(restart.then(|| {
                kit::Button::secondary("session-cancel-restart", "Cancel restart").on_click(
                    kit::clicked(cx, |root| {
                        root.app.sessions.gv_stop_recording(&root.ctx);
                    }),
                )
            })),
        RecordControl::Stop { name } => {
            let live = record_line(root, window, false, cx);
            kit::h_flex().gap(S).min_w_0().children(live).child(
                stop_button(narrow_page)
                    .name(name.clone())
                    .hint(name)
                    .on_click(kit::clicked(cx, |root| {
                        let ctx = root.ctx.clone();
                        root.app.sessions.gv_stop_recording(&ctx);
                    })),
            )
        }
        RecordControl::Record { blocked } => {
            let id = gpui::ElementId::from("record-consent");
            if root.app.sessions.gv_consent_requested() {
                kit::menu::open_popup(id.clone(), window, cx);
            }
            let open = kit::menu::is_open(&id, window, cx);
            let opening = root.app.sessions.gv_record_popup(open);
            let content = open
                .then(|| record_line(root, window, opening, cx))
                .flatten();
            let trigger = record_button().blocked(blocked.clone());
            let settings = blocked.map(|_| {
                settings_link().on_click(kit::clicked(cx, |root| {
                    root.app.sessions.gv_choose_recording_input()
                }))
            });
            kit::h_flex()
                .gap(S)
                .child(kit::Popover::new(id, trigger, div().children(content)))
                .children(settings)
        }
    }
}

/// Switching play can remove this name as recording starts. Budget the same
/// single line for either choice. Stop also says the full name on keyboard focus.
pub(super) fn recording_owner_width(window: &Window) -> Pixels {
    // Budget a four-digit session number even when the title has to elide.
    kit::measure::width(window, Type::Small, "Session 9999: …")
}

/// The live status stays above every view. Consent opens over it, from Record.
pub(super) fn record_line(
    root: &mut SplatRoot,
    window: &mut Window,
    opening: bool,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    match root.app.sessions.gv_record_line(&root.app.processing) {
        RecordLine::None => None,
        RecordLine::Live {
            status,
            words,
            owner,
            detail,
            silent,
        } => {
            let check = silent.then(|| {
                kit::Button::quiet("session-check-input", "Check the input in Settings")
                    .density(Density::Read)
                    .on_click(kit::clicked(cx, |root| {
                        root.app.sessions.gv_choose_recording_input();
                    }))
            });
            Some(
                kit::wrapping_row()
                    .gap(S)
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
                    .children(owner.map(|label| {
                        kit::text::one_line(Type::Small, colors().muted, label.clone())
                            .max_w(recording_owner_width(window))
                            .id("recording-owner")
                            .with_tooltip(label)
                    }))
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
            let copied = root
                .pages
                .sessions
                .copied_folder
                .as_ref()
                .and_then(kit::Copied::owner)
                == Some(&storage);
            let folder = kit::h_flex()
                .gap(S)
                .child(
                    kit::text::path_line(Type::Small, colors().muted, storage.clone())
                        .flex_1()
                        .min_w_0(),
                )
                .child(
                    kit::IconButton::new(
                        "record-copy-folder",
                        if copied { icons::OK } else { icons::COPY },
                        "Copy recording folder",
                    )
                    .hint(if copied {
                        "Copied".to_owned()
                    } else {
                        storage.clone()
                    })
                    .on_click(cx.listener(move |root, _, window, cx| {
                        root.pages.sessions.copied_folder = Some(kit::Copied::write(
                            storage.clone(),
                            storage.clone(),
                            window,
                            cx,
                        ));
                    })),
                );
            let mut message = kit::Message::new(tone, words).detail(folder).action(
                kit::Button::secondary("record-not-now", "Not now")
                    .density(Density::Read)
                    .on_click(cx.listener(|root, _, window, cx| {
                        root.app.sessions.gv_not_now();
                        kit::menu::close_open_popup(window, cx);
                        cx.notify();
                    })),
            );
            if root
                .app
                .processing
                .tool()
                .is_some_and(|tool| tool.can_choose_input())
            {
                message = message.action(
                    kit::Button::quiet("record-change-input", "Change input")
                        .density(Density::Read)
                        .on_click(cx.listener(|root, _, window, cx| {
                            kit::menu::close_open_popup(window, cx);
                            root.app.sessions.gv_ask_to_record();
                            root.app.sessions.gv_choose_recording_input();
                            cx.notify();
                        })),
                );
            }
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
                        .on_click(cx.listener(move |root, _, window, cx| {
                            kit::menu::close_open_popup(window, cx);
                            let app = &mut root.app;
                            app.sessions
                                .gv_start_recording(&app.processing, &shown, owner);
                            cx.notify();
                        })),
                );
            }
            if let Some(fight) = request.fight.filter(|_| request.switch_from.is_some()) {
                message = message.action(
                    kit::Button::secondary("record-pause", "Pause fight")
                        .density(Density::Read)
                        .blocked(root.app.encounters.run().and_then(|run| run.close_block()))
                        .on_click(cx.listener(move |root, _, window, cx| {
                            if root
                                .app
                                .sessions
                                .record_request(&root.app.processing)
                                .as_ref()
                                == Some(&request)
                            {
                                kit::menu::close_open_popup(window, cx);
                                root.app.sessions.gv_ask_to_record();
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
                let focus = kit::focus::own_handle(&"record-start".into(), window, cx);
                // A second Enter starts the chosen session only when no switch is involved.
                if opening && request.switch_from.is_none() {
                    window.focus(&focus, cx);
                }
                message = message.action(
                    kit::Button::primary("record-start", label)
                        .density(Density::Read)
                        .focus_handle(&focus)
                        .on_click(cx.listener(move |root, _, window, cx| {
                            kit::menu::close_open_popup(window, cx);
                            let app = &mut root.app;
                            app.sessions.gv_start_recording(
                                &app.processing,
                                &request,
                                request.session,
                            );
                            cx.notify();
                        })),
                );
            }
            Some(
                div()
                    .w(theme::FORM_WIDTH)
                    .max_w_full()
                    .p(S)
                    .child(message)
                    .into_any_element(),
            )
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
        SessionKey::Draft => kit::picker::open(super::header::PICKER, window, cx),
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
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let id = last.id;
    let label = last.label;
    let locked = root.app.sessions.gv_locked();
    let link = if locked {
        kit::Button::quiet("last-time-link", label.clone())
            .density(Density::Read)
            .fit()
            .blocked(Some(super::SWITCH_BLOCKED))
            .into_any_element()
    } else {
        kit::Link::new("last-time-link", label.clone())
            .cut()
            .hint(last.full)
            .on_click(kit::clicked(cx, move |root| super::choose_draft(root, id)))
            .into_any_element()
    };
    let mut summary = String::new();
    let mut carry = last.carry.map(|carry| {
        let button = kit::Button::quiet("carry-over", "Carry over").density(Density::Read);
        let button = match carry {
            Ok((parts, hover)) => {
                summary = parts;
                button.hint(hover)
            }
            Err(reason) => button.blocked(Some(reason)),
        };
        let button = if locked {
            button.blocked(Some(super::SWITCH_BLOCKED))
        } else {
            button
        };
        button.on_click(cx.listener(move |root, _, _, cx| {
            with_plan(root, |sessions, _, book, plan| {
                sessions.gv_carry_over(id, plan, book);
            });
            cx.notify();
        }))
    });
    let fixed = XS
        + kit::measure::width(window, Type::Small, "Last time:")
        + carry
            .as_ref()
            .map_or(px(0.), |button| L + button.width(window));
    // Give up the recap, then the summary and finally the action's
    // place on this line before cutting the session number.
    let title = kit::measure::width(window, Type::Body, &label);
    let minimum = title.min(L * 7.);
    let detail = kit::measure::width(window, Type::Small, &summary) + XS;
    let mut parts = (!summary.is_empty()).then(|| kit::secondary_text(summary));
    let row = kit::h_flex()
        .gap(XS)
        .min_w_0()
        .child(kit::secondary_text("Last time:").flex_none())
        .child(link);
    if width < fixed + minimum
        && let Some(button) = carry.take()
    {
        return kit::v_flex()
            .child(row)
            .child(
                kit::button::toolbar(button)
                    .gap(XS)
                    .children(parts.map(|part| part.min_w_0())),
            )
            .into_any_element();
    }
    let below = width < fixed + detail + minimum;
    let room = width - fixed - detail - title - XS;
    let preview = (!last.preview.is_empty() && room >= Density::Read.control()).then(|| {
        kit::text::one_line(Type::Small, c.muted, format!("— {}", last.preview))
            .max_w(READER_MEASURE.min(room))
            .flex_shrink_1()
            .min_w_0()
            .overflow_hidden()
    });
    let row = row
        .children(preview)
        .children(carry.map(|carry| div().flex_none().pl(L - XS).child(carry)))
        .children(if below { None } else { parts.take() });
    kit::v_flex().child(row).children(parts).into_any_element()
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
    let has_draft = root.app.sessions.gv_has_draft();
    let editor = has_draft.then(|| super::note::render(root, NoteView::Page, false, window, cx));
    let lines = if has_draft {
        root.app
            .sessions
            .gv_draft_footer(&crate::design::outcome::PaneFrame::new(), false)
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
    let header = kit::h_flex().min_h(Density::Scan.control()).child(title);
    kit::Pane::editor(
        "session-gone",
        &scope,
        header,
        div().size_full().children(editor),
    )
    .messages(footer)
    .into_any_element()
}
