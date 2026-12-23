//! The DM screen page: tiles on a grid of 12 columns, the band under them, and their keys.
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
pub(crate) use settings::resume_draft;
mod tabs;
mod tile;
mod tiles;
pub(crate) use tiles::party::shows_rest;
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

#[derive(Default)]
pub(crate) struct Loaded {
    draft_editor: splat_content::recovery::Editor,
    campaign: Option<Uuid>,
    seen: Option<crate::design::memo::Revision>,
    grids: HashMap<String, viewport::GridState>,
    tiles: HashMap<TileKey, TileState>,
    tabs: HashMap<TabKey, TabState>,
    edits: settings::Edits,
    rehearsing: bool,
    resume: Option<settings::Field>,
}

struct Pinned {
    from: (crate::Page, crate::design::memo::Revision),
    chose: Option<String>,
}

#[derive(Default)]
pub struct State {
    placement: Option<placement::Picker>,
    pinned: Option<Pinned>,
    drag: Option<placement::Drag>,
    grid_search: Option<grid_search::GridSearch>,
    lookup_return: Option<(TabKey, (uuid::Uuid, u64))>,
    pub(crate) loaded: Option<Loaded>,
    pub(crate) dots: Vec<FocusHandle>,
    pub(crate) hovered_dot: Option<usize>,
    /// Results of Lookup, Trackers and Encounters for this frame's footer.
    embedded: Vec<AnyElement>,
    result_scroll: ScrollHandle,
    play_height: std::rc::Rc<std::cell::Cell<Pixels>>,
    measured: std::rc::Rc<viewport::Measured>,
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
        select_tab(root, &tile, tab, window, cx);
    }
    settings::open_draft(root, window, cx);
}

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
            root.app.screen.acts.refuse(why);
            None
        }
    }
}

fn end_refusal(root: &mut SplatRoot) {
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

fn tab_names(root: &SplatRoot, tabs: &[screen::Tab]) -> Vec<(String, String)> {
    let titles = tabs
        .iter()
        .map(|tab| live_title(root, &tab.kind).to_string());
    let titles: Vec<_> = titles.collect();
    let named = tabs.iter().zip(&titles).map(|(tab, title)| {
        let source = source_name(root, &tab.kind);
        let detail = source.map_or_else(|| title.clone(), |source| format!("{title} · {source}"));
        if titles.iter().filter(|other| *other == title).count() == 1 {
            return (title.clone(), detail);
        }
        let entry = pinned_entry(root, &tab.kind);
        let short = entry
            .and_then(|(index, at)| Some(format!("{title} · {}", index.items[at].source_label()?)));
        (short.unwrap_or_else(|| detail.clone()), detail)
    });
    let (mut names, mut details): (Vec<_>, Vec<_>) = named.unzip();
    number_repeats(&mut names);
    number_repeats(&mut details);
    names.into_iter().zip(details).collect()
}

type Titles = HashMap<String, Title>;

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
            count => Title::Words(format!("{title} +{}", count - 1)),
        }
    });
    let titles: Vec<_> = titles.collect();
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

fn room_width(root: &SplatRoot, window: &Window, cx: &gpui::App) -> Pixels {
    root.page_width(window, cx) - theme::SCROLL_BAR_WIDTH - L
}

/// The height of the rows in play. Arrange holds it still.
fn fit_rows(root: &SplatRoot, grid: &Grid, window: &Window, cx: &gpui::App) -> RowHeight {
    let room = viewport::Room::of(root, window, cx);
    let visit = root.pages.screen.grid_if(&grid.id);
    match visit.and_then(|grid| grid.visit.as_ref()) {
        Some(visit) => room.row(visit.rows, visit.results),
        None => {
            let lines = root.app.screen.acts.newest_first().count();
            room.row(grid.end_row(), room.results(lines))
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Gauge {
    column: f32,
    row: f32,
}

const GAP: f32 = 16.0;

fn boxed(rect: Rect) -> gpui::Div {
    let place = div().absolute().left(px(rect.x)).top(px(rect.y));
    place.w(px(rect.width)).h(px(rect.height))
}

impl Gauge {
    fn rect(self, place: Place) -> Rect {
        screen::place_rect(place, self.column, self.row, GAP)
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

fn return_target(root: &SplatRoot) -> Option<&TabKey> {
    let (key, at) = root.pages.screen.lookup_return.as_ref()?;
    root.app.screen.tab(key)?;
    let active = root.app.screen.tab(&current_tab(root, &key.tile)?)?;
    let here = root.app.page == crate::Page::Screen
        && active.kind == Kind::Lookup
        && root.app.lookup.entry_visit() == Some(*at);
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
        let visit = root.app.lookup.entry_visit();
        root.pages.screen.lookup_return = visit.map(|visit| (from.clone(), visit));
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
        Some(View::Fault(fault)) => {
            // A form that waits has the keyboard again when the file reads again.
            if let Some(form) = &mut root.pages.screen.form {
                form.focus = true;
            }
            (unreadable(root, &fault, cx), None)
        }
        Some(View::Grid(shown)) => {
            let form = &mut root.pages.screen.form;
            form.take_if(|form| *form.field.grid() != shown.grid.id);
            let (area, band) = grid(root, shown, window, cx);
            (area, Some(band))
        }
    };
    let mut results = tracker_results(root, cx);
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
    let temporary = root.app.screen.temporary();
    let temporary = root.app.screen.screen().err().filter(|_| temporary);
    let temporary = temporary.map(|fault| {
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

/// The play controls. Their room stays when they go, so no target moves under the pointer.
/// With no grid, the page itself offers to resume.
fn play_bar(root: &mut SplatRoot, empty: bool, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let height = root.pages.screen.play_height.clone();
    if !empty && let Some(bar) = super::sessions::planner::play_bar(root, cx) {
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
        .blocked(root.app.encounters.fight_blocked(run.source, Some(&target)))
        .on_click(kit::clicked(cx, move |root| {
            root.app
                .plan_act(crate::sessions::page::PlanAct::Resume(target.clone()));
        }));
    Some(button)
}

fn not_played(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let fault = root.app.screen.screen().err().cloned();
    let waits = fault.is_some().then_some(ARRANGE_WAITS);
    let locked = root.app.sessions.gv_locked();
    let (last, waits_for, offer) = match super::sessions::planner::resume_offer(root, true, cx) {
        Some((words, blocked, [resume, end])) => (Some(words), blocked, vec![resume, end]),
        None => (None, None, Vec::new()),
    };
    let prepared = root.app.sessions.gv_opens_with();
    let prepared = prepared.filter(|_| last.is_none()).and_then(|id| {
        let note = root.app.sessions.gv_note_of(id)?;
        Some((id, note.label(), note.date.clone()))
    });
    let resume = match last {
        Some(_) => None,
        None => resume_button(root, prepared.is_none(), cx),
    };
    let first = resume.is_none() && prepared.is_none() && last.is_none();
    let title = match last {
        Some(_) => "The last session is still in play",
        None => "No session is being played",
    };
    let rule = match (last, &prepared, &resume) {
        (Some(last), ..) => last,
        (None, Some((_, name, date)), Some(_)) => format!(
            "“{name}” is dated {date}. A fight resumed here records events in this session."
        ),
        (None, Some((_, name, date)), None) => {
            format!("“{name}” is dated {date}. Play it now or start a new session.")
        }
        (None, None, Some(_)) => {
            format!("{NOT_PLAYED_RULE} A fight resumed here has no session for its events.")
        }
        (None, None, None) => NOT_PLAYED_RULE.to_owned(),
    };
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
        .track(&arrange::button_focus(root, cx))
        .name("Arrange the DM screen")
        .blocked(waits)
        .on_click(cx.listener(|root, _, window, cx| arrange::set(root, true, window, cx)));
    let steps = offer.into_iter().chain(play).chain(resume);
    let steps = steps.chain([new, grid, arrange]);
    let steps = kit::empty::steps(steps.collect::<Vec<_>>());
    let steps = kit::v_flex()
        .gap(S)
        .child(steps)
        .children(waits_for.or(waits).map(kit::secondary_text));
    let page = crate::Page::Screen;
    let empty = super::page_empty(page, icons::SCREEN, title, Some(&rule), steps);
    let fault = fault.map(|fault| fault_message(root, &fault));
    let fault = fault.map(|fault| div().pt(L).max_w(theme::READER_MEASURE).child(fault));
    let page = kit::v_flex().size_full().child(empty);
    page.children(fault).into_any_element()
}

const ARRANGE_WAITS: &str = "Fix DM screen.json to arrange tiles.";
pub(crate) const NOT_PLAYED_RULE: &str =
    "Choose Play on the Session page, start round 1, resume a fight or start recording.";

fn unreadable(
    root: &SplatRoot,
    fault: &screen::Unreadable,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let temporary = kit::Button::secondary("screen-temporary", "Use the built-in screen for now")
        .on_click(kit::clicked(cx, |root| root.app.screen.use_temporary()));
    let message = fault_message(root, fault).action(temporary);
    let header = kit::page_header(crate::Page::Screen.name(), None, Vec::new());
    let page = kit::v_flex().size_full().child(header);
    let message = div().max_w(theme::READER_MEASURE).child(message);
    page.child(message).into_any_element()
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
    let folder = folder.and_then(|at| Some((at, crate::gui::kit::file::file_url(at)?)));
    let Some((folder, url)) = folder else {
        return message;
    };
    let link = kit::Link::new("screen-open-folder", "Open the folder");
    let link = link.hint(folder.display().to_string());
    message.action(link.on_click(move |_, _, cx| cx.open_url(&url)))
}

fn page_scope() -> kit::PaneStop {
    kit::PaneStop::new("screen-page")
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

fn tracker_results(root: &SplatRoot, cx: &Context<SplatRoot>) -> Vec<AnyElement> {
    super::trackers::results(root, cx)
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
    let own = viewport::own_results(root.app.screen.acts.newest_first().count());
    // The measure is inside the border.
    let own = own + S;
    let measure = kit::on_prepaint(move |bounds, window, _| {
        others(bounds.size.height - own, window);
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
        .child(measure);
    Some(kit::target(footer, name).into_any_element())
}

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

fn grid(
    root: &mut SplatRoot,
    shown: ShownGrid,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, AnyElement) {
    let width = room_width(root, window, cx);
    let grid_width = width.max(px(screen::MIN_GRID_WIDTH));
    let arranging = root.pages.screen.arranging;
    if arranging {
        let room = viewport::Room::of(root, window, cx);
        let results = room.results(root.app.screen.acts.newest_first().count());
        let rows = shown.grid.end_row();
        root.pages
            .screen
            .grid(&shown.grid.id)
            .arrange(rows, results);
    }
    let row_height = fit_rows(root, &shown.grid, window, cx).px();
    let shown = std::rc::Rc::new(shown);
    let order = shown.tiles();
    if let Some((first, _)) = order.first() {
        let focus = root.pages.screen.tile(first, cx).focus.clone();
        kit::pane_step::home(focus, window, cx);
    }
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
        let kind = selected(root, key, tile).map(|tab| &tab.kind);
        let kind = kind.filter(|_| !arranging && !revealed);
        let least = viewport::least_part(kind, gauge.column);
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
        let shows = revealed.then(|| kit::reveal::reveal(kit::reveal::Align::Least));
        let place = boxed(rect).child(drawn).children(shows);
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
        placement::drop_area(root, &shown, content, height.max(row_height), cx)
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
