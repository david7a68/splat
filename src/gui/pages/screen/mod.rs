//! The DM screen page: tiles on a grid of 12 columns, the band under them, and their keys.
use crate::encounter_run::{RunTarget, SavedRunInfo};
use crate::encounters::{Encounters, ListAction};
use crate::gui::pages::sessions::planner;
use crate::gui::theme::{self, Density, L, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::lookup::EntryVisit;
use crate::persistence::Campaign;
use crate::rests::AskedIn;
use crate::screen::{
    self, GAP, Grid, Kind, Place, Rect, RowHeight, ShownGrid, TabKey, Tile, TileKey,
};
use crate::screen::{View, resolved::Resolved};
use crate::sessions::page::play::OnScreen;
use crate::world::StartFight;
use gpui::{
    AnyElement, Context, FocusHandle, InteractiveElement, IntoElement, ParentElement, Pixels,
    ScrollHandle, StatefulInteractiveElement, Styled, Window, div, px,
};
use start::First;
use std::collections::HashMap;
use uuid::Uuid;

mod arrange;
mod band;
mod grid_search;
mod grids;
mod keys;
pub(crate) mod placement;
mod settings;
pub(crate) use settings::resume_draft;
mod start;
mod tabs;
mod tile;
mod tiles;
pub(crate) use tiles::party::shows_rest;
mod viewport;
pub(crate) use arrange::request_trackers;
pub(crate) use keys::{key_down, save_key, sections as key_sections};
pub(crate) use tiles::current::show_section;
pub(crate) use tiles::lookup::take_keyboard as lookup_take_keyboard;
pub(crate) use tiles::section::{log_in_sight, notes_key};

#[cfg(test)]
pub(crate) mod tests;

pub(crate) struct TileState {
    pub(crate) focus: FocusHandle,
    tabs: tabs::State,
}

pub(crate) struct TabState {
    pub(crate) focus: FocusHandle,
    pub(crate) body: ScrollHandle,
    pub(crate) find: kit::FindHandle,
    pub(crate) row_focus: tile::RowFocus,
    pub(crate) kind: tiles::Kept,
}

#[derive(Default)]
pub(crate) struct Loaded {
    draft_editor: splat_content::recovery::Editor,
    campaign: Option<Uuid>,
    seen: Option<crate::design::memo::Revision>,
    grids: HashMap<String, viewport::GridState>,
    tiles: HashMap<TileKey, TileState>,
    tabs: HashMap<TabKey, TabState>,
    edits: settings::Edits,
    /// Discarded drafts still have an owner while their Undo exists.
    discarded: Vec<std::rc::Weak<std::cell::RefCell<settings::Field>>>,
    resume: Option<settings::Field>,
}

impl Loaded {
    fn draft_tiles(&self) -> impl Iterator<Item = TileKey> {
        let discarded = self
            .discarded
            .iter()
            .filter_map(|field| field.upgrade()?.borrow().tile());
        self.edits
            .keys()
            .filter_map(settings::Field::tile)
            .chain(discarded)
    }

    /// A tile that went to another grid keeps its reading place and its unsaved settings.
    fn rekey(&mut self, from: &TileKey, to: &TileKey) {
        if let Some(tile) = self.tiles.remove(from) {
            self.tiles.insert(to.clone(), tile);
        }
        let tabs = self.tabs.extract_if(|key, _| key.tile == *from);
        let tabs: Vec<_> = tabs.map(|(key, tab)| (to.with(&key.tab), tab)).collect();
        self.tabs.extend(tabs);
        self.resume = self.resume.take().map(|field| field.moved(from, to));
        for field in self.discarded.iter().filter_map(std::rc::Weak::upgrade) {
            let moved = field.borrow().clone().moved(from, to);
            field.replace(moved);
        }
        let edits = std::mem::take(&mut self.edits).into_iter();
        self.edits = edits
            .map(|(field, edit)| (field.moved(from, to), edit))
            .collect();
    }
}

struct Pinned {
    from: (crate::Page, crate::design::memo::Revision),
    /// The words of an act that changed no tile, and where its button leads.
    chose: Option<(crate::design::ResultOrder, String, Leads)>,
}

enum Leads {
    Nowhere,
    /// `Show` goes to this tab.
    Tab(TabKey),
    /// `Play session` starts the play of this session, which the page shows.
    Play(uuid::Uuid),
}

#[derive(Clone, Copy)]
enum LookupVisit {
    /// Cancelling uncovers the entry that was behind the choice.
    Choosing(u64, Option<EntryVisit>),
    Reading(EntryVisit),
}

#[derive(Default)]
enum LookupTrip {
    #[default]
    Idle,
    Searching(Option<TabKey>, kit::pane_step::Origin),
    Returning(kit::pane_step::Origin),
}

#[derive(Default)]
pub struct State {
    placement: Option<placement::Picker>,
    /// The tile that had the keyboard last.
    last: Option<TileKey>,
    pinned: Option<Pinned>,
    /// The tile that has the last pin, until the layout changes again.
    fresh: Option<(TileKey, crate::design::memo::Revision)>,
    drag: Option<placement::Drag>,
    grid_search: Option<grid_search::GridSearch>,
    /// The tile with the keyboard gives it to this control in the next frame.
    returns: Option<(FocusHandle, kit::pane_step::Origin)>,
    lookup_trip: LookupTrip,
    /// The tab and its row that opened an entry in the Lookup tab of their tile, and the visit.
    lookup_return: Option<(TabKey, Option<String>, LookupVisit)>,
    pub(crate) loaded: Option<Loaded>,
    pub(crate) dots: Vec<FocusHandle>,
    pub(crate) hovered_dot: Option<usize>,
    /// Results of Lookup, Trackers and Encounters for this frame's footer.
    embedded: Vec<AnyElement>,
    task_targets: std::rc::Rc<std::cell::RefCell<Vec<TaskPosition>>>,
    tracker_targets: std::rc::Rc<std::cell::RefCell<Vec<crate::trackers::Target>>>,
    result_scroll: ScrollHandle,
    play_height: std::rc::Rc<std::cell::Cell<Pixels>>,
    measured: std::rc::Rc<viewport::Measured>,
    pub(crate) arranging: bool,
    pub(crate) form: Option<settings::Form>,
    /// The headings that the form offers while the DM picks one.
    headings: kit::KeyList,
    pub(crate) arrange: arrange::State,
    pub(crate) offered: tiles::Offered,
    /// The section of play in this frame. It is the name of its tile.
    section: Option<String>,
    /// The grid that the window showed in the last frame.
    came_up: Option<String>,
    pub(crate) composing: Option<tiles::Composing>,
}

impl State {
    pub(crate) fn loaded(&mut self) -> &mut Loaded {
        self.loaded.get_or_insert_default()
    }

    fn grid(&mut self, id: &str) -> &mut viewport::GridState {
        self.loaded().grids.entry(id.to_owned()).or_default()
    }

    fn grid_if(&self, id: &str) -> Option<&viewport::GridState> {
        self.loaded.as_ref()?.grids.get(id)
    }

    pub(crate) fn tile(&mut self, key: &TileKey, cx: &mut gpui::App) -> &mut TileState {
        let tiles = &mut self.loaded().tiles;
        tiles.entry(key.clone()).or_insert_with(|| TileState {
            focus: cx.focus_handle().tab_stop(true),
            tabs: Default::default(),
        })
    }

    pub(crate) fn tab(&mut self, key: &TabKey, cx: &mut gpui::App) -> &mut TabState {
        let focus = self.tile(&key.tile, cx).focus.clone();
        let tabs = &mut self.loaded().tabs;
        tabs.entry(key.clone()).or_insert_with(|| TabState {
            focus,
            body: ScrollHandle::new(),
            find: Default::default(),
            row_focus: Default::default(),
            kind: Default::default(),
        })
    }

    pub(crate) fn tab_if(&self, key: &TabKey) -> Option<&TabState> {
        self.loaded.as_ref()?.tabs.get(key)
    }

    pub(crate) fn tile_if(&self, key: &TileKey) -> Option<&TileState> {
        self.loaded.as_ref()?.tiles.get(key)
    }
}

pub(crate) fn poll(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let composing = tiles::poll_editor(root, window, cx);
    let session = composing.as_ref().and_then(tiles::Composing::session);
    root.app.sessions.gv_composing(session);
    root.pages.screen.composing = composing;
    follow(root);
    if let Some((tile, tab, restored)) = root.app.screen.select.take()
        && (restored || !shows_kept_tab(root, &tile))
        && tabs::can_leave(root, &tile, window, cx)
    {
        select_tab(root, &tile, tab);
    }
    if let Some(turned) = root.app.screen.turned.take()
        && root.app.page == crate::Page::Screen
        && root.pages.screen.arranging
    {
        arrange::turned(root, &turned, window, cx);
    }
    settings::open_draft(root, window, cx);
    if let Some(tab) = root.app.screen.show.take()
        && let Some(campaign) = root.app.campaigns.active_id()
    {
        root.show_page(crate::Page::Screen, cx);
        show_grid(root, campaign, &tab.tile.grid);
        // The tile comes also when its tab has gone.
        tabs::show(root, &tab, window, cx);
        arrange::focus(root, &tab.tile, window, cx);
    }
}

/// The button of a pin's result, on another page.
const SHOW: &str = "Show";

fn shows_kept_tab(root: &SplatRoot, key: &TileKey) -> bool {
    let campaign = root.app.campaigns.active_id();
    let kept = campaign.and_then(|campaign| root.app.screen_kept.tab(campaign, key));
    let tile = root.app.screen.tile(key);
    tile.zip(kept)
        .is_some_and(|(tile, kept)| tile.tab(kept).is_some())
}

/// Match the page's state to the campaign and to the file as read.
fn follow(root: &mut SplatRoot) {
    let campaign = root.app.campaigns.active_id();
    let revision = root.app.screen.revision();
    let state = &mut root.pages.screen;
    if state.loaded().campaign != campaign {
        *state = State {
            loaded: Some(Loaded {
                campaign,
                seen: Some(revision),
                ..Loaded::default()
            }),
            ..State::default()
        };
        tiles_hidden(root);
        return;
    }
    let loaded = state.loaded.get_or_insert_default();
    if loaded.seen.replace(revision) == Some(revision) {
        return;
    }
    for (from, to) in std::mem::take(&mut root.app.screen.moved) {
        loaded.rekey(&from, &to);
        if let Some(form) = &mut state.form {
            form.field = form.field.clone().moved(&from, &to);
        }
    }
    let screen = &root.app.screen;
    if let Ok(screen) = screen.screen() {
        loaded.grids.retain(|id, _| screen.grid(id).is_some());
    }
    loaded.tiles.retain(|key, state| {
        let Some(tile) = screen.tile(key) else {
            return false;
        };
        state.tabs.search.take_if(|search| {
            let kept = campaign.and_then(|campaign| root.app.screen_kept.tab(campaign, key));
            !search.belongs_to(key, tile, kept, revision)
        });
        true
    });
    let gone = loaded.tabs.extract_if(|key, _| screen.tab(key).is_none());
    let mut gone: Vec<_> = gone.map(|(key, _)| key).collect();
    let mut tabs = loaded.tabs.keys();
    let trackers = &root.app.trackers;
    let lost = |key: &&TabKey| {
        tiles::quick::lost_amount(trackers, key, screen.tab(key).map(|tab| &tab.kind))
    };
    gone.extend(tabs.find(lost).cloned());
    arrange::drop_stale_drag(root);
    for key in gone {
        tab_hidden(root, &key);
    }
}

pub(crate) fn view(root: &SplatRoot) -> Option<View> {
    let campaign = root.app.campaigns.active_id();
    root.app.screen.view(campaign, &root.app.screen_kept)
}

/// The grid on the page. The steps of a new campaign take its place.
fn shown(root: &SplatRoot) -> Option<ShownGrid> {
    grid_to_pin(root).filter(|_| start::first(root) == First::Grid)
}

/// Arrange follows the step to its grid. Play stays where the DM left it.
pub(crate) fn shows_layout(root: &SplatRoot, owner: &str) -> bool {
    root.pages.screen.arranging
        || screen::DmScreen::shows_layout(owner, shown(root).as_ref(), &root.app.screen_kept)
}

/// The grid that a pin goes to, also while the page shows the steps of a new campaign.
fn grid_to_pin(root: &SplatRoot) -> Option<ShownGrid> {
    match view(root)? {
        View::Grid(shown) => Some(shown),
        View::Fault(_) => None,
    }
}

fn acts_on(root: &mut SplatRoot, grid: &str, arranging: bool) -> bool {
    let state = &root.pages.screen;
    root.app.page == crate::Page::Screen
        && state.arranging == arranging
        && (arranging || state.form.is_none())
        && shown(root).is_some_and(|shown| shown.grid.id == grid)
}

fn on_grid<E: ?Sized + 'static>(
    cx: &Context<SplatRoot>,
    grid: &str,
    arranging: bool,
    act: impl Fn(&mut SplatRoot, &mut Window, &mut Context<SplatRoot>) + 'static,
) -> impl Fn(&E, &mut Window, &mut gpui::App) + 'static {
    let grid = grid.to_owned();
    cx.listener(move |root, _: &E, window, cx| {
        if acts_on(root, &grid, arranging) {
            act(root, window, cx);
        }
        cx.notify();
    })
}

fn taken<T>(root: &mut SplatRoot, result: Result<T, String>) -> Option<T> {
    match result {
        Ok(done) => {
            end_refusal(root);
            Some(done)
        }
        Err(why) => {
            refuse(root, why);
            None
        }
    }
}

/// A refusal stands at the foot of the page. The one that play ends lies over the grid as a result
/// does and leads to play, so no tile moves under the pointer.
pub(super) fn refuse(root: &mut SplatRoot, why: String) {
    match root.app.sessions.on_screen() {
        OnScreen::Next(session)
            if matches!(
                why.as_str(),
                tiles::section::PLAY_FIRST | tiles::section::PLAY_TASKS
            ) =>
        {
            end_refusal(root);
            let from = (root.app.page, root.app.screen.revision());
            let id = crate::design::ResultOrder::issue();
            let chose = Some((id, why, Leads::Play(session)));
            root.pages.screen.pinned = Some(Pinned { from, chose });
        }
        _ => root.app.screen.acts.refuse(why),
    }
}

pub(crate) fn end_refusal(root: &mut SplatRoot) {
    root.app.screen.acts.take_refusal();
}

pub(crate) fn reveal_lookup(root: &mut SplatRoot) {
    if root.app.lookup.place() == crate::lookup::Place::Tile
        && let Some(key) = shown(root).and_then(|shown| shown.lookup_tab())
    {
        root.pages.screen.grid(&key.tile.grid).reveal = Some(key.tile.tile);
    }
}

fn show_grid(root: &mut SplatRoot, campaign: Uuid, grid: &str) {
    if shown(root).is_none_or(|shown| shown.grid.id != grid) {
        let kept = &mut root.app.screen_kept;
        kept.shown.insert(campaign, grid.to_owned());
        root.pages.screen.form = None;
        tiles_hidden(root);
    }
}

/// Every tile leaves the screen: another page, grid or campaign shows, or Arrange begins. What
/// a tile asked or opened ends. Its editor, caret and scroll place stay.
pub(crate) fn tiles_hidden(root: &mut SplatRoot) {
    end_refusal(root);
    let state = &mut root.pages.screen;
    state.lookup_trip = LookupTrip::Idle;
    state.arrange.hint = None;
    state.arrange.drag = None;
    if !state.arranging {
        state.form = None;
    }
    let loaded = state.loaded();
    for grid in loaded.grids.values_mut() {
        grid.navigated();
    }
    for tile in loaded.tiles.values_mut() {
        tile.tabs.search = None;
    }
    root.app.trackers.tiles_hidden(&|_, _| true);
    let in_tile = |asked: &AskedIn| matches!(asked, AskedIn::Tile { .. });
    root.app.rests.end_asks(in_tile);
}

/// A grid comes up, after a fight, another page or another grid. In play the log of the grid takes
/// the words, so the Notes panel gives way to it, as it does to Lookup. It comes back with a page or
/// a grid that has no such log.
pub(crate) fn notes_give_way(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let here = root.app.page == crate::Page::Screen;
    let grid = here.then(|| shown(root)).flatten();
    let grid = grid.map(|shown| shown.grid.id.clone());
    if root.pages.screen.came_up == grid {
        return;
    }
    root.pages.screen.came_up = grid;
    let writes = root.app.sessions.notes_open;
    if !writes && root.app.notes_cover.is_none() {
        return;
    }
    let takes = here && tiles::section::log_takes_words(root, cx);
    root.app.cover_notes(crate::NotesCover::Log, takes);
    if takes && writes {
        let tile = last_tile(root).unwrap_or_else(|| root.focus.clone());
        window.focus(&tile, cx);
        notes_key(root, window, cx);
    }
}

fn tab_hidden(root: &mut SplatRoot, key: &TabKey) {
    let gone = |grid: &str, tab: &str| grid == key.tile.grid && tab == key.local_name();
    root.app.trackers.tiles_hidden(&gone);
    root.app.rests.end_asks(|asked| match asked {
        AskedIn::Tile { grid, tile } => gone(grid, tile),
        AskedIn::Plan(_) | AskedIn::Party => false,
    });
}

fn selected<'a>(root: &SplatRoot, key: &TileKey, tile: &'a Tile) -> Option<&'a screen::Tab> {
    let campaign = root.app.campaigns.active_id();
    tile.selected(campaign.and_then(|campaign| root.app.screen_kept.tab(campaign, key)))
}

fn current_tab(root: &SplatRoot, key: &TileKey) -> Option<TabKey> {
    let tile = root.app.screen.tile(key)?;
    Some(key.with(&selected(root, key, tile)?.id))
}

fn select_tab(root: &mut SplatRoot, key: &TileKey, tab: Option<String>) {
    let Some(campaign) = root.app.campaigns.active_id() else {
        return;
    };
    let old = current_tab(root, key);
    let state = &mut root.pages.screen;
    state.lookup_return.take_if(|(from, ..)| from.tile == *key);
    if let Some(tile) = state.loaded().tiles.get_mut(key) {
        tile.tabs.search = None;
    }
    state.grid(&key.grid).navigated();
    if let Some(old) = old {
        tab_hidden(root, &old);
    }
    root.app.screen_kept.select_tab(campaign, key, tab);
    root.place_lookup();
}

fn pinned_entry(
    root: &SplatRoot,
    kind: &Kind,
) -> Option<(std::sync::Arc<crate::lookup::ContentIndex>, usize)> {
    let Kind::Entry(pin) = kind else { return None };
    let index = root.app.lookup.index()?;
    match pin.entry.resolve(&index) {
        Resolved::One(one) => Some((index, one.at())),
        _ => None,
    }
}

/// A pin keeps its old name for when the entry is gone. While it is there, its name shows.
fn live_title(root: &SplatRoot, kind: &Kind) -> String {
    match pinned_entry(root, kind) {
        Some((index, at)) => index.items[at].name_with_file(),
        None => kind.title(),
    }
}

/// The name on the tile: the Current section tile has the name of the section it shows.
fn shown_name(root: &SplatRoot, kind: &Kind) -> String {
    let section = root.pages.screen.section.as_ref();
    let section = section.filter(|_| *kind == Kind::CurrentScene);
    section.cloned().unwrap_or_else(|| live_title(root, kind))
}

fn source_name(root: &SplatRoot, kind: &Kind) -> Option<String> {
    match kind {
        Kind::CurrentScene => root.pages.screen.section.as_ref().map(|_| kind.title()),
        Kind::Section(section) => Some(match &section.target {
            screen::Target::Note(path) => path.clone(),
            screen::Target::ThisSession => "This session".to_owned(),
        }),
        Kind::Entry(pin) => Some(match pinned_entry(root, kind) {
            // The title already gives the creature's file. Keep its facts in the hint.
            Some((index, at)) if index.items[at].creature_file.is_some() => {
                index.items[at].subtitle.clone()
            }
            Some((index, at)) => index.result_detail(at),
            None => pin.entry.as_str().to_owned(),
        }),
        _ => None,
    }
}

fn number_repeats(names: &mut [String], prefix: &str) {
    let mut counts = HashMap::new();
    for name in &*names {
        *counts.entry(name.clone()).or_insert(0) += 1;
    }
    for (at, name) in names.iter_mut().enumerate() {
        if counts[name] > 1 {
            *name = format!("{prefix}{} · {name}", at + 1);
        }
    }
}

/// One selected section per tile. Repeating a note does not give it a longer
/// path. A different note with the same file name needs a folder.
fn section_captions<'a>(
    root: &SplatRoot,
    order: &[(TileKey, &'a Tile)],
) -> HashMap<&'a str, (&'a str, String)> {
    let mut headings = HashMap::<_, Vec<_>>::new();
    for (key, tile) in order {
        let tile = *tile;
        let Some(tab) = selected(root, key, tile) else {
            continue;
        };
        if let Kind::Section(section) = &tab.kind {
            let path = match &section.target {
                screen::Target::Note(path) => Some(path.as_str()),
                screen::Target::ThisSession => None,
            };
            headings
                .entry(tab.kind.title())
                .or_default()
                .push((tile, tab, path));
        }
    }
    let mut captions = HashMap::new();
    for (title, group) in headings {
        let repeats = group.len() > 1;
        let mut paths: Vec<_> = group.iter().filter_map(|(_, _, path)| *path).collect();
        paths.sort_unstable();
        paths.dedup();
        let ends = crate::lookup::PathEnds::new(&paths);
        for (tile, tab, path) in group {
            let source = match path {
                Some(path) if repeats || tile.tabs.len() == 1 => {
                    let file = ends.own(path).unwrap_or(path);
                    file.strip_suffix(".md").unwrap_or(file)
                }
                None if repeats => "This session",
                _ => continue,
            };
            captions.insert(
                tile.id.as_str(),
                (tab.id.as_str(), format!("{title} · {source}")),
            );
        }
    }
    captions
}

fn tab_names(
    root: &SplatRoot,
    tabs: &[screen::Tab],
    section: Option<(&str, &str)>,
) -> Vec<(String, String)> {
    let titles = tabs.iter().map(|tab| shown_name(root, &tab.kind));
    let titles: Vec<_> = titles.collect();
    let named = tabs.iter().zip(&titles).map(|(tab, title)| {
        let source = source_name(root, &tab.kind);
        let detail = source.map_or_else(|| title.clone(), |source| format!("{title} · {source}"));
        if titles.iter().filter(|other| *other == title).count() == 1 {
            let caption = section
                .filter(|(id, _)| *id == tab.id)
                .map(|(_, name)| name);
            return (caption.unwrap_or(title).to_owned(), detail);
        }
        let entry = pinned_entry(root, &tab.kind);
        let short = entry
            .and_then(|(index, at)| Some(format!("{title} · {}", index.items[at].source_label()?)));
        (short.unwrap_or_else(|| detail.clone()), detail)
    });
    let (mut names, mut details): (Vec<_>, Vec<_>) = named.unzip();
    number_repeats(&mut names, "");
    number_repeats(&mut details, "");
    names.into_iter().zip(details).collect()
}

type Titles = HashMap<String, String>;

fn destinations(root: &SplatRoot, grid: &Grid) -> Titles {
    let tiles = grid.reading_order();
    let titles = tiles.iter().map(|tile| {
        let key = TileKey {
            grid: grid.id.clone(),
            tile: tile.id.clone(),
        };
        let shown = selected(root, &key, tile).map(|tab| live_title(root, &tab.kind));
        let title = shown.unwrap_or_else(|| tile.title());
        match tile.tabs.len() {
            0 | 1 => title,
            count => format!("{title} +{}", count - 1),
        }
    });
    let mut titles: Vec<_> = titles.collect();
    number_repeats(&mut titles, "Tile ");
    tiles
        .iter()
        .map(|tile| tile.id.clone())
        .zip(titles)
        .collect()
}

fn room_width(root: &SplatRoot, window: &Window, cx: &gpui::App) -> Pixels {
    root.page_width(window, cx) - theme::SCROLL_BAR_WIDTH - L
}

/// The height of the rows in play. Arrange holds it still.
fn fit_rows(root: &SplatRoot, grid: &Grid, window: &Window, cx: &gpui::App) -> RowHeight {
    let room = viewport::Room::of(root, window, cx);
    let visit = root.pages.screen.grid_if(&grid.id);
    let rows = visit
        .and_then(|grid| grid.visit.as_ref())
        .map_or_else(|| grid.end_row(), |visit| visit.rows);
    room.row(rows)
}

#[derive(Clone, Copy, PartialEq)]
struct Gauge {
    column: f32,
    row: f32,
}

fn boxed(rect: Rect) -> gpui::Div {
    let place = div().absolute().left(px(rect.x)).top(px(rect.y));
    place.w(px(rect.width)).h(px(rect.height))
}

impl Gauge {
    fn rect(self, place: Place) -> Rect {
        screen::place_rect(place, self.column, self.row)
    }
}

pub(crate) fn take_escape(root: &mut SplatRoot, window: &mut Window, cx: &mut gpui::App) -> bool {
    if root.app.page != crate::Page::Screen || root.pages.screen.arranging {
        return false;
    }
    let Some(shown) = shown(root) else {
        return false;
    };
    let mut tiles = shown.tiles().into_iter();
    tiles.any(|(key, _)| tiles::entries::take_escape(root, &key, window, cx))
}

/// A search begun by Ctrl+K leaves the tile on screen when the DM resumes writing.
pub(crate) fn leave_lookup(root: &mut SplatRoot, window: &mut Window, cx: &mut gpui::App) -> bool {
    let LookupTrip::Searching(tab, origin) = std::mem::take(&mut root.pages.screen.lookup_trip)
    else {
        return false;
    };
    if root.app.lookup.results_shown() {
        root.app.lookup.close_results();
        if !root.app.lookup.results_shown() {
            root.pages.screen.lookup_trip = LookupTrip::Searching(tab, origin);
            return true;
        }
    }
    if let Some(key) = tab {
        if !tabs::show(root, &key, window, cx) {
            return false;
        }
        root.pages.screen.grid(&key.tile.grid).reveal = Some(key.tile.tile);
    }
    window.focus(&root.focus, cx);
    root.pages.screen.lookup_trip = LookupTrip::Returning(origin);
    true
}

fn return_target(root: &SplatRoot) -> Option<&TabKey> {
    let (key, _, at) = root.pages.screen.lookup_return.as_ref()?;
    let entry = match *at {
        LookupVisit::Choosing(_, behind) => behind?,
        LookupVisit::Reading(entry) => entry,
    };
    root.app.screen.tab(key)?;
    let active = root.app.screen.tab(&current_tab(root, &key.tile)?)?;
    let here = root.app.page == crate::Page::Screen
        && active.kind == Kind::Lookup
        && root.app.lookup.reader.many.is_none()
        && root.app.lookup.entry_visit() == Some(entry);
    here.then_some(key)
}

/// Only the choice that switched tabs can complete the trip. A later choice in
/// Lookup, after Cancel or a search, belongs to its own history.
pub(crate) fn chose_link(root: &mut SplatRoot, choice: u64) {
    if root.app.lookup.reader.many.is_none()
        && let Some(entry) = root.app.lookup.entry_visit()
        && let Some((_, _, at)) = &mut root.pages.screen.lookup_return
        && matches!(at, LookupVisit::Choosing(id, _) if *id == choice)
    {
        *at = LookupVisit::Reading(entry);
    }
}

pub(crate) fn can_return(root: &SplatRoot) -> bool {
    return_target(root).is_some()
}

pub(crate) fn return_to_tab(root: &mut SplatRoot, window: &mut Window, cx: &mut gpui::App) -> bool {
    let Some(key) = return_target(root).cloned() else {
        return false;
    };
    let from = root.pages.screen.lookup_return.take();
    let chosen = tabs::choose(root, &key, window, cx);
    if let Some(row) = from.and_then(|(_, row, _)| row).filter(|_| chosen) {
        tile::focus_row(root, &key, &row, window, cx);
    }
    chosen
}

fn lookup_for_link(
    root: &mut SplatRoot,
    from: &TabKey,
    window: &mut Window,
    cx: &mut gpui::App,
    open: impl FnOnce(&mut SplatRoot),
) {
    // The tab first: else Lookup opens the side panel too.
    let lookup = shown(root).and_then(|shown| shown.lookup_tab());
    let row = root.pages.screen.tab_if(from);
    let row = row.and_then(|tab| tab.row_focus.held_id(window, cx));
    let switched =
        lookup.is_some_and(|key| key.tile == from.tile && tabs::choose(root, &key, window, cx));
    let behind = root.app.lookup.entry_visit();
    open(root);
    show_link(root);
    if switched {
        let visit = match &root.app.lookup.reader.many {
            Some(choice) => Some(LookupVisit::Choosing(choice.id, behind)),
            None => root.app.lookup.entry_visit().map(LookupVisit::Reading),
        };
        root.pages.screen.lookup_return = visit.map(|visit| (from.clone(), row, visit));
        if let Some(focus) = super::lookup::shown_focus(root) {
            window.focus(&focus, cx);
        }
    }
}

fn show_link(root: &mut SplatRoot) {
    if root.app.lookup.place() == crate::lookup::Place::Panel {
        root.app.notes_give_way();
    } else {
        reveal_lookup(root);
    }
}

pub(crate) fn lookup_host(root: &mut SplatRoot) -> crate::lookup::Host {
    use crate::lookup::Host;
    if root.app.page != crate::Page::Screen {
        return Host::Free;
    }
    match shown(root).and_then(|shown| shown.lookup_tab()) {
        Some(_) if root.pages.screen.arranging => Host::Arranged,
        Some(lookup) if current_tab(root, &lookup.tile).as_ref() == Some(&lookup) => Host::Tile,
        _ => Host::Free,
    }
}

type TaskPosition = (
    Uuid,
    splat_content_ui::note_editor::history::BodyRevision,
    usize,
);

pub(crate) fn shows_task(root: &mut SplatRoot, id: crate::design::ResultOrder) -> bool {
    root.app
        .sessions
        .task_position(id)
        .is_some_and(|task| root.pages.screen.task_targets.borrow().contains(&task))
}

/// Count only controls drawn in Play, on the current grid and tab, inside the scroll view.
fn tracker_target(root: &SplatRoot, target: crate::trackers::Target) -> impl IntoElement + use<> {
    let shown = root.pages.screen.tracker_targets.clone();
    kit::on_paint(move |bounds, window, _| {
        if kit::fully_visible(bounds, window) {
            shown.borrow_mut().push(target);
        }
    })
}

pub(crate) fn shows_tracker(root: &SplatRoot, id: crate::design::ResultOrder) -> bool {
    let shown = root.pages.screen.tracker_targets.borrow();
    root.app.trackers.shows_press(id, &shown)
}

pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    root.pages.screen.tracker_targets.borrow_mut().clear();
    root.pages.screen.task_targets.borrow_mut().clear();
    let first = start::first(root);
    if first == First::Reading {
        // The keyboard waits for what the page shows next, and goes to no other control.
        kit::pane_step::home_action(|_, _| {}, window, cx);
    }
    let view = view(root).filter(|_| first == First::Grid);
    if matches!(root.pages.screen.lookup_trip, LookupTrip::Returning(_))
        && let LookupTrip::Returning(origin) = std::mem::take(&mut root.pages.screen.lookup_trip)
    {
        origin.resume(&root.focus, window, cx);
    }
    let campaign = view.is_some();
    let drawn = matches!(view, Some(View::Grid(_)));
    let (body, band) = match view {
        None if first == First::Steps => (start::render(root, window, cx), None),
        None => (div().into_any_element(), None),
        Some(View::Fault(fault)) => {
            // A form that waits has the keyboard again when the file reads again.
            if let Some(form) = &mut root.pages.screen.form {
                form.focus = true;
            }
            (unreadable(root, &fault, window, cx), None)
        }
        Some(View::Grid(shown)) => {
            let form = &mut root.pages.screen.form;
            form.take_if(|form| *form.field.grid() != shown.grid.id);
            let (area, band) = grid(root, shown, window, cx);
            (area, Some(band))
        }
    };
    let mut results = super::trackers::results(root, cx);
    if let Some(session) = root.app.sessions.gv_explicit_play() {
        results.extend(kit::acts(
            "scene-task",
            root.app.sessions.scene_task(session),
            cx,
            |root| &mut root.app.sessions,
            |sessions| &mut sessions.acts,
        ));
    }
    results.extend(encounter_result(root, cx));
    results.extend(tiles::party::results(root, cx));
    embed(root, results);
    let results = footer(root, window, cx);
    let measured = (drawn && !root.pages.screen.arranging).then(|| measure_page(root));
    let dialog = drawn.then(|| settings::dialog(root, window, cx)).flatten();
    let top = if drawn && root.pages.screen.arranging {
        arrange::guidance(root, cx)
    } else {
        campaign.then(|| play_bar(root, window, cx))
    };
    let temporary = root.app.screen.temporary();
    let temporary = root.app.screen.screen().err().filter(|_| temporary);
    let temporary = temporary.map(|fault| {
        let words = "Using the built-in screen. Layout changes are off.";
        let message = kit::Message::new(kit::Tone::Warning, words)
            .detail(kit::secondary_text(words_of(fault)));
        match folder_link(root) {
            Some(link) => message.action(link),
            None => message,
        }
    });
    kit::PaneStop::new("screen-page")
        .surface_in(div().id("screen-page"), "DmScreen")
        .flex()
        .flex_col()
        .size_full()
        .children(top)
        .children(temporary)
        .child(
            kit::v_flex()
                .flex_1()
                .min_h_0()
                .child(div().flex_1().min_h_0().child(body))
                .children(results)
                .children(measured),
        )
        .children(band)
        .children(dialog)
        .into_any_element()
}

fn measure_page(root: &SplatRoot) -> impl IntoElement + use<> {
    let measured = root.pages.screen.measured.clone();
    let strip = super::run::strip_height(root).unwrap_or_default();
    kit::on_prepaint(move |bounds, window, _| {
        let page = window.viewport_size().height - strip - bounds.size.height + S - XS;
        viewport::note(&measured.page, Some(page), window);
    })
}

/// The bar over the grid. Arrange takes its height, so no tile moves when it begins.
fn play_bar(root: &mut SplatRoot, window: &Window, cx: &mut Context<SplatRoot>) -> AnyElement {
    let page = root.page_width(window, cx);
    let on = root.app.sessions.on_screen();
    // During play the bar offers no new session, so Ctrl+N has no act.
    if !matches!(on, OnScreen::Playing(_)) {
        let press = kit::on_act(cx, planner::start_new_session);
        kit::new_key::claim(
            super::sessions::new_label(&root.app.sessions),
            press,
            window,
            cx,
        );
    }
    let bar = planner::play_bar(root, on, page, window, cx);
    let height = root.pages.screen.play_height.clone();
    let measure = kit::on_prepaint(move |bounds, _, _| height.set(bounds.size.height));
    let bar = div().relative().flex_none().child(bar);
    bar.child(measure.absolute().size_full()).into_any_element()
}

/// The one way from this page to a fight. The session that the page shows goes in play with it,
/// and the page that opens says so. A refusal changes nothing.
fn start_fight(
    root: &mut SplatRoot,
    planned: Option<Uuid>,
    open: impl FnOnce(&mut Encounters, &Campaign) + 'static,
) -> Result<(), String> {
    let session = root.app.sessions.on_screen().session();
    super::sessions::fight::start(root, session, planned, move |root, _| {
        root.app.fight_on_screen(open)
    })
}

pub(super) fn play_started(root: &mut SplatRoot, started: String) {
    root.pages.screen.pinned = Some(Pinned {
        from: (crate::Page::Run, root.app.screen.revision()),
        chose: Some((crate::design::ResultOrder::issue(), started, Leads::Nowhere)),
    });
}

fn listed_fight(
    root: &mut SplatRoot,
    planned: Option<Uuid>,
    act: ListAction,
) -> Result<(), String> {
    start_fight(root, planned, |page, active| page.list_act(act, active))
}

/// A fight that nobody planned, from a reader on any page.
pub(crate) fn fight_with(root: &mut SplatRoot, fight: &StartFight) {
    if root.app.page != crate::Page::Screen {
        return root.app.start_fight_with(fight);
    }
    let fight = fight.clone();
    let started = start_fight(root, None, move |page, active| {
        page.start_fight_with(&fight, active)
    });
    taken(root, started);
}

/// A paused fight that the bar of the DM screen offers.
pub(super) struct Paused {
    /// Latest first, with numbered setups together in the order of the plan.
    order: (usize, usize),
    name: String,
    /// Its round, and when it was saved.
    state: String,
    blocked: Option<String>,
    target: RunTarget,
}

impl Paused {
    /// During play only the fights that started or went on in its session, as in the tile: an old
    /// one stays in Encounters.
    pub(super) fn all(root: &SplatRoot, on: OnScreen) -> Vec<Self> {
        let app = &root.app;
        let (played, wait) = match on {
            OnScreen::Playing(id) => (Some(id), None),
            OnScreen::Next(id) => (None, app.sessions.session_use_blocked(id)),
            OnScreen::Nothing => (None, None),
        };
        let of_play = |run: &&SavedRunInfo| {
            let of_session = |id| app.timeline.run_is_in(id, played);
            played.is_none() || run.id.is_some_and(of_session)
        };
        let runs = app.encounters.paused_runs().filter(of_play);
        let runs = runs.enumerate().map(|(at, run)| {
            let target = run.target();
            let saved = run.saved_at.map(splat_party::party::calendar_time);
            let state = [run.state_words(false)].into_iter().chain(saved);
            let blocked = app.encounters.fight_blocked(run.source, Some(&target));
            Self {
                order: (at, 0),
                name: run.encounter.clone(),
                state: state.collect::<Vec<_>>().join(" · "),
                blocked: blocked.or_else(|| wait.map(str::to_owned)),
                target,
            }
        });
        runs.collect()
    }

    /// Only an open menu needs to read plans. A carried setup uses its number in
    /// the plan on screen first. If neither plan has the line, never guess a number.
    pub(super) fn distinguish(root: &mut SplatRoot, on: OnScreen, fights: &mut [Self]) {
        let names = |fights: &[Self]| {
            let mut counts = HashMap::new();
            for fight in fights {
                *counts.entry(fight.name.clone()).or_insert(0) += 1;
            }
            counts
        };
        let counts = names(fights);
        if counts.len() == fights.len() {
            return;
        }
        let index = root.app.lookup.index();
        super::sessions::with_plan(root, |sessions, _, book, plan| {
            let mut first = HashMap::new();
            for fight in fights.iter_mut() {
                if counts[&fight.name] == 1 {
                    continue;
                }
                let id = fight.target.id;
                let file = plan.saved_runs.at(&fight.target.path);
                let place = file.and_then(SavedRunInfo::planned_line);
                let setup = id.zip(place).and_then(|(id, place)| {
                    let candidates = [on.session(), Some(place.session)];
                    candidates.into_iter().flatten().find_map(|session| {
                        let rows = sessions
                            .plan_rows(session, book, plan.files(), index.as_deref())
                            .ok()?;
                        Some((session, *rows.setup_numbers.get(&id)?))
                    })
                });
                if let Some((session, n)) = setup.filter(|&(_, n)| n > 0)
                    && let Some(file) = file
                {
                    // Numbers start again for each encounter in each session.
                    let at = first.entry((session, file.source)).or_insert(fight.order.0);
                    fight.order = (*at, n);
                    fight.name = format!("{n} · {}", fight.name);
                }
                let session = setup
                    .map(|(session, _)| session)
                    .or_else(|| id.and_then(|id| book.run_session(id)))
                    .or_else(|| place.map(|place| place.session));
                if let Some(label) = session.and_then(|id| sessions.gv_name_of(id)) {
                    fight.name.push_str(&format!(" · {label}"));
                }
            }
        });
        fights.sort_by_key(|fight| fight.order);
        let counts = names(fights);
        let files = root.app.encounters.saved_files();
        for fight in fights {
            if counts[&fight.name] > 1 {
                let file = files.display_path(&fight.target.path);
                fight.name.push_str(&format!(" · {file}"));
            }
        }
    }

    /// In a menu: with the act where the menu has other acts too.
    pub(super) fn item(self, words: String, cx: &Context<SplatRoot>) -> kit::MenuItem {
        let id = format!("resume-{}", self.target.path.display());
        let item = kit::MenuItem::keyed(id, words).detail(self.state);
        item.blocked(self.blocked).on_click(resume(self.target, cx))
    }

    pub(super) fn words(&self) -> String {
        format!("{} · {}", crate::encounters::RESUME_FIGHT, self.name)
    }

    fn button(self, cx: &Context<SplatRoot>) -> kit::Button {
        let words = self.words();
        kit::Button::secondary("play-resume", words.clone())
            .icon(icons::RUN)
            .name(crate::encounters::RESUME_FIGHT)
            .fit()
            .hint(format!("{words} · {}", self.state))
            .blocked(self.blocked)
            .on_click(resume(self.target, cx))
    }
}

/// The most of a bar that the name of a fight takes. Its hint has the whole name.
const FIGHT_WIDTH: Pixels = px(240.);

/// One paused fight as a button, and more of them as a menu.
pub(super) fn resume_part(
    root: &mut SplatRoot,
    on: OnScreen,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> Option<AnyElement> {
    let mut paused = Paused::all(root, on);
    if paused.len() < 2 {
        let button = paused.pop()?.button(cx).density(Density::Read);
        return Some(div().max_w(FIGHT_WIDTH).child(button).into_any_element());
    }
    let words = format!("Paused fights {}", paused.len());
    let button = kit::Button::secondary("play-paused", words).icon(icons::RUN);
    let menu = kit::MenuButton::new("play-paused-menu", button.density(Density::Read));
    if menu.is_open(window, cx) {
        Paused::distinguish(root, on, &mut paused);
    }
    let items = paused.into_iter().map(|fight| {
        let name = fight.name.clone();
        fight.item(name, cx)
    });
    Some(items.fold(menu, kit::MenuButton::item).into_any_element())
}

fn resume(
    target: RunTarget,
    cx: &Context<SplatRoot>,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    cx.listener(move |root, _, _, cx| {
        let started = listed_fight(root, None, ListAction::Resume(target.clone()));
        taken(root, started);
        cx.notify();
    })
}

const ARRANGE_WAITS: &str = "Fix DM screen.json to arrange tiles.";
const OPEN_FOLDER: &str = "screen-open-folder";

fn unreadable(
    root: &SplatRoot,
    fault: &screen::Unreadable,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let next = match fault.line {
        Some(_) => "Fix the line in an editor. Splat reads the file again when it changes.",
        None => "Splat reads the file again when it changes.",
    };
    let mut message = kit::Message::new(kit::Tone::Error, fault.headline())
        .detail(kit::secondary_text(words_of(fault)))
        .detail(kit::body_text(next));
    if let Some(link) = folder_link(root) {
        let focus = kit::focus::own_stop(&OPEN_FOLDER.into(), window, cx);
        kit::pane_step::home(focus.clone(), window, cx);
        message = message.action(link.keyboard(focus, None, None));
    }
    let temporary = kit::Button::secondary("screen-temporary", "Use the built-in screen for now")
        .on_click(kit::clicked(cx, |root| {
            root.app.screen.use_temporary();
            // This is another screen, so it starts at its top.
            root.pages.screen.loaded().grids.clear();
        }));
    div()
        .pt(S)
        .max_w(theme::READER_MEASURE)
        .child(message.action(temporary))
        .into_any_element()
}

fn words_of(fault: &screen::Unreadable) -> String {
    match fault.line {
        Some(line) => format!("{} · line {line}: {}", screen::FILE, fault.reason),
        None => format!("{}: {}", screen::FILE, fault.reason),
    }
}

fn folder_link(root: &SplatRoot) -> Option<kit::Link> {
    let folder = root.app.screen.root()?.to_path_buf();
    Some(kit::OpenFile::Folder(folder).link(OPEN_FOLDER))
}

pub(crate) fn begin_results(root: &mut SplatRoot) {
    root.pages.screen.embedded.clear();
}

pub(crate) fn embed(root: &mut SplatRoot, results: Vec<AnyElement>) {
    root.pages.screen.embedded.extend(results);
}

/// The result of a group that joined the fight from its tile.
fn encounter_result(root: &SplatRoot, cx: &Context<SplatRoot>) -> Vec<AnyElement> {
    super::run::added(root, "screen-encounter-result", "plan", cx)
}

fn screen_acts(root: &SplatRoot, cx: &Context<SplatRoot>) -> Vec<AnyElement> {
    kit::acts(
        "screen-acts",
        root.app.screen.acts.newest_first(),
        cx,
        |root| &mut root.app.screen,
        |screen| &mut screen.acts,
    )
}

pub(crate) fn pin_footer(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let now = (root.app.page, root.app.screen.revision());
    let next = match root.app.sessions.on_screen() {
        OnScreen::Next(session) => Some(session),
        _ => None,
    };
    root.pages.screen.pinned.take_if(|pinned| {
        let chose = &pinned.chose;
        pinned.from != now
            || matches!(chose, Some((.., Leads::Play(session))) if next != Some(*session))
    });
    if let Some((id, words, leads)) = &root.pages.screen.pinned.as_ref()?.chose {
        let (tone, button) = match leads {
            Leads::Nowhere => (kit::Tone::Info, None),
            Leads::Tab(tab) => {
                let tab = tab.clone();
                let show = kit::Button::quiet("pin-show", SHOW).density(theme::Density::Read);
                let show = show.on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
                    root.app.screen.show = Some(tab.clone());
                }));
                (kit::Tone::Info, Some(show))
            }
            Leads::Play(session) => {
                let play = planner::play_here(&mut root.app, *session, cx);
                (kit::Tone::Warning, play)
            }
        };
        let build = || match button {
            Some(button) => kit::Message::new(tone, words.clone()).action(button),
            None => kit::Message::new(tone, words.clone()),
        };
        kit::results::report(cx, *id, build, false);
        return None;
    }
    let lines = screen_acts(root, cx);
    if lines.is_empty() {
        return None;
    }
    Some(
        kit::status::page_notice()
            .children(lines)
            .into_any_element(),
    )
}

fn footer(
    root: &mut SplatRoot,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let mut lines = screen_acts(root, cx);
    lines.append(&mut root.pages.screen.embedded);
    let measured = root.pages.screen.measured.clone();
    let playing = !root.pages.screen.arranging;
    let others = move |height: Pixels, window: &Window| {
        if playing {
            viewport::note(&measured.results, height, window);
        }
    };
    if lines.is_empty() {
        others(px(0.), window);
        return None;
    }
    let measure = kit::on_prepaint(move |bounds, window, _| {
        others(bounds.size.height + theme::HAIRLINE_WIDTH, window);
    });
    let content = kit::scroll_column(
        "screen-result-scroll",
        kit::v_flex().gap(S).pt(S).px(XS).children(lines),
    )
    .fit()
    .tracked(&root.pages.screen.result_scroll);
    let name = "DM screen results";
    let footer = kit::v_flex()
        .relative()
        .flex_none()
        .max_h(viewport::most_results())
        .mx(-XS)
        .pb(S)
        .border_t(theme::HAIRLINE_WIDTH)
        .border_color(colors().hairline)
        .id("screen-results")
        .role(gpui::Role::Group)
        .aria_label(name)
        .child(content)
        .child(measure)
        .child(kit::results::keep_messages_clear());
    Some(kit::target(footer, name).into_any_element())
}

/// In play a page with no room for the columns has the tiles in one column. Arrange keeps the grid.
fn stacks(width: Pixels, arranging: bool) -> bool {
    !arranging && width < px(screen::MIN_GRID_WIDTH)
}

/// The tiles are in reading order.
fn tile_layout<T>(
    tiles: Vec<(T, Place)>,
    width: Pixels,
    row_height: f32,
    arranging: bool,
) -> (Vec<(T, Rect)>, f32) {
    let (mut laid, mut height) = screen::lay(tiles, f32::from(width), row_height);
    if stacks(width, arranging) {
        height = 0.;
        for (_, rect) in &mut laid {
            (rect.x, rect.y, rect.width) = (0., height, width.into());
            height += tile::height(rect.height, false) + GAP;
        }
        height -= GAP;
    }
    for (_, rect) in &mut laid {
        rect.height = tile::height(rect.height, arranging);
        height = height.max(rect.y + rect.height);
    }
    (laid, height)
}

/// The control with the keyboard went, such as the Undo of a result, or the DM came back to the
/// page: the tile that had the keyboard last has it again, so its keys go on.
pub(crate) fn last_tile(root: &SplatRoot) -> Option<FocusHandle> {
    if root.app.page != crate::Page::Screen {
        return None;
    }
    let screen = &root.pages.screen;
    let last = screen.last.as_ref()?;
    let shown = shown(root)?;
    let here = shown.tiles().iter().any(|(key, _)| key == last);
    let tile = screen.tile_if(last).filter(|_| here)?;
    Some(tile.focus.clone())
}

fn grid(
    root: &mut SplatRoot,
    shown: ShownGrid,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, AnyElement) {
    let width = room_width(root, window, cx);
    let arranging = root.pages.screen.arranging;
    let grid_width = match arranging {
        true => width.max(px(screen::MIN_GRID_WIDTH)),
        false => width,
    };
    if arranging {
        root.pages
            .screen
            .grid(&shown.grid.id)
            .arrange(shown.grid.end_row());
    }
    let row_height = fit_rows(root, &shown.grid, window, cx).px();
    if let Some((tile, control)) = root.pages.screen.returns.take() {
        control.resume(&tile, window, cx);
    }
    let shown = std::rc::Rc::new(shown);
    let order = shown.tiles();
    if let Some((first, _)) = order.first() {
        let focus = root.pages.screen.tile(first, cx).focus.clone();
        kit::pane_step::home(focus, window, cx);
    }
    let captions = section_captions(root, &order);
    let places = order.iter().map(|(key, tile)| ((key, *tile), tile.place));
    let (laid, height) = tile_layout(places.collect(), width, row_height, arranging);
    let gauge = Gauge {
        column: screen::column_width(f32::from(width)),
        row: row_height,
    };
    if root.pages.screen.arrange.gauge.replace(gauge) != Some(gauge) {
        root.pages.screen.arrange.drag = None;
        root.pages.screen.drag = None;
    }
    let focused = order.iter().find(|(key, _)| {
        let state = root.pages.screen.tile_if(key);
        state.is_some_and(|state| state.focus.contains_focused(window, cx))
    });
    if let Some((key, _)) = focused.filter(|(key, _)| root.pages.screen.last.as_ref() != Some(key))
    {
        root.pages.screen.last = Some(key.clone());
        if shown.lookup_tab().is_none_or(|lookup| lookup.tile != *key) {
            root.pages.screen.lookup_trip = LookupTrip::Idle;
        }
    }
    let focused = focused.map(|(_, tile)| tile.id.clone());
    let panel_open = root.side_width(window, cx).is_some();
    let grid = root.pages.screen.grid(&shown.grid.id);
    let place = |id: &str| {
        let mut places = laid.iter();
        places.find(|((_, tile), _)| tile.id == id).map(|at| at.1)
    };
    let remember = grid.follow_panel(panel_open, width, focused, place);
    let handle = grid.scroll.clone();
    let gesture = grid.gesture.clone();
    let reveal = grid.reveal.take();
    let titles = arranging.then(|| std::rc::Rc::new(destinations(root, &shown.grid)));
    let section = planner::section_name(root);
    let sessions = &mut root.app.sessions;
    let session = sessions.on_screen().session();
    let session = session.and_then(|id| sessions.gv_name_of(id));
    // The bar over the grid has the name of the session.
    root.pages.screen.section = section.map(|section| match Some(&section) == session.as_ref() {
        true => "Whole note".to_owned(),
        false => section,
    });
    let mut tiles = Vec::with_capacity(laid.len());
    let mut rects = Vec::with_capacity(laid.len());
    for (number, ((key, tile), rect)) in laid.into_iter().enumerate() {
        let revealed = reveal.as_ref() == Some(&tile.id);
        rects.push((tile.id.clone(), rect));
        let slot = tile::Slot {
            shown: &shown,
            key,
            tile,
            number: number + 1,
            rect,
            section: captions
                .get(tile.id.as_str())
                .map(|(id, title)| (*id, title.as_str())),
            titles: titles.as_ref(),
        };
        let trackers = root.app.lookup.on_trackers()
            && selected(root, key, tile).is_some_and(|tab| tab.kind == Kind::Lookup);
        let drawn = tile::render(root, slot, window, cx);
        let shows = revealed.then(|| kit::reveal::reveal(kit::reveal::Align::Least));
        let (of, id) = (shown.grid.id.clone(), tile.id.clone());
        let press = cx.listener(move |root, _: &gpui::MouseDownEvent, _, _| {
            root.pages.screen.grid(&of).press(id.clone());
        });
        let place = boxed(rect).capture_any_mouse_down(press);
        let occupied = (!arranging).then(|| kit::results::tile(trackers));
        let place = place.child(drawn).children(shows).children(occupied);
        tiles.push(place.into_any_element());
    }
    let content = if let Some(titles) = titles {
        arrange::board(root, &shown, &titles, gauge, &handle, tiles, cx)
    } else if tiles.is_empty() {
        let words = "This grid has no tiles. Choose Arrange to add one.";
        let words = kit::text(Type::Body, colors().muted, words);
        let words = kit::v_flex().items_start().gap(S).pt(S).child(words);
        let start = kit::Button::secondary("screen-empty-arrange", "Arrange this grid")
            .blocked(root.app.screen.temporary().then_some(ARRANGE_WAITS))
            .density(Density::Read)
            .on_click(cx.listener(|root, _, window, cx| arrange::set(root, true, window, cx)));
        words.child(start).into_any_element()
    } else {
        let tiles = div().relative().w_full().h(px(height)).children(tiles);
        tiles.into_any_element()
    };
    let content = if arranging || root.app.screen.temporary() {
        content
    } else {
        let stack = stacks(width, arranging).then_some(rects);
        placement::drop_area(root, &shown, content, height.max(row_height), stack, cx)
    };
    let padded = div()
        .w(grid_width + XS + L)
        .pl(XS)
        .pr(L)
        .py(XS)
        .child(content);
    let plane = kit::scroll::plane(
        "screen-grid",
        &handle,
        &gesture,
        grid_width > width,
        "Pan left or right with Alt+Page Up or Alt+Page Down, or Alt+Shift+wheel.",
        XS,
        padded,
    );
    // Arrange draws its frames `XS` outside each tile: the scroll must not cut them.
    let area = div().absolute().top(-XS).left(-XS).right_0().bottom_0();
    let area = area.child(plane).children(remember);
    let area = div().relative().size_full().child(area);
    let area = div().size_full().pb(S).child(area);
    let area = kit::target(area, "screen-grid").into_any_element();
    (area, band::render(root, &shown, width, window, cx))
}
