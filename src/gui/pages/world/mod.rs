//! The World page shows the campaign's notes and their reader, or a canvas.
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::lookup::ContentIndex;
use crate::persistence::Campaign;
use crate::world::page::{CardAct, Layout, Pane, View};
use gpui::{
    AnyElement, App, Context, Div, InteractiveElement, IntoElement, ParentElement, Styled, Window,
    div, px,
};
use std::sync::Arc;

mod checks;
pub(crate) mod files;
mod footer;
pub(crate) use files::rename;
pub(crate) use footer::{file_acts, guard, note_acts, protect};
mod list;
mod mention;
pub(crate) use mention::link_mention;
pub(crate) mod panes;
pub(crate) mod reader;
pub(crate) mod stories;
#[cfg(test)]
mod tests;
mod threads;

const LIST_WIDTH: f32 = 260.0;
const DETAIL_ROOM: f32 = 430.0;
const LIST_RANGE: std::ops::Range<f32> = 190.0..480.0;

#[derive(Default)]
pub struct State {
    pub(crate) scene: stories::Scene,
    list: list::ListCache,
    pub(crate) threads: threads::Fields,
    marker: Option<kit::Copied<uuid::Uuid>>,
    repair_editor: Option<(String, kit::EditorHandle)>,
    link_request: Option<LinkRequest>,
    /// The answer that takes the keyboard when it is drawn.
    focus_answer: Option<uuid::Uuid>,
    checks: Option<checks::List>,
    /// The missing links, by campaign, that show every note with them.
    all_links: std::collections::HashSet<(uuid::Uuid, String)>,
    preview_questions: bool,
    focus_rename: bool,
    form_origin: kit::pane_step::Detour<(uuid::Uuid, Option<uuid::Uuid>)>,
    hide_connections: bool,
    separate_connections: bool,
    pub(crate) jump: reader::Jump,
}

#[derive(Clone)]
struct LinkRequest {
    campaign: uuid::Uuid,
    source: crate::lookup::NoteFile,
    name: String,
}

pub(super) fn repair_link(
    root: &mut SplatRoot,
    source: &crate::lookup::NoteFile,
    handle: &kit::NoteHandle,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let Some(request) = root.pages.world.link_request.take() else {
        return;
    };
    if request.source != *source || root.app.campaigns.active_id() != Some(request.campaign) {
        return;
    }
    let handle = handle.clone();
    window.defer(cx, move |window, cx| {
        let note = handle.read(cx);
        let Some(index) = kit::markdown::link_index_of(cx) else {
            return;
        };
        if let Some(at) =
            crate::world::checks::repair_at(&index, &request.source, &note.words, &request.name)
        {
            handle.change_link(at, window, cx);
        }
    });
}

/// Goes where an act of a reader leads, such as an Undo that belongs to another note.
pub(crate) fn poll(root: &mut SplatRoot) {
    if let Some((_, index)) = world(root) {
        for host in [reader::Host::World, reader::Host::Lookup] {
            host.settle(root, &index);
        }
    }
}

pub(crate) fn reading(root: &SplatRoot) -> Option<uuid::Uuid> {
    let app = &root.app;
    if app.page != crate::Page::World || app.campaigns.active_id().is_none() {
        return None;
    }
    let index = app.lookup.index()?;
    match app.world_page.pane(&index) {
        Pane::Note(at) => Some(index.items[at].entry.id),
        _ => None,
    }
}

pub(crate) fn world(root: &SplatRoot) -> Option<(Campaign, Arc<ContentIndex>)> {
    Some((
        root.app.campaigns.active_campaign()?,
        root.app.lookup.index()?,
    ))
}

pub(crate) fn act<E: ?Sized + 'static>(
    cx: &mut Context<SplatRoot>,
    f: impl Fn(&mut SplatRoot, &Campaign, &ContentIndex, &mut Window, &mut Context<SplatRoot>) + 'static,
) -> Handler<E> {
    Box::new(cx.listener(move |root: &mut SplatRoot, _: &E, window, cx| {
        if let Some((campaign, index)) = world(root) {
            f(root, &campaign, &index, window, cx);
            cx.notify();
        }
    }))
}

pub(crate) type KeyHandler = Box<dyn Fn(&mut Window, &mut App) + 'static>;

pub(crate) type Handler<E> = Box<dyn Fn(&E, &mut Window, &mut App) + 'static>;

pub(crate) fn on_words(
    cx: &mut Context<SplatRoot>,
    f: impl Fn(&mut SplatRoot, &str) + 'static,
) -> Handler<str> {
    Box::new(kit::on_edit(cx, move |root, words: &str| {
        f(root, words);
    }))
}

pub(crate) fn on_key(
    cx: &mut Context<SplatRoot>,
    f: impl Fn(&mut SplatRoot, &Campaign, &ContentIndex, &mut Window, &mut Context<SplatRoot>) + 'static,
) -> KeyHandler {
    let handler = act::<()>(cx, f);
    Box::new(move |window, cx| handler(&(), window, cx))
}

pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let Some(campaign) = root.app.campaigns.active_campaign() else {
        return div().into_any_element();
    };
    let index = root.app.lookup.index();
    root.app.world_page.follow_campaign(campaign.id);
    let page = &root.app.world_page;
    root.pages.world.form_origin.show(
        (campaign.id, page.selected()),
        page.new_form().is_some() || page.card().is_some() || page.files.rename.is_some(),
        &root.focus,
        window,
        cx,
    );
    let thread = page
        .selected()
        .zip(root.app.sessions.gv_played())
        .map(|(note, session)| (campaign.id, note, session));
    root.pages
        .world
        .threads
        .show(thread, &root.focus, window, cx);
    super::canvas::visit(root);
    let width = root.page_width(window, cx);
    let directory = matches!(root.app.world_page.at.layout, Layout::Directory(_));
    // Beside an open Lookup the list gives its room to the note first.
    let list_width = if directory {
        width * 0.4
    } else {
        (width * 0.22).max(px(LIST_WIDTH))
    }
    .min(width - px(DETAIL_ROOM))
    .clamp(px(LIST_RANGE.start), px(LIST_RANGE.end));
    let size = kit::EdgeColumn::list(
        kit::edge::WORLD,
        list_width,
        px(LIST_RANGE.start)..px(LIST_RANGE.end),
    );
    let visible_width = size.width(width, cx);
    let inset_and_bar =
        kit::ListDetail::DETAIL_GUTTER + kit::ListDetail::LIST_GUTTER + theme::SCROLL_BAR_WIDTH;
    let spare = width - visible_width - theme::READER_MEASURE - inset_and_bar;
    root.pages.world.preview_questions = spare >= theme::READER_MEASURE + theme::L;
    if let Some(index) = &index {
        root.app.world_page.refresh(index, &campaign);
        list::after_delete(root, index);
    }
    let beside = index.as_ref().and_then(|index| {
        let Pane::Note(at) = root.app.world_page.pane(index) else {
            return None;
        };
        reader::connections_width(root, &index.items[at], index, spare)
    });
    let beside = beside.filter(|_| !root.pages.world.hide_connections);
    root.pages.world.separate_connections = beside.is_some();
    let empty = index
        .as_ref()
        .is_some_and(|index| root.app.world_page.is_empty(index));
    let header = header(root, index.as_deref(), empty, width, window, cx);
    let page = if empty {
        div().key_context("World")
    } else {
        kit::tabs::scope_with(div(), "World", "world-view")
    }
    .flex()
    .flex_col()
    .size_full()
    .child(header);
    let Some(index) = index else {
        return page
            .child(root.pages.world.list.keys.loading(
                kit::secondary_text("Loading notes…"),
                window,
                cx,
            ))
            .into_any_element();
    };
    if root.app.world_page.view() == View::Canvases {
        let canvas = panes::render(root, &campaign, &index, window, cx);
        return page
            .child(div().flex_1().min_h_0().child(canvas))
            .into_any_element();
    }
    if empty {
        let footer = footer::page_acts(root, None, cx);
        let body = super::page_empty(
            crate::Page::World,
            icons::WORLD,
            "No world notes yet",
            Some("Choose a type or start with a plain note."),
            new_menu("world-empty-new", false, true, false, cx),
        );
        if footer.is_empty() {
            return page.child(body).into_any_element();
        }
        return page
            .child(kit::Pane::form("world-empty").messages(footer).child(body))
            .into_any_element();
    }
    let dialog = files::dialog(root, &index, window, cx);
    let list = list::render(root, &index, visible_width, window, cx);
    let note = matches!(root.app.world_page.pane(&index), Pane::Note(_));
    let pane = panes::render(root, &campaign, &index, window, cx);
    let pane = if let Some(beside) = beside
        && let Pane::Note(at) = root.app.world_page.pane(&index)
    {
        let connections = reader::connections(root, &index.items[at], &index, cx);
        let range = reader::CONNECTIONS_WIDTH..spare;
        let size = kit::EdgeColumn::list(kit::edge::CONNECTIONS, beside, range);
        kit::ListDetail::with_aside(
            "world-reading",
            pane,
            size,
            kit::Pane::form(("world-context", at)).child(connections),
        )
        .into_any_element()
    } else {
        pane
    };
    let columns = kit::ListDetail::new(
        if directory {
            "world-directory-columns"
        } else {
            "world-columns"
        },
        size,
        list,
    );
    let body = if note {
        columns.detail(pane)
    } else {
        columns.inset_detail(pane)
    };
    page.child(div().flex_1().min_h_0().child(body))
        .children(dialog)
        .into_any_element()
}

pub(crate) fn save_key(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) {
    let Some((campaign, index)) = world(root) else {
        return;
    };
    let page = &mut root.app.world_page;
    match page.pane(&index) {
        Pane::Repair => page.save_repair(&campaign, false),
        Pane::Creation if page.new_form().is_some() => page.create(&campaign, &index),
        Pane::Creation => page.card_act(CardAct::Save, &campaign, &index),
        _ => {}
    }
    cx.notify();
}

fn header(
    root: &mut SplatRoot,
    index: Option<&ContentIndex>,
    empty: bool,
    width: gpui::Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let c = theme::colors();
    let (count, fixing, unreadable) = index
        .map(crate::world::page::WorldPage::header_counts)
        .unwrap_or_default();
    let canvases = root.app.world_page.view() == View::Canvases;
    let count = if canvases {
        super::canvas::count(root)
    } else {
        count
    };
    let mut header = kit::Header::new("World").count(count);
    // Ctrl+N starts a plain note. The New menu has the other types.
    let (words, make): (_, fn(&mut SplatRoot)) = match canvases {
        true => ("Add a note to the canvas", super::canvas::add_note),
        false => ("New note", |root| {
            if let Some(index) = root.app.lookup.index() {
                root.app.world_page.press_new("note", Some(&index));
            }
        }),
    };
    kit::new_key::claim(words, kit::on_act(cx, make), window, cx);
    if empty {
        let open = kit::clicked(cx, |root| root.app.world_page.open_view(View::Canvases));
        header = header.quiet(kit::Button::quiet("world-canvases", "Canvases").on_click(open));
    } else {
        header = header.tabs(
            kit::Segmented::new(
                "world-view",
                ["Outline", "Directory", "Storylines", "Canvases"],
                if canvases {
                    3
                } else {
                    match root.app.world_page.at.layout {
                        Layout::Storylines | Layout::Reminders => 2,
                        Layout::Directory(_) => 1,
                        _ => 0,
                    }
                },
            )
            .on_select(kit::on_edit(cx, |root, at: &usize| match *at {
                0 => root.app.world_page.show_outline(),
                1 => root.app.world_page.show_list(Layout::Directory(None)),
                2 => {
                    if let Some(index) = root.app.lookup.index() {
                        root.app.world_page.show_journal(&index)
                    }
                }
                3 => root.app.world_page.open_view(View::Canvases),
                _ => {}
            })),
        );
    }
    if !empty {
        header = header.main(new_menu("world-new", index.is_none(), false, canvases, cx));
    }
    if let (Some(fixing), Some(index)) = (fixing, index) {
        let id = "world-fixing";
        let status = kit::Status::new(icons::WARN, fixing, c.result.warning);
        let mut menu = kit::MenuButton::status(id, kit::status_link(id, status));
        if kit::menu::is_open(&id.into(), window, cx) {
            for at in index.note_faults().listed() {
                let id = index.items[at].entry.id;
                menu = menu.item(
                    kit::MenuItem::keyed(id.to_string(), index.shown_name(at))
                        .on_click(act(cx, move |root, _, _, _, _| {
                            root.app.world_page.press_note(id)
                        })),
                );
            }
        }
        header = header.status(Some(menu));
    }
    if let (Some(unreadable), Some(index)) = (unreadable, index) {
        let id = "world-unreadable";
        let status = kit::Status::new(icons::ERROR, unreadable, c.result.error);
        let open = |path: String, cx: &mut Context<SplatRoot>| {
            act(cx, move |root, campaign, _, _, _| {
                root.app.world_page.press_repair(campaign, &path);
            })
        };
        if let [(path, _)] = index.broken_world.as_slice() {
            let link = kit::status_link(id, status);
            header = header.status(Some(link.on_click(open(path.clone(), cx))));
        } else {
            let mut menu = kit::MenuButton::status(id, kit::status_link(id, status));
            if kit::menu::is_open(&id.into(), window, cx) {
                for (path, _) in index.broken_world.iter() {
                    menu = menu
                        .item(kit::MenuItem::new(path.clone()).on_click(open(path.clone(), cx)));
                }
            }
            header = header.status(Some(menu));
        }
    }
    header.draw(width, window, cx)
}

fn new_menu(
    id: &'static str,
    loading: bool,
    first: bool,
    canvases: bool,
    cx: &mut Context<SplatRoot>,
) -> kit::MenuButton {
    let mut menu = kit::MenuButton::new(
        id,
        kit::Button::primary_when(first, (id, 0u32), format!("New {}", icons::DOWN))
            .icon(icons::ADD)
            .name("New ▾")
            .hint(kit::new_key::hint("New note"))
            .blocked(loading.then_some("Wait for the notes to load before creating a note.")),
    );
    let choice = |item: kit::MenuItem, kind| {
        item.on_click(cx.listener(move |root, _, window, cx| {
            let index = root.app.lookup.index();
            root.app.world_page.press_new(kind, index.as_deref());
            if root.app.world_page.card().is_some() {
                kit::pane_step::request("world-npc-name".into(), window, cx);
            }
            cx.notify();
        }))
    };
    let note = kit::MenuItem::new("Note…");
    let note = if canvases {
        note
    } else {
        note.key(kit::new_key::CHORD.words())
    };
    menu = menu.item(choice(note, "note"));
    for entry in crate::world::BUILTINS {
        let name = crate::world::type_label(&entry.kind());
        menu = menu.item(choice(kit::MenuItem::new(format!("{name}…")), entry.key));
    }
    let canvas = kit::MenuItem::new("Canvas…").on_click(kit::clicked(cx, |root| {
        root.app.world_page.open_view(View::Canvases);
        super::canvas::new_canvas(root);
    }));
    menu.item(canvas)
        .item(choice(kit::MenuItem::new("Generate NPC"), "generate"))
}
