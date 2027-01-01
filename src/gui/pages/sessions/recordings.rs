//! The recordings of the open session: a row for each, its marked events, and the text it made.
use super::id;
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::processing::{Replace, without_retry_advice};
use crate::sessions::page::{Reading, ReadingScroll, recording_destination};
use crate::sessions::{Clip, Made, Recording, Suggestion};
use gpui::{
    AnyElement, App, ClickEvent, Context, ElementId, IntoElement, ParentElement, Styled, Window,
    div, prelude::*,
};
use std::path::{Path, PathBuf};
use std::slice::from_ref;
use std::sync::Arc;
use theme::{Density, L, LIST_MEASURE, READER_MEASURE, S, Type, XS, colors};

const ON_TIMELINE: &str = "On the Timeline";

pub(crate) fn clip_status(clip: Clip) -> kit::Status {
    let status = kit::Status::of(&clip.status());
    match clip {
        Clip::Recording => status.icon_color(colors().recording),
        _ => status,
    }
}

fn on(
    cx: &Context<SplatRoot>,
    path: &Path,
    act: impl Fn(&mut SplatRoot, &Path) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let path = path.to_owned();
    kit::clicked(cx, move |root| act(root, &path))
}

pub(super) fn open_settings(root: &mut SplatRoot) {
    root.app.open_recording_settings(None);
}

fn preview_button(key: &str, cx: &Context<SplatRoot>) -> kit::Button {
    kit::Button::quiet(id(format!("preview-{key}")), "Preview notes and events")
        .density(Density::Read)
        .fit()
        .flush()
        .on_click(kit::clicked(cx, |root| {
            let app = &mut root.app;
            if let Some((_, words)) = app.sessions.processing_context(&app.timeline) {
                root.pages.sessions.recording_preview = Some(words.into());
            }
        }))
}

pub(crate) fn preview_dialog(
    root: &mut SplatRoot,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let words = root.pages.sessions.recording_preview.clone()?;
    let close = |root: &mut SplatRoot| root.pages.sessions.recording_preview = None;
    Some(
        kit::Dialog::new("processing-preview", "Current draft and events")
            .wide(READER_MEASURE)
            .child(kit::help(
                "Processing would send this text now. It leaves out Secrets and clues.",
            ))
            .child(kit::body_text(words))
            .action(
                kit::Button::secondary("close-processing-preview", "Close preview")
                    .on_click(kit::clicked(cx, close)),
            )
            .on_escape(kit::on_act(cx, close))
            .present(window, cx),
    )
}

pub(super) fn render(
    root: &mut SplatRoot,
    width: gpui::Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    if root.app.sessions.reading.is_some() {
        return reading(root, width, window, cx).unwrap_or_else(|| div().into_any_element());
    }
    let asks = super::session::asks_to_record(root, window, cx);
    let sessions = &mut root.app.sessions;
    let error = sessions.recordings_error.clone();
    if sessions.recordings.is_empty() && error.is_none() {
        return empty(root, cx);
    }
    // A partial list may not include the requested recording yet. Keep it for Retry.
    let reveal = sessions
        .reveal_recording
        .take_if(|path| error.is_none() || sessions.recordings.iter().any(|row| row.path == *path));
    let rows = sessions.recordings.clone();
    let settings = &root.app.processing;
    let quiet = sessions.stalled_elsewhere().is_some()
        || sessions.notices_elsewhere().next().is_some()
        || asks;
    let recovered = rows.iter().position(|row| sessions.recovers(&row.path));
    let ready = |row: &Recording| {
        !row.has(Made::Summary) && sessions.processing_blocked(row, settings).is_none()
    };
    let primary = recovered
        .or_else(|| rows.iter().position(ready))
        .filter(|_| !quiet);
    let action_width = action_width(width, window);
    let seen = sessions.recording_rows.clone();
    let mut column = kit::v_flex()
        .max_w(LIST_MEASURE)
        .pr(theme::M)
        .child(kit::on_prepaint(move |_, _, _| seen.borrow_mut().clear()));
    if let Some(words) = error {
        let retry = kit::Button::secondary("retry-recordings", "Retry")
            .on_click(kit::clicked(cx, |root| {
                root.app.sessions.refresh_recordings()
            }));
        column = column.child(kit::Message::new(kit::Tone::Error, words).action(retry));
    }
    for (at, recording) in rows.iter().enumerate() {
        let reveal = reveal.as_ref() == Some(&recording.path);
        let primary = primary == Some(at);
        column = column.child(row(
            root,
            recording,
            primary,
            reveal,
            action_width,
            window,
            cx,
        ));
    }
    kit::scroll_column("session-recordings", column).into_any_element()
}

fn action_width(width: gpui::Pixels, window: &Window) -> gpui::Pixels {
    let label_width = kit::measure::width(window, Type::Small, ON_TIMELINE)
        + kit::measure::icon_width(window, Type::Small, icons::OK)
        + XS * 3.0;
    label_width.max((width * 0.4).min(theme::PANEL_MIN_WIDTH / 2.))
}

fn empty(root: &SplatRoot, cx: &Context<SplatRoot>) -> AnyElement {
    let sessions = &root.app.sessions;
    let missing = sessions
        .notices_elsewhere()
        .any(|notice| notice.missing() && Some(notice.session) == sessions.gv_selected());
    let (words, settings) = match &sessions.live {
        Some(live) if Some(live.session) == sessions.gv_selected() => {
            let words = "The recorder is starting. Its file appears here in a moment.";
            (words.to_owned(), false)
        }
        Some(live) => (format!("Recording “{}” now.", live.label), false),
        None if missing => (
            "Check the Recordings folder for moved files.".to_owned(),
            false,
        ),
        None => {
            let (blocked, settings) = sessions.record_status(&root.app.processing);
            let words = blocked.unwrap_or_else(|| "Choose Record to start.".to_owned());
            (words, settings)
        }
    };
    let action = settings.then(|| {
        kit::Button::quiet("recordings-open-settings", "Open Settings")
            .on_click(kit::clicked(cx, open_settings))
    });
    let title = if missing {
        "No recordings found"
    } else {
        "No audio yet"
    };
    let state = kit::empty_state(icons::RECORD, title, words, action);
    div().pt(theme::M).child(state).into_any_element()
}

fn open_audio(
    cx: &Context<SplatRoot>,
    path: PathBuf,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    cx.listener(move |root, _, _, cx| {
        if root.app.sessions.can_open_audio(&path) {
            root.open_file(&kit::OpenFile::Show(path.clone()), cx);
        } else {
            cx.notify();
        }
    })
}

fn row(
    root: &SplatRoot,
    recording: &Recording,
    primary: bool,
    reveal: bool,
    action_width: gpui::Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let sessions = &root.app.sessions;
    let path = &recording.path;
    let key = path.display().to_string();
    let live = sessions.live.as_ref();
    let live = live.filter(|live| live.recorder.path() == path);
    let clip = sessions.clip_of(recording);
    let status = clip_status(clip);
    let icon = live.map(|_| {
        let color = status.icon_color.unwrap_or(status.color);
        kit::icon(clip.status().icon, Type::Strong, color)
    });
    let title = kit::text(Type::Strong, c.text, recording.title.clone());
    let head = kit::h_flex()
        .gap(L)
        .min_h(Density::Read.control())
        .children(icon)
        .child(title.min_w_0().flex_1())
        .child(menu(root, recording, live.is_some(), &key, cx));
    let mut column = kit::v_flex().gap(XS).child(head);
    let sentence = |words: String| kit::secondary_text(words).max_w(READER_MEASURE);
    let job = sessions.job_of(path);
    let finished = live.is_none() && job.is_none();
    let stalled = clip == Clip::NotSaving;
    let recovers = sessions.recovers(path);
    let missing_input = root.app.processing.input_missing() || recording.missing_input();
    let block = sessions.processing_blocked(recording, &root.app.processing);
    if let Some(live) = live.filter(|_| stalled) {
        column = column.child(sentence(format!(
            "Splat stopped saving audio after {}. What was saved is kept. {}",
            live.length(),
            (root.app.processing.ready_recorder().err())
                .unwrap_or("Record again starts a new file.")
        )));
    } else if live.is_none() {
        column = column.child(kit::secondary_text(recording.size()));
    }
    if let Some(job) = job.filter(|_| live.is_none()) {
        let words = format!("Processing · {}", job.progress.words());
        let busy = kit::Status::new(icons::BUSY, words, c.connection.busy);
        column = column.child(kit::status(&busy));
        column = column.child(if job.cancelling() {
            kit::secondary_text("Cancelling. This ends after the current step.").into_any_element()
        } else {
            let cancel = kit::Button::quiet(id(format!("recording-cancel-{key}")), "Cancel")
                .name("Cancel processing")
                .density(Density::Read)
                .on_click(kit::clicked(cx, |root| {
                    root.app.sessions.cancel_processing()
                }));
            kit::button::flush_line([cancel]).into_any_element()
        });
    }
    if finished {
        column = column.child(kit::status(&status));
        let reason = recording.reason().map(|words| match block {
            Some(_) => without_retry_advice(words),
            None => words.to_owned(),
        });
        let notes = reason.into_iter().chain(recording.warning.clone());
        column = column.children(notes.map(sentence));
    }
    if !recording.made.is_empty() {
        let read = |made: Made| {
            on(cx, path, move |root, path| {
                root.app.sessions.read_made(path, made)
            })
        };
        // The summary and the best transcript. The others are steps on the way to them.
        let (main, steps): (Vec<_>, Vec<_>) =
            (recording.made.iter().copied()).partition(|made| recording.is_result(*made));
        let views = main.into_iter().map(|made| {
            let link = id(format!("recording-read-{key}-{}", made as usize));
            kit::Link::new(link, made.word())
                .wrap()
                .hint(format!("Read this for {}", recording.name))
                .on_click(read(made))
        });
        let button = id(format!("recording-files-{key}"));
        let button = kit::Button::quiet(button, "Working files")
            .name(format!("Working files of {}", recording.name))
            .density(Density::Read)
            .icon_after(icons::DOWN);
        let menu = kit::MenuButton::new(id(format!("recording-files-menu-{key}")), button);
        let menu = (!steps.is_empty()).then(|| {
            let item = |made: Made| kit::MenuItem::new(made.word()).on_click(read(made));
            steps
                .into_iter()
                .map(item)
                .fold(menu, kit::MenuButton::item)
        });
        let views = kit::wrapping_row().gap_x(S).children(views).children(menu);
        column = column.child(views);
    }
    let button_id = |words: &str| id(format!("recording-{words}-{key}"));
    let button = |words: &'static str, primary| {
        kit::Button::primary_when(primary, button_id(words), words)
            .name(format!("{words}: {}", recording.name))
            .fit()
            .density(Density::Read)
    };
    let mut line: Vec<AnyElement> = Vec::new();
    let mut why = None;
    if recovers && (stalled || finished) {
        let blocked = match stalled {
            true => (root.app.processing.ready_recorder().err()).map(str::to_owned),
            false => sessions.record_blocked(&root.app.processing),
        };
        let choose = missing_input || stalled && blocked.is_some();
        if choose {
            let choose = button("Choose an input", primary);
            let choose = choose.on_click(kit::clicked(cx, open_settings));
            line.push(choose.into_any_element());
        }
        if !stalled || blocked.is_none() {
            let again = button("Record again", primary && !choose && blocked.is_none());
            why = blocked.clone();
            let again = again.blocked(blocked);
            line.push(match live {
                Some(live) => super::session::restart(root, live, "record-again", again, cx)
                    .into_any_element(),
                None => again
                    .on_click(kit::clicked(cx, |root| {
                        root.app.sessions.asks_to_record = true
                    }))
                    .into_any_element(),
            });
        }
    }
    let question = sessions
        .confirm_again
        .as_ref()
        .filter(|replace| replace.recording() == path);
    let mut details = None;
    if finished && recording.can_continue() {
        let words = match recording.clip {
            Clip::Failed | Clip::Cancelled => "Continue processing",
            _ if recording.has(Made::Transcript) => "Continue processing",
            _ => "Process",
        };
        let blocked = block.as_ref().map(|(words, _)| words.clone());
        let focus = kit::focus::own_handle(&button_id(words), window, cx);
        let process = button(words, primary && !recovers && block.is_none()).track(&focus);
        let press = process_press(recording.clone(), None, cx);
        let process = process.blocked(blocked.clone()).on_click(press);
        line.push(process.into_any_element());
        why = why.or(blocked);
        if block.is_none() && question.is_none() {
            let to = recording_destination(&root.app.processing, recording);
            let words = format!("{to}\nAllow several minutes. You can keep working.");
            let name = format!("Processing details: {}", recording.name);
            let show = kit::focus::due(&focus, window, cx);
            let disclosure = kit::target(kit::help(words), name);
            let preview = preview_button(&key, cx);
            let destination = kit::v_flex()
                .relative()
                .gap(XS)
                .child(disclosure)
                .child(preview);
            details = Some(destination.children(show.then(|| {
                kit::on_prepaint(|mut bounds, window, cx| {
                    // Reveal Process, both recipients and Preview in one move.
                    let above = Density::Read.control() + XS;
                    bounds.origin.y -= above;
                    bounds.size.height += above;
                    // Include the surrounding gap so rounding at fractional zoom
                    // cannot leave either button across the edge of the view.
                    kit::reveal::ask(bounds.dilate(XS), kit::reveal::Align::Least, window, cx);
                })
            })));
        }
    }
    if let Some(link) = block.and_then(|(_, link)| link) {
        let words = link.words.clone();
        let link = kit::Link::new(id(format!("recording-reason-{key}")), words)
            .small()
            .wrap()
            .on_click(kit::clicked(cx, move |root| {
                root.app.open_recording_settings(Some(link.clone()))
            }));
        line.push(link.into_any_element());
    } else if let Some(why) = why {
        line.push(kit::target(kit::secondary_text(why.clone()), why).into_any_element());
    }
    if !line.is_empty() {
        column = column.child(kit::wrapping_row().gap(S).children(line));
    }
    // The list and the banner read the previous frame. Measure through the controls,
    // leaving out the disclosure and the events, which may be longer than the view.
    let seen = sessions.recording_rows.clone();
    let before = seen.borrow().contains(path);
    let watched = path.clone();
    let watch = kit::on_prepaint(move |bounds, window, _| {
        let shown = kit::fully_visible(bounds, window);
        if shown {
            seen.borrow_mut().insert(watched);
        }
        if shown != before {
            kit::refresh_next_frame(window);
        }
    });
    column = kit::v_flex()
        .gap(XS)
        .pt(S)
        // Reveal from the row's top padding. Aligning the title itself can
        // leave its first device pixel above the view after a fractional scroll.
        .children(reveal.then(|| kit::reveal::reveal(kit::reveal::Align::Top)))
        .child(column.relative().child(watch))
        .children(details);
    if let Some(shown) = question {
        let words = sessions.replace_question(shown, &root.app.processing);
        let safe = not_now_id(path);
        let focus = kit::focus::own_handle(&safe, window, cx);
        let not_now = kit::Button::secondary(safe, "Not now")
            .track(&focus)
            .always_show_focus()
            .density(Density::Read)
            .on_click(kit::clicked(cx, |root| {
                root.app.sessions.confirm_again = None;
            }));
        let replace = id(format!("recording-replace-{key}"));
        let replace = kit::Button::destructive(replace, "Replace the results")
            .density(Density::Read)
            .on_click(process_press(recording.clone(), Some(shown.clone()), cx));
        let message = kit::Message::new(kit::Tone::Info, words)
            .detail(preview_button(&key, cx))
            .action(not_now)
            .action(replace);
        let reveal = kit::on_prepaint(move |bounds, window, cx| {
            if kit::focus::due(&focus, window, cx) {
                // Scrolling the row out of view can bring its banner back below the list.
                let align = if kit::fully_visible(bounds, window) {
                    kit::reveal::Align::Least
                } else {
                    kit::reveal::Align::Top
                };
                kit::reveal::ask(bounds, align, window, cx);
            }
        });
        column = column.child(
            div()
                .relative()
                .max_w(READER_MEASURE)
                .child(message)
                .child(kit::results::keep_clear())
                .child(reveal),
        );
    }
    let marked = !recording.markers.is_empty();
    if marked {
        column = markers(column, root, recording, action_width, cx);
    }
    column
        .pb(S)
        .when(!marked, |column| {
            column
                .border_b(theme::HAIRLINE_WIDTH)
                .border_color(c.hairline)
        })
        .into_any_element()
}

fn not_now_id(path: &Path) -> ElementId {
    id(format!("recording-not-now-{}", path.display()))
}

fn process_press(
    shown: Recording,
    replace: Option<Replace>,
    cx: &Context<SplatRoot>,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    cx.listener(move |root, _, window, cx| {
        let (app, replace) = (&mut root.app, replace.clone());
        let (sessions, book) = (&mut app.sessions, &app.timeline);
        sessions.process_recording(&root.ctx, &shown, replace, &app.processing, book);
        if sessions
            .confirm_again
            .as_ref()
            .is_some_and(|question| question.recording() == shown.path)
        {
            kit::pane_step::request(not_now_id(&shown.path), window, cx);
        }
        cx.notify();
    })
}

fn menu(
    root: &SplatRoot,
    recording: &Recording,
    live: bool,
    key: &str,
    cx: &Context<SplatRoot>,
) -> kit::MenuButton {
    let sessions = &root.app.sessions;
    let path = &recording.path;
    let mut menu = kit::MenuButton::more(
        id(format!("recording-menu-{key}")),
        id(format!("recording-menu-button-{key}")),
        &recording.title,
    );
    if sessions.can_open_audio(path) {
        menu = menu.item(kit::MenuItem::new("Open audio").on_click(open_audio(cx, path.clone())));
    }
    if !live {
        let audio = path.clone();
        let show = cx.listener(move |root, _, _, cx| show_in_folder(root, &audio, cx));
        menu = menu.item(kit::MenuItem::new("Show in folder").on_click(show));
    }
    if recording.has(Made::Summary) {
        let blocked = sessions.processing_blocked(recording, &root.app.processing);
        let path = path.clone();
        menu = menu.item(
            kit::MenuItem::new("Process again…")
                .blocked(blocked.map(|(words, _)| words))
                .on_click(cx.listener(move |root, _, window, cx| {
                    root.app.sessions.confirm_again = Some(Replace::of(&path));
                    kit::pane_step::request(not_now_id(&path), window, cx);
                    cx.notify();
                })),
        );
    }
    menu.item(
        kit::MenuItem::new("Delete…")
            .removal()
            .destructive()
            .blocked(sessions.recording_in_use(path))
            .on_click(on(cx, path, |root, path| {
                root.app.sessions.ask_to_delete_recording(path)
            })),
    )
}

fn markers(
    column: gpui::Div,
    root: &SplatRoot,
    recording: &Recording,
    action_width: gpui::Pixels,
    cx: &Context<SplatRoot>,
) -> gpui::Div {
    let count = recording.markers.len();
    let (path, rows) = (&recording.path, recording.markers.iter());
    column
        .child(kit::gap(S))
        .child(kit::group_heading(
            "Events marked in this recording",
            count,
            true,
        ))
        .child(kit::secondary_text(
            "Processing suggested these events. Only events you add go on the Timeline.",
        ))
        .children(repair_timeline(root, path, &recording.markers, cx))
        .children(rows.map(|found| marked_event(root, path, found, true, action_width, cx)))
}

fn repair_timeline(
    root: &SplatRoot,
    path: &Path,
    shown: &[Arc<Suggestion>],
    cx: &Context<SplatRoot>,
) -> Option<kit::Link> {
    let book = &root.app.timeline;
    let waits = |found: &Arc<Suggestion>| book.suggested_event(&found.source).is_none();
    (book.add_blocked().is_some() && shown.iter().any(waits)).then(|| {
        let link = id(format!("recording-timeline-{}", path.display()));
        kit::Link::new(link, "Check the Timeline file before adding events")
            .small()
            .wrap()
            .on_click(cx.listener(|root, _, _, cx| root.show_page(crate::Page::Timeline, cx)))
    })
}

/// A marked event with its Add or its link: in the list of its recording, and at its place in
/// the text.
fn marked_event(
    root: &SplatRoot,
    path: &Path,
    suggestion: &Arc<Suggestion>,
    listed: bool,
    action_width: gpui::Pixels,
    cx: &Context<SplatRoot>,
) -> gpui::Div {
    let c = colors();
    let book = &root.app.timeline;
    let blocked = book.add_blocked();
    let (key, index) = (path.display(), suggestion.index);
    let marker = &suggestion.source.marker;
    let title = suggestion.title().to_owned();
    let mut facts = kit::wrapping_row().gap(S);
    if listed && !marker.at.is_empty() {
        let found = suggestion.clone();
        let hint = format!("Read the {} here", found.made.word().to_lowercase());
        let at = kit::Link::new(id(format!("marker-at-{key}-{index}")), marker.at.clone())
            .name(format!("{} · {hint}", marker.at))
            .hint(hint)
            .on_click(on(cx, path, move |root, path| {
                root.app.sessions.read_marked(path, &found)
            }));
        facts = facts.child(at);
    }
    let at = if listed { "" } else { &marker.at };
    let about = [at, marker.kind.word(), &marker.duration, &marker.place];
    let about: Vec<_> = about.into_iter().filter(|fact| !fact.is_empty()).collect();
    let added = book.suggested_event(&suggestion.source);
    let place = added.and_then(|event| {
        let at = book.position(&event.id)?;
        Some(match at.checked_sub(1) {
            Some(before) => {
                let day = book.shape().days[before];
                format!("After {}", book.events()[before].label(day))
            }
            None => "First on the Timeline".to_owned(),
        })
    });
    let action = match added {
        Some(event) => {
            let event = event.id.clone();
            let status = kit::Status::new(icons::OK, ON_TIMELINE, c.result.success);
            kit::status_link(id(format!("marker-on-timeline-{key}-{index}")), status)
                .on_click(kit::clicked(cx, move |root| root.app.show_event(&event)))
                .into_any_element()
        }
        None => {
            let found = suggestion.clone();
            kit::Button::row_add(id(format!("marker-add-{key}-{index}")))
                .name(format!("Add to Timeline: {title} ({index})"))
                .blocked(blocked)
                .on_click(on(cx, path, move |root, path| {
                    let app = &mut root.app;
                    app.sessions.add_marked(path, &found, &mut app.timeline)
                }))
                .into_any_element()
        }
    };
    let icon = kit::icon(crate::timeline::kind_icon(marker.kind), Type::Body, c.muted);
    let words = kit::v_flex()
        .min_w_0()
        .child(kit::body_text(title))
        .child(facts.child(kit::secondary_text(about.join(" · "))));
    kit::flex_row()
        .flex_wrap()
        .items_start()
        .gap_x(L)
        .gap_y(XS)
        .max_w(READER_MEASURE + L + action_width)
        .py(S)
        .border_b(theme::HAIRLINE_WIDTH)
        .border_color(c.hairline)
        .child(
            kit::flex_row()
                .items_start()
                .gap(S)
                .flex_1()
                .min_w(action_width)
                .child(icon)
                .child(words),
        )
        .child(
            kit::v_flex()
                .w(action_width)
                .flex_none()
                .child(kit::flex_row().child(action))
                .children(place.map(kit::secondary_text)),
        )
}

fn show_in_folder(root: &mut SplatRoot, audio: &Path, cx: &mut Context<SplatRoot>) {
    if audio.is_file() {
        cx.reveal_path(audio);
    } else {
        let folder = audio.parent().unwrap_or(audio);
        root.open_file(&kit::OpenFile::Folder(folder.to_owned()), cx);
    }
}

fn reading(
    root: &mut SplatRoot,
    width: gpui::Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let c = colors();
    let opening = root.app.sessions.reading.as_mut()?.opening.take();
    let sessions = &root.app.sessions;
    let reading = sessions.reading.as_ref()?;
    let (path, made, part) = (reading.recording.clone(), reading.made, reading.part);
    let page = &mut root.pages.sessions;
    if opening.is_some()
        && let Some(done) = sessions.acts.of(path.display())
    {
        kit::results::end(done.id, window, cx);
    }
    let reset_scroll = matches!(opening, Some(ReadingScroll::Reset));
    if reset_scroll {
        let scroll = &mut page.reading[made as usize];
        *scroll = gpui::ScrollHandle::new();
        page.recording_find.leave();
        let file = super::note::document(&root.app.campaigns, &made.path(&path));
        let passage = file.zip(reading.passage.clone());
        page.recording_excerpt[made as usize] = passage.map(|(file, bytes)| {
            let excerpt = kit::markdown::Excerpt::new(file.id(), bytes, scroll);
            (file, excerpt)
        });
    }
    let find = page.recording_find.clone();
    let back = kit::Button::quiet("reading-back", "All recordings")
        .name("Back to recordings")
        .icon(icons::HISTORY_BACK)
        .fit()
        .on_click(kit::clicked(cx, |root| root.app.sessions.reading = None));
    let notes = reading.summary.as_ref().map(|summary| {
        let draft = sessions.editor_draft(false);
        if draft.is_some_and(|draft| draft.body.as_str().contains(summary.trim())) {
            let listed = kit::Status::new(icons::OK, "In notes", c.document.saved);
            return kit::status(&listed).into_any_element();
        }
        let shown = reading.full_text.clone();
        let processing = sessions.job_of(&path).is_some();
        kit::Button::secondary("reading-add-to-notes", "Add to notes")
            .density(Density::Read)
            .blocked(processing.then_some("Check the summary when processing finishes."))
            .on_click(kit::clicked(cx, move |root| {
                root.app.sessions.summary_to_notes(&shown)
            }))
            .into_any_element()
    });
    let row = sessions.recordings.iter().find(|row| row.path == path);
    let clip = row.map(|row| sessions.clip_of(row));
    let clip =
        clip.filter(|clip| clip.needs_dm() || matches!(clip, Clip::Warned | Clip::Processing));
    let title = &reading.title;
    let owner = id(format!("reading-{title}-{}-{part}", made as usize));
    let search = find.clone();
    let head = kit::button::flush_toolbar(back)
        .flex_wrap()
        .max_w(READER_MEASURE)
        .child(kit::secondary_text(title.clone()).min_w_0().flex_grow(1.0))
        .children(clip.map(|clip| kit::status(&clip_status(clip))))
        .children(sessions.can_open_audio(&path).then(|| {
            kit::Link::new("reading-audio", "Open audio")
                .small()
                .on_click(open_audio(cx, path.clone()))
        }))
        .children(notes)
        .child(
            kit::IconButton::new("reading-find", icons::SEARCH, "Find in recording")
                .hint("Find in recording (Ctrl+F)")
                .on_click(move |_, window, cx| search.open(window, cx)),
        );
    let views: Vec<_> = row.map(|row| row.made.clone()).unwrap_or_default();
    let labels = views.iter().map(|made| made.word());
    let chosen = views.iter().position(|view| *view == made).unwrap_or(0);
    let read = {
        let path = path.clone();
        move |root: &mut SplatRoot, made| root.app.sessions.read_made(&path, made)
    };
    let (choose, choices) = (read.clone(), views.clone());
    let choose = kit::on_edit(cx, move |root, at: &usize| choose(root, choices[*at]));
    let tabs = kit::Segmented::new("reading-views", labels, chosen).on_select(choose);
    let tabs = if tabs.width(window) <= width {
        tabs.into_any_element()
    } else {
        tabs.in_menu(window, cx);
        let views = views.into_iter().map(|made| (made, made.word()));
        let choose = read.clone();
        kit::Dropdown::keyed("reading-choice", "Recording view", views, Some(made))
            .small()
            .on_select(kit::on_edit(cx, move |root, made: &Made| {
                choose(root, *made)
            }))
            .into_any_element()
    };
    let problem = reading.error.clone().map(|words| {
        let retry = kit::Button::secondary("reading-retry", "Try again")
            .on_click(kit::clicked(cx, move |root| read(root, made)));
        kit::Message::new(kit::Tone::Error, words).action(retry)
    });
    let short = reading.short_of.map(|(done, parts)| {
        let next = match row {
            None => "Go back to Recordings and check the recording files.".to_owned(),
            Some(row) => sessions
                .processing_blocked(row, &root.app.processing)
                .map_or_else(
                    || "Continue processing adds the rest.".to_owned(),
                    |(why, _)| why,
                ),
        };
        let words = format!("Transcribed so far: {done} of {parts} parts. {next}");
        kit::Message::new(kit::Tone::Warning, words)
    });
    let draft = (made != Made::Transcript).then(|| {
        kit::secondary_text("This draft was written automatically. Check it against your memory.")
    });
    let parts = (reading.parts.len() > 1 && !find.is_open()).then(|| times(reading, cx));
    let jump = find.is_open().then(|| jump(&find, cx));
    let scroll = &root.pages.sessions.reading[made as usize];
    let text = |id: ElementId, words: &Arc<str>, scroll| {
        kit::markdown(id, words.clone()).compact().jump_in(scroll)
    };
    let (scroll, text) = if find.is_open() {
        let scroll = &root.pages.sessions.found_recording;
        let text = text("recording-search-text".into(), &reading.full_text, scroll);
        (scroll, text.find(&find).into_any_element())
    } else if let Some(([before, after], found)) = row.and_then(|row| reading.marked(row)) {
        let top = reset_scroll.then_some(kit::reveal::Align::Top);
        let line = marked_event(root, &path, found, false, action_width(width, window), cx);
        let line = div().child(kit::reveal::revealed(line, top));
        let text = kit::v_flex()
            .gap(S)
            .child(text("reading-before-marker".into(), before, scroll))
            .child(kit::target(line, "Marker line"))
            .children(repair_timeline(root, &path, from_ref(found), cx))
            .child(text("reading-after-marker".into(), after, scroll));
        (scroll, text.into_any_element())
    } else {
        let name = id(format!("reading-text-{}-{part}", made as usize));
        let text = text(name, &reading.body, scroll);
        let text = match &root.pages.sessions.recording_excerpt[made as usize] {
            Some((file, excerpt)) => text.document(file.clone()).excerpt(Some(excerpt)),
            None => text,
        };
        (scroll, text.into_any_element())
    };
    let text = kit::v_flex()
        .relative()
        .children(draft)
        .child(kit::markdown::select::entry(owner, None))
        .child(div().w_full().max_w(READER_MEASURE).child(text))
        .child(kit::markdown::select::end());
    let text = kit::scroll_column("reading-body", text).tracked(scroll);
    let column = kit::tabs::scope(kit::v_flex(), "reading-views")
        .size_full()
        .relative()
        .on_action(find.on_find())
        .child(find.region())
        .gap(XS)
        .child(head)
        .child(tabs)
        .children(short)
        .children(problem)
        .children(parts)
        .children(jump.map(|button| kit::button::flush_line([button])))
        .child(kit::target(div().flex_1().min_h_0(), "Recording text").child(text))
        .children(find.is_open().then(|| {
            let bar = kit::FindBar::new("recording-find", &find).placeholder("Find in recording");
            div()
                .relative()
                .child(kit::results::keep_clear())
                .child(bar)
        }));
    Some(column.into_any_element())
}

fn times(reading: &Reading, cx: &Context<SplatRoot>) -> gpui::Div {
    let (part, count) = (reading.part, reading.parts.len());
    let step = |to: usize| {
        kit::clicked(cx, move |root: &mut SplatRoot| {
            root.app.sessions.read_part(to)
        })
    };
    let choices = reading.parts.iter().enumerate();
    let choices =
        choices.map(|(index, (at, _))| (index, format!("{} of {count} · {at}", index + 1)));
    let choose = kit::Dropdown::keyed("reading-part", "Go to a time", choices, Some(part))
        .small()
        .on_select(kit::on_edit(cx, |root, at: &usize| {
            root.app.sessions.read_part(*at)
        }));
    kit::h_flex()
        .gap(XS)
        .max_w(theme::PANEL_MIN_WIDTH)
        .child(
            kit::IconButton::new("reading-earlier", icons::PREVIOUS, "Earlier part")
                .blocked((part == 0).then_some("This is the first part."))
                .on_click(step(part.saturating_sub(1))),
        )
        .child(div().flex_1().min_w_0().child(choose))
        .child(
            kit::IconButton::new("reading-later", icons::NEXT, "Later part")
                .blocked((part + 1 == count).then_some("This is the last part."))
                .on_click(step(part + 1)),
        )
}

fn jump(find: &kit::FindHandle, cx: &Context<SplatRoot>) -> kit::Button {
    let found = find.current_source();
    let find = find.clone();
    kit::Button::secondary("reading-jump", "Go to match")
        .density(Density::Read)
        .blocked(found.is_none().then_some("Find a match first."))
        .on_click(cx.listener(move |root, _, window, cx| {
            if let Some(byte) = find.current_source() {
                find.close(window, cx);
                root.app.sessions.read_match(byte);
                cx.notify();
            }
        }))
}

pub(super) fn delete_dialog(
    root: &mut SplatRoot,
    window: &gpui::Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let shown = root.app.sessions.confirm_delete.as_ref()?;
    let title = crate::sessions::recording_title(&shown.path);
    let (words, confirm) = match shown.bin.is_trash() {
        true => (
            "Move these files to the Trash. The Timeline stays as it is.",
            "Delete recording",
        ),
        false => (
            "This disk has no Trash. Splat will delete these files for good. You cannot undo this. The Timeline stays as it is.",
            "Delete for good",
        ),
    };
    let files = shown.contents();
    let keep = |root: &mut SplatRoot| root.app.sessions.confirm_delete = None;
    let delete =
        kit::Button::destructive("delete-recording-confirm", confirm)
            .on_click(kit::clicked(cx, |root| {
                root.app.sessions.delete_recording()
            }));
    let stay = kit::Button::secondary("delete-recording-keep", "Keep the recording")
        .on_click(kit::clicked(cx, keep));
    let dialog = kit::Dialog::new("delete-recording", format!("Delete recording · {title}?"))
        .child(kit::body_text(words))
        .child(kit::help(files))
        .action(delete)
        .action(stay)
        .on_escape(kit::on_act(cx, keep));
    Some(dialog.present(window, cx))
}
