//! The DM screen (`docs/design-system.md`, The DM screen): tiles on a grid of 12 columns, the
//! band at the page's bottom edge, and the keys that move between tiles and grids. The data is
//! `crate::screen`; this area draws it and keeps the window's own state (focus, scroll places,
//! the dot under the pointer).
//!
//! - `tile`: the one tile contract every kind plugs into (title line, focus look, a `Pane` body
//!   and the wrong-reference state).
//! - `tiles`: one module for each kind.
//! - `band`: the grid's name, its dots and their preview.
//! - `keys`: F6, Shift+F6, Alt+1 to Alt+9, Ctrl+PageUp and Ctrl+PageDown, Ctrl+1 to Ctrl+9.
use crate::gui::theme::{self, L, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{self, ShownGrid, TabId, TabKey, Tile, TileKey, View};
use gpui::{
    AnyElement, Context, FocusHandle, InteractiveElement, IntoElement, ParentElement, Pixels,
    ScrollHandle, StatefulInteractiveElement, Styled, UniformListScrollHandle, Window, div, px,
};
use std::collections::HashMap;

mod arrange;
pub(crate) use arrange::request_trackers;
mod band;
mod grid_search;
mod keys;
pub(crate) mod placement;
pub(crate) use keys::{key_down, save_key};
mod settings;
mod tabs;
mod tile;
pub use tile::ViewState;
mod tiles;
mod viewport;
pub(crate) use tiles::lookup::take_keyboard as lookup_take_keyboard;
use viewport::GridState;

#[cfg(test)]
mod tests;

/// Frame and strip state, keyed by the box on the grid. The strip's state is kept view state:
/// its field's type is bound to [`ViewState`], so a struct declared without `view_state!` (or a
/// reviewed impl) does not fit there.
pub(crate) struct TileState<Tabs: ViewState = tabs::State> {
    pub(crate) focus: FocusHandle,
    tabs: Tabs,
    presented: Option<tabs::Presentation>,
}

/// A tab's window state. What its kind keeps is bound to [`ViewState`] at the field, as the
/// strip's state is in [`TileState`].
pub(crate) struct TabState<Kind: ViewState = tiles::Kept> {
    pub(crate) focus: FocusHandle,
    pub(crate) body: ScrollHandle,
    pub(crate) find: kit::FindHandle,
    pub(crate) rows: UniformListScrollHandle,
    pub(crate) row_focus: tile::RowFocus,
    pub(crate) kind: Kind,
}

/// A campaign switch starts fresh. A new read drops state for grids, tiles and tabs that left.
pub(crate) struct Loaded {
    draft_editor: splat_content::recovery::Editor,
    campaign: Option<uuid::Uuid>,
    file: screen::ScreenFile,
    /// The revision of the read it was matched to.
    seen: Option<crate::design::memo::Revision>,
    grids: HashMap<screen::GridId, GridState>,
    tiles: HashMap<TileKey, TileState>,
    tabs: HashMap<TabKey, TabState>,
    edits: settings::Edits,
    rehearsing: bool,
    /// A control in any live reader can undo this task until the draft changes.
    task: Option<splat_content_ui::note_editor::history::BodyRevision>,
    resume: Option<settings::Field>,
}

impl Loaded {
    fn new(file: screen::ScreenFile, campaign: Option<uuid::Uuid>) -> Self {
        Self {
            draft_editor: Default::default(),
            file,
            campaign,
            seen: None,
            grids: HashMap::new(),
            tiles: HashMap::new(),
            tabs: HashMap::new(),
            edits: Default::default(),
            rehearsing: false,
            task: None,
            resume: None,
        }
    }

    fn tile(&mut self, key: &TileKey, cx: &mut gpui::App) -> &mut TileState {
        self.tiles.entry(key.clone()).or_insert_with(|| TileState {
            focus: cx.focus_handle(),
            tabs: tabs::State::default(),
            presented: None,
        })
    }
}

type PinOrigin = (crate::Page, crate::design::memo::Revision);

/// This area's GPUI-only state, kept in `root.pages.screen`. The page has no keyboard of its
/// own: the root takes its keys wherever the keyboard is (`keys::key_down`).
#[derive(Default)]
pub struct State {
    placement: Option<placement::Picker>,
    pin_origin: Option<PinOrigin>,
    // Selecting a tab answers on the source page without replacing a layout write's Undo.
    pin_selection: Option<(PinOrigin, String)>,
    drag: Option<placement::Drag>,
    grid_search: Option<grid_search::GridSearch>,
    lookup_return: Option<(TabKey, crate::lookup::LinkVisit)>,
    pub(crate) loaded: Option<Loaded>,
    /// Each grid dot's keyboard focus, in the grids' order.
    pub(crate) dots: Vec<FocusHandle>,
    /// The dot under the pointer: its grid's preview shows.
    pub(crate) hovered_dot: Option<usize>,
    /// Lines that Lookup contributes from its tile or side panel this frame.
    embedded_results: Vec<tile::PageLine>,
    undo_widths: kit::messages::UndoWidths,
    result_scroll: ScrollHandle,
    play_height: std::rc::Rc<std::cell::Cell<Pixels>>,
    /// The page's mode in this window, with its open form or Arrange drag.
    /// It is read through `PageMode::at` ([`ground`]).
    pub(crate) mode: screen::PageMode<Form>,
    /// Arrange mode's own GPUI state (the grid's geometry, the cells in use).
    pub(crate) arrange: arrange::State,
    /// The note a section settings form's path names, with its headings (view state).
    pub(crate) offered: tiles::Offered,
    /// The section tile whose editor holds an input method's composition, found once per frame
    /// ([`poll`]) before any tile or Sessions follows a change: while it holds, nothing replaces
    /// that editor or its draft (`tiles::Composing`).
    pub(crate) composing: Option<tiles::Composing>,
    /// The kept results of the rows contract's test kind (`tiles::test_rows`).
    #[cfg(test)]
    pub(crate) test_rows: tiles::test_rows::Kept,
}

/// The one small form the DM screen can hold open (`screen::Mode::open`).
pub(crate) enum Form {
    /// A tile's settings.
    Settings(settings::Open),
    /// `Rename` of a grid.
    Rename(arrange::RenameOpen),
}

/// One opening of a form. A callback from an earlier opening cannot edit, save or
/// discard the next draft, even if the same target was opened again.
#[derive(Clone, Copy, PartialEq, Eq)]
struct FormOwner(crate::design::memo::Revision);

impl FormOwner {
    fn new() -> Self {
        Self(crate::design::memo::Revised::new(()).revision())
    }

    fn current(self, mode: &mut screen::Mode<Form>) -> Option<&mut Form> {
        let form = mode.form_mut()?;
        let owner = match form {
            Form::Rename(open) => open.owner,
            Form::Settings(open) => open.owner,
        };
        (owner == self).then_some(form)
    }

    /// Leave a refused edit in recovery. Only an explicit choice may discard it.
    fn escape(self, root: &mut SplatRoot, window: &Window, cx: &mut Context<SplatRoot>) {
        if root.app.page != crate::Page::Screen {
            return;
        }
        let mode = mode(root, window, cx);
        let refused = match self.current(mode) {
            Some(Form::Settings(open)) => &open.refused,
            Some(Form::Rename(open)) => &open.refused,
            None => return,
        };
        if refused.is_some() {
            mode.close();
            cx.notify();
        } else {
            self.close(root, window, cx);
        }
    }

    fn close(self, root: &mut SplatRoot, window: &Window, cx: &mut Context<SplatRoot>) {
        if root.app.page == crate::Page::Screen {
            let ground = ground(root, window, cx);
            root.pages
                .screen
                .finish_edit(self, &ground, &root.app.screen);
            cx.notify();
        }
    }
}

impl screen::ScreenForm for Form {
    fn opens_in_play(&self) -> bool {
        match self {
            Self::Settings(open) => open.opens_in_play(),
            Self::Rename(_) => false,
        }
    }

    fn grid(&self) -> Option<&screen::GridId> {
        match self {
            Self::Settings(open) => Some(open.grid()),
            Self::Rename(open) => open.pending.target().map(screen::GridKey::grid),
        }
    }

    fn read_again(&mut self) {
        match self {
            Self::Settings(open) => open.read_again(),
            Self::Rename(open) => open.read_again(),
        }
    }
}

impl State {
    /// Match the window's state to the DM screen as read: another campaign starts afresh; a new
    /// read keeps the state of each tile it still holds. Constant time while nothing was read
    /// again. `Some` when what was read changed since the last frame, with the tiles that left
    /// the screen by it: the caller ends their state through [`tiles_hidden`], the one event of
    /// a tile that leaves, whatever the cause.
    fn follow(&mut self, screen: &screen::DmScreen, campaign: Option<uuid::Uuid>) -> Option<Left> {
        let Some(file) = screen.file() else {
            self.loaded = None;
            self.mode = Default::default();
            return None;
        };
        let revision = screen.revision();
        match &mut self.loaded {
            Some(loaded) if loaded.file == file && loaded.campaign == campaign => {
                if loaded.seen == Some(revision) {
                    return None;
                }
                loaded.seen = Some(revision);
                self.result_scroll = ScrollHandle::new();
                if let Ok(screen) = screen.screen() {
                    let grids: std::collections::HashSet<_> =
                        screen.grids().iter().map(|grid| &grid.id).collect();
                    loaded.grids.retain(|grid, _| grids.contains(grid));
                }
                let gone: Vec<TileKey> = loaded
                    .tiles
                    .keys()
                    .filter(|key| !screen.holds(key))
                    .cloned()
                    .collect();
                let tabs = loaded
                    .tabs
                    .keys()
                    .filter(|key| screen.tab(key).is_none())
                    .cloned()
                    .collect();
                Some(Left::Removed { tiles: gone, tabs })
            }
            loaded => {
                let left = loaded.is_some().then_some(Left::All);
                self.play_height = Default::default();
                self.mode = Default::default();
                *loaded = Some(Loaded {
                    seen: Some(revision),
                    ..Loaded::new(file, campaign)
                });
                Some(left.unwrap_or(Left::Removed {
                    tiles: Vec::new(),
                    tabs: Vec::new(),
                }))
            }
        }
    }

    fn grid(&mut self, id: &screen::GridId) -> &mut GridState {
        self.loaded
            .as_mut()
            .expect("the shown screen")
            .grids
            .entry(id.clone())
            .or_default()
    }

    fn loaded_for(&mut self, file: &screen::ScreenFile) -> &mut Loaded {
        if self
            .loaded
            .as_ref()
            .is_some_and(|loaded| loaded.file != *file)
        {
            self.loaded = None;
        }
        self.loaded
            .get_or_insert_with(|| Loaded::new(file.clone(), None))
    }

    /// The state of the tile `key` names, made the first time it shows.
    pub(crate) fn tile(&mut self, key: &TileKey, cx: &mut gpui::App) -> &mut TileState {
        self.loaded_for(key.file()).tile(key, cx)
    }

    pub(crate) fn tab(&mut self, key: &TabKey, cx: &mut gpui::App) -> &mut TabState {
        let loaded = self.loaded_for(key.file());
        let focus = loaded.tile(key.tile_key(), cx).focus.clone();
        loaded.tabs.entry(key.clone()).or_insert_with(|| TabState {
            focus,
            body: ScrollHandle::new(),
            find: kit::FindHandle::default(),
            rows: UniformListScrollHandle::new(),
            row_focus: tile::RowFocus::default(),
            kind: tiles::Kept::default(),
        })
    }

    pub(crate) fn tab_if(&self, key: &TabKey) -> Option<&TabState> {
        self.loaded.as_ref()?.tabs.get(key)
    }

    fn tiles_hidden(&mut self, left: &Left) {
        let Some(loaded) = self.loaded.as_mut() else {
            return;
        };
        if *left == Left::All {
            for grid in loaded.grids.values_mut() {
                grid.navigated();
            }
        }
        for (key, tile) in &mut loaded.tiles {
            if left.holds_tile(key) {
                tile.presented = None;
                tile.tabs.hidden();
            }
        }
        if let Left::Removed { tiles, tabs } = left {
            for key in tiles {
                loaded.tiles.remove(key);
            }
            for key in tabs {
                loaded.tabs.remove(key);
            }
        }
    }

    pub(crate) fn tile_if(&self, key: &TileKey) -> Option<&TileState> {
        self.loaded.as_ref()?.tiles.get(key)
    }
}

/// The DM screen's keys as the Keys panel shows them (`gui::keys`).
pub(crate) fn key_sections() -> Vec<crate::gui::kit::key_table::Section> {
    keys::sections()
}

/// Once per frame, before anything draws: a composition in a section tile is found, the
/// window's state follows what was read, and a drag whose tile changed or went drops
/// (`Move::Read`).
pub(crate) fn poll(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    // A composition in a section tile holds its note and its draft: the tile's own state, and
    // Sessions' open note for this session's (`Sessions::gv_composing`).
    let composing = tiles::poll_editor(root, window, cx);
    root.app
        .sessions
        .gv_composing(composing.as_ref().and_then(tiles::Composing::session));
    root.pages.screen.composing = composing;
    if let Some(left) = root
        .pages
        .screen
        .follow(&root.app.screen, root.app.campaigns.active_id())
    {
        // A read that drops a tile (a sync, an edit by hand) is one more way a tile leaves.
        tiles_hidden(root, &left);
        let ground = ground(root, window, cx);
        let _ = root
            .pages
            .screen
            .mode
            .at(&ground, &root.app.screen)
            .go(screen::Move::Read, &root.app.screen);
    }
    State::open_draft(root, window, cx);
}

/// What the page shows now: the one decision that drawing and the keys both take. The grid
/// shows in play, rehearsal and Arrange. The last two need no active session.
pub(crate) fn view(root: &mut SplatRoot) -> Option<View> {
    let arranging = root.pages.screen.mode.last().holds_grid();
    view_with(root, arranging)
}

/// A Due jump or keyboard command must also bring the active Lookup tile into view.
pub(crate) fn reveal_lookup(root: &mut SplatRoot) {
    if root.app.lookup.place() == crate::lookup::Place::Tile
        && let Some(View::Grid(shown)) = view(root)
        && let Some(key) = shown.lookup_tab()
    {
        root.pages.screen.grid(key.grid()).reveal = Some(key.tile().clone());
    }
}

fn rehearsing(root: &SplatRoot) -> bool {
    root.pages
        .screen
        .loaded
        .as_ref()
        .is_some_and(|loaded| loaded.rehearsing)
}

/// The view as it is with Arrange on (`arranging`) or as the mode is.
fn view_with(root: &mut SplatRoot, arranging: bool) -> Option<View> {
    let played = root.app.sessions.played_session() != crate::sessions::page::Played::No;
    if played && let Some(loaded) = &mut root.pages.screen.loaded {
        loaded.rehearsing = false;
    }
    root.app.screen.view(
        root.app.campaigns.active_id(),
        played || arranging || rehearsing(root),
        &root.app.screen_kept,
    )
}

/// The ground `Arrange` starts on: the grid, played or not.
pub(super) fn ground_to_arrange(root: &mut SplatRoot) -> screen::Ground {
    ground_of(view_with(root, true).as_ref())
}

/// A handler checks the file and grid at the event before it reads the mode.
pub(crate) fn ground(root: &mut SplatRoot, _window: &Window, _cx: &gpui::App) -> screen::Ground {
    ground_of(view(root).as_ref())
}

pub(super) fn ground_of(view: Option<&View>) -> screen::Ground {
    match view {
        Some(View::Grid(shown)) => screen::Ground::Grid(shown.grid.id.clone()),
        Some(View::Fault(_)) => screen::Ground::Unreadable,
        Some(View::NotPlayed) | None => screen::Ground::NoGrid,
    }
}

/// The page's mode at this event, brought up to date with its ground (`PageMode::at`).
pub(crate) fn mode<'r>(
    root: &'r mut SplatRoot,
    window: &Window,
    cx: &gpui::App,
) -> &'r mut screen::Mode<Form> {
    let ground = ground(root, window, cx);
    root.pages.screen.mode.at(&ground, &root.app.screen)
}

/// Show grid `grid` of `campaign`'s DM screen, with the page's mode (`Kept::show`).
/// A change of grid hides the tiles of the grid shown before ([`tiles_hidden`]).
pub(super) fn show_grid(root: &mut SplatRoot, campaign: uuid::Uuid, grid: &screen::GridId) {
    let was = match view(root) {
        Some(View::Grid(shown)) => Some(shown.grid.id.clone()),
        _ => None,
    };
    let app = &mut root.app;
    app.screen_kept
        .show(campaign, grid, &mut root.pages.screen.mode, &app.screen);
    if was.as_ref() != Some(grid) {
        tiles_hidden(root, &Left::All);
    }
}

/// Which tiles leave the screen ([`tiles_hidden`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Left {
    /// Every tile: another grid shows, Arrange begins, another page or campaign shows.
    All,
    /// The file no longer holds these objects.
    Removed {
        tiles: Vec<TileKey>,
        tabs: Vec<TabKey>,
    },
}

impl Left {
    fn holds_tile(&self, key: &TileKey) -> bool {
        match self {
            Self::All => true,
            Self::Removed { tiles, .. } => tiles.contains(key),
        }
    }
}

/// DM screen tiles leave the screen: another grid shows (`show_grid`), Arrange begins
/// (`arrange::go`), another page shows (`SplatRoot::frame_logic`), or a read of the file no
/// longer holds a tile (`poll`). The one event for every state a tile holds that lives only
/// while the tile shows, at the event that hides it, so no later key of the same batch reaches
/// it and none shows again when the tile does (also when a sync brings back a tile with the same
/// id): each kind's own (`tiles::Kept::hidden`, the entry tile's `+` search), the `/` menu
/// opened in a section tile (its owner, the Sessions note's menu), and an amount field opened in
/// a tile and why a tile's act recorded nothing (their owner, `Trackers::tiles_hidden`). A
/// section tile's editor, caret and scroll place stay while the file holds the tile: they are
/// the grid's.
pub(crate) fn tiles_hidden(root: &mut SplatRoot, left: &Left) {
    if matches!(left, Left::Removed { tiles, tabs } if tiles.is_empty() && tabs.is_empty()) {
        return;
    }
    if *left == Left::All {
        root.pages.sessions.planner.notes_origin = None;
        root.pages.screen.arrange.hint = None;
        root.pages.screen.mode.left_play(&root.app.screen);
    }
    if let Left::Removed { tabs, .. } = left {
        for key in tabs {
            root.app.screen.end_tab_refusal(key);
        }
    }
    root.pages.screen.tiles_hidden(left);
    let gone = |grid: &str, tab: &str| match left {
        Left::All => true,
        Left::Removed { tabs, .. } => tabs
            .iter()
            .any(|key| key.grid().0 == grid && key.local_name() == tab),
    };
    root.app.trackers.tiles_hidden(&gone);
    if matches!(left, Left::Removed { .. }) {
        root.app.trackers.forget_tiles(&gone);
    }
    // A rest asked in a party tab that left asks no more (its owner, `Rests::end_asks`).
    root.app.rests.end_asks(|asked_in| match asked_in {
        crate::rests::AskedIn::Tile { grid, tile } => gone(grid, tile),
        crate::rests::AskedIn::Plan(_) => false,
    });
}

fn tab_hidden(root: &mut SplatRoot, key: &TabKey) {
    let gone = |grid: &str, tab: &str| grid == key.grid().0 && tab == key.local_name();
    root.app.trackers.tiles_hidden(&gone);
    root.app.rests.end_asks(|asked_in| match asked_in {
        crate::rests::AskedIn::Tile { grid, tile } => gone(grid, tile),
        crate::rests::AskedIn::Plan(_) => false,
    });
    root.app.screen.end_tab_refusal(key);
}

fn selected<'a>(
    root: &SplatRoot,
    key: &TileKey,
    tile: &'a Tile,
) -> Option<screen::SelectedTab<'a>> {
    selected_on(root, key.grid(), tile)
}

fn selected_on<'a>(
    root: &SplatRoot,
    grid: &screen::GridId,
    tile: &'a Tile,
) -> Option<screen::SelectedTab<'a>> {
    let preferred = root
        .app
        .campaigns
        .active_id()
        .and_then(|campaign| root.app.screen_kept.tab(campaign, grid, &tile.id));
    tile.tabs().selected(preferred)
}

type Titles = HashMap<screen::TileId, screen::Title>;

/// A pin remembers its original words for when the note is gone. Readers and controls
/// use the current name whenever the reference still resolves.
fn live_title(root: &SplatRoot, kind: &screen::Kind) -> screen::Title {
    if let screen::Kind::Entry(pin) = kind
        && let Some(index) = root.app.lookup.index()
        && let screen::resolved::Resolved::One(one) = pin.entry.resolve(&index)
    {
        return screen::Title::Words(index.items[one.at()].entry.name.clone());
    }
    kind.title()
}

/// The full source is available to keyboard and pointer users even in a narrow strip.
fn source_name(root: &SplatRoot, kind: &screen::Kind) -> Option<String> {
    match kind {
        screen::Kind::Section(section) => Some(match &section.target {
            screen::Target::Note(path) => path.clone(),
            screen::Target::ThisSession => "This session".to_owned(),
        }),
        screen::Kind::Entry(pin) => {
            if let Some(index) = root.app.lookup.index()
                && let screen::resolved::Resolved::One(one) = pin.entry.resolve(&index)
            {
                Some(index.result_detail(one.at()))
            } else {
                Some(pin.entry.as_str().to_owned())
            }
        }
        _ => None,
    }
}

fn tab_names(root: &SplatRoot, tabs: &screen::Tabs) -> Vec<(String, String)> {
    let mut seen = HashMap::new();
    let labels = tabs
        .as_slice()
        .iter()
        .map(|tab| {
            let title = live_title(root, tab.kind()).to_string();
            *seen.entry(title.clone()).or_insert(0) += 1;
            let detail = source_name(root, tab.kind())
                .map_or_else(|| title.clone(), |source| format!("{title} · {source}"));
            (title, detail)
        })
        .collect::<Vec<_>>();
    let mut counts = HashMap::new();
    let mut labels: Vec<_> = labels
        .into_iter()
        .zip(tabs.as_slice())
        .map(|((title, detail), tab)| {
            let name = if seen[&title] == 1 {
                title
            } else if let screen::Kind::Entry(pin) = tab.kind()
                && let Some(index) = root.app.lookup.index()
                && let screen::resolved::Resolved::One(one) = pin.entry.resolve(&index)
                && let Some(source) = index.items[one.at()].source_label()
            {
                format!("{title} · {source}")
            } else {
                detail.clone()
            };
            *counts.entry(name.clone()).or_insert(0) += 1;
            (name, detail)
        })
        .collect();
    // Two copies from the same source still need distinct names.
    for (at, (name, detail)) in labels.iter_mut().enumerate() {
        if counts[name.as_str()] > 1 {
            *name = format!("{} · {name}", at + 1);
            *detail = format!("{} · {detail}", at + 1);
        }
    }
    labels
}

/// A destination names the visible tab in this window. Number only repeated labels,
/// using the same reading order as Alt+number. The saved tile has no selected tab.
fn destinations(root: &SplatRoot, grid: &screen::Grid) -> Titles {
    let mut counts = HashMap::new();
    let mut titles = Vec::new();
    for tile in grid.reading_order() {
        let title = if tile.tabs().has_strip()
            && let Some(active) = selected_on(root, &grid.id, tile)
        {
            screen::Title::Words(format!(
                "{} +{}",
                live_title(root, active.tab().kind()),
                tile.tabs().as_slice().len() - 1
            ))
        } else if let Some(active) = selected_on(root, &grid.id, tile) {
            live_title(root, active.tab().kind())
        } else {
            tile.title()
        };
        *counts.entry(title.to_string()).or_insert(0) += 1;
        titles.push((tile.id.clone(), title));
    }
    titles
        .into_iter()
        .enumerate()
        .map(|(at, (id, title))| {
            let title = if counts[title.words()] > 1 {
                screen::Title::Words(format!("Tile {} · {title}", at + 1))
            } else {
                title
            };
            (id, title)
        })
        .collect()
}

struct Swaps {
    shown: std::rc::Rc<ShownGrid>,
    titles: Titles,
}

fn current_tab(root: &SplatRoot, key: &TileKey) -> Option<TabKey> {
    let tile = root.app.screen.tile(key)?;
    Some(key.tab_key(selected(root, key, tile)?.tab()))
}

fn select_tab(
    root: &mut SplatRoot,
    key: &TileKey,
    preferred: Option<TabId>,
    window: &Window,
    cx: &gpui::App,
) {
    let Some(campaign) = root.app.campaigns.active_id() else {
        return;
    };
    if root
        .pages
        .screen
        .lookup_return
        .as_ref()
        .is_some_and(|(from, _)| from.tile_key() == key)
    {
        root.pages.screen.lookup_return = None;
    }
    let old = root
        .pages
        .screen
        .loaded
        .as_mut()
        .and_then(|loaded| loaded.tiles.get_mut(key))
        .and_then(|state| {
            state.tabs.hidden();
            state.presented.take()
        });
    if let Some(old) = old {
        root.pages.screen.grid(key.grid()).navigated();
        tab_hidden(root, old.key());
    }
    root.app
        .screen_kept
        .select_tab(campaign, key.grid(), key.tile(), preferred);
    root.place_lookup(window, cx);
}

fn tab_changed<E>(
    root: &mut SplatRoot,
    result: Result<screen::Committed, E>,
    window: &Window,
    cx: &gpui::App,
) -> bool {
    let Ok(screen::Committed::TabsChanged(change)) = result else {
        return false;
    };
    select_tab(root, &change.tile, change.preferred, window, cx);
    true
}

/// The width the grid lays out in: the page less the scroll bar's lane, and the grid's gap
/// before the lane, so the last column is as clear of the lane as of another column. Worked out
/// at each call from the window and the panels as they are (`SplatRoot::page_width`): the draw
/// and every event read one width, and no event reads the last frame's.
fn room_width(root: &SplatRoot, window: &Window, cx: &gpui::App) -> Pixels {
    root.page_width(window, cx) - theme::SCROLL_BAR_WIDTH - L
}

/// Keep the DM's own setting. Otherwise fit the starter, or give a custom
/// layout taller rows when the window has room for more than a dozen rows.
/// A long grid that already needs scrolling keeps its usual density.
fn row_height(root: &SplatRoot, window: &Window) -> screen::RowHeight {
    let kept = &root.app.screen_kept;
    let grid = root.app.screen.screen().ok().and_then(|screen| {
        let campaign = root.app.campaigns.active_id()?;
        screen.grids().get(kept.shown(campaign, screen))
    });
    fit_rows(root, grid, window)
}

fn fit_rows(root: &SplatRoot, grid: Option<&screen::Grid>, window: &Window) -> screen::RowHeight {
    use screen::RowHeight;
    let kept = &root.app.screen_kept;
    if kept.row_height.is_some() {
        return screen::settings(kept).row_height;
    }
    let room = window.viewport_size().height - theme::Density::Read.row() * 4. - S * 2.;
    let occupied = grid
        .into_iter()
        .flat_map(|g| g.tiles())
        .map(|tile| tile.place.end_row())
        .max()
        .unwrap_or(0);
    // A new empty grid starts at the same pitch as the built-in screen.
    let starter = occupied == 0 || grid.is_some_and(screen::Grid::has_starter_layout);
    let rows = if starter {
        screen::STARTER_ROWS
    } else {
        occupied.max(12)
    };
    let cell = f32::from((room + L) / rows as f32 - L) as i64;
    RowHeight::new(if starter {
        cell
    } else {
        cell.max(i64::from(RowHeight::DEFAULT.get()))
    })
}

/// The grid's measures now: the room's width and the row height as they are at this call, by
/// the function the grid's layout uses ([`gauge_of`]). A drag's every event takes them here.
pub(super) fn gauge(root: &SplatRoot, window: &Window, cx: &gpui::App) -> screen::Gauge {
    let row_height = row_height(root, window).px();
    gauge_of(room_width(root, window, cx), row_height)
}

/// The measures of a grid laid out `width` wide with rows `row_height` high.
fn gauge_of(width: Pixels, row_height: f32) -> screen::Gauge {
    let gap = f32::from(L);
    screen::Gauge {
        viewport: f32::from(width),
        column: screen::column_width(f32::from(width), gap),
        row_height,
        gap,
    }
}

/// The Undo a footer line's press names (the page's footer or a tile's): the bytes go back,
/// and the screen returns to the selection that the act's Undo names.
pub(super) fn undo(
    root: &mut SplatRoot,
    ticket: crate::design::results::Ticket,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let shown = if let Some(tab) = root.app.screen.undo_tab(&ticket) {
        if !tabs::can_leave(root, &tab.tile, window, cx) {
            return;
        }
        current_tab(root, &tab.tile)
    } else {
        None
    };
    root.pages.screen.result_scroll = ScrollHandle::new();
    match root.app.screen.undo(ticket) {
        screen::Undone::PutBack(screen::Shows::TabAdded(_))
            if shown.is_some_and(|key| root.app.screen.tab(&key).is_some()) => {}
        screen::Undone::PutBack(screen::Shows::Tab(tab) | screen::Shows::TabAdded(tab)) => {
            select_tab(root, &tab.tile, tab.preferred, window, cx);
        }
        screen::Undone::PutBack(screen::Shows::Nothing)
        | screen::Undone::NothingPutBack
        | screen::Undone::NotSaved
        | screen::Undone::NotRead
        | screen::Undone::Blocked
        | screen::Undone::Gone => {}
    }
}

/// Escape for a tile on the grid drawn that holds the keyboard (an entry tile's open `+` search
/// closes), before the shell's Escape closes another panel. True when a tile took it.
pub(crate) fn take_escape(root: &mut SplatRoot, window: &mut Window, cx: &mut gpui::App) -> bool {
    // A tile's search accepts input only in Play.
    if root.app.page != crate::Page::Screen || mode(root, window, cx).arranging() {
        return false;
    }
    let Some(View::Grid(shown)) = view(root) else {
        return false;
    };
    shown
        .tiles()
        .into_iter()
        .any(|(key, _)| tiles::entries::take_escape(root, &key, window, cx))
}

/// A link that reveals Lookup in the same box owns one return to its source tab.
fn return_target(root: &SplatRoot) -> Option<&TabKey> {
    let (key, at) = root.pages.screen.lookup_return.as_ref()?;
    let id = root.app.campaigns.active_id()?;
    let screen = root.app.screen.screen().ok()?;
    if root.app.page != crate::Page::Screen
        || &screen.grids()[root.app.screen_kept.shown(id, screen)].id != key.grid()
        || !at.is_current(&root.app.lookup)
    {
        return None;
    }
    root.app.screen.tab(key)?;
    let active = current_tab(root, key.tile_key())?;
    root.app
        .screen
        .tab(&active)?
        .kind()
        .is_lookup()
        .then_some(key)
}

pub(crate) fn can_return(root: &SplatRoot) -> bool {
    return_target(root).is_some()
}

pub(crate) fn return_to_tab(root: &mut SplatRoot, window: &mut Window, cx: &mut gpui::App) -> bool {
    let Some(key) = return_target(root).cloned() else {
        return false;
    };
    root.pages.screen.lookup_return = None;
    tabs::choose(root, &key, window, cx)
}

/// Choose the sibling tab before opening the link. Otherwise Lookup also opens
/// the side panel and leaves it open when Back returns to the source tab.
pub(super) fn lookup_for_link(
    root: &mut SplatRoot,
    from: &TabKey,
    window: &mut Window,
    cx: &mut gpui::App,
    open: impl FnOnce(&mut SplatRoot),
) {
    let lookup = match view(root) {
        Some(View::Grid(grid)) => grid.lookup_tab(),
        _ => None,
    };
    let switched = lookup.is_some_and(|key| {
        key.tile_key() == from.tile_key() && tabs::choose(root, &key, window, cx)
    });
    open(root);
    show_link(root);
    if switched {
        root.pages.screen.lookup_return = Some((from.clone(), root.app.lookup.link_visit()));
        root.app.lookup.take_keyboard();
    }
}

/// A link can open either the side panel or a reader elsewhere in the grid.
fn show_link(root: &mut SplatRoot) {
    if root.app.lookup.place() == crate::lookup::Place::Panel {
        root.app.notes_give_way();
    } else {
        reveal_lookup(root);
    }
}

/// What the page leaves Lookup now (`SplatRoot::place_lookup`): the grid drawn has the Lookup
/// tile, in Play (Lookup is drawn there) or in Arrange (Lookup is drawn nowhere and its keys do
/// nothing), else the side panel. It reads the page's one [`View`] and its mode at this event,
/// so the draw, the side panel and every key that opens Lookup take one decision.
pub(crate) fn lookup_host(
    root: &mut SplatRoot,
    window: &Window,
    cx: &gpui::App,
) -> crate::lookup::Host {
    use crate::lookup::Host;
    if root.app.page != crate::Page::Screen {
        return Host::Free;
    }
    let Some(View::Grid(shown)) = view(root) else {
        return Host::Free;
    };
    let Some(lookup) = shown.lookup_tab() else {
        return Host::Free;
    };
    if mode(root, window, cx).arranging() {
        Host::Arranged
    } else if current_tab(root, lookup.tile_key()).as_ref() == Some(&lookup) {
        Host::Tile
    } else {
        Host::Free
    }
}

/// The page.
pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let view = view(root);
    // Arrange waits with its form while the file cannot be read. A change of grid drops a drag.
    let ground = ground_of(view.as_ref());
    let arranging = root
        .pages
        .screen
        .mode
        .at(&ground, &root.app.screen)
        .arranging();
    // A form that waited while the file could not be read takes the keyboard again.
    if root.pages.screen.mode.take_form_back()
        && matches!(root.pages.screen.mode.last().form(), Some(Form::Rename(_)))
    {
        root.pages.screen.arrange.rename_focus = true;
    }
    // A tile's refusal ends with the grid it was said in, and in Arrange.
    root.app.screen.refusal_stands(ground.grid(), arranging);
    let empty = matches!(view, Some(View::NotPlayed));
    let (body, band, tiles) = match view {
        None => (div().into_any_element(), None, Vec::new()),
        Some(View::NotPlayed) => (not_played(root, cx), None, Vec::new()),
        Some(View::Fault(unreadable)) => {
            (self::unreadable(root, &unreadable, cx), None, Vec::new())
        }
        Some(View::Grid(shown)) => {
            let (area, band, tiles) = grid(root, shown, window, cx);
            (area, Some(band), tiles)
        }
    };
    // A result a tile asked for is in that tile's scope: Lookup's copy of it (Trackers beside the
    // grid shows the same result) gives way, so Ctrl+Z in the tile reaches it.
    let mut asked = tiles;
    if let Some(from @ crate::trackers::view::AskedIn::Tile { .. }) =
        root.app.trackers.result_origin().cloned()
    {
        asked.extend(tracker_result(root, from, window, cx));
    }
    let mut lines: Vec<_> = std::mem::take(&mut root.pages.screen.embedded_results)
        .into_iter()
        .filter(|line| {
            line.order
                .is_none_or(|order| asked.iter().all(|tile| tile.order != Some(order)))
        })
        .collect();
    lines.extend(encounter_result(root, window, cx));
    lines.extend(asked);
    let results = footer(root, lines, window, cx);
    let dialog =
        settings::dialog(root, window, cx).or_else(|| arrange::rename_dialog(root, window, cx));
    page_scope()
        .surface_in(div().id("screen-page"), "DmScreen")
        .flex()
        .flex_col()
        .size_full()
        .children(if arranging {
            arrange::guidance(root, cx)
        } else if rehearsing(root) {
            Some(
                kit::h_flex()
                    .gap(S)
                    .flex_none()
                    .child(
                        kit::Button::secondary("screen-choices", "Session choices")
                            .density(theme::Density::Read)
                            .on_click(cx.listener(|root, _, window, cx| {
                                if let Some(loaded) = &mut root.pages.screen.loaded {
                                    loaded.rehearsing = false;
                                }
                                tiles_hidden(root, &Left::All);
                                root.place_lookup(window, cx);
                                cx.notify();
                            })),
                    )
                    .child(kit::secondary_text("Viewing the grid before play"))
                    .into_any_element(),
            )
        } else {
            let height = root.pages.screen.play_height.clone();
            let bar = super::sessions::planner::play_bar(root, cx);
            // Resume, the play controls and the idle heading share one place.
            // Dismissing a two-line offer must not pull the next target up.
            if let Some(bar) = bar {
                Some(
                    div()
                        .relative()
                        .flex_none()
                        .child(bar)
                        .child(
                            gpui::canvas(
                                |_, _, _| (),
                                move |bounds, (), _, _| height.set(bounds.size.height),
                            )
                            .absolute()
                            .size_full(),
                        )
                        .into_any_element(),
                )
            } else if height.get() > px(0.) {
                Some(
                    kit::h_flex()
                        .flex_none()
                        .h(height.get())
                        .child(kit::text(
                            Type::Title,
                            colors().text,
                            crate::Page::Screen.name(),
                        ))
                        .into_any_element(),
                )
            } else {
                empty.then(|| {
                    kit::page_header(crate::Page::Screen.name(), None, Vec::new())
                        .into_any_element()
                })
            }
        })
        .children(
            root.app
                .screen
                .screen()
                .err()
                .filter(|_| root.app.screen.temporary())
                .map(|fault| {
                    with_folder(
                        root,
                        kit::Message::new(
                            kit::Tone::Warning,
                            "Using the built-in screen. Layout changes are off.",
                        )
                        .detail(kit::secondary_text(fault.words())),
                    )
                }),
        )
        .child(div().flex_1().min_h_0().child(body))
        .children(results)
        .children(band)
        .children(dialog)
        .into_any_element()
}

/// A single paused fight can open directly. A choice or a refusal belongs in Encounters.
pub(super) fn resume_button(
    root: &SplatRoot,
    primary: bool,
    cx: &mut Context<SplatRoot>,
) -> Option<kit::Button> {
    let run = root.app.encounters.paused_run()?;
    let count = root.app.encounters.paused_run_count();
    let id = if primary {
        "screen-resume"
    } else {
        "play-resume"
    };
    if count > 1 {
        return Some(
            kit::Button::primary_when(primary, id, format!("Paused fights ({count})"))
                .icon(icons::RUN)
                .hint("Choose a fight in Encounters")
                .on_click(
                    cx.listener(|root, _, _, cx| root.show_page(crate::Page::Encounters, cx)),
                ),
        );
    }
    let target = run.target();
    Some(
        kit::Button::primary_when(
            primary,
            id,
            format!("{} · {}", crate::encounters::RESUME_FIGHT, run.encounter),
        )
        .name(crate::encounters::RESUME_FIGHT)
        .fit()
        .icon(icons::RUN)
        .hint(format!("Resume “{}”", run.encounter))
        .on_click(kit::clicked(cx, move |root| {
            root.app.sessions.wants_resume = Some(target.clone());
        })),
    )
}

/// Without an active session, offer the current note before creating another one.
/// Give priority to playing a named session, then a paused fight or a new session.
fn not_played(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let fault = root.app.screen.screen().err().cloned();
    let waits = fault.is_some().then_some(ARRANGE_WAITS_FOR_FILE);
    let mut steps = Vec::with_capacity(5);
    let prepared = root.app.sessions.gv_list_playing().and_then(|id| {
        let note = root.app.sessions.gv_note_of(id)?;
        Some((id, note.label(), note.date.clone()))
    });
    let resume = resume_button(root, prepared.is_none(), cx);
    let resumes = resume.is_some();
    let new = kit::Button::primary_when(
        !resumes && prepared.is_none(),
        "screen-new-session",
        "New session",
    )
    .opens_form();
    let rule = if let Some((id, name, date)) = prepared {
        steps.push(
            kit::Button::primary("screen-play", format!("Play session · {name}"))
                .fit()
                .icon(icons::RUN)
                .name(format!("Play {name}"))
                .hint("Play without changing the session date")
                .blocked(
                    root.app
                        .sessions
                        .gv_locked()
                        .then_some("Choose what to keep on the Session page first."),
                )
                .on_click(cx.listener(move |root, _, _, cx| {
                    super::sessions::planner::play_prepared(root, id, cx);
                })),
        );
        if resumes {
            format!(
                "“{name}” is dated {date}. A fight resumed here records events in this session."
            )
        } else {
            format!("“{name}” is dated {date}. Play it now or start a new session.")
        }
    } else if resumes {
        format!("{NOT_PLAYED_RULE} A fight resumed here has no session for its events.")
    } else {
        NOT_PLAYED_RULE.to_owned()
    };
    steps.extend(resume);
    steps.extend([
        new.icon(icons::ADD)
            .blocked(
                root.app
                    .sessions
                    .gv_locked()
                    .then_some("Other sessions wait until you choose what to keep."),
            )
            .on_click(cx.listener(|root, _, _, cx| {
                root.app.sessions.gv_start_new_session();
                root.show_page(crate::Page::Sessions, cx);
            })),
        kit::Button::secondary("screen-view-grid", "View grid")
            .blocked(waits)
            .on_click(cx.listener(|root, _, window, cx| {
                if let Some(loaded) = &mut root.pages.screen.loaded {
                    loaded.rehearsing = true;
                }
                root.place_lookup(window, cx);
                cx.notify();
            })),
        kit::Button::secondary("screen-empty-state-arrange", "Arrange")
            .name("Arrange the DM screen")
            .blocked(waits)
            .on_click(cx.listener(|root, _, window, cx| {
                arrange::go(root, screen::Move::Arrange, window, cx);
            })),
    ]);
    kit::v_flex()
        .size_full()
        .child(crate::gui::pages::page_empty(
            crate::Page::Screen,
            icons::SCREEN,
            "No session is being played",
            Some(&rule),
            kit::v_flex()
                .gap(S)
                .child(kit::empty::steps(steps))
                .children(waits.map(kit::secondary_text)),
        ))
        .children(fault.map(|fault| {
            div()
                .pt(L)
                .max_w(theme::READER_MEASURE)
                .child(fault_message(root, &fault))
        }))
        .into_any_element()
}

/// Why the empty state's `Arrange` waits while `DM screen.json` cannot be read.
const ARRANGE_WAITS_FOR_FILE: &str = "Fix DM screen.json to arrange tiles.";

/// When the DM screen shows a session, after the page's purpose (`Page::purpose`).
pub(crate) const NOT_PLAYED_RULE: &str =
    "Choose Play on the Session page, start round 1, resume a fight or start recording.";

/// `DM screen.json` cannot be read: in the empty state's place, what is wrong and where in plain
/// words, the parser's words in muted `Small` (`outcome::fault_words`), the next step, and
/// `Open the folder`. The rest of the campaign works.
fn unreadable(
    root: &SplatRoot,
    unreadable: &screen::Unreadable,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    kit::v_flex()
        .size_full()
        .child(kit::page_header(
            crate::Page::Screen.name(),
            None,
            Vec::new(),
        ))
        .child(
            div().max_w(theme::READER_MEASURE).child(
                fault_message(root, unreadable).action(
                    kit::Button::secondary("screen-temporary", "Use the built-in screen for now")
                        .on_click(kit::clicked(cx, |root| root.app.screen.use_temporary())),
                ),
            ),
        )
        .into_any_element()
}

/// What is wrong with `DM screen.json` and where, the parser's words, the next step and
/// `Open the folder`: the one message of the file's fault, in the fault view and under the
/// empty state.
fn fault_message(root: &SplatRoot, unreadable: &screen::Unreadable) -> kit::Message {
    let next = if unreadable.line.is_some() {
        "Fix the line in an editor. Splat reads the file again when it changes."
    } else {
        "Splat reads the file again when it changes."
    };
    let message = kit::Message::new(kit::Tone::Error, unreadable.headline())
        .detail(kit::secondary_text(unreadable.words()))
        .detail(kit::body_text(next));
    with_folder(root, message)
}

fn with_folder(root: &SplatRoot, mut message: kit::Message) -> kit::Message {
    if let Some(root_folder) = root.app.screen.root()
        && let Some(url) = crate::design::outcome::file_url(root_folder)
    {
        let hint = root_folder.display().to_string();
        message = message.action(
            kit::Link::new("screen-open-folder", "Open the folder")
                .hint(hint)
                .on_click(move |_, _, cx| cx.open_url(&url)),
        );
    }
    message
}

/// The Undo scope of the page outside every tile (the Arrange band, the page itself): the page's
/// own results are in it (`kit::undo_key`).
fn page_scope() -> kit::UndoScope {
    kit::UndoScope::new("screen-page")
}

/// `scope`: the scope the lines belong to (a tile's, `tile::scope`; Lookup's; the page's),
/// whose Ctrl+Z presses their Undo though they are drawn in the page's footer.
fn result_elements<A: Clone + 'static>(
    root: &mut SplatRoot,
    window: &Window,
    cx: &gpui::App,
    id: impl Into<kit::messages::Footer>,
    scope: &kit::UndoScope,
    lines: Vec<crate::design::outcome::plain::PlainLine<A>>,
    press: impl Fn(crate::design::outcome::Press<A>, &mut Window, &mut gpui::App) + 'static,
) -> Vec<tile::PageLine> {
    // Only visible lines have keys. The older-results section has no ticket or words.
    let show = kit::messages::shown(&lines);
    let keys: Vec<_> = lines
        .iter()
        .filter(|line| show(line))
        .map(|line| match line.ticket_order() {
            Some(order) => (Some(order), None),
            None => (None, Some(line.words.clone())),
        })
        .collect();
    let width = (root.page_width(window, cx) - theme::SCROLL_BAR_WIDTH).min(theme::LIST_MEASURE);
    let rendered = kit::messages::lines_in(
        id,
        scope,
        lines,
        kit::messages::Room {
            width,
            widths: &mut root.pages.screen.undo_widths,
        },
        window,
        cx,
        press,
    );
    keys.into_iter()
        .chain(std::iter::once((None, None)))
        .zip(rendered)
        .map(|((order, said), element)| tile::PageLine {
            order,
            said,
            element,
        })
        .collect()
}

pub(crate) fn begin_results(root: &mut SplatRoot) {
    root.pages.screen.embedded_results.clear();
    root.pages.screen.undo_widths.frame();
}

/// Send lines from Lookup or Trackers to the shared footer while the DM screen is open. They are
/// in Lookup's scope where Lookup is drawn (`lookup::State::undo_scope`): its tile's, or its
/// panel's.
pub(crate) fn embedded_results<A: Clone + 'static>(
    root: &mut SplatRoot,
    window: &Window,
    cx: &gpui::App,
    id: impl Into<kit::messages::Footer>,
    lines: Vec<crate::design::outcome::plain::PlainLine<A>>,
    press: impl Fn(crate::design::outcome::Press<A>, &mut Window, &mut gpui::App) + 'static,
) -> Vec<AnyElement> {
    let scope = root.pages.lookup.undo_scope();
    if root.app.page == crate::Page::Screen {
        let lines = result_elements(root, window, cx, id, &scope, lines, press);
        root.pages.screen.embedded_results.extend(lines);
        Vec::new()
    } else {
        kit::messages::lines(id, &scope, lines, press)
    }
}

/// The shared footer reads the run's result and sends Undo to the run by ticket.
fn encounter_result(
    root: &mut SplatRoot,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Vec<tile::PageLine> {
    use crate::design::outcome::{Messages, PaneFrame};

    let frame = PaneFrame::new();
    let Some(line) = tiles::encounter_result(root, &frame) else {
        return Vec::new();
    };
    let mut messages = Messages::new();
    messages.kept(line);
    if let Some(refusal) = root
        .app
        .encounters
        .run()
        .and_then(crate::encounter_run::Run::undo_refusal_message)
    {
        messages.outcome(refusal);
    }
    result_elements(
        root,
        window,
        cx,
        "screen-encounter-result",
        &page_scope(),
        messages.into_plain(),
        kit::messages::handler(cx, |root, press, _, cx| {
            if root.app.page == crate::Page::Screen
                && let Some(ticket) = press.ticket
                && let Some(run) = root.app.encounters.run_mut()
            {
                let _ = run.undo_plan_join(ticket);
                cx.notify();
            }
        }),
    )
}

/// Keep the result reachable when its originating tab leaves the grid.
fn tracker_result(
    root: &mut SplatRoot,
    from: crate::trackers::view::AskedIn,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Vec<tile::PageLine> {
    use crate::design::outcome::{Messages, PaneFrame};
    use crate::trackers::view;

    // The action belongs to one tab. Only its visible tile owns the shortcut.
    // With the tab hidden the Undo button remains available in the footer.
    let scope = root
        .pages
        .screen
        .loaded
        .iter()
        .flat_map(|loaded| loaded.tiles.values())
        .filter_map(|tile| tile.presented.as_ref())
        .find(|shown| shown.is_current(root) && tiles::asked_in(shown.key()) == from)
        .map(|shown| tile::scope(shown.key()))
        .unwrap_or_else(|| kit::UndoScope::new("screen-hidden-tracker"));

    let frame = PaneFrame::new();
    let Some(line) = view::kept(&frame, &root.app.trackers) else {
        return Vec::new();
    };
    let mut messages = Messages::new();
    messages.kept(line);
    let lines = messages.into_plain();
    result_elements(
        root,
        window,
        cx,
        "screen-tracker-result",
        &scope,
        lines,
        kit::messages::handler(cx, move |root, press, _, cx| {
            if root.app.page == crate::Page::Screen
                && let Some(ticket) = press.ticket
            {
                super::trackers::press_footer(root, from.clone(), press.id, &ticket);
                cx.notify();
            }
        }),
    )
}

/// Show the layout result where the DM pinned the reference. The layout
/// owns the Undo. Leaving that page takes its result back to the DM screen.
pub(crate) fn pin_footer(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let origin = (root.app.page, root.app.screen.revision());
    let state = &mut root.pages.screen;
    if state
        .pin_selection
        .as_ref()
        .is_some_and(|(from, _)| *from != origin)
    {
        state.pin_selection = None;
    }
    let selected = state
        .pin_selection
        .as_ref()
        .map(|(_, text)| kit::secondary_text(text.clone()));
    let layout = if state.pin_origin == Some(origin) {
        footer(root, Vec::new(), window, cx)
    } else {
        state.pin_origin = None;
        None
    };
    (selected.is_some() || layout.is_some()).then(|| {
        kit::status::page_notice()
            .children(selected)
            .children(layout)
            .into_any_element()
    })
}

/// The shared result area under the grid, with each data owner's own Undo.
fn footer(
    root: &mut SplatRoot,
    contributed: Vec<tile::PageLine>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    use crate::design::outcome::{Messages, PaneFrame};
    let screen = root.app.page == crate::Page::Screen;
    let history = kit::messages::Footer::new("screen-footer", window, cx);
    let pin = PaneFrame::footer(false);
    let frame = if screen { &history.frame } else { &pin };
    let mut messages = Messages::new();
    root.app
        .screen
        .footer(frame, &mut messages, screen::FooterAct::Undo);
    let lines = messages.into_plain();
    if lines.is_empty() && contributed.is_empty() {
        return None;
    }
    // Each kept result once, by its order, and each answer once, by its words.
    let (mut shown, mut said) = (
        std::collections::HashSet::new(),
        std::collections::HashSet::new(),
    );
    let to_page = contributed
        .into_iter()
        .filter(|line| match (line.order, &line.said) {
            (Some(order), _) => shown.insert(order),
            (None, Some(words)) => said.insert(words.clone()),
            (None, None) => true,
        });
    let folds = lines.len() + history.frame.folded() > kit::messages::KEPT_SHOWN;
    let mut lines = result_elements(
        root,
        window,
        cx,
        history,
        &page_scope(),
        lines,
        kit::messages::handler(cx, |root, press, window, cx| {
            if (root.app.page == crate::Page::Screen
                || root.pages.screen.pin_origin
                    == Some((root.app.page, root.app.screen.revision())))
                && let Some(ticket) = press.ticket
            {
                match press.id {
                    screen::FooterAct::Undo => undo(root, ticket, window, cx),
                }
                cx.notify();
            }
        }),
    );
    lines.extend(to_page);
    // Reserve only the newest result and the fold. When opened, history grows
    // upward over the bottom of the grid, never moving a tile under the pointer.
    let row = theme::Density::Read.control() + S;
    let scroll = folds || lines.len() > 2;
    let content = kit::v_flex()
        .gap(S)
        .children(lines.into_iter().map(|line| line.element));
    let content = if scroll {
        kit::scroll::fitting_column_with(
            "screen-result-scroll",
            &root.pages.screen.result_scroll,
            // Message actions extend above their first text line. Keep this
            // inset inside the scroll clip so Undo remains a whole target.
            content.pt(S),
        )
        .into_any_element()
    } else {
        content.into_any_element()
    };
    let footer = kit::target(
        kit::v_flex()
            .flex_none()
            .pt(if scroll { px(0.) } else { S })
            .pb(S)
            .border_t(theme::HAIRLINE_WIDTH)
            .border_color(colors().hairline)
            .id("screen-results")
            .role(gpui::Role::Group)
            .aria_label("DM screen results")
            .child(content),
        "DM screen results",
    );
    Some(if scroll {
        div()
            .relative()
            .flex_none()
            .h(row * 2. + S)
            .child(
                footer
                    .absolute()
                    .bottom_0()
                    .w_full()
                    .max_h(row * 4. + S * 2.)
                    .bg(colors().page)
                    .occlude(),
            )
            .into_any_element()
    } else {
        footer.into_any_element()
    })
}

/// Lay out the grid at its full size before drawing it on the page or scaling its preview.
fn tile_layout<T>(
    tiles: Vec<(T, screen::Place)>,
    width: Pixels,
    row_height: f32,
    arranging: bool,
) -> (Vec<(T, screen::Rect)>, f32) {
    let (mut laid, mut height) = screen::lay(tiles, f32::from(width), row_height, f32::from(L));
    for (_, rect) in &mut laid {
        rect.height = tile::height(rect.height, arranging);
        height = height.max(rect.y + rect.height);
    }
    (laid, height)
}

/// The grid shown (its scrolling area) and the band under it, apart: the page's result area
/// goes between them (`render`); and the tiles drawn, with their lines for the page's footer.
fn grid(
    root: &mut SplatRoot,
    shown: ShownGrid,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, AnyElement, Vec<tile::PageLine>) {
    let width = room_width(root, window, cx);
    let grid_width = width.max(px(screen::MIN_GRID_WIDTH));
    // `render` brought the mode up to date with this grid and room.
    let arranging = root.pages.screen.mode.last().arranging();
    let row_height = fit_rows(root, Some(&shown.grid), window).px();
    let gap = f32::from(L);
    let shown = std::rc::Rc::new(shown);
    let order = shown.tiles();
    let mut headings = HashMap::new();
    for (key, tile) in &order {
        if let Some(screen::Kind::Section(section)) =
            selected(root, key, tile).map(|s| s.tab().kind())
        {
            *headings.entry(section.heading.as_str()).or_insert(0) += 1;
        }
    }
    let (laid, height) = tile_layout(
        order
            .iter()
            .map(|(key, tile)| ((key, *tile), tile.place))
            .collect(),
        width,
        row_height,
        arranging,
    );
    let gauge = gauge_of(width, row_height);
    let geometry = arrange::Geometry::new(gauge);
    let focused = order.iter().find_map(|(key, tile)| {
        root.pages
            .screen
            .tile_if(key)
            .filter(|state| state.focus.contains_focused(window, cx))
            .map(|_| tile.id.clone())
    });
    let panel_open = root.side_width(window, cx).is_some();
    let grid = root.pages.screen.grid(&shown.grid.id);
    let remember = grid.follow_panel(panel_open, width, focused);
    if grid.left_origin() {
        root.pages.sessions.planner.notes_origin = None;
    }
    let handle = grid.scroll.clone();
    let gesture = grid.gesture.clone();
    let reveal = grid.reveal.take();
    let mut tiles = Vec::with_capacity(laid.len());
    let mut tab_results = Vec::new();
    let has_lookup = shown.grid.has_lookup();
    let swaps = arranging.then(|| {
        std::rc::Rc::new(Swaps {
            titles: destinations(root, &shown.grid),
            shown: shown.clone(),
        })
    });
    for (number, ((key, tile), rect)) in laid.into_iter().enumerate() {
        let least = if panel_open && !arranging && reveal.as_ref() != Some(&tile.id) {
            selected(root, key, tile).and_then(|selected| match selected.tab().kind() {
                kind @ (screen::Kind::QuickActions(_) | screen::Kind::Due) => {
                    Some(f32::from(kind.spec().least.cols) * (gauge.column + gap) - gap)
                }
                _ => None,
            })
        } else {
            None
        };
        let reading = viewport::reading_area(rect, width, handle.offset().x, least);
        let rect = if arranging { rect } else { reading };
        let drawn = tile::render(
            root,
            key,
            tile,
            (rect, reading),
            (number + 1, has_lookup, swaps.as_ref(), &headings),
            window,
            cx,
        );
        if let Some(selected) = selected(root, key, tile) {
            let tab = selected.tab();
            tab_results.extend(tile::result_lines_at(
                root,
                &key.tab_key(tab),
                tab.kind(),
                window,
                cx,
            ));
        }
        tiles.push(
            div()
                .absolute()
                .left(px(rect.x))
                .top(px(rect.y))
                .w(px(rect.width))
                .h(px(rect.height))
                .child(drawn)
                .children(
                    (reveal.as_ref() == Some(&tile.id))
                        .then(|| kit::reveal::reveal(kit::reveal::Align::Least)),
                )
                .into_any_element(),
        );
    }
    let content: AnyElement = if let Some(swaps) = swaps {
        // The rows shown: those in use and two more, or those that fill the room (as the last
        // frame measured it), whichever is more.
        let occupied = arrange::occupied(root, &shown);
        let room = f32::from(handle.bounds().size.height);
        let fill = ((room + gap) / (row_height + gap)).floor().max(0.0) as u32;
        let rows = (occupied.end() + 2).max(fill);
        // At least the room's height (less the `XS` above and below the grid), so the
        // dots of the last row that fills it are drawn.
        let height = (rows as f32 * (row_height + gap) - gap).max(room - f32::from(XS * 2.0));
        let outline = arrange::outline(root, &swaps, geometry);
        let follow = arrange::follow_drag(root, cx);
        div()
            .relative()
            .w_full()
            .h(px(height.max(row_height)))
            .child(arrange::measure_grid(geometry, root, &handle))
            .child(arrange::free_cells(geometry, occupied))
            .children(tiles)
            .children(outline)
            .children(follow)
            .into_any_element()
    } else if tiles.is_empty() {
        kit::v_flex()
            .pt(S)
            .items_start()
            .gap(S)
            .child(kit::text(
                Type::Body,
                colors().muted,
                "This grid has no tiles. Choose Arrange to add one.",
            ))
            .into_any_element()
    } else {
        div()
            .relative()
            .w_full()
            .h(px(height))
            .children(tiles)
            .into_any_element()
    };
    let content = if !arranging && !root.app.screen.temporary() {
        placement::drop_area(root, &shown, content, height.max(row_height), window, cx)
    } else {
        content
    };
    // The scroll reaches `XS` past the grid's left and top edges, and the grid keeps its place:
    // Arrange's frames, drawn `XS` outside each tile, are not cut there.
    let area = kit::target(
        div().size_full().pb(S).child(
            div().relative().size_full().child(
                div()
                    .absolute()
                    .top(-XS)
                    .left(-XS)
                    .right_0()
                    .bottom_0()
                    .child(kit::scroll::plane(
                        "screen-grid",
                        &handle,
                        &gesture,
                        grid_width > width,
                        "Pan left or right with Alt+Page Up or Alt+Page Down, or Alt+Shift+wheel.",
                        XS,
                        div()
                            .w(grid_width + XS + L)
                            .pl(XS)
                            .pr(L)
                            .py(XS)
                            .child(content),
                    ))
                    .children(remember),
            ),
        ),
        "screen-grid",
    )
    .into_any_element();
    (
        area,
        band::render(root, &shown, width, window, cx),
        tab_results,
    )
}
