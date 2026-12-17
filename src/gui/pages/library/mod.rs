//! The Library page and the copy dialog (state: `src/library.rs`, `src/library/`,
//! `src/copy_dialog.rs`, `src/library_page/`).
//!
//! The page reads `crate::library::Library` through its model (`library::model`): the header, the
//! sections and entries columns, the reader (Read, Edit Markdown, a changed file), the New entry and
//! Manage packages forms and the unregister confirmation. Every act calls a model method. The
//! footer of each pane draws the model's typed lines (`design::outcome::plain`), and a press goes
//! back to `Library::press_with_roster`.
mod copy;
mod footer;
mod forms;
mod header;
mod list;
mod reader;
pub(crate) use reader::dismiss_more;
#[cfg(test)]
pub(crate) mod tests;

use crate::Page;
use crate::gui::{SplatRoot, kit, theme};
use gpui::{
    AnyElement, App, Context, InteractiveElement, IntoElement, ParentElement, Styled, Window, div,
    px,
};
use std::sync::Arc;

/// This area's GPUI-only state, kept in `root.pages.library`.
#[derive(Default)]
pub struct State {
    /// A creature just added from this page, belonging to this open draft only.
    added: Option<Addition>,
    /// Only the creature's own reader shows the run's most recent add.
    fight_addition: Option<reader::FightAddition>,
    /// The entry list's keys (`kit::KeyList`): its scroll, which a link's reveal and a trail
    /// step move, and the row Up and Down gave the keyboard to (the keyboard moves row to row
    /// and the row shows whole).
    pub(super) keys: kit::KeyList,
    /// The About row and the sections column's keys (`list::sections_list`).
    pub(super) sections: kit::KeyList,
    /// The reader's scroll, which a typed jump to a heading moves.
    reader_scroll: gpui::ScrollHandle,
    reader_places: Vec<(
        Option<uuid::Uuid>,
        crate::library::FileId,
        gpui::ScrollHandle,
    )>,
    /// The reader's typed jump to a heading, for the file it shows (two files can claim one id):
    /// it ends as `kit::markdown::jump` says, or when the reader no longer shows that file
    /// (`pages::end_heading_asks`).
    pub(crate) asked: kit::markdown::PaneJump<crate::library::model::Reading>,
    /// The reader's find in the entry it shows, in Read (`kit::find`).
    pub(crate) find: kit::FindHandle,
    /// Enter can hand the next Find to this entry while typing still edits the search.
    find_after_open: Option<crate::library::model::Reading>,
    /// The entry list's keys as it last drew (`list::entry_keys`): a list key heard on the page
    /// area goes to them (`list_key`).
    pub(super) entry_keys: Option<kit::Keys<SplatRoot>>,
    /// The list query the keys were last drawn for: a new one starts with no active row.
    pub(super) entry_query: Option<crate::library::ListQuery>,
    /// The entry list's row count, as the list drew it.
    pub(crate) list_rows: usize,
    /// A folder field's suggestions (`forms::folder_combo`): the field whose menu is open, and
    /// the folders read when it opened, kept while it stays open, for one root and kind.
    pub(super) folders: Option<(&'static str, std::path::PathBuf, String, Arc<Vec<String>>)>,
    /// The Markdown editor's state, by the file it edits, so the page can place its caret.
    pub(super) editor: Option<(String, kit::EditorHandle)>,
}

impl State {
    /// Keep the last 32 files, as in Lookup. One package can serve several campaigns.
    fn show_file(&mut self, campaign: Option<uuid::Uuid>, file: &crate::library::FileId) {
        let places = &mut self.reader_places;
        let place = match places
            .iter()
            .rposition(|(id, key, _)| *id == campaign && key == file)
        {
            Some(at) if at + 1 == places.len() => return,
            Some(at) => places.remove(at),
            None => {
                if places.len() == 32 {
                    places.remove(0);
                }
                (campaign, file.clone(), gpui::ScrollHandle::new())
            }
        };
        self.reader_scroll = place.2.clone();
        places.push(place);
    }
}

/// GPUI's bindings of the list's keys (`gui::keys::bind`).
pub(crate) fn bindings(cx: &App) -> Vec<gpui::KeyBinding> {
    kit::key_table::bindings(
        kit::ListCommand::ROWS,
        |key| vec![(Box::new(key), Some("Library"))],
        cx,
    )
}

/// Ctrl+N respects both the draft lock and the destination check.
pub(super) fn new_item(root: &mut SplatRoot) {
    let app = &mut root.app;
    if app.library.loaded() && app.library.new_entry_blocked(&app.campaigns).is_none() {
        app.library.open_new_entry();
    }
}

/// The Library's keys as the Keys panel shows them.
pub(crate) fn key_sections() -> Vec<kit::key_table::Section> {
    // Heard on the page area, and handed to the entry list (`list_key`); while the list has
    // the keyboard it takes them itself, as every list does.
    let mut list = kit::key_table::Section::in_mode(
        "In the Library list",
        "nothing else on the page has the keyboard",
        kit::ListCommand::ROWS,
    );
    for menu in kit::ROW_KEYS
        .iter()
        .filter(|row| matches!(row.action, kit::RowGesture::Menu))
    {
        list.push(menu);
    }
    vec![list]
}

/// The entry the page shows in its reader, from the Library's state (`pages::end_heading_asks`):
/// none on another page, or while a form or Edit Markdown is in the reader's place.
pub(crate) fn reading(root: &SplatRoot) -> Option<crate::library::model::Reading> {
    (root.app.page == Page::Library)
        .then(|| root.app.library.reading())
        .flatten()
}

/// Once per frame, before anything draws: what the Library asked of the app (`Splat::show`'s
/// Library arm after `library.show`), handled after the page draws.
pub(crate) fn poll(root: &mut SplatRoot, _window: &mut Window, cx: &mut Context<SplatRoot>) {
    if root.app.page != Page::Library {
        root.pages.library.added = None;
        root.app.library.cancel_link_check();
        return;
    }
    let app = &mut root.app;
    if let Some((id, name)) = app.library.renamed.take()
        && let Err(error) = app.campaigns.rename_module(id, name)
    {
        app.library.report_error(error);
    }
    if std::mem::take(&mut app.library.wants_settings) {
        if app.campaigns.all().is_empty() {
            app.campaigns.focus_add();
        }
        app.settings_tab = crate::SettingsTab::Account;
        app.page = Page::Settings;
        cx.notify();
    }
    let changes = std::mem::take(&mut app.library.content_changed);
    for folder in changes.folders {
        app.campaign_content.refresh_destination(&folder);
    }
    app.lookup.files_written(changes.lookup);
}

/// The link index the reader and the list read (`requests::LINK_INDEX`), as the frame logic
/// leaves it.
pub(crate) fn link_index(root: &SplatRoot) -> Option<Arc<crate::lookup::ContentIndex>> {
    root.ctx.get(crate::requests::LINK_INDEX)
}

/// The page's width: the window less the rail, the page's padding and a side panel.
pub(crate) fn page_width(root: &SplatRoot, window: &Window, cx: &gpui::App) -> f32 {
    f32::from(root.page_width(window, cx))
}

const SECTIONS_WIDTH: f32 = 900.;
// Keep the width the editor has on its own beside Lookup in the smallest
// window. Only a visible list needs a splitter gutter beside the editor.
const READER_MIN: f32 = crate::gui::WINDOW_MIN_SIZE.0
    - crate::design::RAIL_WIDTH
    - crate::design::PANEL_MIN_WIDTH
    - crate::design::M * 2.;

/// Keep the two readers side by side. Give the Library room for its
/// sections when Lookup can keep at least its minimum width.
pub(crate) fn lookup_width(root: &SplatRoot, room: gpui::Pixels) -> Option<gpui::Pixels> {
    (root.app.page == Page::Library).then(|| {
        let available = room - theme::M * 2. - px(SECTIONS_WIDTH);
        px(crate::design::side_panel_width(f32::from(room)))
            .min(available)
            .max(theme::PANEL_MIN_WIDTH)
    })
}

struct Addition {
    key: uuid::Uuid,
    words: String,
    line: std::rc::Rc<crate::design::outcome::plain::PlainLine<crate::encounters::FooterPress>>,
}

fn add_to_draft(
    root: &mut SplatRoot,
    key: uuid::Uuid,
    id: uuid::Uuid,
    name: String,
    place: String,
) -> bool {
    let encounters = &mut root.app.encounters;
    if let Some((target, draft)) = encounters.library_destination()
        && key == target
        && let Some(line) = encounters.add_copy_to_draft(id, &name)
    {
        root.pages.library.added = Some(Addition {
            key,
            words: format!("Added “{name}” from {place} to “{draft}”."),
            line: std::rc::Rc::new(line),
        });
        true
    } else {
        false
    }
}

/// The page.
pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let ctx = root.ctx.clone();
    {
        let app = &mut root.app;
        app.library.begin(&ctx, &mut app.campaigns);
    }
    let width = page_width(root, window, cx);
    let index = link_index(root);
    let header = header::render(root, &index, width, window, cx);
    let body = body(root, &index, width, window, cx);
    let unregister = forms::unregister_dialog(root, window, cx);
    let addition = root.pages.library.added.as_ref().and_then(|addition| {
        let key = addition.key;
        if root.app.encounters.library_destination()?.0 != key {
            return None;
        }
        let line = addition.line.clone();
        let undo = kit::Undo::new(
            &footer::reader_scope(),
            line.ticket_order(),
            kit::Button::quiet("library-undo-add", "Undo add")
                .name(line.undo.as_ref()?.label.clone()),
            act(cx, move |root, _, cx| {
                let app = &mut root.app;
                if app
                    .encounters
                    .library_destination()
                    .is_some_and(|(current, _)| current == key)
                    && let Some(active) = app.campaigns.active_campaign()
                    && let Some(press) = line.press_undo()
                {
                    app.encounters
                        .footer_press(&root.ctx, press, &active, &app.campaigns);
                    root.pages.library.added = None;
                    app.library.roster_changed();
                    cx.notify();
                }
            }),
        );
        Some(
            kit::Message::new(kit::Tone::Success, addition.words.clone())
                .action(undo)
                .action(
                    kit::Button::quiet("library-open-draft", "Open draft").on_click(kit::clicked(
                        cx,
                        move |root| {
                            if root
                                .app
                                .encounters
                                .library_destination()
                                .is_some_and(|(current, _)| current == key)
                            {
                                root.app.page = Page::Encounters;
                                root.app.encounters.refocus_draft();
                            }
                        },
                    )),
                ),
        )
    });
    div()
        .id("library-page")
        .flex()
        .flex_col()
        .size_full()
        .child(header)
        .children(addition)
        .child(div().flex_1().min_h_0().child(body))
        .children(unregister)
        .into_any_element()
}

/// The Library's keys, on the shell's page area (`pages::keys`): they hear a key while the page
/// area, a list row or a field of the page holds the keyboard.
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
                if !root.modal_open(window, cx)
                    && root.app.page == Page::Library
                    && root.app.library.toolbar_owner().is_some()
                    && !root.app.library.loading()
                {
                    root.app.library.set_source(!root.app.library.source_open());
                    cx.notify();
                }
            }),
        )
        .on_action(cx.listener(dismiss))
}

/// A list key heard on the page (`command`), when the list takes keys now: it goes to the entry
/// list's keys as the key it is bound to (`kit::ListCommand::ROWS`).
fn list_key(
    root: &mut SplatRoot,
    command: kit::ListCommand,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if list_keys(root, window, cx)
        && let Some(keys) = root.pages.library.entry_keys.clone()
    {
        let key = kit::ListCommand::ROWS
            .iter()
            .find(|row| row.action == command)
            .and_then(|row| match row.chords.first() {
                Some(kit::Chord::Plain(key)) => Some(*key),
                _ => None,
            })
            .expect("each list command has a plain key");
        let keystroke = gpui::Keystroke::parse(key).expect("a key name");
        if !keys.page_key(root, &keystroke, window, cx) {
            cx.propagate();
        }
    }
}

/// Whether a list key heard on the page goes to the entry list now: the page area holds the
/// keyboard (the list itself takes its keys first, `kit::Keys`) and nothing modal is open. Else
/// the key goes on to the control that holds it.
fn list_keys(root: &SplatRoot, window: &Window, cx: &mut Context<SplatRoot>) -> bool {
    let ours = window.focused(cx).is_none() || root.focus.is_focused(window);
    if ours && !root.modal_open(window, cx) {
        true
    } else {
        cx.propagate();
        false
    }
}

/// Ctrl+S on this page (the root's one owner calls it, `pages::save_key`): the open draft.
pub(crate) fn save_key(root: &mut SplatRoot, _: &mut Context<SplatRoot>) {
    let focused = forms::owns_save(root);
    let app = &mut root.app;
    match app.library.forms() {
        (false, true) if focused => {
            app.library.create_entry(&app.campaigns);
        }
        (false, false) => {
            app.library.save(&app.campaigns);
        }
        _ => {}
    }
}

/// Escape on the page: a form takes it (it closes); else the root's Escape.
fn dismiss(
    root: &mut SplatRoot,
    _: &crate::gui::Dismiss,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let library = &mut root.app.library;
    let (package_form, new_form) = library.forms();
    if kit::menu::any_open(window, cx) || kit::dialog::any_open(window, cx) {
        cx.propagate();
        return;
    }
    if library.dismiss_links() {
        cx.notify();
        return;
    }
    if !(package_form || new_form) {
        cx.propagate();
        return;
    }
    if package_form {
        library.close_package_form();
    } else {
        library.hide_new_entry();
    }
    cx.notify();
}

/// Everything under the header: the load, its fault, the empty campaign scope, or the columns.
fn body(
    root: &mut SplatRoot,
    index: &Option<Arc<crate::lookup::ContentIndex>>,
    width: f32,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = theme::colors();
    let library = &root.app.library;
    if library.loading() {
        return kit::h_flex()
            .gap(theme::S)
            .child(kit::icon(
                crate::gui::icons::BUSY,
                theme::Type::Body,
                c.muted,
            ))
            .child(kit::body_text("Loading the Library…"))
            .into_any_element();
    }
    if !library.loaded() {
        // Nothing loaded: there is no pane, so a failed load says so here.
        return match library.load_fault() {
            Some((tone, words)) => kit::Message::new(tone, words).into_any_element(),
            None => div().into_any_element(),
        };
    }
    if library.empty_scope() {
        return list::empty_scope(root, width, window, cx);
    }
    let compact = width < SECTIONS_WIDTH || root.app.library.disk_changed();
    let lane = theme::SCROLL_BAR_WIDTH;
    let sections_width = f32::from(px(166.0) + lane + kit::ListDetail::LIST_GUTTER);
    // The list takes a share of the room the sections column leaves (`entries_column`).
    let rest = if compact {
        width
    } else {
        width - sections_width
    };
    // A narrow comparison still needs a usable entry beside the two lists.
    // Do not write these temporary limits back to the DM's saved splitters.
    let list_min = 220.;
    let gutter = f32::from(kit::ListDetail::DETAIL_GUTTER);
    let reader_min = if root.side_width(window, cx).is_some() {
        READER_MIN + gutter
    } else {
        260.
    }
    .min(rest - list_min);
    let two_columns = reader::measure() + kit::ListDetail::DETAIL_GUTTER;
    let list_limit = (rest - f32::from(two_columns)).clamp(420., 560.);
    let list_width = (rest * 0.38)
        .clamp(list_min, list_limit)
        .min(rest - reader_min);
    let sections_max = if compact {
        0.
    } else {
        (width - list_width - reader_min).clamp(
            sections_width,
            f32::from(px(280.) + lane + kit::ListDetail::LIST_GUTTER),
        )
    };
    let list_max = (width - sections_max - reader_min).clamp(list_min, 560.);
    let list = {
        // The list and the editor can share only the room outside the gutter.
        let app = &mut root.app;
        app.library
            .list_view(&app.campaigns, index.as_deref(), compact, rest - gutter)
    };
    let Some(list) = list else {
        return div().into_any_element();
    };
    let sections = (!compact).then(|| {
        let size = kit::ListSize::new(
            kit::edge::CATEGORIES,
            px(sections_width),
            px(150.0) + lane + kit::ListDetail::LIST_GUTTER..px(sections_max),
        );
        (size, list::sections_column(root, &list, window, cx))
    });
    let entries = (!list.list_hidden).then(|| {
        let size = kit::ListSize::new(
            kit::edge::ENTRIES,
            px(list_width),
            px(list_min)..px(list_max),
        );
        (
            size,
            list::entries_column(root, &list, index, compact, window, cx),
        )
    });
    let columns = match (sections, entries) {
        (Some((first, sections)), Some((second, entries))) => {
            kit::ListDetail::new("library-columns-3", first, sections).list(second, entries)
        }
        (None, Some((size, entries))) => {
            kit::ListDetail::new("library-columns-list", size, entries)
        }
        (Some((size, sections)), None) => {
            kit::ListDetail::new("library-columns-sections", size, sections)
        }
        (None, None) => return reader::pane(root, index, width, window, cx),
    };
    let room = columns.detail_width(px(width), cx);
    let reader = reader::pane(root, index, f32::from(room), window, cx);
    // The splitter group always has the full page width. Constrain only the
    // reader so opening a wide table cannot resize the other two columns.
    columns.detail(reader).into_any_element()
}

/// A handler with no event (a field's Enter, a dialog's Escape) that acts on the root.
pub(super) fn act(
    cx: &mut Context<SplatRoot>,
    f: impl Fn(&mut SplatRoot, &mut Window, &mut Context<SplatRoot>) + 'static,
) -> impl Fn(&mut Window, &mut App) + 'static {
    let root = cx.entity().downgrade();
    move |window, cx| {
        let _ = root.update(cx, |root, cx| f(root, window, cx));
    }
}

/// The copy dialog (`copy_dialog::CopyDialog`), while `root.app.copy_dialog` is open.
pub(crate) fn render_copy_dialog(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    copy::render(root, window, cx)
}
