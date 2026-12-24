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
use gpui::{
    AnyElement, App, Context, InteractiveElement, IntoElement, ParentElement, Pixels, ScrollHandle,
    Styled, Window, div, px,
};
pub(crate) use reader::dismiss_more;
use std::{path::PathBuf, sync::Arc};
use uuid::Uuid;

/// The place whose folders a form offers: the field, the root and the usual folder of the entry.
type FolderKey = (&'static str, PathBuf, &'static str);

#[derive(Default)]
pub struct State {
    /// The result of an addition to the open encounter draft. It ends with the new row there.
    pub(crate) added: Acts<SplatRoot>,
    added_to: Option<(Uuid, crate::design::ResultOrder)>,
    form_origin: kit::pane_step::Detour<Option<Uuid>>,
    keys: kit::KeyList,
    /// The keyboard goes to the row of the open entry, or to the search when no row has it.
    to_list: bool,
    sections: kit::KeyList,
    scroll: ScrollHandle,
    /// Where the columns of a stat block stand.
    columns: kit::ColumnsTop,
    /// Where each entry was read to, the newest last.
    places: Vec<(Option<Uuid>, FileId, ScrollHandle)>,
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
    /// The editor, with its file and the id of the entry in it.
    editor: Option<((String, Option<Uuid>), kit::EditorHandle)>,
}

impl State {
    fn show_file(&mut self, campaign: Option<Uuid>, file: &FileId) {
        let known = |(id, key, _): &(_, _, _)| *id == campaign && key == file;
        let place = match self.places.iter().position(known) {
            Some(at) => self.places.remove(at),
            None => (campaign, file.clone(), ScrollHandle::new()),
        };
        if self.places.len() == 32 {
            self.places.remove(0);
        }
        self.scroll = place.2.clone();
        self.places.push(place);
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
    if library.loaded.is_some() && library.new_entry_blocked(&root.app.campaigns).is_none() {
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
        root.pages.library.added.clear();
        root.pages.library.to_reader = false;
        return;
    }
    if let Some((id, name)) = app.library.renamed.take()
        && let Err(error) = app.campaigns.rename_module(id, name)
    {
        app.library.report_error(error);
    }
    let changes = std::mem::take(&mut app.library.content_changed);
    for folder in changes.folders {
        app.campaign_content.refresh_destination(&folder);
    }
    app.lookup.files_written(changes.lookup);
}

pub(crate) fn link_index(root: &SplatRoot) -> Option<Arc<ContentIndex>> {
    root.ctx.get(crate::requests::LINK_INDEX)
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
    (id, name): (Uuid, &str),
    place: &str,
    count: u64,
) -> bool {
    let encounters = &mut root.app.encounters;
    let Some((_, draft)) = encounters.library_destination().filter(|to| to.0 == key) else {
        return false;
    };
    let Some(row) = encounters.add_copy_to_draft(id, name, count) else {
        return false;
    };
    let state = &mut root.pages.library;
    state.added.clear();
    state.added_to = Some((key, row));
    let many = super::encounters::add_to::times(count);
    let words = format!("Added {many}“{name}” from {place} to “{draft}”.");
    state
        .added
        .done("", words, format!("Undo add {name}"), move |root| {
            let page = &mut root.app.encounters;
            crate::design::acts::undo(page, |page| &mut page.open.row_acts, row).map_or(Ok(()), Err)
        });
    state.added.offer("Open draft", |root: &mut SplatRoot| {
        root.app.page = Page::Encounters;
        root.app.encounters.refocus_draft();
    });
    true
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
    lines.extend(kit::acts(
        "library-acts",
        (root.app.library.acts).shown(|owner| root.app.library.shows_act(owner)),
        cx,
        |root| &mut root.app as &mut World,
        |desk| &mut desk.library().0.acts,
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
    root.pages.library.form_origin.show(
        root.app.campaigns.active_id(),
        root.app.library.form != Form::Closed,
        &root.focus,
        window,
        cx,
    );
    if root.pages.library.to_reader && !root.app.library.waits_to_read() {
        root.pages.library.to_reader = false;
        if root.app.library.reading().is_some() && !root.modal_open(window, cx) {
            root.pages.library.find.focus_reader(window, cx);
        }
    }
    let width = f32::from(root.page_width(window, cx));
    let index = link_index(root);
    let header = header::render(root, index.as_ref(), window, cx);
    let body = body(root, index.as_ref(), width, window, cx);
    let library = &root.app.library;
    let held = (library.form == Form::Closed && library.entry_draft()).then(|| {
        kit::pane_step::held_form(
            "library-held",
            "entry",
            &library.new_entry.name,
            kit::clicked(cx, |root| root.app.library.open_new_entry()),
        )
    });
    let rename = index.and_then(|index| super::world::files::dialog(root, &index, window, cx));
    div()
        .id("library-page")
        .flex()
        .flex_col()
        .size_full()
        .child(header)
        .children(held)
        .child(div().flex_1().min_h_0().child(body))
        .children(rename)
        .into_any_element()
}

pub(crate) fn page_keys(
    area: gpui::Stateful<gpui::Div>,
    cx: &mut Context<SplatRoot>,
) -> gpui::Stateful<gpui::Div> {
    area.key_context("Library")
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
    if !library.dismiss_links() {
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
                let busy = kit::icon(
                    crate::gui::icons::BUSY,
                    theme::Type::Body,
                    theme::colors().muted,
                );
                let reading = kit::h_flex()
                    .gap(theme::S)
                    .child(busy)
                    .child(kit::body_text("Loading the Library…"));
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
    let reader_min = match root.side_width(window, cx) {
        Some(_) => READER_MIN + gutter,
        None => 260.,
    }
    .min(rest - list_min);
    let list_limit = rest - gutter - f32::from(reader::measure());
    let list_limit = list_limit.clamp(420., crate::design::LIST_MEASURE);
    let list_width = (rest * 0.38)
        .clamp(list_min, list_limit)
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

pub(crate) fn render_copy_dialog(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    copy::render(root, window, cx)
}
