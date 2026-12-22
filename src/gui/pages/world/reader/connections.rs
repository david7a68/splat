//! What the rest of the campaign says about a note: its connections, under it or beside it.
use super::{Host, Item, SplatRoot, go, go_excerpt, on_note, relationships};
use crate::gui::{kit, theme};
use crate::lookup::ContentIndex;
use crate::world::page::{Connection, View, WorldPage};
use crate::world::related::{FromGroup, PageFacts, RelatedFacts, related_facts};
use crate::world::{edit, reader::accepts_members, type_label, world_type};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Pixels, Styled, div, prelude::*, px};
use std::{ops::Range, sync::Arc};
use uuid::Uuid;

/// The excerpts of a source that show before the DM asks for all.
const EXCERPTS: usize = 3;

/// The connections of the shown note, until a note changes.
pub(super) struct Connections {
    id: Uuid,
    generation: u64,
    /// The text has a table, which takes the whole width.
    pub(super) wide: bool,
    facts: Arc<RelatedFacts>,
    lines: usize,
}

pub(super) fn page_size(height: Pixels) -> usize {
    let rows = (height - theme::XXL * 6.0) / theme::Density::Read.control();
    rows.floor().max(24.0) as usize
}

/// Clears the detail of rows that all say the type of their note and no more.
fn compact(pages: &mut [PageFacts], index: &ContentIndex) {
    let Some(first) = pages.first().map(|page| page.detail.clone()) else {
        return;
    };
    let same = |page: &PageFacts| {
        let item = &index.items[page.position];
        let kind = type_label(&world_type(&item.entry));
        page.detail == first && item.summary().is_empty() && first == kind
    };
    if pages.len() > 1 && pages.iter().all(same) {
        for page in pages {
            page.detail.clear();
        }
    }
}

impl Connections {
    fn new(item: &Item, index: &ContentIndex) -> Self {
        let mut facts = related_facts(item, index);
        let members = facts.members.iter_mut().map(|(_, pages)| pages);
        for pages in [&mut facts.here, &mut facts.residents, &mut facts.linked]
            .into_iter()
            .chain(members)
        {
            compact(pages, index);
        }
        let row = crate::world::lines::Kind::Row;
        Self {
            id: item.entry.id,
            generation: index.generation(),
            wide: item.lines.iter().any(|line| line.kind == row),
            lines: facts.recent.len()
                + facts.linked.len()
                + facts.relationships.len()
                + facts.here.len()
                + facts.residents.len()
                + members_of(&facts)
                + facts.history.len()
                + pages_of(&facts.from)
                + facts.also.len(),
            facts: Arc::new(facts),
        }
    }
}

fn members_of(facts: &RelatedFacts) -> usize {
    facts.members.iter().map(|(_, pages)| pages.len()).sum()
}

fn pages_of(groups: &[FromGroup]) -> usize {
    groups.iter().map(|group| group.pages.len()).sum()
}

fn view<'a>(
    root: &'a mut SplatRoot,
    host: Host,
    item: &Item,
    index: &ContentIndex,
) -> &'a Connections {
    let jump = host.jump(root);
    let id = item.entry.id;
    let kept = jump.connections.as_ref();
    if kept.is_none_or(|kept| kept.id != id) {
        jump.connection_start = Default::default();
    }
    let kept = &mut jump.connections;
    kept.take_if(|kept| kept.id != id || kept.generation != index.generation());
    kept.get_or_insert_with(|| Connections::new(item, index))
}

/// The first row of the open page of each section. World keeps it with the place to go back to.
fn starts(root: &mut SplatRoot, host: Host) -> &mut [usize; 8] {
    match host {
        Host::World => &mut root.app.world_page.at.connection_start,
        Host::Lookup => &mut root.pages.lookup.jump.connection_start,
    }
}

fn page_at(start: usize, size: usize, total: usize) -> Range<usize> {
    let first = start.min(total.saturating_sub(1)) / size * size;
    first..(first + size).min(total)
}

/// The rows of the open page that are in a group of `len` rows after `offset` others.
fn part(page: &Range<usize>, offset: &mut usize, len: usize) -> Range<usize> {
    let first = std::mem::replace(offset, *offset + len);
    let within = |at: usize| at.saturating_sub(first).min(len);
    within(page.start)..within(page.end)
}

fn pager<K: Into<gpui::ElementId>>(
    id: K,
    page: &Range<usize>,
    size: usize,
    total: usize,
    cx: &Context<SplatRoot>,
    turn: impl Fn(&mut SplatRoot, usize) + 'static,
) -> Option<gpui::Div> {
    let next = (page.end < total).then_some(page.end);
    let pager = kit::Pager::new(id, page.start.checked_sub(size), next)
        .count(format!("{}–{} of {total}", page.start + 1, page.end))
        .on_turn(kit::on_edit(cx, move |root, &at| turn(root, at)));
    (total > size).then_some(pager)
}

pub(super) fn note_questions(
    page: &WorldPage,
    index: &ContentIndex,
    at: usize,
    focus: &mut bool,
    cx: &mut Context<SplatRoot>,
) -> Option<kit::QuietSection> {
    let questions = page.checks()?.questions.on(at);
    if questions.is_empty() {
        return None;
    }
    let id = index.items[at].entry.id;
    let key = ("world-note-questions", id.as_u128() as u64);
    let title = format!("Answer questions ({})", questions.len());
    let mut section = kit::QuietSection::new(key, title);
    for (row, question) in questions.iter().take(8).enumerate() {
        let words = kit::Link::new(("world-note-question", row), question.words.clone())
            .wrap()
            .on_click(on_note(
                cx,
                Host::World,
                id,
                go_excerpt(id, question.source),
            ));
        let row = super::super::panes::question_row(page, index, question, row, words, focus, cx);
        section = section.child(row);
    }
    if questions.len() > 8 || page.answer().is_some() {
        let all =
            kit::Button::quiet("world-see-questions", "All questions")
                .on_click(kit::clicked(cx, |root| {
                    root.app.world_page.open_view(View::Questions)
                }));
        section = section.child(kit::button::line([all]));
    }
    Some(section.default_open(page.answering_from_note()))
}

fn has_threads(root: &mut SplatRoot, item: &Item, index: &ContentIndex) -> bool {
    (item.entry.kind == "world" || item.is_world_note())
        && root.app.sessions.open_threads(index).is_some()
}

/// Whether the connections are enough for a column of their own.
pub(crate) fn needs_column(root: &mut SplatRoot, item: &Item, index: &ContentIndex) -> bool {
    view(root, Host::World, item, index).lines >= 4 || has_threads(root, item, index)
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

fn heading(first: bool, cx: &mut Context<SplatRoot>) -> gpui::Div {
    let hide = kit::Button::quiet("world-hide-connections", "Hide")
        .name("Hide connections")
        .density(theme::Density::Read)
        .on_click(kit::clicked(cx, |root| {
            root.pages.world.hide_connections = true
        }));
    kit::h_flex()
        .gap(theme::S)
        .when(!first, |row| row.pt(theme::L))
        .child(kit::heading(kit::Heading::Panel("Connections"), true).pb(px(0.0)))
        .child(hide)
}

pub(crate) fn connections(
    root: &mut SplatRoot,
    item: &Item,
    index: &ContentIndex,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    kit::v_flex()
        .w_full()
        .child(heading(true, cx))
        .child(kit::rule())
        .child(related(root, Host::World, item, index, cx))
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
            .child(self.link((group, page.position), page.name.clone(), page.position, cx))
            .children(detail.map(kit::secondary_text))
    }
}

pub(super) fn related(
    root: &mut SplatRoot,
    host: Host,
    item: &Item,
    index: &ContentIndex,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let id = item.entry.id;
    let rows = &Rows { host, id, index };
    let facts = view(root, host, item, index).facts.clone();
    let size = host.jump(root).connection_size.max(24);
    let at = *starts(root, host);
    let section = |section: Connection, total: usize, cx: &Context<SplatRoot>| {
        let page = page_at(at[section as usize], size, total);
        let key = host.id(gpui::ElementId::Name(format!("world-{section:?}").into()));
        let pager = pager(key, &page, size, total, cx, move |root, next| {
            starts(root, host)[section as usize] = next;
        });
        (page, pager.map(|pager| pager.pl(theme::S)))
    };
    let title = |words: &str| kit::group_heading(words, 0, false);
    let mut column = kit::v_flex().max_w(theme::READER_MEASURE);
    if host == Host::World && !root.pages.world.separate_connections && any(root, item, index) {
        column = column.child(heading(false, cx));
    }
    for (kind, name, group, pages) in [
        (
            Connection::Relationships,
            "Relationships",
            "world-relationship",
            &facts.relationships,
        ),
        (
            Connection::Linked,
            "Linked notes",
            "world-linked",
            &facts.linked,
        ),
        (Connection::Here, "Here", "world-here", &facts.here),
        (
            Connection::Residents,
            "Residents",
            "world-resident",
            &facts.residents,
        ),
    ] {
        if !pages.is_empty() {
            let (shown, pager) = section(kind, pages.len(), cx);
            column = column.child(title(name)).children(pager);
            for page in &pages[shown] {
                column = column.child(rows.page(group, page, cx));
            }
        }
    }
    let can_add = accepts_members(item, index);
    if can_add || !facts.members.is_empty() {
        let (shown, pager) = section(Connection::Members, members_of(&facts), cx);
        let add = can_add.then(|| relationships::add_member(host, id, cx));
        column = column.child(title("Members")).children(add).children(pager);
        let mut offset = 0;
        for (name, pages) in &facts.members {
            let shown = &pages[part(&shown, &mut offset, pages.len())];
            let name = name.as_ref().filter(|_| !shown.is_empty());
            column = column.children(name.map(|name| kit::group_heading(name, shown.len(), false)));
            for page in shown {
                column = column.child(rows.page("world-member", page, cx));
            }
        }
    }
    if item.entry.kind == "world" || item.is_world_note() {
        column = column.children(super::super::threads::render(root, host, item, index, cx));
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
            let words = kit::body_text(line.words.clone()).pb(theme::S);
            column = column.child(link).child(words);
        }
    }
    if !facts.history.is_empty() {
        let (shown, pager) = section(Connection::History, facts.history.len(), cx);
        column = column.child(title("History")).children(pager);
        for (date, page) in &facts.history[shown] {
            let date = kit::secondary_text(date.clone().unwrap_or_default());
            let date = div().w(px(120.0)).flex_none().pt(theme::XS).child(date);
            let row = kit::flex_row().items_start().gap(theme::S).child(date);
            column = column.child(row.child(rows.page("world-history", page, cx)));
        }
    }
    let (shown, pager) = section(Connection::From, pages_of(&facts.from), cx);
    if !facts.from.is_empty() || !facts.also.is_empty() {
        column = column.child(title("From other notes")).children(pager);
    }
    let mut offset = 0;
    for group in &facts.from {
        let shown = part(&shown, &mut offset, group.pages.len());
        if !shown.is_empty() {
            column = column.child(from_group(root, rows, group, shown, size, cx));
        }
    }
    if !facts.also.is_empty() {
        let (shown, pager) = section(Connection::Also, facts.also.len(), cx);
        column = column.children(pager);
        for (backlink, label) in [(true, "Also linked from"), (false, "Also mentioned in")] {
            let sources = facts.also[shown.clone()].iter();
            let links: Vec<_> = sources
                .filter(|(_, _, linked)| *linked == backlink)
                .map(|(at, name, _)| rows.link(("world-also", *at), name.clone(), *at, cx))
                .collect();
            if !links.is_empty() {
                let line = kit::wrapping_row().gap_x(theme::S);
                column = column.child(line.child(kit::secondary_text(label)).children(links));
            }
        }
    }
    column.into_any_element()
}

/// The notes of one kind that link to this one or name it, with the lines that do.
fn from_group(
    root: &mut SplatRoot,
    rows: &Rows,
    group: &FromGroup,
    shown: Range<usize>,
    size: usize,
    cx: &mut Context<SplatRoot>,
) -> kit::QuietSection {
    let &Rows { host, id, index } = rows;
    let mentions = group.mentions;
    let kind = if mentions { "Mentions" } else { "Backlinks" };
    let read = theme::Density::Read;
    let mut section = kit::QuietSection::new(
        host.id(format!("world-from-{id}-{kind}-{}", group.title)),
        format!("{kind} · {} {}", group.title, group.count),
    );
    for (source, name, lines) in &group.pages[shown] {
        let source = *source;
        let to = index.items[source].entry.id;
        let key = (mentions, to);
        let expanded = host.jump(root).visit(id).excerpts.get(&key).copied();
        let total = lines.len();
        let page = match expanded {
            Some(start) => page_at(start, size, total),
            None => 0..total.min(EXCERPTS),
        };
        let name_key = format!("world-from-page-{kind}-{source}");
        section = section.child(rows.link(name_key, name.clone(), source, cx));
        let can_link = mentions && edit::editable_text(&index.items[source], index);
        for line in &lines[page.clone()] {
            let origin = line.source;
            let key = format!("world-from-line-{kind}-{source}-{}", origin.number);
            let words = format!("{}{}", line.label, line.text);
            let link = rows.link(key, words, source, cx).small();
            section = section.child(link.on_click(on_note(cx, host, id, go_excerpt(to, origin))));
            if can_link {
                let generation = index.generation();
                let key = host.id(format!("world-link-mention-{source}-{}", origin.number));
                let link = kit::Button::quiet(key, "Link mention")
                    .density(read)
                    .on_click(cx.listener(move |root, _, _, cx| {
                        super::super::link_mention(root, host, to, id, origin, generation, cx);
                    }));
                section = section.child(kit::button::line([link]));
            }
        }
        if total > EXCERPTS {
            let label = match expanded {
                Some(_) => "Show fewer excerpts".to_owned(),
                None => format!("Show all {total} excerpts"),
            };
            let all = kit::Button::quiet(host.id(format!("world-expand-{kind}-{source}")), label)
                .density(read)
                .on_click(kit::clicked(cx, move |root| {
                    let pages = &mut host.jump(root).visit(id).excerpts;
                    if pages.remove(&key).is_none() {
                        pages.insert(key, 0);
                    }
                }));
            section = section.child(kit::button::line([all]));
        }
        if expanded.is_some() {
            let pages = host.id(format!("world-excerpts-{kind}-{source}"));
            let pager = pager(pages, &page, size, total, cx, move |root, next| {
                host.jump(root).visit(id).excerpts.insert(key, next);
            });
            section = section.children(pager);
        }
    }
    let key = (mentions, group.title.clone());
    let groups = &mut host.jump(root).visit(id).groups;
    let open = *groups.entry(key.clone()).or_insert(group.open);
    section
        .open(open)
        .on_toggle(kit::on_edit(cx, move |root, &open| {
            host.jump(root).visit(id).groups.insert(key.clone(), open);
        }))
}
