//! The questions of the campaign's notes, and the things to check in them, each in one list.
use super::{SplatRoot, act};
use crate::gui::{icons, kit, theme, theme::TypeFace};
use crate::lookup::ContentIndex;
use crate::persistence::Campaign;
use crate::world::checks::{
    Checks, Found, FoundRows, Pages, ProblemRows, Requested, Shared, SharedKeys, reopening,
};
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

enum Row<'a> {
    Head(&'static str, &'static str),
    Found(&'a FoundRows, usize),
    Request(&'a Requested, usize),
    Notes(Option<&'a str>, &'a Pages, usize),
}

enum Content {
    Found(FoundRows),
    Requests(Rc<ProblemRows>),
    Notes(Pages),
    Shared(SharedKeys, Shared),
}

impl Content {
    fn len(&self) -> usize {
        match self {
            Self::Found(rows) => rows.len(),
            Self::Requests(rows) => rows.request_count(),
            Self::Notes(pages) => pages.len().div_ceil(LINKS),
            Self::Shared(names, _) => names.len(),
        }
    }

    fn row(&self, at: usize) -> Option<Row<'_>> {
        Some(match self {
            Self::Found(rows) => Row::Found(rows, rows.page(at)?),
            Self::Requests(rows) => {
                let (wanted, part) = rows.request(at)?;
                Row::Request(wanted, part)
            }
            Self::Notes(pages) => Row::Notes(None, pages, at * LINKS),
            Self::Shared(names, groups) => {
                let words = names.get(at)?;
                Row::Notes(Some(words), &groups[words], 0)
            }
        })
    }
}

/// Keep section membership in the key. A note can be in two sections.
struct Section {
    start: usize,
    title: &'static str,
    help: &'static str,
    content: Content,
}

struct Rows {
    index: Arc<ContentIndex>,
    sections: Vec<Section>,
    len: usize,
}

impl Rows {
    fn new(index: &Arc<ContentIndex>) -> Self {
        Self {
            index: index.clone(),
            sections: Vec::new(),
            len: 0,
        }
    }

    fn add(&mut self, title: &'static str, help: &'static str, content: Content) {
        let count = content.len();
        if count > 0 {
            let start = self.len + usize::from(!title.is_empty());
            self.len = start + count;
            self.sections.push(Section {
                start,
                title,
                help,
                content,
            });
        }
    }

    fn problems(&mut self, rows: Rc<ProblemRows>) {
        let checks = self.index.world_checks.clone();
        self.add(
            "Dates outside events",
            "A date in words belongs on an event’s note. An event has a date that Splat can put in order.",
            Content::Found(checks.loose_dates.rows()),
        );
        self.add(
            "Notes to write",
            "These links have no note. The most requested note comes first.",
            Content::Requests(rows.clone()),
        );
        self.add(
            "No summary",
            "Start each of these with one paragraph that says what the subject is. Lists and Lookup show it.",
            Content::Notes(rows.no_summary.clone()),
        );
        self.add(
            "Nothing points here",
            "These notes have no links to or from other notes. They have no place or group.",
            Content::Notes(rows.alone.clone()),
        );
        self.add(
            "One name on two notes",
            "A link to this name can point to more than one note. Give each note a distinct name.",
            Content::Shared(rows.shared_names.clone(), checks.shared_names.clone()),
        );
        self.add(
            "Said twice",
            "The same sentence is on each of these notes. Keep it on the note of its subject.",
            Content::Shared(rows.repeated.clone(), checks.repeated.clone()),
        );
    }

    fn section(&self, at: usize) -> Option<&Section> {
        self.sections
            .iter()
            .find(|s| at < s.start + s.content.len())
    }

    fn reason(&self, top: gpui::ListOffset) -> Option<(&'static str, &'static str)> {
        let section = self.section(top.item_ix)?;
        // The heading row also holds the advice. Its title can already be out of view.
        let past_title = top.offset_in_item >= theme::XL + theme::Type::Section.line_px();
        (top.item_ix >= section.start || past_title).then_some((section.title, section.help))
    }

    fn row(&self, at: usize) -> Option<(&'static str, Row<'_>)> {
        kit::key_list::visit(1);
        let section = self.section(at)?;
        let row = match at.checked_sub(section.start) {
            None => Row::Head(section.title, section.help),
            Some(offset) => section.content.row(offset)?,
        };
        Some((section.title, row))
    }

    fn key(&self, at: usize) -> Option<kit::RowKey> {
        let (section, row) = self.row(at)?;
        let key = match row {
            Row::Head(title, _) => kit::RowKey::of(&title),
            Row::Found(_, page) => kit::RowKey::of(&self.index.items[page].entry.id),
            Row::Request((_, name), 0) => kit::RowKey::of(name),
            Row::Request((_, name), part) => kit::RowKey::of(&(name, part * LINKS)),
            Row::Notes(Some(words), _, _) => kit::RowKey::of(&words),
            Row::Notes(None, on, from) => kit::RowKey::of(&self.index.items[on[from]].entry.id),
        };
        Some(kit::RowKey::of(&(section, key)))
    }

    fn moved(&self, old: &Self, at: usize) -> Option<usize> {
        let (name, row) = old.row(at)?;
        let section = self.sections.iter().find(|s| s.title == name)?;
        let page = |place: usize| {
            let entry = &old.index.items[place].entry;
            match self.index.files_with_id(entry.id) {
                [at] => Some(*at),
                _ => self.index.at_file(entry.id, &entry.path),
            }
        };
        let offset = match (&section.content, row) {
            (_, Row::Head(..)) => return section.start.checked_sub(1),
            (Content::Found(rows), Row::Found(_, on)) => rows.row_of(page(on)?)?,
            (Content::Requests(rows), Row::Request((_, name), part)) => {
                rows.request_row(name, part)?
            }
            (Content::Notes(pages), Row::Notes(None, on, from)) => {
                // On an even split, stay as close as possible to the old row
                // in this section. Always taking the earlier note would move
                // the view up one row after an edit and its reversal.
                let mut groups = std::collections::HashMap::new();
                let mut best = None;
                for n in from..(from + LINKS).min(on.len()) {
                    let Some(i) = page(on[n]).and_then(|p| pages.binary_search(&p).ok()) else {
                        continue;
                    };
                    let row = i / LINKS;
                    let tie = std::cmp::Reverse((row.abs_diff(from / LINKS), n));
                    let kept = groups.entry(row).or_insert((0, tie));
                    kept.0 += 1;
                    best = best.max(Some((*kept, row)));
                }
                best?.1
            }
            (Content::Shared(names, _), Row::Notes(Some(words), ..)) => names
                .binary_search_by(|name| name.as_str().cmp(words))
                .ok()?,
            _ => return None,
        };
        Some(section.start + offset)
    }
}

/// The generation, the open or resolved filter, and the number of requests expanded.
type Key = (u64, Option<(bool, String)>, usize);

/// One order per list. Search words change the view within it.
fn list_name(key: &Key) -> &'static str {
    match key.1 {
        None => "world-checks",
        Some((false, _)) => "world-questions",
        Some((true, _)) => "world-resolved",
    }
}

pub(super) struct List {
    key: Key,
    rows: Rc<Rows>,
    state: ListState,
}

impl List {
    fn new(key: Key, index: &Arc<ContentIndex>, campaign: Uuid, world: &mut super::State) -> Self {
        let mut rows = Rows::new(index);
        match &key.1 {
            None => {
                let (owner, order) = world
                    .problems
                    .get_or_insert_with(|| (campaign, Rc::default()));
                if *owner != campaign {
                    *owner = campaign;
                    *order = Rc::default();
                }
                let whole = |name: &str| world.all_links.contains(&(campaign, name.to_owned()));
                Rc::make_mut(order).follow(&index.world_checks, LINKS, whole);
                rows.problems(order.clone());
            }
            Some((resolved, query)) => {
                let found = index.world_checks.matching(index, *resolved, query);
                rows.add("", "", Content::Found(found));
            }
        }
        Self {
            key,
            state: ListState::new(rows.len, gpui::ListAlignment::Top, px(400.0)),
            rows: Rc::new(rows),
        }
    }
}

fn title(words: impl Into<SharedString>) -> gpui::Div {
    kit::text(theme::Type::Display, theme::colors().text, words)
}

pub(super) fn render(
    root: &mut SplatRoot,
    campaign: &Campaign,
    index: &Arc<ContentIndex>,
    view: View,
    footer: Vec<AnyElement>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let pane = kit::Pane::new("world-checks").messages(footer);
    let page = &root.app.world_page;
    let Some(checks) = page.checks() else {
        return pane.into_any_element();
    };
    let questions = view != View::Problems;
    let asked = questions.then(|| (page.at.resolved, page.at.question_search.clone()));
    let world = &mut root.pages.world;
    let key = (index.generation(), asked, world.all_links.len());
    let name = list_name(&key);
    let place = kit::PlaceKey::new(name, Some(campaign.id)).view(&key.1);
    if let Some(old) = world.checks.take_if(|list| list_name(&list.key) != name) {
        world.checks = world.other_checks.remove(name);
        world.other_checks.insert(list_name(&old.key), old);
    }
    if world.checks.as_ref().is_none_or(|list| list.key != key) {
        let list = List::new(key, index, campaign.id, world);
        let rows = &list.rows;
        if let Some(old) = &world.checks {
            root.pages.lists.regrouped_by(&place, old.rows.len, |at| {
                let key = old.rows.key(at).expect("an old row");
                let to = rows
                    .moved(&old.rows, at)
                    .map(|i| (rows.key(i).expect("a surviving row"), i));
                (key, to)
            });
        }
        world.checks = Some(list);
    }
    let list = world.checks.as_ref().expect("the current list");
    let (rows, state) = (list.rows.clone(), list.state.clone());
    root.pages
        .lists
        .keep(&place, &state, rows.len, |at| rows.key(at));
    let preview = questions && root.pages.world.preview_questions;
    let width = match preview {
        true => theme::READER_MEASURE * 2. + theme::L,
        false => theme::READER_MEASURE,
    };
    let problems = (!questions).then(|| rows.clone());
    let reason = problems
        .as_ref()
        .and_then(|rows| rows.reason(state.logical_scroll_top()));
    let head = match questions {
        true => questions_head(root, index, checks, rows.len == 0, cx),
        false => kit::v_flex()
            .child(title(PROBLEMS_TITLE))
            .child(match reason {
                None => kit::secondary_text(PROBLEMS_INTRO),
                // Keep the list at the same height as the shorter advice replaces the introduction.
                Some((title, help)) => div()
                    .relative()
                    .child(kit::secondary_text(PROBLEMS_INTRO).invisible())
                    .child(
                        kit::secondary_text(format!("{title} · {help}"))
                            .absolute()
                            .inset_0(),
                    ),
            }),
    };
    let column = kit::measured_column(
        "world-check-rows",
        &state,
        cx.processor(move |root, at: usize, _, cx| {
            let Some((campaign, index)) = super::world(root) else {
                return div().into_any_element();
            };
            let shown = rows.row(at).map(|(_, row)| row);
            let below = match shown {
                Some(Row::Found(..)) => theme::XL,
                Some(Row::Notes(Some(_), ..)) => theme::S,
                _ => theme::XS,
            };
            let row = match shown {
                Some(Row::Head(title, help)) => kit::v_flex()
                    .child(kit::heading(theme::Type::Section, title.to_owned(), false))
                    .child(kit::secondary_text(help)),
                Some(Row::Found(found, page)) => {
                    let lines = found.lines(page).collect::<Vec<_>>();
                    let near = |at| match rows.row(at)? {
                        (_, Row::Found(found, page)) => Some(found.lines(page)),
                        _ => None,
                    };
                    let before = at
                        .checked_sub(1)
                        .and_then(near)
                        .and_then(|mut lines| lines.next_back());
                    let after = near(at + 1).and_then(|mut lines| lines.next());
                    found_lines(root, &index, &lines, questions, (before, after), cx)
                }
                Some(Row::Request(wanted, 0)) => {
                    let all = &root.pages.world.all_links;
                    let all = all.contains(&(campaign.id, wanted.1.clone()));
                    request(campaign.id, &index, at, (wanted, all), cx)
                }
                Some(Row::Request(wanted, part)) => {
                    let links = repairs(campaign.id, &index, at, (wanted, part * LINKS), cx);
                    kit::v_flex().children(links)
                }
                Some(Row::Notes(words, on, from)) => {
                    let end = if words.is_some() {
                        on.len()
                    } else {
                        (from + LINKS).min(on.len())
                    };
                    let words = words.map(|words| kit::body_text(format!("“{words}”")));
                    let links = (from..end).enumerate().map(|(n, pos)| {
                        note_link(format!("world-check-page-{at}-{n}"), &index, on[pos], cx)
                    });
                    let links: Vec<_> = links.collect();
                    let links = kit::wrapping_row().gap_x(theme::L).children(links);
                    kit::v_flex().children(words).child(links)
                }
                None => div(),
            };
            let goes_on = matches!(rows.row(at + 1), Some((_, Row::Request(_, part))) if part > 0);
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
                .child(div().flex_1().min_h_0().child(column))
                .children(problems.map(|rows| {
                    kit::on_prepaint(move |_, window, _| {
                        // Measuring a new last page can bring earlier rows into view.
                        if rows.reason(state.logical_scroll_top()) != reason {
                            kit::refresh_next_frame(window);
                        }
                    })
                })),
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
    for (draft, open, help) in page.lost_answers(index) {
        let owner = format!("Unfinished answer · {}", draft.tick.note_name);
        let id = draft.id;
        let help = SharedString::from(help);
        let mut message = kit::Message::new(kit::Tone::Warning, help.clone()).small();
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
    lines: &[&Found],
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
        let link = kit::Link::object(place, line.label().to_owned(), None)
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
                .copied()
                .or(after)
                .or_else(|| lines[..at].last().copied())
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
        let key = wanted.clone();
        let more = kit::Button::quiet(("world-fix-more", row), format!("Show {hidden} more"))
            .name(format!("Show {hidden} more notes with a link to {name}"))
            .on_click(kit::clicked(cx, move |root| {
                let world = &mut root.pages.world;
                world.all_links.insert(link.clone());
                if let Some((owner, rows)) = &mut world.problems
                    && *owner == campaign
                {
                    Rc::make_mut(rows).expand(&key, LINKS);
                }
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

enum AnswerTarget<'a> {
    Question((&'static str, usize), QuestionStop, &'a str),
    Missing(SharedString),
}

fn after_question(next: QuestionStop, window: &gpui::Window, cx: &mut gpui::App) {
    let to = next.map_or_else(|| "world-question-filter".into(), Into::into);
    kit::pane_step::request(to, window, cx);
}

fn answer_editor(
    draft: &AnswerDraft,
    target: AnswerTarget<'_>,
    focus: &mut Option<Uuid>,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let (id, words) = (draft.id, &draft.tick.answer);
    let (question, next, blocked, label) = match target {
        AnswerTarget::Question(at, next, label) => (Some(at), next, None, label),
        AnswerTarget::Missing(help) => (None, None, Some(help), draft.tick.question.as_str()),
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
    let named = |act: &str| format!("{act} answer to {label}");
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
    let resolved = line
        .open_box
        .as_deref()
        .is_some_and(|(_, task)| reopening(&task.words));
    let row = kit::flex_row();
    let action = if resolved { "Reopen" } else { "Resolve" };
    let tick_box = kit::Checkbox::new(("world-tick", at), "", resolved)
        .of_line(line.label().to_owned())
        .name(format!("{action}: {}", line.label()));
    let tick_box = match tick.clone() {
        Some(tick) => Some(tick_box.on_click(cx.listener(move |root, _, window, cx| {
            if root.app.world_page.decide(tick.clone()) {
                after_question(next, window, cx);
            }
            cx.notify();
        }))),
        None if answer.is_some() => {
            Some(tick_box.blocked(Some("Save or discard the answer first.")))
        }
        None => line
            .task_fault(index)
            .map(|why| tick_box.blocked(Some(why))),
    };
    let start = tick
        .filter(|_| !resolved && line.asks)
        .map(|tick| answer_button(tick, at, line.label(), cx).in_line());
    let row = row
        .items_start()
        .child(div().w(theme::XXL).flex_none().children(tick_box))
        // The ring of the words ends before the button.
        .child(div().flex_1().min_w_0().pr(theme::S).child(words))
        .children(start);
    match answer {
        Some(draft) => {
            let editor = answer_editor(
                draft,
                AnswerTarget::Question(question, next, line.label()),
                focus,
                cx,
            );
            let editor = div().pl(theme::XXL).child(editor);
            kit::v_flex().child(row).child(editor).into_any_element()
        }
        None => row.into_any_element(),
    }
}

#[cfg(test)]
pub(super) fn row_count(root: &SplatRoot) -> usize {
    root.pages.world.checks.as_ref().unwrap().state.item_count()
}

#[cfg(test)]
pub(super) fn scroll_to_task(root: &SplatRoot, path: &str) {
    let list = root.pages.world.checks.as_ref().unwrap();
    let (_, Row::Found(rows, _)) = list.rows.row(0).unwrap() else {
        panic!("a task list")
    };
    let page = list.rows.index.at_path(path).unwrap();
    list.state.scroll_to(gpui::ListOffset {
        item_ix: rows.row_of(page).unwrap(),
        offset_in_item: px(7.),
    });
}

#[cfg(test)]
pub(super) fn note_group(
    root: &SplatRoot,
    below: usize,
) -> (&'static str, Vec<String>, gpui::Pixels) {
    let list = root.pages.world.checks.as_ref().unwrap();
    let top = list.state.logical_scroll_top();
    let (section, row) = list.rows.row(top.item_ix + below).unwrap();
    let mut names = Vec::new();
    if let Row::Notes(None, on, from) = row {
        for i in from..(from + LINKS).min(on.len()) {
            names.push(list.rows.index.items[on[i]].entry.name.clone());
        }
    } else if let Row::Found(_, page) = row {
        names.push(list.rows.index.items[page].entry.name.clone());
    }
    (section, names, top.offset_in_item)
}
