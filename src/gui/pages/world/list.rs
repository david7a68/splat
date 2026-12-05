//! The list column: the search
//! field, the two check rows, the notes by group, the notes that cannot be read and the repair
//! drafts.
//!
//! The list can hold thousands of notes, so it is a virtual list (`kit::measured_column`):
//! its rows are data (`Flat`), made again only when what they say changes (a new load of the
//! notes, new search words, a check or repair row), and only the rows in view are laid out. A
//! row reads whether it is chosen from the page when it draws, so a press moves nothing.
use super::{SplatRoot, on_words};
use crate::gui::{icons, kit, theme};
use crate::lookup::ContentIndex;
use crate::world::page::{ListRow, View};
use gpui::{
    AnyElement, App, Context, InteractiveElement, IntoElement, ListAlignment, ListState,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, WeakEntity, Window, div,
    prelude::*, px,
};
use std::rc::Rc;

/// One row of the list, as data.
#[derive(Clone, PartialEq)]
enum Flat {
    Nothing,
    Check(View, &'static str, String),
    Heading {
        title: String,
        count: usize,
        folder: bool,
        first: bool,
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
            Self::Nothing => kit::RowKey::of(&"nothing"),
            Self::Check(_, label, _) => kit::RowKey::of(&("check", label)),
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
    name: String,
    detail: String,
    depth: usize,
    path: String,
}

impl From<ListRow> for ListRowData {
    fn from(row: ListRow) -> Self {
        Self {
            id: row.id,
            name: row.name,
            detail: row.detail,
            depth: row.depth,
            path: row.path,
        }
    }
}

/// What the rows were made from: when it is the same, the rows are too.
#[derive(Clone, PartialEq, Default)]
struct Key {
    generation: u64,
    search: String,
    small: Vec<Flat>,
}

/// The list's rows and its virtual state.
pub(super) struct ListCache {
    key: Option<Key>,
    rows: Rc<Vec<Flat>>,
    /// The rows by their notes and files (`row_id`), built with the rows.
    index: Rc<kit::RowIndex>,
    state: ListState,
    /// The list's keys (`kit::KeyList`): its active row, by the row's note or file.
    keys: kit::KeyList,
}

impl Default for ListCache {
    fn default() -> Self {
        Self {
            key: None,
            rows: Rc::new(Vec::new()),
            index: Rc::default(),
            state: ListState::new(0, ListAlignment::Top, px(400.0)),
            keys: kit::KeyList::default(),
        }
    }
}

/// The rows of checks, unreadable notes and repair drafts: few, so they are made each frame.
fn small_rows(root: &mut SplatRoot, index: &ContentIndex) -> (Vec<Flat>, Vec<Flat>) {
    let page = &mut root.app.world_page;
    let mut before = Vec::new();
    if page.search().trim().is_empty() {
        for (view, title, detail, _) in page.check_rows_shown() {
            before.push(Flat::Check(view, title, detail));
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

/// The list column.
pub(super) fn render(
    root: &mut SplatRoot,
    index: &ContentIndex,
    _window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let (before, after) = small_rows(root, index);
    let key = Key {
        generation: index.generation(),
        search: root.app.world_page.search().to_owned(),
        small: before.iter().chain(&after).cloned().collect(),
    };
    let place = kit::PlaceKey::new("world-list", root.app.campaigns.active_id())
        .view(&root.app.world_page.search());
    let cache = &mut root.pages.world.list;
    if cache.key.as_ref() != Some(&key) {
        // The splice below moves the list to its top: its kept place comes back.
        root.pages.lists.rebuilt(&place);
        let groups = root.app.world_page.list_groups(index);
        let mut rows = before;
        if groups.is_empty() && index.broken_world.is_empty() {
            rows.push(Flat::Nothing);
        }
        for (at, group) in groups.into_iter().enumerate() {
            rows.push(Flat::Heading {
                title: group.title,
                count: group.rows.len(),
                folder: group.folder,
                first: at == 0,
            });
            rows.extend(
                group
                    .rows
                    .into_iter()
                    .map(|row| Flat::Note(Rc::new(row.into()))),
            );
        }
        rows.extend(after);
        let old = cache.state.item_count();
        cache.state.splice(0..old, rows.len());
        cache.index = Rc::new(kit::RowIndex::new(rows.iter().map(row_id)));
        cache.rows = Rc::new(rows);
        cache.key = Some(key);
    }
    let rows = cache.rows.clone();
    let state = cache.state.clone();
    // The list's place in the window, by the row at its top: a change to the notes keeps it.
    root.pages
        .lists
        .keep(&place, &state, rows.len(), |at| rows.get(at).map(Flat::key));
    let entity = cx.entity().downgrade();
    let search = root.app.world_page.search().to_owned();
    let page = &root.app.world_page;
    let open = page
        .selected()
        .filter(|&id| page.row_selected(id))
        .map(|id| id.to_string());
    let keys = keys(rows.len()).start_at(open);
    div()
        .flex()
        .flex_col()
        .size_full()
        .child(
            // Clear beside the field while it holds words, as in Library and Lookup.
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme::S)
                .pb(theme::XS)
                .child(div().flex_1().min_w_0().child({
                    let field = kit::TextField::new("world-search", search.clone())
                        .search()
                        .placeholder("Find a note")
                        .name("Search the world")
                        .on_change(on_words(cx, |root, words| {
                            root.app.world_page.set_search(words);
                        }));
                    // Escape clears the words first; in an empty field it is the window's
                    // (it closes Lookup).
                    let field = if search.is_empty() {
                        field
                    } else {
                        field.on_escape(super::on_key(cx, |root, _, _, _, _| {
                            root.app.world_page.set_search("");
                        }))
                    };
                    // Down from the search goes into the list (`kit::Keys`).
                    keys.field(field, cx)
                }))
                .when(!search.is_empty(), |line| {
                    line.child(kit::Button::quiet("world-search-clear", "Clear").on_click(
                        cx.listener(|root: &mut SplatRoot, _, _, cx| {
                            root.app.world_page.set_search("");
                            cx.notify();
                        }),
                    ))
                }),
        )
        .child(div().flex_1().min_h_0().child({
            let row_keys = keys.clone();
            keys.measured(
                "world-list",
                "Notes",
                root,
                &state,
                move |at, _, cx| row(&rows[at], at, (&entity, &row_keys), cx),
                cx,
            )
        }))
        .into_any_element()
}

/// The list's rows as the keys see them: a note, a check row, a file that cannot be read and
/// a repair draft are each a stop, known by its note or file; a heading is not.
fn row_id(flat: &Flat) -> Option<SharedString> {
    match flat {
        Flat::Check(_, title, _) => Some(format!("check:{title}").into()),
        Flat::Note(note) => Some(note.id.to_string().into()),
        Flat::Broken { path, .. } => Some(format!("broken:{path}").into()),
        Flat::Draft(path) => Some(format!("draft:{path}").into()),
        Flat::Nothing | Flat::Heading { .. } | Flat::BrokenHeading(_) | Flat::DraftHeading(_) => {
            None
        }
    }
}

/// The list's keys (`kit::Keys`): Up and Down move over the rows (headings are no stop), Enter
/// opens the row as a press does. A note's row copies its `[[link]]` on Ctrl+C and opens in
/// Lookup on Ctrl+click or a middle click; its menu (Shift+F10, right-click) lists both.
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
            let Some((campaign, _)) = super::world(root) else {
                return;
            };
            let page = &mut root.app.world_page;
            match flat {
                Flat::Check(view, ..) => page.press_check_row(view),
                Flat::Note(note) => page.press_note(note.id),
                Flat::Broken { path, .. } | Flat::Draft(path) => {
                    page.press_repair(&campaign, &path);
                }
                _ => return,
            }
            cx.notify();
        },
    )
    .rows(
        |root: &mut SplatRoot| root.pages.world.list.index.clone(),
        |root: &mut SplatRoot, id| {
            // Only a note has commands: a check row, an unreadable file and a draft have none.
            let Ok(id) = id.parse::<uuid::Uuid>() else {
                return Vec::new();
            };
            if super::world(root).is_none_or(|(_, index)| index.position(id).is_none()) {
                return Vec::new();
            }
            vec![
                kit::RowCommand::keyed(
                    kit::RowAction::CopyLink,
                    "Copy link",
                    move |root: &mut SplatRoot, _, cx| {
                        let Some((_, index)) = super::world(root) else {
                            return;
                        };
                        if let Some(position) = index.position(id) {
                            let link = index.link_to(position);
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(link));
                        }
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
            ]
        },
    )
}

/// A press on row `at`: what Enter does to it (`keys`), and the row has the keyboard's place.
fn press(
    entity: &WeakEntity<SplatRoot>,
    keys: &kit::Keys<SplatRoot>,
    at: usize,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
    let (entity, keys) = (entity.clone(), keys.clone());
    move |_, window, cx| {
        let _ = entity.update(cx, |root, cx| keys.act(root, at, window, cx));
    }
}

/// One row, laid out when it is in view.
fn row(
    flat: &Flat,
    at: usize,
    (entity, keys): (&WeakEntity<SplatRoot>, &kit::Keys<SplatRoot>),
    cx: &mut App,
) -> AnyElement {
    let c = theme::colors();
    let page = entity
        .upgrade()
        .map(|root| root.read(cx).app.world_page.view());
    match flat {
        Flat::Nothing => kit::text(theme::Type::Body, c.muted, "Nothing here matches.")
            .py(theme::XS)
            .into_any_element(),
        Flat::Check(view, title, detail) => {
            let view = *view;
            let open = page == Some(view);
            kit::two_line_row(("world-check", at), *title, detail.clone(), open)
                .listed()
                .height(px(40.0))
                .on_click(press(entity, keys, at))
                .into_any_element()
        }
        Flat::Heading {
            title,
            count,
            folder,
            first,
        } => {
            if *folder {
                // A folder's heading: its icon, the folder's words and its count, muted `Small`.
                let words = crate::design::FolderGroup::of_path(title).words();
                div()
                    .pt(if *first { theme::XS } else { theme::L })
                    .pb(theme::XS)
                    .flex()
                    .flex_row()
                    .gap(theme::XS)
                    .items_center()
                    .child(kit::icon(
                        icons::phosphor::FOLDER,
                        theme::Type::Small,
                        c.muted,
                    ))
                    .child(kit::text(
                        theme::Type::Small,
                        c.muted,
                        format!("{words}  {count}"),
                    ))
                    .into_any_element()
            } else {
                kit::heading(
                    kit::Heading::Group {
                        title,
                        count: *count,
                    },
                    false,
                )
                .when(*first, |heading| heading.pt(theme::XS))
                .into_any_element()
            }
        }
        Flat::Note(note) => {
            let (selected, unsaved) = entity.upgrade().map_or((false, false), |root| {
                let app = &root.read(cx).app;
                (
                    app.world_page.row_selected(note.id),
                    app.world_note_unsaved(note.id),
                )
            });
            note_row(note, (selected, unsaved), press(entity, keys, at)).into_any_element()
        }
        Flat::BrokenHeading(count) => kit::heading(
            kit::Heading::Group {
                title: "Cannot be read",
                count: *count,
            },
            false,
        )
        .into_any_element(),
        Flat::Broken { path, cause, hover } => {
            let open = entity
                .upgrade()
                .is_some_and(|root| root.read(cx).app.world_page.repair_open(path));
            broken_row(at, path, cause, hover, open, press(entity, keys, at))
        }
        Flat::DraftHeading(count) => kit::heading(
            kit::Heading::Group {
                title: "Repair drafts",
                count: *count,
            },
            false,
        )
        .into_any_element(),
        Flat::Draft(path) => {
            kit::two_line_row(("world-draft", at), path.clone(), "Unsaved repair", false)
                .listed()
                .height(px(40.0))
                .on_click(press(entity, keys, at))
                .into_any_element()
        }
    }
}

/// A note's row: its name, and under it a muted detail whose warning mark has the warning's
/// colour. A row with no detail is one `Read` row tall. Each level of depth sets it in by `S`.
fn note_row(
    note: &ListRowData,
    (selected, unsaved): (bool, bool),
    press: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let c = theme::colors();
    let id = note.id;
    let name = if note.detail.is_empty() {
        format!("{} · ", note.name)
    } else {
        format!("{} · {}", note.name, note.detail)
    };
    let title = kit::text(
        if selected && !note.detail.is_empty() {
            theme::Type::Strong
        } else {
            theme::Type::Body
        },
        c.text,
        note.name.clone(),
    )
    .truncate();
    let row = kit::Row::new(("world-note", id.as_u128() as u64), name)
        .listed()
        .selected(selected)
        .unsaved(unsaved)
        .on_click(press);
    let row = if note.detail.is_empty() {
        row.height(theme::Density::Read.row()).child(title)
    } else {
        row.height(px(40.0)).child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .flex_1()
                .child(title)
                .child(marked_line(&note.detail)),
        )
    };
    div()
        .id(("world-note-place", id.as_u128() as u64))
        .pl(theme::S * note.depth as f32)
        .tooltip(kit::tooltip::tip(SharedString::from(note.path.clone())))
        .child(row)
}

/// A detail line: a leading warning mark in the warning colour, the words muted, cut to one line.
fn marked_line(detail: &str) -> impl IntoElement {
    let c = theme::colors();
    let (mark, words) = match detail.strip_prefix(icons::WARN) {
        Some(rest) => (Some(icons::WARN), rest.trim_start().to_owned()),
        None => (None, detail.to_owned()),
    };
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(theme::XS)
        .min_w_0()
        .when_some(mark, |line, mark| {
            line.child(kit::icon(mark, theme::Type::Small, c.result.warning))
        })
        .child(kit::text(theme::Type::Small, c.muted, words).truncate())
}

/// A note that cannot be read: its path whole (it wraps), and under it the error mark and its
/// cause, each wrapped line at the cause's first word. The whole cause on hover.
fn broken_row(
    at: usize,
    path: &str,
    cause: &str,
    hover: &str,
    open: bool,
    press: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let c = theme::colors();
    div()
        .id(("world-broken-place", at))
        .tooltip(kit::tooltip::tip(SharedString::from(hover.to_owned())))
        .child(
            kit::Row::new(("world-broken", at), format!("{path} · {cause}"))
                .height(px(40.0))
                .grows()
                .listed()
                .selected(open)
                .on_click(press)
                .child(
                    div()
                        .flex()
                        .flex_col()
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
                            div()
                                .flex()
                                .flex_row()
                                .items_start()
                                .gap(theme::XS)
                                .child(kit::icon(icons::ERROR, theme::Type::Small, c.result.error))
                                .child(
                                    kit::text(theme::Type::Small, c.muted, cause.to_owned())
                                        .flex_1()
                                        .min_w_0(),
                                ),
                        ),
                ),
        )
        .into_any_element()
}
