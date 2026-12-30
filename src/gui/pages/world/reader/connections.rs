//! What the rest of the campaign says about a note: its connections, under it or beside it.
use super::{Host, Item, SplatRoot, go, go_excerpt, on_note, relationships};
use crate::gui::{icons, kit, theme};
use crate::lookup::ContentIndex;
use crate::world::page::{View, WorldPage};
use crate::world::related::{FromGroup, PageFacts, RelatedFacts, related_facts};
use crate::world::{edit, reader::accepts_members};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Pixels, Styled, div, prelude::*, px};
use std::sync::Arc;
use uuid::Uuid;

/// The rows of a list that show before the DM asks for more, and the lines of one source.
const SHOWN: usize = 24;
const EXCERPTS: usize = 3;

/// The connections of the shown note, until a note changes.
pub(super) struct Connections {
    id: Uuid,
    generation: u64,
    table: bool,
    facts: Arc<RelatedFacts>,
    lines: usize,
}

impl Connections {
    fn new(item: &Item, index: &ContentIndex) -> Self {
        let facts = related_facts(item, index);
        let members = facts.members.iter().map(|(_, pages)| pages.len());
        let from = facts.from.iter().map(|group| group.pages.len());
        let also = facts.also.iter().map(Vec::len);
        let row = crate::world::lines::Kind::Row;
        Self {
            id: item.entry.id,
            generation: index.generation(),
            table: item.lines.iter().any(|line| line.kind == row),
            lines: facts.recent.len()
                + facts.linked.len()
                + facts.relationships.len()
                + facts.here.len()
                + facts.residents.len()
                + facts.history.len()
                + members.chain(from).chain(also).sum::<usize>(),
            facts: Arc::new(facts),
        }
    }
}

fn view<'a>(
    root: &'a mut SplatRoot,
    host: Host,
    item: &Item,
    index: &ContentIndex,
) -> &'a Connections {
    let jump = host.jump(root);
    let id = item.entry.id;
    let kept = &mut jump.connections;
    kept.take_if(|kept| kept.id != id || kept.generation != index.generation());
    kept.get_or_insert_with(|| Connections::new(item, index))
}

pub(super) fn note_questions(
    page: &WorldPage,
    index: &ContentIndex,
    at: usize,
    focus: &mut Option<Uuid>,
    cx: &mut Context<SplatRoot>,
) -> Option<kit::Section> {
    // A task has its box in the note. A paragraph under `Open questions` takes no answer here.
    let questions = page.checks()?.questions.on(at).iter();
    let questions: Vec<_> = questions
        .filter(|line| line.open_box.is_some() && line.asks)
        .collect();
    if questions.is_empty() {
        return None;
    }
    let id = index.items[at].entry.id;
    let key = ("world-note-questions", id.as_u128() as u64);
    let title = format!("Answer questions ({})", questions.len());
    let mut section = kit::QuietSection::new(key, title);
    for (row, question) in questions.iter().take(8).enumerate() {
        let place = ("world-note-question", row);
        let words = kit::Link::object(place, question.label().to_owned(), None)
            .wrap()
            .on_click(on_note(
                cx,
                Host::World,
                id,
                go_excerpt(id, question.source),
            ));
        let next = kit::pane_step::neighbor(row, questions.len().min(8) - 1)
            .map(|at| ("world-note-question", at));
        let row = super::super::checks::question_row(
            page,
            index,
            question,
            (place, next),
            words,
            focus,
            cx,
        );
        section = section.child(row);
    }
    if questions.len() > 8 {
        let all =
            kit::Button::quiet("world-see-questions", "All questions")
                .on_click(kit::clicked(cx, |root| {
                    root.app.world_page.open_view(View::Questions)
                }));
        section = section.child(kit::button::line([all]));
    }
    let mut answers = questions.iter().map(|row| page.answer_for(index, row));
    let writing = answers.any(|answer| answer.is_some());
    Some(section.open(writing))
}

fn has_threads(root: &mut SplatRoot, item: &Item, index: &ContentIndex) -> bool {
    (item.entry.kind == "world" || item.is_world_note())
        && root.app.sessions.open_threads(index).is_some()
}

/// The least width of a column of connections.
pub(crate) const CONNECTIONS_WIDTH: Pixels = px(224.0);

/// The width of the connections beside the note, or none when they go below its words. `spare`:
/// the room beside a note of `READER_MEASURE`. A short list waits for a note at its full measure.
pub(crate) fn connections_width(
    root: &mut SplatRoot,
    item: &Item,
    index: &ContentIndex,
    spare: Pixels,
) -> Option<Pixels> {
    let after_words = spare - (theme::NOTE_MEASURE - theme::READER_MEASURE);
    let Connections { table, lines, .. } = *view(root, Host::World, item, index);
    let fits = match lines >= 4 || has_threads(root, item, index) {
        true => spare >= CONNECTIONS_WIDTH,
        false => !table && after_words >= CONNECTIONS_WIDTH && any(root, item, index),
    };
    let width = match table {
        true => (spare * 0.5).min(px(500.0)),
        false => after_words,
    };
    fits.then_some(width)
}

pub(super) fn any(root: &mut SplatRoot, item: &Item, index: &ContentIndex) -> bool {
    let campaign = root.app.campaigns.active_id();
    let drafts = &root.pages.world.threads;
    let draft = campaign.is_some_and(|campaign| drafts.has_draft(campaign, item.entry.id));
    view(root, Host::World, item, index).lines > 0
        || accepts_members(item, index)
        || draft
        || has_threads(root, item, index)
}

fn heading(
    root: &mut SplatRoot,
    first: bool,
    open: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let words = kit::heading(theme::Type::Heading, "Connections", true).pb(px(0.0));
    let fold = kit::FoldHeading::new("world-fold-connections", "Connections", open)
        .on_toggle(cx.listener(|root: &mut SplatRoot, open: &bool, _, cx| {
            root.pages.world.hide_connections = !open;
            root.pages.world.reveal_connections = *open;
            cx.notify();
        }))
        .child(words);
    let row = kit::v_flex().when(!first, |row| row.pt(theme::L));
    let reveal = std::mem::take(&mut root.pages.world.reveal_connections);
    kit::reveal::revealed(row.child(fold), reveal.then_some(kit::reveal::Align::Top))
}

pub(crate) fn connections(
    root: &mut SplatRoot,
    item: &Item,
    index: &ContentIndex,
    window: &gpui::Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    kit::v_flex()
        .w_full()
        .max_w(theme::READER_MEASURE)
        .child(heading(root, true, true, cx))
        .child(kit::rule())
        .child(related(root, Host::World, item, index, window, cx))
        .into_any_element()
}

/// The names of the notes and lines that link to notes.
struct Rows<'a> {
    host: Host,
    id: Uuid,
    index: &'a ContentIndex,
}

impl Rows<'_> {
    fn link(
        &self,
        key: impl Into<gpui::ElementId>,
        name: String,
        at: usize,
        cx: &mut Context<SplatRoot>,
    ) -> kit::Link {
        let to = self.index.items[at].entry.id;
        kit::Link::object(self.host.id(key), name, self.index.destination_of(to))
            .strong()
            .wrap()
            .on_click(on_note(cx, self.host, self.id, go(to)))
    }

    fn page(
        &self,
        group: &'static str,
        page: &PageFacts,
        cx: &mut Context<SplatRoot>,
    ) -> gpui::Div {
        let detail = (!page.detail.is_empty()).then(|| page.detail.clone());
        kit::v_flex()
            .child(self.name((group, page.position), &page.name, page.position, "", cx))
            .children(detail.map(kit::secondary_text))
    }

    fn name(
        &self,
        key: impl Into<gpui::ElementId>,
        name: &str,
        at: usize,
        end: &'static str,
        cx: &mut Context<SplatRoot>,
    ) -> AnyElement {
        let link = self.link(key, name.to_owned(), at, cx);
        super::values::named_link(link, &self.index.items[at], end)
    }
}

/// Adds the first rows of a list, and a button for more of them.
fn add_rows<C: ParentElement, E: IntoElement>(
    column: C,
    root: &mut SplatRoot,
    &Rows { host, id, .. }: &Rows,
    (key, first, total): (String, usize, usize),
    cx: &mut Context<SplatRoot>,
    mut row: impl FnMut(&mut SplatRoot, usize, &mut Context<SplatRoot>) -> E,
) -> C {
    let more = &host.jump(root).visit(id).more;
    let shown = more.get(&key).copied().unwrap_or(first).min(total);
    let rows: Vec<_> = (0..shown).map(|at| row(root, at, cx)).collect();
    let more = (shown < total).then(|| {
        let next = (total - shown).min(SHOWN);
        let more = host.id(format!("world-more-{key}"));
        let more = kit::Button::quiet(more, format!("Show {next} more"))
            .density(theme::Density::Read)
            .on_click(kit::clicked(cx, move |root| {
                let more = &mut host.jump(root).visit(id).more;
                more.insert(key.clone(), shown + next);
            }));
        kit::button::line([more])
    });
    column.children(rows).children(more)
}

pub(super) fn related(
    root: &mut SplatRoot,
    host: Host,
    item: &Item,
    index: &ContentIndex,
    window: &gpui::Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let id = item.entry.id;
    let rows = &Rows { host, id, index };
    let facts = &*view(root, host, item, index).facts.clone();
    let title = |words: &str| kit::group_heading(words, 0, false);
    let mut column = kit::v_flex().max_w(theme::READER_MEASURE);
    if host == Host::World && !root.pages.world.separate_connections && any(root, item, index) {
        let open = !root.pages.world.hide_connections;
        column = column.child(heading(root, false, open, cx));
        if !open {
            return column.into_any_element();
        }
    }
    for (name, group, pages) in [
        ("Relationships", "world-relationship", &facts.relationships),
        ("Linked notes", "world-linked", &facts.linked),
        ("Here", "world-here", &facts.here),
        ("Residents", "world-resident", &facts.residents),
    ] {
        if !pages.is_empty() {
            let list = (group.to_owned(), SHOWN, pages.len());
            column = column.child(title(name));
            column = add_rows(column, root, rows, list, cx, |_, at, cx| {
                rows.page(group, &pages[at], cx)
            });
        }
    }
    let can_add = accepts_members(item, index);
    if can_add || !facts.members.is_empty() {
        let add = can_add.then(|| relationships::add_member(host, id, cx));
        column = column.child(title("Members")).children(add);
        for (name, pages) in &facts.members {
            let head = name.as_ref();
            let head = head.map(|name| kit::group_heading(name, pages.len(), false));
            let key = format!("members-{}", name.as_deref().unwrap_or_default());
            let list = (key, SHOWN, pages.len());
            column = add_rows(column.children(head), root, rows, list, cx, |_, at, cx| {
                rows.page("world-member", &pages[at], cx)
            });
        }
    }
    if item.entry.kind == "world" || item.is_world_note() {
        column = column.children(super::super::threads::render(
            root, host, item, index, window, cx,
        ));
    }
    if !facts.recent.is_empty() {
        column = column.child(title(match root.app.lookup.updating_index() {
            true => "Recent play · Updating…",
            false => "Recent play",
        }));
        for (at, line) in facts.recent.iter().enumerate() {
            let to = index.items[line.source].entry.id;
            let link = rows.link(("world-play", at), line.name.clone(), line.source, cx);
            let link = link.on_click(on_note(cx, host, id, go_excerpt(to, line.origin)));
            let words = kit::secondary_text(line.words.clone()).pb(theme::S);
            column = column.child(link).child(words);
        }
    }
    if !facts.history.is_empty() {
        let list = ("history".to_owned(), SHOWN, facts.history.len());
        column = column.child(title("History"));
        column = add_rows(column, root, rows, list, cx, |_, at, cx| {
            let (date, page) = &facts.history[at];
            let date = kit::secondary_text(date.clone().unwrap_or_default());
            let date = div().w(px(120.0)).flex_none().pt(theme::XS).child(date);
            let row = kit::flex_row().items_start().gap(theme::S).child(date);
            row.child(rows.page("world-history", page, cx))
        });
    }
    if !facts.from.is_empty() || facts.also.iter().any(|notes| !notes.is_empty()) {
        column = column.child(title("From other notes"));
    }
    for group in &facts.from {
        column = column.child(from_group(root, rows, group, cx));
    }
    for (label, sources) in ["Also linked from", "Also mentioned in"]
        .into_iter()
        .zip(&facts.also)
    {
        if !sources.is_empty() {
            let line = kit::wrapping_row().gap_x(theme::S);
            let line = line.child(kit::secondary_text(label));
            let list = (label.to_owned(), SHOWN, sources.len());
            column = column.child(add_rows(line, root, rows, list, cx, |_, at, cx| {
                let end = if at + 1 == sources.len() { "" } else { "," };
                let (at, name) = &sources[at];
                rows.name(("world-also", *at), name, *at, end, cx)
            }));
        }
    }
    column.into_any_element()
}

/// The notes of one kind that link to this one or name it, with the lines that do.
fn from_group(
    root: &mut SplatRoot,
    rows: &Rows,
    group: &FromGroup,
    cx: &mut Context<SplatRoot>,
) -> kit::Section {
    let &Rows { host, id, index } = rows;
    let mentions = group.mentions;
    let kind = if mentions { "Mentions" } else { "Backlinks" };
    let own = host.id(format!("world-from-{id}-{kind}-{}", group.title));
    let title = format!("{kind} · {} {}", group.title, group.count);
    let key = (mentions, group.title.clone());
    let groups = &mut host.jump(root).visit(id).groups;
    let open = *groups.entry(key.clone()).or_insert(group.open);
    let section = kit::QuietSection::new(own, title)
        .open(open)
        .on_toggle(kit::on_edit(cx, move |root, &open| {
            host.jump(root).visit(id).groups.insert(key.clone(), open);
        }));
    if !open {
        return section;
    }
    let sources = format!("from-{kind}-{}", group.title);
    let sources = (sources, SHOWN, group.pages.len());
    add_rows(section, root, rows, sources, cx, |root, at, cx| {
        let (source, name, lines) = &group.pages[at];
        let source = *source;
        let to = index.items[source].entry.id;
        let name_key = format!("world-from-page-{kind}-{source}");
        let can_link = mentions && edit::editable_text(&index.items[source], index);
        let list = (format!("lines-{kind}-{to}"), EXCERPTS, lines.len());
        let page = kit::v_flex().child(rows.name(name_key, name, source, "", cx));
        add_rows(page, root, rows, list, cx, |_, at, cx| {
            let (words, origin) = (lines[at].0.clone(), lines[at].1);
            let key = format!("world-from-line-{kind}-{source}-{}", origin.number);
            let link = rows.link(key, words, source, cx).detail();
            let link = link.on_click(on_note(cx, host, id, go_excerpt(to, origin)));
            let generation = index.generation();
            let make = can_link.then(|| {
                let key = host.id(format!("world-link-mention-{source}-{}", origin.number));
                kit::IconButton::new(key, icons::LINK, "Link mention").on_click(cx.listener(
                    move |root, _, _, cx| {
                        super::super::link_mention(root, host, to, id, origin, generation, cx);
                    },
                ))
            });
            let words = div().flex_1().min_w_0().child(link);
            kit::flex_row().items_start().child(words).children(make)
        })
    })
}
