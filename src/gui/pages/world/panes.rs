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
use crate::world::page::{AnswerAction, CardAct, NewAction, NewId, Pane, View};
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
        Pane::Canvases => {
            return crate::gui::pages::canvas::render(
                root,
                root.page_width(window, cx),
                window,
                cx,
            );
        }
        Pane::Repair => repair(root, campaign, window, cx),
        Pane::Unread => unread(root, campaign, index, cx),
        Pane::Creation => creation(root, index, window, cx),
        Pane::Checks(view) => checks(root, campaign, index, view, window, cx),
        Pane::Note(at) => super::reader::render(root, campaign, index, at, window, cx),
        Pane::Empty => empty(root, campaign, index, window, cx),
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
    kit::npc_card::held_row(
        name,
        kit::Link::new("world-held-show", "Show").on_click(kit::clicked(cx, |root| {
            root.app.world_page.press_show_held()
        })),
    )
}

/// A pane with its footer lines.
fn pane(
    id: impl Into<gpui::ElementId>,
    footer: Vec<AnyElement>,
    body: impl IntoElement,
) -> AnyElement {
    let pane = kit::Pane::form(id, &super::detail_scope()).messages(footer);
    // A quiet action hangs its horizontal padding in this gutter. Keep the whole
    // target inside the scroll clip, including the leftmost button on a wrapped row.
    pane.child(div().w_full().pl(theme::S).child(body))
        .into_any_element()
}

/// No note open: the advice, with the page's result and lost Log lines in the footer.
fn empty(
    root: &mut SplatRoot,
    campaign: &Campaign,
    index: &ContentIndex,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let history = kit::messages::Footer::new("world-footer", window, cx);
    let lines = root
        .app
        .world_page
        .footer_plain(&history.frame, None, index, campaign, |_, _| {});
    let footer = footer::render(root, history, lines, cx);
    use crate::world::page::Layout;
    let (title, help) = match root.app.world_page.layout() {
        Layout::Storylines => (
            "Storylines",
            "Choose New, then Storyline, or use Make storyline on a session task.",
        ),
        Layout::Reminders => (
            "No reminders here",
            "Under Reminders in a storyline, type a line like “- [[Court]]: Ask about the seal.”",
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

/// A creation form, the held NPC's card, or the page's error with its Dismiss button.
fn creation(
    root: &mut SplatRoot,
    index: &ContentIndex,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let lines = root.app.world_page.creation_footer();
    let footer = footer::render(root, "world-footer", lines, cx);
    let mut column = kit::v_flex().max_w(theme::FORM_WIDTH + px(160.0));
    if let Some(id) = root.app.world_page.new_id() {
        column = column.child(new_form(root, id, index, window, cx));
    }
    if let Some(card) = root.app.world_page.card(index) {
        column = column.child(card_view(
            card,
            root.pages.save.on_page(),
            root.pages
                .world
                .marker
                .as_ref()
                .and_then(kit::Copied::owner)
                .copied()
                .is_some_and(|id| Some(id) == root.app.campaigns.active_id()),
            suggested_place(root, index, cx),
            crate::world::template_hint(index, &crate::world::WorldType::NPC),
            cx,
        ));
    }
    let page = &root.app.world_page;
    if let Some((words, false)) = page.error_words() {
        // M0607: the error in place of the page's body, with Dismiss at the message's words.
        column = column.child(
            kit::Message::new(kit::Tone::Error, words.to_owned()).action(
                kit::Button::secondary("world-error-dismiss", "Dismiss")
                    .density(theme::Density::Read)
                    .on_click(kit::clicked(cx, |root| {
                        root.app.world_page.cancel_error();
                    })),
            ),
        );
    }
    pane("world-creation", footer, column)
}

/// The parent belongs to this draft, even when the reader opens another note.
fn suggested_place(
    root: &SplatRoot,
    index: &ContentIndex,
    cx: &mut Context<SplatRoot>,
) -> Option<gpui::Div> {
    if root
        .app
        .world_page
        .new_type()
        .is_some_and(|kind| kind.is_none())
    {
        return None;
    }
    let place = root.app.world_page.proposal();
    let id = root.app.world_page.new_id();
    let set = move |root: &mut SplatRoot, place: Option<uuid::Uuid>| {
        let chosen = place.and_then(|place| {
            let index = root.app.lookup.index()?;
            crate::world::SuggestedPlace::picked(&index, place)
        });
        if let Some(id) = id {
            let action = chosen.map_or(NewAction::ClearPlace, NewAction::Place);
            root.app.world_page.new_action(id, action);
        } else {
            root.app.world_page.set_card_place(chosen);
        }
    };
    let menu = kit::world_type::place(
        "world-new-place",
        kit::world_type::Place::Suggested(place),
        index,
        super::reader::place_choices(uuid::Uuid::nil()),
        cx,
        set,
    );
    Some(
        kit::h_flex()
            .w_full()
            .gap(theme::S)
            .child(kit::secondary_text("Place"))
            .child(div().flex_1().min_w_0().child(menu))
            .children(place.map(|_| {
                kit::Button::quiet("world-clear-proposed", "Clear place")
                    .on_click(kit::clicked(cx, move |root| set(root, None)))
            })),
    )
}

/// The fields, the help or destination, then the two actions.
fn new_form(
    root: &mut SplatRoot,
    id: NewId,
    index: &ContentIndex,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let page = &root.app.world_page;
    let kind = id.kind();
    let (name, note_type) = page.new_fields();
    let (name, note_type) = (name.to_owned(), note_type.to_owned());
    let Some(note_kind) = page.new_type() else {
        return div().into_any_element();
    };
    let (subject, label) = note_kind
        .definition()
        .filter(|_| kind != "note")
        .map_or(("note", "Create note"), |entry| {
            (entry.label, entry.command)
        });
    let title = format!("New {subject}");
    let path = crate::world::new_entry_path(Some(index), &name, &note_kind);
    let existing = index
        .campaign
        .as_ref()
        .and_then(|campaign| index.campaign_file(campaign.id, &path))
        .filter(|&at| crate::world::is_world(&index.items[at]))
        .map(|at| index.items[at].entry.id);
    let destination = if name.trim().is_empty() {
        Err("Type a name first.".to_owned())
    } else {
        match crate::world::entry_path_problem(index, &path) {
            Some(reason) => Err(reason),
            None => Ok(path.clone()),
        }
    };
    let create = kit::Button::primary("world-create", label)
        .key_when("Ctrl+S", root.pages.save.on_page())
        .on_click(act(cx, move |root, campaign, index, _, _| {
            root.app
                .world_page
                .new_action(id, NewAction::Create(campaign, index));
        }));
    // Enter creates. Escape puts this kind's draft away until the DM opens it again.
    let enter = |cx: &mut Context<SplatRoot>| {
        on_key(cx, move |root, campaign, index, _, _| {
            root.app
                .world_page
                .new_action(id, NewAction::Create(campaign, index))
        })
    };
    let escape = |cx: &mut Context<SplatRoot>| {
        on_key(cx, move |root, _, _, _, _| {
            root.app.world_page.new_action(id, NewAction::Leave)
        })
    };
    let cancel = if !page.new_started() {
        kit::Button::quiet("world-new-cancel", "Cancel")
            .density(theme::Density::Read)
            .on_click(kit::clicked(cx, move |root| {
                root.app.world_page.new_action(id, NewAction::Leave)
            }))
    } else {
        let expected = (name.clone(), note_type.clone());
        kit::Button::quiet("world-new-discard", "Discard draft")
            .name("Discard new note")
            .density(theme::Density::Read)
            .on_click(kit::clicked(cx, move |root| {
                root.app
                    .world_page
                    .new_action(id, NewAction::Discard(&expected.0, &expected.1));
            }))
    };
    let focus_name = root.app.world_page.take_focus_new_name();
    let name_field = kit::TextField::new(
        gpui::ElementId::Name(format!("world-new-name-{}", id.field()).into()),
        name.clone(),
    )
    .name("Name")
    .focus(focus_name)
    .on_change(on_words(cx, move |root, words| {
        root.app.world_page.new_action(id, NewAction::Name(words))
    }))
    .on_enter(enter(cx))
    .on_escape(escape(cx));
    let mut form = kit::v_flex()
        .w_full()
        .max_w(theme::FORM_WIDTH)
        .child(kit::heading(kit::Heading::Panel(&title), true));
    if kind == "note" {
        for (at, (key, label)) in root.app.world_page.other_notes().enumerate() {
            let key = key.to_owned();
            form = form.child(
                kit::wrapping_row()
                    .gap(theme::S)
                    .child(kit::secondary_text("Draft kept"))
                    .child(
                        kit::Link::new(("world-continue-note", at), format!("Continue “{label}”"))
                            .wrap()
                            .on_click(kit::clicked(cx, move |root| {
                                root.app
                                    .world_page
                                    .new_action(id, NewAction::Continue(&key))
                            })),
                    ),
            );
        }
    }
    form = form.child(kit::field("Name", None, None, name_field));
    if kind == "note" {
        let type_field = kit::TextField::new(
            gpui::ElementId::Name(format!("world-new-type-{}", id.field()).into()),
            note_type,
        )
        .name("Type (optional)")
        .on_change(on_words(cx, move |root, words| {
            root.app.world_page.new_action(id, NewAction::Type(words))
        }))
        .on_enter(enter(cx))
        .on_escape(escape(cx));
        let types = kit::world_type::menu_for(
            "world-new-types",
            kit::world_type::Action::Field(Box::new(type_field)),
            window,
            cx,
            move |root, kind, _, _| {
                root.app
                    .world_page
                    .new_action(id, NewAction::Type(kind.as_str()));
                kit::Answer::Took
            },
        );
        form = form.child(kit::field("Type (optional)", None, None, types))
            .child(kit::help("Choose a type, enter your own or leave this blank for a plain note. For a quest, choose Storyline under Type. You can also start with New → Storyline."));
    }
    form.children(suggested_place(root, index, cx))
        .children(crate::world::template_hint(index, &note_kind).map(kit::secondary_text))
        .children(existing.map(|note| {
            kit::Link::new("world-new-existing", "Open existing note").on_click(act(
                cx,
                move |root, campaign, index, _, _| {
                    if root.app.world_page.new_id() == Some(id)
                        && let Some(at) = index.campaign_file(campaign.id, &path)
                        && index.items[at].entry.id == note
                    {
                        root.app.world_page.press_note(note);
                    }
                },
            ))
        }))
        .child(kit::button::create_actions(cancel, create, destination).pt(theme::S))
        .into_any_element()
}

/// World keeps a place suggestion above the shared NPC controls and table details below.
fn card_view(
    card: crate::world::page::CardView,
    shortcut: bool,
    copied: bool,
    place: Option<gpui::Div>,
    template: Option<String>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let act_on = |cx: &mut Context<SplatRoot>, card_act: CardAct| {
        act::<gpui::ClickEvent>(cx, move |root, campaign, index, _, _| {
            root.app.world_page.card_act(card_act, campaign, index);
        })
    };
    let entity = cx.entity().downgrade();
    let mut column = kit::v_flex()
        .gap(theme::XS)
        .max_w(theme::READER_MEASURE)
        .child(kit::group_heading("Generated NPC", 0, true))
        .when(card.kept_generated, |column| {
            column.child(kit::help("Save or discard this NPC to generate another."))
        })
        .children(place)
        .children(template.map(kit::secondary_text))
        .children(kit::npc_card::npc_parts(
            ("world-npc-name".into(), "world-npc-reroll".into()),
            &card.npc,
            &card.destination,
            on_words(cx, |root, words| {
                root.app.world_page.set_generated_name(words)
            }),
            on_key(cx, |root, campaign, index, _, _| {
                root.app.world_page.card_act(CardAct::Save, campaign, index);
            }),
            move |at| {
                let entity = entity.clone();
                Box::new(move |words, _, cx| {
                    let _ = entity.update(cx, |root, cx| {
                        root.app.world_page.set_generated_attribute(at, words);
                        cx.notify();
                    });
                })
            },
            |part| act_on(cx, CardAct::Reroll(part)),
        ));
    let actions = kit::npc_card::actions(
        [
            "world-card-save",
            "world-card-again",
            "world-card-discard",
            "world-card-undo-reroll",
        ]
        .map(Into::into),
        &card.destination,
        shortcut,
        act_on(cx, CardAct::Save),
        act_on(cx, CardAct::Again),
        act_on(cx, CardAct::Discard),
        card.can_undo_reroll
            .then(|| act_on(cx, CardAct::UndoReroll)),
    );
    let sources = kit::npc_card::sources(
        ("world-card-source", "world-card-problem"),
        &card.sources,
        &card.problems,
        cx,
        open_note,
    );
    let names = sources.is_empty().then(|| {
        kit::Button::quiet("world-copy-marker", crate::lookup::COPY_MARKER)
            .copied(copied)
            .density(theme::Density::Read)
            .hint(crate::world::model::NAMES_MARKER)
            .on_click(act(cx, |root, campaign, _, window, cx| {
                root.pages.world.marker = Some(kit::Copied::write(
                    campaign.id,
                    crate::world::model::NAMES_MARKER.to_owned(),
                    window,
                    cx,
                ));
            }))
            .into_any_element()
    });
    column = column.child(kit::npc_card::controls(&card.destination, actions, names));
    if sources.is_empty() {
        column = column.child(kit::help(crate::lookup::OWN_NAMES_HELP));
    }
    column = column.children(sources);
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
            if root.app.world_page.start_answer(tick.clone()) {
                root.pages.world.focus_answer = true;
            }
        }))
}

fn answer_editor(
    draft: &crate::world::page::AnswerDraft,
    from_note: bool,
    focus: bool,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let (_, _, words) = draft.words();
    let id = draft.id();
    let expected = words.to_owned();
    kit::v_flex()
        .gap(theme::XS)
        .on_action(act::<crate::gui::Save>(
            cx,
            move |root, campaign, index, _, _| {
                root.app
                    .world_page
                    .answer_action(id, AnswerAction::Save(index, campaign));
            },
        ))
        .child(
            kit::TextField::new(
                gpui::ElementId::Name(format!("world-decision-{}", id.field()).into()),
                words.to_owned(),
            )
            .name("Your answer")
            .placeholder("What did you decide?")
            .focus(focus)
            .on_change(on_words(cx, move |root, words| {
                root.app
                    .world_page
                    .answer_action(id, AnswerAction::Edit(words))
            }))
            .on_enter(on_key(cx, move |root, campaign, index, _, _| {
                root.app
                    .world_page
                    .answer_action(id, AnswerAction::Save(index, campaign))
            }))
            .on_escape(on_key(cx, move |root, _, _, _, _| {
                root.app.world_page.answer_action(id, AnswerAction::Leave)
            })),
        )
        .child({
            let back = kit::Button::quiet(
                "world-answer-list",
                if from_note {
                    "Back to note"
                } else {
                    "All questions"
                },
            )
            .on_click(kit::clicked(cx, move |root| {
                root.app.world_page.answer_action(id, AnswerAction::Leave)
            }));
            let discard = (!words.is_empty()).then(|| {
                kit::Button::quiet("world-answer-discard", "Discard")
                    .name("Discard answer draft")
                    .on_click(kit::clicked(cx, move |root| {
                        root.app
                            .world_page
                            .answer_action(id, AnswerAction::Discard(&expected));
                    }))
            });
            let reconnect = draft.moved.map(|at| {
                kit::Button::secondary(
                    "world-answer-reconnect",
                    format!("Answer moved question on line {}", at + 1),
                )
                .on_click(act(cx, move |root, campaign, index, _, _| {
                    root.app
                        .world_page
                        .answer_action(id, AnswerAction::Reconnect(index, campaign, at))
                }))
            });
            let save = kit::Button::secondary("world-answer-save", "Save answer")
                .blocked(words.trim().is_empty().then_some("Type an answer first."))
                .on_click(act(cx, move |root, campaign, index, _, _| {
                    root.app
                        .world_page
                        .answer_action(id, AnswerAction::Save(index, campaign))
                }));
            kit::button::line(
                std::iter::once(back)
                    .chain(discard)
                    .chain(reconnect)
                    .chain([save]),
            )
        })
        .relative()
        .children(focus.then(|| kit::reveal::reveal(kit::reveal::Align::Least)))
}

/// A question uses the same box and Answer command in the list and in the reader.
pub(super) fn question_row(
    page: &crate::world::page::WorldPage,
    index: &ContentIndex,
    line: &crate::world::checks::Found,
    at: usize,
    words: impl IntoElement,
    focus: &mut bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let tick = page.question(index, line);
    let active = page.inline_answer(index, line);
    let resolved = tick
        .as_ref()
        .is_some_and(crate::world::page::Tick::reopening);
    let row = kit::flex_row();
    #[cfg(test)]
    let row = row.id(format!(
        "world-question-{}-{at}",
        index.items[line.page].entry.id
    ));
    let row = row
        .items_start()
        .child(
            div()
                .w(theme::XXL)
                .flex_none()
                .when_some(tick.clone(), |slot, tick| {
                    let action = if resolved { "Reopen" } else { "Resolve" };
                    slot.child(
                        kit::Checkbox::new(("world-tick", at), "", resolved)
                            .name(format!("{action}: {}", line.words))
                            .on_click(act(cx, move |root, campaign, index, _, _| {
                                root.app.world_page.decide(index, campaign, tick.clone());
                            })),
                    )
                }),
        )
        .child(div().min_w_0().child(words))
        .when_some(tick.filter(|_| !resolved), |row, tick| {
            row.child(answer_button(tick, at, &line.words, cx))
        })
        .when_some(
            page.answer_for(index, line).filter(|_| active.is_none()),
            |row, target| {
                row.child(
                    kit::Button::quiet(("world-resume-question", at), "Resume…")
                        .name(format!("Resume answer to {}", line.words))
                        .on_click(kit::clicked(cx, move |root| {
                            if root.app.world_page.resume_answer(&target) {
                                root.pages.world.focus_answer = true;
                            }
                        })),
                )
            },
        );
    if let Some(draft) = active {
        kit::v_flex()
            .child(row)
            .child(answer_editor(draft, true, std::mem::take(focus), cx))
            .into_any_element()
    } else {
        row.into_any_element()
    }
}

/// A separate cursor per section. The object name disambiguates controls on one page.
fn problem_controls<K: Clone + 'static>(
    title: &'static str,
    previous: Option<K>,
    next: Option<K>,
    cx: &Context<SplatRoot>,
    choose: impl Fn(&mut crate::world::checks::ProblemPages, K) + Copy + 'static,
) -> Option<gpui::Div> {
    (previous.is_some() || next.is_some()).then(|| {
        kit::Pager::new(title, previous, next)
            .name(title)
            .on_turn(kit::on_edit(cx, move |root, target: &K| {
                choose(&mut root.app.world_page.problem_pages, target.clone());
            }))
    })
}

pub(super) struct QuestionMatches {
    generation: u64,
    resolved: bool,
    query: String,
    found: crate::world::checks::Findings,
}

/// The checks views: Open questions (with a box to tick each) and Things to check.
fn checks(
    root: &mut SplatRoot,
    campaign: &Campaign,
    index: &ContentIndex,
    view: View,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let history = kit::messages::Footer::new("world-footer", window, cx);
    let lines = root
        .app
        .world_page
        .footer_plain(&history.frame, None, index, campaign, |_, _| {});
    let footer = footer::render(root, history, lines, cx);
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
    let preview = root.pages.world.preview_questions && view == View::Questions;
    let mut column = kit::v_flex().gap(theme::XS).max_w(if preview {
        theme::READER_MEASURE * 2. + theme::L
    } else {
        theme::READER_MEASURE
    });
    // One page's lines, then its name.
    let by_page = |column: gpui::Div,
                   found: &crate::world::checks::Findings,
                   current: usize,
                   questions: bool,
                   cx: &mut Context<SplatRoot>| {
        let mut column = column;
        let mut place = 0usize;
        for group in found.groups_from(current).take(ROWS) {
            let mut source = kit::v_flex().gap(theme::XS).min_w_0().flex_1();
            for line in group {
                let id = index.items[line.page].entry.id;
                let excerpt = line.source;
                let link = kit::Link::new(("world-check-line", place), line.words.clone())
                    .wrap()
                    .on_click(act(cx, move |root, _, index, _, _| {
                        if index.position(id).is_some() {
                            root.app.world_page.open_passage(
                                id,
                                Some(crate::world::Passage::Excerpt(excerpt, None)),
                            );
                        }
                    }));
                let row = if questions {
                    question_row(
                        &root.app.world_page,
                        index,
                        line,
                        place,
                        link,
                        &mut false,
                        cx,
                    )
                } else {
                    link.into_any_element()
                };
                source = source.child(row);
                place += 1;
            }
            let page = group[0].page;
            source = source.child(
                kit::h_flex()
                    .when(questions, |line| line.pl(theme::XXL))
                    .child(note("In ".to_owned()))
                    .child(
                        kit::Link::new(("world-check-in", page), index.shown_name(page))
                            .wrap()
                            .small()
                            .on_click(open(cx, page, None)),
                    )
                    .pb(theme::S),
            );
            let summary = if preview {
                index.items[page].summary()
            } else {
                ""
            };
            column = column.child(
                kit::flex_row()
                    .items_start()
                    .gap(theme::L)
                    .child(source)
                    .when(!summary.is_empty() && summary != group[0].words, |row| {
                        row.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(note(summary.chars().take(200).collect())),
                        )
                    }),
            );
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
        let query = &page.question_search;
        let found = if query.trim().is_empty() {
            found
        } else {
            let cache = &mut root.pages.world.questions;
            cache.take_if(|kept| {
                kept.generation != index.generation()
                    || kept.resolved != resolved
                    || kept.query != *query
            });
            &cache
                .get_or_insert_with(|| QuestionMatches {
                    generation: index.generation(),
                    resolved,
                    query: query.clone(),
                    found: found.matching(index, query),
                })
                .found
        };
        if view == View::Answer
            && let Some(draft) = page.answer()
        {
            let (owner, question, _) = draft.words();
            column = column
                .child(kit::text(theme::Type::Display, c.text, "Answer"))
                .child(kit::secondary_text(owner.to_owned()))
                .child(kit::body_text(question.to_owned()))
                .child(answer_editor(
                    draft,
                    page.answering_from_note(),
                    std::mem::take(&mut root.pages.world.focus_answer),
                    cx,
                ));
            return pane("world-answer", footer, column);
        }
        column = column
            .child(kit::text(theme::Type::Display, c.text, "Questions"))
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
                    root.app.world_page.question_page = (0, 0);
                })),
            )
            .child(
                div()
                    .max_w(theme::READER_MEASURE)
                    .child(kit::TextField::search_for(
                        "world-question-filter",
                        query.clone(),
                        "Filter questions",
                        "Find a question or its source…",
                        cx,
                        |root: &mut SplatRoot, words| {
                            words.clone_into(&mut root.app.world_page.question_search);
                            root.app.world_page.question_page = (0, 0);
                        },
                    )),
            )
            .child(kit::gap(theme::S));
        let count = page.answer_count();
        if count > 0 && (resolved || !query.trim().is_empty()) {
            column = column.child(kit::button::line([kit::Button::quiet(
                "world-all-drafts",
                format!("All unfinished answers ({count})"),
            )
            .on_click(kit::clicked(cx, |root| {
                let page = &mut root.app.world_page;
                page.show_resolved = false;
                page.question_search.clear();
                page.question_page = (0, 0);
            }))]));
        } else if let Some(draft) = page.answer() {
            let (owner, question, _) = draft.words();
            let target = draft.target();
            if let Some((previous, next)) = page.answer_neighbours() {
                column = column.child(
                    kit::Pager::new("world-answer-drafts", previous, next)
                        .name("Unfinished answers")
                        .count(format!("{count} unfinished answers"))
                        .on_turn(kit::on_edit(cx, |root, target| {
                            root.app.world_page.select_answer(target);
                        })),
                );
            }
            column = column
                .child(kit::secondary_text(format!("Unfinished answer · {owner}")))
                .child(kit::body_text(question.to_owned()))
                .child(kit::button::line([kit::Button::quiet(
                    "world-answer-resume",
                    "Resume answer",
                )
                .on_click(kit::clicked(cx, move |root| {
                    if root.app.world_page.resume_answer(&target) {
                        root.pages.world.focus_answer = true;
                    }
                }))]))
                .child(kit::rule().mb(theme::S));
        }
        if found.is_empty() {
            column = column.child(note(
                if !query.trim().is_empty() {
                    "No questions match."
                } else if resolved {
                    "No resolved questions."
                } else {
                    "No open questions."
                }
                .to_owned(),
            ));
        }
        let (cursor, offset) = page.question_page;
        let (previous, current, next) = found.page_starts(cursor, ROWS);
        if previous.is_some() || next.is_some() {
            let total = found.groups().len();
            let start = if previous.is_none() {
                0
            } else if next.is_none() {
                total - found.groups_from(current).take(ROWS).count()
            } else {
                // Page turns retain their source cursor even when another note changes.
                offset
            };
            let previous = previous.map(|at| (at, start.saturating_sub(ROWS)));
            let next = next.map(|at| (at, start + ROWS));
            column = column.child(
                kit::Pager::new("world-questions", previous, next)
                    .count(format!(
                        "Notes {}–{} of {total}",
                        start + 1,
                        (start + ROWS).min(total)
                    ))
                    .on_turn(kit::on_edit(cx, |root, &target| {
                        root.app.world_page.question_page = target
                    })),
            );
        }
        column = by_page(column, found, current, true, cx);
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
                kit::Link::new(("world-check-page", page), index.shown_name(page))
                    .wrap()
                    .on_click(open(cx, page, None))
                    .into_any_element()
            }))
    };
    let cursors = &root.app.world_page.problem_pages;
    if !checks.loose_dates.is_empty() {
        let title = "Dates outside events";
        let (previous, current, next) = checks.loose_dates.page_starts(cursors.dates, ROWS);
        column = column
            .child(kit::heading(kit::Heading::Section(title), false))
            .child(note("A date in words belongs on an event’s note. An event has a date that Splat can put in order.".to_owned()))
            .children(problem_controls(title, previous, next, cx, |pages, at| pages.dates = at));
        column = by_page(column, &checks.loose_dates, current, false, cx);
    }
    let wanted = checks.requests();
    if let Some((first, _)) = wanted.iter().next() {
        let title = "Notes to write";
        let current = cursors
            .requests
            .as_ref()
            .filter(|(at, _)| wanted.get_next(at).is_some());
        let saved_offset = current.map_or(0, |(_, offset)| *offset);
        let current = current.map_or(first, |(at, _)| at);
        let previous = wanted
            .range(..current.clone())
            .rev()
            .take(ROWS)
            .last()
            .map(|(key, _)| key.clone());
        let next = wanted
            .range(current.clone()..)
            .nth(ROWS)
            .map(|(key, _)| key.clone());
        let offset = if previous.is_none() {
            0
        } else if next.is_none() {
            wanted.len() - wanted.range(current.clone()..).take(ROWS).count()
        } else {
            saved_offset
        };
        column = column
            .child(kit::heading(kit::Heading::Section(title), false))
            .child(note(
                "These links have no note. The most requested note comes first.".to_owned(),
            ))
            .when(previous.is_some() || next.is_some(), |column| {
                column.child(
                    kit::Pager::new(
                        title,
                        previous.map(|at| (at, offset.saturating_sub(ROWS))),
                        next.map(|at| (at, offset + ROWS)),
                    )
                    .name(title)
                    .count(format!(
                        "Notes {}–{} of {}",
                        offset + 1,
                        (offset + ROWS).min(wanted.len()),
                        wanted.len()
                    ))
                    .on_turn(kit::on_edit(
                        cx,
                        |root, at: &(crate::world::checks::Requested, usize)| {
                            root.app.world_page.problem_pages.requests = Some(at.clone())
                        },
                    )),
                )
            });
        for (row, ((lines, name), from)) in wanted.range(current.clone()..).take(ROWS).enumerate() {
            let name = name.clone();
            // One source at a time. A commonly missing name can occur across the
            // whole campaign, so never build a control for every note here.
            let source_at = root
                .pages
                .world
                .request_source
                .as_ref()
                .filter(|(id, key, at)| *id == campaign.id && key == &name && *at < from.len())
                .map_or(0, |(_, _, at)| *at);
            let Some(&page) = from.get(source_at) else {
                continue;
            };
            let source = crate::lookup::NoteFile::of(&index.items[page].entry);
            column = column.child(
                kit::wrapping_row()
                    .gap_x(theme::S)
                    .child(kit::body_text(name.clone()))
                    .child(
                        kit::Button::quiet(("world-write-missing", row), "New note…")
                            .name(format!("New note for {name}"))
                            .on_click(act(cx, {
                                let name = name.clone();
                                let id = source.id();
                                move |root, _, index, _, _| {
                                    let place = crate::world::SuggestedPlace::of(index, id);
                                    root.app.world_page.begin_named(&name, index, place)
                                }
                            })),
                    )
                    .child(note(crate::design::count(lines.0, "line", "lines"))),
            );
            if let Some(line) = checks
                .example(page, &name)
                .and_then(|at| index.items[page].lines.get(at))
            {
                column = column.child(note(line.words()));
            }
            let link = kit::Link::new(
                ("world-fix-link", row),
                format!("Repair in {}", source.path()),
            )
            .wrap()
            .name(format!("Repair {name} in {}", source.path()))
            .on_click(act(cx, {
                let name = name.clone();
                move |root, campaign, index, _, cx| {
                    let Some(page) = index.position(source.id()) else {
                        return;
                    };
                    let item = &index.items[page];
                    if item.entry.path != source.path() {
                        return;
                    }
                    if item.note_role() == Some(crate::world::Role::Session) {
                        let Some(id) = root
                            .app
                            .sessions
                            .gv_notes()
                            .iter()
                            .find(|note| {
                                crate::world::indexed_path(&campaign.path, &note.path)
                                    == source.path()
                            })
                            .map(|note| note.id)
                        else {
                            return;
                        };
                        root.app.sessions.open(id);
                        root.show_page(crate::Page::Sessions, cx);
                    } else {
                        root.app.world_page.press_open(index, page, None);
                    }
                    root.pages.world.link_request = Some(super::LinkRequest {
                        campaign: campaign.id,
                        source: source.clone(),
                        name: name.clone(),
                    });
                }
            }));
            column = column.child(link);
            if from.len() > 1 {
                let campaign_id = campaign.id;
                column = column.child(
                    kit::Pager::new(
                        ("world-link-sources", row),
                        source_at.checked_sub(1),
                        (source_at + 1 < from.len()).then_some(source_at + 1),
                    )
                    .name(format!("Sources for {name}"))
                    .count(format!("{} of {}", source_at + 1, from.len()))
                    .on_turn(kit::on_edit(cx, move |root, &at| {
                        root.pages.world.request_source = Some((campaign_id, name.clone(), at));
                    })),
                );
            }
        }
    }
    for (section, (title, words, found)) in [
        (
            "No summary",
            "Start each of these with one paragraph that says what the subject is. Lists and Lookup show it.",
            &checks.no_summary,
        ),
        (
            "Nothing points here",
            "These notes have no links to or from other notes. They have no place or group.",
            &checks.alone,
        ),
    ].into_iter().enumerate() {
        if !found.is_empty() {
            let current = cursors.notes[section];
            let current = if found.range(current..).next().is_some() { current } else { 0 };
            let previous = found.range(..current).rev().take(ROWS).last().copied();
            let next = found.range(current..).nth(ROWS).copied();
            column = column
                .child(kit::heading(kit::Heading::Section(title), false))
                .child(note(words.to_owned()))
                .children(problem_controls(title, previous, next, cx, move |pages, at| pages.notes[section] = at))
                .child(pages(cx, &found.range(current..).take(ROWS).copied().collect::<Vec<_>>()));
        }
    }
    for (section, (title, words, found)) in [
        (
            "One name on two notes",
            "A link to this name can point to more than one note. Give each note a distinct name.",
            &checks.shared_names,
        ),
        (
            "Said twice",
            "The same sentence is on each of these notes. Keep it on the note of its subject.",
            &checks.repeated,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        if !found.is_empty() {
            let current = &cursors.phrases[section];
            let current = if found.get_next(current).is_some() {
                current.clone()
            } else {
                String::new()
            };
            let previous = found
                .range(..current.clone())
                .rev()
                .take(ROWS)
                .last()
                .map(|(key, _)| key.clone());
            let next = found
                .range(current.clone()..)
                .nth(ROWS)
                .map(|(key, _)| key.clone());
            column = column
                .child(kit::heading(kit::Heading::Section(title), false))
                .child(note(words.to_owned()))
                .children(problem_controls(
                    title,
                    previous,
                    next,
                    cx,
                    move |pages, at| pages.phrases[section] = at,
                ));
            for (said, on) in found.range(current..).take(ROWS) {
                column = column.child(
                    kit::wrapping_row()
                        .gap_x(theme::S)
                        .child(kit::text(theme::Type::Small, c.text, said.clone()))
                        .child(pages(cx, on)),
                );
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
fn repair(
    root: &mut SplatRoot,
    campaign: &Campaign,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = theme::colors();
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
            kit::wrapping_row()
                .gap(theme::S)
                .when_some(folder, |line, folder| {
                    line.child(kit::secondary_text(folder))
                })
                .child(kit::OpenFile::Edit(path.clone()).link("world-repair-edit"))
                .child(kit::OpenFile::Show(path).link("world-repair-show"))
                .child(
                    kit::Button::quiet("world-repair-close", "Close note")
                        .on_click(kit::clicked(cx, |root| root.app.world_page.keep_repair())),
                ),
        );
    if let Some(disk) = view.disk.clone() {
        column = column
            .child(conflict_message(
                "This note changed on disk. Your draft is safe until you choose.",
                (
                    "world-conflict-copy".into(),
                    "world-conflict-overwrite".into(),
                    "world-conflict-reload".into(),
                ),
                view.text.clone(),
                kit::outcome::DraftRisk::Write,
                None,
                cx,
                |root, campaign, _, choice, _, _| {
                    let texts = root.app.world_notes.texts();
                    if let Some(repair) = root.app.world_page.repair_mut()
                        && repair.press_choice(texts, campaign, choice)
                    {
                        root.app.world_page.repair_saved(campaign);
                    }
                },
            ))
            .child(
                div().h(window.viewport_size().height * 0.52).child(
                    kit::DraftComparison::new(
                        gpui::ElementId::Name(
                            format!("world-compare-{}-{}", campaign.id, view.path).into(),
                        ),
                        view.text.clone(),
                        disk,
                    )
                    .source(),
                ),
            );
        return pane("world-repair", footer, column);
    }
    let save = act::<gpui::ClickEvent>(cx, |root, campaign, _, _, _| {
        let texts = root.app.world_notes.texts();
        if let Some(repair) = root.app.world_page.repair_mut()
            && repair.press_save(texts, campaign)
        {
            root.app.world_page.repair_saved(campaign);
        }
    });
    // One rule for the save row: a draft Save refuses is Invalid, changed or not; after Save
    // failed on the disk it stays open to try again, with secondary emphasis.
    let mut state = DraftState::new(
        DraftOrigin::Saved, // a repair edits a file on disk
        Changed::from(view.dirty),
        Primary::Draft,
    )
    .locks_campaign();
    if let Some(problem) = &view.problem {
        state = state.check(Diagnosis::refused(problem.as_str()));
    }
    if view.failed {
        state = state.not_saved();
    }
    let key = format!("world-repair-{}-{}", campaign.id, view.path);
    let handle = match &root.pages.world.repair_editor {
        Some((kept, handle)) if kept == &key => handle.clone(),
        _ => {
            let handle = kit::EditorHandle::new("", window, cx);
            root.pages.world.repair_editor = Some((key, handle.clone()));
            handle
        }
    };
    // The field takes the spare height after the heading, save row and actual
    // diagnostic. Long diagnostics scroll as a group below the field.
    let editor = div().flex_1().min_h(px(120.0)).child(
        kit::TextEditor::new(
            gpui::ElementId::Name(format!("world-repair-text-{}", view.path).into()),
            view.text,
        )
        .name("Repair text")
        .handle(&handle)
        .mono()
        .fill()
        .on_change(on_words(cx, |root, words| {
            if let Some(repair) = root.app.world_page.repair_mut() {
                repair.set_text(words);
            }
        })),
    );
    let mut controls = kit::v_flex().pl(theme::S).gap(theme::S).child(save_row(
        &state,
        SaveFor::Repair,
        root.pages.save.on_page(),
        save,
        cx.listener(|root: &mut SplatRoot, _, _, cx| {
            if let Some(repair) = root.app.world_page.repair_mut() {
                repair.press_discard();
            }
            cx.notify();
        }),
    ));
    // Keep the problem beside Invalid. A line number returns to the actual error in source.
    controls = controls.children(footer);
    if let Some(number) = view.line {
        controls = controls.child(kit::h_flex().child(kit::button::line([
            kit::Button::quiet("world-repair-line", format!("Go to line {number}")).on_click(
                move |_, window, cx| {
                    let words = handle.shown_words(cx);
                    let offset = words
                        .split_inclusive('\n')
                        .take(number.saturating_sub(1))
                        .map(str::len)
                        .sum();
                    handle.set_caret(offset, cx);
                    handle.focus(window, cx);
                },
            ),
        ])));
    }
    kit::Pane::form("world-repair", &super::detail_scope())
        .fixed()
        .child(
            kit::v_flex()
                .size_full()
                .gap(theme::S)
                .child(
                    kit::scroll::scroll_column("world-repair-heading", column.pl(theme::S)).fit(),
                )
                .child(editor.ml(theme::S).mr(theme::SCROLL_BAR_WIDTH))
                .child(kit::scroll::scroll_column("world-repair-actions", controls).fit()),
        )
        .note_column()
        .into_any_element()
}

/// Copy and resolve a changed World file, including a repair or a field edit.
pub(super) fn conflict_message(
    words: impl Into<SharedString>,
    (copy, overwrite, reload): (gpui::ElementId, gpui::ElementId, gpui::ElementId),
    draft: impl Into<SharedString>,
    risk: kit::outcome::DraftRisk,
    compare: Option<kit::Button>,
    cx: &mut Context<SplatRoot>,
    choose: impl Fn(
        &mut SplatRoot,
        &Campaign,
        &ContentIndex,
        DiskConflictChoice,
        &mut Window,
        &mut Context<SplatRoot>,
    ) + 'static,
) -> kit::Message {
    let message = kit::Message::new(kit::Tone::Warning, words).copy_draft(copy, draft);
    let message = match compare {
        Some(button) => message.action(button),
        None => message,
    };
    message.draft_choices(
        (overwrite, crate::design::OVERWRITE_DRAFT),
        (reload, crate::design::RELOAD_DRAFT),
        risk,
        cx.listener(
            move |root, choice: &crate::design::DraftChoice, window, cx| {
                if let Some((campaign, index)) = super::world(root) {
                    let choice = match choice {
                        crate::design::DraftChoice::Keep => DiskConflictChoice::Overwrite,
                        crate::design::DraftChoice::Discard => DiskConflictChoice::Reload,
                    };
                    choose(root, &campaign, &index, choice, window, cx);
                    cx.notify();
                }
            },
        ),
    )
}

enum SaveFor {
    Repair,
    Recovered(super::reader::Host),
}

/// The save row: the draft's state word, Discard (or a clean form's Cancel), the reason, and
/// Save at the row's end. Every part comes from the one rule of a save row
/// (`design::save_row::DraftState`): the word and its tone, Save's weight and why it waits,
/// Discard or Cancel, and the reason, with `host`'s ids.
fn save_row(
    state: &DraftState<'_>,
    form: SaveFor,
    shortcut: bool,
    save: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    discard: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let (host, save_words) = match form {
        SaveFor::Repair => (super::reader::Host::World, "Save repaired note"),
        SaveFor::Recovered(host) => (host, "Apply draft"),
    };
    let save = match state.save_weight() {
        SaveWeight::Primary => kit::Button::primary(host.id("world-save"), save_words),
        SaveWeight::Secondary => kit::Button::secondary(host.id("world-save"), save_words),
    }
    .key_when("Ctrl+S", shortcut)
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
    if let SaveFor::Recovered(_) = form {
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

/// Show a field conflict or the pending values of a recovered draft. Only the DM can apply it.
pub(super) fn review_draft(
    root: &mut SplatRoot,
    host: super::reader::Host,
    item: &Item,
    index: &ContentIndex,
    campaign: &Campaign,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = theme::colors();
    let id = item.entry.id;
    let Some(view) = host.reader(root).draft_view(item, index, campaign) else {
        return div().into_any_element();
    };
    let mut form = kit::v_flex().pt(theme::M).max_w(theme::FORM_WIDTH);
    if let (crate::world::edit::SaveOffer::Choosing, Some(conflict)) = (view.save, &view.conflict) {
        form = form.child(conflict_message(
            conflict.words.clone(),
            (
                host.id("world-conflict-copy"),
                host.id("world-conflict-overwrite"),
                host.id("world-conflict-reload"),
            ),
            view.changes
                .iter()
                .map(|(label, value)| format!("{label}: {value}"))
                .collect::<Vec<_>>()
                .join("\n"),
            kit::outcome::DraftRisk::Undo,
            None,
            cx,
            move |root, campaign, index, choice, _, _| {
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
            },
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
                        .child(
                            kit::text(theme::Type::Small, c.text, words.clone())
                                .flex_1()
                                .min_w_0(),
                        )
                }),
            ));
        }
        return form.into_any_element();
    }
    form = form
        .track_focus(&host.jump(root).field(super::reader::Field::Review, cx))
        .child(kit::secondary_text("Review your draft before applying it."))
        .children(view.changes.into_iter().map(|(label, words)| {
            kit::flex_row()
                .items_start()
                .child(super::reader::value_label(label))
                .child(kit::body_text(words).min_w_0())
        }));
    let mut state = DraftState::new(
        DraftOrigin::Saved,
        Changed::from(view.save == crate::world::edit::SaveOffer::Save),
        Primary::Draft,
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
        SaveFor::Recovered(host),
        false,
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
