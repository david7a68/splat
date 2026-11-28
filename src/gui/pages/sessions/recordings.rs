//! The session's recordings (`Sessions::recordings_tab`): one row per recording with its size,
//! state, live lines, results and actions, its marked events, and the text being read
//! (`reading_view`); and the dialog that deletes a recording (`delete_dialog`).
use crate::design::outcome::plain::ChoiceForm as Kind;
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::sessions::page::gpui_facade::{MarkerLine, ReadingView, RecordingAct, RecordingRow};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, ScrollHandle, SharedString, Styled,
    Window, canvas, div, prelude::*,
};
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use theme::{Density, L, LIST_MEASURE, READER_MEASURE, S, Type, XS, colors};

fn id(words: impl std::fmt::Display) -> ElementId {
    ElementId::Name(SharedString::from(words.to_string()))
}

/// The recording text's GPUI state.
#[derive(Default)]
pub(crate) struct ReadingState {
    pub(super) scroll: ScrollHandle,
    /// The marker's line reached the column's top (or as near as the text lets it) in the last
    /// frame: the scroll is the DM's from now on.
    landed: Rc<Cell<bool>>,
    /// The reading these belong to (`gv_reading_opened`): a newly opened one gets its own.
    opened: u64,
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

pub(super) fn render(
    root: &mut SplatRoot,
    _window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    if root.app.sessions.gv_reading() {
        return reading(root, cx);
    }
    if let Some((words, settings)) = root.app.sessions.gv_recordings_empty(&root.app.processing) {
        let action = settings.then(|| {
            kit::Button::quiet("recordings-open-settings", "Open Settings").on_click(cx.listener(
                |root, _, _, cx| {
                    root.app.sessions.gv_open_settings();
                    cx.notify();
                },
            ))
        });
        return div()
            .pt(theme::M)
            .child(kit::empty_state(
                icons::RECORD,
                "Session recordings",
                words,
                action,
            ))
            .into_any_element();
    }
    let app = &mut root.app;
    let rows = app
        .sessions
        .gv_recording_rows(&app.processing, &app.timeline);
    let rows: Vec<AnyElement> = rows.into_iter().map(|row| self::row(row, cx)).collect();
    kit::scroll_column(
        "session-recordings",
        div()
            .flex()
            .flex_col()
            .max_w(LIST_MEASURE)
            .pr(theme::M)
            .children(rows),
    )
    .into_any_element()
}

fn row(row: RecordingRow, cx: &mut Context<SplatRoot>) -> AnyElement {
    let c = colors();
    let RecordingRow {
        path,
        title,
        name,
        size,
        status,
        processing,
        live_line,
        sentences,
        views,
        process_again,
        delete_blocked,
        actions,
        reason_link,
        destination,
        confirm_again,
        markers,
    } = row;
    let key = path.display().to_string();
    let mut menu = kit::MenuButton::new(
        id(format!("recording-menu-{key}")),
        kit::Button::quiet(id(format!("recording-menu-button-{key}")), "")
            .icon(icons::EXPAND)
            .name(format!("More actions for {title}"))
            .density(Density::Read),
    );
    if let Some(blocked) = process_again {
        menu = menu.item(
            kit::MenuItem::new("Process again…")
                .blocked(blocked)
                .on_click(on(cx, path.clone(), RecordingAct::ProcessAgain)),
        );
    }
    menu = menu.item(
        kit::MenuItem::new("Delete…")
            .blocked(delete_blocked)
            .on_click(on(cx, path.clone(), RecordingAct::Delete)),
    );
    let head = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(L)
        .min_h(Density::Read.control())
        .child(kit::text(Type::Strong, c.text, title.clone()))
        .child(menu);
    let mut column = div()
        .flex()
        .flex_col()
        .gap(XS)
        .pt(S)
        .child(head)
        .child(kit::text(Type::Small, c.muted, size));
    if let Some(processing) = processing {
        column = column.child(kit::text(Type::Small, c.muted, processing.words));
        column = column.child(if processing.cancelling {
            kit::text(
                Type::Small,
                c.muted,
                "Cancelling. This ends after the current step.",
            )
            .into_any_element()
        } else {
            kit::Button::quiet(id(format!("recording-cancel-{key}")), "Cancel")
                .name("Cancel processing")
                .density(Density::Read)
                .line_start()
                .on_click(on(cx, path.clone(), RecordingAct::Cancel))
                .into_any_element()
        });
    } else if let Some(status) = status {
        column = column.child(
            kit::Status::new(status.icon, status.word, theme::color(status.word_color()))
                .icon_color(theme::color(status.icon_color()))
                .into_element(),
        );
    }
    if let (Some((time, sound)), Some(status)) = (live_line, status) {
        column = column.child(
            div()
                .flex()
                .flex_row()
                .child(kit::text(
                    Type::Small,
                    theme::color(status.word_color()),
                    time,
                ))
                .child(kit::text(Type::Small, c.muted, sound)),
        );
    }
    for (at, (words, hover)) in sentences.into_iter().enumerate() {
        let sentence = kit::text(Type::Small, c.muted, words).max_w(READER_MEASURE);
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
        let mut links = div().flex().flex_row().flex_wrap().gap(S);
        for (made, words) in views {
            links = links.child(
                kit::Link::new(id(format!("recording-read-{key}-{made}")), words)
                    .hint(format!("Read this for {name}"))
                    .on_click(on(cx, path.clone(), RecordingAct::Read(made))),
            );
        }
        column = column.child(links);
    }
    if !actions.is_empty() || reason_link.is_some() {
        let mut line = div().flex().flex_row().flex_wrap().items_center().gap(S);
        // A blocked choice says why beside it, as egui's `blocked_reason` did (`Stop recording
        // first.`), unless the reason is a link of its own.
        let why = actions
            .iter()
            .find_map(|choice| choice.blocked.clone())
            .filter(|_| reason_link.is_none());
        for choice in actions {
            let element_id = id(format!("recording-{}-{key}", choice.words));
            let click = on(cx, path.clone(), choice.act.clone());
            let mut button = match choice.kind {
                Kind::Primary => kit::Button::primary(element_id, choice.words),
                Kind::Link => kit::Button::quiet(element_id, choice.words),
                _ => kit::Button::secondary(element_id, choice.words),
            }
            .name(format!("{}: {name}", choice.words))
            .density(Density::Read)
            .blocked(choice.blocked);
            if let Some(hover) = choice.hover {
                button = button.hint(hover);
            }
            line = line.child(button.on_click(click));
        }
        if let Some(why) = why {
            line = line.child(kit::target(
                kit::text(Type::Small, colors().muted, why.clone()),
                why,
            ));
        }
        if let Some((words, key_needed)) = reason_link {
            line = line.child(
                kit::Link::new(id(format!("recording-reason-{key}")), words)
                    .small()
                    .on_click(on(cx, path.clone(), RecordingAct::OpenSettings(key_needed))),
            );
        }
        column = column.child(line);
    }
    if let Some(destination) = destination {
        column = column.child(kit::help(destination));
    }
    if let Some(words) = confirm_again {
        column = column.child(
            div().max_w(READER_MEASURE).child(
                kit::Message::new(kit::Tone::Info, words)
                    .action(
                        kit::Button::secondary(id(format!("recording-not-now-{key}")), "Not now")
                            .density(Density::Read)
                            .on_click(on(cx, path.clone(), RecordingAct::AgainNotNow)),
                    )
                    .destructive(
                        kit::Button::destructive(
                            id(format!("recording-replace-{key}")),
                            "Replace the results",
                        )
                        .density(Density::Read)
                        .on_click(on(
                            cx,
                            path.clone(),
                            RecordingAct::AgainReplace,
                        )),
                    ),
            ),
        );
    }
    let marked = !markers.is_empty();
    if marked {
        column = column
            .child(kit::gap(S))
            .child(kit::heading(
                kit::Heading::Group {
                    title: "Events marked in this recording",
                    count: markers.len(),
                },
                true,
            ))
            .child(kit::text(
                Type::Small,
                c.muted,
                "These events were suggested from the transcript. Only events you add go on the timeline.",
            ));
        for marker in markers {
            let index = marker.index;
            let mut facts = div().flex().flex_row().flex_wrap().items_center().gap(S);
            if let Some(at) = marker.at.clone() {
                facts = facts.child(
                    kit::Link::new(id(format!("marker-at-{key}-{index}")), at)
                        .hint("Read the transcript here")
                        .on_click(on(
                            cx,
                            path.clone(),
                            RecordingAct::ReadMarker(marker.place.clone()),
                        )),
                );
            }
            facts = facts.child(kit::text(Type::Small, c.muted, marker.facts.clone()));
            let action = match &marker.added {
                Some(event) => kit::status_link(
                    id(format!("marker-on-timeline-{key}-{index}")),
                    kit::Status::new(icons::OK, "On the timeline", c.result.success),
                )
                .on_click(on(cx, path.clone(), RecordingAct::OpenEvent(event.clone())))
                .into_any_element(),
                None => kit::Button::secondary(id(format!("marker-add-{key}-{index}")), "Add")
                    .name(format!("Add to timeline: {} ({index})", marker.title))
                    .density(Density::Read)
                    .on_click(on(
                        cx,
                        path.clone(),
                        RecordingAct::AddMarker(marker.place.clone()),
                    ))
                    .into_any_element(),
            };
            column = column.child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(L)
                    .max_w(READER_MEASURE + L * 6.0)
                    .py(S)
                    .border_b(theme::HAIRLINE_WIDTH)
                    .border_color(c.hairline)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_start()
                            .gap(S)
                            .flex_1()
                            .min_w_0()
                            .child(kit::icon(marker.icon, Type::Body, c.muted))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .min_w_0()
                                    .child(kit::text(Type::Body, c.text, marker.title.clone()))
                                    .child(facts)
                                    .when(!marker.placement.is_empty(), |column| {
                                        column.child(kit::text(
                                            Type::Small,
                                            c.muted,
                                            marker.placement.clone(),
                                        ))
                                    }),
                            ),
                    )
                    .child(action),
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

/// A recording's text, one part at a time (`reading_view`).
fn reading(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let c = colors();
    // A newly opened reading starts at its own top, with no reveal of the last one's: the DM's
    // scroll stays only while that reading stays open.
    let opened = root.app.sessions.gv_reading_opened();
    let state = &mut root.pages.sessions.reading;
    if state.opened != opened {
        *state = ReadingState {
            opened,
            ..ReadingState::default()
        };
    }
    if root.pages.sessions.reading.landed.take() {
        root.app.sessions.gv_reading_marked();
    }
    let Some(view) = root.app.sessions.gv_reading_view(&root.app.timeline) else {
        return div().into_any_element();
    };
    let path = root.app.sessions.gv_reading_path().unwrap_or_default();
    let blocked = root.app.timeline.unreadable.is_some();
    let scroll = root.pages.sessions.reading.scroll.clone();
    let landed = root.pages.sessions.reading.landed.clone();
    let ReadingView {
        name,
        views,
        made,
        add_to_notes,
        short_of,
        draft_note,
        part,
        times,
        body,
        marker,
    } = view;
    let back = kit::Button::quiet("reading-back", "Back to recordings")
        .icon(icons::HISTORY_BACK)
        .on_click(cx.listener(|root, _, _, cx| {
            root.app.sessions.gv_close_reading();
            cx.notify();
        }));
    let notes = add_to_notes.map(|listed| {
        if listed {
            kit::status(&kit::Status::new(icons::OK, "In notes", c.document.saved))
                .into_any_element()
        } else {
            kit::Button::secondary("reading-add-to-notes", "Add to notes")
                .density(Density::Read)
                .on_click(cx.listener(|root, _, _, cx| {
                    root.app.sessions.gv_summary_to_notes();
                    cx.notify();
                }))
                .into_any_element()
        }
    });
    let head = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(S)
        .max_w(READER_MEASURE)
        .child(back)
        .child(kit::text(Type::Small, c.muted, name).flex_1())
        .children(notes);
    let chosen = views
        .iter()
        .position(|(index, _)| *index == made)
        .unwrap_or(0);
    let indices: Vec<u8> = views.iter().map(|(index, _)| *index).collect();
    let tabs = kit::Segmented::new(
        "reading-views",
        views.iter().map(|(_, words)| *words).collect::<Vec<_>>(),
        chosen,
    )
    .on_select(cx.listener(move |root, at: &usize, _, cx| {
        if let Some(made) = indices.get(*at) {
            root.app.sessions.gv_read_made(*made);
            cx.notify();
        }
    }));
    let short = short_of.map(|(done, parts)| {
        kit::Message::new(
            kit::Tone::Warning,
            format!(
                "Transcribed so far: {done} of {parts} parts. Continue processing adds the rest."
            ),
        )
    });
    let draft = draft_note.then(|| {
        kit::text(
            Type::Small,
            c.muted,
            "This draft was written automatically. Check it against your memory.",
        )
    });
    let count = times.len();
    let parts = (count > 1).then(|| {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(S)
            .child(
                kit::Button::quiet("reading-earlier", "Earlier")
                    .icon(icons::UP)
                    .name("Earlier part")
                    .density(Density::Read)
                    .line_start()
                    .blocked((part == 0).then_some("This is the first part."))
                    .on_click(cx.listener(move |root, _, _, cx| {
                        root.app.sessions.gv_read_part(part.saturating_sub(1));
                        cx.notify();
                    })),
            )
            .child(kit::text(
                Type::Small,
                c.muted,
                format!("Part {} of {count}", part + 1),
            ))
            .child(
                kit::Dropdown::new("reading-part", "Go to a time", times.clone(), Some(part))
                    .width(theme::L * 7.5)
                    .on_select(cx.listener(|root, at: &usize, _, cx| {
                        root.app.sessions.gv_read_part(*at);
                        cx.notify();
                    })),
            )
            .child(
                kit::Button::quiet("reading-later", "Later")
                    .icon(icons::DOWN)
                    .name("Later part")
                    .density(Density::Read)
                    .blocked((part + 1 == count).then_some("This is the last part."))
                    .on_click(cx.listener(move |root, _, _, cx| {
                        root.app.sessions.gv_read_part(part + 1);
                        cx.notify();
                    })),
            )
    });
    div()
        .flex()
        .flex_col()
        .size_full()
        .gap(XS)
        .child(head)
        .child(tabs)
        .children(short)
        .children(draft)
        .children(parts)
        .child(
            kit::target(div().flex_1().min_h_0(), "Recording text").child(
                kit::scroll::scroll_column_with(
                    "reading-body",
                    &scroll,
                    reading_text(
                        made,
                        part,
                        body,
                        marker,
                        (&path, blocked),
                        (&scroll, landed),
                        cx,
                    ),
                ),
            ),
        )
        .into_any_element()
}

/// The part's words. Opened at a marker, as egui's: the words before its line, its line with
/// its own Add or `On the timeline`, and the words after; the line goes to the column's top
/// until it is there (M0481).
fn reading_text(
    made: u8,
    part: usize,
    body: String,
    marker: Option<MarkerLine>,
    (path, blocked): (&std::path::Path, bool),
    (scroll, landed): (&ScrollHandle, Rc<Cell<bool>>),
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let text = |words: &str, at: &str| {
        kit::markdown(
            id(format!("reading-text-{made}-{part}{at}")),
            words.to_owned(),
        )
    };
    let Some(marker) = marker else {
        return div()
            .max_w(READER_MEASURE)
            .child(text(&body, ""))
            .into_any_element();
    };
    let c = colors();
    // The marker's own act, by its key. A marker gone from the recording's list since the text
    // opened has none.
    let action = match marker.added {
        Some(event) => Some(
            kit::status_link(
                "reading-marker-on-timeline",
                kit::Status::new(icons::OK, "On the timeline", c.result.success),
            )
            .on_click(on(cx, path.to_owned(), RecordingAct::OpenEvent(event)))
            .into_any_element(),
        ),
        None if marker.listed => Some(
            kit::Button::secondary("reading-marker-add", "Add")
                .name("Add this event to the timeline")
                .density(Density::Read)
                .blocked(blocked.then_some("The timeline file must be repaired first."))
                .on_click(on(
                    cx,
                    path.to_owned(),
                    RecordingAct::AddMarker(marker.place.clone()),
                ))
                .into_any_element(),
        ),
        None => None,
    };
    let line = div()
        .id("reading-marker-line")
        .relative()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(S)
        // The marker's words are one bold line in the text (`reading_words`): drawn as text, so
        // its act follows them on the line, as egui's did.
        .child(kit::text(
            Type::ProseStrong,
            c.text,
            body[marker.at..marker.end]
                .trim()
                .trim_matches('*')
                .to_owned(),
        ))
        .children(action)
        .when(marker.reveal, |line| {
            line.child(reveal_top(scroll.clone(), landed))
        });
    let line = kit::target(line, "Marker line");
    div()
        .max_w(READER_MEASURE)
        .flex()
        .flex_col()
        .gap(theme::LINE_GAP)
        .when(marker.at > 0, |column| {
            column.child(text(&body[..marker.at], "-before"))
        })
        .child(line)
        .when(marker.end < body.len(), |column| {
            column.child(text(&body[marker.end..], "-after"))
        })
        .into_any_element()
}

/// Over the marker's line: scrolls the column so the line's top is the column's top, and says
/// when no scroll is left to make (`landed`).
fn reveal_top(handle: ScrollHandle, landed: Rc<Cell<bool>>) -> impl IntoElement {
    canvas(
        move |bounds, window: &mut Window, _| {
            let now = handle.offset();
            let y = kit::reveal::offset_for(
                bounds,
                handle.bounds(),
                now.y,
                handle.max_offset().y,
                kit::reveal::Align::Top,
            );
            if y != now.y {
                handle.set_offset(gpui::point(now.x, y));
            } else {
                landed.set(true);
            }
            window.refresh();
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// `Delete this recording?`, while one waits for the DM's choice.
pub(super) fn delete_dialog(
    root: &mut SplatRoot,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let title = root.app.sessions.gv_confirm_delete()?;
    let entity = cx.entity().downgrade();
    Some(
        kit::Dialog::new("delete-recording", "Delete this recording?")
            .child(kit::text(
                Type::Body,
                colors().text,
                format!(
                    "This deletes the recording of {title}, its transcripts and its summary. You cannot undo this. The timeline stays as it is."
                ),
            ))
            .destructive(
                kit::Button::destructive("delete-recording-confirm", "Delete recording").on_click(
                    cx.listener(|root, _, _, cx| {
                        root.app.sessions.gv_delete_recording();
                        cx.notify();
                    }),
                ),
            )
            .action(
                kit::Button::secondary("delete-recording-keep", "Keep the recording").on_click(
                    cx.listener(|root, _, _, cx| {
                        root.app.sessions.gv_keep_recording();
                        cx.notify();
                    }),
                ),
            )
            .on_escape(move |_, cx| {
                let _ = entity.update(cx, |root, cx| {
                    root.app.sessions.gv_keep_recording();
                    cx.notify();
                });
            })
            .into_any_element(),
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
