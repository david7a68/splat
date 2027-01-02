//! The Library page: the list of entries, the reader with its editor, the forms, and the copy
//! dialog.
mod acts;
mod copy;
mod fields;
mod forms;
mod header;
mod list;
mod reader;
#[cfg(test)]
pub(crate) mod tests;

use crate::Page;
use crate::design::Acts;
use crate::gui::{SplatRoot, kit, theme};
use crate::library::{FileId, Form, Query, Reading, World};
use crate::lookup::ContentIndex;
pub(crate) use acts::rename;
pub(crate) use copy::dialog as copy_dialog;
use gpui::{
    AnyElement, App, Context, InteractiveElement, IntoElement, ParentElement, Pixels, ScrollHandle,
    Styled, Window, div, px,
};
pub(crate) use reader::dismiss_more;
use std::{path::PathBuf, sync::Arc};
use uuid::Uuid;

/// The place whose folders a form offers: the field, the root and the usual folder of the entry.
type FolderKey = (&'static str, PathBuf, &'static str);

type Visit = (Option<Uuid>, FileId, u64);

#[derive(PartialEq, Eq)]
struct EditorVisit {
    campaign: Option<Uuid>,
    key: String,
    entry: Option<Uuid>,
    passage: u64,
}

#[derive(Default)]
pub struct State {
    npc: Option<acts::NpcName>,
    /// The result of an addition to the open encounter draft. It ends with the new row there.
    pub(crate) added: Acts<SplatRoot>,
    added_to: Option<(Uuid, crate::design::ResultOrder)>,
    keys: kit::KeyList,
    /// The keyboard goes to the row of the open entry, or to the search when no row has it.
    to_list: bool,
    sections: kit::KeyList,
    scroll: ScrollHandle,
    /// Where the columns of a stat block stand.
    columns: kit::ColumnsTop,
    /// One scroll position per visit, even across two headings of the same file.
    places: Vec<(Visit, ScrollHandle)>,
    pub(crate) asked: kit::markdown::PaneJump<Reading>,
    pub(crate) find: kit::FindHandle,
    /// Ctrl+F in the search field goes on in this entry.
    find_after_open: Option<Reading>,
    /// An entry of Lookup opens here, and its reader takes the keyboard.
    pub(crate) to_reader: bool,
    entry_keys: Option<kit::Keys<SplatRoot>>,
    /// What the list shows, and whether its search still reads the text.
    query: Option<(Query, bool)>,
    folders: Option<(FolderKey, Vec<String>)>,
    /// Keep a single editor and its Undo. A visit keeps only its caret.
    editor: Option<(EditorVisit, kit::EditorHandle)>,
    carets: Vec<(EditorVisit, usize)>,
}

impl State {
    fn show_file(&mut self, campaign: Option<Uuid>, file: &FileId, passage: u64) {
        let key = (campaign, file.clone(), passage);
        let limit = crate::places::KEPT + 1;
        self.scroll =
            super::world::reader::recent(&mut self.places, key, limit, ScrollHandle::new).clone();
    }
}

pub(crate) fn bindings(cx: &App) -> Vec<gpui::KeyBinding> {
    kit::key_table::bindings(
        kit::list_input::LIST_KEYS,
        |key| vec![(Box::new(key), Some("Library"))],
        cx,
    )
}

pub(super) fn new_item(root: &mut SplatRoot) {
    let library = &mut root.app.library;
    if library.new_entry_blocked(&root.app.campaigns).is_none() {
        library.open_new_entry();
    }
}

pub(crate) fn key_sections() -> Vec<kit::key_table::Section> {
    let mut list = kit::key_table::Section::in_mode(
        "In the Library list",
        "nothing else on the page has the keyboard",
        kit::list_input::LIST_KEYS,
    );
    for menu in kit::ROW_KEYS
        .iter()
        .filter(|row| matches!(row.action, kit::RowAction::Menu))
    {
        list.push(menu);
    }
    vec![list]
}

pub(crate) fn reading(root: &SplatRoot) -> Option<Reading> {
    let library = &root.app.library;
    (root.app.page == Page::Library).then(|| library.reading())?
}

pub(crate) fn poll(root: &mut SplatRoot) {
    let app = &mut root.app;
    if app.page != Page::Library {
        root.pages.library.npc = None;
        root.pages.library.added.clear();
        root.pages.library.to_reader = false;
        return;
    }
    if let Some((id, name)) = app.library.renamed.take()
        && let Err(error) = app.campaigns.rename_module(id, name)
    {
        app.library.acts.refuse(error);
    }
    let changed = std::mem::take(&mut app.library.content_changed);
    if changed.refresh_campaign {
        app.campaign_content.refresh_destination();
    }
    app.lookup.files_written(changed.files);
}

const SECTIONS_WIDTH: f32 = 900.;
/// The sections column at first, and the least that the header leaves the scope menu.
const SCOPE_WIDTH: Pixels = px(166.0);
const READER_MIN: f32 = crate::gui::WINDOW_MIN_SIZE.0
    - crate::design::RAIL_WIDTH
    - crate::design::PANEL_MIN_WIDTH
    - crate::design::M * 2.;

pub(crate) fn lookup_width(root: &SplatRoot, room: Pixels) -> Option<Pixels> {
    (root.app.page == Page::Library).then(|| {
        let available = room - theme::M * 2. - px(SECTIONS_WIDTH);
        px(crate::design::side_panel_width(f32::from(room)))
            .min(available)
            .max(theme::PANEL_MIN_WIDTH)
    })
}

/// Add a creature to the open encounter or group draft.
fn add_to_draft(
    root: &mut SplatRoot,
    key: Uuid,
    (id, name, choice): (Uuid, &str, String),
    place: &str,
    count: u64,
) {
    let encounters = &mut root.app.encounters;
    let Some((_, draft)) = encounters.library_destination().filter(|to| to.0 == key) else {
        return;
    };
    let Some(row) = encounters.add_copy_to_draft(id, name, count) else {
        return;
    };
    let state = &mut root.pages.library;
    state.added.clear();
    state.added_to = Some((key, row));
    let many = crate::encounters::times(count);
    let words = format!("Added {many}“{name}” from {place} to “{draft}”.");
    state
        .added
        .done("", words, format!("Undo add {choice}"), move |root| {
            let page = &mut root.app.encounters;
            crate::design::acts::undo(page, |page| &mut page.open.row_acts, row).map_or(Ok(()), Err)
        });
    state.added.offer("Open draft", |root: &mut SplatRoot| {
        root.app.page = Page::Encounters;
        root.app.encounters.resume_open();
    });
}

/// The results of the page, under the reader and under a form.
fn results(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Vec<AnyElement> {
    let encounters = &root.app.encounters;
    let current = root.pages.library.added_to.is_some_and(|(key, row)| {
        let mut acts = encounters.open.row_acts.newest_first();
        let to = encounters.library_destination();
        to.is_some_and(|to| to.0 == key) && acts.any(|act| act.id == row)
    });
    if !current {
        root.pages.library.added.clear();
        root.pages.library.added_to = None;
    }
    let added = root.pages.library.added.newest_first();
    let mut lines = kit::acts(
        "library-added",
        added,
        cx,
        |root| root,
        |root| &mut root.pages.library.added,
    );
    let joined = super::run::added(root, "library-fight-add", "library", cx);
    lines.extend(joined);
    lines.extend(super::encounters::add_to::results(
        root,
        super::encounters::add_to::From::Library,
        cx,
    ));
    let open = root.app.library.open_id();
    let file = super::world::file_acts(root, "library-file-result", open, false, cx);
    lines.extend(file);
    lines.extend(kit::acts::guarded(
        "library-acts",
        (root.app.library.acts).shown(|owner| root.app.library.shows_act(owner)),
        cx,
        |root| &mut root.app as &mut World,
        |desk| &mut desk.library().0.acts,
        super::world::guard(),
    ));
    lines
}

pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    kit::pane_step::list_home(root.pages.library.keys.focus_handle(cx), window, cx);
    let pending = root.pages.library.keys.pending_reader(window);
    root.app
        .library
        .begin(&root.ctx, &mut root.app.campaigns, pending);
    if root.app.library.enter_ready() {
        // Routing runs before the page reads the answer. The match may open on another page.
        kit::refresh_next_frame(window);
    }
    if root.pages.library.to_reader && !root.app.library.waits_to_read() {
        root.pages.library.to_reader = false;
        if root.app.library.reading().is_some() && !root.modal_open(window, cx) {
            root.pages.library.find.focus_reader(window, cx);
        }
    }
    let width = f32::from(root.page_width(window, cx));
    let index = root.ctx.get(crate::requests::LINK_INDEX);
    let header = header::render(root, index.as_ref(), window, cx);
    let body = body(root, index.as_ref(), width, window, cx);
    let dialog = index
        .and_then(|index| super::world::files::dialog(root, &index, window, cx))
        .or_else(|| forms::removal(root, window, cx))
        .or_else(|| acts::npc_dialog(root, window, cx));
    div()
        .id("library-page")
        .flex()
        .flex_col()
        .size_full()
        .child(header)
        .child(div().flex_1().min_h_0().child(body))
        .children(dialog)
        .into_any_element()
}

pub(crate) fn page_keys(
    area: gpui::Stateful<gpui::Div>,
    cx: &mut Context<SplatRoot>,
) -> gpui::Stateful<gpui::Div> {
    area.key_context("Library")
        // A menu built before the sync can still hold the old file link.
        .on_action(cx.listener(|root, file: &kit::OpenFile, _, cx| {
            let library = &root.app.library;
            if !library.owner_refused() || library.open_file().as_deref() != Some(file.path()) {
                cx.propagate();
            }
        }))
        .on_action(cx.listener(|root, command: &kit::ListCommand, window, cx| {
            list_key(root, *command, window, cx);
        }))
        .on_action(
            cx.listener(|root, _: &crate::gui::keys::EntrySource, window, cx| {
                if !root.modal_open(window, cx) && root.app.library.form == Form::Closed {
                    root.app.library.set_source(!root.app.library.source);
                    cx.notify();
                }
            }),
        )
        .on_action(
            cx.listener(|root, _: &crate::gui::Dismiss, window, cx| dismiss(root, window, cx)),
        )
}

fn list_key(
    root: &mut SplatRoot,
    command: kit::ListCommand,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let ours = window.focused(cx).is_none() || root.focus.is_focused(window);
    if !ours || root.modal_open(window, cx) {
        return cx.propagate();
    }
    let Some(keys) = root.pages.library.entry_keys.clone() else {
        return;
    };
    let row = kit::list_input::LIST_KEYS
        .iter()
        .find(|row| row.action == command);
    if let Some(Some(kit::Chord::Plain(key))) = row.map(|row| row.chords.first())
        && let Ok(keystroke) = gpui::Keystroke::parse(key)
        && !keys.page_key(root, &keystroke, window, cx)
    {
        cx.propagate();
    }
}

pub(crate) fn save_key(root: &mut SplatRoot, _: &mut Context<SplatRoot>) {
    match root.app.library.form {
        Form::Entry if forms::owns_save(root) => {
            root.app.library.create_entry(&root.app.campaigns);
        }
        Form::Closed => root.app.library.save(),
        _ => {}
    }
}

fn dismiss(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let library = &mut root.app.library;
    if kit::menu::any_open(window, cx) || kit::dialog::any_open(window, cx) {
        return cx.propagate();
    }
    if library.dismiss_links() {
        kit::pane_step::leave(&root.focus, window, cx);
    } else {
        match library.form {
            Form::Closed => return cx.propagate(),
            Form::Packages if library.package.naming => library.package.naming = false,
            Form::Packages => {
                library.form = Form::Closed;
                root.back_from_form(window, cx);
            }
            Form::Entry => library.hide_new_entry(),
        }
    }
    cx.notify();
}

/// Read the entries and the packages again.
fn try_again(id: &'static str, cx: &Context<SplatRoot>) -> kit::Button {
    let again = kit::Button::secondary(id, "Try again").density(theme::Density::Read);
    again.on_click(kit::clicked(cx, |root: &mut SplatRoot| {
        root.app.library.reload(&root.ctx, &root.app.campaigns);
    }))
}

fn body(
    root: &mut SplatRoot,
    index: Option<&Arc<ContentIndex>>,
    width: f32,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let library = &root.app.library;
    if library.loaded.is_none() {
        let error = library.load_error.clone().filter(|_| !library.loading());
        return match error {
            Some(error) => kit::Message::new(kit::Tone::Error, format!("Error: {error}"))
                .action(try_again("library-retry", cx))
                .into_any_element(),
            None => {
                let reading = kit::reading("Loading the Library…");
                let list = &mut root.pages.library.keys;
                list.loading(reading, window, cx).into_any_element()
            }
        };
    }
    let compact = width < SECTIONS_WIDTH || library.disk.is_some();
    let editing = library.dirty() || library.source;
    let lane = theme::SCROLL_BAR_WIDTH + kit::ListDetail::LIST_GUTTER;
    let sections_width = f32::from(SCOPE_WIDTH + lane);
    let rest = width - if compact { 0. } else { sections_width };
    let gutter = f32::from(kit::ListDetail::DETAIL_GUTTER);
    if library.disk.is_some() || (rest - gutter < 680. && editing) {
        return match compact {
            true => reader::pane(root, index, width, window, cx),
            false => {
                let size = px(150.0) + lane..px(280.) + lane;
                let size = kit::EdgeColumn::list(kit::edge::CATEGORIES, px(sections_width), size);
                let sections = list::sections_column(root, window, cx);
                let columns = kit::ListDetail::new("library-columns-sections", size, sections);
                let room = f32::from(columns.detail_width(px(width), cx));
                kit::results::beside_editor(px(width - room), window, cx);
                let reader = reader::pane(root, index, room, window, cx);
                columns.detail(reader).into_any_element()
            }
        };
    }
    let list_min = 220.;
    let (reader_min, preferred) = match root.side_width(window, cx) {
        Some(_) => (READER_MIN + gutter, list_min),
        None => (260., f32::from(list::preferred_width(compact))),
    };
    let reader_min = reader_min.min(rest - list_min);
    let list_limit = rest - gutter - f32::from(super::reader::entry::LibraryWidth::pair());
    let list_limit = list_limit.clamp(420., crate::design::LIST_MEASURE);
    let list_width = (rest * 0.38)
        .clamp(preferred, list_limit)
        .min(rest - reader_min);
    let widest = width - list_width - reader_min;
    let sections_max = match compact {
        true => 0.,
        false => widest.clamp(sections_width, f32::from(px(280.) + lane)),
    };
    let list_max = (width - sections_max - reader_min).clamp(list_min, crate::design::LIST_MEASURE);
    let size = px(list_min)..px(list_max);
    let size = kit::EdgeColumn::list(kit::edge::ENTRIES, px(list_width), size);
    let columns = if compact {
        let list = size.width(px(width), cx);
        let entries = list::entries_column(root, index, compact, list, window, cx);
        kit::ListDetail::new("library-columns-list", size, entries)
    } else {
        let range = px(150.0) + lane..px(sections_max);
        let first = kit::EdgeColumn::list(kit::edge::CATEGORIES, px(sections_width), range);
        let list = size.width(px(width) - first.width(px(width - list_min), cx), cx);
        let entries = list::entries_column(root, index, compact, list, window, cx);
        let sections = list::sections_column(root, window, cx);
        kit::ListDetail::new("library-columns-3", first, sections).list(size, entries)
    };
    let room = f32::from(columns.detail_width(px(width), cx));
    kit::results::beside_editor(px(width - room), window, cx);
    let reader = reader::pane(root, index, room, window, cx);
    columns.detail(reader).into_any_element()
}
