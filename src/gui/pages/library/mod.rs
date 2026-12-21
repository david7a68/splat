//! The Library page and the copy dialog (state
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

#[derive(Default)]
pub struct State {
    added: Option<Addition>,
    fight_addition: Option<reader::FightAddition>,
    pub(super) keys: kit::KeyList,
    pub(super) sections: kit::KeyList,
    reader_scroll: gpui::ScrollHandle,
    reader_places: Vec<(
        Option<uuid::Uuid>,
        crate::library::FileId,
        gpui::ScrollHandle,
    )>,
    pub(crate) asked: kit::markdown::PaneJump<crate::library::model::Reading>,
    pub(crate) find: kit::FindHandle,
    find_after_open: Option<crate::library::model::Reading>,
    pub(super) entry_keys: Option<kit::Keys<SplatRoot>>,
    pub(super) entry_query: Option<crate::library::ListQuery>,
    pub(crate) list_rows: usize,
    pub(super) folders: Option<(&'static str, std::path::PathBuf, String, Arc<Vec<String>>)>,
    pub(super) editor: Option<(String, kit::EditorHandle)>,
}

impl State {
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

pub(crate) fn bindings(cx: &App) -> Vec<gpui::KeyBinding> {
    kit::key_table::bindings(
        kit::ListCommand::ROWS,
        |key| vec![(Box::new(key), Some("Library"))],
        cx,
    )
}

pub(super) fn new_item(root: &mut SplatRoot) {
    let app = &mut root.app;
    if app.library.loaded() && app.library.new_entry_blocked(&app.campaigns).is_none() {
        app.library.open_new_entry();
    }
}

pub(crate) fn key_sections() -> Vec<kit::key_table::Section> {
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

pub(crate) fn reading(root: &SplatRoot) -> Option<crate::library::model::Reading> {
    (root.app.page == Page::Library)
        .then(|| root.app.library.reading())
        .flatten()
}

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

pub(crate) fn link_index(root: &SplatRoot) -> Option<Arc<crate::lookup::ContentIndex>> {
    root.ctx.get(crate::requests::LINK_INDEX)
}

pub(crate) fn page_width(root: &SplatRoot, window: &Window, cx: &gpui::App) -> f32 {
    f32::from(root.page_width(window, cx))
}

const SECTIONS_WIDTH: f32 = 900.;
const READER_MIN: f32 = crate::gui::WINDOW_MIN_SIZE.0
    - crate::design::RAIL_WIDTH
    - crate::design::PANEL_MIN_WIDTH
    - crate::design::M * 2.;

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
            kit::on_window_act(cx, move |root, _, cx| {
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

fn list_keys(root: &SplatRoot, window: &Window, cx: &mut Context<SplatRoot>) -> bool {
    let ours = window.focused(cx).is_none() || root.focus.is_focused(window);
    if ours && !root.modal_open(window, cx) {
        true
    } else {
        cx.propagate();
        false
    }
}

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
    let rest = if compact {
        width
    } else {
        width - sections_width
    };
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
    columns.detail(reader).into_any_element()
}

pub(crate) fn render_copy_dialog(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    copy::render(root, window, cx)
}
