//! The pages, one folder each. The shell (`gui::SplatRoot`) calls each through the functions here.
//! A page keeps its GPUI state in [`States`], and draws only its content: the page area around it
//! holds the keyboard while no control has it.
use super::SplatRoot;
use crate::Page;
use gpui::{AnyElement, Context, Div, InteractiveElement, IntoElement, Stateful, Window, div};

pub mod campaigns;
pub(crate) mod canvas;
pub mod encounters;
pub(crate) mod filters;
pub mod library;
pub mod lookup;
pub mod party;
pub mod reader;
pub mod run;
pub(super) mod save;
pub mod screen;
pub mod sessions;
pub mod settings;
pub mod timeline;
pub mod trackers;
pub mod world;

#[derive(Default)]
pub struct States {
    pub(crate) save: save::Focus,
    pub(crate) editor_drafts: crate::gui::links::EditorDrafts,
    pub campaigns: campaigns::State,
    pub(crate) canvas: canvas::State,
    pub encounters: encounters::State,
    pub library: library::State,
    pub lookup: lookup::State,
    pub party: party::State,
    #[cfg(test)]
    pub reader: reader::State,
    pub run: run::State,
    pub(crate) rolls: super::live_rolls::History,
    pub screen: screen::State,
    pub sessions: sessions::State,
    pub settings: settings::State,
    pub timeline: timeline::State,
    pub trackers: trackers::State,
    pub world: world::State,
    pub lists: crate::gui::kit::ListPlaces,
}

pub(crate) fn init(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    lookup::init(root, window, cx);
    reader::init(root, window, cx);
    run::init(root, window, cx);
    sessions::init(root, cx);
}

/// Once per frame, before anything draws.
pub(crate) fn poll(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    encounters::poll(root, window, cx);
    library::poll(root);
    lookup::poll(root, window, cx);
    party::poll(root, window, cx);
    run::poll(root, window, cx);
    screen::poll(root, window, cx);
    sessions::poll(root);
    settings::poll(root, window, cx);
    timeline::poll(root, window, cx);
    world::poll(root);
}

/// Once per frame, after [`poll`]: a reader’s typed jump to a heading ends unless its pane still
/// shows the jump’s note.
pub(crate) fn end_heading_asks(root: &mut SplatRoot) {
    let world = world::reading(root);
    root.pages.world.jump.asked.shown(world.as_ref());
    let lookup = lookup::reading(root);
    root.pages.lookup.jump.asked.shown(lookup.as_ref());
    let library = library::reading(root);
    root.pages.library.asked.shown(library.as_ref());
}

pub(crate) fn render_page(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    match root.app.page {
        Page::Screen => screen::render(root, window, cx),
        Page::Run => run::render(root, window, cx),
        Page::Encounters => encounters::render(root, window, cx),
        Page::Sessions => sessions::render(root, window, cx),
        Page::Timeline => timeline::render(root, window, cx),
        Page::World => world::render(root, window, cx),
        Page::Party => party::render(root, window, cx),
        Page::Library => library::render(root, window, cx),
        // The shell draws them, with their tabs.
        Page::Campaign | Page::Settings => div().into_any_element(),
    }
}

/// A page’s empty state: what the page is for, `then` what more the state says, and the DM’s first
/// step.
pub(crate) fn page_empty(
    page: Page,
    icon: &'static str,
    title: impl Into<gpui::SharedString>,
    then: Option<&str>,
    action: impl IntoElement,
) -> Div {
    super::kit::empty_state(icon, title, page.says(then), Some(action))
}

/// Ctrl+N when no button of the page has the key, as in an editor or while the page is read.
fn claim_new(root: &SplatRoot, window: &Window, cx: &mut Context<SplatRoot>) {
    let (words, open): (_, fn(&mut SplatRoot)) = match root.app.page {
        Page::Sessions => ("New session or template", sessions::new_item),
        Page::Encounters => ("New encounter or group", encounters::new_item),
        Page::Timeline => {
            let blocked = root.app.timeline.add_blocked();
            let words = blocked.unwrap_or("Choose an event to add");
            (words, timeline::new_item)
        }
        Page::Party => (party::NEW_CHARACTER, party::new_item),
        _ => return,
    };
    let press = super::kit::on_act(cx, open);
    super::kit::new_key::claim(words, press, window, cx);
}

/// The keys of the page shown, on its page area: they work while the area or a control in it has the
/// keyboard.
pub(crate) fn keys(
    root: &SplatRoot,
    area: Stateful<Div>,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Stateful<Div> {
    let page = root.app.page;
    claim_new(root, window, cx);
    let shell = cx.entity();
    // The act updates the shell itself, so the shell is only read here.
    let area = area.on_action(move |_: &super::keys::NewItem, window, cx| {
        let root = shell.read(cx);
        if root.app.content_page() == Some(page) && !root.modal_open(window, cx) {
            super::kit::new_key::press(window, cx);
        }
    });
    match page {
        Page::Run => run::page_keys(area, cx),
        Page::Library => library::page_keys(area, cx),
        // The screen’s keys are the root’s (`screen::key_down`).
        Page::Screen
        | Page::Encounters
        | Page::Sessions
        | Page::Timeline
        | Page::World
        | Page::Party
        | Page::Campaign
        | Page::Settings => area,
    }
}

/// F2 that no list took: rename what the page shows. A side panel keeps its keys.
pub(crate) fn rename_key(
    root: &mut SplatRoot,
    event: &gpui::KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    // A card of a canvas beside the session has no name here.
    let on_card = canvas::board_focus(root);
    if !super::keys::renames(event, cx)
        || root.modal_open(window, cx)
        || on_card.is_some_and(|board| board.contains_focused(window, cx))
        || !root.focus.contains_focused(window, cx)
    {
        return;
    }
    let taken = match root.app.page {
        Page::World => world::rename(root),
        Page::Library => library::rename(root, window, cx),
        Page::Sessions => sessions::rename(root),
        _ => false,
    };
    if taken {
        cx.stop_propagation();
        cx.notify();
    }
}

/// Ctrl+S on the page shown. The root (`SplatRoot::save`) asks the Notes panel and Lookup first.
pub(crate) fn save_key(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) {
    if root.app.content_page().is_none() {
        return;
    }
    match root.app.page {
        Page::Encounters => encounters::save_key(root, cx),
        Page::Sessions => sessions::save_key(root, cx),
        Page::Timeline => timeline::save_key(root, cx),
        Page::World => world::save_key(root, cx),
        Page::Library => library::save_key(root, cx),
        Page::Campaign => campaigns::save_key(root),
        Page::Party => party::save_key(root, cx),
        Page::Settings => settings::save_key(root),
        Page::Screen | Page::Run => {}
    }
}
