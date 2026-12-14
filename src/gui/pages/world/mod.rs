//! The World page: one list of the
//! campaign's notes and entries, and the reader of the one that is open.
//!
//! The view keeps no World state of its own. It reads `root.app.world_page` (the page's state,
//! `world::page::WorldPage`) through its view API, draws it, and calls its acts
//! (`WorldPage::press_note`, `Reader::press_title`, …). What only GPUI needs (the
//! list's virtual state) is in `State`.
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::lookup::ContentIndex;
use crate::persistence::Campaign;
use crate::world::page::Layout;
use gpui::{
    AnyElement, App, Context, InteractiveElement, IntoElement, KeyBinding, ParentElement, Styled,
    Window, actions, div, prelude::*, px,
};
use std::sync::Arc;

mod files;
mod footer;
mod list;
pub(crate) mod panes;
pub(crate) mod reader;
pub(crate) mod stories;
#[cfg(test)]
mod tests;
mod threads;

actions!(world, [Escape]);

/// The width the list column starts at, and its range.
const LIST_WIDTH: f32 = 260.0;
const LIST_RANGE: std::ops::Range<f32> = 190.0..480.0;

/// This area's GPUI-only state, kept in `root.pages.world`.
#[derive(Default)]
pub struct State {
    pub(crate) scene: stories::Scene,
    /// The notes list's rows and their virtual list, rebuilt only when what they show changes.
    list: list::ListCache,
    threads: threads::Fields,
    repair_editor: Option<(String, kit::EditorHandle)>,
    focus_answer: bool,
    focus_rename: bool,
    hide_connections: bool,
    separate_connections: bool,
    /// The reader's scroll and its heading jump.
    pub(crate) jump: reader::Jump,
}

/// Once, when the root is built.
pub(crate) fn init(_root: &mut SplatRoot, _window: &mut Window, cx: &mut Context<SplatRoot>) {
    cx.bind_keys([KeyBinding::new("escape", Escape, Some("World"))]);
}

/// The note the page shows in its reader, from the page's state (`pages::end_heading_asks`):
/// none on another page, in a checks view, the repair editor, a form or the held NPC's card.
pub(crate) fn reading(root: &SplatRoot) -> Option<uuid::Uuid> {
    let app = &root.app;
    if app.page != crate::Page::World || app.campaigns.active_id().is_none() {
        return None;
    }
    let index = app.lookup.index()?;
    match app.world_page.pane(&index) {
        crate::world::page::Pane::Note(at) => Some(index.items[at].entry.id),
        _ => None,
    }
}

/// The page and what it acts on in a handler: the open campaign and the loaded notes.
pub(crate) fn world(root: &SplatRoot) -> Option<(Campaign, Arc<ContentIndex>)> {
    Some((
        root.app.campaigns.active_campaign()?,
        root.app.lookup.index()?,
    ))
}

/// A handler of `E` that acts on the page with the open campaign and the loaded notes, then
/// draws again. It does nothing while either is missing.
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

/// A boxed handler with no event (Enter or Escape in a field).
pub(crate) type KeyHandler = Box<dyn Fn(&mut Window, &mut App) + 'static>;

/// A boxed handler of `E`, which a kit part's `on_click` (or `on_change`) takes.
pub(crate) type Handler<E> = Box<dyn Fn(&E, &mut Window, &mut App) + 'static>;

/// A handler of a field's words.
pub(crate) fn on_words(
    cx: &mut Context<SplatRoot>,
    f: impl Fn(&mut SplatRoot, &str) + 'static,
) -> Handler<str> {
    Box::new(kit::on_edit(cx, move |root, words: &str| {
        f(root, words);
    }))
}

/// A handler with no event (Enter or Escape in a field).
pub(crate) fn on_key(
    cx: &mut Context<SplatRoot>,
    f: impl Fn(&mut SplatRoot, &Campaign, &ContentIndex, &mut Window, &mut Context<SplatRoot>) + 'static,
) -> KeyHandler {
    let handler = act::<()>(cx, f);
    Box::new(move |window, cx| handler(&(), window, cx))
}

/// Both directions keep their positions, including on the first and last pages.
/// The changing count, when present, comes after the buttons.
fn page_actions(
    host: reader::Host,
    previous: Option<usize>,
    next: Option<usize>,
    cx: &Context<SplatRoot>,
    choose: impl Fn(&mut SplatRoot, usize) + Copy + 'static,
) -> gpui::Div {
    kit::button::line(
        [
            (
                "world-previous",
                "Previous",
                previous,
                "This is the first page.",
            ),
            ("world-next", "Next", next, "This is the last page."),
        ]
        .map(|(id, label, target, reason)| {
            kit::Button::quiet(host.id(id), label)
                .blocked(target.is_none().then_some(reason))
                .on_click(kit::clicked(cx, move |root| {
                    if let Some(target) = target {
                        choose(root, target);
                    }
                }))
        }),
    )
    .pl(theme::S)
}

/// Discarding a draft has no Undo. Enter keeps the draft.
fn discard_menu(
    id: impl Into<gpui::ElementId>,
    trigger: kit::Button,
    heading: impl Into<gpui::SharedString>,
    action: &'static str,
    cx: &Context<SplatRoot>,
    discard: impl Fn(&mut SplatRoot) + 'static,
) -> kit::MenuButton {
    kit::MenuButton::new(id, trigger)
        .heading(heading)
        .item(kit::MenuItem::new("Keep draft").on_click(|_, _, _| {}))
        .item(
            kit::MenuItem::new(action)
                .removal()
                .rule_before()
                .destructive()
                .on_click(kit::clicked(cx, discard)),
        )
}

/// The Undo scope of the page's right side (the open note, the forms, the checks): its results
/// and its controls share it, whichever view it shows (`kit::undo_key`).
pub(super) fn detail_scope() -> kit::UndoScope {
    kit::UndoScope::new("world-detail")
}

/// The page.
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
    let width = root.page_width(window, cx);
    let wide = width >= px(1040.0);
    let directory = matches!(root.app.world_page.layout(), Layout::Directory(_));
    if let Some(index) = &index {
        root.app.world_page.refresh(index, &campaign);
    }
    let has_connections = index.as_ref().is_some_and(|index| {
        let crate::world::page::Pane::Note(at) = root.app.world_page.pane(index) else {
            return false;
        };
        reader::has_connections(root, &index.items[at], index)
    });
    root.pages.world.separate_connections =
        wide && has_connections && !root.pages.world.hide_connections;
    let empty = index
        .as_ref()
        .is_some_and(|index| root.app.world_page.is_empty(index));
    let header = header(root, index.as_deref(), empty, has_connections, window, cx);
    let page = div()
        .key_context("World")
        .on_action(cx.listener(escape))
        .flex()
        .flex_col()
        .size_full()
        .child(header);
    let Some(index) = index else {
        // The notes are still loading.
        return page
            .child(kit::secondary_text("Loading notes…"))
            .into_any_element();
    };
    if empty {
        return page
            .child(super::page_empty(
                crate::Page::World,
                icons::WORLD,
                "No world notes yet",
                Some("Make a note for a person or a place."),
                Some(new_menu("world-empty-new", false, true, cx)),
            ))
            .into_any_element();
    }
    let dialog = files::dialog(root, &index, window, cx);
    let list_width = if directory {
        (width * 0.4).min(px(LIST_RANGE.end))
    } else {
        (width * 0.18).clamp(px(LIST_WIDTH), px(LIST_RANGE.end))
    };
    let visible_width = kit::edge::column_width(kit::edge::WORLD.key(), cx).map_or(list_width, px);
    let list = list::render(root, &index, visible_width, window, cx);
    let pane = panes::render(root, &campaign, &index, window, cx);
    let pane = if root.pages.world.separate_connections
        && let crate::world::page::Pane::Note(at) = root.app.world_page.pane(&index)
    {
        let connections = reader::connections(root, &index.items[at], &index, cx);
        div()
            .size_full()
            .max_w(theme::LIST_MEASURE + px(540.0))
            .child(
                kit::Columns::new("world-reading")
                    .rest(div().size_full().pr(theme::S).child(pane))
                    .column(
                        (width * 0.27).min(px(500.0)),
                        px(224.0)..px(500.0),
                        div().size_full().pl(theme::L).child(
                            kit::Pane::new(("world-context", at))
                                .flush()
                                .scope(&detail_scope())
                                .child(connections),
                        ),
                    ),
            )
            .into_any_element()
    } else {
        pane
    };
    page.child(
        div().flex_1().min_h_0().child(
            kit::Columns::new(if directory {
                "world-directory-columns"
            } else {
                "world-columns"
            })
            .column(
                list_width,
                px(LIST_RANGE.start)..px(LIST_RANGE.end),
                div().size_full().pr(theme::S).child(list),
            )
            .saved(kit::edge::WORLD)
            .rest(div().size_full().pl(theme::L).child(pane)),
        ),
    )
    .children(dialog)
    .into_any_element()
}

/// Escape on the page: an open picker closes, else the root's Escape goes on (Lookup, the notes
/// panel).
fn escape(root: &mut SplatRoot, _: &Escape, _: &mut Window, cx: &mut Context<SplatRoot>) {
    if root.app.world_page.reader.escape() {
        cx.notify();
    } else {
        cx.propagate();
    }
}

/// The focused Status and text fields already took Ctrl+S. Route it to the visible
/// creation or repair action only.
pub(crate) fn save_key(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) {
    let Some((campaign, index)) = world(root) else {
        return;
    };
    let page = &mut root.app.world_page;
    let texts = page.reader.texts().clone();
    match page.pane(&index) {
        crate::world::page::Pane::Repair
            if page
                .repair_mut()
                .is_some_and(|repair| repair.press_save(&texts, &campaign)) =>
        {
            page.repair_saved(&campaign);
        }
        crate::world::page::Pane::Creation if page.new_kind().is_some() => {
            page.create(&campaign, &index)
        }
        crate::world::page::Pane::Creation => {
            page.card_act(crate::world::page::CardAct::Save, &campaign, &index);
        }
        _ => {}
    }
    cx.notify();
}

/// The header (M0603): the title and its count, `New ▾`, the count of notes that need fixing
/// with its menu of them, and the count that cannot be read, which opens the first one's
/// repair. The actions follow the title.
fn header(
    root: &mut SplatRoot,
    index: Option<&ContentIndex>,
    empty: bool,
    has_connections: bool,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = theme::colors();
    let (count, fixing, unreadable) = index
        .map(crate::world::page::WorldPage::header_counts)
        .unwrap_or_default();
    let mut line = kit::wrapping_row()
        .gap(theme::S)
        .min_h(theme::Density::Scan.control())
        .child(
            kit::flex_row()
                .items_baseline()
                .gap(theme::S + theme::XS)
                .child(kit::text(theme::Type::Title, c.text, "World").whitespace_nowrap())
                .when_some(count, |title, count| {
                    title.child(kit::secondary_text(count))
                }),
        )
        .when(!empty, |line| {
            line.child(
                kit::Segmented::new(
                    "world-view",
                    ["Outline", "Directory", "Storylines"],
                    match root.app.world_page.layout() {
                        Layout::Storylines | Layout::Reminders => 2,
                        Layout::Directory(_) => 1,
                        _ => 0,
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
                    _ => {}
                })),
            )
        })
        .when(!empty, |line| {
            line.child(new_menu("world-new", index.is_none(), false, cx))
        });
    if let (Some(fixing), Some(index)) = (fixing, index) {
        let mut menu = kit::StatusMenu::new(
            "world-fixing",
            kit::Status::new(icons::WARN, fixing, c.result.warning),
        );
        // The rows are built only while the menu is open: a closed menu costs nothing however
        // many notes need fixing.
        let open = kit::menu::is_open(&gpui::ElementId::from("world-fixing"), window, cx);
        if open {
            for at in index.note_faults().listed() {
                let id = index.items[at].entry.id;
                menu = menu.item(
                    kit::MenuItem::keyed(id.to_string(), index.items[at].entry.name.clone())
                        .on_click(act(cx, move |root, _, _, _, _| {
                            root.app.world_page.press_note(id)
                        })),
                );
            }
        }
        line = line.child(menu);
    }
    if let Some(unreadable) = unreadable {
        line = line.child(
            kit::status_link(
                "world-unreadable",
                kit::Status::new(icons::ERROR, unreadable, c.result.error),
            )
            .on_click(act(cx, |root, campaign, index, _, _| {
                root.app.world_page.press_unreadable(campaign, index);
            })),
        );
    }
    line = line.when(has_connections, |line| {
        line.child(
            kit::Button::quiet(
                "world-connections",
                if root.pages.world.hide_connections {
                    "Show connections"
                } else {
                    "Hide connections"
                },
            )
            .on_click(kit::clicked(cx, |root| {
                root.pages.world.hide_connections = !root.pages.world.hide_connections
            })),
        )
    });
    kit::v_flex()
        .w_full()
        .flex_none()
        .child(line)
        .child(kit::rule().mt(theme::LINE_GAP))
        .child(kit::gap(theme::L))
        .into_any_element()
}

/// `New ▾` and its choices. `…` marks a choice
/// that asks for a name first. Blocked while the notes load.
fn new_menu(
    id: &'static str,
    loading: bool,
    first: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let mut menu = kit::MenuButton::new(
        id,
        kit::Button::primary_when(first, (id, 0u32), format!("New {}", icons::DOWN))
            .icon(icons::ADD)
            .name("New ▾")
            .blocked(loading.then_some("Wait for the notes to load before creating a note.")),
    );
    for (word, kind) in [
        ("Note…", "note"),
        ("NPC…", "npc"),
        ("Location…", "location"),
        ("Storyline…", "storyline"),
        ("Generate NPC", "generate"),
    ] {
        menu = menu.item(
            kit::MenuItem::new(word).on_click(kit::clicked(cx, move |root| {
                let index = root.app.lookup.index();
                root.app.world_page.press_new(kind, index.as_deref());
            })),
        );
    }
    menu.into_any_element()
}
