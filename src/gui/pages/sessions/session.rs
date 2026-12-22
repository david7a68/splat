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
    let reader = READER_MEASURE + (S + theme::HAIRLINE_WIDTH) * 2.;
    let triple = with_lookup >= reader + theme::PANEL_MIN_WIDTH + L;
    let limit = if triple {
        with_lookup.min(width)
    } else {
        width
    };
    root.app
        .sessions
        .gv_init_panel(triple || width >= reader * 2. + theme::PANEL_MIN_WIDTH / 2.);
    let (panel, shown) = root.app.sessions.gv_left_panel();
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
    let spare = (available - LIST_MEASURE - L).min(LIST_MEASURE);
    let beside = expanded && !paired && !canvas && spare >= READER_MEASURE;
    let start = offset + if beside { spare + L } else { px(0.) };
    let edge = width - start;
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
    let top = kit::v_flex().flex_none().w_full().child(toolbar);
    let content_width = if stacked { edge } else { left_width - S };
    let columns = super::Columns {
        first: if offset > px(0.) {
            content_width
        } else if beside {
            spare
        } else {
            edge
        },
        draft: start..width,
    };
    let carry = matches!(
        last.as_ref().and_then(|last| last.carry.as_ref()),
        Some(Ok(_))
    );
    let last = last.map(|last| last_time(root, last, edge, cx));
    let mut body = kit::flex_row().size_full().gap(L);
    let mut upper = None;
    if shown {
        let content = match panel {
            Panel::Compare => comparison::render(root, cx),
            Panel::Editor => left_editor(root, window, cx),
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
    let note = super::note::render(root, NoteView::Page, window, cx);
    let writing = kit::v_flex()
        .flex_1()
        .min_h_0()
        .relative()
        .gap(XS)
        .children((expanded && !beside).then(|| placement.available(&root.pages.sessions.plan)))
        .child(kit::layer::room_start(super::plan::menu_lane()))
        .children(events)
        .child(kit::layer::room_end())
        .children(upper)
        .child(div().flex_1().min_h_0().child(note));
    let draft = kit::v_flex()
        .size_full()
        .gap(XS)
        .children(last)
        .child(writing)
        .child(note_tools(root, NoteView::Page, window, cx));
    let draft = kit::Pane::new("session-draft")
        .flush()
        .fixed()
        .child(draft)
        .note_column();
    let body = body.child(draft);
    let scope = kit::UndoScope::new("session");
    let footer = messages(root, &scope, window, cx);
    let pane = kit::Pane::editor("session", &scope, top.pb(S), body).messages(footer);
    (pane.into_any_element(), columns)
}

fn left_editor(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let note = super::note::render(root, NoteView::Left, window, cx);
    let tools = super::note::handle(root, NoteView::Left).map(|left| {
        let label = source_word(&left, cx);
        kit::button::line([kit::Button::quiet("session-left-source", label)
            .name(format!("{label} in left editor"))
            .hint("Switch between Source and Formatted (Ctrl+E)")
            .density(Density::Read)
            .on_click(move |_, window, cx| {
                left.focus(window, cx);
                left.toggle_source(window, cx);
            })])
    });
    let column = kit::v_flex().size_full().gap(XS);
    let note = div().flex_1().min_h_0().child(note);
    column.child(note).children(tools).into_any_element()
}

fn source_word(editor: &kit::NoteHandle, cx: &gpui::App) -> &'static str {
    match editor.is_source(cx) {
        true => "Formatted",
        false => "Source",
    }
}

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
        let saved = crate::design::save_row::SaveWord::Saved.words();
        if status.word == saved && root.app.sessions.gv_editing_details() {
            status.word = "Note saved";
        }
        let name = match view {
            NoteView::Panel => "Notes panel state",
            _ => "Note state",
        };
        kit::target(kit::status(&kit::Status::of(&status)), name)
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
        let button = |words| kit::Button::quiet("session-source", words).density(Density::Read);
        let width = button("Formatted").width(window);
        let button = button(source_word(&editor, cx))
            .full_width()
            .hint("Switch between Source and Formatted (Ctrl+E)")
            .on_click(cx.listener(move |root, _, window, cx| {
                super::note::toggle_note_source(root, view, window, cx);
                cx.notify();
            }));
        div().flex_none().w(width).child(button)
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
            let words = match narrow_page {
                true => "Stop",
                false => "Stop recording",
            };
            let button = kit::Button::secondary("session-stop-recording", words)
                .when(narrow_page, |button| button.compact())
                .icon(icons::STOP_RECORDING);
            Some(button.name(name.clone()).hint(name).on_click(stop))
        } else {
            live.recorder.restarting().then(|| {
                kit::Button::secondary("session-cancel-restart", "Cancel restart").on_click(stop)
            })
        };
        let line = kit::h_flex().gap(S).min_w_0();
        return line.children(record_line(root, cx)).children(button);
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
        kit::Link::new("record-settings", "Recording settings").on_click(kit::clicked(cx, |root| {
            root.app.sessions.choose_recording_input()
        }))
    });
    let content = div().children(question.flatten());
    let button = kit::Button::secondary("session-record", "Record")
        .icon(icons::RECORD)
        .name("Record this session")
        .blocked(blocked);
    let popover = kit::Popover::new(RECORD_POPUP, button, content);
    kit::h_flex().gap(S).child(popover).children(settings)
}

fn record_line(root: &SplatRoot, cx: &Context<SplatRoot>) -> Option<gpui::Div> {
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
            .max_w(L * 9.)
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
    let folder = root.app.sessions.recordings_folder()?;
    let folder = kit::text::path_line(Type::Small, colors().muted, folder);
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
                root.app.sessions.asks_to_record = true;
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
                root.app.sessions.asks_to_record = true;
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
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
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
    let narrow = width < READER_MEASURE;
    let carry = last.carry.map(|carry| {
        let button = kit::Button::quiet("carry-over", "Carry over").density(Density::Read);
        let (button, parts) = match carry {
            Ok(parts) => {
                let hint = format!("Add the last session’s {parts} to this note.");
                (button.hint(hint), Some(parts))
            }
            Err(reason) => (button.blocked(Some(reason)), None),
        };
        let button = button.when(locked, |button| button.blocked(Some(super::SWITCH_BLOCKED)));
        let button = button.on_click(cx.listener(move |root, _, _, cx| {
            with_plan(root, |sessions, _, book, plan| {
                sessions.gv_carry_over(id, plan, book);
            });
            cx.notify();
        }));
        let row = kit::h_flex().gap(XS).child(button);
        let row = row.when(!narrow, Styled::flex_none);
        row.children(parts.map(|parts| kit::secondary_text(parts).min_w_0()))
    });
    let preview = (!narrow && !last.preview.is_empty()).then(|| {
        kit::text::one_line(Type::Small, colors().muted, format!("— {}", last.preview))
            .max_w(READER_MEASURE)
            .flex_1()
            .min_w_0()
            .overflow_hidden()
    });
    let words = kit::h_flex()
        .gap(XS)
        .min_w_0()
        .child(kit::secondary_text("Last time:").flex_none())
        .child(link)
        .children(preview);
    let line = match narrow {
        true => kit::v_flex(),
        false => kit::h_flex().gap_x(L),
    };
    let line = line.flex_none().w_full();
    line.child(words).children(carry).into_any_element()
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
    let editor = has_draft.then(|| super::note::render(root, NoteView::Page, window, cx));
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
