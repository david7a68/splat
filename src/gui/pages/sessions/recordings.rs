//! The session's recordings (`Sessions::recordings_tab`): one row per recording with its size,
//! state, results and actions, its marked events, and the text being read
//! (`reading_view`); and the dialog that deletes a recording (`delete_dialog`).
use crate::design::outcome::plain::ChoiceForm as Kind;
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::sessions::page::gpui_facade::{
    MarkerAction, MarkerLine, ReadingView, RecordingAct, RecordingRow, RecordingState,
};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, SharedString, Styled, Window, div,
    prelude::*,
};
use std::path::PathBuf;
use theme::{Density, L, LIST_MEASURE, READER_MEASURE, S, Type, XS, colors};

const ON_TIMELINE: &str = "On the Timeline";

fn id(words: impl std::fmt::Display) -> ElementId {
    ElementId::Name(SharedString::from(words.to_string()))
}

fn on(
    cx: &mut Context<SplatRoot>,
    path: PathBuf,
    act: RecordingAct,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    cx.listener(move |root, _, _, cx| {
        let ctx = root.ctx.clone();
        let app = &mut root.app;
        app.sessions
            .gv_recording_act(&path, act.clone(), &app.processing, &mut app.timeline, &ctx);
        cx.notify();
    })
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
            let source = if app.sessions.selected() == Some(session) {
                "Current draft and events"
            } else {
                "Saved note and events"
            };
            root.pages.sessions.recording_preview = Some((source, words.into()));
        }))
}

/// A retry can belong to a different session, on any page. Read once on the press.
pub(crate) fn preview_dialog(
    root: &mut SplatRoot,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let (source, words) = root.pages.sessions.recording_preview.clone()?;
    let entity = cx.entity().downgrade();
    Some(
        kit::Dialog::new("processing-preview", source)
            .wide(READER_MEASURE)
            .child(kit::help(
                "Processing would send this text now. It leaves out Secrets and clues.",
            ))
            .child(kit::body_text(words))
            .action(
                kit::Button::secondary("close-processing-preview", "Close preview").on_click(
                    kit::clicked(cx, |root| root.pages.sessions.recording_preview = None),
                ),
            )
            .on_escape(move |_, cx| {
                let _ = entity.update(cx, |root, cx| {
                    root.pages.sessions.recording_preview = None;
                    cx.notify();
                });
            })
            .present(window, cx),
    )
}

pub(super) fn render(
    root: &mut SplatRoot,
    width: gpui::Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    if root.app.sessions.gv_reading() {
        return reading(root, width, window, cx);
    }
    if let Some((words, settings)) = root.app.sessions.gv_recordings_empty(&root.app.processing) {
        let action = settings.then(|| {
            kit::Button::quiet("recordings-open-settings", "Open Settings").on_click(kit::clicked(
                cx,
                |root| {
                    root.app.sessions.gv_choose_recording_input();
                },
            ))
        });
        return div()
            .pt(theme::M)
            .child(kit::empty_state(
                icons::RECORD,
                "No audio yet",
                words,
                action,
            ))
            .into_any_element();
    }
    let error = root.app.sessions.gv_recordings_error().map(|words| {
        kit::Message::new(kit::Tone::Error, words.to_owned()).action(
            kit::Button::secondary("retry-recordings", "Retry").on_click(kit::clicked(
                cx,
                |root| {
                    root.app.sessions.gv_retry_recordings();
                },
            )),
        )
    });
    let app = &mut root.app;
    let session = app.sessions.selected();
    let rows = app
        .sessions
        .gv_recording_rows(&app.processing, &app.timeline);
    // Keep Add at the start of the wider slot for On the Timeline.
    let label_width = kit::measure::width(window, Type::Small, ON_TIMELINE)
        + kit::measure::icon_width(window, Type::Small, icons::OK)
        + XS * 3.0;
    let action_width = label_width.max((width * 0.4).min(theme::PANEL_MIN_WIDTH / 2.));
    let rows = rows.into_iter().map(|row| {
        self::row(
            row,
            session,
            action_width,
            app.timeline.unreadable().is_some(),
            window,
            cx,
        )
    });
    kit::scroll_column(
        "session-recordings",
        kit::v_flex()
            .max_w(LIST_MEASURE)
            .pr(theme::M)
            .children(error)
            .children(rows),
    )
    .into_any_element()
}

fn open_audio(
    cx: &Context<SplatRoot>,
    path: PathBuf,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    cx.listener(move |root, _, _, cx| {
        if root.app.sessions.can_open_audio(&path) {
            root.open_file(&kit::OpenFile::Show(path.clone()), cx);
        } else {
            cx.notify();
        }
    })
}

fn row(
    row: RecordingRow,
    session: Option<uuid::Uuid>,
    action_width: gpui::Pixels,
    blocked: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let RecordingRow {
        path,
        title,
        name,
        size,
        reveal,
        state,
        sentences,
        views,
        process_again,
        delete_blocked,
        open_audio: playable,
        actions,
        reason_link,
        confirm_again,
        markers,
    } = row;
    let key = path.display().to_string();
    let preview = |cx: &Context<SplatRoot>| {
        session.map(|session| preview_button(id(format!("preview-{key}")), session, cx))
    };
    let mut menu = kit::MenuButton::more(
        id(format!("recording-menu-{key}")),
        id(format!("recording-menu-button-{key}")),
        &title,
    );
    if playable {
        menu = menu.item(kit::MenuItem::new("Open audio").on_click(open_audio(cx, path.clone())));
    }
    if !matches!(state, RecordingState::Live(_)) {
        let audio = path.clone();
        menu = menu.item(kit::MenuItem::new("Show in folder").on_click(cx.listener(
            move |root, _, _, cx| {
                show_in_folder(root, &audio, cx);
            },
        )));
    }
    if let Some(blocked) = process_again {
        menu = menu.item(
            kit::MenuItem::new("Process again…")
                .blocked(blocked)
                .on_click(on(cx, path.clone(), RecordingAct::ProcessAgain)),
        );
    }
    menu = menu.item(
        kit::MenuItem::new("Delete…")
            .removal()
            .destructive()
            .blocked(delete_blocked)
            .on_click(on(cx, path.clone(), RecordingAct::Delete)),
    );
    let head = kit::h_flex()
        .gap(L)
        .min_h(Density::Read.control())
        .children(match &state {
            RecordingState::Live(status) => Some(kit::icon(
                status.icon,
                Type::Strong,
                theme::color(status.icon_color()),
            )),
            _ => None,
        })
        .child(
            kit::text(Type::Strong, c.text, title.clone())
                .min_w_0()
                .flex_1(),
        )
        .child(menu)
        .children(reveal.then(|| kit::reveal::reveal(kit::reveal::Align::Top)));
    let mut column = kit::v_flex()
        .gap(XS)
        .pt(S)
        .child(head)
        .children(size.map(kit::secondary_text));
    match state {
        RecordingState::Live(_) => {}
        RecordingState::Processing { words, cancelling } => {
            column = column.child(kit::status(&kit::Status::new(
                icons::BUSY,
                words,
                c.connection.busy,
            )));
            column = column.child(if cancelling {
                kit::secondary_text("Cancelling. This ends after the current step.")
                    .into_any_element()
            } else {
                let cancel = kit::Button::quiet(id(format!("recording-cancel-{key}")), "Cancel")
                    .name("Cancel processing")
                    .density(Density::Read)
                    .on_click(on(cx, path.clone(), RecordingAct::Cancel));
                kit::button::flush_line([cancel]).into_any_element()
            });
        }
        RecordingState::Finished(status) => {
            column = column.child(
                kit::Status::new(status.icon, status.word, theme::color(status.word_color()))
                    .icon_color(theme::color(status.icon_color()))
                    .into_element(),
            );
        }
    }
    for (at, (words, hover)) in sentences.into_iter().enumerate() {
        let sentence = kit::secondary_text(words).max_w(READER_MEASURE);
        column = column.child(match hover {
            Some(hover) => div()
                .id(id(format!("recording-sentence-{key}-{at}")))
                .child(sentence)
                .with_tooltip(hover)
                .into_any_element(),
            None => sentence.into_any_element(),
        });
    }
    if !views.is_empty() {
        let mut links = kit::flex_row().flex_wrap().gap(S);
        for (made, words) in views {
            links = links.child(
                kit::Link::new(id(format!("recording-read-{key}-{made}")), words)
                    .wrap()
                    .hint(format!("Read this for {name}"))
                    .on_click(on(cx, path.clone(), RecordingAct::Read(made))),
            );
        }
        column = column.child(links);
    }
    if !actions.is_empty() || reason_link.is_some() {
        let mut line = kit::wrapping_row().gap(S);
        // A blocked choice says why beside it (`Stop recording first.`), unless the reason is a
        // link of its own.
        let why = actions
            .iter()
            .find_map(|choice| choice.blocked.clone())
            .filter(|_| reason_link.is_none());
        let mut disclosure = None;
        for choice in actions {
            let element_id = id(format!("recording-{}-{key}", choice.words));
            let mut button = match choice.kind {
                Kind::Primary => kit::Button::primary(element_id.clone(), choice.words),
                Kind::Link => kit::Button::quiet(element_id.clone(), choice.words),
                _ => kit::Button::secondary(element_id.clone(), choice.words),
            }
            .name(format!("{}: {name}", choice.words))
            .fit()
            .density(Density::Read);
            if let RecordingAct::Process(words) = &choice.act
                && choice.blocked.is_none()
            {
                let help = SharedString::from(format!(
                    "{words}\nThis can take several minutes. You can keep working."
                ));
                let focus = kit::focus::own_handle(&element_id, window, cx);
                button = button.inline_help(help.clone()).track(&focus);
                disclosure = Some((help, kit::focus::due(&focus, window, cx)));
            }
            line = line.child(button.blocked(choice.blocked).on_click(on(
                cx,
                path.clone(),
                choice.act,
            )));
        }
        if let Some(why) = why {
            line = line.child(kit::target(kit::secondary_text(why.clone()), why));
        }
        if let Some(link) = reason_link {
            line = line.child(
                kit::Link::new(
                    id(format!("recording-reason-{key}")),
                    link.words().to_owned(),
                )
                .small()
                .wrap()
                .on_click(on(cx, path.clone(), RecordingAct::OpenSettings(link))),
            );
        }
        // The same disclosure the command verifies must travel with each file,
        // even when several recordings go to the same service.
        column = if let Some((words, reveal)) = disclosure {
            let help = kit::target(kit::help(words), format!("Processing details: {name}"));
            column
                .child(kit::reveal::revealed(
                    kit::v_flex()
                        .gap(XS)
                        .child(line.child(kit::target(
                            kit::secondary_text(title),
                            format!("Process time: {name}"),
                        )))
                        .child(help),
                    reveal.then_some(kit::reveal::Align::Least),
                ))
                .children(preview(cx))
        } else {
            column.child(line)
        };
    }
    if let Some((words, destination)) = confirm_again {
        column = column.child(
            div().max_w(READER_MEASURE).child(
                kit::Message::new(kit::Tone::Info, words)
                    .detail(div().children(preview(cx)))
                    .action(
                        kit::Button::secondary(id(format!("recording-not-now-{key}")), "Not now")
                            .density(Density::Read)
                            .on_click(on(cx, path.clone(), RecordingAct::AgainNotNow)),
                    )
                    .action(
                        kit::Button::destructive(
                            id(format!("recording-replace-{key}")),
                            "Replace the results",
                        )
                        .density(Density::Read)
                        .on_click(on(
                            cx,
                            path.clone(),
                            RecordingAct::AgainReplace(destination),
                        )),
                    ),
            ),
        );
    }
    let marked = !markers.is_empty();
    if marked {
        column = column
            .child(kit::gap(S))
            .child(kit::group_heading("Events marked in this recording", markers.len(), true))
            .child(kit::secondary_text("These events were suggested from the transcript. Only events you add go on the Timeline.",
            ));
        if blocked && markers.iter().any(|marker| marker.added.is_none()) {
            column = column.child(timeline_problem(
                id(format!("recording-timeline-{key}")),
                cx,
            ));
        }
        for marker in markers {
            let index = marker.index;
            let mut facts = kit::wrapping_row().gap(S);
            if let Some(at) = marker.at.clone() {
                facts = facts.child(
                    kit::Link::new(id(format!("marker-at-{key}-{index}")), at)
                        .hint("Read the transcript here")
                        .on_click(on(
                            cx,
                            path.clone(),
                            RecordingAct::ReadMarker(marker.suggestion.clone()),
                        )),
                );
            }
            facts = facts.child(kit::secondary_text(marker.facts.clone()));
            let action = match &marker.added {
                Some(event) => kit::status_link(
                    id(format!("marker-on-timeline-{key}-{index}")),
                    kit::Status::new(icons::OK, ON_TIMELINE, c.result.success),
                )
                .on_click(on(cx, path.clone(), RecordingAct::OpenEvent(event.clone())))
                .into_any_element(),
                None => marker_add(
                    id(format!("marker-add-{key}-{index}")),
                    format!("Add to Timeline: {} ({index})", marker.title),
                    path.clone(),
                    marker.suggestion,
                    blocked,
                    cx,
                )
                .into_any_element(),
            };
            // Keep one action slot even when it falls below the facts.
            // Adding a marker must not change the width left for its title.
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
                            .child(kit::icon(marker.icon, Type::Body, c.muted))
                            .child(
                                kit::v_flex()
                                    .min_w_0()
                                    .child(kit::body_text(marker.title.clone()))
                                    .child(facts),
                            ),
                    )
                    .child(
                        kit::v_flex()
                            .w(action_width)
                            .flex_none()
                            .child(kit::flex_row().child(action))
                            .when(!marker.placement.is_empty(), |slot| {
                                slot.child(kit::secondary_text(marker.placement))
                            }),
                    ),
            );
        }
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

/// Reveal a finished WAV without opening a player. A moved clip leaves the folder.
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

fn timeline_problem(id: ElementId, cx: &mut Context<SplatRoot>) -> kit::Link {
    kit::Link::new(id, "Check the Timeline file before adding events")
        .small()
        .wrap()
        .on_click(cx.listener(|root, _, _, cx| root.show_page(crate::Page::Timeline, cx)))
}

fn marker_add(
    id: ElementId,
    name: String,
    path: PathBuf,
    suggestion: std::sync::Arc<crate::sessions::page::Suggestion>,
    blocked: bool,
    cx: &mut Context<SplatRoot>,
) -> kit::Button {
    kit::Button::row_add(id)
        .name(name)
        .blocked(blocked.then_some("The Timeline file must be repaired first."))
        .on_click(on(cx, path, RecordingAct::AddMarker(suggestion)))
}

/// A recording's text, one part at a time (`reading_view`).
fn reading(
    root: &mut SplatRoot,
    width: gpui::Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let Some(view) = root.app.sessions.gv_reading_view(&root.app.timeline) else {
        return div().into_any_element();
    };
    let ReadingView {
        opened,
        audio,
        error,
        marker,
        name,
        views,
        made,
        add_to_notes,
        short_of,
        draft_note,
        part,
        times,
        body,
        full_text,
    } = view;
    if opened {
        root.pages.sessions.reading[usize::from(made)] = gpui::ScrollHandle::new();
        root.pages.sessions.recording_find.leave();
        root.pages.sessions.recording_excerpt[usize::from(made)] = None;
    }
    let find = root.pages.sessions.recording_find.clone();
    let back = kit::Button::quiet("reading-back", "All recordings")
        .name("Back to recordings")
        .icon(icons::HISTORY_BACK)
        .fit()
        .on_click(kit::clicked(cx, |root| {
            root.app.sessions.gv_close_reading();
        }));
    let notes = add_to_notes.map(|listed| {
        if listed {
            kit::status(&kit::Status::new(icons::OK, "In notes", c.document.saved))
                .into_any_element()
        } else {
            kit::Button::secondary("reading-add-to-notes", "Add to notes")
                .density(Density::Read)
                .on_click(kit::clicked(cx, |root| {
                    root.app.sessions.gv_summary_to_notes();
                }))
                .into_any_element()
        }
    });
    let owner = id(format!("reading-{name}-{made}-{part}"));
    let head = kit::button::inset_toolbar(back)
        .flex_wrap()
        .max_w(READER_MEASURE)
        .child(kit::secondary_text(name).min_w_0().flex_grow(1.0))
        .children(audio.map(|path| {
            kit::Link::new("reading-audio", "Open audio")
                .small()
                .on_click(open_audio(cx, path))
        }))
        .children(notes)
        .child(
            kit::IconButton::new("reading-find", icons::SEARCH, "Find in recording")
                .hint("Find in recording (Ctrl+F)")
                .on_click({
                    let find = find.clone();
                    move |_, window, cx| find.open(window, cx)
                }),
        );
    let chosen = views
        .iter()
        .position(|(index, _)| *index == made)
        .unwrap_or(0);
    let indices: Vec<_> = views.iter().map(|&(index, _)| index).collect();
    let tabs = kit::Segmented::new(
        "reading-views",
        views.iter().map(|&(_, label)| label),
        chosen,
    )
    .on_select(kit::on_edit(cx, move |root, at: &usize| {
        if let Some(made) = indices.get(*at) {
            root.app.sessions.gv_read_made(*made);
        }
    }));
    let tabs = if tabs.width(window) <= width {
        tabs.into_any_element()
    } else {
        // Keep Ctrl+Tab in the reader even when only its current choice fits.
        tabs.in_menu(window, cx);
        kit::Dropdown::keyed("reading-choice", "Recording view", views, Some(made))
            .small()
            .on_select(kit::on_edit(cx, |root, made: &u8| {
                root.app.sessions.gv_read_made(*made)
            }))
            .into_any_element()
    };
    let problem = error.map(|words| {
        kit::Message::new(kit::Tone::Error, words).action(
            kit::Button::secondary("reading-retry", "Try again").on_click(kit::clicked(
                cx,
                move |root| {
                    root.app.sessions.gv_read_made(made);
                },
            )),
        )
    });
    let short = short_of.map(|(done, parts)| {
        kit::Message::new(
            kit::Tone::Warning,
            format!(
                "Transcribed so far: {done} of {parts} parts. Continue processing adds the rest."
            ),
        )
    });
    let draft = draft_note.then(|| {
        kit::secondary_text("This draft was written automatically. Check it against your memory.")
    });
    let count = times.len();
    let parts = (count > 1).then(|| {
        let choices = times
            .into_iter()
            .enumerate()
            .map(|(index, at)| (index, format!("{} of {count} · {at}", index + 1)));
        kit::h_flex()
            .gap(XS)
            .max_w(theme::PANEL_MIN_WIDTH)
            .child(
                kit::IconButton::new("reading-earlier", icons::PREVIOUS, "Earlier part")
                    .blocked((part == 0).then_some("This is the first part."))
                    .on_click(kit::clicked(cx, move |root| {
                        root.app.sessions.gv_read_part(part.saturating_sub(1));
                    })),
            )
            .child(
                div().flex_1().min_w_0().child(
                    kit::Dropdown::keyed("reading-part", "Go to a time", choices, Some(part))
                        .small()
                        .on_select(kit::on_edit(cx, |root, at: &usize| {
                            root.app.sessions.gv_read_part(*at);
                        })),
                ),
            )
            .child(
                kit::IconButton::new("reading-later", icons::NEXT, "Later part")
                    .blocked((part + 1 == count).then_some("This is the last part."))
                    .on_click(kit::clicked(cx, move |root| {
                        root.app.sessions.gv_read_part(part + 1);
                    })),
            )
    });
    let jump = if find.is_open() {
        let find = find.clone();
        Some(
            kit::Button::secondary("reading-jump", "Go to match")
                .density(Density::Read)
                .blocked(
                    find.current_source()
                        .is_none()
                        .then_some("Find a match first."),
                )
                .on_click(cx.listener(move |root, _, window, cx| {
                    let Some(byte) = find.current_source() else {
                        return;
                    };
                    find.close(window, cx);
                    let passage = root.app.sessions.gv_go_to_match(byte);
                    let state = &mut root.pages.sessions;
                    state.recording_excerpt[usize::from(made)] =
                        passage.and_then(|(path, bytes)| {
                            let file = super::note::document(&root.app.campaigns, &path)?;
                            let scroll = &mut state.reading[usize::from(made)];
                            *scroll = gpui::ScrollHandle::new();
                            let excerpt = kit::markdown::Excerpt::new(file.id(), bytes, scroll);
                            Some((file, excerpt))
                        });
                    cx.notify();
                })),
        )
    } else {
        None
    };
    let (scroll, content) = if find.is_open() {
        let scroll = &root.pages.sessions.found_recording;
        let text = kit::markdown("recording-search-text", full_text)
            .compact()
            .jump_in(scroll)
            .find(&find);
        (
            scroll,
            div().max_w(READER_MEASURE).child(text).into_any_element(),
        )
    } else {
        (
            &root.pages.sessions.reading[usize::from(made)],
            if let Some((file, excerpt)) = &root.pages.sessions.recording_excerpt[usize::from(made)]
            {
                div()
                    .w_full()
                    .max_w(READER_MEASURE)
                    .child(
                        kit::markdown("reading-passage", body)
                            .compact()
                            .document(file.clone())
                            .jump_in(&root.pages.sessions.reading[usize::from(made)])
                            .excerpt(Some(excerpt)),
                    )
                    .into_any_element()
            } else {
                reading_text(
                    made,
                    part,
                    body,
                    marker,
                    opened,
                    root.app.timeline.unreadable().is_some(),
                    cx,
                )
            },
        )
    };
    kit::tabs::scope(kit::v_flex(), "reading-views")
        .size_full()
        .relative()
        .on_action(find.on_find())
        .child(find.region())
        .gap(XS)
        .child(head)
        .child(tabs)
        .children(short)
        .children(problem)
        .children(parts.filter(|_| !find.is_open()))
        .children(jump.map(|button| kit::button::flush_line([button])))
        .child(
            kit::target(div().flex_1().min_h_0(), "Recording text").child(
                kit::scroll::scroll_column_with(
                    "reading-body",
                    scroll,
                    kit::v_flex()
                        .relative()
                        .children(draft)
                        .child(kit::markdown::select::entry(owner, None))
                        .child(content)
                        .child(kit::markdown::select::end()),
                ),
            ),
        )
        .children(find.is_open().then(|| {
            kit::FindBar::new("recording-find", &find)
                .stacked(true)
                .placeholder("Find in recording")
        }))
        .into_any_element()
}

/// The selected comment's own line, with its action immediately after its words.
fn reading_text(
    made: u8,
    part: usize,
    body: std::sync::Arc<str>,
    marker: Option<MarkerLine>,
    opened: bool,
    blocked: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let text = |words: std::sync::Arc<str>, suffix: &str| {
        kit::markdown(id(format!("reading-text-{made}-{part}{suffix}")), words).compact()
    };
    let column = div().w_full().max_w(READER_MEASURE);
    let Some(MarkerLine {
        facts,
        words,
        after,
        path,
        action,
    }) = marker
    else {
        return column.child(text(body, "")).into_any_element();
    };
    let c = colors();
    let needs_repair = blocked && matches!(action, MarkerAction::Add(_));
    let action = match action {
        MarkerAction::Changed => {
            kit::text(Type::Small, c.result.warning, "The recording changed.").into_any_element()
        }
        MarkerAction::Added(event) => kit::status_link(
            "reading-marker-on-timeline",
            kit::Status::new(icons::OK, ON_TIMELINE, c.result.success),
        )
        .on_click(on(cx, path, RecordingAct::OpenEvent(event)))
        .into_any_element(),
        MarkerAction::Add(suggestion) => marker_add(
            "reading-marker-add".into(),
            "Add this event to the Timeline".into(),
            path,
            suggestion,
            blocked,
            cx,
        )
        .into_any_element(),
    };
    let line = div()
        .relative()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(S)
        .child(
            kit::text(Type::ProseStrong, c.text, words)
                .min_w_0()
                .max_w_full(),
        )
        .children((!facts.is_empty()).then(|| kit::secondary_text(facts)))
        .child(action)
        .children(needs_repair.then(|| timeline_problem("reading-timeline".into(), cx)))
        .when(opened, |line| {
            line.child(kit::reveal::reveal(kit::reveal::Align::Top))
        });
    column
        .flex()
        .flex_col()
        .gap(theme::LINE_GAP)
        .when(!body.is_empty(), |column| {
            column.child(text(body, "-before"))
        })
        .child(kit::target(line, "Marker line"))
        .when(!after.is_empty(), |column| {
            column.child(text(after, "-after"))
        })
        .into_any_element()
}

/// `Delete this recording?`, while one waits for the DM's choice.
pub(super) fn delete_dialog(
    root: &mut SplatRoot,
    window: &gpui::Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let (title, files) = root.app.sessions.gv_confirm_delete()?;
    // The words come from where the files go, as the delete does (`RecordingShown::bin`).
    let (words, confirm) = if root.app.sessions.gv_delete_to_trash() {
        (
            "Move these files to the Trash. The Timeline stays as it is.",
            "Delete recording",
        )
    } else {
        (
            "This disk has no Trash. Splat will delete these files for good. You cannot undo this. The Timeline stays as it is.",
            "Delete for good",
        )
    };
    let entity = cx.entity().downgrade();
    Some(
        kit::Dialog::new("delete-recording", format!("Delete recording · {title}?"))
            .child(kit::body_text(words))
            .child(kit::help(files))
            .action(
                kit::Button::destructive("delete-recording-confirm", confirm).on_click(
                    kit::clicked(cx, |root| {
                        root.app.sessions.gv_delete_recording();
                    }),
                ),
            )
            .action(
                kit::Button::secondary("delete-recording-keep", "Keep the recording").on_click(
                    kit::clicked(cx, |root| {
                        root.app.sessions.gv_keep_recording();
                    }),
                ),
            )
            .on_escape(move |_, cx| {
                let _ = entity.update(cx, |root, cx| {
                    root.app.sessions.gv_keep_recording();
                    cx.notify();
                });
            })
            .present(window, cx),
    )
}

use kit::WithTooltip as _;

trait IntoStatusElement {
    fn into_element(self) -> AnyElement;
}

impl IntoStatusElement for kit::Status {
    fn into_element(self) -> AnyElement {
        kit::status(&self).into_any_element()
    }
}
