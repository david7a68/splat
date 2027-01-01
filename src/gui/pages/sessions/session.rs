//! The notebook. One panel can sit to the left of the draft. Lookup belongs
//! to the window on the right.
use super::super::timeline;
use super::recordings::open_settings;
use super::{NoteView, SessionKey, clip_status, comparison, with_plan};
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::sessions::Clip;
use crate::sessions::page::{LastTimeView, Live, Panel, RecordRequest};
use gpui::prelude::FluentBuilder as _;
use gpui::{AnyElement, Context, IntoElement, ParentElement, Pixels, Styled, Window, div, px};
use theme::{Density, L, LIST_MEASURE, READER_MEASURE, S, Type, XS, colors};

fn least_left() -> Pixels {
    super::LIST_MIN + Density::Read.control() * 2. + XS
}

/// `least`: the least width of the panel. `page`: the width that the page keeps beside it.
fn column(least: Pixels, page: Pixels, limit: Pixels) -> kit::EdgeColumn {
    let natural = ((limit - L) * 0.375).clamp(least, px(640.));
    let widths = least..=theme::PANEL_DRAG_MAX_WIDTH;
    kit::EdgeColumn::new(kit::edge::SESSIONS, kit::edge::Side::Left, natural, widths)
        .page_keeps(page)
}

pub(super) fn left_column(width: Pixels, limit: Pixels) -> kit::EdgeColumn {
    let page = (width * 0.56).min(theme::PANEL_MIN_WIDTH + L);
    column(least_left(), page.min(width - least_left()), limit)
}

fn is_narrow(width: Pixels) -> bool {
    width < theme::PANEL_MIN_WIDTH * 2. + S + L
}

fn editor_column(limit: Pixels) -> kit::EdgeColumn {
    let least = theme::PANEL_MIN_WIDTH;
    column(least + S, least + L, limit)
}

fn stacked_height(root: &SplatRoot, view: NoteView, cx: &gpui::App) -> Pixels {
    super::note::handle(root, view).map_or(Pixels::ZERO, |note| note.search(cx).stacked_height())
}

/// Keep both handles (including the caret in a second editor) without
/// exposing the last scan's list, file links or actions.
pub(super) fn offline(
    root: &mut SplatRoot,
    warning: kit::Message,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, super::Columns) {
    let paired = root.app.sessions.gv_left_panel() == (Panel::Editor, true);
    let mut columns = super::Columns::single(width);
    let mut body = kit::flex_row().size_full().gap(L);
    if paired {
        let other = left_editor(root, window, cx);
        if is_narrow(width) {
            body = body.flex_col().gap(XS).child(
                div()
                    .flex_1()
                    .flex_basis(stacked_height(root, NoteView::Left, cx))
                    .min_h_0()
                    .child(other),
            );
        } else {
            let left = editor_column(width);
            columns.first = left.width(width, cx) - S;
            columns.draft.start = columns.first + S + L;
            body = body.child(left.render(width, div().size_full().pr(S).child(other), window, cx));
        }
    }
    let note = super::note::render(root, NoteView::Page, None, window, cx).0;
    let draft = kit::v_flex()
        .min_h_0()
        .min_w_0()
        .flex_1()
        .when(paired && is_narrow(width), |pane| {
            pane.flex_basis(stacked_height(root, NoteView::Page, cx))
        })
        .child(div().flex_1().min_h_0().child(note))
        .child(note_tools(root, NoteView::Page, window, cx));
    let pane = kit::Pane::editor("session", warning, body.child(draft));
    (pane.into_any_element(), columns)
}

/// In a narrow window Events takes the place of the list of sessions.
fn toggle_events(root: &mut SplatRoot, width: Pixels) {
    let sessions = &mut root.app.sessions;
    if !sessions.agenda_open()
        && super::beside_draft(sessions) == (Panel::List, true)
        && is_narrow(width)
    {
        sessions.gv_hide_panel();
    }
    sessions.toggle_agenda();
}

fn press_events(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    toggle_events(root, root.page_width(window, cx));
    if root.app.sessions.agenda_open()
        && let Some(order) = root.app.sessions.reward_result()
    {
        kit::results::end(order, window, cx);
    }
}

/// An act that needs a row or a field of **Events** opens it first.
pub(super) fn open_events(root: &mut SplatRoot, window: &Window, cx: &gpui::App) {
    if !root.app.sessions.agenda_open() {
        toggle_events(root, root.page_width(window, cx));
    }
}

pub(super) fn render(
    root: &mut SplatRoot,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, super::Columns) {
    if root.app.sessions.gv_selected_note().is_none() {
        return (gone(root, window, cx), super::Columns::single(width));
    }
    let lookup = root.side_width(window, cx).unwrap_or_default();
    let whole = width + lookup - root.lookup_width(window, cx);
    let reader = READER_MEASURE + (S + theme::HAIRLINE_WIDTH) * 2.;
    let triple = whole >= reader + theme::PANEL_MIN_WIDTH + L;
    let limit = if triple { whole.min(width) } else { width };
    root.app
        .sessions
        .gv_init_panel(triple || width >= reader * 2. + theme::PANEL_MIN_WIDTH / 2.);
    let (panel, shown) = super::beside_draft(&root.app.sessions);
    let expanded = root.app.sessions.agenda_open();
    let narrow = is_narrow(width);
    let temporary_list = shown && panel == Panel::List && narrow;
    let paired = shown && panel == Panel::Editor;
    // Without a canvas the view is a short invitation, so it is as wide as the other views.
    let canvas = shown && panel == Panel::Canvas && !root.pages.canvas.empty_page();
    let stacked = paired && narrow;
    let left = if canvas {
        let least = least_left();
        let natural = ((width - L) / 2.).max(least);
        let (canvas, side) = (kit::edge::CANVAS, kit::edge::Side::Left);
        kit::EdgeColumn::new(canvas, side, natural, least..=width)
            .page_keeps((width - least).min(theme::PANEL_MIN_WIDTH + L))
    } else if paired && !stacked {
        editor_column(limit)
    } else {
        left_column(width, limit)
    };
    let left_width = left.width(width, cx);
    let aside = shown && !stacked;
    let offset = if aside { left_width + L } else { px(0.) };
    let available = width - offset;
    let spare = available - LIST_MEASURE - L;
    let beside = expanded && !paired && !canvas && spare >= READER_MEASURE;
    let start = offset + if beside { READER_MEASURE + L } else { px(0.) };
    let edge = width - start;
    let last = with_plan(root, |sessions, _, book, plan| {
        sessions.gv_last_time(book, plan)
    })
    .flatten();
    let (events, rows) = {
        let index = root.app.lookup.index();
        let (count, rows) = with_plan(root, |sessions, _, book, plan| {
            sessions.plan_with_count(book, plan, index.as_deref())
        })
        .unwrap_or_default();
        let events = kit::FoldHeading::new("draft-events", "Events", expanded)
            .child(kit::text::group_label("Events", count))
            .on_toggle(cx.listener(move |root, _, window, cx| {
                press_events(root, window, cx);
                cx.notify();
            }))
            .into_any_element();
        (events, rows)
    };
    // What the fields in the header say takes the place of `Last time`. The line has its room also
    // without the two, so nothing moves.
    let details = root.app.sessions.details_line(&root.app.timeline);
    let last = last.filter(|_| details.is_none());
    let carry = last.as_ref().and_then(|last| last.carry.as_ref());
    let carry = matches!(carry, Some(Ok(_)));
    // `Last time` shares the line of Events while its words fit after the buttons there.
    let inset = kit::note_editor::frame_inset();
    let before = L * if aside { 12. } else { 23. };
    let shares = available - before >= theme::PANEL_MIN_WIDTH;
    let room = if shares {
        available - before
    } else {
        edge - inset
    };
    let details = details.map(|line| {
        let ink = match line {
            Ok(_) => colors().muted,
            Err(_) => colors().result.warning,
        };
        let words = line.unwrap_or_else(str::to_owned);
        kit::text::one_line(Type::Small, ink, words)
    });
    // The panel beside the draft can show that session, with its name.
    let compares = shown && panel == Panel::Compare;
    let last = last.map(|last| {
        let named = !(compares && comparison::showing(root, last.id));
        last_time(root, last, (room, named), cx)
    });
    let line = kit::h_flex().min_h(Density::Read.control());
    // When there is a column beside the note, the result belongs in that column.
    let in_header = expanded && !shown && !beside && last.is_none() && details.is_none();
    let line = line
        .flex_1()
        .min_w_0()
        .when(in_header, |line| {
            line.relative().child(kit::results::spare_line())
        })
        .children(last)
        .children(details);
    let mut line = Some(line);
    let recordings = recordings_button(root, cx);
    let toolbar = kit::wrapping_row()
        .gap_x(S)
        .gap_y(XS)
        .flex_none()
        .min_h(Density::Scan.control())
        .child(
            kit::h_flex()
                .flex_none()
                .min_w((offset + inset - S).max(px(0.)))
                .child(super::selector::render(root, panel, shown, cx)),
        )
        .child(events)
        .children(recordings)
        .children(line.take_if(|_| shares));
    let top = kit::v_flex().flex_none().w_full().child(toolbar);
    let content_width = if stacked { edge } else { left_width - S };
    let plan_width = if beside { READER_MEASURE } else { edge };
    let columns = super::Columns {
        first: if aside { content_width } else { plan_width },
        draft: start..width,
    };
    let mut body = kit::flex_row().size_full().gap(L);
    let mut upper = None;
    if shown {
        let content = match panel {
            Panel::Compare => comparison::render(root, content_width, cx),
            Panel::Editor => left_editor(root, window, cx),
            Panel::Outline => super::planner::outline(root, cx),
            Panel::Canvas => crate::gui::pages::canvas::render(root, content_width, window, cx),
            Panel::Recordings => super::recordings::render(root, content_width, window, cx),
            Panel::List => super::list::render(root, temporary_list, cx),
        };
        if stacked {
            // The upper editor's source button is inside its share. The other
            // editor's tools are below the stack. Leave both a line to write on
            // even with two Replace bars and the party visible.
            let height = stacked_height(root, NoteView::Left, cx);
            let height = if height > Pixels::ZERO {
                height + Density::Read.control() + XS
            } else {
                height
            };
            upper = Some(div().flex_1().flex_basis(height).min_h_0().child(content));
        } else {
            body =
                body.child(left.render(width, div().size_full().pr(S).child(content), window, cx));
        }
    }
    let mut plan =
        expanded.then(|| super::plan::render(root, &rows, carry, plan_width, window, cx));
    if let Some(plan) = plan.take_if(|_| beside) {
        body = body.child(
            div()
                .w(READER_MEASURE)
                .flex_none()
                .h_full()
                .relative()
                .child(kit::layer::room_start(super::plan::menu_lane()))
                .child(plan.beside(&root.pages.sessions.plan.scroll))
                .child(kit::layer::room_end()),
        );
    }
    // The rows and the note are one page under the Add strip.
    let (head, lines) = plan.map(|plan| (plan.head, plan.rows)).unzip();
    // Closed, Events keeps its Add strip at the same place.
    let head = match expanded {
        true => head,
        false => Some(super::plan::head(root, &rows, None, plan_width, window, cx)),
    };
    let above = lines.map_or_else(div, |rows| rows.pb(theme::M));
    let note = super::note::render(root, NoteView::Page, Some(above), window, cx).0;
    let lower = div().flex_1().min_h_0().when(stacked, |pane| {
        pane.flex_basis(stacked_height(root, NoteView::Page, cx))
    });
    let strip_gap = super::plan::strip_gap(plan_width);
    let writing = kit::v_flex()
        .flex_1()
        .min_h_0()
        .relative()
        .gap(strip_gap)
        .children(upper)
        .child(kit::layer::room_start(super::plan::menu_lane()))
        .children(head)
        .child(kit::layer::room_end())
        .child(lower.child(note));
    // The next recording or planned fight can be anywhere in the left column.
    let list = aside && panel == Panel::Recordings || beside && !aside;
    let draft = kit::v_flex()
        .size_full()
        .when(list, |draft| {
            draft.relative().child(kit::results::prefer_column())
        })
        .children(line.map(|line| {
            kit::flex_row()
                .flex_none()
                .pl(inset)
                .mb(strip_gap)
                .child(line)
        }))
        .child(writing)
        .child(note_tools(root, NoteView::Page, window, cx).mt(XS));
    let draft = kit::Pane::new("session-draft")
        .fixed()
        .child(draft)
        .note_column();
    let body = body.child(draft);
    let footer = messages(root, cx);
    let pane = kit::Pane::editor("session", top.pb(S), body).messages(footer);
    (pane.into_any_element(), columns)
}

fn recordings_button(root: &SplatRoot, cx: &Context<SplatRoot>) -> Option<kit::Button> {
    let count = root.app.sessions.recordings.len();
    let words = crate::design::count(count, "recording", "recordings");
    let button = kit::Button::quiet("open-recordings", words)
        .hint("Open recordings")
        .density(Density::Read)
        .on_click(kit::clicked(cx, |root| {
            root.app.sessions.reading = None;
            root.app.sessions.gv_choose_panel(Panel::Recordings)
        }));
    (count > 0).then_some(button)
}

fn left_editor(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let note = super::note::render(root, NoteView::Left, None, window, cx).0;
    let tools = super::note::handle(root, NoteView::Left).map(|left| {
        let label = source_word(&left, cx);
        kit::button::line([kit::Button::quiet("session-left-source", label)
            .name(format!("{label} in left editor"))
            .hint("Switch between Markdown and Formatted (Ctrl+E)")
            .density(Density::Read)
            .on_click(move |_, window, cx| {
                left.focus(window, cx);
                left.toggle_source(window, cx);
            })])
        .relative()
        .child(kit::results::keep_tools_clear())
    });
    let column = kit::v_flex().size_full().gap(XS);
    let note = div().flex_1().min_h_0().child(note);
    column.child(note).children(tools).into_any_element()
}

pub(super) fn source_word(editor: &kit::NoteHandle, cx: &gpui::App) -> &'static str {
    match editor.is_source(cx) {
        true => "Formatted",
        false => "Markdown",
    }
}

fn messages(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Vec<AnyElement> {
    let sessions = &mut root.app.sessions;
    let elsewhere = sessions.events_go_elsewhere().map(|words| {
        let message = kit::Message::new(kit::Tone::Info, words);
        let target = sessions.gv_list_playing();
        let Some((id, name)) = target.zip(sessions.added_to_name(target)) else {
            return message;
        };
        let open = kit::Button::secondary("session-open-played", format!("Open {name}"));
        message.action(
            open.density(Density::Read)
                .blocked(sessions.others_wait())
                .on_click(kit::clicked(cx, move |root| super::choose_draft(root, id))),
        )
    });
    let plan = sessions.agenda_open();
    let elsewhere = elsewhere.map(IntoElement::into_any_element);
    let mut rows = Vec::from_iter(elsewhere);
    if plan {
        rows.extend(super::plan::results(root, cx));
        return rows;
    }
    let act = root.app.sessions.event_act;
    rows.extend(timeline::acts(
        "session-timeline-acts",
        act.and_then(|id| root.app.timeline.act(id)),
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
        if status.word == crate::design::SaveWord::Saved.words()
            && root.app.sessions.gv_editing_details()
        {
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
            .hint("Switch between Markdown and Formatted (Ctrl+E)")
            .on_click(cx.listener(move |root, _, window, cx| {
                super::note::toggle_note_source(root, view, window, cx);
                cx.notify();
            }));
        div().flex_none().w(width).child(button)
    });
    kit::h_flex()
        .relative()
        .child(kit::results::keep_tools_clear())
        .flex_none()
        .pl(match view {
            NoteView::Page => kit::note_editor::frame_inset(),
            _ => theme::HAIRLINE_WIDTH,
        })
        .gap(S)
        .child(div().flex_1().whitespace_nowrap().children(status))
        .children(menu)
        .children(source)
}

const RECORD_POPUP: &str = "record-consent";

/// The question before a recording is open, or opens in this frame.
pub(super) fn asks_to_record(root: &SplatRoot, window: &Window, cx: &gpui::App) -> bool {
    root.app.sessions.asks_to_record || kit::menu::is_open(&RECORD_POPUP.into(), window, cx)
}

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
            let button = kit::Button::quiet("session-stop-recording", words)
                .when(narrow_page, |button| button.compact())
                .icon(icons::STOP_RECORDING);
            Some(button.name(name.clone()).hint(name).on_click(stop))
        } else {
            live.recorder.restarting().then(|| {
                kit::Button::quiet("session-cancel-restart", "Cancel restart").on_click(stop)
            })
        };
        let line = kit::h_flex().gap(S).min_w_0();
        return line.children(record_line(root, cx)).children(button);
    }
    if std::mem::take(&mut root.app.sessions.asks_to_record) {
        kit::menu::open_popup(RECORD_POPUP, window, cx);
    }
    let open = kit::menu::is_open(&RECORD_POPUP.into(), window, cx);
    let question = open.then(|| record_question(root, cx));
    let (blocked, settings) = root.app.sessions.record_status(&root.app.processing);
    let settings = settings.then(|| {
        let link = kit::Link::new("record-settings", "Recording settings");
        link.on_click(kit::clicked(cx, open_settings))
    });
    let content = div().children(question.flatten());
    let button = kit::Button::quiet("session-record", "Record")
        .icon(icons::RECORD)
        .name("Record this session")
        .blocked(blocked);
    let popover = kit::MenuButton::popover(RECORD_POPUP, button, content);
    kit::h_flex().gap(S).child(popover).children(settings)
}

fn record_line(root: &SplatRoot, cx: &Context<SplatRoot>) -> Option<gpui::Div> {
    let sessions = &root.app.sessions;
    let live = sessions.live.as_ref()?;
    let (clip, words) = sessions.clip_line()?;
    let status = clip_status(clip);
    let detail = sessions.microphone_words()?;
    let change = (clip == Clip::Silent && root.app.processing.can_choose_input()).then(|| {
        kit::Button::quiet("session-check-input", "Change input")
            .density(Density::Read)
            .on_click(kit::clicked(cx, open_settings))
    });
    let owner = (sessions.gv_selected() != Some(live.session)).then(|| live.label.clone());
    let owner =
        owner.map(|label| kit::text::one_line(Type::Small, colors().muted, label).max_w(L * 9.));
    let icon = status.icon_color.unwrap_or(status.color);
    let status = kit::h_flex()
        .gap(XS)
        .child(kit::icon(clip.status().icon, Type::Strong, icon))
        .child(kit::text(Type::Strong, status.color, words));
    Some(
        kit::wrapping_row()
            .gap(S)
            .child(status)
            .children(owner)
            .child(kit::secondary_text(detail))
            .children(change),
    )
}

/// The first control has the keyboard, and it records nothing: Enter twice on Record is safe.
fn consent(tone: kit::Tone, words: String, cx: &Context<SplatRoot>) -> kit::Message {
    kit::Message::new(tone, words).action(
        kit::Button::secondary("record-not-now", "Not now")
            .density(Density::Read)
            .on_click(cx.listener(|_, _, window, cx| {
                kit::menu::close_open_popup(window, cx);
                cx.notify();
            })),
    )
}

fn question(message: kit::Message) -> gpui::Div {
    div().w(theme::FORM_WIDTH).max_w_full().p(S).child(message)
}

/// Both the stalled row and the banner ask before stopping the old file and opening another.
pub(super) fn restart(
    root: &SplatRoot,
    live: &Live,
    menu: &'static str,
    button: kit::Button,
    cx: &Context<SplatRoot>,
) -> kit::MenuButton {
    let path = live.recorder.path().to_owned();
    let input = root.app.processing.in_use().input.clone();
    let words = live.restart_question(&root.app.processing);
    let start = kit::Button::primary("record-restart", "Start recording")
        .density(Density::Read)
        .on_click(cx.listener(move |root, _, window, cx| {
            kit::menu::close_open_popup(window, cx);
            let app = &mut root.app;
            if app
                .sessions
                .live
                .as_ref()
                .is_some_and(|live| live.recorder.path() == path)
                && app.processing.in_use().input == input
            {
                app.sessions.record_again(&app.processing, &root.ctx);
            }
            cx.notify();
        }));
    let message = consent(kit::Tone::Warning, words, cx).action(start);
    kit::MenuButton::popover(menu, button, question(message))
}

fn record_question(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Option<gpui::Div> {
    let settings = &root.app.processing;
    let sessions = &mut root.app.sessions;
    let request = sessions.record_request(settings)?;
    let dated = sessions.played_on(request.session, &root.app.timeline);
    let words = sessions.record_question(&request, dated, settings)?;
    let tone = match request.switch_from.is_some() || dated.is_some() {
        true => kit::Tone::Warning,
        false => kit::Tone::Info,
    };
    let mut message = consent(tone, words, cx);
    if settings.can_choose_input() {
        let change = kit::Button::quiet("record-change-input", "Change input");
        message = message.action(change.density(Density::Read).on_click(cx.listener(
            |root, _, window, cx| {
                kit::menu::close_open_popup(window, cx);
                root.app.sessions.asks_to_record = true;
                open_settings(root);
                cx.notify();
            },
        )));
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
        let session = request.session;
        message = message.action(
            kit::Button::primary("record-start", label)
                .density(Density::Read)
                .blocked(root.app.sessions.session_use_blocked(session))
                .on_click(answer(request, session, cx)),
        );
    }
    Some(question(message))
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
    let new = matches!(super::content(&root.app.sessions), super::Content::New);
    if root.modal_open(window, cx) || !(new || root.app.sessions.panel_available()) {
        return;
    }
    match action {
        SessionKey::Draft | SessionKey::Events if new => return,
        SessionKey::Draft => kit::picker::open(super::header::PICKER, window, cx),
        SessionKey::Events => {
            press_events(root, window, cx);
            if root.app.sessions.agenda_open() {
                kit::pane_step::walks(window, cx);
                kit::pane_step::request("plan-add-fight-button".into(), window, cx);
            } else {
                root.app.sessions.gv_focus_words();
                if let Some(note) = super::note::handle(root, NoteView::Page) {
                    note.show_caret(window, cx);
                }
            }
        }
        SessionKey::Compare | SessionKey::Older | SessionKey::Newer
            if comparison::available(root) =>
        {
            if !new {
                root.app.sessions.gv_choose_panel(Panel::Compare);
            }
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
    (width, named): (Pixels, bool),
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let id = last.id;
    let label = last.label;
    let locked = super::locked(root);
    let link = if locked.is_some() {
        kit::Button::quiet("last-time-link", label.clone())
            .density(Density::Read)
            .fit()
            .blocked(locked)
            .into_any_element()
    } else {
        kit::Link::object("last-time-link", label.clone(), None)
            .cut()
            .hint(last.full)
            .on_click(kit::clicked(cx, move |root| super::choose_draft(root, id)))
            .into_any_element()
    };
    let narrow = width < READER_MEASURE;
    let two_lines = width < theme::PANEL_MIN_WIDTH;
    let carry = last.carry.map(|carry| {
        let button = kit::Button::quiet("carry-over", "Carry over").density(Density::Read);
        let (button, parts) = match carry {
            Ok(parts) => {
                let mut hint = format!("Add the last session’s {parts} to this note.");
                if let Some(why) = &last.carry_warning {
                    hint.push(' ');
                    hint.push_str(why);
                }
                (button.hint(hint), Some(parts))
            }
            Err(reason) => (button.blocked(Some(reason)), None),
        };
        let button = button.when(locked.is_some(), |button| button.blocked(locked));
        let button = button.on_click(cx.listener(move |root, _, _, cx| {
            with_plan(root, |sessions, _, book, plan| {
                sessions.gv_carry_over(id, plan, book);
            });
            cx.notify();
        }));
        // The button's hint names the parts too.
        let parts = parts.filter(|_| !narrow).map(kit::secondary_text);
        kit::h_flex()
            .flex_none()
            .gap(XS)
            .map(|row| match two_lines || !named {
                true => row.child(kit::button::line([button])),
                false => row.child(button),
            })
            .children(parts)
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
    let line = match two_lines {
        true => kit::v_flex(),
        false => kit::h_flex().gap_x(if narrow { S } else { L }),
    };
    let line = line.flex_1().min_w_0();
    // Two lines keep the room of the first, so the note does not move with the panel.
    let words = match named {
        true => Some(words),
        false => two_lines.then(|| kit::h_flex().h(theme::MIN_TARGET)),
    };
    let line = line.children(words).children(carry);
    let Some(why) = last.carry_warning else {
        return line;
    };
    kit::v_flex()
        .flex_1()
        .min_w_0()
        .child(line)
        .child(kit::text::one_line(
            Type::Small,
            colors().result.warning,
            why,
        ))
}

fn gone(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) -> AnyElement {
    let c = colors();
    let mut resume = super::planner::resume_message(root, cx);
    let sessions = &root.app.sessions;
    let name = sessions.note_name();
    let status = sessions.gv_note_status();
    let status = status.map(|status| kit::status(&kit::Status::of(&status)));
    let has_draft = sessions.gv_has_draft();
    // The offer to resume names its own session and says the same.
    let offered = sessions.resume_offer().map(|offer| offer.session);
    let missing = sessions.gv_selected().filter(|_| !has_draft);
    let message = missing.map(|id| {
        let message = resume.take_if(|_| offered == Some(id)).unwrap_or_else(|| {
            let name = sessions.gv_name_of(id).map(|name| format!("“{name}”"));
            let name = name.unwrap_or_else(|| "this session".to_owned());
            let words = format!("Splat cannot find the note of {name}.");
            kit::Message::new(kit::Tone::Warning, words)
        });
        let Some(folder) = sessions.note_folder() else {
            return message;
        };
        let words = sessions.restore_note_advice();
        let open = kit::OpenFile::Folder(folder.to_owned()).link("restore-session-folder");
        let back = kit::Button::secondary("restore-session-back", "Back to DM screen")
            .icon(icons::HISTORY_BACK)
            .density(Density::Read)
            .on_click(cx.listener(|root, _, _, cx| root.show_page(crate::Page::Screen, cx)));
        message
            .detail(kit::body_text(words))
            .action(open)
            .action(back)
    });
    let title = kit::wrapping_row()
        .gap_x(L)
        .gap_y(XS)
        .flex_1()
        .children(name.map(|name| kit::text(Type::Title, c.text, name)))
        .children(status)
        .children(message)
        .children(resume);
    let editor = has_draft.then(|| super::note::render(root, NoteView::Page, None, window, cx).0);
    let header = kit::h_flex().min_h(Density::Scan.control()).child(title);
    let body = div().size_full().children(editor);
    kit::Pane::editor("session-gone", header, body).into_any_element()
}
