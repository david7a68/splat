//! The list column: the search
//! field, the filter, the two check rows, the notes by group, the notes that cannot be read and
//! the repair drafts. Each group's heading folds it (`kit::FoldHeading`).
//!
//! The list can hold thousands of notes, so it is a virtual list (`kit::Keys::measured`):
//! its rows are data (`Flat`), made again only when what they say changes (a new load of the
//! notes, new search words, a check or repair row), and only the rows in view are laid out. A
//! row reads whether it is chosen from the page when it draws, so a press moves nothing.
mod branches;

use super::{SplatRoot, on_words};
use crate::gui::kit::RowIds as _;
use crate::gui::kit::list::{TreeRow, tree_heading};
use crate::gui::pages::filters;
use crate::gui::{icons, kit, theme};
use crate::lookup::ContentIndex;
use crate::lookup::filters::Query;
use crate::world::page::{Layout, ListRow, Scope, View};
use gpui::{
    AnyElement, App, Context, InteractiveElement, IntoElement, ListAlignment, ListState,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, WeakEntity, Window, div,
    prelude::*, px,
};
use splat::content::creature_filter::Filter;
use std::rc::Rc;

/// One row of the list, as data.
#[derive(Clone, PartialEq)]
enum Flat {
    Nothing(String),
    Check(View, &'static str, String),
    /// The place of a check row that is not shown: no height, no stop for the keys. Each check
    /// row keeps its place, so one that comes or goes moves no other row (`follow_rows`).
    Gap(View),
    Heading {
        key: (u8, String),
        title: String,
        count: usize,
        folder: bool,
        first: bool,
        /// Whether the group is open; None while a search shows every group open.
        open: Option<bool>,
    },
    Note(Rc<ListRowData>),
    BrokenHeading(usize),
    Broken {
        path: String,
        cause: String,
        hover: String,
    },
    DraftHeading(usize),
    Draft(String),
}

impl Flat {
    /// The row's id in the list, for the place the window keeps (`kit::list_place`).
    fn key(&self) -> kit::RowKey {
        match self {
            Self::Nothing(_) => kit::RowKey::of(&"nothing"),
            Self::Check(_, label, _) => kit::RowKey::of(&("check", label)),
            Self::Gap(view) => kit::RowKey::of(&("gap", *view == View::Questions)),
            Self::Heading { title, folder, .. } => kit::RowKey::of(&("heading", title, folder)),
            Self::Note(row) => kit::RowKey::of(&row.id),
            Self::BrokenHeading(_) => kit::RowKey::of(&"broken"),
            Self::Broken { path, .. } => kit::RowKey::of(&("broken", path)),
            Self::DraftHeading(_) => kit::RowKey::of(&"drafts"),
            Self::Draft(path) => kit::RowKey::of(&("draft", path)),
        }
    }
}

/// A note's row words.
#[derive(Clone, PartialEq)]
struct ListRowData {
    id: uuid::Uuid,
    position: usize,
    name: String,
    detail: String,
    depth: usize,
    path: String,
    /// The fault or file that stays beside the match line (`ListRow::kept`).
    kept: String,
    /// The search's words, marked in the name and the match line.
    terms: Rc<Vec<String>>,
    /// The second line with the words around the match in the note's text, read the first time
    /// the row is drawn (`ContentIndex::match_line`): rows are made again for new words, so it
    /// is never stale.
    line: std::cell::OnceCell<Option<(String, Option<crate::world::Passage>)>>,
}

#[cfg(test)]
thread_local! {
    /// Note rows made (`ListRowData::new`), for a check that a fold makes only its group's.
    pub(super) static ROWS_MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl ListRowData {
    fn new(row: ListRow, terms: &Rc<Vec<String>>) -> Self {
        #[cfg(test)]
        ROWS_MADE.with(|made| made.set(made.get() + 1));
        Self {
            id: row.id,
            position: row.position,
            name: row.name,
            detail: row.detail,
            depth: row.depth,
            path: row.path,
            kept: row.kept,
            terms: terms.clone(),
            line: std::cell::OnceCell::new(),
        }
    }

    /// The row's second line: while a search has words, the words around its match in the
    /// note's text after the fault or file the row keeps (`kept`); else its detail (a fault,
    /// dates or status).
    fn excerpt(
        &self,
        index: Option<&ContentIndex>,
    ) -> Option<&(String, Option<crate::world::Passage>)> {
        self.line
            .get_or_init(|| {
                if self.terms.is_empty() {
                    return None;
                }
                let index = index?;
                let position = index.position(self.id)?;
                let excerpt = index.world_excerpt(position, &self.terms, &self.kept);
                let item = &index.items[position];
                let words = &self.terms[0];
                if index.shared_link_name(words) && matches!(item.name_match(words), Some((0, _))) {
                    let mut detail = format!("{} · {}", note_kind(item), self.path);
                    if !self.kept.is_empty() && self.kept != self.path {
                        detail.push_str(&format!(" · {}", self.kept));
                    }
                    let target = excerpt.and_then(|(line, target)| {
                        detail.push_str(&format!(" · {line}"));
                        target
                    });
                    return Some((detail, target));
                }
                let (line, target) = excerpt?;
                Some((
                    match self.kept.as_str() {
                        "" => line,
                        kept => format!("{kept} · {line}"),
                    },
                    target,
                ))
            })
            .as_ref()
    }

    fn second_line(&self, index: Option<&ContentIndex>) -> Option<&str> {
        self.excerpt(index)
            .map(|(words, _)| words.as_str())
            .or((!self.detail.is_empty()).then_some(self.detail.as_str()))
    }
}

/// What the rows were made from: when it is the same, the rows are too.
#[derive(Clone, PartialEq, Default)]
struct Key {
    layout: Layout,
    generation: u64,
    search: String,
    filter: Filter,
    /// The check rows' places, above the notes.
    before: Vec<Flat>,
    /// The unreadable notes and the repair drafts, below them.
    after: Vec<Flat>,
}

/// The measured list and the keyboard see exactly the same rows. A collapsed
/// place keeps its children's data and IDs but gives them no visible row.
#[derive(Clone, Default)]
struct Rows {
    all: Vec<Flat>,
    ids: kit::RowIndex,
    tree: Option<std::cell::RefCell<branches::Branches>>,
}

impl Rows {
    fn new(all: Vec<Flat>, page: &crate::world::page::WorldPage) -> Self {
        Self {
            ids: kit::RowIndex::new(all.iter().map(row_id)),
            tree: page
                .tree_shown()
                .then(|| branches::Branches::new(&all, page).into()),
            all,
        }
    }

    fn len(&self) -> usize {
        self.tree
            .as_ref()
            .map_or_else(|| self.all.len(), |tree| tree.borrow().len())
    }

    fn source(&self, row: usize) -> Option<usize> {
        self.tree
            .as_ref()
            .map_or(Some(row), |tree| tree.borrow_mut().source(row))
    }

    fn visible(&self, at: usize) -> Option<usize> {
        self.tree
            .as_ref()
            .map_or(Some(at), |tree| tree.borrow_mut().visible(at))
    }

    fn get(&self, row: usize) -> Option<&Flat> {
        self.all.get(self.source(row)?)
    }
}

impl kit::RowIds for Rows {
    fn id(&self, row: usize) -> Option<SharedString> {
        self.ids.id(self.source(row)?)
    }

    fn row_of(&self, id: &str) -> Option<usize> {
        self.visible(self.ids.row_of(id)?)
    }
}

/// The list's rows and its virtual state.
pub(super) struct ListCache {
    key: Option<Key>,
    /// The page's fold count the rows were made at (`WorldPage::fold_count`).
    folds: u64,
    rows: Rc<Rows>,
    state: ListState,
    /// The list's keys (`kit::KeyList`): its active row, by the row's note or file.
    keys: kit::KeyList,
}

impl ListCache {
    pub(super) fn copied_title(&self, id: uuid::Uuid) -> bool {
        self.keys
            .copied_row()
            .is_some_and(|key| key == format!("title:{id}"))
    }
}

impl Default for ListCache {
    fn default() -> Self {
        Self {
            key: None,
            folds: 0,
            rows: Rc::default(),
            state: ListState::new(0, ListAlignment::Top, px(400.0)),
            keys: kit::KeyList::default(),
        }
    }
}

/// The rows of checks, unreadable notes and repair drafts: few, so they are made each frame.
fn small_rows(root: &mut SplatRoot, index: &ContentIndex) -> (Vec<Flat>, Vec<Flat>) {
    let page = &mut root.app.world_page;
    let mut before = Vec::new();
    {
        let shown = page.check_rows_shown();
        for view in [View::Questions, View::Problems] {
            before.push(
                shown
                    .iter()
                    .find(|(shown, ..)| *shown == view)
                    .map_or(Flat::Gap(view), |(view, title, detail, _)| {
                        Flat::Check(*view, title, detail.clone())
                    }),
            );
        }
    }
    let mut after = Vec::new();
    let broken = page.broken_rows(index);
    if !broken.is_empty() {
        after.push(Flat::BrokenHeading(broken.len()));
        for (path, cause, hover, _) in broken {
            after.push(Flat::Broken { path, cause, hover });
        }
    }
    let drafts = page.draft_repairs(index);
    if !drafts.is_empty() {
        after.push(Flat::DraftHeading(drafts.len()));
        after.extend(drafts.into_iter().map(Flat::Draft));
    }
    (before, after)
}

/// Before the index reloads, the old rows still give us the order the DM saw.
pub(super) fn after_delete(root: &mut SplatRoot, id: uuid::Uuid) {
    let list = &root.pages.world.list;
    let Some(at) = list.rows.row_of(&id.to_string()) else {
        return;
    };
    let rows = list.rows.clone();
    let next = (at + 1..rows.len())
        .chain((0..at).rev())
        .find_map(|row| match rows.get(row)? {
            Flat::Note(note) => Some((row, note.id)),
            _ => None,
        });
    if let Some((row, id)) = next {
        root.app.world_page.press_note(id);
        keys(rows.len()).set_active(root, row);
    }
}

/// Only the free words can produce a match line or marks in a title.
fn terms(search: &str) -> Rc<Vec<String>> {
    Rc::new(crate::matching::search_terms(
        &Query::parse(search).text,
        true,
    ))
}

/// Group order is useful for browsing, but the best name may be in a later
/// group. Keep the first excerpt for prose searches. Wait for a choice if two
/// files have exactly the requested title or alias.
fn search_row(index: &ContentIndex, rows: &[Flat], search: &str) -> Option<usize> {
    let words = Query::parse(search).text.trim().to_lowercase();
    let mut best = None;
    let mut exact = 0;
    for (row, item) in rows.iter().enumerate() {
        let rank = match item {
            Flat::Note(note) if !words.is_empty() => index.items[note.position]
                .name_match(&words)
                .map_or(u8::MAX, |(tier, _)| tier),
            Flat::Note(_) | Flat::Broken { .. } => u8::MAX,
            _ => continue,
        };
        if rank == 0 {
            exact += 1;
            if exact > 1 {
                return None;
            }
        }
        if best.is_none_or(|(tier, _)| rank < tier) {
            best = Some((rank, row));
        }
    }
    best.map(|(_, row)| row)
}

/// The list column.
pub(super) fn render(
    root: &mut SplatRoot,
    index: &ContentIndex,
    width: gpui::Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    // A note opened by any way in shows its row: the filter lets it in, its group opens.
    root.pages.world.list.keys.retain_copy(|id, link| {
        uuid::Uuid::parse_str(id.strip_prefix("title:").unwrap_or(id))
            .ok()
            .and_then(|id| index.position(id))
            .is_some_and(|position| index.link_to(position) == link)
    });
    let reveal = root.app.world_page.take_reveal(index);
    let changes = root.app.world_page.take_branch_changes();
    let (before, after) = small_rows(root, index);
    let page = &root.app.world_page;
    let layout = page.layout();
    let key = Key {
        layout,
        generation: index.generation(),
        search: page.search().to_owned(),
        filter: page.filter(),
        before: before.clone(),
        after: after.clone(),
    };
    let place = kit::PlaceKey::new("world-list", root.app.campaigns.active_id())
        .view(&(layout, page.search()));
    let folds = page.fold_count();
    // A patch of the index changed some notes only (`ContentIndex::changed_since`): with no
    // words and no filter, their rows and the check rows change in place.
    let query_changed = root.pages.world.list.key.as_ref().is_none_or(|old| {
        old.search != key.search || old.layout != layout || old.filter != key.filter
    });
    let changed = root.pages.world.list.key.as_ref().and_then(|old| {
        let only_notes = old.layout == layout
            && layout.stable_groups(index, old.generation)
            && old.search.trim().is_empty()
            && old.filter.is_empty()
            && old.search == key.search
            && old.filter == key.filter
            && old.after == key.after
            && old.before.len() == key.before.len()
            && root.pages.world.list.folds == folds;
        only_notes
            .then(|| index.changed_since(old.generation))
            .flatten()
    });
    if let Some(changed) = changed {
        follow_rows(&mut root.pages.world.list, index, changed, &key.before);
        root.pages.world.list.key = Some(key.clone());
    }
    let same = root.pages.world.list.key.as_ref() == Some(&key);
    if same {
        let cache = &mut root.pages.world.list;
        if cache.folds != folds || !changes.is_empty() {
            if let Some(tree) = &cache.rows.tree {
                tree.borrow_mut().update(
                    &cache.rows,
                    &root.app.world_page,
                    changes,
                    &cache.state,
                    &mut root.pages.lists,
                    &place,
                );
                cache.folds = folds;
            } else if cache.folds != folds {
                refold(root, index);
            }
        }
    } else {
        // The splice below moves the list to its top: its kept place comes back.
        root.pages.lists.rebuilt(&place);
        let cache = &mut root.pages.world.list;
        let searching = !key.search.trim().is_empty();
        let terms = terms(&key.search);
        let groups = root.app.world_page.list_groups(index);
        let mut rows = before;
        if groups.is_empty()
            && (after.is_empty() || searching || !key.filter.is_empty() || layout.stories())
        {
            rows.push(Flat::Nothing(if searching {
                filters::empty(&key.search, Some(index), "notes")
            } else if !key.filter.is_empty() {
                crate::design::no_matches!("notes", "Clear the filters to see all notes.")
                    .to_owned()
            } else {
                match layout {
                    Layout::Storylines => "No storylines yet.",
                    Layout::Reminders => "No reminders yet.",
                    Layout::Directory(Some(_)) => "No notes in this place.",
                    _ => "No world notes yet.",
                }
                .to_owned()
            }));
        }
        for (at, group) in groups.into_iter().enumerate() {
            let open = (!searching).then(|| !root.app.world_page.folded(&group.key));
            if group.show_heading {
                rows.push(Flat::Heading {
                    key: group.key,
                    title: group.title,
                    count: group.count,
                    folder: group.folder,
                    first: at == 0,
                    open,
                });
            }
            rows.extend(
                group
                    .rows
                    .into_iter()
                    .map(|row| Flat::Note(Rc::new(ListRowData::new(row, &terms)))),
            );
        }
        rows.extend(after);
        let old = cache.state.item_count();
        cache.rows = Rc::new(Rows::new(rows, &root.app.world_page));
        cache.state.splice(0..old, cache.rows.len());
        cache.key = Some(key);
        cache.folds = folds;
    }
    let rows = root.pages.world.list.rows.clone();
    let state = root.pages.world.list.state.clone();
    // The list's place in the window, by the row at its top: a change to the notes keeps it.
    // It comes first; a note opened by a way in then moves the list to its row.
    root.pages
        .lists
        .keep(&place, &state, rows.len(), |at| rows.get(at).map(Flat::key));
    if let Some(id) = reveal
        && let Some(at) = root.pages.world.list.rows.row_of(&id.to_string())
    {
        // A new or restored note can move the old keyboard row. Follow the
        // requested note before the list follows that old row on layout.
        let keys = keys(rows.len());
        if keys.active(root).is_some() {
            keys.set_active(root, at);
        } else {
            state.scroll_to_reveal_item(at);
        }
    }
    if query_changed {
        root.pages.world.list.keys.reset();
    }
    let search = root.app.world_page.search();
    if !search.trim().is_empty()
        && (query_changed || !same && root.pages.world.list.keys.suggested())
    {
        if query_changed {
            state.scroll_to(gpui::ListOffset {
                item_ix: 0,
                offset_in_item: px(0.0),
            });
        }
        let first = search_row(index, &rows.all, search);
        // The first note is already visible below the checks. A reveal before
        // layout would put that row at the top and hide them.
        let reveal = first.is_some_and(|at| {
            rows.all[..at]
                .iter()
                .any(|row| matches!(row, Flat::Note(_) | Flat::Broken { .. }))
        });
        keys(rows.len()).suggest(root, first, reveal);
    }
    let entity = cx.entity().downgrade();
    let search = root.app.world_page.search().to_owned();
    let filter = root.app.world_page.filter();
    // The choices are read from the index's facts only while the menu is open.
    let filter_bar = kit::FilterBar::new(
        "world-filter",
        &filter,
        || index.world_choices(),
        window,
        cx,
    )
    .facts(splat::content::creature_filter::Filtered::World.facets())
    .entries("notes")
    .on_change(cx.listener(|root: &mut SplatRoot, filter: &Filter, _, cx| {
        root.app.world_page.set_filter(filter.clone());
        cx.notify();
    }));
    let page = &root.app.world_page;
    let open = page
        .selected()
        .filter(|&id| page.row_selected(id))
        .map(|id| id.to_string());
    let scoped =
        matches!(layout, Layout::Directory(Some(scope)) if Some(scope.place) != page.selected());
    let outside = (!search.trim().is_empty() || scoped || !filter.is_empty() || layout.stories())
        && open
            .as_ref()
            .is_some_and(|id| root.pages.world.list.rows.row_of(id).is_none());
    let filter_bar = if outside {
        filter_bar.below(
            kit::wrapping_row()
                .gap(theme::XS)
                .when(filter.is_empty(), |row| {
                    row.child(kit::secondary_text("Outside these results"))
                })
                .child(
                    kit::Link::new("world-show-in-list", "Show in list")
                        .on_click(kit::clicked(cx, |root| root.app.world_page.show_in_list())),
                ),
        )
    } else {
        filter_bar
    };
    let keys = keys(rows.len()).start_at(open);
    let keys = if page.tree_shown() {
        keys.tree(tree_node, |root, at, open| {
            if let Some(Flat::Note(note)) = root.pages.world.list.rows.get(at) {
                root.app.world_page.set_place_open(note.id, open);
            }
        })
    } else {
        keys
    };
    let tools = match layout {
        Layout::Storylines | Layout::Reminders => kit::Segmented::new(
            "world-stories",
            ["Journal", "Reminders"],
            usize::from(layout == Layout::Reminders),
        )
        .small()
        .on_select(kit::on_edit(cx, |root, at: &usize| {
            if let Some(index) = root.app.lookup.index() {
                root.app.world_page.show_stories(
                    if *at == 0 {
                        Layout::Storylines
                    } else {
                        Layout::Reminders
                    },
                    &index,
                );
            }
        }))
        .into_any_element(),
        Layout::Directory(scope) => {
            let mut bar = kit::wrapping_row().gap(theme::XS);
            if let Some(scope) = scope {
                let place = index
                    .position(scope.place)
                    .map_or_else(|| "Missing place".into(), |at| index.shown_name(at));
                bar = bar
                    .child(kit::secondary_text(place))
                    .child(
                        kit::Button::quiet("world-everywhere", "Show all places").on_click(
                            kit::clicked(cx, |root| {
                                root.app.world_page.show_list(Layout::Directory(None))
                            }),
                        ),
                    )
                    .child(
                        kit::Checkbox::new(
                            "world-nested",
                            "Include nested locations",
                            scope.nested,
                        )
                        .on_click(kit::clicked(cx, move |root| {
                            root.app.world_page.show_list(Layout::Directory(Some(Scope {
                                nested: !scope.nested,
                                ..scope
                            })))
                        })),
                    );
            } else if let Some(place) = page.selected().filter(|&id| index.has_contents(id)) {
                bar = bar.child(kit::button::line([kit::Button::quiet(
                    "world-here",
                    "Only here",
                )
                .on_click(kit::clicked(cx, move |root| {
                    root.app.world_page.show_list(Layout::Directory(Some(Scope {
                        place,
                        nested: false,
                    })))
                }))]));
            }
            bar.into_any_element()
        }
        _ => kit::Segmented::new(
            "world-group",
            ["Places", "Types"],
            usize::from(layout == Layout::Types),
        )
        .small()
        .on_select(kit::on_edit(cx, |root, at: &usize| {
            root.app.world_page.show_list(if *at == 0 {
                Layout::Places
            } else {
                Layout::Types
            })
        }))
        .into_any_element(),
    };
    let field = kit::TextField::new("world-search", search)
        .search()
        .clearable("world-search-clear", "Clear world search")
        .placeholder("Find a note…")
        .name("Search the world")
        .on_change(on_words(cx, |root, words| {
            root.app.world_page.set_search(words);
        }));
    let (search, filter_bar) = filters::world(
        field,
        filter_bar,
        &keys,
        width - kit::ListDetail::LIST_GUTTER,
        window,
        cx,
    );
    let create = root
        .app
        .world_page
        .search_name(index)
        .map(str::to_owned)
        .map(|name| {
            kit::button::flush_line([kit::Button::quiet(
                "world-search-new",
                format!("Create “{name}”…"),
            )
            .on_click(kit::clicked(cx, move |root| {
                if let Some(index) = root.app.lookup.index()
                    && root.app.world_page.search_name(&index) == Some(name.as_str())
                {
                    root.app.world_page.press_new("note", Some(&index));
                }
            }))])
        });
    // Opening Lookup can shrink the column below its requested width. Measure inside
    // the gutter before the virtual list builds this frame's rows in prepaint.
    let row_width = Rc::new(std::cell::Cell::new(gpui::Pixels::ZERO));
    let measured = row_width.clone();
    kit::v_flex()
        .size_full()
        .child(kit::on_prepaint(move |bounds, _, _| {
            measured.set(kit::KeyList::menu_row_width(bounds.size.width));
        }))
        .child(div().pb(theme::XS).child(search))
        .child(div().pb(theme::XS).child(filter_bar.beside(tools)))
        .children(create)
        .when_some(
            root.app.world_page.widened().map(str::to_owned),
            |column, name| {
                column.child(
                    kit::text(
                        theme::Type::Small,
                        theme::colors().muted,
                        format!("Filter widened to show {name}."),
                    )
                    .pb(theme::XS),
                )
            },
        )
        .child(div().flex_1().min_h_0().child({
            let row_keys = keys.clone();
            keys.measured(
                "world-list",
                "Notes",
                root,
                &state,
                move |at, window, cx| {
                    row(
                        rows.get(at).expect("a visible row"),
                        at,
                        (&entity, &row_keys),
                        (window, row_width.get()),
                        cx,
                    )
                },
                cx,
            )
        }))
        .into_any_element()
}

/// The rows after a patch of the index that changed the notes at `changed` only. A patch keeps
/// each note's group and its order in it (`ContentIndex::follow_step`), so each changed note's
/// row is made again where it is, and each check row takes its own place (`Flat::Gap`): no work
/// here grows with the notes.
fn follow_rows(cache: &mut ListCache, index: &ContentIndex, changed: &[usize], before: &[Flat]) {
    let rows = Rc::make_mut(&mut cache.rows);
    let state = &cache.state;
    let remake = |at: usize, made: Flat, rows: &mut Rows| {
        if rows.all[at] != made {
            rows.ids.set(at, row_id(&made));
            rows.all[at] = made;
            if let Some(row) = rows.visible(at) {
                state.splice(row..row + 1, 1);
            }
        }
    };
    for (at, made) in before.iter().enumerate() {
        remake(at, made.clone(), rows);
    }
    let terms = Rc::new(Vec::new());
    for &position in changed {
        let id = index.items[position].entry.id.to_string();
        // Patch hidden children too. They keep their rows until the branch reopens.
        let Some(at) = rows.ids.row_of(&id) else {
            continue;
        };
        let Flat::Note(old) = &rows.all[at] else {
            continue;
        };
        let row = crate::world::page::list_row(index, position, old.depth);
        remake(at, Flat::Note(Rc::new(ListRowData::new(row, &terms))), rows);
    }
}

/// In a flat list, only an opening group's rows need to be made.
fn refold(root: &mut SplatRoot, index: &ContentIndex) {
    let cache = &mut root.pages.world.list;
    let page = &mut root.app.world_page;
    let terms = terms(page.search());
    let mut rows = std::mem::take(&mut Rc::make_mut(&mut cache.rows).all);
    let mut at = 0;
    while at < rows.len() {
        let Flat::Heading {
            key,
            open: Some(open),
            ..
        } = &rows[at]
        else {
            at += 1;
            continue;
        };
        let now = !page.folded(key);
        if now == *open {
            at += 1;
            continue;
        }
        let key = key.clone();
        if let Flat::Heading { open, .. } = &mut rows[at] {
            *open = Some(now);
        }
        let from = at + 1;
        let to = from
            + rows[from..]
                .iter()
                .take_while(|row| matches!(row, Flat::Note(_)))
                .count();
        let made: Vec<Flat> = if now {
            page.group_rows(index, &key)
                .into_iter()
                .map(|row| Flat::Note(Rc::new(ListRowData::new(row, &terms))))
                .collect()
        } else {
            Vec::new()
        };
        cache.state.splice(from..to, made.len());
        // The heading takes part in the state's splice: its height may change with its caret.
        cache.state.splice(at..at + 1, 1);
        at = from + made.len();
        rows.splice(from..to, made);
    }
    cache.rows = Rc::new(Rows::new(rows, page));
    cache.folds = page.fold_count();
}

/// The list's rows as the keys see them: a note, a check row, a file that cannot be read and
/// a repair draft are each a stop, known by its note or file; a heading is not.
fn row_id(flat: &Flat) -> Option<SharedString> {
    match flat {
        Flat::Check(_, title, _) => Some(format!("check:{title}").into()),
        Flat::Note(note) => Some(note.id.to_string().into()),
        Flat::Broken { path, .. } => Some(format!("broken:{path}").into()),
        Flat::Draft(path) => Some(format!("draft:{path}").into()),
        Flat::Nothing(_)
        | Flat::Gap(_)
        | Flat::Heading { .. }
        | Flat::BrokenHeading(_)
        | Flat::DraftHeading(_) => None,
    }
}

/// The same branches are available to the pointer and the arrow keys.
fn branch(root: &SplatRoot, index: &ContentIndex, note: &ListRowData) -> Option<bool> {
    (index.has_contents(note.id) && !index.in_place_loop(note.id))
        .then(|| root.app.world_page.place_open(note.id))
}

fn tree_node(root: &SplatRoot, at: usize) -> Option<kit::key_list::TreeNode> {
    let list = &root.pages.world.list;
    let Flat::Note(note) = list.rows.get(at)? else {
        return None;
    };
    let index = root.app.lookup.index()?;
    if !root.app.world_page.in_place_tree(&index, note.position) {
        return None;
    }
    // A place in a loop is a root even though the note has a parent link.
    let parent = if note.depth == 0 {
        None
    } else {
        index
            .place_of(note.id)
            .and_then(|parent| list.rows.row_of(&index.items[parent].entry.id.to_string()))
    };
    Some(kit::key_list::TreeNode {
        parent,
        open: branch(root, &index, note),
    })
}

pub(super) fn copy_title(root: &mut SplatRoot, id: uuid::Uuid, window: &mut Window, cx: &mut App) {
    copy_link(root, id, format!("title:{id}"), window, cx);
}

fn copy_link(
    root: &mut SplatRoot,
    id: uuid::Uuid,
    owner: String,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some((_, index)) = super::world(root)
        && let Some(position) = index.position(id)
    {
        root.pages
            .world
            .list
            .keys
            .copy_link(owner.into(), index.link_to(position), window, cx);
    }
}

/// The list's keys (`kit::Keys`): Up and Down move over the rows (headings are no stop), Enter
/// opens the row as a press does. A note's row copies its `[[link]]` on Ctrl+C and opens in
/// Lookup on Ctrl+click or a middle click. Its menu also offers Rename and Delete.
fn keys(count: usize) -> kit::Keys<SplatRoot> {
    let rows = |root: &mut SplatRoot| root.pages.world.list.rows.clone();
    kit::Keys::new(
        count,
        10,
        |root: &mut SplatRoot| &mut root.pages.world.list.keys,
        move |root: &mut SplatRoot, at, _, cx| {
            let Some(flat) = rows(root).get(at).cloned() else {
                return;
            };
            let Some((campaign, index)) = super::world(root) else {
                return;
            };
            let page = &mut root.app.world_page;
            match flat {
                Flat::Check(view, ..) => page.press_check_row(view),
                Flat::Note(note) => {
                    let target = note.excerpt(Some(&index)).and_then(|(_, to)| to.clone());
                    page.open_passage(note.id, target);
                }
                Flat::Broken { path, .. } | Flat::Draft(path) => {
                    page.press_repair(&campaign, &path);
                }
                _ => return,
            }
            cx.notify();
        },
    )
    .row_menus(
        |root: &mut SplatRoot| root.pages.world.list.rows.clone(),
        |id| id.parse::<uuid::Uuid>().ok(),
        |root: &mut SplatRoot, id| {
            if super::world(root).is_none_or(|(_, index)| index.position(id).is_none()) {
                return Vec::new();
            }
            let mut rows = vec![
                kit::RowCommand::keyed(
                    kit::RowAction::CopyLink,
                    "Copy link",
                    move |root: &mut SplatRoot, window, cx| {
                        copy_link(root, id, id.to_string(), window, cx);
                    },
                ),
                kit::RowCommand::keyed(
                    kit::RowAction::Beside,
                    "Open in Lookup",
                    move |root: &mut SplatRoot, _, cx| {
                        root.app.open_in_lookup(id);
                        cx.notify();
                    },
                ),
            ];
            super::files::commands(root, id, &mut rows);
            rows
        },
    )
}

/// One row, laid out when it is in view.
fn row(
    flat: &Flat,
    at: usize,
    (entity, keys): (&WeakEntity<SplatRoot>, &kit::Keys<SplatRoot>),
    (window, row_width): (&Window, gpui::Pixels),
    cx: &mut App,
) -> AnyElement {
    let c = theme::colors();
    let page = entity
        .upgrade()
        .map(|root| root.read(cx).app.world_page.view());
    match flat {
        Flat::Nothing(message) => kit::text(theme::Type::Body, c.muted, message.clone())
            .py(theme::XS)
            .into_any_element(),
        Flat::Gap(_) => div().into_any_element(),
        Flat::Check(view, title, detail) => {
            let open = page == Some(*view);
            kit::two_line_row(("world-check", at), *title, detail.clone(), open)
                .bind(keys, at, entity.clone())
                .height(px(40.0))
                .into_any_element()
        }
        Flat::Heading {
            key,
            title,
            count,
            folder,
            first,
            open,
        } => {
            let open = open.and_then(|_| {
                entity
                    .upgrade()
                    .map(|root| !root.read(cx).app.world_page.folded(key))
            });
            heading((key, title, *count), (*folder, *first, open), at, entity)
        }
        Flat::Note(note) => {
            let root = entity.upgrade();
            let root = root.as_ref().map(|root| root.read(cx));
            let selected = root.is_some_and(|root| root.app.world_page.row_selected(note.id));
            let unsaved = root.is_some_and(|root| {
                root.app.world_note_unsaved(note.id) || root.app.world_page.has_name_draft(note.id)
            });
            let index = root.and_then(|root| root.app.lookup.index());
            let tree_row = if let Some(root) = root
                && let Some(index) = index.as_deref()
                && root.app.world_page.in_place_tree(index, note.position)
            {
                let fold = branch(root, index, note).map(|open| {
                    let id = note.id;
                    let target = entity.clone();
                    let action = if open { "Collapse" } else { "Expand" };
                    kit::FoldHeading::new(
                        ("world-branch", id.as_u128() as u64),
                        format!("{action} {}", note.name),
                        open,
                    )
                    .on_toggle(move |open, _, cx| {
                        let _ = target.update(cx, |root, cx| {
                            root.app.world_page.set_place_open(id, *open);
                            cx.notify();
                        });
                    })
                });
                TreeRow::Fold(fold)
            } else {
                TreeRow::Plain
            };
            let directory = root
                .is_some_and(|root| matches!(root.app.world_page.layout(), Layout::Directory(_)));
            let row = tree_row.show(row_width, note.depth, |width| {
                note_row(
                    note,
                    (window, kit::Row::title_detail_width(width)),
                    (selected, unsaved, directory),
                    index.as_deref(),
                )
                .bind(keys, at, entity.clone())
            });
            div()
                .id(("world-note-place", note.id.as_u128() as u64))
                .tooltip(kit::tooltip::tip(SharedString::from(note.path.clone())))
                .child(row)
                .into_any_element()
        }
        Flat::BrokenHeading(count) => tree_heading("Cannot be read", *count, false, None),
        Flat::Broken { path, cause, hover } => {
            let open = entity
                .upgrade()
                .is_some_and(|root| root.read(cx).app.world_page.repair_open(path));
            broken_row(at, path, cause, hover, open, (entity, keys))
        }
        Flat::DraftHeading(count) => tree_heading("Repair drafts", *count, false, None),
        Flat::Draft(path) => {
            kit::two_line_row(("world-draft", at), path.clone(), "Unsaved repair", false)
                .bind(keys, at, entity.clone())
                .height(px(40.0))
                .into_any_element()
        }
    }
}

/// A group's heading: a folder's (its icon, the folder's words and its count, muted `Small`) or a
/// type's (`Label` capitals and its count). With no search it folds the group (`FoldHeading`).
fn heading(
    (key, title, count): (&(u8, String), &str, usize),
    (folder, first, open): (bool, bool, Option<bool>),
    at: usize,
    entity: &WeakEntity<SplatRoot>,
) -> AnyElement {
    let words = if folder {
        crate::design::FolderGroup::of_path(title).words()
    } else {
        title.to_owned()
    };
    let fold = open.map(|open| {
        let key = key.clone();
        let entity = entity.clone();
        kit::FoldHeading::new(("world-fold", at), format!("{words} {count}"), open).on_toggle(
            move |open, _, cx| {
                let _ = entity.update(cx, |root, cx| {
                    root.app.world_page.set_folded(&key, *open);
                    cx.notify();
                });
            },
        )
    });
    tree_heading(words, count, first, fold)
}

fn note_kind(item: &crate::lookup::Item) -> String {
    if item.is_world_note() {
        "Note".to_owned()
    } else {
        crate::world::type_label(&crate::world::world_type(&item.entry))
    }
}

/// A note's row: its name, and under it a muted second line: while a search has words, the words
/// around the match in the note's text (`ListRowData::second_line`), else its detail, whose
/// warning mark has the warning's colour. The search's words are marked (`kit::marked`). A row
/// with no second line is one `Read` row tall.
fn note_row(
    note: &ListRowData,
    (window, room): (&Window, gpui::Pixels),
    (selected, unsaved, directory): (bool, bool, bool),
    index: Option<&ContentIndex>,
) -> kit::Row {
    let id = note.id;
    let second = note.second_line(index).map(str::to_owned);
    let name = format!("{} · {}", note.name, second.as_deref().unwrap_or_default());
    let title = kit::list::title(note.name.clone(), selected, &note.terms);
    let row = kit::Row::new(("world-note", id.as_u128() as u64), name)
        .selected(selected)
        .unsaved(unsaved);
    if let Some(index) = index.filter(|_| directory) {
        let item = &index.items[note.position];
        let kind = note_kind(item);
        let place = index
            .place_of(id)
            .map_or_else(|| "No place".into(), |at| index.shown_name(at));
        let detail = second
            .filter(|_| !note.terms.is_empty() || !note.kept.is_empty())
            .unwrap_or_else(|| item.summary().to_owned());
        row.grows().child(
            kit::list::two_lines(
                title,
                kit::secondary_text(format!("{place} · {kind}")).truncate(),
            )
            .py(theme::XS)
            .when(!detail.is_empty(), |row| {
                row.child(marked_line(&detail, &note.terms))
            }),
        )
    } else {
        match second {
            None => row.height(theme::Density::Read.row()).child(title),
            // Use the selected type and allow for an unsaved mark even on a clean row.
            // Neither moving the selection nor typing then changes the row's height.
            Some(detail)
                if note.terms.is_empty()
                    && note.kept.is_empty()
                    && kit::measure::width(window, theme::Type::Strong, &note.name)
                        + kit::measure::width(window, theme::Type::Small, &detail)
                        <= room =>
            {
                row.height(theme::Density::Read.row())
                    .child(title)
                    .child(marked_line(&detail, &note.terms))
            }
            Some(second) => row.height(px(40.0)).child(kit::list::two_lines(
                title,
                marked_line(&second, &note.terms),
            )),
        }
    }
}

/// A second line: a leading warning mark in the warning colour, the words muted with the search's
/// words marked, cut to one line.
fn marked_line(detail: &str, terms: &[String]) -> impl IntoElement {
    kit::list::detail(detail, |words, color| {
        kit::marked(theme::Type::Small, color, words.to_owned(), terms)
    })
}

/// A note that cannot be read: its path whole (it wraps), and under it the error mark and its
/// cause, each wrapped line at the cause's first word. The whole cause on hover.
fn broken_row(
    at: usize,
    path: &str,
    cause: &str,
    hover: &str,
    open: bool,
    (entity, keys): (&WeakEntity<SplatRoot>, &kit::Keys<SplatRoot>),
) -> AnyElement {
    let c = theme::colors();
    div()
        .id(("world-broken-place", at))
        .tooltip(kit::tooltip::tip(SharedString::from(hover.to_owned())))
        .child(
            kit::Row::new(("world-broken", at), format!("{path} · {cause}"))
                .height(px(40.0))
                .grows()
                .bind(keys, at, entity.clone())
                .selected(open)
                .child(
                    kit::v_flex()
                        .min_w_0()
                        .flex_1()
                        .py(theme::XS)
                        .child(kit::text(
                            if open {
                                theme::Type::Strong
                            } else {
                                theme::Type::Body
                            },
                            c.text,
                            path.to_owned(),
                        ))
                        .child(
                            kit::flex_row()
                                .items_start()
                                .gap(theme::XS)
                                .child(kit::icon(icons::ERROR, theme::Type::Small, c.result.error))
                                .child(kit::secondary_text(cause.to_owned()).flex_1().min_w_0()),
                        ),
                ),
        )
        .into_any_element()
}
