//! The questions of the campaign's notes, and the things to check in them, each in one list.
use super::{SplatRoot, act};
use crate::gui::{icons, kit, theme};
use crate::lookup::ContentIndex;
use crate::persistence::Campaign;
use crate::world::checks::{Checks, Findings, Found, Pages, Requested};
use crate::world::page::{
    AnswerDraft, PROBLEMS_INTRO, PROBLEMS_TITLE, TASKS_TITLE, Tick, View, WorldPage,
};
use crate::world::{Passage, SuggestedPlace};
use gpui::{
    AnyElement, Context, IntoElement, ListState, ParentElement, SharedString, Styled, div,
    prelude::*, px,
};
use std::{rc::Rc, sync::Arc};
use uuid::Uuid;

/// The notes in one line of the things to check.
const LINKS: usize = 6;

enum Row {
    Head(&'static str, &'static str),
    /// The lines of one note.
    Found(Arc<Vec<Found>>),
    Request(Requested),
    /// More notes with the link of the request above, from this one.
    Repairs(Requested, usize),
    /// Some notes, and the words that they share.
    Notes(Option<String>, Pages),
}

impl Row {
    fn lines(&self) -> &[Found] {
        match self {
            Self::Found(lines) => lines,
            _ => &[],
        }
    }
}

/// What the list shows: the index, and for questions their state and the search.
type Key = (u64, Option<(bool, String)>);

pub(super) struct List {
    key: Key,
    rows: Rc<Vec<Row>>,
    state: ListState,
}

fn found(rows: &mut Vec<Row>, findings: &Findings) {
    rows.extend(findings.groups().cloned().map(Row::Found));
}

/// `whole`: whether the DM asked for all the notes with a link.
fn problems(checks: &Checks, whole: impl Fn(&str) -> bool) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut section = |title, help, add: &dyn Fn(&mut Vec<Row>)| {
        let start = rows.len();
        rows.push(Row::Head(title, help));
        add(&mut rows);
        if rows.len() == start + 1 {
            rows.pop();
        }
    };
    section(
        "Dates outside events",
        "A date in words belongs on an event’s note. An event has a date that Splat can put in order.",
        &|rows| found(rows, &checks.loose_dates),
    );
    section(
        "Notes to write",
        "These links have no note. The most requested note comes first.",
        &|rows| {
            for (wanted, sources) in checks.requests() {
                rows.push(Row::Request(wanted.clone()));
                if whole(&wanted.1) {
                    let more = (LINKS..sources.len()).step_by(LINKS);
                    rows.extend(more.map(|from| Row::Repairs(wanted.clone(), from)));
                }
            }
        },
    );
    let notes = |rows: &mut Vec<Row>, notes: &crate::world::checks::Notes| {
        let notes: Vec<_> = notes.iter().copied().collect();
        rows.extend(notes.chunks(LINKS).map(|on| Row::Notes(None, on.into())));
    };
    section(
        "No summary",
        "Start each of these with one paragraph that says what the subject is. Lists and Lookup show it.",
        &|rows| notes(rows, &checks.no_summary),
    );
    section(
        "Nothing points here",
        "These notes have no links to or from other notes. They have no place or group.",
        &|rows| notes(rows, &checks.alone),
    );
    let shared = |rows: &mut Vec<Row>, said: &crate::world::checks::Shared| {
        let said = said.iter();
        rows.extend(said.map(|(words, on)| Row::Notes(Some(words.clone()), on.clone())));
    };
    section(
        "One name on two notes",
        "A link to this name can point to more than one note. Give each note a distinct name.",
        &|rows| shared(rows, &checks.shared_names),
    );
    section(
        "Said twice",
        "The same sentence is on each of these notes. Keep it on the note of its subject.",
        &|rows| shared(rows, &checks.repeated),
    );
    rows
}

impl List {
    fn new(key: Key, checks: &Checks, index: &ContentIndex, whole: impl Fn(&str) -> bool) -> Self {
        let mut rows = Vec::new();
        match &key.1 {
            None => rows = problems(checks, whole),
            Some((resolved, query)) => {
                let all = match resolved {
                    true => &checks.resolved,
                    false => &checks.questions,
                };
                if query.trim().is_empty() {
                    found(&mut rows, all);
                } else {
                    found(&mut rows, &all.matching(index, query));
                }
            }
        }
        Self {
            key,
            state: ListState::new(rows.len(), gpui::ListAlignment::Top, px(400.0)),
            rows: Rc::new(rows),
        }
    }
}

fn row_key(row: &Row, index: &ContentIndex) -> kit::RowKey {
    match row {
        Row::Head(title, _) => kit::RowKey::of(title),
        Row::Found(lines) => kit::RowKey::of(&index.items[lines[0].page].entry.id),
        Row::Request((_, name)) => kit::RowKey::of(name),
        Row::Repairs((_, name), from) => kit::RowKey::of(&(name, from)),
        Row::Notes(Some(words), _) => kit::RowKey::of(words),
        Row::Notes(None, on) => kit::RowKey::of(&index.items[on[0]].entry.id),
    }
}

fn title(words: impl Into<SharedString>) -> gpui::Div {
    kit::text(theme::Type::Display, theme::colors().text, words)
}

pub(super) fn render(
    root: &mut SplatRoot,
    campaign: &Campaign,
    index: &ContentIndex,
    view: View,
    footer: Vec<AnyElement>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let pane = kit::Pane::new("world-checks").messages(footer);
    let page = &root.app.world_page;
    let Some(checks) = page.checks().cloned() else {
        return pane.into_any_element();
    };
    let questions = view != View::Problems;
    let asked = questions.then(|| (page.at.resolved, page.at.question_search.clone()));
    let key = (index.generation(), asked);
    let place = kit::PlaceKey::new("world-checks", Some(campaign.id)).view(&key.1);
    let list = root.pages.world.checks.take();
    let changed = list.as_ref().is_none_or(|list| list.key != key);
    let all = &root.pages.world.all_links;
    let whole = |name: &str| all.contains(&(campaign.id, name.to_owned()));
    let list = list
        .filter(|_| !changed)
        .unwrap_or_else(|| List::new(key, &checks, index, whole));
    let (rows, state) = (list.rows.clone(), list.state.clone());
    root.pages.world.checks = Some(list);
    // One note can be in more than one section.
    let mut section = "";
    let order = rows.iter().map(|row| {
        if let Row::Head(title, _) = row {
            section = title;
        }
        kit::RowKey::of(&(section, row_key(row, index)))
    });
    root.pages.lists.measured(&place, &state, changed, order);
    let preview = questions && root.pages.world.preview_questions;
    let width = match preview {
        true => theme::READER_MEASURE * 2. + theme::L,
        false => theme::READER_MEASURE,
    };
    let head = match questions {
        true => questions_head(root, index, &checks, rows.is_empty(), cx),
        false => kit::v_flex()
            .child(title(PROBLEMS_TITLE))
            .child(kit::secondary_text(PROBLEMS_INTRO)),
    };
    let column = kit::measured_column(
        "world-check-rows",
        &state,
        cx.processor(move |root, at: usize, _, cx| {
            let Some((campaign, index)) = super::world(root) else {
                return div().into_any_element();
            };
            let row = match rows.get(at) {
                Some(Row::Head(title, help)) => kit::v_flex()
                    .child(kit::heading(theme::Type::Section, title.to_owned(), false))
                    .child(kit::secondary_text(*help)),
                Some(Row::Found(lines)) => {
                    let before = rows[..at].last().and_then(|row| row.lines().last());
                    let after = rows.get(at + 1).and_then(|row| row.lines().first());
                    found_lines(root, &index, lines, questions, (before, after), cx)
                }
                Some(Row::Request(wanted)) => {
                    let all = &root.pages.world.all_links;
                    let all = all.contains(&(campaign.id, wanted.1.clone()));
                    request(campaign.id, &index, at, (wanted, all), cx)
                }
                Some(Row::Repairs(wanted, from)) => {
                    let links = repairs(campaign.id, &index, at, (wanted, *from), cx);
                    kit::v_flex().children(links)
                }
                Some(Row::Notes(words, on)) => {
                    let words = words.clone();
                    let words = words.map(|words| kit::body_text(format!("“{words}”")));
                    let links = on.iter().enumerate().map(|(n, &page)| {
                        note_link(format!("world-check-page-{at}-{n}"), &index, page, cx)
                    });
                    let links: Vec<_> = links.collect();
                    let links = kit::wrapping_row().gap_x(theme::L).children(links);
                    kit::v_flex().children(words).child(links)
                }
                None => div(),
            };
            let goes_on = matches!(rows.get(at + 1), Some(Row::Repairs(..)));
            let below = match rows.get(at) {
                Some(Row::Found(_)) => theme::XL,
                Some(Row::Notes(Some(_), _)) => theme::S,
                _ => theme::XS,
            };
            let row = row.max_w(width).when(!goes_on, |row| row.pb(below));
            div().w_full().pl(theme::S).child(row).into_any_element()
        }),
    );
    pane.fixed()
        .child(
            kit::v_flex()
                .size_full()
                .gap(theme::S)
                .child(
                    head.pl(theme::S)
                        .gap(theme::XS)
                        .max_w(theme::READER_MEASURE),
                )
                .child(div().flex_1().min_h_0().child(column)),
        )
        .into_any_element()
}

fn questions_head(
    root: &SplatRoot,
    index: &ContentIndex,
    checks: &Checks,
    empty: bool,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let page = &root.app.world_page;
    let resolved = page.at.resolved;
    let query = page.at.question_search.clone();
    let searching = !query.trim().is_empty();
    let states = [
        format!("Open {}", checks.questions.len()),
        format!("Resolved {}", checks.resolved.len()),
    ];
    let state = kit::Segmented::new("world-question-status", states, usize::from(resolved));
    let state = state.on_select(kit::on_edit(cx, |root, at: &usize| {
        root.app.world_page.at.resolved = *at == 1;
    }));
    const SEARCH: &str = "world-question-filter";
    let none = searching.then(|| kit::NoMatches::new(SEARCH, "tasks or questions", &query));
    let filter = kit::TextField::search_for(
        SEARCH,
        query,
        "Filter tasks and questions",
        "Find a task, a question or its note…",
        cx,
        |root: &mut SplatRoot, words| {
            words.clone_into(&mut root.app.world_page.at.question_search);
        },
    );
    let mut column = kit::v_flex()
        .child(title(TASKS_TITLE))
        .child(state)
        .child(filter);
    for (draft, open) in page.lost_answers(index) {
        let owner = format!("Unfinished answer · {}", draft.tick.note_name);
        let id = draft.id;
        let help = SharedString::from(draft.tick.missing_question(!open.is_empty()));
        let message = format!("This answer has no matching question. {help}");
        let mut message = kit::Message::new(kit::Tone::Warning, message).small();
        if !draft.tick.answer.is_empty() {
            let copy = SharedString::from(format!("world-answer-copy-{id}"));
            message = message.copy_draft(copy, draft.tick.answer.clone());
        }
        if !open.is_empty() {
            let button = SharedString::from(format!("world-answer-move-{id}"));
            let button =
                kit::Link::new(button, format!("Move to another question {}", icons::DOWN))
                    .small()
                    .name(format!("Move answer to {}", draft.tick.question));
            let menu = SharedString::from(format!("world-answer-questions-{id}"));
            let choose = Rc::new(kit::on_edit(cx, move |root, tick| {
                root.app.world_page.move_answer(id, tick)
            }));
            let menu = kit::MenuButton::link(menu, button).items_when_open(move || {
                Tick::move_choices(open)
                    .map(|(key, label, tick)| {
                        let choose = Rc::clone(&choose);
                        kit::MenuItem::keyed(key, label)
                            .on_click(move |_, window, cx| choose(&tick, window, cx))
                    })
                    .collect()
            });
            message = message.action(menu);
        }
        column = column
            .child(kit::secondary_text(owner))
            .child(kit::body_text(draft.tick.question.clone()))
            .child(message)
            .child(answer_editor(
                draft,
                AnswerTarget::Missing(help),
                &mut None,
                cx,
            ))
            .child(kit::rule());
    }
    let words = match resolved {
        true => "No resolved tasks or questions.",
        false => "No open tasks or questions.",
    };
    let words = none.is_none().then(|| kit::secondary_text(words));
    column.when(empty, |column| column.children(words).children(none))
}

fn note_link(
    id: impl Into<SharedString>,
    index: &ContentIndex,
    page: usize,
    cx: &mut Context<SplatRoot>,
) -> kit::Link {
    let note = index.items[page].entry.id;
    kit::Link::object(id.into(), index.shown_name(page), None)
        .wrap()
        .on_click(act(cx, move |root, _, index, _, _| {
            if let Some(page) = index.position(note) {
                root.app.world_page.press_open(index, page, None);
            }
        }))
}

/// The name of a note with its summary, and the found lines of the note under it.
fn found_lines(
    root: &mut SplatRoot,
    index: &ContentIndex,
    lines: &[Found],
    questions: bool,
    (before, after): (Option<&Found>, Option<&Found>),
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let page = lines[0].page;
    let id = index.items[page].entry.id;
    let summary = index.items[page].summary();
    let summary = (!summary.is_empty() && summary != lines[0].words).then(|| {
        let words: String = summary.chars().take(200).collect();
        kit::secondary_text(words).truncate().flex_1().min_w_0()
    });
    let name = note_link(format!("world-check-in-{page}"), index, page, cx);
    let head = kit::flex_row()
        .items_baseline()
        .gap(theme::S)
        .child(name.strong())
        .children(summary);
    let mut source = kit::v_flex().gap(theme::XS).max_w(theme::READER_MEASURE);
    let slot = |line: &Found| (line.page << 32) | line.source.number;
    for (at, line) in lines.iter().enumerate() {
        let excerpt = line.source;
        let place = ("world-check-line", slot(line));
        let link = kit::Link::object(place, line.words.clone(), None)
            .wrap()
            .on_click(act(cx, move |root, _, index, _, _| {
                if index.position(id).is_some() {
                    let line = Passage::Excerpt(excerpt, None);
                    root.app.world_page.open_passage(id, Some(line));
                }
            }));
        source = source.child(if questions {
            let focus = &mut root.pages.world.focus_answer;
            let next = lines
                .get(at + 1)
                .or(after)
                .or_else(|| lines[..at].last())
                .or(before);
            let next = next.map(|line| ("world-check-line", slot(line)));
            question_row(
                &root.app.world_page,
                index,
                line,
                (place, next),
                link,
                focus,
                cx,
            )
        } else {
            link.into_any_element()
        });
    }
    kit::v_flex().gap(theme::XS).child(head).child(source)
}

/// A link that has no note: its name, one line that uses it, and what the DM can do.
fn request(
    campaign: Uuid,
    index: &ContentIndex,
    row: usize,
    (wanted, all): (&Requested, bool),
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let checks = &index.world_checks;
    let (std::cmp::Reverse(lines), name) = wanted;
    let Some(sources) = checks.requests().get(wanted) else {
        return div();
    };
    let Some(&first) = sources.front() else {
        return div();
    };
    let (new, id) = (name.to_owned(), index.items[first].entry.id);
    let new = kit::Button::quiet(("world-write-missing", row), "New note…")
        .name(format!("New note for {name}"))
        .on_click(act(cx, move |root, _, index, _, _| {
            let place = SuggestedPlace::of(index, id);
            root.app.world_page.begin_form("note", &new, place);
        }));
    let head = kit::wrapping_row()
        .gap_x(theme::S)
        .child(kit::body_text(name.to_owned()))
        .child(new)
        .child(kit::secondary_text(crate::design::count(
            *lines, "line", "lines",
        )));
    let example = checks.example(first, name);
    let from = crate::lookup::NoteFile::of(&index.items[first].entry);
    let example = example.and_then(|at| index.items[first].lines.get(at));
    let repairs = repairs(campaign, index, row, (wanted, 0), cx);
    let hidden = sources.len().saturating_sub(LINKS);
    let more = (hidden > 0 && !all).then(|| {
        let link = (campaign, name.to_owned());
        let more = kit::Button::quiet(("world-fix-more", row), format!("Show {hidden} more"))
            .name(format!("Show {hidden} more notes with a link to {name}"))
            .on_click(kit::clicked(cx, move |root| {
                root.pages.world.all_links.insert(link.clone());
                root.pages.world.checks = None;
            }));
        kit::button::line([more])
    });
    kit::v_flex()
        .child(head)
        .children(example.map(|line| kit::secondary_text(line.words_in(index, &from))))
        .children(repairs)
        .children(more)
}

/// The next notes with a missing link, each with its repair.
fn repairs(
    campaign: Uuid,
    index: &ContentIndex,
    row: usize,
    (wanted, from): (&Requested, usize),
    cx: &mut Context<SplatRoot>,
) -> Vec<kit::Link> {
    let Some(sources) = index.world_checks.requests().get(wanted) else {
        return Vec::new();
    };
    let pages = (from..sources.len()).take(LINKS).map(|at| sources[at]);
    let links = pages.enumerate().map(|(at, page)| {
        let source = crate::lookup::NoteFile::of(&index.items[page].entry);
        let path = source.path().to_owned();
        let name = wanted.1.clone();
        let link = super::LinkRequest {
            campaign,
            source,
            name,
        };
        kit::Link::new(
            format!("world-fix-link-{row}-{at}"),
            format!("Repair in {path}"),
        )
        .wrap()
        .name(format!("Repair {} in {path}", link.name))
        .on_click(act(cx, move |root, campaign, index, _, cx| {
            repair_link(root, campaign, index, &link, cx);
        }))
    });
    links.collect()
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
    let Some(page) = index.at_file(source.id(), source.path()) else {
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

pub(super) fn answer_button(
    tick: Tick,
    at: usize,
    question: &str,
    cx: &mut Context<SplatRoot>,
) -> kit::Button {
    kit::Button::quiet(("world-answer", at), "Answer…")
        .name(format!("Answer {question}"))
        .on_click(kit::clicked(cx, move |root| {
            root.pages.world.focus_answer = root.app.world_page.start_answer(tick.clone());
        }))
}

type QuestionStop = Option<(&'static str, usize)>;

enum AnswerTarget {
    Question((&'static str, usize), QuestionStop),
    Missing(SharedString),
}

fn after_question(next: QuestionStop, window: &gpui::Window, cx: &mut gpui::App) {
    let to = next.map_or_else(|| "world-question-filter".into(), Into::into);
    kit::pane_step::request(to, window, cx);
}

fn answer_editor(
    draft: &AnswerDraft,
    target: AnswerTarget,
    focus: &mut Option<Uuid>,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let (id, words) = (draft.id, &draft.tick.answer);
    let (question, next, blocked) = match target {
        AnswerTarget::Question(at, next) => (Some(at), next, None),
        AnswerTarget::Missing(help) => (None, None, Some(help)),
    };
    let focus = focus.take_if(|answer| *answer == id).is_some();
    let save =
        move |root: &mut SplatRoot, window: &mut gpui::Window, cx: &mut Context<SplatRoot>| {
            if question.is_some() && root.app.world_page.save_answer(id) {
                after_question(next, window, cx);
            }
            cx.notify();
        };
    let discard =
        move |root: &mut SplatRoot, window: &mut gpui::Window, cx: &mut Context<SplatRoot>| {
            root.app.world_page.discard_answer(id);
            after_question(question.map(|(_, at)| ("world-answer", at)), window, cx);
            cx.notify();
        };
    let empty = words.is_empty();
    let part = move |part: &str| SharedString::from(format!("world-answer-{part}-{id}"));
    let named = |act: &str| format!("{act} answer to {}", draft.tick.question);
    let field = kit::TextField::new(part("words"), words.clone())
        .name(named("Your"))
        .placeholder("What did you decide?")
        .focus(focus)
        .on_change(kit::on_edit(cx, move |root, words: &str| {
            root.app.world_page.edit_answer(id, words);
        }))
        .on_enter(kit::on_window_act(cx, save));
    let leave = kit::on_window_act(cx, move |root, window, cx| {
        if empty {
            discard(root, window, cx);
        } else {
            if kit::field::typing(window) {
                let action = if question.is_some() { "save" } else { "copy" };
                kit::pane_step::request(part(action).into(), window, cx);
            } else {
                after_question(question, window, cx);
            }
            cx.notify();
        }
    });
    let cancel = if empty { "Cancel" } else { "Discard" };
    let cancel = kit::Button::quiet(part("cancel"), cancel)
        .name(named(cancel))
        .on_click(cx.listener(move |root, _, window, cx| discard(root, window, cx)));
    let button = kit::Button::secondary(part("save"), "Save answer")
        .name(named("Save"))
        .blocked(blocked.or_else(|| {
            words
                .trim()
                .is_empty()
                .then(|| "Type an answer first.".into())
        }))
        .on_click(cx.listener(move |root, _, window, cx| save(root, window, cx)));
    kit::pane_step::form(Default::default(), leave)
        .gap(theme::XS)
        .on_action(
            cx.listener(move |root, _: &crate::gui::Save, window, cx| save(root, window, cx)),
        )
        .child(field)
        .child(kit::button::line([cancel, button]))
        .relative()
        .children(focus.then(|| kit::reveal::reveal(kit::reveal::Align::Least)))
}

pub(super) fn question_row(
    page: &WorldPage,
    index: &ContentIndex,
    line: &Found,
    (question @ (_, at), next): ((&'static str, usize), QuestionStop),
    words: impl IntoElement,
    focus: &mut Option<Uuid>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let tick = page.question(index, line);
    let answer = page.answer_for(index, line);
    let resolved = tick.as_ref().is_some_and(Tick::reopening);
    let row = kit::flex_row();
    let action = if resolved { "Reopen" } else { "Resolve" };
    let tick_box = kit::Checkbox::new(("world-tick", at), "", resolved)
        .of_line(line.words.clone())
        .name(format!("{action}: {}", line.words));
    // The box stays beside an answer that is open, and waits for it.
    let waits = answer
        .is_some()
        .then_some("Save or discard the answer first.");
    let tick_box = match tick.clone() {
        Some(tick) => Some(tick_box.on_click(cx.listener(move |root, _, window, cx| {
            if root.app.world_page.decide(tick.clone()) {
                after_question(next, window, cx);
            }
            cx.notify();
        }))),
        None => waits.map(|waits| tick_box.blocked(Some(waits))),
    };
    let start = tick
        .filter(|_| !resolved && line.asks)
        .map(|tick| answer_button(tick, at, &line.words, cx).in_line());
    let row = row
        .items_start()
        .child(div().w(theme::XXL).flex_none().children(tick_box))
        // The ring of the words ends before the button.
        .child(div().flex_1().min_w_0().pr(theme::S).child(words))
        .children(start);
    match answer {
        Some(draft) => {
            let editor = answer_editor(draft, AnswerTarget::Question(question, next), focus, cx);
            let editor = div().pl(theme::XXL).child(editor);
            kit::v_flex().child(row).child(editor).into_any_element()
        }
        None => row.into_any_element(),
    }
}
