//! The page's larger part: the held NPC's row, then
//! the repair, an unreadable note, a creation form or the held NPC's card, a checks view, the
//! open note, or no note. Each is a pane whose messages sit in its footer.
use super::{SplatRoot, act, footer, on_key, on_words};
use crate::design::DiskConflictChoice;
use crate::design::save_row::{Changed, Diagnosis, DraftOrigin, DraftState, Primary, SaveWeight};
use crate::gui::theme::TypeFace;
use crate::gui::{icons, kit, theme};
use crate::lookup::{ContentIndex, Item};
use crate::persistence::Campaign;
use crate::world::edit::DraftValue;
use crate::world::page::{CardAct, Pane, View};
use gpui::{
    AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, Window, div, prelude::*,
    px,
};

/// The pane the page shows now.
pub(super) fn render(
    root: &mut SplatRoot,
    campaign: &Campaign,
    index: &ContentIndex,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let held = root.app.world_page.held_name().map(str::to_owned);
    let pane = match root.app.world_page.pane(index) {
        Pane::Repair => repair(root, campaign, cx),
        Pane::Unread => unread(root, campaign, index, cx),
        Pane::Creation => creation(root, index, cx),
        Pane::Checks(view) => checks(root, campaign, index, view, cx),
        Pane::Note(at) => super::reader::render(root, campaign, index, at, window, cx),
        Pane::Empty => empty(root, campaign, index, cx),
    };
    kit::v_flex()
        .size_full()
        .when_some(held, |column, name| {
            column
                .child(held_row(&name, cx))
                .child(kit::rule().mb(theme::S))
        })
        .child(div().flex_1().min_h_0().child(pane))
        .into_any_element()
}

/// A separate draft above the reader. Its status comes before the NPC's name.
fn held_row(name: &str, cx: &mut Context<SplatRoot>) -> AnyElement {
    let c = theme::colors();
    let row = kit::wrapping_row()
        .gap(theme::S)
        .pb(theme::S)
        .child(kit::status(&kit::Status::new(
            icons::DRAFT,
            crate::world::UNSAVED_NPC,
            c.document.unsaved,
        )))
        .child(kit::body_text(name.to_owned()))
        .child(kit::text(theme::Type::Body, c.muted, "·"))
        .child(
            kit::Link::new("world-held-show", "Show").on_click(kit::clicked(cx, |root| {
                root.app.world_page.press_show_held();
            })),
        );
    kit::target(row, format!("{}: {name}", crate::world::UNSAVED_NPC)).into_any_element()
}

/// A pane with its footer lines.
fn pane(
    id: impl Into<gpui::ElementId>,
    footer: Vec<AnyElement>,
    body: impl IntoElement,
) -> AnyElement {
    let mut pane = kit::Pane::new(id).flush().scope(&super::detail_scope());
    for line in footer {
        pane = pane.footer(line);
    }
    pane.child(body).into_any_element()
}

/// No note open: the advice, with the page's result and lost Log lines in the footer.
fn empty(
    root: &mut SplatRoot,
    campaign: &Campaign,
    index: &ContentIndex,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let lines = root
        .app
        .world_page
        .footer_plain(None, index, campaign, |_, _| {});
    let footer = footer::render(lines, cx);
    use crate::world::page::Layout;
    let (title, help) = match root.app.world_page.layout() {
        Layout::Storylines => (
            "Storylines",
            "Choose New, then Storyline, or use Make storyline on a session task.",
        ),
        Layout::Reminders => (
            "No reminders here",
            "In a storyline, start a bullet under Reminders with a link to a place or person.",
        ),
        _ => (
            "No note open",
            "Choose one from the list, or make a new one.",
        ),
    };
    pane(
        "world-empty",
        footer,
        kit::empty_state(icons::WORLD, title, help, None::<AnyElement>),
    )
}

/// A creation form, the held NPC's card, or the page's error with its Cancel.
fn creation(root: &mut SplatRoot, index: &ContentIndex, cx: &mut Context<SplatRoot>) -> AnyElement {
    let lines = root.app.world_page.creation_footer();
    let footer = footer::render(lines, cx);
    let mut column = kit::v_flex().max_w(theme::FORM_WIDTH + px(160.0));
    if let Some(place) = root.app.world_page.proposed_place() {
        column = column.child(
            kit::wrapping_row()
                .gap(theme::S)
                .child(kit::secondary_text(format!("Place · {place}")))
                .child(
                    kit::Button::quiet("world-clear-proposed", "Clear place").on_click(
                        kit::clicked(cx, |root| root.app.world_page.clear_proposed_place()),
                    ),
                ),
        );
    }
    if let Some(kind) = root.app.world_page.new_kind() {
        column = column.child(new_form(root, kind, index, cx));
    }
    let run_open = root.app.world_page.run_open();
    if let Some(card) = root.app.world_page.card(index) {
        column = column.child(card_view(card, run_open, cx));
    }
    let page = &root.app.world_page;
    if let Some((words, false)) = page.error_words() {
        // M0607: the error in place of the page's body, with its Cancel at the message's words.
        column = column.child(
            kit::Message::new(kit::Tone::Error, words.to_owned()).action(
                kit::Button::secondary("world-error-cancel", "Cancel")
                    .density(theme::Density::Read)
                    .on_click(kit::clicked(cx, |root| {
                        root.app.world_page.cancel_error();
                    })),
            ),
        );
    }
    pane("world-creation", footer, column)
}

/// Inline creation: the label title and the fields, `Create …` on the last field's line, then the
/// kept line: `Cancel`, then the reason or the file the name makes.
fn new_form(
    root: &mut SplatRoot,
    kind: &'static str,
    index: &ContentIndex,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let page = &root.app.world_page;
    let (name, note_type) = page.new_fields();
    let (name, note_type) = (name.to_owned(), note_type.to_owned());
    let (title, label) = match kind {
        "npc" => ("New NPC", "Create NPC"),
        "location" => ("New location", "Create location"),
        "storyline" => ("New storyline", "Create storyline"),
        _ => ("New note", "Create note"),
    };
    let reason = name.trim().is_empty().then_some("Type a name first.");
    let create = kit::Button::primary_when(!page.run_open(), "world-create", label)
        .blocked(reason)
        .on_click(act(cx, |root, campaign, _, _, _| {
            root.app.world_page.create(campaign);
        }));
    // Each field of the form: Enter creates, Escape cancels.
    let enter = |cx: &mut Context<SplatRoot>| {
        on_key(cx, |root, campaign, _, _, _| {
            root.app.world_page.create(campaign)
        })
    };
    let escape = |cx: &mut Context<SplatRoot>| {
        on_key(cx, |root, _, _, _, _| root.app.world_page.cancel_new())
    };
    let focus_name = root.app.world_page.take_focus_new_name();
    let name_field = kit::TextField::new(
        gpui::ElementId::Name(format!("world-new-name-{kind}").into()),
        name.clone(),
    )
    .name("Name")
    .focus(focus_name)
    .on_change(on_words(cx, |root, words| {
        root.app.world_page.set_new_name(words)
    }))
    .on_enter(enter(cx))
    .on_escape(escape(cx));
    // A field and its form's Create are one row, one control high: the button stands beside the
    // field itself, not beside its caption and help.
    let field_line = |caption: &'static str,
                      help: Option<gpui::SharedString>,
                      field: kit::TextField,
                      create: Option<kit::Button>| {
        kit::field(
            caption,
            help,
            None,
            kit::h_flex()
                .gap(theme::S)
                .child(div().w(theme::FORM_WIDTH).flex_shrink(1.0).child(field))
                .when_some(create, |line, create| line.child(create)),
        )
    };
    let mut form = kit::v_flex().child(kit::group_heading(title, 0, true));
    if kind == "note" {
        form = form.child(field_line("Name", None, name_field, None));
        let type_field = kit::TextField::new("world-new-type", note_type)
            .name("Type (optional)")
            .on_change(on_words(cx, |root, words| {
                root.app.world_page.set_note_type(words)
            }))
            .on_enter(enter(cx))
            .on_escape(escape(cx));
        form = form.child(field_line(
            "Type (optional)",
            Some("Leave empty for a plain note, or enter a type such as faction. For a quest, choose New, then Storyline.".into()),
            type_field,
            Some(create),
        ));
    } else {
        form = form.child(field_line("Name", None, name_field, Some(create)));
    }
    let detail = match (reason, kind) {
        (Some(reason), _) => Some(reason.to_owned()),
        (None, "npc") => Some(format!(
            "Will create {}",
            crate::world::new_entry_path(Some(index), &name, &crate::world::WorldType::NPC)
        )),
        _ => None,
    };
    form.child(
        kit::h_flex()
            .gap(theme::L)
            .min_h(theme::Density::Read.control())
            .child(
                kit::Button::quiet("world-new-cancel", "Cancel")
                    .density(theme::Density::Read)
                    .line_start()
                    .on_click(kit::clicked(cx, |root| {
                        root.app.world_page.cancel_new();
                    })),
            )
            .when_some(detail, |line, detail| {
                line.child(kit::secondary_text(detail))
            }),
    )
    .into_any_element()
}

/// The held NPC's card: its name and attributes, the names
/// help with `Copy the marker`, the tables it used and their problems, the file it will save,
/// then Save NPC, Reroll and Discard.
fn card_view(
    card: crate::world::page::CardView,
    run_open: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let act_on = |cx: &mut Context<SplatRoot>, card_act: CardAct| {
        act::<gpui::ClickEvent>(cx, move |root, campaign, index, _, cx| {
            if card_act == CardAct::CopiedMarker {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                    crate::world::model::NAMES_MARKER.to_owned(),
                ));
            }
            root.app.world_page.card_act(card_act, campaign, index);
        })
    };
    let mut column = kit::v_flex()
        .gap(theme::XS)
        .max_w(theme::READER_MEASURE)
        .child(kit::group_heading("Generated NPC", 0, true))
        .children(kit::npc_card::npc_parts(
            ("world-npc-name".into(), "world-npc-reroll".into()),
            &card.npc,
            on_words(cx, |root, words| {
                root.app.world_page.set_generated_name(words)
            }),
            None,
            |part| act_on(cx, CardAct::Reroll(part)),
        ));
    for (at, source) in card.sources.iter().enumerate() {
        let (kind, path) = source.split_once(": ").unwrap_or(("npc-name", source));
        let label = if kind == "npc-name" {
            "Names".to_owned()
        } else {
            crate::design::reader::human_label(kind)
        };
        let path = path.to_owned();
        column = column.child(
            kit::wrapping_row()
                .gap(theme::XS)
                .child(kit::secondary_text(format!("{label} from")))
                .child(
                    kit::Link::new(("world-card-source", at), path.clone())
                        .wrap()
                        .on_click(kit::clicked(cx, move |root| {
                            open_note(root, &path);
                        })),
                ),
        );
    }
    for (at, problem) in card.problems.iter().enumerate() {
        let path = problem.path.clone();
        column = column.child(
            kit::Message::new(kit::Tone::Warning, problem.message.clone()).action(
                kit::Button::secondary(
                    ("world-card-problem", at),
                    format!("Open {}", problem.path),
                )
                .density(theme::Density::Read)
                .hint(problem.marker.clone())
                .on_click(kit::clicked(cx, move |root| {
                    open_note(root, &path);
                })),
            ),
        );
    }
    let save = if run_open {
        kit::Button::secondary("world-card-save", "Save NPC")
    } else {
        kit::Button::primary("world-card-save", "Save NPC")
    };
    column = column
        .when_some(card.save_path, |column, path| {
            column.child(kit::secondary_text(format!("Will save {path}")))
        })
        // One line that wraps: `Discard` on a line of its own keeps its words at the text edge
        // (`kit::button::line`).
        .child(kit::button::line(
            [
                Some(
                    save.density(theme::Density::Read)
                        .on_click(act_on(cx, CardAct::Save)),
                ),
                Some(
                    kit::Button::secondary("world-card-again", "Reroll all")
                        .icon(icons::DICE)
                        .density(theme::Density::Read)
                        .on_click(act_on(cx, CardAct::Again)),
                ),
                card.can_undo_reroll.then(|| {
                    kit::npc_card::undo_reroll_button("world-card-undo-reroll")
                        .on_click(act_on(cx, CardAct::UndoReroll))
                }),
                Some(
                    kit::Button::quiet("world-card-discard", "Discard")
                        .density(theme::Density::Read)
                        .on_click(act_on(cx, CardAct::Discard)),
                ),
            ]
            .into_iter()
            .flatten(),
        ));
    if card.sources.is_empty() && card.problems.is_empty() {
        column = column
            .child(kit::help(crate::lookup::OWN_NAMES_HELP))
            .child(
                kit::Button::quiet("world-copy-marker", crate::lookup::COPY_MARKER)
                    .density(theme::Density::Read)
                    .line_start()
                    .hint(crate::world::model::NAMES_MARKER)
                    .on_click(act_on(cx, CardAct::CopiedMarker)),
            );
    }
    column.into_any_element()
}

/// A card's table file opens as a note link does (`markdown_view::send_note_link`):
/// the frame logic's `Splat::route` opens it in Lookup, by its path, not by a search.
pub(crate) fn open_note(root: &mut SplatRoot, path: &str) {
    crate::markdown_view::send_note_link(&root.ctx, path.to_owned(), None);
}

pub(super) fn answer_button(
    tick: crate::world::page::Tick,
    at: usize,
    question: &str,
    cx: &mut Context<SplatRoot>,
) -> kit::Button {
    kit::Button::quiet(("world-answer", at), "Answer…")
        .name(format!("Answer {question}"))
        .on_click(kit::clicked(cx, move |root| {
            root.pages.world.focus_answer = true;
            root.app.world_page.start_answer(tick.clone())
        }))
}

/// The checks views: Open questions (with a box to tick each) and Things to check.
fn checks(
    root: &mut SplatRoot,
    campaign: &Campaign,
    index: &ContentIndex,
    view: View,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let lines = root
        .app
        .world_page
        .footer_plain(None, index, campaign, |_, _| {});
    let footer = footer::render(lines, cx);
    let c = theme::colors();
    let Some(checks) = root.app.world_page.checks() else {
        return pane("world-checks", footer, div());
    };
    const ROWS: usize = crate::world::page::CHECK_ROWS;
    let note = |words: String| kit::secondary_text(words);
    let open = |cx: &mut Context<SplatRoot>, page: usize, heading: Option<String>| {
        let id = index.items[page].entry.id;
        act::<gpui::ClickEvent>(cx, move |root, _, index, _, _| {
            if let Some(page) = index.position(id) {
                root.app.world_page.press_open(index, page, heading.clone());
            }
        })
    };
    let mut column = kit::v_flex().gap(theme::XS).max_w(theme::READER_MEASURE);
    // One page's lines, then its name.
    let by_page = |column: gpui::Div,
                   found: &crate::world::checks::Findings,
                   current: usize,
                   questions: bool,
                   cx: &mut Context<SplatRoot>| {
        let mut column = column;
        let mut place = 0usize;
        for group in found.groups_from(current).take(ROWS) {
            for line in group {
                let link = kit::Link::new(("world-check-line", place), line.words.clone())
                    .wrap()
                    .on_click(open(cx, line.page, line.heading.clone()));
                let row = if questions {
                    let tick = root.app.world_page.question(index, line);
                    let at = place;
                    kit::flex_row()
                        .items_start()
                        .child(div().w(theme::XXL).flex_none().when_some(
                            tick.clone(),
                            |slot, tick| {
                                slot.child(kit::target(
                                    div().child(
                                        kit::Checkbox::new(("world-tick", at), "", false).on_click(
                                            act(cx, move |root, campaign, index, _, _| {
                                                root.app.world_page.decide(
                                                    index,
                                                    campaign,
                                                    tick.clone(),
                                                );
                                            }),
                                        ),
                                    ),
                                    format!("Open: {}", line.words),
                                ))
                            },
                        ))
                        .child(div().flex_1().min_w_0().child(link))
                        .when_some(
                            tick.filter(|_| root.app.world_page.answer().is_none()),
                            |row, tick| row.child(answer_button(tick, at, &line.words, cx)),
                        )
                        .into_any_element()
                } else {
                    link.into_any_element()
                };
                column = column.child(row);
                place += 1;
            }
            let page = group[0].page;
            column = column.child(
                kit::h_flex()
                    .when(questions, |line| line.pl(theme::XXL))
                    .child(note("In ".to_owned()))
                    .child(
                        kit::Link::new(
                            ("world-check-in", page),
                            index.items[page].entry.name.clone(),
                        )
                        .wrap()
                        .small()
                        .on_click(open(cx, page, None)),
                    )
                    .pb(theme::S),
            );
        }
        if view != View::Questions && found.groups().len() > ROWS {
            column = column.child(note(crate::design::count(
                found.groups().len() - ROWS,
                "more",
                "more",
            )));
        }
        column
    };
    if matches!(view, View::Questions | View::Answer) {
        let page = &root.app.world_page;
        let resolved = page.show_resolved;
        let found = if resolved {
            &checks.resolved
        } else {
            &checks.questions
        };
        if view == View::Answer
            && let Some((owner, question, words)) = page.answer()
        {
            let draft = page.answer_draft().cloned();
            column = column
                .child(kit::text(theme::Type::Display, c.text, "Answer"))
                .child(kit::secondary_text(owner.to_owned()))
                .child(kit::body_text(question.to_owned()))
                .child(
                    kit::TextField::new("world-decision", words.to_owned())
                        .name("Your answer")
                        .placeholder("What did you decide?")
                        .focus(std::mem::take(&mut root.pages.world.focus_answer))
                        .on_change(on_words(cx, |root, words| {
                            root.app.world_page.answer_words(words)
                        }))
                        .on_enter(on_key(cx, |root, campaign, index, _, _| {
                            root.app.world_page.save_answer(index, campaign)
                        }))
                        .on_escape(on_key(cx, |root, _, _, _, _| {
                            root.app.world_page.leave_answer()
                        })),
                )
                .child(
                    kit::wrapping_row()
                        .gap(theme::S)
                        .child(
                            kit::Button::quiet("world-answer-list", "All questions")
                                .line_start()
                                .on_click(kit::clicked(cx, |root| {
                                    root.app.world_page.leave_answer()
                                })),
                        )
                        .child(
                            kit::Button::secondary("world-answer-save", "Save answer")
                                .blocked(words.trim().is_empty().then_some("Type an answer first."))
                                .on_click(act(cx, |root, campaign, index, _, _| {
                                    root.app.world_page.save_answer(index, campaign)
                                })),
                        )
                        .when(!words.is_empty(), |row| {
                            row.child(super::discard_menu(
                                "world-answer-confirm",
                                kit::Button::quiet("world-answer-discard", "Discard…")
                                    .name("Discard answer draft…"),
                                "Discard this answer?",
                                "Discard answer draft",
                                cx,
                                move |root| {
                                    let page = &mut root.app.world_page;
                                    if page.answer_draft() == draft.as_ref() {
                                        page.cancel_answer();
                                    }
                                },
                            ))
                        }),
                );
            return pane("world-answer", footer, column);
        }
        column = column
            .child(kit::text(theme::Type::Display, c.text, "Open questions"))
            .child(
                kit::Segmented::new(
                    "world-question-status",
                    [
                        format!("Open {}", checks.questions.len()),
                        format!("Resolved {}", checks.resolved.len()),
                    ],
                    usize::from(resolved),
                )
                .on_select(kit::on_edit(cx, |root, at: &usize| {
                    root.app.world_page.show_resolved = *at == 1;
                    root.app.world_page.question_page = 0;
                })),
            )
            .child(kit::gap(theme::S));
        if let Some((owner, question, _)) = page.answer() {
            column = column
                .child(kit::secondary_text(format!("Unfinished answer · {owner}")))
                .child(kit::body_text(question.to_owned()))
                .child(
                    kit::Button::quiet("world-answer-resume", "Resume answer")
                        .line_start()
                        .on_click(kit::clicked(cx, |root| {
                            root.pages.world.focus_answer = true;
                            root.app.world_page.resume_answer();
                        })),
                )
                .child(kit::rule().mb(theme::S));
        }
        if found.is_empty() {
            column = column.child(note(
                if resolved {
                    "No resolved questions."
                } else {
                    "No open questions."
                }
                .to_owned(),
            ));
        }
        let (previous, current, next) = found.page_starts(page.question_page, ROWS);
        if previous.is_some() || next.is_some() {
            let actions = [
                ("world-previous", "Previous", previous),
                ("world-next", "Next", next),
            ]
            .into_iter()
            .filter_map(|(id, label, target)| {
                let target = target?;
                Some(
                    kit::Button::quiet(id, label).on_click(kit::clicked(cx, move |root| {
                        root.app.world_page.question_page = target;
                    })),
                )
            });
            column = column.child(kit::button::line(actions));
        }
        column = by_page(column, found, current, !resolved, cx);
        return pane("world-questions", footer, column);
    }
    column = column
        .child(kit::text(
            theme::Type::Display,
            c.text,
            crate::world::page::PROBLEMS_TITLE,
        ))
        .child(note(crate::world::page::PROBLEMS_INTRO.to_owned()));
    let pages = |cx: &mut Context<SplatRoot>, pages: &[usize]| {
        kit::wrapping_row()
            .gap_x(theme::S)
            .children(pages.iter().map(|&page| {
                kit::Link::new(
                    ("world-check-page", page),
                    index.items[page].entry.name.clone(),
                )
                .wrap()
                .on_click(open(cx, page, None))
                .into_any_element()
            }))
    };
    if !checks.loose_dates.is_empty() {
        column = column
            .child(kit::heading(kit::Heading::Section("Dates outside events"), false))
            .child(note("A date in words belongs on an event’s note. An event has a date that Splat can put in order.".to_owned()));
        column = by_page(column, &checks.loose_dates, 0, false, cx);
    }
    if checks.wanted().len() > 0 {
        column = column
            .child(kit::heading(kit::Heading::Section("Pages to write"), false))
            .child(note("A link names each of these, and no note has the name. The note that most lines want is first.".to_owned()));
        for (name, lines, from) in checks.wanted().take(ROWS) {
            column = column.child(
                kit::wrapping_row()
                    .gap_x(theme::S)
                    .child(kit::body_text(name.to_owned()))
                    .child(note(format!(
                        "{} in",
                        crate::design::count(lines, "line", "lines")
                    )))
                    .child(pages(cx, from)),
            );
        }
        if checks.wanted().len() > ROWS {
            column = column.child(note(crate::design::count(
                checks.wanted().len() - ROWS,
                "more",
                "more",
            )));
        }
    }
    for (title, words, found) in [
        (
            "No summary",
            "Start each of these with one paragraph that says what the subject is. Lists and Lookup show it.",
            &checks.no_summary,
        ),
        (
            "Nothing points here",
            "These notes show on no other note. No line names them, they name no other note, and they are in no place and part of no group.",
            &checks.alone,
        ),
    ] {
        if !found.is_empty() {
            column = column
                .child(kit::heading(kit::Heading::Section(title), false))
                .child(note(words.to_owned()))
                .child(pages(
                    cx,
                    &found.iter().take(ROWS).copied().collect::<Vec<_>>(),
                ));
            if found.len() > ROWS {
                column = column.child(note(crate::design::count(
                    found.len() - ROWS,
                    "more",
                    "more",
                )));
            }
        }
    }
    for (title, words, found) in [
        (
            "One name on two notes",
            "A line that uses the name shows on each of these notes.",
            &checks.shared_names,
        ),
        (
            "Said twice",
            "The same sentence is on each of these notes. Keep it on the note of its subject.",
            &checks.repeated,
        ),
    ] {
        if !found.is_empty() {
            column = column
                .child(kit::heading(kit::Heading::Section(title), false))
                .child(note(words.to_owned()));
            for (said, on) in found.iter().take(ROWS) {
                column = column.child(
                    kit::wrapping_row()
                        .gap_x(theme::S)
                        .child(kit::text(theme::Type::Small, c.text, said.clone()))
                        .child(pages(cx, on)),
                );
            }
            if found.len() > ROWS {
                column = column.child(note(crate::design::count(
                    found.len() - ROWS,
                    "more",
                    "more",
                )));
            }
        }
    }
    pane("world-problems", footer, column)
}

/// A note that the system will not read: its file, how to recover it, `Try again` and
/// `Close note`, and the system's words in Technical details. Nothing here writes the file.
fn unread(
    root: &mut SplatRoot,
    campaign: &Campaign,
    index: &ContentIndex,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = theme::colors();
    let Some(view) = root.app.world_page.unread_view(index, campaign) else {
        return div().into_any_element();
    };
    let path = campaign.path.join(&view.path);
    let folder = view
        .path
        .rsplit_once('/')
        .map(|(folder, _)| format!("{folder}/"));
    let column = kit::v_flex()
        .gap(theme::S)
        .child(kit::text(theme::Type::Display, c.text, view.file))
        .child(
            kit::h_flex()
                .gap(theme::S)
                .when_some(folder, |line, folder| {
                    line.child(kit::secondary_text(folder))
                })
                .child(kit::OpenFile::Show(path).link("world-unread-show")),
        )
        .child(
            div().max_w(theme::READER_MEASURE + px(40.0)).child(
                kit::Message::new(kit::Tone::Error, view.words)
                    .action(
                        kit::Button::secondary("world-unread-again", "Try again")
                            .density(theme::Density::Read)
                            .on_click(kit::clicked(cx, |root| {
                                root.app.world_page.unread_again();
                            })),
                    )
                    .action(
                        kit::Button::secondary("world-unread-close", "Close note")
                            .density(theme::Density::Read)
                            .on_click(kit::clicked(cx, |root| {
                                root.app.world_page.cancel_error();
                            })),
                    ),
            ),
        )
        .child(
            kit::QuietSection::new("world-unread-details", "Technical details")
                .child(kit::secondary_text(view.system)),
        );
    pane("world-unread", Vec::new(), column)
}

/// The repair of a note that cannot be read: its file, then the source editor and its save row,
/// or, when the file changed under the draft, the two versions and the choice.
fn repair(root: &mut SplatRoot, campaign: &Campaign, cx: &mut Context<SplatRoot>) -> AnyElement {
    let c = theme::colors();
    let run_open = root.app.world_page.run_open();
    let Some(repair) = root.app.world_page.repair_mut() else {
        return div().into_any_element();
    };
    let view = repair.view(campaign);
    let lines = if view.disk.is_none() {
        repair.footer_plain(campaign)
    } else {
        Vec::new()
    };
    let footer = kit::messages::lines(
        "world-repair-footer",
        &super::detail_scope(),
        lines,
        kit::messages::handler(cx, |root, press, _, cx| {
            if let Some(repair) = root.app.world_page.repair_mut() {
                repair.press_footer(press);
            }
            cx.notify();
        }),
    );
    let path = campaign.path.join(&view.path);
    let folder = view
        .path
        .rsplit_once('/')
        .map(|(folder, _)| format!("{folder}/"));
    let mut column = kit::v_flex()
        .gap(theme::S)
        .child(kit::text(theme::Type::Display, c.text, view.file.clone()))
        .child(
            kit::h_flex()
                .gap(theme::S)
                .when_some(folder, |line, folder| {
                    line.child(kit::secondary_text(folder))
                })
                .child(kit::OpenFile::Edit(path.clone()).link("world-repair-edit"))
                .child(kit::OpenFile::Show(path).link("world-repair-show")),
        );
    let choose = |cx: &mut Context<SplatRoot>, choice: DiskConflictChoice| {
        act::<gpui::ClickEvent>(cx, move |root, campaign, _, _, _| {
            let texts = root.app.world_page.reader.texts().clone();
            if let Some(repair) = root.app.world_page.repair_mut()
                && repair.press_choice(&texts, campaign, choice)
            {
                root.app.world_page.repair_saved(campaign);
            }
        })
    };
    if let Some(disk) = view.disk.clone() {
        column = column
            .child(conflict_message(
                "This note changed on disk. Your draft is safe until you choose.",
                choose(cx, DiskConflictChoice::Overwrite),
                choose(cx, DiskConflictChoice::Reload),
            ))
            .child(compare(&view.text, &disk));
        return pane("world-repair", footer, column);
    }
    let save = act::<gpui::ClickEvent>(cx, |root, campaign, _, _, _| {
        let texts = root.app.world_page.reader.texts().clone();
        if let Some(repair) = root.app.world_page.repair_mut()
            && repair.press_save(&texts, campaign)
        {
            root.app.world_page.repair_saved(campaign);
        }
    });
    // One rule for the save row: a draft Save refuses is Invalid, changed or not; after Save
    // failed on the disk it stays open to try again, but is not primary; an open run owns the
    // primary action.
    let mut state = DraftState::new(
        DraftOrigin::Saved, // a repair edits a file on disk
        Changed::from(view.dirty),
        if run_open {
            Primary::Elsewhere
        } else {
            Primary::Draft
        },
    )
    .locks_campaign();
    if let Some(problem) = &view.problem {
        state = state.check(Diagnosis::refused(problem.as_str()));
    }
    if view.failed {
        state = state.not_saved();
    }
    column = column
        .child(
            div().max_w(theme::LIST_MEASURE).h(px(360.0)).child(
                kit::TextEditor::new(
                    gpui::ElementId::Name(format!("world-repair-text-{}", view.path).into()),
                    view.text,
                )
                .name("Repair text")
                .rows(14)
                .mono()
                .fill()
                .on_change(on_words(cx, |root, words| {
                    if let Some(repair) = root.app.world_page.repair_mut() {
                        repair.set_text(words);
                    }
                })),
            ),
        )
        .child(save_row(
            &state,
            SaveFor::Repair,
            save,
            cx.listener(|root: &mut SplatRoot, _, _, cx| {
                if let Some(repair) = root.app.world_page.repair_mut() {
                    repair.press_discard();
                }
                cx.notify();
            }),
        ));
    pane("world-repair", footer, column.max_w(theme::LIST_MEASURE))
}

/// A disk conflict's message and its two choices: keep the draft, or reload and lose it.
fn conflict_message(
    words: impl Into<SharedString>,
    overwrite: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    reload: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    kit::Message::new(kit::Tone::Warning, words)
        .action(
            kit::Button::secondary("world-conflict-overwrite", "Overwrite with my draft")
                .density(theme::Density::Read)
                .on_click(overwrite),
        )
        .destructive(
            kit::Button::destructive("world-conflict-reload", "Reload and lose my draft")
                .density(theme::Density::Read)
                .on_click(reload),
        )
        .into_any_element()
}

enum SaveFor {
    Repair,
    Edit(super::reader::Host),
}

/// The save row: the draft's state word, Discard (or a clean form's Cancel), the reason, and
/// Save at the row's end. Every part comes from the one rule of a save row
/// (`design::save_row::DraftState`): the word and its tone, Save's weight and why it waits,
/// Discard or Cancel, and the reason, with `host`'s ids.
fn save_row(
    state: &DraftState<'_>,
    form: SaveFor,
    save: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    discard: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let (host, save_words) = match form {
        SaveFor::Repair => (super::reader::Host::World, "Save repaired note"),
        SaveFor::Edit(host) => (host, "Save changes"),
    };
    let save = match state.save_weight() {
        SaveWeight::Primary => kit::Button::primary(host.id("world-save"), save_words),
        SaveWeight::Secondary => kit::Button::secondary(host.id("world-save"), save_words),
    }
    .key("Ctrl+S")
    .blocked(state.save_blocked().map(str::to_owned))
    .on_click(save);
    let mut line = kit::wrapping_row()
        .gap(theme::S)
        .min_h(theme::Density::Scan.control())
        .child({
            let status = state.status();
            // Named for the harness by its word (`Save row: Invalid`).
            kit::target(
                kit::status(&kit::Status::of(&status))
                    .relative()
                    .flex_none(),
                format!("Save row: {}", status.word),
            )
        });
    if state.discard_shown() {
        line =
            line.child(kit::Button::quiet(host.id("world-discard"), "Discard").on_click(discard));
    } else if state.cancel_shown() {
        // A clean form loses nothing: Cancel always closes it. What waits for the form to close
        // is the reason after it, not a lock on it.
        line = line.child(kit::Button::quiet(host.id("world-cancel"), "Cancel").on_click(discard));
    }
    let reason = state
        .row_reason()
        .map(|reason| kit::secondary_text(reason.to_owned()));
    if let SaveFor::Edit(_) = form {
        // Either reader can be narrow. Keep the reminder's line even on a clean form
        // so the first edit moves neither Save nor the note below it.
        return kit::v_flex()
            .child(line.child(div().flex_1()).child(save))
            .child(div().min_h(theme::Type::Small.line_px()).children(reason))
            .into_any_element();
    }
    line.children(reason)
        .child(div().flex_1())
        .child(save)
        .into_any_element()
}

/// The draft beside the file on disk.
fn compare(mine: &str, theirs: &str) -> AnyElement {
    let c = theme::colors();
    let side = |title: &'static str, words: &str| {
        kit::v_flex()
            .flex_1()
            .min_w_0()
            .gap(theme::XS)
            .child(kit::label(title, 0))
            .child(
                div()
                    .p(theme::S)
                    .bg(c.well)
                    .rounded(theme::RADIUS_CONTROL)
                    .child(kit::text(theme::Type::Mono, c.text, words.to_owned())),
            )
    };
    kit::flex_row()
        .gap(theme::M)
        .child(side("Your draft", mine))
        .child(side("On disk", theirs))
        .into_any_element()
}

/// Measure and draw the same words in the same type, including empty and unread values.
fn draft_value(value: &DraftValue) -> (theme::Type, gpui::Hsla, &str) {
    let c = theme::colors();
    match value {
        DraftValue::Set(words) => (theme::Type::Body, c.text, words),
        DraftValue::NotSet => (theme::Type::Small, c.muted, "not set"),
        DraftValue::NotRead => (theme::Type::Small, c.result.warning, "not read"),
    }
}

/// The form replaces the reader's value rows. The note text stays below the save row.
pub(super) fn edit_form(
    root: &mut SplatRoot,
    host: super::reader::Host,
    item: &Item,
    index: &ContentIndex,
    campaign: &Campaign,
    window: &mut gpui::Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = theme::colors();
    let id = item.entry.id;
    let Some(view) = host.reader(root).draft_view(item, index, campaign) else {
        return div().into_any_element();
    };
    let mut form = kit::v_flex().pt(theme::M).max_w(theme::FORM_WIDTH);
    if let (crate::world::edit::SaveOffer::Choosing, Some(conflict)) = (view.save, &view.conflict) {
        let choose = |cx: &mut Context<SplatRoot>, choice: DiskConflictChoice| {
            act::<gpui::ClickEvent>(cx, move |root, campaign, index, _, _| {
                if let Some(at) = index.position(id)
                    && let Some(nav) = host.reader(root).resolve_conflict(
                        &index.items[at],
                        index,
                        campaign,
                        choice,
                    )
                {
                    host.take_nav(root, nav, index);
                }
            })
        };
        form = form.child(conflict_message(
            conflict.words.clone(),
            choose(cx, DiskConflictChoice::Overwrite),
            choose(cx, DiskConflictChoice::Reload),
        ));
        // What Overwrite does to each value, `L` under the choices, one line apart.
        if !conflict.effects.is_empty() {
            form = form.child(kit::v_flex().pt(theme::L).gap(theme::S).children(
                conflict.effects.iter().map(|(label, words)| {
                    kit::flex_row()
                        .gap(theme::S)
                        .child(
                            div()
                                .w(px(104.0))
                                .flex_none()
                                .child(kit::secondary_text(label.clone())),
                        )
                        .child(kit::text(theme::Type::Small, c.text, words.clone()))
                }),
            ));
        }
        return form.into_any_element();
    }
    let change =
        |cx: &mut Context<SplatRoot>, key: &'static str, label: &str, blocked: Option<String>| {
            // The form's value only: Save changes writes it (`ValueAct::Draft`).
            let act = crate::world::model::ValueAct::Draft;
            kit::Button::quiet(super::reader::change_id(host, key, true), act.word())
                .density(theme::Density::Read)
                .name(act.name(label))
                .blocked(blocked)
                .on_click(kit::clicked(cx, move |root| {
                    host.reader(root).press_draft_change(key);
                }))
        };
    let picker_key = host.reader(root).picker_view().map(|view| view.key);
    let status_focus = host.jump(root).field(super::reader::Field::Status, cx);
    let mut rows: Vec<(&'static str, &'static str, &DraftValue, Option<String>)> = Vec::new();
    if let Some(creature) = &view.creature {
        rows.push(("creature", "Stat block", creature, None));
    }
    rows.push(("in", "Place", &view.place, None));
    rows.push(("home", "Home base", &view.home, None));
    rows.push((
        "part_of",
        "Part of",
        &view.groups,
        view.groups_error.as_ref().map(|(reason, _)| reason.clone()),
    ));
    let width = super::reader::value_column(rows.iter().map(|(_, _, shown, _)| {
        let (ty, _, words) = draft_value(shown);
        kit::measure::width(window, ty, words)
    }));
    for (key, label, shown, blocked) in rows {
        let (ty, color, words) = draft_value(shown);
        let choose = change(cx, key, label, blocked);
        // Wrap the pair below its label in a narrow pane. Only the words can shrink.
        let pair = kit::h_flex()
            .flex_basis(width + theme::L + choose.width(window))
            .min_w_0()
            .gap(theme::L)
            .child(
                kit::text(ty, color, words.to_owned())
                    .flex_1()
                    .min_w_0()
                    .py(theme::XS),
            )
            .child(choose);
        form = form.child(super::reader::labelled_row(label).pb(theme::XS).child(pair));
        if key == "part_of"
            && let Some((reason, whole)) = &view.groups_error
        {
            let path = campaign.path.join(&view.path);
            form = form.child(
                div().pb(theme::S).child(
                    kit::Message::new(kit::Tone::Warning, reason.clone()).action(
                        kit::Button::secondary(
                            host.id("world-draft-unread-edit"),
                            "Edit in Obsidian",
                        )
                        .density(theme::Density::Read)
                        .hint(whole.clone())
                        .on_click(super::reader::edit_in_obsidian(
                            cx,
                            host,
                            campaign.id,
                            id,
                            path,
                        )),
                    ),
                ),
            );
        }
        if picker_key == Some(key) {
            form = form.child(super::reader::picker(
                root, host, item, index, true, window, cx,
            ));
        }
    }
    let status = div()
        .flex_basis(super::reader::VALUE_COLUMN)
        .flex_grow(1.0)
        .min_w_0()
        .track_focus(&status_focus)
        .child(
            kit::TextField::new(
                host.id(("world-draft-status", id.as_u128() as u64)),
                view.status.clone(),
            )
            .placeholder(crate::world::edit::STATUS_HINT)
            .name("Status")
            .on_change(on_words(cx, move |root, words| {
                host.reader(root).set_draft_status(id, words);
            }))
            // Escape leaves the field; the form stays open (and Lookup with it).
            .on_escape(on_key(cx, |root, _, _, window, cx| {
                window.focus(&root.focus, cx);
            })),
        );
    form = form.child(
        super::reader::labelled_row("Status")
            .gap_y(theme::XS)
            .mt(theme::XS)
            .mb(theme::M)
            .child(status),
    );
    // An open Log line of this note waits for the form (ruling Q-t): the row says so in its one
    // sentence, and Save and Cancel stay open, since either ends the wait.
    let mut state = DraftState::new(
        DraftOrigin::Saved,
        Changed::from(view.save == crate::world::edit::SaveOffer::Save),
        if view.live {
            Primary::Elsewhere
        } else {
            Primary::Draft
        },
    )
    .locks_campaign()
    .cancels(
        view.log_waits
            .then_some(crate::world::model::LOG_WAITS_FOR_CANCEL_WORDS),
    );
    if view.log_waits {
        state = state.holds(crate::world::LOG_WAITS_FOR_SAVE);
    }
    form.child(save_row(
        &state,
        SaveFor::Edit(host),
        act::<gpui::ClickEvent>(cx, move |root, campaign, index, _, _| {
            if let Some(at) = index.position(id)
                && let Some(nav) = host
                    .reader(root)
                    .save_draft(&index.items[at], index, campaign)
            {
                host.take_nav(root, nav, index);
            }
        }),
        cx.listener(move |root: &mut SplatRoot, _, _, cx| {
            host.reader(root).discard_draft(id);
            cx.notify();
        }),
    ))
    .into_any_element()
}
