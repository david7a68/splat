//! The page areas, one folder each. The shell (`gui::SplatRoot`) calls each area through the
//! hooks below.
//!
//! Every area has:
//! - `State`: its GPUI-only state (scroll handles, focus handles, which row a menu is open on),
//!   kept in `SplatRoot::pages`. The app's own state stays in `root.app` (`crate::Splat`).
//! - `init(root, window, cx)`: once, when the root is built.
//! - `poll(root, window, cx)`: once per frame, before anything draws (after the background polls,
//!   before `Splat::route`).
//! - its render hooks, each `fn(&mut SplatRoot, &mut Window, &mut Context<SplatRoot>) ->
//!   AnyElement`: the page (`render`), and the bands and panels the shell places for it.
//!
//! A page draws only its content. The shell wraps it in the page area (`SplatRoot::page_area`),
//! the one element that holds the keyboard while no control has it; a page's keys hang on that
//! wrapper through [`keys`], and no page makes a focusable element around its content (the
//! design lint's `page-focus` rule counts every focus handle in this folder).
use super::SplatRoot;
use crate::Page;
use gpui::{AnyElement, Context, Div, IntoElement, Stateful, Window, div};

pub mod campaigns;
pub mod encounters;
pub mod library;
pub mod lookup;
pub mod party;
pub mod reader;
pub mod run;
pub mod screen;
pub mod sessions;
pub mod settings;
pub mod timeline;
pub mod trackers;
pub mod world;

/// Every area's GPUI-only state.
#[derive(Default)]
#[allow(
    dead_code,
    reason = "each page keeps its GPUI state here; some fields wait for their page"
)]
pub struct States {
    pub campaigns: campaigns::State,
    pub encounters: encounters::State,
    pub library: library::State,
    pub lookup: lookup::State,
    pub party: party::State,
    pub reader: reader::State,
    pub run: run::State,
    pub screen: screen::State,
    pub sessions: sessions::State,
    pub settings: settings::State,
    pub timeline: timeline::State,
    pub trackers: trackers::State,
    pub world: world::State,
    /// Each list's place in this window (`kit::list_place`).
    pub lists: crate::gui::kit::ListPlaces,
    /// Each note's one owner of its heading folds in this window (`NoteFolds`).
    pub note_folds: NoteFolds,
}

/// A note whose words a view writes in, by its one draft: the Sessions draft of a session's
/// note, or a campaign note's (`world::texts`, shared by World, Lookup and a tile).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum NoteOf {
    Session(uuid::Uuid),
    World {
        campaign: uuid::Uuid,
        id: uuid::Uuid,
    },
}

/// Each note's one owner of its heading folds in this window, by its note
/// (`kit::NoteEditor::folds`): every view of the note in Write (the Session page and the Notes
/// panel, World and Lookup, a DM screen tile) draws the same folds. An owner lives as long as
/// the window: a fold is kept while the note is open and while it is closed, never saved; its
/// key and its body's bytes say whether it still holds (`NoteFolds::follow`).
#[derive(Default)]
pub struct NoteFolds(
    std::collections::HashMap<
        NoteOf,
        gpui::Entity<splat_content_ui::note_editor::folds::NoteFolds>,
    >,
);

impl NoteFolds {
    /// The owner of `note`'s folds in this window: made the first time a view asks.
    pub(crate) fn of(
        &mut self,
        note: NoteOf,
        cx: &mut gpui::App,
    ) -> gpui::Entity<splat_content_ui::note_editor::folds::NoteFolds> {
        use gpui::AppContext as _;
        self.0
            .entry(note)
            .or_insert_with(|| cx.new(|_| Default::default()))
            .clone()
    }
}

/// Each area's `init`, once, when the root is built.
pub(crate) fn init(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    campaigns::init(root, window, cx);
    encounters::init(root, window, cx);
    library::init(root, window, cx);
    lookup::init(root, window, cx);
    party::init(root, window, cx);
    reader::init(root, window, cx);
    run::init(root, window, cx);
    screen::init(root, window, cx);
    sessions::init(root, window, cx);
    settings::init(root, window, cx);
    timeline::init(root, window, cx);
    trackers::init(root, window, cx);
    world::init(root, window, cx);
}

/// Each area's `poll`, once per frame before anything draws.
pub(crate) fn poll(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    campaigns::poll(root, window, cx);
    encounters::poll(root, window, cx);
    library::poll(root, window, cx);
    lookup::poll(root, window, cx);
    party::poll(root, window, cx);
    reader::poll(root, window, cx);
    run::poll(root, window, cx);
    screen::poll(root, window, cx);
    sessions::poll(root, window, cx);
    settings::poll(root, window, cx);
    timeline::poll(root, window, cx);
    trackers::poll(root, window, cx);
    world::poll(root, window, cx);
}

/// Once per frame, after the frame logic has routed what each page and Lookup show and before
/// anything draws: a reader's typed jump to a heading ends unless its pane shows the jump's note
/// (the Library: its file) in that reader (`PaneJump::shown`). Each host's `reading` reads what
/// it shows from its state, so every way it changes counts, drawn or not.
pub(crate) fn end_heading_asks(root: &mut SplatRoot) {
    let world = world::reading(root);
    root.pages.world.jump.asked.shown(world.as_ref());
    let lookup = lookup::reading(root);
    root.pages.lookup.jump.asked.shown(lookup.as_ref());
    let library = library::reading(root);
    root.pages.library.asked.shown(library.as_ref());
}

/// The page shown, by its area's `render`. Settings and Campaign keep their header and tabs in
/// the shell and call their areas per tab (`SplatRoot::settings_page`, `campaign_page`); a page
/// that needs a campaign shows the shell's no-campaign state while none is open.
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
        // Drawn by the shell; listed so the match stays whole.
        Page::Campaign | Page::Settings => div().into_any_element(),
    }
}

/// A page's empty state: its purpose line (`Page::purpose`), then `then` when the state has more
/// to say, and the DM's first step there as `action`. Every page-level empty state is made here,
/// so none can leave out what the page is for.
pub(crate) fn page_empty(
    page: Page,
    icon: &'static str,
    title: impl Into<gpui::SharedString>,
    then: Option<&str>,
    action: Option<impl IntoElement>,
) -> Div {
    super::kit::empty_state(icon, title, page.says(then), action)
}

/// The keys of the page shown, on the shell's page area (`SplatRoot::page_area`): its key
/// context and its key and action listeners. They hear a key while the page area holds the
/// keyboard and while a control inside the page does. A new page does not compile until it says
/// here which keys it has.
pub(crate) fn keys(
    root: &SplatRoot,
    area: Stateful<Div>,
    cx: &mut Context<SplatRoot>,
) -> Stateful<Div> {
    match root.app.page {
        Page::Run => run::page_keys(root, area, cx),
        Page::Library => library::page_keys(area, cx),
        // The DM screen's keys are the root's, wherever the keyboard is (`screen::key_down`);
        // the others have keys only in their own controls (a field's Escape, a list's arrows),
        // or none.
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

/// Ctrl+S on the page shown (the root's one owner, `SplatRoot::save`, calls it after the Notes
/// panel and Lookup's edit form had their turn): each area's `save_key` saves exactly what its own Save would
/// (`DraftState::can_save`). A page that needs a
/// campaign saves nothing while none is open (it shows the no-campaign state).
pub(crate) fn save_key(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) {
    if root.app.page.needs_campaign() && root.app.campaigns.active_campaign().is_none() {
        return;
    }
    match root.app.page {
        Page::Encounters => encounters::save_key(root, cx),
        Page::Sessions => sessions::save_key(root, cx),
        Page::Timeline => timeline::save_key(root, cx),
        Page::World => world::save_key(root, cx),
        Page::Library => library::save_key(root, cx),
        Page::Campaign => campaigns::save_key(root, cx),
        Page::Party => party::save_key(root, cx),
        // The shown tab's form: the campaign details form while it is open, or Recording and
        // processing's settings.
        Page::Settings => settings::save_key(root),
        // No draft that Ctrl+S saves.
        Page::Screen | Page::Run => {}
    }
}
