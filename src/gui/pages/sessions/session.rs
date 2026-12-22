//! The notebook. One panel can sit to the left of the draft. Lookup belongs
//! to the window on the right.
use super::super::timeline;
use super::{NoteView, SessionKey, comparison, with_plan};
use crate::gui::kit::WithTooltip as _;
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::sessions::page::{LastTimeView, Panel, RecordRequest, clock};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Pixels, Styled, Window,
    div, px,
};
use theme::{Density, L, LIST_MEASURE, READER_MEASURE, S, Type, XS, colors};

pub(super) fn left_column(width: Pixels, limit: Pixels) -> kit::EdgeColumn {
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
    let narrow = width < theme::PANEL_MIN_WIDTH * 2. + S + L;
    let temporary_list = shown && panel == Panel::List && narrow;
    let paired = shown && panel == Panel::Editor;
    let canvas = shown && panel == Panel::Canvas;
    let stacked = paired && narrow;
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
    let width = if root.app.sessions.gv_conflict() {
        width.min(offset + LIST_MEASURE * 2. + L)
    } else {
        width
    };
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
        Some(Ok(_))
    );
    let mut last = last.map(|last| {
        div()
            .flex_none()
            .w(edge)
            .child(last_time(root, last, edge, window, cx))
    });
    let mut body = kit::flex_row().flex_1().min_h_0().max_w(width).gap(L);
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
    let scope = kit::UndoScope::new("session");
    let footer = messages(root, &scope, window, cx);
    let pane = kit::Pane::editor("session", &scope, top.pb(S), body).messages(footer);
    (pane.into_any_element(), columns)
}

/// What the page says below the note. The open plan shows the acts itself.
fn messages(
    root: &mut SplatRoot,
    scope: &kit::UndoScope,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let group_open = root.app.encounters.group_open_in_plan();
    let sessions = &mut root.app.sessions;
    let recording = kit::menu::is_open(&RECORD_POPUP.into(), window, cx);
    let dated = if !recording && sessions.gv_list_playing() == sessions.gv_selected() {
        sessions.current_dated()
    } else {
        None
    };
    let dated = dated.map(|words| {
        let play = kit::Button::secondary("session-play-this-one", "Play this one")
            .density(Density::Read)
            .on_click(kit::clicked(cx, |root| {
                root.app.sessions.gv_play_this_one()
            }));
        kit::Message::new(kit::Tone::Warning, words).action(play)
    });
    let elsewhere = sessions.events_go_elsewhere(group_open).map(|words| {
        let message = kit::Message::new(kit::Tone::Info, words);
        let target = sessions.events_session(group_open);
        let target = target.and_then(|id| sessions.gv_note_of(id));
        let Some((id, number)) = target.map(|note| (note.id, note.number)) else {
            return message;
        };
        let open = kit::Button::secondary("session-open-played", format!("Open Session {number}"));
        message.action(
            open.density(Density::Read)
                .on_click(kit::clicked(cx, move |root| {
                    root.app.sessions.gv_open_session(id)
                })),
        )
    });
    let plan = sessions.agenda_open();
    let mut rows = Vec::new();
    if !plan || sessions.gv_editing_group_here(group_open) {
        rows = super::acts(
            root,
            "session-acts",
            scope,
            crate::sessions::page::Sessions::act_here,
            cx,
        );
    }
    let standing = dated.into_iter().chain(elsewhere);
    rows.extend(standing.map(IntoElement::into_any_element));
    let act = root.app.sessions.event_act.filter(|_| !plan);
    let shown = |found: &crate::design::acts::Act<_>| Some(found.id) == act;
    rows.extend(timeline::acts(
        root,
        "session-timeline-acts",
        scope,
        shown,
        cx,
    ));
    rows
}

pub(super) fn note_tools(
    root: &SplatRoot,
    view: NoteView,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let status = root.app.sessions.gv_note_status().map(|mut status| {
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
    let entity = cx.weak_entity();
    let menu = root
        .app
        .sessions
        .gv_note_outline()
        .filter(|_| super::note::handle(root, view).is_some())
        .map(|(snapshot, words)| {
            let menu =
                kit::note_outline::button("session-outline", "session-outline-button", words);
            menu.items_when_open(move || {
                let headings = snapshot.headings();
                let base = snapshot.revision;
                kit::note_outline::choices(&headings, move |at, window, cx| {
                    let _ = entity.update(cx, |root, cx| {
                        super::planner::jump_to_heading(root, view, base, at, window, cx);
                    });
                })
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

const RECORD_POPUP: &str = "record-consent";

pub(super) fn record_control(
    root: &mut SplatRoot,
    narrow_page: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    if let Some(live) = &root.app.sessions.live {
        let stop = kit::clicked(cx, |root: &mut SplatRoot| {
            root.app.sessions.stop_recording(&root.ctx)
        });
        let button = if !live.recorder.finishing() {
            let name = match root.app.sessions.gv_selected() == Some(live.session) {
                true => "Stop recording".to_owned(),
                false => format!("Stop recording of {}", live.label),
            };
            let button = stop_button(narrow_page).name(name.clone()).hint(name);
            Some(button.on_click(stop))
        } else {
            live.recorder.restarting().then(|| {
                kit::Button::secondary("session-cancel-restart", "Cancel restart").on_click(stop)
            })
        };
        let line = kit::h_flex().gap(S).min_w_0();
        return line
            .children(record_line(root, window, cx))
            .children(button);
    }
    if std::mem::take(&mut root.app.sessions.asks_to_record) {
        kit::menu::open_popup(RECORD_POPUP, window, cx);
    }
    let open = kit::menu::is_open(&RECORD_POPUP.into(), window, cx);
    let opening = open && !root.pages.sessions.record_open;
    root.pages.sessions.record_open = open;
    let question = open.then(|| record_question(root, window, opening, cx));
    let blocked = root.app.sessions.record_blocked(&root.app.processing);
    let settings = blocked.is_some().then(|| {
        settings_link().on_click(kit::clicked(cx, |root| {
            root.app.sessions.choose_recording_input()
        }))
    });
    let content = div().children(question.flatten());
    let popover = kit::Popover::new(RECORD_POPUP, record_button().blocked(blocked), content);
    kit::h_flex().gap(S).child(popover).children(settings)
}

pub(super) fn recording_owner_width(window: &Window) -> Pixels {
    kit::measure::width(window, Type::Small, "Session 9999: …")
}

pub(super) fn record_line(
    root: &SplatRoot,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> Option<gpui::Div> {
    let sessions = &root.app.sessions;
    let live = sessions.live.as_ref()?;
    let status = sessions.recording_status()?;
    let time = clock(live.recorder.seconds());
    let mut words = format!("{} {time}", status.word);
    let mut detail = sessions.microphone_words()?.to_owned();
    let mut check = None;
    if sessions.recording_silence() {
        words = status.word.to_owned();
        detail = format!("{detail} · {time} recorded");
        let input = kit::Button::quiet("session-check-input", "Check the input in Settings");
        check = Some(
            input
                .density(Density::Read)
                .on_click(kit::clicked(cx, |root| {
                    root.app.sessions.choose_recording_input()
                })),
        );
    }
    let owner = (sessions.gv_selected() != Some(live.session)).then(|| live.label.clone());
    let owner = owner.map(|label| {
        kit::text::one_line(Type::Small, colors().muted, label.clone())
            .max_w(recording_owner_width(window))
            .id("recording-owner")
            .with_tooltip(label)
    });
    let icon = theme::color(status.icon_color);
    let word = kit::text(Type::Strong, theme::color(status.word_color), words);
    let status = kit::h_flex()
        .gap(XS)
        .child(kit::icon(status.icon, Type::Strong, icon))
        .child(word);
    Some(
        kit::wrapping_row()
            .gap(S)
            .child(status)
            .children(owner)
            .child(kit::secondary_text(detail))
            .children(check),
    )
}

/// The question before a recording starts: what is recorded, and where the audio goes.
fn record_question(
    root: &mut SplatRoot,
    window: &mut Window,
    opening: bool,
    cx: &mut Context<SplatRoot>,
) -> Option<gpui::Div> {
    let settings = &root.app.processing;
    let sessions = &mut root.app.sessions;
    let request = sessions.record_request(settings)?;
    let dated = sessions.dated_before_today(request.session);
    let words = sessions.record_question(&request, dated.as_deref(), settings)?;
    let tone = match request.switch_from.is_some() || dated.is_some() {
        true => kit::Tone::Warning,
        false => kit::Tone::Info,
    };
    let play = dated.is_some()
        && request.switch_from.is_none()
        && sessions.gv_list_playing() == Some(request.session);
    let folder = folder_line(root, cx)?;
    let mut message = kit::Message::new(tone, words).detail(folder).action(
        kit::Button::secondary("record-not-now", "Not now")
            .density(Density::Read)
            .on_click(cx.listener(|_, _, window, cx| {
                kit::menu::close_open_popup(window, cx);
                cx.notify();
            })),
    );
    let tool = root.app.processing.tool();
    if tool.is_some_and(|tool| tool.can_choose_input()) {
        let change = kit::Button::quiet("record-change-input", "Change input");
        message = message.action(change.density(Density::Read).on_click(cx.listener(
            |root, _, window, cx| {
                kit::menu::close_open_popup(window, cx);
                root.app.sessions.ask_to_record();
                root.app.sessions.choose_recording_input();
                cx.notify();
            },
        )));
    }
    if play {
        let play = kit::Button::secondary("record-play-this-one", "Play this one");
        message = message.action(
            play.density(Density::Read)
                .on_click(kit::clicked(cx, |root| {
                    root.app.sessions.gv_play_this_one();
                })),
        );
    }
    if let Some(owner) = request.switch_from {
        let gone = root.app.sessions.gv_note_of(owner).is_none();
        message = message.action(
            kit::Button::secondary("record-playing", "Record active session")
                .density(Density::Read)
                .blocked(gone.then_some("Splat cannot find this note."))
                .on_click(answer(request.clone(), owner, cx)),
        );
    }
    if let Some(fight) = request.fight.filter(|_| request.switch_from.is_some()) {
        let pause = kit::Button::secondary("record-pause", "Pause fight")
            .density(Density::Read)
            .blocked(root.app.encounters.run().and_then(|run| run.close_block()));
        message = message.action(pause.on_click(cx.listener(move |root, _, window, cx| {
            let now = root.app.sessions.record_request(&root.app.processing);
            if now.as_ref() == Some(&request) {
                kit::menu::close_open_popup(window, cx);
                root.app.sessions.ask_to_record();
                super::super::run::pause_for_recording(root, fight, cx);
            }
        })));
    } else {
        let label = match request.switch_from {
            Some(_) => "Switch and record",
            None => "Start recording",
        };
        let focus = kit::focus::own_handle(&"record-start".into(), window, cx);
        if opening && request.switch_from.is_none() {
            window.focus(&focus, cx);
        }
        let session = request.session;
        message = message.action(
            kit::Button::primary("record-start", label)
                .density(Density::Read)
                .focus_handle(&focus)
                .on_click(answer(request, session, cx)),
        );
    }
    let question = div().w(theme::FORM_WIDTH).max_w_full().p(S);
    Some(question.child(message))
}

fn answer(
    request: RecordRequest,
    session: uuid::Uuid,
    cx: &Context<SplatRoot>,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    cx.listener(move |root, _, window, cx| {
        kit::menu::close_open_popup(window, cx);
        let app = &mut root.app;
        app.sessions
            .answer_record_request(&app.processing, &request, session);
        cx.notify();
    })
}

fn folder_line(root: &SplatRoot, cx: &Context<SplatRoot>) -> Option<gpui::Div> {
    let folder = root.app.sessions.recordings_folder()?;
    let copied = root.pages.sessions.copied_folder.as_ref();
    let copied = copied.and_then(kit::Copied::owner) == Some(&folder);
    let icon = if copied { icons::OK } else { icons::COPY };
    let hint = if copied { "Copied" } else { folder.as_str() }.to_owned();
    let path = kit::text::path_line(Type::Small, colors().muted, folder.clone());
    let copy = kit::IconButton::new("record-copy-folder", icon, "Copy recording folder")
        .hint(hint)
        .on_click(cx.listener(move |root, _, window, cx| {
            let copy = kit::Copied::write(folder.clone(), folder.clone(), window, cx);
            root.pages.sessions.copied_folder = Some(copy);
        }));
    let line = kit::h_flex().gap(S);
    Some(line.child(path.flex_1().min_w_0()).child(copy))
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
            Ok(parts) => {
                let hint = format!("Add the last session’s {parts} to this note.");
                summary = parts;
                button.hint(hint)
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

fn gone(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) -> AnyElement {
    let c = colors();
    let name = root.app.sessions.note_name();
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
    let scope = kit::UndoScope::new("session-gone");
    let footer = super::acts(
        root,
        "session-gone-acts",
        &scope,
        crate::sessions::page::Sessions::act_here,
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
