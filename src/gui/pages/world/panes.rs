//! The page's larger part: the held NPC's row, then
//! the repair, an unreadable note, a creation form or the held NPC's card, a checks view, the
//! open note, or no note. Each is a pane whose messages sit in its footer.
use super::{SplatRoot, act, footer, on_key, on_words};
use crate::design::DiskConflictChoice;
use crate::design::save_row::{Changed, Diagnosis, DraftOrigin, DraftState, Primary, SaveWeight};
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
        Pane::Creation => creation(root, campaign, index, cx),
        Pane::Checks(view) => checks(root, campaign, index, view, cx),
        Pane::Note(at) => super::reader::render(root, campaign, index, at, window, cx),
        Pane::Empty => empty(root, campaign, index, cx),
    };
    div()
        .flex()
        .flex_col()
        .size_full()
        .when_some(held, |column, name| column.child(held_row(&name, cx)))
        .child(div().flex_1().min_h_0().child(pane))
        .into_any_element()
}

/// The one row above another view while an unsaved generated NPC is held: `<name>`, the draft
/// status `Unsaved NPC`, then `Show`.
fn held_row(name: &str, cx: &mut Context<SplatRoot>) -> AnyElement {
    let c = theme::colors();
    let row = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(theme::S)
        .pb(theme::S)
        .child(kit::text(theme::Type::Body, c.text, name.to_owned()))
        .child(kit::status(&kit::Status::new(
            icons::DRAFT,
            crate::world::UNSAVED_NPC,
            c.document.unsaved,
        )))
        .child(kit::text(theme::Type::Body, c.muted, "·"))
        .child(
            kit::Link::new("world-held-show", "Show").on_click(cx.listener(
                |root: &mut SplatRoot, _, _, cx| {
                    root.app.world_page.press_show_held();
                    cx.notify();
                },
            )),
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
    pane(
        "world-empty",
        footer,
        kit::empty_state(
            icons::WORLD,
            "No note open",
            "Choose one from the list, or make a new one.",
            None::<AnyElement>,
        ),
    )
}

/// A creation form, the held NPC's card, or the page's error with its Cancel.
fn creation(
    root: &mut SplatRoot,
    campaign: &Campaign,
    index: &ContentIndex,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let lines = root.app.world_page.creation_footer();
    let footer = footer::render(lines, cx);
    let mut column = div().flex().flex_col().max_w(theme::FORM_WIDTH + px(160.0));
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
                    .on_click(cx.listener(|root: &mut SplatRoot, _, _, cx| {
                        root.app.world_page.cancel_error();
                        cx.notify();
                    })),
            ),
        );
    }
    let _ = campaign;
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
    let c = theme::colors();
    let page = &root.app.world_page;
    let (name, note_type) = page.new_fields();
    let (name, note_type) = (name.to_owned(), note_type.to_owned());
    let title = match kind {
        "npc" => "New NPC",
        "location" => "New location",
        _ => "New note",
    };
    let label = match kind {
        "npc" => "Create NPC",
        "location" => "Create location",
        _ => "Create note",
    };
    let reason = name.trim().is_empty().then_some("Type a name first.");
    let create = if root.app.world_page.run_open() {
        kit::Button::secondary("world-create", label)
    } else {
        kit::Button::primary("world-create", label)
    };
    let create = create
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
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme::S)
                .child(div().w(theme::FORM_WIDTH).flex_shrink(1.0).child(field))
                .when_some(create, |line, create| line.child(create)),
        )
    };
    let mut form = div()
        .flex()
        .flex_col()
        .child(kit::heading(kit::Heading::Group { title, count: 0 }, true));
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
            Some("Leave empty for a plain note. For example: faction or quest.".into()),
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
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme::L)
            .min_h(theme::Density::Read.control())
            .child(
                kit::Button::quiet("world-new-cancel", "Cancel")
                    .density(theme::Density::Read)
                    .line_start()
                    .on_click(cx.listener(|root: &mut SplatRoot, _, _, cx| {
                        root.app.world_page.cancel_new();
                        cx.notify();
                    })),
            )
            .when_some(detail, |line, detail| {
                line.child(kit::text(theme::Type::Small, c.muted, detail))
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
    let c = theme::colors();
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
    let mut column = div()
        .flex()
        .flex_col()
        .gap(theme::XS)
        .max_w(theme::READER_MEASURE)
        .child(kit::heading(
            kit::Heading::Group {
                title: "Generated NPC",
                count: 0,
            },
            true,
        ))
        .children(npc_parts(
            ("world-npc-name", "world-npc-reroll"),
            &card.npc,
            on_words(cx, |root, words| {
                root.app.world_page.set_generated_name(words)
            }),
            None,
            |part| act_on(cx, CardAct::Reroll(part)),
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
    for (at, source) in card.sources.iter().enumerate() {
        let (kind, path) = source.split_once(": ").unwrap_or(("npc-name", source));
        let label = if kind == "npc-name" {
            "Names".to_owned()
        } else {
            crate::design::reader::human_label(kind)
        };
        let path = path.to_owned();
        column = column.child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(theme::XS)
                .child(kit::text(
                    theme::Type::Small,
                    c.muted,
                    format!("{label} from"),
                ))
                .child(
                    kit::Link::new(("world-card-source", at), path.clone())
                        .wrap()
                        .on_click(cx.listener(move |root: &mut SplatRoot, _, _, cx| {
                            open_note(root, &path);
                            cx.notify();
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
                .on_click(cx.listener(move |root: &mut SplatRoot, _, _, cx| {
                    open_note(root, &path);
                    cx.notify();
                })),
            ),
        );
    }
    let save = if run_open {
        kit::Button::secondary("world-card-save", "Save NPC")
    } else {
        kit::Button::primary("world-card-save", "Save NPC")
    };
    column
        .child(kit::text(
            theme::Type::Small,
            c.muted,
            format!("Will save {}", card.save_path),
        ))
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
                    undo_reroll_button("world-card-undo-reroll")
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
        ))
        .into_any_element()
}

/// `Undo reroll all` on a card that holds a generated NPC (World's, Lookup's, a session note's
/// `/` menu), while its `npc_generator::RerollUndo` holds the NPC from before: it brings that
/// NPC back. The next roll or change of the card, and its close, take it away.
pub(crate) fn undo_reroll_button(id: &'static str) -> kit::Button {
    kit::Button::quiet(id, UNDO_REROLL).density(theme::Density::Read)
}

/// The words of `undo_reroll_button`.
pub(crate) const UNDO_REROLL: &str = "Undo reroll all";

/// A generated NPC's parts, as each card that holds one draws them (World's, Lookup's, a session
/// note's `/` menu): its name in a field the DM can change, then each attribute; each part with
/// its own `Reroll`, which rolls that part again and keeps the others (`npc_generator::Move`).
/// `ids` are the name field's id and the rerolls' id stem.
pub(crate) fn npc_parts(
    (name_id, reroll_id): (&'static str, &'static str),
    npc: &splat_content_ui::npc_generator::Generated,
    on_name: impl Fn(&str, &mut Window, &mut gpui::App) + 'static,
    on_enter: Option<super::KeyHandler>,
    mut on_reroll: impl FnMut(
        splat_content_ui::npc_generator::Part,
    )
        -> Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static>,
) -> Vec<AnyElement> {
    use splat_content_ui::npc_generator::Part;
    let c = theme::colors();
    let mut reroll = |part: Part, at: usize| {
        kit::Button::quiet((reroll_id, at), "Reroll")
            .icon(icons::DICE)
            .density(theme::Density::Read)
            .name(format!("Reroll {}", part.label().to_lowercase()))
            .on_click(on_reroll(part))
    };
    let mut rows = vec![
        kit::field(
            "Name",
            None,
            None,
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme::S)
                .child(
                    div().flex_1().min_w_0().max_w(theme::FORM_WIDTH).child(
                        kit::TextField::new(name_id, npc.name.clone())
                            .name("NPC name")
                            .on_change(on_name)
                            .when_some(on_enter, |field, on_enter| {
                                field.on_enter(move |window, cx| on_enter(window, cx))
                            }),
                    ),
                )
                .child(reroll(Part::Name, 0)),
        )
        .into_any_element(),
    ];
    for (at, part) in Part::ALL.into_iter().enumerate().skip(1) {
        rows.push(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme::S)
                .child(div().flex_1().min_w_0().child(kit::text(
                    theme::Type::Body,
                    c.text,
                    format!("{}: {}", part.label(), npc.part(part)),
                )))
                .child(reroll(part, at))
                .into_any_element(),
        );
    }
    rows
}

/// A card's table file opens as a note link does (`markdown_view::send_note_link`):
/// the frame logic's `Splat::route` opens it in Lookup, by its path, not by a search.
pub(crate) fn open_note(root: &mut SplatRoot, path: &str) {
    crate::markdown_view::send_note_link(&root.ctx, path.to_owned(), None);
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
    let note = |words: String| kit::text(theme::Type::Small, c.muted, words);
    let open = |cx: &mut Context<SplatRoot>, page: usize, heading: Option<String>| {
        act::<gpui::ClickEvent>(cx, move |root, _, index, _, _| {
            root.app.world_page.press_open(index, page, heading.clone());
        })
    };
    let mut column = div()
        .flex()
        .flex_col()
        .gap(theme::XS)
        .max_w(theme::READER_MEASURE);
    // One page's lines, then its name.
    let by_page = |column: gpui::Div,
                   found: &[crate::world::checks::Found],
                   questions: bool,
                   cx: &mut Context<SplatRoot>| {
        let mut column = column;
        let mut place = 0;
        let groups: Vec<_> = found.chunk_by(|a, b| a.page == b.page).collect();
        for group in groups.iter().take(ROWS) {
            for line in *group {
                let link = kit::Link::new(("world-check-line", place), line.words.clone())
                    .wrap()
                    .on_click(open(cx, line.page, line.heading.clone()));
                let row = if questions {
                    let editable = line.open_box.is_some()
                        && crate::world::edit::editable(&index.items[line.page], index);
                    let at = place;
                    div()
                        .flex()
                        .flex_row()
                        .items_start()
                        .child(div().w(theme::XXL).flex_none().when(editable, |slot| {
                            slot.child(kit::target(
                                div().child(
                                    kit::Checkbox::new(("world-tick", at), "", false).on_click(
                                        act(cx, move |root, campaign, index, _, _| {
                                            root.app.world_page.press_tick(index, campaign, at);
                                        }),
                                    ),
                                ),
                                format!("Open: {}", line.words),
                            ))
                        }))
                        .child(link)
                        .into_any_element()
                } else {
                    link.into_any_element()
                };
                column = column.child(row);
                place += 1;
            }
            let page = group[0].page;
            column = column.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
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
        if groups.len() > ROWS {
            column = column.child(note(crate::design::count(
                groups.len() - ROWS,
                "more",
                "more",
            )));
        }
        column
    };
    if view == View::Questions {
        column = column
            .child(kit::text(theme::Type::Display, c.text, "Open questions"))
            .child(note(
                "Each unticked task line in the world’s notes. Tick a question when you decide."
                    .to_owned(),
            ))
            .child(kit::gap(theme::S));
        if checks.questions.is_empty() {
            column = column.child(note("No open questions.".to_owned()));
        }
        column = by_page(column, &checks.questions, true, cx);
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
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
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
        column = by_page(column, &checks.loose_dates, false, cx);
    }
    if !checks.wanted.is_empty() {
        column = column
            .child(kit::heading(kit::Heading::Section("Pages to write"), false))
            .child(note("A link names each of these, and no note has the name. The note that most lines want is first.".to_owned()));
        for (name, lines, from) in checks.wanted.iter().take(ROWS) {
            column = column.child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_x(theme::S)
                    .child(kit::text(theme::Type::Body, c.text, name.clone()))
                    .child(note(format!(
                        "{} in",
                        crate::design::count(*lines, "line", "lines")
                    )))
                    .child(pages(cx, from)),
            );
        }
        if checks.wanted.len() > ROWS {
            column = column.child(note(crate::design::count(
                checks.wanted.len() - ROWS,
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
                .child(pages(cx, &found[..found.len().min(ROWS)]));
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
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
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
    let show = crate::world::model::file_link(&path);
    let folder = view
        .path
        .rsplit_once('/')
        .map(|(folder, _)| format!("{folder}/"));
    let column =
        div()
            .flex()
            .flex_col()
            .gap(theme::S)
            .child(kit::text(theme::Type::Display, c.text, view.file))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme::S)
                    .when_some(folder, |line, folder| {
                        line.child(kit::text(theme::Type::Small, c.muted, folder))
                    })
                    .child(
                        kit::Link::new("world-unread-show", "Show file")
                            .hint(path.display().to_string())
                            .on_click(move |_, _, cx| cx.open_url(&show)),
                    ),
            )
            .child(
                div().max_w(theme::READER_MEASURE + px(40.0)).child(
                    kit::Message::new(kit::Tone::Error, view.words)
                        .action(
                            kit::Button::secondary("world-unread-again", "Try again")
                                .density(theme::Density::Read)
                                .on_click(cx.listener(|root: &mut SplatRoot, _, _, cx| {
                                    root.app.world_page.unread_again();
                                    cx.notify();
                                })),
                        )
                        .action(
                            kit::Button::secondary("world-unread-close", "Close note")
                                .density(theme::Density::Read)
                                .on_click(cx.listener(|root: &mut SplatRoot, _, _, cx| {
                                    root.app.world_page.cancel_error();
                                    cx.notify();
                                })),
                        ),
                ),
            )
            .child(
                kit::QuietSection::new("world-unread-details", "Technical details")
                    .child(kit::text(theme::Type::Small, c.muted, view.system)),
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
        cx.listener(
            |root: &mut SplatRoot,
             pressed: &kit::messages::Pressed<crate::world::repair::RepairAct>,
             _,
             cx| {
                if let Some(press) = pressed.take()
                    && let Some(repair) = root.app.world_page.repair_mut()
                {
                    repair.press_footer(press);
                }
                cx.notify();
            },
        ),
    );
    let path = campaign.path.join(&view.path);
    let (edit, show) = (
        crate::world::model::obsidian_link(&path),
        crate::world::model::file_link(&path),
    );
    let folder = view
        .path
        .rsplit_once('/')
        .map(|(folder, _)| format!("{folder}/"));
    let mut column = div()
        .flex()
        .flex_col()
        .gap(theme::S)
        .child(kit::text(theme::Type::Display, c.text, view.file.clone()))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme::S)
                .when_some(folder, |line, folder| {
                    line.child(kit::text(theme::Type::Small, c.muted, folder))
                })
                .child(
                    kit::Link::new("world-repair-edit", "Edit in Obsidian")
                        .hint(path.display().to_string())
                        .on_click(move |_, _, cx| cx.open_url(&edit)),
                )
                .child(
                    kit::Link::new("world-repair-show", "Show file")
                        .hint(path.display().to_string())
                        .on_click(move |_, _, cx| cx.open_url(&show)),
                ),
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
            "Save repaired note",
            super::reader::Host::World,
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

/// The save row: the draft's state word, Discard (or a clean form's Cancel), the reason, and
/// Save at the row's end. Every part comes from the one rule of a save row
/// (`design::save_row::DraftState`): the word and its tone, Save's weight and why it waits,
/// Discard or Cancel, and the reason, with `host`'s ids. In Lookup's narrow panel the reason has
/// its own line under the row, not beside Save.
fn save_row(
    state: &DraftState<'_>,
    save_words: &'static str,
    host: super::reader::Host,
    save: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    discard: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let c = theme::colors();
    let save = match state.save_weight() {
        SaveWeight::Primary => kit::Button::primary(host.id("world-save"), save_words),
        SaveWeight::Secondary => kit::Button::secondary(host.id("world-save"), save_words),
    }
    .key("Ctrl+S")
    .blocked(state.save_blocked().map(str::to_owned))
    .on_click(save);
    let mut line = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(theme::S)
        .min_h(theme::Density::Scan.control())
        .child({
            let status = state.status();
            // Named for the harness by its word (`Save row: Invalid`).
            kit::target(
                kit::status(&kit::Status::of(&status)).relative(),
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
        .map(|reason| kit::text(theme::Type::Small, c.muted, reason.to_owned()));
    if host == super::reader::Host::Lookup {
        // In Lookup's narrow panel the reason has its own line under the row, so Save stays
        // inside the pane (the narrow save row).
        return div()
            .flex()
            .flex_col()
            .child(line.child(div().flex_1()).child(save))
            .children(reason)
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
        div()
            .flex()
            .flex_col()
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
    div()
        .flex()
        .flex_row()
        .gap(theme::M)
        .child(side("Your draft", mine))
        .child(side("On disk", theirs))
        .into_any_element()
}

/// The edit form, in place of the note's rows and text: Stat block, Place and Part of with
/// their Change, Status, Text, then the save row.
pub(super) fn edit_form(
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
    let mut form = div()
        .flex()
        .flex_col()
        .pt(theme::M)
        .max_w(theme::FORM_WIDTH);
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
            form = form.child(div().flex().flex_col().pt(theme::L).gap(theme::S).children(
                conflict.effects.iter().map(|(label, words)| {
                    div()
                        .flex()
                        .flex_row()
                        .gap(theme::S)
                        .child(div().w(px(104.0)).flex_none().child(kit::text(
                            theme::Type::Small,
                            c.muted,
                            label.clone(),
                        )))
                        .child(kit::text(theme::Type::Small, c.text, words.clone()))
                }),
            ));
        }
        return form.into_any_element();
    }
    let value = |value: &DraftValue| match value {
        DraftValue::Set(words) => kit::text(theme::Type::Body, c.text, words.clone()),
        DraftValue::NotSet => kit::text(theme::Type::Small, c.muted, "not set"),
        DraftValue::NotRead => kit::text(theme::Type::Small, c.result.warning, "not read"),
    };
    let change =
        |cx: &mut Context<SplatRoot>, key: &'static str, label: &str, blocked: Option<String>| {
            kit::Button::quiet(
                host.id(gpui::ElementId::Name(
                    format!("world-draft-change-{key}").into(),
                )),
                "Change",
            )
            .density(theme::Density::Read)
            .name(format!("Change {label}"))
            .blocked(blocked)
            .on_click(cx.listener(move |root: &mut SplatRoot, _, _, cx| {
                host.reader(root).press_draft_change(key);
                cx.notify();
            }))
        };
    let picker_key = host.reader(root).picker_view().map(|view| view.key);
    let status_focus = host.jump(root).field(super::reader::Field::Status, cx);
    let mut rows: Vec<(&'static str, &'static str, &DraftValue, Option<String>)> = Vec::new();
    if let Some(creature) = &view.creature {
        rows.push(("creature", "Stat block", creature, None));
    }
    rows.push(("in", "Place", &view.place, None));
    rows.push((
        "part_of",
        "Part of",
        &view.groups,
        view.groups_error.as_ref().map(|(reason, _)| reason.clone()),
    ));
    for (key, label, shown, blocked) in rows {
        form = form.child(kit::field(
            label,
            None,
            None,
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme::L)
                .child(value(shown))
                .child(change(cx, key, label, blocked)),
        ));
        if key == "part_of"
            && let Some((reason, whole)) = &view.groups_error
        {
            let url = crate::world::model::obsidian_link(&campaign.path.join(&view.path));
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
                            url,
                        )),
                    ),
                ),
            );
        }
        if picker_key == Some(key) {
            form = form.child(super::reader::picker(root, host, item, index, true, cx));
        }
    }
    form = form.child(kit::field(
        "Status",
        None,
        None,
        div().w_full().track_focus(&status_focus).child(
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
        ),
    ));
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
        "Save changes",
        host,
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
