//! The list of the World page: notes in their groups, the files to repair, and the checks under them.
use super::SplatRoot;
use crate::gui::kit::RowIds as _;
use crate::gui::kit::WithTooltip as _;
use crate::gui::kit::list::{TreeRow, tree_heading};
use crate::gui::pages::filters;
use crate::gui::{icons, kit, theme};
use crate::lookup::{ContentIndex, WorldList, WorldRows};
use crate::matching::{Rank, shelf::Answer};
use crate::world::page::{
    BrokenRows, GroupKey, Layout, ListRow, Pane, Scope, View, WorldPage, note_kind,
};
use crate::world::reader::can_go_in;
use crate::world::{Passage, SuggestedPlace};
use gpui::{
    AnyElement, App, Context, InteractiveElement, IntoElement, ListAlignment, ListState,
    ParentElement, Pixels, SharedString, Styled, WeakEntity, Window, div, prelude::*, px,
};
use splat::content::creature_filter::Filter;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use uuid::Uuid;

const SEARCH: &str = "world-search";

#[derive(Clone)]
enum Flat {
    Nothing(&'static str),
    /// The search found nothing. The part for it stands over the list, with what makes a note.
    NoMatches,
    Heading {
        key: GroupKey,
        count: usize,
        first: bool,
        open: Option<bool>,
    },
    Note {
        id: Uuid,
        depth: usize,
    },
    /// A file that cannot be read, or the draft of its repair, which has no `hover` words.
    File {
        path: String,
        cause: String,
        hover: Option<String>,
    },
}

impl Flat {
    fn file(path: String, cause: String, hover: Option<String>) -> Self {
        kit::key_list::visit(1);
        Self::File { path, cause, hover }
    }

    fn file_id(path: &str) -> String {
        format!("file:{path}")
    }

    fn id(&self) -> Option<SharedString> {
        match self {
            Self::Note { id, .. } => Some(id.to_string().into()),
            Self::File { path, .. } => Some(Self::file_id(path).into()),
            _ => None,
        }
    }

    fn key(&self) -> kit::RowKey {
        match self {
            Self::Note { id, .. } => kit::RowKey::of(id),
            Self::Heading { key, .. } => kit::RowKey::of(&("heading", key)),
            Self::Nothing(_) | Self::NoMatches => kit::RowKey::of(&"nothing"),
            row => kit::RowKey::of(&row.id()),
        }
    }
}

type Shown = (Flat, Option<SharedString>);

/// Every view reads notes by row. Only the Places tree must also remember
/// which descendants are hidden by a fold.
struct Results {
    index: Arc<ContentIndex>,
    groups: Arc<WorldList>,
    sections: Vec<Section>,
    count: usize,
    suggestion: Option<usize>,
    known: Rc<KnownRows>,
}

/// An edit that keeps the same order and IDs can reuse the rows already read.
#[derive(Default)]
struct KnownRows {
    shown: RefCell<HashMap<usize, Shown>>,
    positions: RefCell<HashMap<Uuid, Option<usize>>>,
}

struct Section {
    start: usize,
    key: GroupKey,
    heading: bool,
    rows: SectionRows,
}

enum SectionRows {
    Search,
    Open,
    Folded,
    Tree(Rc<OpenTree>),
}

/// The tree, without its optional heading or the separate list of unplaced notes.
#[derive(Default)]
struct OpenTree {
    rows: Vec<(usize, usize)>,
    positions: HashMap<usize, usize>,
}

impl OpenTree {
    fn of(page: &WorldPage, index: &ContentIndex, notes: &WorldRows) -> Self {
        let mut tree = Self::default();
        let mut closed = None;
        for (at, depth) in notes.all_rows() {
            kit::key_list::visit(1);
            if closed.is_some_and(|closed| depth > closed) {
                continue;
            }
            closed = (!page.place_open(index.items[at].entry.id)).then_some(depth);
            tree.positions.insert(at, tree.rows.len());
            tree.rows.push((at, depth));
        }
        tree
    }
}

impl Results {
    fn new(
        index: &Arc<ContentIndex>,
        groups: Arc<WorldList>,
        page: &WorldPage,
        kept: Option<&Self>,
    ) -> Self {
        let mut sections = Vec::new();
        let mut count = 0;
        let mut suggestion = None;
        for (key, notes) in groups.iter() {
            let heading = page.has_heading(&groups, key);
            let rows = if !page.at.search.trim().is_empty() {
                SectionRows::Search
            } else if heading && page.folded(key) {
                SectionRows::Folded
            } else if !page.tree_shown() || notes.is_unplaced() {
                SectionRows::Open
            } else {
                let previous = kept.and_then(|old| match &old.sections.first()?.rows {
                    SectionRows::Tree(tree) => Some(tree.clone()),
                    _ => None,
                });
                SectionRows::Tree(
                    previous.unwrap_or_else(|| Rc::new(OpenTree::of(page, index, notes))),
                )
            };
            let shown = match &rows {
                SectionRows::Folded => 0,
                SectionRows::Tree(tree) => tree.rows.len(),
                _ => notes.len(),
            };
            sections.push(Section {
                start: count,
                key: key.clone(),
                heading,
                rows,
            });
            count += usize::from(heading);
            if suggestion.is_none()
                && let Some(best) = page.best()
            {
                suggestion = notes.first_in(best).map(|row| count + row);
            }
            count += shown;
        }
        Self {
            index: index.clone(),
            groups,
            sections,
            count,
            suggestion,
            known: Default::default(),
        }
    }

    /// Insert the visible row and any new headings into the measured list.
    /// The first unplaced note gives Places a heading and lets it fold.
    fn added(&self, state: &ListState, old: &Self, at: usize) {
        let unplaced = self.sections.last().expect("the new note has a group");
        if !old.groups.contains_key(&unplaced.key) {
            let hidden = if matches!(self.sections[0].rows, SectionRows::Folded) {
                old.count
            } else {
                0
            };
            state.splice(0..hidden, 1);
            state.splice(unplaced.start..unplaced.start, 1);
        }
        if let Some(row) = self.row_of(self.index.items[at].entry.id) {
            state.splice(row..row, 1);
        }
    }

    /// One fold inserts or removes one run of rows. Keep the heights on both
    /// sides, so the scroll bar can still reach the rows the DM has visited.
    fn fold(&self, state: &ListState, old: &Self) {
        if self.count == old.count {
            return;
        }
        // Only the sections after the fold have moved.
        let (mut group, mut end) = (0, self.sections.len());
        while group + 1 < end {
            let mid = usize::midpoint(group, end);
            if self.sections[mid].start == old.sections[mid].start {
                group = mid;
            } else {
                end = mid;
            }
        }
        let section = &self.sections[group];
        let mut start = section.start + usize::from(section.heading);
        // Within a tree, the first child that appeared or went away
        // ends the run of notes still in their old positions.
        if let (SectionRows::Tree(now), SectionRows::Tree(was)) =
            (&section.rows, &old.sections[group].rows)
        {
            start += now
                .rows
                .partition_point(|(at, _)| now.positions.get(at) == was.positions.get(at));
        }
        self.splice(state, old, start);
    }

    fn splice(&self, state: &ListState, old: &Self, start: usize) {
        let removed = old.count.saturating_sub(self.count);
        let added = self.count.saturating_sub(old.count);
        state.splice(start..start + removed, added);
    }

    /// A saved field can move a note in or out of the filter. Compare groups
    /// and look up just that note before keeping the rows on either side.
    fn single_edit(&self, old: &Self, at: usize) -> Option<(usize, Option<usize>)> {
        let (more, less) = if self.count >= old.count {
            (self, old)
        } else {
            (old, self)
        };
        let mut rest = less.sections.iter().zip(less.groups.values()).peekable();
        let mut change = None;
        for (section, rows) in more.sections.iter().zip(more.groups.values()) {
            let before = rest.next_if(|(other, _)| section.key == other.key);
            let here = match before {
                Some((other, _)) if section.heading != other.heading => return None,
                Some((_, other)) if rows.keeps_order(other) => continue,
                Some((_, _)) if matches!(section.rows, SectionRows::Folded) => {
                    (section.start, Some(section.start))
                }
                Some((_, other)) => {
                    let row = rows.extra_row(Some(other), at)?;
                    let start = section.start + usize::from(section.heading) + row;
                    (start, section.heading.then_some(section.start))
                }
                // The only note carries its heading with it. The first remaining
                // heading changes its top padding if it becomes or stops being first.
                None => {
                    rows.extra_row(None, at)?;
                    let next = self.count - less.count;
                    (section.start, (section.start == 0).then_some(next))
                }
            };
            if change.replace(here).is_some() {
                return None;
            }
        }
        change.filter(|_| rest.next().is_none())
    }

    /// Drawing, key navigation and measurement ask for the same rows.
    fn get(&self, row: usize) -> Option<Shown> {
        let mut shown = self.known.shown.borrow_mut();
        if let Some(row) = shown.get(&row) {
            return Some(row.clone());
        }
        let flat = self.read(row)?;
        kit::key_list::visit(1);
        let id = flat.id();
        Some(shown.entry(row).or_insert((flat, id)).clone())
    }

    fn read(&self, row: usize) -> Option<Flat> {
        let group = self
            .sections
            .partition_point(|s| s.start <= row)
            .checked_sub(1)?;
        let section = &self.sections[group];
        let notes = self.groups.get(&section.key)?;
        if section.heading && section.start == row {
            return Some(Flat::Heading {
                key: section.key.clone(),
                count: notes.len(),
                first: group == 0,
                open: match section.rows {
                    SectionRows::Search => None,
                    SectionRows::Folded => Some(false),
                    _ => Some(true),
                },
            });
        }
        let within = row - section.start - usize::from(section.heading);
        let (at, depth) = match &section.rows {
            SectionRows::Tree(tree) => *tree.rows.get(within)?,
            SectionRows::Folded => return None,
            _ => notes.get(within)?,
        };
        let id = self.index.items[at].entry.id;
        Some(Flat::Note { id, depth })
    }

    fn row_of(&self, id: Uuid) -> Option<usize> {
        *self
            .known
            .positions
            .borrow_mut()
            .entry(id)
            .or_insert_with(|| {
                let files = self.index.files_with_id(id);
                self.sections.iter().find_map(|section| {
                    let notes = self.groups.get(&section.key)?;
                    let position = |&at: &usize| match &section.rows {
                        SectionRows::Tree(tree) => tree.positions.get(&at).copied(),
                        SectionRows::Folded => None,
                        _ => notes.row_of(&self.index, at),
                    };
                    let row = files.iter().filter_map(position).min()?;
                    Some(section.start + usize::from(section.heading) + row)
                })
            })
    }
}

type Excerpt = Option<(String, Option<Passage>)>;

/// The two groups after the notes. Each nonempty group starts with its heading.
#[derive(Clone, Default)]
struct Repairs {
    unread: BrokenRows,
    drafts: Rc<kit::RowIndex>,
}

impl Repairs {
    const UNREAD: &str = "Cannot be read";
    const DRAFTS: &str = "Repair drafts";

    fn first_draft(&self) -> usize {
        self.unread.len() + usize::from(!self.unread.is_empty())
    }

    fn len(&self) -> usize {
        self.first_draft() + self.drafts.len() + usize::from(!self.drafts.is_empty())
    }

    fn get(&self, row: usize) -> Option<Flat> {
        let heading = |title: &str, count| {
            (count > 0).then(|| Flat::Heading {
                key: (u8::MAX, title.into()),
                count,
                first: false,
                open: None,
            })
        };
        match row.checked_sub(self.first_draft()) {
            Some(0) => heading(Self::DRAFTS, self.drafts.len()),
            Some(at) => Some(Flat::file(
                self.drafts.id(at - 1)?.to_string(),
                "Unsaved repair".into(),
                None,
            )),
            None if row == 0 => heading(Self::UNREAD, self.unread.len()),
            None => {
                let (path, cause, hover) = self.unread.get(row - 1)?.clone();
                Some(Flat::file(path, cause, Some(hover)))
            }
        }
    }

    fn row_of(&self, path: &str) -> Option<usize> {
        if let Some(at) = self.unread.row_of(path) {
            return Some(at + 1);
        }
        Some(self.first_draft() + 1 + self.drafts.row_of(path)?)
    }
}

#[derive(Default)]
enum Notes {
    #[default]
    None,
    Message(Flat),
    Groups(Results),
}

/// The rows on the page, and the lines of a search result that a row or a press asked for.
#[derive(Default)]
struct Rows {
    notes: Notes,
    repairs: Repairs,
    answer: Option<Rc<Answer>>,
    excerpts: RefCell<HashMap<Uuid, Excerpt>>,
}

impl Rows {
    fn before_repairs(&self) -> usize {
        match &self.notes {
            Notes::None => 0,
            Notes::Message(_) => 1,
            Notes::Groups(results) => results.count,
        }
    }

    /// The list keeps its top by object, including headings that the keyboard skips.
    fn position(&self, row: &Flat) -> Option<usize> {
        if let Some(id) = row.id() {
            return self.row_of(&id);
        }
        if let Flat::Heading {
            key: (u8::MAX, title),
            ..
        } = row
        {
            match title.as_str() {
                Repairs::UNREAD => {
                    return (!self.repairs.unread.is_empty()).then(|| self.before_repairs());
                }
                Repairs::DRAFTS => {
                    return (!self.repairs.drafts.is_empty())
                        .then(|| self.before_repairs() + self.repairs.first_draft());
                }
                _ => {}
            }
        }
        if let Flat::Heading { key, .. } = row
            && let Notes::Groups(results) = &self.notes
            && let Ok(at) = results
                .sections
                .binary_search_by(|section| section.key.cmp(key))
            && results.sections[at].heading
        {
            return Some(results.sections[at].start);
        }
        matches!(&self.notes, Notes::Message(message) if message.key() == row.key()).then_some(0)
    }

    fn remeasure(&self, state: &ListState, index: &ContentIndex, changed: &[usize]) {
        for &at in changed {
            if let Some(row) = self.row_of(&index.items[at].entry.id.to_string()) {
                state.remeasure_items(row..row + 1);
            }
        }
    }

    fn len(&self) -> usize {
        self.before_repairs() + self.repairs.len()
    }

    fn get(&self, row: usize) -> Option<Flat> {
        if let Some(at) = row.checked_sub(self.before_repairs()) {
            return self.repairs.get(at);
        }
        match &self.notes {
            Notes::Groups(results) => Some(results.get(row)?.0),
            Notes::Message(message) => Some(message.clone()),
            Notes::None => None,
        }
    }

    /// With no notes, a repair is still a result. Two exact names
    /// leave the choice to the DM.
    fn suggested(&self) -> (Option<usize>, bool) {
        if let Notes::Groups(results) = &self.notes {
            let first = usize::from(results.sections[0].heading);
            let reveal = results.suggestion.is_some_and(|at| at > first);
            return (results.suggestion, reveal);
        }
        let file = (self.repairs.len() > 0).then(|| self.before_repairs() + 1);
        (file, false)
    }

    fn excerpt(&self, at: usize, index: &ContentIndex, row: &ListRow) -> Excerpt {
        let answer = self.answer.as_deref()?;
        let item = &index.items[at];
        let make = || {
            let found = index.excerpt(answer, at, &row.kept);
            let path = &item.entry.path;
            // Another note has the same name, so the file tells them apart.
            if index.shared_link_name(answer.phrase()) && index.rank(answer, at) == Rank::typed(0) {
                let mut line = format!("{} · {path}", note_kind(item));
                if !row.kept.is_empty() && row.kept != *path {
                    line += &format!(" · {}", row.kept);
                }
                let target = found.and_then(|(words, target)| {
                    line += &format!(" · {words}");
                    target
                });
                return Some((line, target));
            }
            let (line, target) = found?;
            let line = match row.kept.as_str() {
                "" => line,
                kept => format!("{kept} · {line}"),
            };
            Some((line, target))
        };
        let mut kept = self.excerpts.borrow_mut();
        kept.entry(item.entry.id).or_insert_with(make).clone()
    }
}

impl kit::RowIds<SplatRoot> for Rows {
    fn id(&self, row: usize) -> Option<SharedString> {
        if let Some(at) = row.checked_sub(self.before_repairs()) {
            return self.repairs.get(at)?.id();
        }
        match &self.notes {
            Notes::Groups(results) => results.get(row)?.1,
            _ => None,
        }
    }

    fn row_of(&self, id: &str) -> Option<usize> {
        if let Some(path) = id.strip_prefix("file:") {
            return Some(self.before_repairs() + self.repairs.row_of(path)?);
        }
        let Notes::Groups(results) = &self.notes else {
            return None;
        };
        kit::key_list::visit(1);
        results.row_of(id.parse().ok()?)
    }
}

#[derive(PartialEq)]
struct Key {
    layout: Layout,
    details: bool,
    search: String,
    filter: Filter,
    /// Every scan can change which files still need a separate draft row.
    drafts: crate::design::memo::Revision,
}

pub(super) struct ListCache {
    key: Option<Key>,
    generation: u64,
    folds: u64,
    groups: Arc<WorldList>,
    rows: Rc<Rows>,
    state: ListState,
    pub(super) keys: kit::KeyList,
}

impl ListCache {
    #[cfg(test)]
    pub(super) fn scroll(&self) -> ListState {
        self.state.clone()
    }

    /// A saved field or a new unplaced note leaves the other measured rows in order.
    /// Use the current search answer for excerpts and keep the same folds and repairs.
    fn keep_rows(
        &mut self,
        page: &WorldPage,
        index: &Arc<ContentIndex>,
        groups: Arc<WorldList>,
        added: Option<usize>,
        edited: &[usize],
    ) {
        if let Notes::Groups(old) = &self.rows.notes {
            let mut results = Results::new(index, groups, page, Some(old));
            if let Some(at) = added {
                results.added(&self.state, old, at);
            } else {
                results.known = old.known.clone();
            }
            self.rows = Rc::new(Rows {
                notes: Notes::Groups(results),
                repairs: self.rows.repairs.clone(),
                answer: page.answer(),
                ..Default::default()
            });
        }
        self.rows.remeasure(&self.state, index, edited);
    }

    /// The list shows no note and no file, and says why.
    pub(super) fn is_empty(&self) -> bool {
        matches!(self.rows.notes, Notes::Message(_))
    }

    pub(super) fn copied_title(&self, id: Uuid) -> bool {
        self.keys.copied_row() == Some(&format!("title:{id}"))
    }
}

impl Default for ListCache {
    fn default() -> Self {
        Self {
            key: None,
            generation: 0,
            folds: 0,
            groups: Arc::default(),
            rows: Rc::default(),
            state: ListState::new(0, ListAlignment::Top, px(400.0)),
            keys: kit::KeyList::default(),
        }
    }
}

fn repairs(page: &WorldPage, cache: &ListCache, key: &Key) -> Repairs {
    let previous = cache.key.as_ref().filter(|old| old.drafts == key.drafts);
    let kept = &cache.rows.repairs;
    if previous.is_some_and(|old| old.search == key.search) {
        return kept.clone();
    }
    let drafts = if previous.is_some() {
        kept.drafts.clone()
    } else {
        let paths = page
            .draft_repairs()
            .iter()
            .map(|path| Some(path.clone().into()));
        Rc::new(kit::RowIndex::new(paths))
    };
    Repairs {
        unread: page.broken_rows(),
        drafts,
    }
}

/// The deleted note’s row gives way to the note after it, or before it.
pub(super) fn after_delete(root: &mut SplatRoot, index: &ContentIndex) {
    let Some(gone) = root.app.world_page.deleted.take() else {
        return;
    };
    let rows = root.pages.world.list.rows.clone();
    let Some(at) = rows.row_of(&gone.to_string()) else {
        return;
    };
    let mut around = (at + 1..rows.before_repairs()).chain((0..at).rev());
    let next = around.find_map(|row| match rows.get(row)? {
        Flat::Note { id, .. } if id != gone && index.position(id).is_some() => Some((row, id)),
        _ => None,
    });
    if let Some((row, id)) = next {
        root.app.world_page.start_note(id);
        keys(rows.len()).set_active(root, row);
    }
}

/// The rows on the page. A folded group or place leaves out what it holds.
fn rows(
    page: &WorldPage,
    index: &Arc<ContentIndex>,
    key: &Key,
    groups: Arc<WorldList>,
    repairs: Repairs,
) -> Rows {
    let searching = !key.search.trim().is_empty();
    // A file that cannot be read is an answer too.
    let file = searching && !repairs.unread.is_empty();
    let notes = if !groups.is_empty() {
        Notes::Groups(Results::new(index, groups, page, None))
    } else if !file
        && (repairs.len() == 0 || searching || !key.filter.is_empty() || key.layout.by_stage())
    {
        let next = filters::next_step(&key.search, Some(index)).filter(|_| searching);
        Notes::Message(match next {
            Some(words) => Flat::Nothing(words),
            None if searching => Flat::NoMatches,
            None if !key.filter.is_empty() => {
                Flat::Nothing("No notes match. Clear the filters to see all notes.")
            }
            None => Flat::Nothing(match key.layout {
                Layout::Storylines => "No storylines yet.",
                Layout::Reminders => {
                    "No reminders yet. In a storyline, type a line like “- [[Court]]: Ask about the seal.” under Reminders."
                }
                Layout::Within(_) => "No notes in this place.",
                _ => "No world notes yet.",
            }),
        })
    } else {
        Notes::None
    };
    Rows {
        notes,
        repairs,
        answer: page.answer(),
        ..Default::default()
    }
}

fn same_groups(groups: &Arc<WorldList>, previous: &Arc<WorldList>) -> bool {
    Arc::ptr_eq(groups, previous)
        || (!groups.is_empty()
            && groups.len() == previous.len()
            && groups
                .iter()
                .zip(previous.iter())
                .all(|((key, a), (was, b))| key == was && a.keeps_order(b)))
}

/// Makes the rows again after a change, and keeps the heights of the rows that stay.
fn follow(root: &mut SplatRoot, index: &Arc<ContentIndex>, key: Key) {
    let page = &mut root.app.world_page;
    let groups = page.groups(index);
    let cache = &mut root.pages.world.list;
    let generation = std::mem::replace(&mut cache.generation, index.generation());
    let folds = std::mem::replace(&mut cache.folds, page.folds);
    let previous = std::mem::replace(&mut cache.groups, groups.clone());
    cache.keys.forget_copy();
    let same_view = cache.key.as_ref() == Some(&key);
    if same_view && folds == page.folds {
        if let Some(edited) = index.changed_since(generation)
            && same_groups(&groups, &previous)
        {
            cache.keep_rows(page, index, groups, None, edited);
            return;
        }
        // An unplaced note leaves the tree alone. A warning or a story
        // link in a row that names it can still change the row's height.
        if page.tree_shown()
            && matches!(cache.rows.notes, Notes::Groups(_))
            && let Some((at, sources)) = index.added_with_sources(generation)
        {
            cache.keep_rows(page, index, groups, Some(at), sources);
            return;
        }
    }
    let made = rows(page, index, &key, groups, repairs(page, cache, &key));
    if same_view
        && generation == index.generation()
        && page.folds == folds + 1
        && let (Notes::Groups(old), Notes::Groups(new)) = (&cache.rows.notes, &made.notes)
        && Arc::ptr_eq(&old.groups, &new.groups)
    {
        new.fold(&cache.state, old);
    } else if same_view
        && page.folds == folds
        && let Some([at]) = index.changed_since(generation)
        && let (Notes::Groups(old), Notes::Groups(new)) = (&cache.rows.notes, &made.notes)
        && let Some((start, heading)) = new.single_edit(old, *at)
    {
        new.splice(&cache.state, old, start);
        if let Some(heading) = heading {
            cache.state.remeasure_items(heading..heading + 1);
        }
    } else {
        cache.state.splice(0..cache.rows.len(), made.len());
    }
    cache.rows = Rc::new(made);
    cache.key = Some(key);
}

pub(super) fn render(
    root: &mut SplatRoot,
    index: &Arc<ContentIndex>,
    width: gpui::Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    kit::pane_step::list_home(root.pages.world.list.keys.focus_handle(cx), window, cx);
    let reveal = root.app.world_page.take_reveal(index);
    let page = &root.app.world_page;
    let (layout, search, filter) = (
        page.at.layout,
        page.at.search.clone(),
        page.at.filter.clone(),
    );
    let key = Key {
        layout,
        details: page.details(),
        search: search.clone(),
        filter: filter.clone(),
        drafts: page.draft_repairs().revision(),
    };
    let place = kit::PlaceKey::new("world-list", root.app.campaigns.active_id())
        .view(&(layout, search.as_str()));
    let list = &root.pages.world.list;
    let kept = list.key.as_ref();
    let changed =
        list.generation != index.generation() || list.folds != page.folds || kept != Some(&key);
    let query_changed = kept
        .is_none_or(|kept| kept.search != search || kept.layout != layout || kept.filter != filter);
    let searching = !search.trim().is_empty();
    if changed {
        let old = list.rows.clone();
        follow(root, index, key);
        let rows = &root.pages.world.list.rows;
        root.pages.lists.rebuilt_by(&place, old.len(), |at| {
            kit::key_list::visit(2);
            let row = old.get(at).expect("an old row");
            let key = row.key();
            let same = rows.get(at).is_some_and(|now| now.key() == key);
            (key, same.then_some(at).or_else(|| rows.position(&row)))
        });
    }
    let list = &root.pages.world.list;
    let (rows, state) = (list.rows.clone(), list.state.clone());
    let count = rows.len();
    root.pages
        .lists
        .keep(&place, &state, count, |row| Some(rows.get(row)?.key()));
    if query_changed {
        root.pages.world.list.keys.reset();
    }
    if let Some(at) = reveal.and_then(|id| rows.row_of(&id.to_string())) {
        keys(count).track_active(root, at);
        kit::virtual_list::reveal(&state, at);
    } else if searching && (query_changed || changed && root.pages.world.list.keys.suggested()) {
        if query_changed {
            state.scroll_to(gpui::ListOffset {
                item_ix: 0,
                offset_in_item: px(0.0),
            });
        }
        let (first, reveal) = rows.suggested();
        keys(count).suggest(root, first, reveal);
    }
    let filter_bar = kit::FilterBar::new(
        "world-filter",
        &filter,
        || index.world_choices.clone(),
        window,
        cx,
    )
    .facts(splat::content::creature_filter::Filtered::World.facets())
    .counts_help("Counts include all world notes.")
    .entries("notes")
    .on_change(cx.listener(|root: &mut SplatRoot, filter: &Filter, _, cx| {
        root.app.world_page.set_filter(filter.clone());
        cx.notify();
    }));
    let page = &root.app.world_page;
    let selected = page.at.note;
    let open = selected.filter(|&id| page.row_selected(id));
    let open = open.map(|id| id.to_string());
    let narrowed = match layout {
        Layout::Within(scope) => Some(scope.place) != selected,
        layout => layout.by_stage(),
    };
    let outside = (narrowed || searching || !filter.is_empty())
        && open.as_ref().is_some_and(|id| rows.row_of(id).is_none());
    let filter_bar = if outside {
        let name = "Show open note in list";
        // Beside Lookup the list can give some of its width to the note. Keep
        // the action on the chip line, with its full name on hover and focus.
        let label = if filter.is_empty() || width < px(super::LIST_WIDTH) {
            "Show in list"
        } else {
            name
        };
        let show = kit::Link::new("world-show-in-list", label)
            .name(name)
            .when(!filter.is_empty(), |link| link.small().hint(name))
            .on_click(kit::clicked(cx, |root| root.app.world_page.show_in_list()));
        filter_bar.below(
            kit::flex_row()
                .min_w_0()
                .items_center()
                .gap(theme::XS)
                .when(filter.is_empty(), |row| {
                    let words = "Open note hidden";
                    row.child(kit::text::one_line(
                        theme::Type::Small,
                        theme::colors().muted,
                        words,
                    ))
                })
                .child(div().flex_none().child(show)),
        )
    } else {
        filter_bar
    };
    let open = open.or_else(|| Some(Flat::file_id(&page.open_repair()?.path)));
    let checks = checks(page, cx);
    let mut keys = keys(count).start_at(open).with_reader(true, may_leave);
    if page.tree_shown() {
        keys = keys.tree(tree_node, |root, at, open| {
            if let Some(Flat::Note { id, .. }) = root.pages.world.list.rows.get(at) {
                root.app.world_page.set_place_open(id, open);
            }
        });
    }
    let room = width - kit::ListDetail::LIST_GUTTER;
    let beside = kit::FilterBar::room_beside(room, window);
    let (tools, fits) = tools(root, beside, window, cx);
    let group_tools = group_tools(root, index, cx);
    let filter_bar = filter_bar.beside(tools).keeps_room(fits);
    let none = matches!(rows.notes, Notes::Message(Flat::NoMatches));
    let none = none.then(|| kit::NoMatches::new(SEARCH, "notes", &search));
    let field = kit::TextField::new(SEARCH, search)
        .search()
        .clearable("world-search-clear", "Clear world search")
        .placeholder("Find a note…")
        .name("Search the world")
        .on_change(kit::on_edit(cx, |root, words: &str| {
            words.clone_into(&mut root.app.world_page.at.search);
        }));
    let (search, filter_bar) = filters::world(field, filter_bar, &keys, room, window, cx);
    let create = root.app.world_page.search_name(index).map(|name| {
        let name = name.to_owned();
        let label = format!("Create “{name}”…");
        kit::Button::quiet("world-search-new", label).on_click(kit::clicked(cx, move |root| {
            let page = &mut root.app.world_page;
            if let Some(index) = root.app.lookup.index()
                && page.search_name(&index) == Some(name.as_str())
            {
                page.press_new("note", Some(&index));
            }
        }))
    });
    let create = match none {
        Some(none) => none.act(create).into_any_element(),
        None => kit::button::flush_line(create).into_any_element(),
    };
    let widened = root.app.world_page.widened.as_ref().map(|name| {
        let words = format!("Filter widened to show {name}.");
        kit::text::one_line(theme::Type::Small, theme::colors().muted, words).pb(theme::XS)
    });
    let entity = cx.entity().downgrade();
    let row_width = Rc::new(std::cell::Cell::new(gpui::Pixels::ZERO));
    let measured = row_width.clone();
    let row_keys = keys.clone();
    let list = keys.measured(
        "world-list",
        "Notes",
        root,
        &state,
        move |at, window, cx| match entity.upgrade() {
            Some(root) => {
                let width = row_width.get();
                draw(
                    root.read(cx),
                    &rows,
                    at,
                    (&entity, &row_keys),
                    width,
                    window,
                )
            }
            None => kit::list::Item::heading(div()),
        },
        cx,
    );
    kit::v_flex()
        .size_full()
        .child(kit::on_prepaint(move |bounds, _, _| {
            measured.set(kit::KeyList::menu_row_width(bounds.size.width) + kit::IconButton::SIZE);
        }))
        .child(div().pb(theme::XS).child(search))
        .child(div().pb(theme::XS).child(filter_bar))
        .children(group_tools.map(|tools| div().pb(theme::XS).child(tools)))
        .child(create)
        .children(widened)
        .child(div().flex_1().min_h_0().child(list))
        .children(checks)
        .into_any_element()
}

/// The questions and the things to check have one line under the notes, which does not scroll.
fn checks(page: &crate::world::page::WorldPage, cx: &mut Context<SplatRoot>) -> Option<gpui::Div> {
    let rows = page.check_rows();
    let line = (!rows.is_empty()).then(kit::wrapping_row)?;
    let buttons = rows.into_iter().enumerate();
    let buttons = buttons.map(|(at, (view, title, count, detail))| {
        kit::Button::quiet(("world-check", at), format!("{title} {count}"))
            .name(format!("{title} · {detail}"))
            .hint(detail)
            .density(theme::Density::Scan)
            .selected(page.at.view == view)
            // The arrows go on from here to the first note.
            .on_click(cx.listener(move |root, _, window, cx| {
                root.app.world_page.open_view(view);
                let list = &mut root.pages.world.list.keys;
                list.reset();
                list.focus(window, cx);
                cx.notify();
            }))
    });
    let line = line.relative().child(kit::results::keep_tools_clear());
    Some(line.pt(theme::XS).gap(theme::XS).children(buttons))
}

/// How the list groups the notes, and the details of its rows. The groups are a drop-down when `room`
/// is too small for their row. The answer says whether they fit in `room`, so that the Filter button
/// can keep the room of its count.
fn tools(
    root: &SplatRoot,
    room: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, bool) {
    let page = &root.app.world_page;
    let chosen = match page.at.layout {
        Layout::Places | Layout::Within(_) => 0,
        Layout::Types => 1,
        Layout::Folders => 2,
        Layout::Storylines | Layout::Reminders => 3,
    };
    let choices = kit::Segmented::new(
        "world-group",
        ["Places", "Types", "Folders", "Stories"],
        chosen,
    )
    .small()
    .on_select(kit::on_edit(cx, |root, at: &usize| {
        let page = &mut root.app.world_page;
        match *at {
            0 => page.show_list(Layout::Places),
            1 => page.show_list(Layout::Types),
            2 => page.show_list(Layout::Folders),
            _ => {
                if let Some(index) = root.app.lookup.index() {
                    page.show_stories(Layout::Storylines, &index);
                }
            }
        }
    }));
    let shown = page.details();
    let details = kit::IconButton::new("world-details", icons::DETAILS, "Show details")
        .selected(shown)
        .on_click(kit::clicked(cx, move |root| {
            root.app.world_page.set_details(!shown);
        }));
    let (choices, fits) = choices.toggle(details).fit(room, window);
    (choices.into_any_element(), fits)
}

/// The line that a group adds: stories or their reminders, or the place that the list keeps to.
fn group_tools(
    root: &SplatRoot,
    index: &ContentIndex,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    match root.app.world_page.at.layout {
        Layout::Places | Layout::Types | Layout::Folders => None,
        layout @ (Layout::Storylines | Layout::Reminders) => {
            let chosen = usize::from(layout == Layout::Reminders);
            let choices = kit::Segmented::new("world-stories", ["Journal", "Reminders"], chosen);
            let choices = choices
                .small()
                .on_select(kit::on_edit(cx, |root, at: &usize| {
                    if let Some(index) = root.app.lookup.index() {
                        let layout = [Layout::Storylines, Layout::Reminders][*at];
                        root.app.world_page.show_stories(layout, &index);
                    }
                }));
            Some(choices.into_any_element())
        }
        Layout::Within(scope) => {
            let place = index.position(scope.place);
            let place = place.map_or_else(|| "Missing place".into(), |at| index.shown_name(at));
            let nested = Scope {
                nested: !scope.nested,
                ..scope
            };
            let show = |layout| kit::clicked(cx, move |root| root.app.world_page.show_list(layout));
            let all = kit::Button::quiet("world-everywhere", "Show all places");
            let more = "Include nested places";
            let more = kit::Checkbox::new("world-nested", more, scope.nested);
            // Two lines at each width, so that a panel beside the list moves no row.
            let place = kit::text::one_line(theme::Type::Small, theme::colors().muted, place);
            let all = all.on_click(show(Layout::Places));
            let line = kit::flex_row()
                .min_w_0()
                .items_center()
                .gap(theme::XS)
                .child(place)
                .child(div().flex_none().child(all));
            let line = kit::v_flex()
                .gap(theme::XS)
                .child(line)
                .child(more.on_click(show(Layout::Within(nested))));
            Some(line.into_any_element())
        }
    }
}

fn branch(root: &SplatRoot, index: &ContentIndex, id: Uuid) -> Option<bool> {
    (index.has_contents(id) && !index.in_place_loop(id)).then(|| root.app.world_page.place_open(id))
}

fn tree_node(root: &SplatRoot, at: usize) -> Option<kit::key_list::TreeNode> {
    let rows = &root.pages.world.list.rows;
    let index = root.app.lookup.index()?;
    let Flat::Note { id, depth } = rows.get(at)? else {
        return None;
    };
    if !root
        .app
        .world_page
        .in_place_tree(&index, index.position(id)?)
    {
        return None;
    }
    let parent = index.place_of(id).filter(|_| depth > 0);
    Some(kit::key_list::TreeNode {
        parent: parent.and_then(|at| rows.row_of(&index.items[at].entry.id.to_string())),
        open: branch(root, &index, id),
    })
}

pub(super) fn copy_title(root: &mut SplatRoot, id: Uuid, window: &mut Window, cx: &mut App) {
    copy_link(root, id, format!("title:{id}"), window, cx);
}

fn copy_link(root: &mut SplatRoot, id: Uuid, owner: String, window: &mut Window, cx: &mut App) {
    if let Some(index) = root.app.lookup.index()
        && let Some(at) = index.position(id)
    {
        let keys = &mut root.pages.world.list.keys;
        keys.copy_link(owner.into(), index.link_to(at), window, cx);
    }
}

fn may_leave(root: &mut SplatRoot) -> bool {
    let Some((campaign, index)) = super::world(root) else {
        return false;
    };
    let held = super::reader::draft_note(root, campaign.id);
    let page = &mut root.app.world_page;
    let pane = page.pane(&index);
    if let Some(id) = held
        && !matches!(pane, Pane::Note(_))
    {
        const MISSING: &str = "The note with unsaved changes is missing.";
        if let Some(at) = index.position(id) {
            let name = index.shown_name(at);
            page.acts.refuse(format!("“{name}” has unsaved changes."));
            page.acts.offer("Open note", move |page| {
                let index = page.reader.index.as_ref();
                if index.is_some_and(|i| i.position(id).is_some()) {
                    page.press_note(id);
                } else {
                    page.acts.refuse(MISSING);
                }
            });
        } else {
            page.acts.refuse(MISSING);
        }
        return false;
    }
    let draft = match pane {
        Pane::Note(_) => held.is_some(),
        Pane::Checks(View::Questions) => page.has_answer_text(None),
        Pane::Repair => page.open_repair().is_some_and(|repair| repair.dirty()),
        Pane::Creation => {
            page.card().is_some() || page.new_form().is_some_and(|form| form.touched())
        }
        _ => false,
    };
    if draft {
        page.acts
            .refuse("Kept the draft open because it had unsaved changes.");
    }
    !draft
}

fn keys(count: usize) -> kit::Keys<SplatRoot> {
    kit::Keys::new(
        count,
        10,
        |root: &mut SplatRoot| &mut root.pages.world.list.keys,
        |root: &mut SplatRoot| root.pages.world.list.rows.clone(),
        |root: &mut SplatRoot, at, _, cx| {
            let rows = root.pages.world.list.rows.clone();
            let (Some(flat), Some((campaign, index))) = (rows.get(at), super::world(root)) else {
                return false;
            };
            cx.notify();
            let page = &mut root.app.world_page;
            match &flat {
                Flat::Note { id, .. } => {
                    let target = index.position(*id).and_then(|at| {
                        let row = page.list_row(&index, at);
                        rows.excerpt(at, &index, &row)?.1
                    });
                    page.open_result(*id, target);
                }
                Flat::File { path, .. } => return page.press_repair(&campaign, path),
                _ => return false,
            }
            true
        },
    )
    .commands(|root: &mut SplatRoot, id| {
        let Ok(id) = id.parse::<Uuid>() else {
            return Vec::new();
        };
        if super::world(root).is_none_or(|(_, index)| index.position(id).is_none()) {
            return Vec::new();
        }
        let copy = move |root: &mut SplatRoot, window: &mut Window, cx: &mut Context<_>| {
            copy_link(root, id, id.to_string(), window, cx);
        };
        let beside = move |root: &mut SplatRoot, _: &mut Window, cx: &mut Context<_>| {
            root.app.open_in_lookup(id);
            cx.notify();
        };
        let mut rows = vec![
            kit::RowCommand::keyed(kit::RowAction::CopyLink, "Copy link", copy),
            kit::RowCommand::keyed(kit::RowAction::Beside, "Open in Lookup", beside),
        ];
        rows.extend(crate::gui::pages::screen::placement::pin_command(root, id));
        place_commands(root, id, &mut rows);
        super::files::commands(root, id, &mut rows);
        rows
    })
    .menus_on(|id| id.parse::<Uuid>().is_ok())
}

/// What the DM can do with the place of a row: a new note in it, or another place for it.
fn place_commands(root: &SplatRoot, id: Uuid, rows: &mut Vec<kit::RowCommand<SplatRoot>>) {
    let Some(index) = root.app.lookup.index() else {
        return;
    };
    let Some(at) = index.position(id) else {
        return;
    };
    if SuggestedPlace::eligible(&index, at) {
        for (kind, label) in [("npc", "New NPC here…"), ("location", "New location here…")] {
            rows.push(kit::RowCommand::menu(
                label,
                move |root: &mut SplatRoot, _, cx| {
                    let index = root.app.lookup.index();
                    let place = index.and_then(|index| SuggestedPlace::picked(&index, id));
                    root.app.world_page.begin_form(kind, "", place);
                    cx.notify();
                },
            ));
        }
    }
    if index.has_contents(id) {
        rows.push(kit::RowCommand::menu(
            "Show only this place",
            move |root: &mut SplatRoot, _, cx| {
                root.app.world_page.show_only(id);
                cx.notify();
            },
        ));
    }
    let item = &index.items[at];
    if crate::world::edit::editable(item, &index) {
        let go = kit::RowCommand::menu("Move to…", move_to(id));
        let reason = crate::world::unread(&item.entry, "in");
        rows.push(go.blocked(reason));
    }
}

/// Opens the note with the list of places at its value. The menu of the title has it too.
pub(super) fn move_to(
    id: Uuid,
) -> impl Fn(&mut SplatRoot, &mut Window, &mut Context<SplatRoot>) + 'static {
    move |root, window, cx| {
        let Some(index) = root.app.lookup.index() else {
            return;
        };
        if let Some(at) = index.position(id) {
            let page = &mut root.app.world_page;
            page.press_open(&index, at, None);
            page.reader.open_item(&index.items[at]);
            page.reader.press_change("in");
            super::reader::values::open_places(window, cx);
        }
        cx.notify();
    }
}

/// A note dropped on a place goes there.
fn drop_place(root: &SplatRoot, file: &kit::drag::Entry, place: Uuid) -> bool {
    root.app.lookup.index().is_some_and(|index| {
        let (note, place) = (index.at_entry_file(file).ok(), index.position(place));
        let ends = note.zip(place);
        ends.is_some_and(|(note, place)| can_go_in(&index, note, place))
    })
}

fn draw(
    root: &SplatRoot,
    rows: &Rows,
    at: usize,
    (entity, keys): (&WeakEntity<SplatRoot>, &kit::Keys<SplatRoot>),
    row_width: gpui::Pixels,
    window: &Window,
) -> kit::list::Item {
    let page = &root.app.world_page;
    match &rows.get(at).expect("a visible row") {
        Flat::Nothing(message) => kit::list::Item::heading(
            kit::text(theme::Type::Body, theme::colors().muted, *message).py(theme::XS),
        ),
        Flat::NoMatches => kit::list::Item::heading(div()),
        Flat::Heading {
            key,
            count,
            first,
            open,
        } => {
            let words = match key {
                (3, folder) => crate::design::folder_heading(folder),
                _ if matches!(&rows.notes, Notes::Groups(results) if results.groups.get(key).is_some_and(WorldRows::has_unlinked_place)) => {
                    "No linked place".to_owned()
                }
                (_, title) => title.clone(),
            };
            let fold = open.map(|open| {
                let (key, entity) = (key.clone(), entity.clone());
                let id = SharedString::from(format!("world-fold-{}-{}", key.0, key.1));
                kit::FoldHeading::new(id, format!("{words} {count}"), open).on_toggle(
                    move |open, _, cx| {
                        let _ = entity.update(cx, |root, cx| {
                            root.app.world_page.set_folded(&key, *open);
                            cx.notify();
                        });
                    },
                )
            });
            kit::list::Item::heading(tree_heading(words, *count, *first, fold))
        }
        Flat::Note { id, depth } => {
            let index = root.app.lookup.index();
            let Some((index, at_note)) = index.and_then(|index| {
                let at = index.position(*id)?;
                Some((index, at))
            }) else {
                return kit::list::Item::heading(div().h(theme::Density::Read.row()));
            };
            let words = page.list_row(&index, at_note);
            let tree = if page.in_place_tree(&index, at_note) {
                TreeRow::Fold(
                    branch(root, &index, *id)
                        .map(|open| {
                            let (id, entity) = (*id, entity.clone());
                            let action = if open { "Collapse" } else { "Expand" };
                            let name = format!("{action} {}", words.name);
                            kit::FoldHeading::new(("world-branch", id.as_u128() as u64), name, open)
                                .on_toggle(move |open, _, cx| {
                                    let _ = entity.update(cx, |root, cx| {
                                        root.app.world_page.set_place_open(id, *open);
                                        cx.notify();
                                    });
                                })
                        })
                        .map(Box::new),
                )
            } else {
                TreeRow::Plain
            };
            let row = tree.show(row_width, *depth, |width| {
                let room = kit::Row::title_detail_width(width);
                note_row(root, &index, (rows, at_note), words, (window, room)).bind(
                    keys,
                    at,
                    entity.clone(),
                )
            });
            let path = index.items[at_note].entry.path.clone();
            let place = div()
                .id(("world-note-place", id.as_u128() as u64))
                .with_tooltip(path);
            if !SuggestedPlace::eligible(&index, at_note) {
                return row.wrap(move |row| place.child(row));
            }
            let (id, accepts, drops) = (*id, entity.clone(), entity.clone());
            let place = kit::drag::target(
                place,
                move |file: &kit::drag::Entry, cx| {
                    let root = accepts.upgrade();
                    root.is_some_and(|root| drop_place(root.read(cx), file, id))
                },
                move |file, _, cx| {
                    let _ = drops.update(cx, |root, cx| {
                        let page = &mut root.app.world_page;
                        if let Err(why) = page.reader.put_in(file.id, id) {
                            page.acts.refuse(why);
                        } else if page.at.note.is_none() {
                            // The result stands with a note.
                            page.press_note(file.id);
                        }
                        cx.notify();
                    });
                },
            );
            row.wrap(move |row| place.child(row))
        }
        Flat::File { path, cause, hover } => {
            let (open, c) = (page.repair_open(path), theme::colors());
            let id = |part| SharedString::from(format!("world-broken-{part}-{path}"));
            let (icon, color) = match hover {
                Some(_) => (icons::ERROR, c.result.error),
                None => (icons::DRAFT, c.document.unsaved),
            };
            let cause_line = kit::flex_row()
                .items_start()
                .gap(theme::XS)
                .child(kit::icon(icon, theme::Type::Small, color))
                .child(kit::secondary_text(cause.clone()).flex_1().min_w_0());
            let row = kit::Row::new(id("row"), format!("{path} · {cause}"))
                .height(px(40.0))
                .grows()
                .bind(keys, at, entity.clone())
                .selected(open)
                .child(
                    kit::v_flex()
                        .min_w_0()
                        .flex_1()
                        .py(theme::XS)
                        .child(kit::list::title(path.clone(), open, &[]))
                        .child(cause_line),
                );
            let place = div()
                .id(id("place"))
                .when_some(hover.clone(), |place, words| place.with_tooltip(words));
            row.wrap(move |row| place.child(row))
        }
    }
}

/// The picture of a note at the start of its row, else the icon of its type.
fn face(index: &ContentIndex, item: &crate::lookup::Item) -> gpui::AnyElement {
    if let Some((_, path)) = index.picture(item) {
        return kit::portrait(Some(path), &item.entry.name, theme::ICON_SLOT).into_any_element();
    }
    let icon = crate::world::type_icon(&crate::world::world_type(&item.entry));
    let icon = kit::icon(icon, theme::Type::Body, theme::colors().muted);
    let slot = kit::h_flex()
        .flex_none()
        .w(theme::ICON_SLOT)
        .justify_center();
    slot.child(icon).into_any_element()
}

fn note_row(
    root: &SplatRoot,
    index: &ContentIndex,
    (rows, at): (&Rows, usize),
    words: ListRow,
    (window, room): (&Window, gpui::Pixels),
) -> kit::Row {
    let item = &index.items[at];
    let answer = rows.answer.as_deref();
    let terms = &answer.map(|answer| answer.words(at as u32));
    let terms = terms.as_deref().unwrap_or_default();
    let id = item.entry.id;
    let found = rows.excerpt(at, index, &words).map(|(line, _)| line);
    let second = found.unwrap_or(words.detail);
    let selected = root.app.world_page.row_selected(id);
    let said = match (&*second, &*words.status) {
        ("", status) => status.to_owned(),
        (second, "") => second.to_owned(),
        (second, status) => format!("{second} · {status}"),
    };
    let name = format!("{} · {said}", words.name);
    // The fill marks the open note. Bold words would be wider, and cut the name.
    let title = kit::list::title(words.name.clone(), false, terms)
        .when(words.away, |title| title.text_color(theme::colors().muted));
    let line = |detail: &str| {
        kit::list::detail(detail, |words, color| {
            kit::marked(theme::Type::Small, color, words.to_owned(), terms)
        })
    };
    let wide = |words: &str| kit::measure::width(window, theme::Type::Small, words);
    let title_width = kit::measure::width(window, theme::Type::Body, &words.name);
    // The name comes first. A status that has no room beside it goes to the second line. `clear`
    // ends at the button of the row. A status leaves the room of the unsaved mark, so no row moves
    // and no name gets shorter while the DM writes.
    let clear = room + theme::S * 2. + theme::MIN_TARGET - kit::IconButton::SIZE;
    let mark = kit::measure::icon_width(window, theme::Type::Body, icons::DRAFT) + theme::S;
    let face = root.pages.world.faces.then(|| face(index, item));
    let slot = face
        .as_ref()
        .map_or(gpui::Pixels::ZERO, |_| theme::ICON_SLOT + theme::S);
    let (room, clear) = (room - slot, clear - slot);
    let status = Some(words.status).filter(|status| !status.is_empty());
    let beside = |status: &String| title_width + theme::S + wide(status) + mark <= clear;
    let (status, under) = match status {
        Some(status) if !beside(&status) => (None, Some(status)),
        status => (status, None),
    };
    // On the second line a fault takes precedence, as it does in the accessible name.
    let second = match under {
        Some(_) if second.is_empty() || index.note_faults().of_note(at).is_some() => said,
        Some(status) => format!("{status} · {second}"),
        None => second,
    };
    let row = kit::Row::new(("world-note", id.as_u128() as u64), name)
        // The button of the row covers words that `…` can cut, and never the status at the end.
        .only_words(status.is_none())
        .selected(selected)
        .unsaved(root.app.world_note_marked(id))
        .drags(index.entry_file(at).map(|file| {
            let ghost = kit::drag::Ghost::new(icons::WORLD, words.name.clone());
            (file, ghost)
        }))
        .children(face);
    let room = room
        - status
            .as_deref()
            .map_or(gpui::Pixels::ZERO, |words| wide(words) + theme::S);
    let status = status.map(|words| kit::secondary_text(words).flex_none().ml_auto());
    let plain = terms.is_empty() && words.kept.is_empty();
    // With the details, each second line starts at one edge.
    let short = !root.app.world_page.details() && title_width + wide(&second) <= room;
    if second.is_empty() || plain && short {
        let detail = (!second.is_empty()).then(|| line(&second));
        row.height(theme::Density::Read.row())
            .child(title)
            .children(detail)
            .children(status)
    } else {
        // A status beside the name leaves the whole second line for its detail.
        let title = match status {
            Some(status) => kit::h_flex()
                .min_w_0()
                .gap(theme::S)
                .child(title)
                .child(status),
            None => title,
        };
        row.height(px(40.0))
            .child(kit::list::two_lines(title, line(&second)))
    }
}
