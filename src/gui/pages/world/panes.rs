//! The World page's larger part: a note, a new note, an NPC, a repair, or the checks.
use super::{SplatRoot, act, footer::page_acts, on_key, on_words};
use crate::design::Save;
use crate::gui::theme::Density;
use crate::gui::{icons, kit, theme};
use crate::lookup::{ContentIndex, GeneratedCard};
use crate::persistence::Campaign;
use crate::world::checks::{Checks, Findings, Found, ProblemPages, Requested};
use crate::world::page::{AnswerDraft, CHECK_ROWS as ROWS, CardAct, Layout, NewForm, Pane, Tick};
use crate::world::page::{View, WorldPage};
use crate::world::{Passage, SuggestedPlace, WorldType};
use gpui::{
    AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, Window, div, prelude::*,
    px,
};
use uuid::Uuid;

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
        Pane::Unread => unread(root, campaign, cx),
        Pane::Creation => creation(root, index, window, cx),
        Pane::Checks(view) => checks(root, campaign, index, view, cx),
        Pane::Note(at) => super::reader::render(root, campaign, index, at, window, cx),
        Pane::Empty => empty(root, cx),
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

fn held_row(name: &str, cx: &mut Context<SplatRoot>) -> AnyElement {
    kit::npc_card::held_row(
        name,
        kit::Link::new("world-held-show", "Show")
            .on_click(kit::clicked(cx, |root| root.app.world_page.open_held())),
    )
}

fn pane(
    id: impl Into<gpui::ElementId>,
    footer: Vec<AnyElement>,
    body: impl IntoElement,
) -> AnyElement {
    let pane = kit::Pane::form(id, &super::detail_scope()).messages(footer);
    pane.child(div().w_full().pl(theme::S).child(body))
        .into_any_element()
}

fn empty(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let footer = page_acts(root, None, cx);
    let (title, help) = match root.app.world_page.at.layout {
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

fn creation(
    root: &mut SplatRoot,
    index: &ContentIndex,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let footer = page_acts(root, None, cx);
    let page = &mut root.app.world_page;
    let focus = page.take_focus_new_name();
    let shortcut = root.pages.save.on_page();
    let body = if let Some(form) = page.new_form() {
        new_form(page, form, (focus, shortcut), index, window, cx)
    } else if let Some(card) = page.card() {
        let copied = root.pages.world.marker.as_ref();
        let copied = copied.and_then(kit::Copied::owner).copied();
        let copied = copied.is_some() && copied == root.app.campaigns.active_id();
        card_view(
            card.current(),
            card.can_undo(),
            (shortcut, copied),
            index,
            cx,
        )
    } else {
        return div().into_any_element();
    };
    let column = kit::v_flex().max_w(theme::FORM_WIDTH + px(160.0));
    pane("world-creation", footer, column.child(body))
}

fn suggested_place(
    place: Option<&SuggestedPlace>,
    index: &ContentIndex,
    cx: &mut Context<SplatRoot>,
    set: impl Fn(&mut SplatRoot, Option<SuggestedPlace>) + Clone + 'static,
) -> gpui::Div {
    let clear = set.clone();
    let menu = kit::world_type::place(
        "world-new-place",
        kit::world_type::Place::Suggested(place),
        index,
        super::reader::place_choices(Uuid::nil()),
        cx,
        move |root, place| {
            let index = root.app.lookup.index();
            let place = place.and_then(|place| SuggestedPlace::picked(index.as_deref()?, place));
            set(root, place);
        },
    );
    kit::h_flex()
        .w_full()
        .gap(theme::S)
        .child(kit::secondary_text("Place"))
        .child(div().flex_1().min_w_0().child(menu))
        .children(place.map(|_| {
            kit::Button::quiet("world-clear-proposed", "Clear place")
                .on_click(kit::clicked(cx, move |root| clear(root, None)))
        }))
}

fn new_form(
    page: &WorldPage,
    form: &NewForm,
    (focus, shortcut): (bool, bool),
    index: &ContentIndex,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let id = form.id;
    let kind = form.world_type();
    let plain = form.kind == "note";
    let (subject, label) = match kind.definition().filter(|_| !plain) {
        Some(definition) => (definition.label, definition.command),
        None => ("note", "Create note"),
    };
    let path = crate::world::new_entry_path(Some(index), &form.name, &kind);
    let existing = index
        .campaign
        .as_ref()
        .and_then(|campaign| index.campaign_file(campaign.id, &path))
        .filter(|&at| crate::world::is_world(&index.items[at]))
        .map(|at| index.items[at].entry.id);
    let destination = if form.name.trim().is_empty() {
        Err("Type a name first.".to_owned())
    } else {
        match crate::world::entry_path_problem(index, &path) {
            Some(reason) => Err(reason),
            None => Ok(path),
        }
    };
    let enter = |cx: &mut Context<SplatRoot>| {
        on_key(cx, move |root, campaign, index, _, _| {
            root.app.world_page.create(id, campaign, index);
        })
    };
    let escape = |cx: &mut Context<SplatRoot>| {
        on_key(cx, move |root, _, _, _, _| root.app.world_page.close_form())
    };
    let create = kit::Button::primary("world-create", label)
        .key_when("Ctrl+S", shortcut)
        .on_click(act(cx, move |root, campaign, index, _, _| {
            root.app.world_page.create(id, campaign, index);
        }));
    let cancel = if form.started() {
        kit::Button::quiet("world-new-discard", "Discard draft")
            .name("Discard new note")
            .on_click(kit::clicked(cx, move |root| {
                root.app.world_page.discard_form(id);
            }))
    } else {
        kit::Button::quiet("world-new-cancel", "Cancel")
            .on_click(kit::clicked(cx, |root| root.app.world_page.close_form()))
    };
    let field = |part: &str| SharedString::from(format!("world-new-{part}-{id}"));
    let name = kit::TextField::new(field("name"), form.name.clone())
        .name("Name")
        .focus(focus)
        .on_change(on_words(cx, move |root, words| {
            let page = &mut root.app.world_page;
            page.edit_form(id, |form| words.clone_into(&mut form.name));
        }))
        .on_enter(enter(cx))
        .on_escape(escape(cx));
    let mut column = kit::v_flex()
        .w_full()
        .max_w(theme::FORM_WIDTH)
        .child(kit::heading(
            kit::Heading::Panel(&format!("New {subject}")),
            true,
        ));
    if plain {
        column = column.children(page.other_forms().map(|other| {
            let id = other.id;
            let link = kit::Link::new(
                SharedString::from(format!("world-continue-note-{id}")),
                format!("Continue “{}”", other.label()),
            );
            kit::wrapping_row()
                .gap(theme::S)
                .child(kit::secondary_text("Draft kept"))
                .child(link.wrap().on_click(kit::clicked(cx, move |root| {
                    root.app.world_page.continue_form(id);
                })))
        }));
    }
    column = column.child(kit::field("Name", None, None, name));
    if plain {
        let set = move |root: &mut SplatRoot, words: &str| {
            let page = &mut root.app.world_page;
            page.edit_form(id, |form| words.clone_into(&mut form.note_type));
        };
        let field = kit::TextField::new(field("type"), form.note_type.clone())
            .name("Type (optional)")
            .on_change(on_words(cx, set))
            .on_enter(enter(cx))
            .on_escape(escape(cx));
        let types = kit::world_type::menu_for(
            "world-new-types",
            kit::world_type::Action::Field(Box::new(field)),
            window,
            cx,
            move |root, kind, _, _| {
                set(root, kind.as_str());
                kit::Answer::Took
            },
        );
        column = column
            .child(kit::field("Type (optional)", None, None, types))
            .child(kit::help("Choose a type, enter your own or leave this blank for a plain note. For a quest, choose Storyline under Type. You can also start with New → Storyline."));
    }
    let place = (!kind.is_none()).then(|| {
        suggested_place(form.place.as_ref(), index, cx, move |root, place| {
            let page = &mut root.app.world_page;
            page.edit_form(id, |form| form.place = place);
        })
    });
    column
        .children(place)
        .children(crate::world::template_hint(index, &kind).map(kit::secondary_text))
        .children(existing.map(|note| {
            kit::Link::new("world-new-existing", "Open existing note").on_click(act(
                cx,
                move |root, _, index, _, _| {
                    if index.position(note).is_some() {
                        root.app.world_page.press_note(note);
                    }
                },
            ))
        }))
        .child(kit::button::create_actions(cancel, create, destination).pt(theme::S))
        .into_any_element()
}

fn card_view(
    card: &GeneratedCard,
    can_undo: bool,
    (shortcut, copied): (bool, bool),
    index: &ContentIndex,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let act_on = |cx: &mut Context<SplatRoot>, card_act: CardAct| {
        act::<gpui::ClickEvent>(cx, move |root, campaign, index, _, _| {
            root.app.world_page.card_act(card_act, campaign, index);
        })
    };
    let destination = crate::world::npc_destination(Some(index), &card.npc.name);
    let entity = cx.entity().downgrade();
    let place = suggested_place(card.place.as_deref(), index, cx, |root, place| {
        let page = &mut root.app.world_page;
        page.edit_card(|card| card.place = place.map(std::sync::Arc::new));
    });
    let template = crate::world::template_hint(index, &WorldType::NPC);
    let parts = kit::npc_card::npc_parts(
        ("world-npc-name".into(), "world-npc-reroll".into()),
        &card.npc,
        &destination,
        on_words(cx, |root, words| {
            let page = &mut root.app.world_page;
            page.edit_card(|card| words.clone_into(&mut card.npc.name));
        }),
        on_key(cx, |root, campaign, index, _, _| {
            root.app.world_page.card_act(CardAct::Save, campaign, index);
        }),
        move |at| {
            let entity = entity.clone();
            Box::new(move |words, _, cx| {
                let _ = entity.update(cx, |root, cx| {
                    let page = &mut root.app.world_page;
                    page.edit_card(|card| card.npc.edit_attribute(at, words));
                    cx.notify();
                });
            })
        },
        |part| act_on(cx, CardAct::Reroll(part)),
    );
    let ids = ["save", "again", "discard", "undo-reroll"];
    let actions = kit::npc_card::actions(
        ids.map(|part| SharedString::from(format!("world-card-{part}")).into()),
        &destination,
        shortcut,
        act_on(cx, CardAct::Save),
        act_on(cx, CardAct::Again),
        act_on(cx, CardAct::Discard),
        can_undo.then(|| act_on(cx, CardAct::UndoReroll)),
    );
    let sources = kit::npc_card::sources(
        ("world-card-source", "world-card-problem"),
        &card.sources,
        &card.problems,
        cx,
        open_note,
    );
    let own_names = sources.is_empty();
    let names = own_names.then(|| {
        kit::Button::quiet("world-copy-marker", crate::lookup::COPY_MARKER)
            .copied(copied)
            .density(Density::Read)
            .hint(crate::lookup::NAMES_MARKER)
            .on_click(act(cx, |root, campaign, _, window, cx| {
                let marker = crate::lookup::NAMES_MARKER.to_owned();
                let copied = kit::Copied::write(campaign.id, marker, window, cx);
                root.pages.world.marker = Some(copied);
            }))
            .into_any_element()
    });
    kit::v_flex()
        .gap(theme::XS)
        .max_w(theme::READER_MEASURE)
        .child(kit::group_heading("Generated NPC", 0, true))
        .child(place)
        .children(template.map(kit::secondary_text))
        .children(parts)
        .child(kit::npc_card::controls(&destination, actions, names))
        .children(own_names.then(|| kit::help(crate::lookup::OWN_NAMES_HELP)))
        .children(sources)
        .into_any_element()
}

pub(crate) fn open_note(root: &mut SplatRoot, path: &str) {
    crate::markdown_view::send_note_link(&root.ctx, path.to_owned(), None);
}

pub(super) fn answer_button(
    tick: Tick,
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
    draft: &AnswerDraft,
    from_note: bool,
    focus: bool,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let (id, words) = (draft.id, &draft.tick.answer);
    let save = move |root: &mut SplatRoot| root.app.world_page.save_answer(id, None);
    let close = move |root: &mut SplatRoot| root.app.world_page.close_answer(id);
    let field = SharedString::from(format!("world-decision-{id}"));
    let field = kit::TextField::new(field, words.clone())
        .name("Your answer")
        .placeholder("What did you decide?")
        .focus(focus)
        .on_change(on_words(cx, move |root, words| {
            root.app.world_page.edit_answer(id, words);
        }))
        .on_enter(kit::on_act(cx, save))
        .on_escape(kit::on_act(cx, close));
    let back = if from_note {
        "Back to note"
    } else {
        "All questions"
    };
    let back = kit::Button::quiet("world-answer-list", back).on_click(kit::clicked(cx, close));
    let discard = (!words.is_empty()).then(|| {
        kit::Button::quiet("world-answer-discard", "Discard")
            .name("Discard answer draft")
            .on_click(kit::clicked(cx, move |root| {
                root.app.world_page.discard_answer(id);
            }))
    });
    let moved = draft.moved.map(|at| {
        let label = format!("Answer moved question on line {}", at + 1);
        kit::Button::secondary("world-answer-reconnect", label)
            .on_click(kit::clicked(cx, move |root| {
                root.app.world_page.save_answer(id, Some(at))
            }))
    });
    let button = kit::Button::secondary("world-answer-save", "Save answer")
        .blocked(words.trim().is_empty().then_some("Type an answer first."))
        .on_click(kit::clicked(cx, save));
    kit::v_flex()
        .gap(theme::XS)
        .on_action(cx.listener(move |root, _: &crate::gui::Save, _, cx| {
            save(root);
            cx.notify();
        }))
        .child(field)
        .child(kit::button::line(
            std::iter::once(back)
                .chain(discard)
                .chain(moved)
                .chain([button]),
        ))
        .relative()
        .children(focus.then(|| kit::reveal::reveal(kit::reveal::Align::Least)))
}

pub(super) fn question_row(
    page: &WorldPage,
    index: &ContentIndex,
    line: &Found,
    at: usize,
    words: impl IntoElement,
    focus: &mut bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let tick = page.question(index, line);
    let active = page.inline_answer(index, line);
    let resolved = tick.as_ref().is_some_and(Tick::reopening);
    let row = kit::flex_row();
    #[cfg(test)]
    let row = row.id(format!(
        "world-question-{}-{at}",
        index.items[line.page].entry.id
    ));
    let tick_box = tick.clone().map(|tick| {
        let action = if resolved { "Reopen" } else { "Resolve" };
        kit::Checkbox::new(("world-tick", at), "", resolved)
            .name(format!("{action}: {}", line.words))
            .on_click(kit::clicked(cx, move |root| {
                root.app.world_page.decide(tick.clone());
            }))
    });
    let answer = tick
        .filter(|_| !resolved)
        .map(|tick| answer_button(tick, at, &line.words, cx));
    let resume = page.answer_for(index, line).filter(|_| active.is_none());
    let resume = resume.map(|draft| {
        let id = draft.id;
        kit::Button::quiet(("world-resume-question", at), "Resume…")
            .name(format!("Resume answer to {}", line.words))
            .on_click(resume_answer(id, cx))
    });
    let row = row
        .items_start()
        .child(div().w(theme::XXL).flex_none().children(tick_box))
        .child(div().min_w_0().child(words))
        .children(answer)
        .children(resume);
    match active {
        Some(draft) => kit::v_flex()
            .child(row)
            .child(answer_editor(draft, true, std::mem::take(focus), cx))
            .into_any_element(),
        None => row.into_any_element(),
    }
}

fn resume_answer(
    id: Uuid,
    cx: &Context<SplatRoot>,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    kit::clicked(cx, move |root: &mut SplatRoot| {
        if root.app.world_page.resume_answer(id) {
            root.pages.world.focus_answer = true;
        }
    })
}

/// The matches of a search in the questions, kept until the notes or the words change.
pub(super) struct QuestionMatches {
    generation: u64,
    resolved: bool,
    query: String,
    found: Findings,
}

fn secondary(words: impl Into<SharedString>) -> gpui::Div {
    kit::secondary_text(words)
}

fn note_link(
    id: impl Into<gpui::ElementId>,
    index: &ContentIndex,
    page: usize,
    cx: &mut Context<SplatRoot>,
) -> kit::Link {
    let id_of = index.items[page].entry.id;
    kit::Link::new(id, index.shown_name(page))
        .wrap()
        .on_click(act(cx, move |root, _, index, _, _| {
            if let Some(page) = index.position(id_of) {
                root.app.world_page.press_open(index, page, None);
            }
        }))
}

/// The found lines from note `start` on, under their notes. `preview` puts the summary of each
/// note beside them.
fn found_lines(
    root: &SplatRoot,
    index: &ContentIndex,
    found: &Findings,
    start: usize,
    (questions, preview): (bool, bool),
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let mut place = 0usize;
    let mut notes = Vec::new();
    for group in found.groups_from(start).take(ROWS) {
        let page = group[0].page;
        let id = index.items[page].entry.id;
        let mut source = kit::v_flex().gap(theme::XS).min_w_0().flex_1();
        for line in group {
            let excerpt = line.source;
            let link = kit::Link::new(("world-check-line", place), line.words.clone())
                .wrap()
                .on_click(act(cx, move |root, _, index, _, _| {
                    if index.position(id).is_some() {
                        let line = Passage::Excerpt(excerpt, None);
                        root.app.world_page.open_passage(id, Some(line));
                    }
                }));
            source = source.child(if questions {
                let page = &root.app.world_page;
                question_row(page, index, line, place, link, &mut false, cx)
            } else {
                link.into_any_element()
            });
            place += 1;
        }
        let from = kit::h_flex()
            .when(questions, |line| line.pl(theme::XXL))
            .child(secondary("In "))
            .child(note_link(("world-check-in", page), index, page, cx).small())
            .pb(theme::S);
        let summary = index.items[page].summary();
        let beside = preview && !summary.is_empty() && summary != group[0].words;
        let beside = beside.then(|| {
            let words: String = summary.chars().take(200).collect();
            div().flex_1().min_w_0().child(secondary(words))
        });
        let row = kit::flex_row()
            .items_start()
            .gap(theme::L)
            .child(source.child(from))
            .children(beside);
        notes.push(row.into_any_element());
    }
    notes
}

fn checks(
    root: &mut SplatRoot,
    campaign: &Campaign,
    index: &ContentIndex,
    view: View,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let footer = page_acts(root, None, cx);
    let Some(checks) = root.app.world_page.checks().cloned() else {
        return pane("world-checks", footer, div());
    };
    let page = &root.app.world_page;
    if view == View::Answer
        && let Some(draft) = page.answer()
    {
        let focus = std::mem::take(&mut root.pages.world.focus_answer);
        let column = kit::v_flex()
            .gap(theme::XS)
            .max_w(theme::READER_MEASURE)
            .child(title("Answer"))
            .child(secondary(draft.tick.note_name.clone()))
            .child(kit::body_text(draft.tick.question.clone()))
            .child(answer_editor(draft, page.answering_from_note(), focus, cx));
        return pane("world-answer", footer, column);
    }
    if matches!(view, View::Questions | View::Answer) {
        let column = questions(root, index, &checks, cx);
        return pane("world-questions", footer, column);
    }
    let column = problems(root, campaign, index, &checks, cx);
    pane("world-problems", footer, column)
}

fn title(words: impl Into<SharedString>) -> gpui::Div {
    kit::text(theme::Type::Display, theme::colors().text, words)
}

fn questions(
    root: &mut SplatRoot,
    index: &ContentIndex,
    checks: &Checks,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let resolved = root.app.world_page.at.resolved;
    let query = root.app.world_page.at.question_search.clone();
    let searching = !query.trim().is_empty();
    let all = if resolved {
        &checks.resolved
    } else {
        &checks.questions
    };
    let kept = root.pages.world.questions.take().filter(|kept| {
        kept.generation == index.generation() && kept.resolved == resolved && kept.query == query
    });
    let kept = searching.then(|| {
        kept.unwrap_or_else(|| QuestionMatches {
            generation: index.generation(),
            resolved,
            found: all.matching(index, &query),
            query: query.clone(),
        })
    });
    let found = kept.as_ref().map_or(all, |kept| &kept.found);
    let open_page = |page: &mut WorldPage| page.at.question_page = (0, 0);
    let status = kit::Segmented::new(
        "world-question-status",
        [
            format!("Open {}", checks.questions.len()),
            format!("Resolved {}", checks.resolved.len()),
        ],
        usize::from(resolved),
    )
    .on_select(kit::on_edit(cx, move |root, at: &usize| {
        root.app.world_page.at.resolved = *at == 1;
        open_page(&mut root.app.world_page);
    }));
    let filter = kit::TextField::search_for(
        "world-question-filter",
        query,
        "Filter questions",
        "Find a question or its source…",
        cx,
        move |root: &mut SplatRoot, words| {
            words.clone_into(&mut root.app.world_page.at.question_search);
            open_page(&mut root.app.world_page);
        },
    );
    let preview = root.pages.world.preview_questions;
    let mut column = kit::v_flex()
        .gap(theme::XS)
        .max_w(if preview {
            theme::READER_MEASURE * 2. + theme::L
        } else {
            theme::READER_MEASURE
        })
        .child(title("Questions"))
        .child(status)
        .child(div().max_w(theme::READER_MEASURE).child(filter))
        .child(kit::gap(theme::S));
    let page = &root.app.world_page;
    let count = page.answer_count();
    if count > 0 && (resolved || searching) {
        let label = format!("All unfinished answers ({count})");
        let all =
            kit::Button::quiet("world-all-drafts", label).on_click(kit::clicked(cx, move |root| {
                let page = &mut root.app.world_page;
                page.at.resolved = false;
                page.at.question_search.clear();
                open_page(page);
            }));
        column = column.child(kit::button::line([all]));
    } else if let Some(draft) = page.answer() {
        let pager = page.answer_neighbours().map(|(previous, next)| {
            kit::Pager::new("world-answer-drafts", previous, next)
                .name("Unfinished answers")
                .count(format!("{count} unfinished answers"))
                .on_turn(kit::on_edit(cx, |root, id| {
                    root.app.world_page.select_answer(*id);
                }))
        });
        let resume = kit::Button::quiet("world-answer-resume", "Resume answer")
            .on_click(resume_answer(draft.id, cx));
        let owner = &draft.tick.note_name;
        column = column
            .children(pager)
            .child(secondary(format!("Unfinished answer · {owner}")))
            .child(kit::body_text(draft.tick.question.clone()))
            .child(kit::button::line([resume]))
            .child(kit::rule().mb(theme::S));
    }
    if found.is_empty() {
        column = column.child(secondary(match (searching, resolved) {
            (true, _) => "No questions match.",
            (_, true) => "No resolved questions.",
            (_, false) => "No open questions.",
        }));
    }
    let (cursor, offset) = page.at.question_page;
    let (previous, current, next) = found.page_starts(cursor, ROWS);
    if previous.is_some() || next.is_some() {
        let total = found.groups().len();
        let start = match (previous, next) {
            (None, _) => 0,
            (_, None) => total - found.groups_from(current).take(ROWS).count(),
            _ => offset,
        };
        column = column.child(counted(
            ("world-questions", None),
            previous,
            next,
            (start, total),
            cx,
            |page, at| page.at.question_page = at,
        ));
    }
    column = column.children(found_lines(
        root,
        index,
        found,
        current,
        (true, preview),
        cx,
    ));
    root.pages.world.questions = kept;
    column
}

/// A pager that counts the notes. The place it turns to is a key and the number of its note.
fn counted<K: Clone + 'static>(
    (id, name): (&'static str, Option<&'static str>),
    previous: Option<K>,
    next: Option<K>,
    (start, total): (usize, usize),
    cx: &Context<SplatRoot>,
    turn: impl Fn(&mut WorldPage, (K, usize)) + 'static,
) -> gpui::Div {
    let end = (start + ROWS).min(total);
    let previous = previous.map(|at| (at, start.saturating_sub(ROWS)));
    let pager = kit::Pager::new(id, previous, next.map(|at| (at, start + ROWS)))
        .count(format!("Notes {}–{end} of {total}", start + 1));
    let pager = match name {
        Some(name) => pager.name(name),
        None => pager,
    };
    pager.on_turn(kit::on_edit(cx, move |root, at: &(K, usize)| {
        turn(&mut root.app.world_page, at.clone());
    }))
}

/// A section of things to check, with its pager.
fn section<K: Clone + 'static>(
    column: gpui::Div,
    (title, help): (&'static str, &'static str),
    (previous, next): (Option<K>, Option<K>),
    cx: &Context<SplatRoot>,
    turn: impl Fn(&mut ProblemPages, K) + 'static,
) -> gpui::Div {
    let pager = (previous.is_some() || next.is_some()).then(|| {
        kit::Pager::new(title, previous, next)
            .name(title)
            .on_turn(kit::on_edit(cx, move |root, at: &K| {
                turn(&mut root.app.world_page.problem_pages, at.clone());
            }))
    });
    column
        .child(kit::heading(kit::Heading::Section(title), false))
        .child(secondary(help))
        .children(pager)
}

/// The keys of the pages before and after the one that starts between `before` and `after`.
fn turns<'a, K: Clone + 'a>(
    before: impl Iterator<Item = &'a K>,
    mut after: impl Iterator<Item = &'a K>,
) -> (Option<K>, Option<K>) {
    (before.take(ROWS).last().cloned(), after.nth(ROWS).cloned())
}

fn problems(
    root: &SplatRoot,
    campaign: &Campaign,
    index: &ContentIndex,
    checks: &Checks,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let mut column = kit::v_flex()
        .gap(theme::XS)
        .max_w(theme::READER_MEASURE)
        .child(title(crate::world::page::PROBLEMS_TITLE))
        .child(secondary(crate::world::page::PROBLEMS_INTRO));
    let cursors = &root.app.world_page.problem_pages;
    let links = |cx: &mut Context<SplatRoot>, pages: &[usize]| {
        let links = pages
            .iter()
            .map(|&page| note_link(("world-check-page", page), index, page, cx));
        kit::wrapping_row().gap_x(theme::S).children(links)
    };
    if !checks.loose_dates.is_empty() {
        let (previous, current, next) = checks.loose_dates.page_starts(cursors.dates, ROWS);
        let words = (
            "Dates outside events",
            "A date in words belongs on an event’s note. An event has a date that Splat can put in order.",
        );
        column = section(column, words, (previous, next), cx, |pages, at| {
            pages.dates = at;
        });
        let dates = &checks.loose_dates;
        column = column.children(found_lines(root, index, dates, current, (false, false), cx));
    }
    let wanted = checks.requests();
    if let Some((first, _)) = wanted.iter().next() {
        let kept = cursors.requests.as_ref();
        let kept = kept.filter(|(at, _)| wanted.get_next(at).is_some());
        let (current, offset) = kept.map_or((first, 0), |(at, offset)| (at, *offset));
        let from = || wanted.range(current.clone()..);
        let before = wanted.range(..current.clone()).rev().map(|(key, _)| key);
        let (previous, next) = turns(before, from().map(|(key, _)| key));
        let start = match (&previous, &next) {
            (None, _) => 0,
            (_, None) => wanted.len() - from().take(ROWS).count(),
            _ => offset,
        };
        let title = "Notes to write";
        column = column
            .child(kit::heading(kit::Heading::Section(title), false))
            .child(secondary(
                "These links have no note. The most requested note comes first.",
            ));
        if previous.is_some() || next.is_some() {
            column = column.child(counted(
                (title, Some(title)),
                previous,
                next,
                (start, wanted.len()),
                cx,
                |page, at: (Requested, usize)| page.problem_pages.requests = Some(at),
            ));
        }
        for (row, ((lines, name), sources)) in from().take(ROWS).enumerate() {
            column = column.children(request(
                root,
                (campaign.id, index, checks),
                (row, name, lines.0, sources),
                cx,
            ));
        }
    }
    for (at, (title, help, found)) in [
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
    ]
    .into_iter()
    .enumerate()
    .filter(|(_, (.., found))| !found.is_empty())
    {
        let cursor = cursors.notes[at];
        let current = found.range(cursor..).next().map_or(0, |_| cursor);
        let around = turns(found.range(..current).rev(), found.range(current..));
        column = section(column, (title, help), around, cx, move |pages, to| {
            pages.notes[at] = to;
        });
        let pages: Vec<_> = found.range(current..).take(ROWS).copied().collect();
        column = column.child(links(cx, &pages));
    }
    for (at, (title, help, found)) in [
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
    .filter(|(_, (.., found))| !found.is_empty())
    {
        let cursor = &cursors.phrases[at];
        let current = found.get_next(cursor).map(|_| cursor.clone());
        let current = current.unwrap_or_default();
        let before = found.range(..current.clone()).rev().map(|(key, _)| key);
        let after = found.range(current.clone()..).map(|(key, _)| key);
        let around = turns(before, after);
        column = section(column, (title, help), around, cx, move |pages, to| {
            pages.phrases[at] = to;
        });
        for (said, on) in found.range(current..).take(ROWS) {
            let words = kit::text(theme::Type::Small, theme::colors().text, said.clone());
            let row = kit::wrapping_row().gap_x(theme::S).child(words);
            column = column.child(row.child(links(cx, on)));
        }
    }
    column
}

/// A link that has no note: its name, one line that uses it, and what the DM can do.
fn request(
    root: &SplatRoot,
    (campaign, index, checks): (Uuid, &ContentIndex, &Checks),
    (row, name, lines, sources): (usize, &str, usize, &[usize]),
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let chosen = root.pages.world.request_source.as_ref();
    let chosen =
        chosen.filter(|(id, key, at)| *id == campaign && key == name && *at < sources.len());
    let source_at = chosen.map_or(0, |(_, _, at)| *at);
    let Some(&page) = sources.get(source_at) else {
        return Vec::new();
    };
    let source = crate::lookup::NoteFile::of(&index.items[page].entry);
    let (new, id) = (name.to_owned(), source.id());
    let new = kit::Button::quiet(("world-write-missing", row), "New note…")
        .name(format!("New note for {name}"))
        .on_click(act(cx, move |root, _, index, _, _| {
            let place = SuggestedPlace::of(index, id);
            root.app.world_page.begin_named(&new, place);
        }));
    let head = kit::wrapping_row()
        .gap_x(theme::S)
        .child(kit::body_text(name.to_owned()))
        .child(new)
        .child(secondary(crate::design::count(lines, "line", "lines")));
    let mut shown = vec![head.into_any_element()];
    let example = checks.example(page, name);
    if let Some(line) = example.and_then(|at| index.items[page].lines.get(at)) {
        shown.push(secondary(line.words()).into_any_element());
    }
    let path = source.path().to_owned();
    let request = super::LinkRequest {
        campaign,
        source,
        name: name.to_owned(),
    };
    let repair = kit::Link::new(("world-fix-link", row), format!("Repair in {path}"))
        .wrap()
        .name(format!("Repair {name} in {path}"))
        .on_click(act(cx, move |root, campaign, index, _, cx| {
            repair_link(root, campaign, index, &request, cx);
        }));
    shown.push(repair.into_any_element());
    if sources.len() > 1 {
        let next = (source_at + 1 < sources.len()).then_some(source_at + 1);
        let name = name.to_owned();
        let pager = kit::Pager::new(("world-link-sources", row), source_at.checked_sub(1), next)
            .name(format!("Sources for {name}"))
            .count(format!("{} of {}", source_at + 1, sources.len()))
            .on_turn(kit::on_edit(cx, move |root, &at| {
                root.pages.world.request_source = Some((campaign, name.clone(), at));
            }));
        shown.push(pager.into_any_element());
    }
    shown
}

/// Opens the note with the broken link, and asks its editor to change that link.
fn repair_link(
    root: &mut SplatRoot,
    campaign: &Campaign,
    index: &ContentIndex,
    request: &super::LinkRequest,
    cx: &mut Context<SplatRoot>,
) {
    let source = &request.source;
    let page = index.position(source.id());
    let Some(page) = page.filter(|&page| index.items[page].entry.path == source.path()) else {
        return;
    };
    if index.items[page].note_role() == Some(crate::world::Role::Session) {
        let notes = root.app.sessions.gv_notes().iter();
        let path = |path| crate::world::indexed_path(&campaign.path, path);
        let mut notes = notes.filter(|note| path(&note.path) == source.path());
        let Some(id) = notes.next().map(|note| note.id) else {
            return;
        };
        root.app.sessions.open(id);
        root.show_page(crate::Page::Sessions, cx);
    } else {
        root.app.world_page.press_open(index, page, None);
    }
    root.pages.world.link_request = Some(request.clone());
}

/// The name of a file, its folder, and `links` to open it.
fn file_head(path: &str, links: impl IntoIterator<Item = AnyElement>) -> gpui::Div {
    let (folder, file) = path.rsplit_once('/').unwrap_or(("", path));
    let folder = (!folder.is_empty()).then(|| secondary(format!("{folder}/")));
    kit::v_flex()
        .gap(theme::S)
        .child(title(file.to_owned()))
        .child(
            kit::wrapping_row()
                .gap(theme::S)
                .children(folder)
                .children(links),
        )
}

fn unread(root: &mut SplatRoot, campaign: &Campaign, cx: &mut Context<SplatRoot>) -> AnyElement {
    let footer = page_acts(root, None, cx);
    let Some(unread) = root.app.world_page.unread() else {
        return div().into_any_element();
    };
    let fault = &unread.fault;
    let show = kit::OpenFile::Show(campaign.path.join(&*fault.path)).link("world-unread-show");
    let button = |id: &'static str, label| kit::Button::secondary(id, label).density(Density::Read);
    let words = format!(
        "{} {}",
        fault.pane_headline(),
        fault.recovery_with_try_again()
    );
    let message = kit::Message::new(kit::Tone::Error, words)
        .action(
            button("world-unread-again", "Try again").on_click(kit::clicked(cx, |root| {
                root.app.world_page.unread_again();
            })),
        )
        .action(
            button("world-unread-close", "Close note").on_click(kit::clicked(cx, |root| {
                root.app.world_page.close_unread();
            })),
        );
    let details = kit::QuietSection::new("world-unread-details", "Technical details")
        .child(secondary(fault.system.clone()));
    let column = file_head(&fault.path, [show.into_any_element()])
        .child(div().max_w(theme::READER_MEASURE + px(40.0)).child(message))
        .child(details);
    pane("world-unread", footer, column)
}

fn repair(
    root: &mut SplatRoot,
    campaign: &Campaign,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let footer = page_acts(root, None, cx);
    let Some(repair) = root.app.world_page.open_repair() else {
        return div().into_any_element();
    };
    let path = campaign.path.join(&repair.path);
    let close = kit::Button::quiet("world-repair-close", "Close note")
        .on_click(kit::clicked(cx, |root| root.app.world_page.close_repair()));
    let head = file_head(
        &repair.path,
        [
            kit::OpenFile::Edit(path.clone())
                .link("world-repair-edit")
                .into_any_element(),
            kit::OpenFile::Show(path)
                .link("world-repair-show")
                .into_any_element(),
            close.into_any_element(),
        ],
    );
    let text = SharedString::from(repair.draft.as_str().to_owned());
    let key = format!("world-repair-{}-{}", campaign.id, repair.path);
    if let Some(disk) = repair.disk.clone() {
        let message = conflict_message(
            "This note changed on disk. Your draft is safe until you choose.",
            "world",
            text.clone(),
            true,
            None,
            cx,
            |root, campaign, overwrite| {
                if overwrite {
                    root.app.world_page.save_repair(campaign);
                } else {
                    root.app.world_page.reload_repair();
                }
            },
        );
        let compare = SharedString::from(format!("{key}-compare"));
        let compare = kit::DraftComparison::new(compare, text, disk).source();
        let height = window.viewport_size().height * 0.52;
        let column = head.child(message).child(div().h(height).child(compare));
        return pane("world-repair", footer, column);
    }
    let (problem, line) = crate::world::repair::refusal(campaign, &repair.path, &repair.draft);
    let (dirty, failed) = (repair.dirty(), repair.failed.clone());
    let kept = root.pages.world.repair_editor.as_ref();
    let handle = match kept.filter(|(kept, _)| *kept == key) {
        Some((_, handle)) => handle.clone(),
        None => {
            let handle = kit::EditorHandle::new("", window, cx);
            root.pages.world.repair_editor = Some((key.clone(), handle.clone()));
            handle
        }
    };
    let editor = kit::TextEditor::new(SharedString::from(format!("{key}-text")), text)
        .name("Repair text")
        .handle(&handle)
        .mono()
        .fill()
        .on_change(on_words(cx, |root, words| {
            root.app.world_page.edit_repair(words);
        }));
    // The bar says why a changed draft cannot be saved. The fault of the file itself shows here.
    let why = failed
        .clone()
        .or_else(|| problem.clone().filter(|_| !dirty));
    let save = Save {
        changed: dirty,
        wrong: problem.map(Into::into),
        failed: failed.is_some(),
        ..Save::default()
    };
    let bar = kit::SaveBar::new("world-repair", "Save repaired note", &save)
        .key(root.pages.save.on_page())
        .on_save(act(cx, |root, campaign, _, _, _| {
            root.app.world_page.save_repair(campaign);
        }))
        .on_discard(kit::clicked(cx, |root| {
            root.app.world_page.reload_repair();
        }));
    let go = line.map(|number| {
        let label = format!("Go to line {number}");
        kit::button::line([kit::Button::quiet("world-repair-line", label).on_click(
            move |_, window, cx| {
                let words = handle.shown_words(cx);
                let lines = words.split_inclusive('\n').take(number.saturating_sub(1));
                handle.set_caret(lines.map(str::len).sum(), cx);
                handle.focus(window, cx);
            },
        )])
    });
    let controls = kit::v_flex()
        .pl(theme::S)
        .gap(theme::S)
        .child(bar)
        .children(why.map(|why| kit::Message::new(kit::Tone::Error, why)))
        .children(go)
        .children(footer);
    let editor = div()
        .flex_1()
        .min_h(px(120.0))
        .ml(theme::S)
        .mr(theme::SCROLL_BAR_WIDTH)
        .child(editor);
    kit::Pane::form("world-repair", &super::detail_scope())
        .fixed()
        .child(
            kit::v_flex()
                .size_full()
                .gap(theme::S)
                .child(kit::scroll::scroll_column("world-repair-heading", head.pl(theme::S)).fit())
                .child(editor)
                .child(kit::scroll::scroll_column("world-repair-actions", controls).fit()),
        )
        .note_column()
        .into_any_element()
}

/// Both versions of a changed file: copy the draft, take the file, or overwrite it. `ask` puts a
/// question before an overwrite that has no Undo.
pub(super) fn conflict_message(
    words: impl Into<SharedString>,
    id: &str,
    draft: impl Into<SharedString>,
    ask: bool,
    first: Option<kit::Button>,
    cx: &mut Context<SplatRoot>,
    choose: impl Fn(&mut SplatRoot, &Campaign, bool) + Clone + 'static,
) -> kit::Message {
    let part = |part: &str| SharedString::from(format!("{id}-conflict-{part}"));
    let button =
        |name: &str, label| kit::Button::secondary(part(name), label).density(Density::Read);
    let press = |overwrite, cx: &mut Context<SplatRoot>| {
        let choose = choose.clone();
        act::<gpui::ClickEvent>(cx, move |root, campaign, _, _, _| {
            choose(root, campaign, overwrite);
        })
    };
    let overwrite = button("overwrite", crate::design::OVERWRITE_DRAFT);
    let mut message = kit::Message::new(kit::Tone::Warning, words).copy_draft(part("copy"), draft);
    if let Some(first) = first {
        message = message.action(first);
    }
    let message =
        message.action(button("reload", crate::design::RELOAD_DRAFT).on_click(press(false, cx)));
    if ask {
        let replace = kit::MenuItem::new("Replace file")
            .destructive()
            .on_click(press(true, cx));
        message.action(
            kit::MenuButton::new(part("confirm"), overwrite)
                .heading("You cannot undo this.")
                .item(kit::MenuItem::new("Cancel").on_click(|_, _, _| {}))
                .item(replace),
        )
    } else {
        message.action(overwrite.on_click(press(true, cx)))
    }
}
