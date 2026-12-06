//! The Library page and the copy dialog (state: `src/library.rs`, `src/library/`,
//! `src/copy_dialog.rs`, `src/library_page/`).
//!
//! The page reads `crate::library::Library` through its model (`library::model`): the header, the
//! sections and entries columns, the reader (Read, Edit Markdown, a changed file), the New entry and
//! Manage packages forms and the unregister confirmation. Every act calls a model method. The
//! footer of each pane draws the model's typed lines (`design::outcome::plain`), and a press goes
//! back to `Library::press_footer`.
mod copy;
mod footer;
mod forms;
mod header;
mod list;
mod reader;
#[cfg(test)]
#[cfg(test)]
pub(crate) mod tests;

use crate::Page;
use crate::gui::{SplatRoot, kit, theme};
use gpui::{
    AnyElement, App, Context, InteractiveElement, IntoElement, ParentElement, Styled, Window,
    actions, div, px,
};
use std::sync::Arc;

actions!(
    library,
    [
        /// Up in the entry list: the keyboard goes to the row above.
        RowUp,
        /// Down in the entry list: the keyboard goes to the row below.
        RowDown,
        /// Page Up in the entry list: the keyboard goes a page of rows up.
        RowPageUp,
        /// Page Down in the entry list: the keyboard goes a page of rows down.
        RowPageDown,
        /// Home in the entry list: the keyboard goes to the first row.
        RowFirst,
        /// End in the entry list: the keyboard goes to the last row.
        RowLast,
        /// Enter or Space on a row that has the keyboard: it opens.
        RowOpen,
    ]
);

/// This area's GPUI-only state, kept in `root.pages.library`.
#[derive(Default)]
pub struct State {
    /// The entry list's keys (`kit::KeyList`): its scroll, which a link's reveal and a trail
    /// step move, and the row Up and Down gave the keyboard to (the keyboard moves row to row
    /// and the row shows whole).
    pub(super) keys: kit::KeyList,
    /// The About row and the sections column's keys (`list::sections_list`).
    pub(super) sections: kit::KeyList,
    /// The reader's scroll, which a typed jump to a heading moves.
    reader_scroll: gpui::ScrollHandle,
    /// The reader's typed jump to a heading, for the file it shows (two files can claim one id):
    /// it ends as `kit::markdown::jump` says, or when the reader no longer shows that file
    /// (`pages::end_heading_asks`).
    pub(crate) asked: kit::markdown::PaneJump<crate::library::model::Reading>,
    /// The reader's find in the entry it shows, in Read (`kit::find`).
    pub(crate) find: kit::FindHandle,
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
    /// The comparison's aligned rows, by the two texts (`design::comparison_rows`), and the
    /// change group `Next difference` went to.
    pub(super) comparison: Option<(u64, Arc<crate::design::ComparedLines>)>,
    pub(super) difference: Option<usize>,
}

/// Once, when the root is built.
pub(crate) fn init(_root: &mut SplatRoot, _window: &mut Window, _cx: &mut Context<SplatRoot>) {}

/// A key of the Library's entry list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EntryKey {
    Up,
    Down,
    PageUp,
    PageDown,
    First,
    Last,
    Open,
}

/// The Library list's keys: GPUI binds each row to its action in the `Library` context
/// (`bindings`). A text field or the editor binds these keys in its own, deeper context first.
pub(super) const KEYS: &[kit::KeyRow<EntryKey>] = &[
    kit::KeyRow {
        action: EntryKey::Up,
        chords: &[kit::Chord::Plain("up")],
        words: "The entry above",
    },
    kit::KeyRow {
        action: EntryKey::Down,
        chords: &[kit::Chord::Plain("down")],
        words: "The entry below",
    },
    kit::KeyRow {
        action: EntryKey::PageUp,
        chords: &[kit::Chord::Plain("pageup")],
        words: "A page of entries up",
    },
    kit::KeyRow {
        action: EntryKey::PageDown,
        chords: &[kit::Chord::Plain("pagedown")],
        words: "A page of entries down",
    },
    kit::KeyRow {
        action: EntryKey::First,
        chords: &[kit::Chord::Plain("home")],
        words: "The first entry",
    },
    kit::KeyRow {
        action: EntryKey::Last,
        chords: &[kit::Chord::Plain("end")],
        words: "The last entry",
    },
    kit::KeyRow {
        action: EntryKey::Open,
        chords: &[kit::Chord::Plain("enter"), kit::Chord::Plain("space")],
        words: "Open the entry",
    },
];

/// GPUI's bindings of the list's keys (`gui::keys::bind`).
pub(crate) fn bindings(cx: &App) -> Vec<gpui::KeyBinding> {
    kit::key_table::bindings(
        KEYS,
        |key| {
            let action: Box<dyn gpui::Action> = match key {
                EntryKey::Up => Box::new(RowUp),
                EntryKey::Down => Box::new(RowDown),
                EntryKey::PageUp => Box::new(RowPageUp),
                EntryKey::PageDown => Box::new(RowPageDown),
                EntryKey::First => Box::new(RowFirst),
                EntryKey::Last => Box::new(RowLast),
                EntryKey::Open => Box::new(RowOpen),
            };
            vec![(action, Some("Library"))]
        },
        cx,
    )
}

/// The Library's keys as the Keys panel shows them.
pub(crate) fn key_sections() -> Vec<kit::key_table::Section> {
    // Heard on the page area, and handed to the entry list (`list_key`); while the list has
    // the keyboard it takes them itself, as every list does ("In a list").
    vec![kit::key_table::Section::in_mode(
        "In the Library list",
        "nothing else on the page has the keyboard",
        KEYS,
    )]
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
    if let Some(folder) = app.library.content_changed.take() {
        app.campaign_content.refresh_destination(&folder);
        app.lookup.refresh();
    }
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
    let unregister = forms::unregister_dialog(root, cx);
    div()
        .id("library-page")
        .flex()
        .flex_col()
        .size_full()
        .child(header)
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
        .on_action(cx.listener(|root, _: &RowUp, window, cx| {
            list_key(root, "up", window, cx);
        }))
        .on_action(cx.listener(|root, _: &RowDown, window, cx| {
            list_key(root, "down", window, cx);
        }))
        .on_action(cx.listener(|root, _: &RowPageUp, window, cx| {
            list_key(root, "pageup", window, cx);
        }))
        .on_action(cx.listener(|root, _: &RowPageDown, window, cx| {
            list_key(root, "pagedown", window, cx);
        }))
        .on_action(cx.listener(|root, _: &RowFirst, window, cx| {
            list_key(root, "home", window, cx);
        }))
        .on_action(cx.listener(|root, _: &RowLast, window, cx| {
            list_key(root, "end", window, cx);
        }))
        .on_action(cx.listener(|root, _: &RowOpen, window, cx| {
            list_key(root, "enter", window, cx);
        }))
        .on_action(cx.listener(dismiss))
}

/// A list key heard on the page (`key`, a key name), when the list takes keys now.
fn list_key(
    root: &mut SplatRoot,
    key: &'static str,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if list_keys(root, window, cx)
        && let Some(keys) = root.pages.library.entry_keys.clone()
    {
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
    let app = &mut root.app;
    app.library.save(&app.campaigns);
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
    if kit::menu::any_open(window, cx)
        || kit::dialog::any_open(window, cx)
        || !(package_form || new_form)
    {
        cx.propagate();
        return;
    }
    if package_form {
        library.close_package_form();
    } else {
        library.close_new_entry();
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
        return div()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme::S)
            .child(kit::icon(
                crate::gui::icons::BUSY,
                theme::Type::Body,
                c.muted,
            ))
            .child(kit::text(theme::Type::Body, c.text, "Loading the Library…"))
            .into_any_element();
    }
    if !library.loaded() {
        // Nothing loaded: there is no pane, so a failed load says so here.
        return match library.load_fault() {
            Some((tone, words)) => kit::Message::new(footer::tone(tone), words).into_any_element(),
            None => div().into_any_element(),
        };
    }
    if library.empty_scope() {
        return list::empty_scope(root, width, window, cx);
    }
    let compact = width < 900.0 || root.app.library.disk_changed();
    let lane = theme::SCROLL_BAR_WIDTH;
    let sections_width = f32::from(px(166.0) + lane + theme::S);
    // The list takes a share of the room the sections column leaves (`entries_column`).
    let rest = if compact {
        width
    } else {
        width - sections_width
    };
    let list_width = (rest * 0.38).clamp(220.0, 420.0);
    let list = {
        let app = &mut root.app;
        app.library
            .list_view(&app.campaigns, index.as_deref(), compact, rest)
    };
    let Some(list) = list else {
        return div().into_any_element();
    };
    // The reader's room: what the columns before it leave.
    let reader_width = rest - if list.list_hidden { 0.0 } else { list_width } - f32::from(theme::L);
    let reader = reader::pane(root, index, reader_width, window, cx);
    let sections = (!compact).then(|| list::sections_column(root, &list, window, cx));
    let entries =
        (!list.list_hidden).then(|| list::entries_column(root, &list, index, compact, window, cx));
    let reader = div()
        .size_full()
        .pl(if root.app.library.disk_changed() {
            px(0.0)
        } else {
            theme::L
        })
        .child(reader);
    let layout = match (&sections, &entries) {
        (Some(_), Some(_)) => "library-columns-3",
        (None, Some(_)) => "library-columns-list",
        (Some(_), None) => "library-columns-sections",
        (None, None) => "library-columns-1",
    };
    let mut columns = kit::Columns::new(layout);
    if let Some(sections) = sections {
        columns = columns
            .column(
                px(166.0) + lane + theme::S,
                px(150.0) + lane + theme::S..px(280.0) + lane + theme::S,
                div().size_full().pr(theme::S).child(sections),
            )
            .saved("library_sections");
    }
    if let Some(entries) = entries {
        columns = columns
            .column(
                px(list_width),
                px(220.0)..px(560.0),
                div().size_full().px(theme::S).child(entries),
            )
            .saved("library_entries");
    }
    columns.rest(reader).into_any_element()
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
