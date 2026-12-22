//! The DM screen page: tiles on a grid of 12 columns, the band under them, and their keys.
use crate::design::acts::Acts;
use crate::gui::theme::{self, Density, L, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::rests::AskedIn;
use crate::screen::{self, Grid, Kind, Place, Rect, RowHeight, ShownGrid, TabKey, Tile, TileKey};
use crate::screen::{Title, View, resolved::Resolved};
use gpui::{
    AnyElement, Context, FocusHandle, InteractiveElement, IntoElement, ParentElement, Pixels,
    ScrollHandle, StatefulInteractiveElement, Styled, Window, div, px,
};
use std::collections::HashMap;
use uuid::Uuid;

mod arrange;
mod band;
mod grid_search;
mod keys;
pub(crate) mod placement;
mod settings;
mod tabs;
mod tile;
mod tiles;
mod viewport;
pub(crate) use arrange::request_trackers;
pub(crate) use keys::{key_down, save_key, sections as key_sections};
pub(crate) use tiles::lookup::take_keyboard as lookup_take_keyboard;

#[cfg(test)]
mod tests;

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

/// The state of one campaign's grids, tiles and tabs, by their keys.
#[derive(Default)]
pub(crate) struct Loaded {
    draft_editor: splat_content::recovery::Editor,
    campaign: Option<Uuid>,
    seen: Option<crate::design::memo::Revision>,
    grids: HashMap<String, viewport::GridState>,
    tiles: HashMap<TileKey, TileState>,
    tabs: HashMap<TabKey, TabState>,
    edits: settings::Edits,
    /// The grid shows before play.
    rehearsing: bool,
    /// The note's revision after the last task ticked in a Current section tile.
    task: Option<splat_content_ui::note_editor::history::BodyRevision>,
    /// The draft that a menu asked to open again.
    resume: Option<settings::Field>,
}

/// The result of a pin made on another page shows there until that page or the file changes.
struct Pinned {
    from: (crate::Page, crate::design::memo::Revision),
    /// The pin chose a tab and wrote nothing.
    chose: Option<String>,
}

#[derive(Default)]
pub struct State {
    placement: Option<placement::Picker>,
    pinned: Option<Pinned>,
    /// A note dragged from Lookup.
    drag: Option<placement::Drag>,
    grid_search: Option<grid_search::GridSearch>,
    /// The tab whose link opened Lookup in the same tile.
    lookup_return: Option<(TabKey, crate::lookup::LinkVisit)>,
    pub(crate) loaded: Option<Loaded>,
    /// The focus of each grid name in the band.
    pub(crate) dots: Vec<FocusHandle>,
    pub(crate) hovered_dot: Option<usize>,
    /// Results of Lookup, Trackers and Encounters for this frame's footer.
    embedded: Vec<AnyElement>,
    result_scroll: ScrollHandle,
    play_height: std::rc::Rc<std::cell::Cell<Pixels>>,
    pub(crate) arranging: bool,
    pub(crate) form: Option<settings::Form>,
    pub(crate) arrange: arrange::State,
    pub(crate) offered: tiles::Offered,
    pub(crate) composing: Option<tiles::Composing>,
}

impl State {
    pub(crate) fn loaded(&mut self) -> &mut Loaded {
        self.loaded.get_or_insert_default()
    }

    fn grid(&mut self, id: &str) -> &mut viewport::GridState {
        self.loaded().grids.entry(id.to_owned()).or_default()
    }

    pub(crate) fn tile(&mut self, key: &TileKey, cx: &mut gpui::App) -> &mut TileState {
        let tiles = &mut self.loaded().tiles;
        tiles.entry(key.clone()).or_insert_with(|| TileState {
            focus: cx.focus_handle(),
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

/// Once per frame, before anything draws.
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
        select_tab(root, &tile, tab, window, cx);
    }
    settings::open_draft(root, window, cx);
}

/// Whether the tab that the DM chose is still in the tile.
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
    let loaded = state.loaded();
    if loaded.seen.replace(revision) == Some(revision) {
        return;
    }
    let screen = &root.app.screen;
    if let Ok(screen) = screen.screen() {
        loaded.grids.retain(|id, _| screen.grid(id).is_some());
    }
    loaded.tiles.retain(|key, _| screen.tile(key).is_some());
    for tile in loaded.tiles.values_mut() {
        tile.tabs.search = None;
    }
    let gone: Vec<_> = loaded
        .tabs
        .extract_if(|key, _| screen.tab(key).is_none())
        .map(|(key, _)| key)
        .collect();
    arrange::drop_stale_drag(root);
    for key in gone {
        tab_hidden(root, &key);
    }
}

pub(crate) fn view(root: &mut SplatRoot) -> Option<View> {
    let played = root.app.sessions.played_session() != crate::sessions::page::Played::No;
    let state = &mut root.pages.screen;
    if played {
        state.loaded().rehearsing = false;
    }
    let grid = played || state.arranging || state.loaded().rehearsing;
    let campaign = root.app.campaigns.active_id();
    root.app.screen.view(campaign, grid, &root.app.screen_kept)
}

fn shown(root: &mut SplatRoot) -> Option<ShownGrid> {
    match view(root) {
        Some(View::Grid(shown)) => Some(shown),
        _ => None,
    }
}

fn rehearsing(root: &SplatRoot) -> bool {
    (root.pages.screen.loaded.as_ref()).is_some_and(|loaded| loaded.rehearsing)
}

/// Whether the page shows this grid in Play or in Arrange, so that its controls act.
fn acts_on(root: &mut SplatRoot, grid: &str, arranging: bool) -> bool {
    let state = &root.pages.screen;
    root.app.page == crate::Page::Screen
        && state.arranging == arranging
        && (arranging || state.form.is_none())
        && shown(root).is_some_and(|shown| shown.grid.id == grid)
}

/// A handler that acts only while `acts_on`.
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

/// The answer of an act on the file. The page shows the reason of a refusal.
fn taken<T>(root: &mut SplatRoot, result: Result<T, String>) -> Option<T> {
    match result {
        Ok(done) => {
            end_refusal(root);
            Some(done)
        }
        Err(why) => {
            root.app.screen.acts.refuse(why);
            None
        }
    }
}

fn end_refusal(root: &mut SplatRoot) {
    let acts = &mut root.app.screen.acts;
    let refusal = acts.newest_first().find(|act| Acts::is_refusal(act));
    if let Some(id) = refusal.map(|act| act.id) {
        acts.dismiss(id);
    }
}

/// Bring the Lookup tile into view.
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
    root.pages.sessions.planner.notes_origin = None;
    end_refusal(root);
    let state = &mut root.pages.screen;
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

fn tab_hidden(root: &mut SplatRoot, key: &TabKey) {
    let gone = |grid: &str, tab: &str| grid == key.tile.grid && tab == key.local_name();
    root.app.trackers.tiles_hidden(&gone);
    root.app.rests.end_asks(|asked| match asked {
        AskedIn::Tile { grid, tile } => gone(grid, tile),
        AskedIn::Plan(_) => false,
    });
}

/// The tab that a tile shows in this window.
fn selected<'a>(root: &SplatRoot, key: &TileKey, tile: &'a Tile) -> Option<&'a screen::Tab> {
    let campaign = root.app.campaigns.active_id();
    tile.selected(campaign.and_then(|campaign| root.app.screen_kept.tab(campaign, key)))
}

fn current_tab(root: &SplatRoot, key: &TileKey) -> Option<TabKey> {
    let tile = root.app.screen.tile(key)?;
    Some(key.with(&selected(root, key, tile)?.id))
}

fn select_tab(
    root: &mut SplatRoot,
    key: &TileKey,
    tab: Option<String>,
    window: &Window,
    cx: &gpui::App,
) {
    let Some(campaign) = root.app.campaigns.active_id() else {
        return;
    };
    let old = current_tab(root, key);
    let state = &mut root.pages.screen;
    state.lookup_return.take_if(|(from, _)| from.tile == *key);
    if let Some(tile) = state.loaded().tiles.get_mut(key) {
        tile.tabs.search = None;
    }
    state.grid(&key.grid).navigated();
    if let Some(old) = old {
        tab_hidden(root, &old);
    }
    root.app.screen_kept.select_tab(campaign, key, tab);
    root.place_lookup(window, cx);
}

/// The entry that a pin finds now, by its place in the index.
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
fn live_title(root: &SplatRoot, kind: &Kind) -> Title {
    match pinned_entry(root, kind) {
        Some((index, at)) => Title::Words(index.items[at].entry.name.clone()),
        None => kind.title(),
    }
}

/// Where a tab's words come from.
fn source_name(root: &SplatRoot, kind: &Kind) -> Option<String> {
    match kind {
        Kind::Section(section) => Some(match &section.target {
            screen::Target::Note(path) => path.clone(),
            screen::Target::ThisSession => "This session".to_owned(),
        }),
        Kind::Entry(pin) => Some(match pinned_entry(root, kind) {
            Some((index, at)) => index.result_detail(at),
            None => pin.entry.as_str().to_owned(),
        }),
        _ => None,
    }
}

fn number_repeats(names: &mut [String]) {
    let mut counts = HashMap::new();
    for name in &*names {
        *counts.entry(name.clone()).or_insert(0) += 1;
    }
    for (at, name) in names.iter_mut().enumerate() {
        if counts[name] > 1 {
            *name = format!("{} · {name}", at + 1);
        }
    }
}

/// Each tab's name, with its source when two have one title, and its full name.
fn tab_names(root: &SplatRoot, tabs: &[screen::Tab]) -> Vec<(String, String)> {
    let titles: Vec<_> = tabs
        .iter()
        .map(|tab| live_title(root, &tab.kind).to_string())
        .collect();
    let mut details = Vec::new();
    let mut names = Vec::new();
    for (tab, title) in tabs.iter().zip(&titles) {
        let source = source_name(root, &tab.kind);
        let detail = source.map_or_else(|| title.clone(), |source| format!("{title} · {source}"));
        let short = pinned_entry(root, &tab.kind)
            .and_then(|(index, at)| Some(format!("{title} · {}", index.items[at].source_label()?)));
        names.push(
            if titles.iter().filter(|other| *other == title).count() == 1 {
                title.clone()
            } else {
                short.unwrap_or_else(|| detail.clone())
            },
        );
        details.push(detail);
    }
    number_repeats(&mut names);
    number_repeats(&mut details);
    names.into_iter().zip(details).collect()
}

type Titles = HashMap<String, Title>;

/// Each tile's title in this window, numbered as Alt+number when several have it.
fn destinations(root: &SplatRoot, grid: &Grid) -> Titles {
    let tiles = grid.reading_order();
    let titles: Vec<_> = tiles
        .iter()
        .map(|tile| {
            let key = TileKey {
                grid: grid.id.clone(),
                tile: tile.id.clone(),
            };
            match selected(root, &key, tile).map(|tab| live_title(root, &tab.kind)) {
                Some(title) if tile.tabs.len() > 1 => {
                    Title::Words(format!("{title} +{}", tile.tabs.len() - 1))
                }
                title => title.unwrap_or_else(|| tile.title()),
            }
        })
        .collect();
    let repeats = |title: &Title| titles.iter().filter(|t| t.words() == title.words()).count() > 1;
    let numbered = titles.iter().enumerate().map(|(at, title)| {
        let title = match repeats(title) {
            true => Title::Words(format!("Tile {} · {title}", at + 1)),
            false => title.clone(),
        };
        (tiles[at].id.clone(), title)
    });
    numbered.collect()
}

/// The page less the scroll bar's lane and a gap before it.
fn room_width(root: &SplatRoot, window: &Window, cx: &gpui::App) -> Pixels {
    root.page_width(window, cx) - theme::SCROLL_BAR_WIDTH - L
}

/// The DM's own row height, else rows that fit the starter layout, or at least twelve rows.
fn fit_rows(root: &SplatRoot, grid: Option<&Grid>, window: &Window) -> RowHeight {
    let kept = &root.app.screen_kept;
    if kept.row_height.is_some() {
        return kept.row_height();
    }
    let room = window.viewport_size().height - Density::Read.row() * 4. - S * 2.;
    let cell = |rows: u32| f32::from((room + L) / rows as f32 - L) as i64;
    let occupied = grid.map_or(0, Grid::end_row);
    if occupied == 0 || grid.is_some_and(Grid::has_starter_layout) {
        RowHeight::new(cell(screen::STARTER_ROWS))
    } else {
        RowHeight::new(cell(occupied.max(12)).max(kept.row_height().get().into()))
    }
}

/// The measures of the grid's cells.
#[derive(Clone, Copy, PartialEq)]
struct Gauge {
    column: f32,
    row: f32,
}

const GAP: f32 = 16.0;

impl Gauge {
    fn rect(self, place: Place) -> Rect {
        screen::place_rect(place, self.column, self.row, GAP)
    }
}

/// A tile's search closes before the shell's Escape closes a panel.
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

/// The tab to which Back in Lookup returns, while its tile shows Lookup as the link left it.
fn return_target(root: &SplatRoot) -> Option<&TabKey> {
    let (key, at) = root.pages.screen.lookup_return.as_ref()?;
    root.app.screen.tab(key)?;
    let active = root.app.screen.tab(&current_tab(root, &key.tile)?)?;
    let here = root.app.page == crate::Page::Screen
        && active.kind == Kind::Lookup
        && at.is_current(&root.app.lookup);
    here.then_some(key)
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

/// Open a link of tab `from` in Lookup, which can be another tab of the same tile.
fn lookup_for_link(
    root: &mut SplatRoot,
    from: &TabKey,
    window: &mut Window,
    cx: &mut gpui::App,
    open: impl FnOnce(&mut SplatRoot),
) {
    // The tab first: else Lookup opens the side panel too.
    let lookup = shown(root).and_then(|shown| shown.lookup_tab());
    let switched =
        lookup.is_some_and(|key| key.tile == from.tile && tabs::choose(root, &key, window, cx));
    open(root);
    show_link(root);
    if switched {
        root.pages.screen.lookup_return = Some((from.clone(), root.app.lookup.link_visit()));
        root.app.lookup.take_keyboard();
    }
}

fn show_link(root: &mut SplatRoot) {
    if root.app.lookup.place() == crate::lookup::Place::Panel {
        root.app.notes_give_way();
    } else {
        reveal_lookup(root);
    }
}

/// Where the page leaves Lookup now: its tile, or the side panel.
pub(crate) fn lookup_host(root: &mut SplatRoot, _: &Window, _: &gpui::App) -> crate::lookup::Host {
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

pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let view = view(root);
    let empty = matches!(view, Some(View::NotPlayed));
    let drawn = matches!(view, Some(View::Grid(_)));
    let (body, band) = match view {
        None => (div().into_any_element(), None),
        Some(View::NotPlayed) => (not_played(root, cx), None),
        Some(View::Fault(fault)) => (unreadable(root, &fault, cx), None),
        Some(View::Grid(shown)) => {
            let (area, band) = grid(root, shown, window, cx);
            (area, Some(band))
        }
    };
    let mut results = tracker_results(root, cx);
    results.extend(encounter_result(root, cx));
    results.extend(tiles::party::results(root, cx));
    embed(root, results);
    let results = footer(root, cx);
    // A form waits while the file cannot be read.
    let dialog = drawn.then(|| settings::dialog(root, window, cx)).flatten();
    let top = if drawn && root.pages.screen.arranging {
        arrange::guidance(root, cx)
    } else if rehearsing(root) {
        let choices = kit::Button::secondary("screen-choices", "Session choices")
            .density(Density::Read)
            .on_click(cx.listener(|root, _, window, cx| {
                root.pages.screen.loaded().rehearsing = false;
                tiles_hidden(root);
                root.place_lookup(window, cx);
                cx.notify();
            }));
        let words = kit::secondary_text("Viewing the grid before play");
        let row = kit::h_flex().gap(S).flex_none().child(choices).child(words);
        Some(row.into_any_element())
    } else {
        play_bar(root, empty, cx)
    };
    let temporary = root.app.screen.screen().err();
    let temporary = temporary
        .filter(|_| root.app.screen.temporary())
        .map(|fault| {
            let words = "Using the built-in screen. Layout changes are off.";
            let message = kit::Message::new(kit::Tone::Warning, words);
            with_folder(root, message.detail(kit::secondary_text(words_of(fault))))
        });
    page_scope()
        .surface_in(div().id("screen-page"), "DmScreen")
        .flex()
        .flex_col()
        .size_full()
        .children(top)
        .children(temporary)
        .child(div().flex_1().min_h_0().child(body))
        .children(results)
        .children(band)
        .children(dialog)
        .into_any_element()
}

/// The play controls. Their room stays when they go, so no target moves under the pointer.
fn play_bar(root: &mut SplatRoot, empty: bool, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let height = root.pages.screen.play_height.clone();
    if let Some(bar) = super::sessions::planner::play_bar(root, cx) {
        let measure = kit::on_prepaint(move |bounds, _, _| height.set(bounds.size.height));
        let bar = div().relative().flex_none().child(bar);
        return Some(bar.child(measure.absolute().size_full()).into_any_element());
    }
    let name = crate::Page::Screen.name();
    if height.get() > px(0.) {
        let title = kit::text(Type::Title, colors().text, name);
        let row = kit::h_flex().flex_none().h(height.get()).child(title);
        return Some(row.into_any_element());
    }
    empty.then(|| kit::page_header(name, None, Vec::new()).into_any_element())
}

/// Resume the one paused fight, or go to Encounters to choose one.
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
        let button = kit::Button::primary_when(primary, id, format!("Paused fights ({count})"));
        let button = button.icon(icons::RUN).hint("Choose a fight in Encounters");
        let open = cx.listener(|root, _, _, cx| root.show_page(crate::Page::Encounters, cx));
        return Some(button.on_click(open));
    }
    let target = run.target();
    let resume = crate::encounters::RESUME_FIGHT;
    let label = format!("{resume} · {}", run.encounter);
    let button = kit::Button::primary_when(primary, id, label)
        .name(resume)
        .fit()
        .icon(icons::RUN)
        .hint(format!("Resume “{}”", run.encounter))
        .on_click(kit::clicked(cx, move |root| {
            root.app.sessions.wants_resume = Some(target.clone());
        }));
    Some(button)
}

/// The next steps while no session is played: the prepared session, a paused fight, a new one.
fn not_played(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let fault = root.app.screen.screen().err().cloned();
    let waits = fault.is_some().then_some(ARRANGE_WAITS);
    let locked = root.app.sessions.gv_locked();
    let prepared = root.app.sessions.gv_list_playing();
    let prepared = prepared.and_then(|id| {
        let note = root.app.sessions.gv_note_of(id)?;
        Some((id, note.label(), note.date.clone()))
    });
    let resume = resume_button(root, prepared.is_none(), cx);
    let rule = match (&prepared, &resume) {
        (Some((_, name, date)), Some(_)) => format!(
            "“{name}” is dated {date}. A fight resumed here records events in this session."
        ),
        (Some((_, name, date)), None) => {
            format!("“{name}” is dated {date}. Play it now or start a new session.")
        }
        (None, Some(_)) => {
            format!("{NOT_PLAYED_RULE} A fight resumed here has no session for its events.")
        }
        (None, None) => NOT_PLAYED_RULE.to_owned(),
    };
    let first = resume.is_none() && prepared.is_none();
    let play = prepared.map(|(id, name, _)| {
        kit::Button::primary("screen-play", format!("Play session · {name}"))
            .fit()
            .icon(icons::RUN)
            .name(format!("Play {name}"))
            .hint("Play without changing the session date")
            .blocked(locked.then_some("Choose what to keep on the Session page first."))
            .on_click(cx.listener(move |root, _, _, cx| {
                super::sessions::planner::play_prepared(root, id, cx);
            }))
    });
    let new = kit::Button::primary_when(first, "screen-new-session", "New session")
        .opens_form()
        .icon(icons::ADD)
        .blocked(locked.then_some("Other sessions wait until you choose what to keep."))
        .on_click(cx.listener(|root, _, _, cx| {
            root.app.sessions.gv_start_new_session();
            root.show_page(crate::Page::Sessions, cx);
        }));
    let grid = kit::Button::secondary("screen-view-grid", "View grid")
        .blocked(waits)
        .on_click(cx.listener(|root, _, window, cx| {
            root.pages.screen.loaded().rehearsing = true;
            root.place_lookup(window, cx);
            cx.notify();
        }));
    let arrange = kit::Button::secondary("screen-empty-state-arrange", "Arrange")
        .name("Arrange the DM screen")
        .blocked(waits)
        .on_click(cx.listener(|root, _, window, cx| arrange::set(root, true, window, cx)));
    let steps = play.into_iter().chain(resume).chain([new, grid, arrange]);
    let steps = kit::empty::steps(steps.collect::<Vec<_>>());
    let steps = kit::v_flex()
        .gap(S)
        .child(steps)
        .children(waits.map(kit::secondary_text));
    let title = "No session is being played";
    let page = crate::Page::Screen;
    let empty = super::page_empty(page, icons::SCREEN, title, Some(&rule), steps);
    let fault = fault.map(|fault| fault_message(root, &fault));
    let fault = fault.map(|fault| div().pt(L).max_w(theme::READER_MEASURE).child(fault));
    kit::v_flex()
        .size_full()
        .child(empty)
        .children(fault)
        .into_any_element()
}

const ARRANGE_WAITS: &str = "Fix DM screen.json to arrange tiles.";
pub(crate) const NOT_PLAYED_RULE: &str =
    "Choose Play on the Session page, start round 1, resume a fight or start recording.";

/// The page in place of a grid that cannot be read.
fn unreadable(
    root: &SplatRoot,
    fault: &screen::Unreadable,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let temporary = kit::Button::secondary("screen-temporary", "Use the built-in screen for now")
        .on_click(kit::clicked(cx, |root| root.app.screen.use_temporary()));
    let message = fault_message(root, fault).action(temporary);
    kit::v_flex()
        .size_full()
        .child(kit::page_header(
            crate::Page::Screen.name(),
            None,
            Vec::new(),
        ))
        .child(div().max_w(theme::READER_MEASURE).child(message))
        .into_any_element()
}

fn words_of(fault: &screen::Unreadable) -> String {
    match fault.line {
        Some(line) => format!("{} · line {line}: {}", screen::FILE, fault.reason),
        None => format!("{}: {}", screen::FILE, fault.reason),
    }
}

fn fault_message(root: &SplatRoot, fault: &screen::Unreadable) -> kit::Message {
    let next = match fault.line {
        Some(_) => "Fix the line in an editor. Splat reads the file again when it changes.",
        None => "Splat reads the file again when it changes.",
    };
    let message = kit::Message::new(kit::Tone::Error, fault.headline())
        .detail(kit::secondary_text(words_of(fault)))
        .detail(kit::body_text(next));
    with_folder(root, message)
}

fn with_folder(root: &SplatRoot, message: kit::Message) -> kit::Message {
    let folder = root.app.screen.root();
    match folder.and_then(crate::design::outcome::file_url) {
        Some(url) => message.action(
            kit::Link::new("screen-open-folder", "Open the folder")
                .hint(
                    folder
                        .unwrap_or(std::path::Path::new(""))
                        .display()
                        .to_string(),
                )
                .on_click(move |_, _, cx| cx.open_url(&url)),
        ),
        None => message,
    }
}

/// The page outside every tile, for Ctrl+Z.
fn page_scope() -> kit::UndoScope {
    kit::UndoScope::new("screen-page")
}

pub(crate) fn begin_results(root: &mut SplatRoot) {
    root.pages.screen.embedded.clear();
}

/// Put drawn results in the page's footer of this frame.
pub(crate) fn embed(root: &mut SplatRoot, results: Vec<AnyElement>) {
    root.pages.screen.embedded.extend(results);
}

/// Lines of Lookup or Trackers: in the page's footer on the DM screen, else for the caller.
pub(crate) fn embedded_results<A: Clone + 'static>(
    root: &mut SplatRoot,
    _: &Window,
    _: &gpui::App,
    id: impl Into<kit::messages::Footer>,
    lines: Vec<crate::design::outcome::plain::PlainLine<A>>,
    press: impl Fn(crate::design::outcome::Press<A>, &mut Window, &mut gpui::App) + 'static,
) -> Vec<AnyElement> {
    let lines = kit::messages::lines(id, &root.pages.lookup.undo_scope(), lines, press);
    if root.app.page == crate::Page::Screen {
        embed(root, lines);
        return Vec::new();
    }
    lines
}

/// The result of an encounter that joined the open fight, with the run's own Undo.
fn encounter_result(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Vec<AnyElement> {
    use crate::design::outcome::{Messages, PaneFrame};
    let frame = PaneFrame::new();
    let Some(line) = tiles::encounter_result(root, &frame) else {
        return Vec::new();
    };
    let mut messages = Messages::new();
    messages.kept(line);
    let run = root.app.encounters.run();
    if let Some(refusal) = run.and_then(crate::encounter_run::Run::undo_refusal_message) {
        messages.outcome(refusal);
    }
    let press = kit::messages::handler(cx, |root, press, _, cx| {
        if let Some(ticket) = press.ticket
            && let Some(run) = root.app.encounters.run_mut()
        {
            let _ = run.undo_plan_join(ticket);
            cx.notify();
        }
    });
    kit::messages::lines(
        "screen-encounter-result",
        &page_scope(),
        messages.into_plain(),
        press,
    )
}

/// The trackers' results. Ctrl+Z reaches them in the tile, or the Lookup, that acted last.
fn tracker_results(root: &SplatRoot, cx: &Context<SplatRoot>) -> Vec<AnyElement> {
    let from = &root.app.trackers.pressed_in;
    let mut tabs = (root.pages.screen.loaded.iter()).flat_map(|loaded| loaded.tabs.keys());
    let scope = if *from == crate::trackers::view::AskedIn::Trackers {
        root.pages.lookup.undo_scope()
    } else if let Some(key) = tabs.find(|key| tiles::asked_in(key) == *from) {
        tile::scope(key)
    } else {
        kit::UndoScope::new("screen-hidden-tracker")
    };
    super::trackers::results(root, &scope, cx)
}

fn screen_acts(root: &SplatRoot, cx: &Context<SplatRoot>) -> Vec<AnyElement> {
    kit::acts(
        "screen-acts",
        &page_scope(),
        root.app.screen.acts.newest_first(),
        cx,
        |root| &mut root.app.screen,
        |screen| &mut screen.acts,
    )
}

/// The result of a pin, on the page where the DM pinned.
pub(crate) fn pin_footer(
    root: &mut SplatRoot,
    _: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let now = (root.app.page, root.app.screen.revision());
    let pinned = &mut root.pages.screen.pinned;
    pinned.take_if(|pinned| pinned.from != now);
    let lines = match &pinned.as_ref()?.chose {
        Some(words) => vec![kit::secondary_text(words.clone()).into_any_element()],
        None => screen_acts(root, cx),
    };
    let shown = !lines.is_empty();
    shown.then(|| {
        kit::status::page_notice()
            .children(lines)
            .into_any_element()
    })
}

/// The results under the grid, in a box that scrolls and never covers half the page.
fn footer(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let mut lines = screen_acts(root, cx);
    lines.append(&mut root.pages.screen.embedded);
    if lines.is_empty() {
        return None;
    }
    let row = Density::Read.control() + S;
    // Older results open over the bottom of the grid. No tile moves.
    let over = lines.len() > 1;
    let content = kit::scroll::fitting_column_with(
        "screen-result-scroll",
        &root.pages.screen.result_scroll,
        kit::v_flex().gap(S).pt(S).px(XS).children(lines),
    );
    let name = "DM screen results";
    let footer = kit::v_flex()
        .flex_none()
        .max_h(row * 4. + S * 2.)
        .mx(-XS)
        .pb(S)
        .border_t(theme::HAIRLINE_WIDTH)
        .border_color(colors().hairline)
        .id("screen-results")
        .role(gpui::Role::Group)
        .aria_label(name)
        .child(content);
    let footer = kit::target(footer, name);
    if !over {
        return Some(footer.into_any_element());
    }
    let footer = footer.absolute().bottom_0().left_0().right_0();
    let footer = footer.bg(colors().page).occlude();
    let room = div().relative().flex_none().h(row * 2. + S);
    Some(room.child(footer).into_any_element())
}

/// The boxes of a grid's tiles at its full size, and its height.
fn tile_layout<T>(
    tiles: Vec<(T, Place)>,
    width: Pixels,
    row_height: f32,
    arranging: bool,
) -> (Vec<(T, Rect)>, f32) {
    let (mut laid, mut height) = screen::lay(tiles, f32::from(width), row_height, GAP);
    for (_, rect) in &mut laid {
        rect.height = tile::height(rect.height, arranging);
        height = height.max(rect.y + rect.height);
    }
    (laid, height)
}

/// The grid in its scroll area, and the band under it.
fn grid(
    root: &mut SplatRoot,
    shown: ShownGrid,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, AnyElement) {
    let width = room_width(root, window, cx);
    let grid_width = width.max(px(screen::MIN_GRID_WIDTH));
    let arranging = root.pages.screen.arranging;
    let row_height = fit_rows(root, Some(&shown.grid), window).px();
    let shown = std::rc::Rc::new(shown);
    let order = shown.tiles();
    let mut headings = HashMap::new();
    for (key, tile) in &order {
        if let Some(Kind::Section(section)) = selected(root, key, tile).map(|tab| &tab.kind) {
            *headings.entry(section.heading.as_str()).or_insert(0) += 1;
        }
    }
    let places = order.iter().map(|(key, tile)| ((key, *tile), tile.place));
    let (laid, height) = tile_layout(places.collect(), width, row_height, arranging);
    let gauge = Gauge {
        column: screen::column_width(f32::from(width), GAP),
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
    let focused = focused.map(|(_, tile)| tile.id.clone());
    let panel_open = root.side_width(window, cx).is_some();
    let grid = root.pages.screen.grid(&shown.grid.id);
    let remember = grid.follow_panel(panel_open, width, focused);
    if grid.left_origin() {
        root.pages.sessions.planner.notes_origin = None;
    }
    let handle = grid.scroll.clone();
    let gesture = grid.gesture.clone();
    let reveal = grid.reveal.take();
    let titles = arranging.then(|| std::rc::Rc::new(destinations(root, &shown.grid)));
    let mut tiles = Vec::with_capacity(laid.len());
    for (number, ((key, tile), rect)) in laid.into_iter().enumerate() {
        let revealed = reveal.as_ref() == Some(&tile.id);
        // Beside a panel, buttons and notices stay in view while a part of their tile does.
        let kind = selected(root, key, tile).map(|tab| &tab.kind);
        let least = kind
            .filter(|_| panel_open && !arranging && !revealed)
            .filter(|kind| matches!(kind, Kind::QuickActions(_) | Kind::Due))
            .map(|kind| f32::from(kind.spec().least.cols) * (gauge.column + GAP) - GAP);
        let reading = viewport::reading_area(rect, width, handle.offset().x, least);
        let rect = if arranging { rect } else { reading };
        let slot = tile::Slot {
            shown: &shown,
            key,
            tile,
            number: number + 1,
            rect,
            reading,
            headings: &headings,
            titles: titles.as_ref(),
        };
        let drawn = tile::render(root, slot, window, cx);
        let place = div()
            .absolute()
            .left(px(rect.x))
            .top(px(rect.y))
            .w(px(rect.width))
            .h(px(rect.height))
            .child(drawn)
            .children(revealed.then(|| kit::reveal::reveal(kit::reveal::Align::Least)));
        tiles.push(place.into_any_element());
    }
    let content = if let Some(titles) = titles {
        arrange::board(root, &shown, &titles, gauge, &handle, tiles, cx)
    } else if tiles.is_empty() {
        let words = "This grid has no tiles. Choose Arrange to add one.";
        let words = kit::text(Type::Body, colors().muted, words);
        div().pt(S).child(words).into_any_element()
    } else {
        let tiles = div().relative().w_full().h(px(height)).children(tiles);
        tiles.into_any_element()
    };
    let content = if arranging || root.app.screen.temporary() {
        content
    } else {
        placement::drop_area(root, &shown, content, height.max(row_height), window, cx)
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
    let area = div()
        .size_full()
        .pb(S)
        .child(div().relative().size_full().child(area));
    let area = kit::target(area, "screen-grid").into_any_element();
    (area, band::render(root, &shown, width, window, cx))
}
