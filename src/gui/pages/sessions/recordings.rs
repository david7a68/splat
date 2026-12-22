//! The recordings of the open session: a row for each, its marked events, and the text it made.
use crate::gui::kit::WithTooltip as _;
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::processing::without_retry_advice;
use crate::sessions::page::{Made, Reading, recording_destination};
use crate::sessions::{Recording, Suggestion};
use gpui::{
    AnyElement, App, ClickEvent, Context, ElementId, IntoElement, ParentElement, SharedString,
    Styled, Window, div, prelude::*,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use theme::{Density, L, LIST_MEASURE, READER_MEASURE, S, Type, XS, colors};

const ON_TIMELINE: &str = "On the Timeline";

fn id(words: impl std::fmt::Display) -> ElementId {
    ElementId::Name(SharedString::from(words.to_string()))
}

fn on(
    cx: &Context<SplatRoot>,
    path: &Path,
    act: impl Fn(&mut SplatRoot, &Path) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let path = path.to_owned();
    kit::clicked(cx, move |root| act(root, &path))
}

pub(super) fn preview_button(
    id: ElementId,
    session: uuid::Uuid,
    cx: &Context<SplatRoot>,
) -> kit::Button {
    kit::Button::quiet(id, "Preview notes and events")
        .density(Density::Read)
        .fit()
        .on_click(kit::clicked(cx, move |root| {
            let app = &mut root.app;
            let Some((_, words)) = app.sessions.processing_context(session, &app.timeline) else {
                return;
            };
            let source = match app.sessions.gv_selected() == Some(session) {
                true => "Current draft and events",
                false => "Saved note and events",
            };
            root.pages.sessions.recording_preview = Some((source, words.into()));
        }))
}

pub(crate) fn preview_dialog(
    root: &mut SplatRoot,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let (source, words) = root.pages.sessions.recording_preview.clone()?;
    let close = |root: &mut SplatRoot| root.pages.sessions.recording_preview = None;
    Some(
        kit::Dialog::new("processing-preview", source)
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
    let sessions = &mut root.app.sessions;
    let error = sessions.recordings_error.clone();
    if sessions.recordings.is_empty() && error.is_none() {
        return empty(root, cx);
    }
    let reveal = sessions.reveal_recording.take();
    let rows = sessions.recordings.clone();
    let settings = &root.app.processing;
    let quiet = sessions.stalled_elsewhere().is_some()
        || sessions.alerts_elsewhere().next().is_some()
        || kit::menu::is_open(&"record-consent".into(), window, cx);
    let recovered = rows.iter().position(|row| sessions.recovers(&row.path));
    let ready =
        |row: &Recording| !row.summary && sessions.processing_blocked(row, settings).is_none();
    let primary = recovered
        .or_else(|| rows.iter().position(ready))
        .filter(|_| !quiet);
    let label_width = kit::measure::width(window, Type::Small, ON_TIMELINE)
        + kit::measure::icon_width(window, Type::Small, icons::OK)
        + XS * 3.0;
    let action_width = label_width.max((width * 0.4).min(theme::PANEL_MIN_WIDTH / 2.));
    let mut column = kit::v_flex().max_w(LIST_MEASURE).pr(theme::M);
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

fn empty(root: &SplatRoot, cx: &Context<SplatRoot>) -> AnyElement {
    let sessions = &root.app.sessions;
    let blocked = sessions.record_blocked(&root.app.processing);
    let (words, settings) = match &sessions.live {
        Some(live) if Some(live.session) == sessions.gv_selected() => {
            let words = "The recorder is starting. Its file appears here in a moment.";
            (words.to_owned(), false)
        }
        Some(live) => (format!("Recording “{}” now.", live.label), false),
        None => {
            let settings = blocked.is_some();
            let words = blocked.unwrap_or_else(|| "Choose Record to start.".to_owned());
            (words, settings)
        }
    };
    let action = settings.then(|| {
        kit::Button::quiet("recordings-open-settings", "Open Settings")
            .on_click(kit::clicked(cx, |root| {
                root.app.sessions.choose_recording_input()
            }))
    });
    let state = kit::empty_state(icons::RECORD, "No audio yet", words, action);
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
    let status = live.and_then(|_| sessions.recording_status());
    let head =
        kit::h_flex()
            .gap(L)
            .min_h(Density::Read.control())
            .children(status.map(|status| {
                kit::icon(status.icon, Type::Strong, theme::color(status.icon_color))
            }))
            .child(
                kit::text(Type::Strong, c.text, recording.title.clone())
                    .min_w_0()
                    .flex_1(),
            )
            .child(menu(root, recording, live.is_some(), &key, cx))
            .children(reveal.then(|| kit::reveal::reveal(kit::reveal::Align::Top)));
    let mut column = kit::v_flex().gap(XS).pt(S).child(head);
    if live.is_none() {
        column = column.child(kit::secondary_text(recording.size()));
    }
    let job = sessions.job_of(path);
    let finished = live.is_none() && job.is_none();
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
        let state = recording.state();
        let status = kit::Status::new(state.icon, state.word, theme::color(state.word_color));
        column = column.child(kit::status(
            &status.icon_color(theme::color(state.icon_color)),
        ));
    }
    let sentence = |words: String| kit::secondary_text(words).max_w(READER_MEASURE);
    if let Some(live) = live.filter(|live| live.recorder.stalled()) {
        column = column.child(sentence(format!(
            "Splat stopped saving audio after {}. What was saved is kept. {}",
            live.length(),
            (root.app.processing.ready_recorder().err())
                .unwrap_or("Record again starts a new file.")
        )));
    }
    let recovers = sessions.recovers(path);
    let missing_input = root.app.processing.input_missing() || recording.missing_input();
    let block = sessions.processing_blocked(recording, &root.app.processing);
    if finished {
        if let Some((mut words, said)) = recording.reason() {
            if block.is_some() || recording.summary {
                words = without_retry_advice(&words);
            }
            if recovers {
                words.push_str(match missing_input {
                    true => " Choose an input, then record again.",
                    false => " Check the microphone, then record again.",
                });
            }
            let hovered = id(format!("recording-sentence-{key}-0"));
            column = column.child(match said {
                Some(said) => (div().id(hovered).child(sentence(words)))
                    .with_tooltip(said)
                    .into_any_element(),
                None => sentence(words).into_any_element(),
            });
        }
        column = column.children(recording.warning.clone().map(sentence));
    }
    if recording.views().next().is_some() {
        let views = recording.views().map(|made| {
            kit::Link::new(
                id(format!("recording-read-{key}-{}", made as usize)),
                made.word(),
            )
            .wrap()
            .hint(format!("Read this for {}", recording.name))
            .on_click(on(cx, path, move |root, path| {
                root.app.sessions.read_made(path, made)
            }))
        });
        column = column.child(kit::flex_row().flex_wrap().gap(S).children(views));
    }
    let mut line = kit::wrapping_row().gap(S);
    let mut acts = false;
    let mut why = None;
    let button = |words: &'static str, primary| {
        kit::Button::primary_when(primary, id(format!("recording-{words}-{key}")), words)
            .name(format!("{words}: {}", recording.name))
            .fit()
            .density(Density::Read)
    };
    let stalled = live.is_some_and(|live| live.recorder.stalled());
    if recovers && (stalled || finished && recording.stopped_by_itself()) {
        acts = true;
        let blocked = match stalled {
            true => root
                .app
                .processing
                .ready_recorder()
                .err()
                .map(str::to_owned),
            false => sessions.record_blocked(&root.app.processing),
        };
        let choose = missing_input || stalled && blocked.is_some();
        if choose {
            let choose = button("Choose an input", primary);
            line = line.child(choose.on_click(kit::clicked(cx, |root| {
                root.app.sessions.choose_recording_input()
            })));
        }
        if !stalled || blocked.is_none() {
            let again = button("Record again", primary && !choose && blocked.is_none());
            why = blocked.clone();
            line = line.child(again.blocked(blocked).on_click(kit::clicked(cx, |root| {
                let app = &mut root.app;
                if let Some(session) = app.sessions.gv_selected() {
                    app.sessions
                        .record_again(&app.processing, session, &root.ctx);
                }
            })));
        }
    }
    let session = sessions.gv_selected();
    let preview = |cx: &Context<SplatRoot>| {
        session.map(|session| preview_button(id(format!("preview-{key}")), session, cx))
    };
    let mut disclosure = None;
    if finished && !recording.summary {
        acts = true;
        let words = if recording.begun() {
            "Continue processing"
        } else {
            "Process"
        };
        let mut process = button(words, primary && !recovers && block.is_none());
        if block.is_none() {
            let help = SharedString::from(format!(
                "{}\nThis can take several minutes. You can keep working.",
                recording_destination(&root.app.processing, recording.audio, true)
            ));
            let focus = kit::focus::own_handle(&id(format!("recording-{words}-{key}")), window, cx);
            process = process.inline_help(help.clone()).track(&focus);
            disclosure = Some((help, kit::focus::due(&focus, window, cx)));
        }
        let blocked = block.as_ref().map(|block| block.words.clone());
        why = why.or_else(|| blocked.clone());
        let press = process_press(recording.clone(), cx);
        line = line.child(process.blocked(blocked).on_click(press));
    }
    let link = block.and_then(|block| block.link);
    if let Some(why) = why.filter(|_| link.is_none()) {
        line = line.child(kit::target(kit::secondary_text(why.clone()), why));
    }
    if let Some(link) = link {
        acts = true;
        let words = link.words().to_owned();
        let link = kit::Link::new(id(format!("recording-reason-{key}")), words)
            .small()
            .wrap()
            .on_click(kit::clicked(cx, move |root| {
                root.app.sessions.open_processing_settings(link.clone())
            }));
        line = line.child(link);
    }
    if let Some((words, reveal)) = disclosure {
        let name = &recording.name;
        let title = kit::secondary_text(recording.title.clone());
        let line = line.child(kit::target(title, format!("Process time: {name}")));
        let help = kit::target(kit::help(words), format!("Processing details: {name}"));
        column = column
            .child(kit::reveal::revealed(
                kit::v_flex().gap(XS).child(line).child(help),
                reveal.then_some(kit::reveal::Align::Least),
            ))
            .children(preview(cx));
    } else if acts {
        column = column.child(line);
    }
    if let Some(words) = sessions.replace_question(path, &root.app.processing) {
        let not_now = kit::Button::secondary(id(format!("recording-not-now-{key}")), "Not now")
            .density(Density::Read)
            .on_click(kit::clicked(cx, |root| {
                root.app.sessions.confirm_again = None;
            }));
        let replace = id(format!("recording-replace-{key}"));
        let replace = kit::Button::destructive(replace, "Replace the results")
            .density(Density::Read)
            .on_click(process_press(recording.clone(), cx));
        let message = kit::Message::new(kit::Tone::Info, words)
            .detail(div().children(preview(cx)))
            .action(not_now)
            .action(replace);
        column = column.child(div().max_w(READER_MEASURE).child(message));
    }
    let marked = !recording.markers.is_empty();
    if marked {
        column = markers(column, root, recording, &key, action_width, cx);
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

fn process_press(
    shown: Recording,
    cx: &Context<SplatRoot>,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    kit::clicked(cx, move |root| {
        let app = &mut root.app;
        if let Some(session) = app.sessions.gv_selected() {
            app.sessions.process_recording(
                &root.ctx,
                session,
                &shown,
                &app.processing,
                &app.timeline,
            );
        }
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
        menu = menu.item(kit::MenuItem::new("Show in folder").on_click(cx.listener(
            move |root, _, _, cx| {
                show_in_folder(root, &audio, cx);
            },
        )));
    }
    if recording.summary {
        let blocked = sessions.processing_blocked(recording, &root.app.processing);
        menu = menu.item(
            kit::MenuItem::new("Process again…")
                .blocked(blocked.map(|block| block.words))
                .on_click(on(cx, path, |root, path| {
                    let sessions = &mut root.app.sessions;
                    if let Some(session) = sessions.gv_selected() {
                        sessions.ask_to_replace(session, path);
                    }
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
    mut column: gpui::Div,
    root: &SplatRoot,
    recording: &Recording,
    key: &str,
    action_width: gpui::Pixels,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let c = colors();
    let book = &root.app.timeline;
    let blocked = book.unreadable().is_some();
    let count = recording.markers.len();
    column = column
        .child(kit::gap(S))
        .child(kit::group_heading("Events marked in this recording", count, true))
        .child(kit::secondary_text(
            "These events were suggested from the transcript. Only events you add go on the Timeline.",
        ));
    let waits = |found: &Arc<Suggestion>| book.suggested_event(&found.source).is_none();
    if blocked && recording.markers.iter().any(waits) {
        let problem = timeline_problem(id(format!("recording-timeline-{key}")), cx);
        column = column.child(problem);
    }
    for suggestion in &recording.markers {
        let index = suggestion.index;
        let marker = &suggestion.source.marker;
        let title = match marker.title.is_empty() {
            true => marker.kind.word().to_owned(),
            false => marker.title.clone(),
        };
        let mut facts = kit::wrapping_row().gap(S);
        if !marker.at.is_empty() {
            let found = suggestion.clone();
            let at = kit::Link::new(id(format!("marker-at-{key}-{index}")), marker.at.clone())
                .hint("Read the transcript here")
                .on_click(on(cx, &recording.path, move |root, path| {
                    root.app.sessions.read_marked(path, &found)
                }));
            facts = facts.child(at);
        }
        let about = joined([marker.kind.word(), &marker.duration, &marker.place]);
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
            Some(event) => on_timeline(
                id(format!("marker-on-timeline-{key}-{index}")),
                &event.id,
                cx,
            ),
            None => marker_add(
                id(format!("marker-add-{key}-{index}")),
                format!("Add to Timeline: {title} ({index})"),
                &recording.path,
                suggestion,
                blocked,
                cx,
            ),
        };
        let icon = kit::icon(crate::timeline::kind_icon(marker.kind), Type::Body, c.muted);
        let words = kit::v_flex()
            .min_w_0()
            .child(kit::body_text(title))
            .child(facts.child(kit::secondary_text(about)));
        column = column.child(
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
                ),
        );
    }
    column
}

fn joined(facts: [&str; 3]) -> String {
    let facts = facts.into_iter().filter(|fact| !fact.is_empty());
    facts.collect::<Vec<_>>().join(" · ")
}

fn on_timeline(id: ElementId, event: &str, cx: &Context<SplatRoot>) -> AnyElement {
    let event = event.to_owned();
    let status = kit::Status::new(icons::OK, ON_TIMELINE, colors().result.success);
    kit::status_link(id, status)
        .on_click(kit::clicked(cx, move |root| {
            root.app.sessions.wants_event = Some(event.clone())
        }))
        .into_any_element()
}

fn marker_add(
    id: ElementId,
    name: String,
    path: &Path,
    suggestion: &Arc<Suggestion>,
    blocked: bool,
    cx: &Context<SplatRoot>,
) -> AnyElement {
    let suggestion = suggestion.clone();
    kit::Button::row_add(id)
        .name(name)
        .blocked(blocked.then_some("The Timeline file must be repaired first."))
        .on_click(on(cx, path, move |root, path| {
            let app = &mut root.app;
            app.sessions
                .add_marked(path, &suggestion, &mut app.timeline)
        }))
        .into_any_element()
}

fn show_in_folder(_root: &mut SplatRoot, audio: &std::path::Path, _cx: &mut Context<SplatRoot>) {
    let found = audio.is_file();
    let path = if found {
        audio
    } else {
        audio.parent().unwrap_or(audio)
    };
    let Some(url) = crate::design::outcome::file_url(path) else {
        return;
    };
    #[cfg(test)]
    _root.opened_files.push(url);
    #[cfg(not(test))]
    if found {
        _cx.reveal_path(path);
    } else {
        _cx.open_url(&url);
    }
}

fn timeline_problem(id: ElementId, cx: &Context<SplatRoot>) -> kit::Link {
    kit::Link::new(id, "Check the Timeline file before adding events")
        .small()
        .wrap()
        .on_click(cx.listener(|root, _, _, cx| root.show_page(crate::Page::Timeline, cx)))
}

fn reading(
    root: &mut SplatRoot,
    width: gpui::Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let c = colors();
    let opened = std::mem::take(&mut root.app.sessions.reading.as_mut()?.fresh);
    let sessions = &root.app.sessions;
    let reading = sessions.reading.as_ref()?;
    let (path, made, part) = (reading.recording.clone(), reading.made, reading.part);
    let page = &mut root.pages.sessions;
    if opened {
        page.reading[made as usize] = gpui::ScrollHandle::new();
        page.recording_find.leave();
        page.recording_excerpt[made as usize] = None;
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
        kit::Button::secondary("reading-add-to-notes", "Add to notes")
            .density(Density::Read)
            .on_click(kit::clicked(cx, |root| {
                root.app.sessions.summary_to_notes()
            }))
            .into_any_element()
    });
    let title = &reading.title;
    let owner = id(format!("reading-{title}-{}-{part}", made as usize));
    let search = find.clone();
    let head = kit::button::inset_toolbar(back)
        .flex_wrap()
        .max_w(READER_MEASURE)
        .child(kit::secondary_text(title.clone()).min_w_0().flex_grow(1.0))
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
    let row = sessions.recordings.iter().find(|row| row.path == path);
    let views: Vec<_> = row.into_iter().flat_map(Recording::views).collect();
    let labels = views.iter().map(|made| made.word());
    let chosen = views.iter().position(|view| *view == made).unwrap_or(0);
    let read = {
        let path = path.clone();
        move |root: &mut SplatRoot, made| root.app.sessions.read_made(&path, made)
    };
    let (choose, choices) = (read.clone(), views.clone());
    let tabs = kit::Segmented::new("reading-views", labels, chosen).on_select(kit::on_edit(
        cx,
        move |root, at: &usize| {
            if let Some(made) = choices.get(*at) {
                choose(root, *made);
            }
        },
    ));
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
        let words = format!(
            "Transcribed so far: {done} of {parts} parts. Continue processing adds the rest."
        );
        kit::Message::new(kit::Tone::Warning, words)
    });
    let draft = (made != Made::Transcript).then(|| {
        kit::secondary_text("This draft was written automatically. Check it against your memory.")
    });
    let parts = (reading.parts.len() > 1 && !find.is_open()).then(|| times(reading, cx));
    let jump = find.is_open().then(|| jump(&find, made, cx));
    let scroll = &root.pages.sessions.reading[made as usize];
    let (scroll, content) = if find.is_open() {
        let scroll = &root.pages.sessions.found_recording;
        let text = kit::markdown("recording-search-text", reading.full_text.clone())
            .compact()
            .jump_in(scroll)
            .find(&find);
        (scroll, div().max_w(READER_MEASURE).child(text))
    } else if let Some((file, excerpt)) = &root.pages.sessions.recording_excerpt[made as usize] {
        let text = kit::markdown("reading-passage", reading.body.clone())
            .compact()
            .document(file.clone())
            .jump_in(scroll)
            .excerpt(Some(excerpt));
        (scroll, div().w_full().max_w(READER_MEASURE).child(text))
    } else {
        (scroll, reading_text(root, reading, opened, cx))
    };
    let text = kit::v_flex()
        .relative()
        .children(draft)
        .child(kit::markdown::select::entry(owner, None))
        .child(content)
        .child(kit::markdown::select::end());
    let text = kit::scroll::scroll_column_with("reading-body", scroll, text);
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
            kit::FindBar::new("recording-find", &find)
                .stacked(true)
                .placeholder("Find in recording")
        }));
    Some(column.into_any_element())
}

/// The parts of the text by time.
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

fn jump(find: &kit::FindHandle, made: Made, cx: &Context<SplatRoot>) -> kit::Button {
    let found = find.current_source();
    let find = find.clone();
    kit::Button::secondary("reading-jump", "Go to match")
        .density(Density::Read)
        .blocked(found.is_none().then_some("Find a match first."))
        .on_click(cx.listener(move |root, _, window, cx| {
            let Some(byte) = find.current_source() else {
                return;
            };
            find.close(window, cx);
            let passage = root.app.sessions.read_match(byte);
            if let Some(reading) = &mut root.app.sessions.reading {
                reading.fresh = passage.is_none();
            }
            let state = &mut root.pages.sessions;
            state.recording_excerpt[made as usize] = passage.and_then(|(path, bytes)| {
                let file = super::note::document(&root.app.campaigns, &path)?;
                let scroll = &mut state.reading[made as usize];
                *scroll = gpui::ScrollHandle::new();
                let excerpt = kit::markdown::Excerpt::new(file.id(), bytes, scroll);
                Some((file, excerpt))
            });
            cx.notify();
        }))
}

fn reading_text(
    root: &SplatRoot,
    reading: &Reading,
    opened: bool,
    cx: &Context<SplatRoot>,
) -> gpui::Div {
    let text = |words: Arc<str>, suffix: &str| {
        let (made, part) = (reading.made as usize, reading.part);
        kit::markdown(id(format!("reading-text-{made}-{part}{suffix}")), words).compact()
    };
    let column = div().w_full().max_w(READER_MEASURE);
    let body = reading.body.clone();
    let Some(line) = &reading.marker else {
        return column.child(text(body, ""));
    };
    let c = colors();
    let suggestion = &line.suggestion;
    let path = &reading.recording;
    let mut rows = root.app.sessions.recordings.iter();
    let row = rows.find(|row| row.path == *path);
    let book = &root.app.timeline;
    let blocked = book.unreadable().is_some();
    let (action, repair) = if !row.is_some_and(|row| row.markers.contains(suggestion)) {
        let words = kit::text(Type::Small, c.result.warning, "The recording changed.");
        (words.into_any_element(), false)
    } else if let Some(event) = book.suggested_event(&suggestion.source) {
        let link = on_timeline("reading-marker-on-timeline".into(), &event.id, cx);
        (link, false)
    } else {
        let name = "Add this event to the Timeline".to_owned();
        let add = marker_add(
            "reading-marker-add".into(),
            name,
            path,
            suggestion,
            blocked,
            cx,
        );
        (add, blocked)
    };
    let marker = &suggestion.source.marker;
    let facts = joined([&marker.at, &marker.place, &marker.duration]);
    let words = kit::text(Type::ProseStrong, c.text, line.words.clone());
    let row = div()
        .relative()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(S)
        .child(words.min_w_0().max_w_full())
        .children((!facts.is_empty()).then(|| kit::secondary_text(facts)))
        .child(action)
        .children(repair.then(|| timeline_problem("reading-timeline".into(), cx)))
        .children(opened.then(|| kit::reveal::reveal(kit::reveal::Align::Top)));
    let after = line.after.clone();
    column
        .flex()
        .flex_col()
        .gap(theme::LINE_GAP)
        .children((!body.is_empty()).then(|| text(body, "-before")))
        .child(kit::target(row, "Marker line"))
        .children((!after.is_empty()).then(|| text(after, "-after")))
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
