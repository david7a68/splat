//! The DM screen (`docs/design-system.md`, The DM screen): tiles on a grid of 12 columns, the
//! band at the page's bottom edge, and the keys that move between tiles and grids. The data is
//! `crate::screen`; this area draws it and keeps the window's own state (focus, scroll places,
//! the dot under the pointer).
//!
//! - `tile`: the one tile contract every kind plugs into (title line, focus look, a `Pane` body
//!   with its own footer, the wrong-reference state).
//! - `tiles`: one module for each kind.
//! - `band`: the grid's name, its dots and their preview.
//! - `keys`: F6, Shift+F6, Alt+1 to Alt+9, Ctrl+PageUp and Ctrl+PageDown, Ctrl+1 to Ctrl+9.
use crate::gui::theme::{self, L, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{self, ShownGrid, TileKey, View};
use gpui::{
    AnyElement, Context, FocusHandle, InteractiveElement, IntoElement, ParentElement, Pixels,
    ScrollHandle, Styled, UniformListScrollHandle, Window, div, px,
};
use std::collections::HashMap;
use std::path::PathBuf;

mod arrange;
mod band;
mod keys;
pub(crate) use keys::{key_down, notes_key, save_key};
pub(crate) use tiles::session_editor;
mod settings;
mod tile;
mod tiles;
pub(crate) use tiles::lookup::take_keyboard as lookup_take_keyboard;

#[cfg(test)]
mod tests;

/// A tile's own window state: its keyboard focus, its body's scroll place, its rows' scroll and
/// their keyboard focus (the chosen row is the row with the keyboard; `tile::rows`), the widths
/// of its footer's Undos, and what its kind keeps from frame to frame. A change of grid keeps it.
pub(crate) struct TileState {
    pub(crate) focus: FocusHandle,
    pub(crate) body: ScrollHandle,
    pub(crate) rows: UniformListScrollHandle,
    pub(crate) row_focus: tile::RowFocus,
    /// The widths its footer's Undo labels read (`kit::messages::UndoWidths`).
    pub(crate) undo_widths: crate::gui::kit::messages::UndoWidths,
    pub(crate) kind: tiles::Kept,
}

/// The window's state of one campaign's DM screen as it was read: each tile's state, by its
/// key. A campaign switch makes another (the old one is dropped with its tiles), and a new read
/// retires the state of each tile it no longer holds.
pub(crate) struct Loaded {
    file: PathBuf,
    /// The revision of the read it was matched to.
    seen: Option<crate::design::memo::Revision>,
    tiles: HashMap<TileKey, TileState>,
}

/// This area's GPUI-only state, kept in `root.pages.screen`. The page has no keyboard of its
/// own: the root takes its keys wherever the keyboard is (`keys::key_down`).
#[derive(Default)]
pub struct State {
    pub(crate) loaded: Option<Loaded>,
    /// The grid's scroll.
    pub(crate) grid_scroll: ScrollHandle,
    /// Each grid dot's keyboard focus, in the grids' order.
    pub(crate) dots: Vec<FocusHandle>,
    /// The dot under the pointer: its grid's preview shows.
    pub(crate) hovered_dot: Option<usize>,
    /// The page's mode in this window, with what only Arrange holds (a drag, the form open).
    /// It is read through `PageMode::at` ([`ground`]).
    pub(crate) mode: screen::PageMode<Form>,
    /// Arrange mode's own GPUI state (the grid's geometry, the cells in use).
    pub(crate) arrange: arrange::State,
    /// The note a section settings form's path names, with its headings (view state).
    pub(crate) offered: tiles::Offered,
    /// The kept results of the rows contract's test kind (`tiles::test_rows`).
    #[cfg(test)]
    pub(crate) test_rows: tiles::test_rows::Kept,
}

/// The one small form Arrange mode can hold open (`screen::Mode::open`): it goes, with its
/// words and no write, when Arrange ends.
pub(crate) enum Form {
    /// A tile's settings.
    Settings(settings::Open),
    /// `Rename` of a grid.
    Rename(arrange::RenameOpen),
}

impl screen::ArrangeForm for Form {
    fn grid(&self) -> Option<&screen::GridId> {
        match self {
            Self::Settings(open) => open.draft.target().map(TileKey::grid),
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
    /// read retires each tile it no longer holds, and the others keep theirs. Constant time
    /// while nothing was read again. True when what was read changed since the last frame.
    pub(crate) fn follow(&mut self, screen: &screen::DmScreen) -> bool {
        let Some(file) = screen.path() else {
            self.loaded = None;
            return false;
        };
        let revision = screen.revision();
        match &mut self.loaded {
            Some(loaded) if loaded.file == file => {
                if loaded.seen == Some(revision) {
                    return false;
                }
                loaded.seen = Some(revision);
                loaded.tiles.retain(|key, _| screen.holds(key));
            }
            _ => {
                self.loaded = Some(Loaded {
                    file,
                    seen: Some(revision),
                    tiles: HashMap::new(),
                });
            }
        }
        true
    }

    /// The state of the tile `key` names, made the first time it shows.
    pub(crate) fn tile(&mut self, key: &TileKey, cx: &mut gpui::App) -> &mut TileState {
        if self
            .loaded
            .as_ref()
            .is_none_or(|loaded| loaded.file != key.file())
        {
            self.loaded = Some(Loaded {
                file: key.file().to_path_buf(),
                seen: None,
                tiles: HashMap::new(),
            });
        }
        let loaded = self.loaded.as_mut().expect("made above");
        loaded
            .tiles
            .entry(key.clone())
            .or_insert_with(|| TileState {
                focus: cx.focus_handle(),
                body: ScrollHandle::new(),
                rows: UniformListScrollHandle::new(),
                row_focus: tile::RowFocus::default(),
                undo_widths: crate::gui::kit::messages::UndoWidths::default(),
                kind: tiles::Kept::default(),
            })
    }

    /// The tiles left the screen: each tile's view state that lives only while it shows.
    fn tiles_hidden(&mut self) {
        for tile in self
            .loaded
            .iter_mut()
            .flat_map(|loaded| loaded.tiles.values_mut())
        {
            tile.kind.hidden();
        }
    }

    /// The state of the tile `key` names, when it has shown.
    pub(crate) fn tile_if(&self, key: &TileKey) -> Option<&TileState> {
        self.loaded.as_ref()?.tiles.get(key)
    }
}

/// Once, when the root is built.
pub(crate) fn init(_root: &mut SplatRoot, _window: &mut Window, _cx: &mut Context<SplatRoot>) {}

/// Once per frame, before anything draws: the window's state follows what was read, and a drag
/// whose tile changed or went drops (`Move::Read`).
pub(crate) fn poll(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    if root.pages.screen.follow(&root.app.screen) {
        let ground = ground(root, window, cx);
        let _ = root
            .pages
            .screen
            .mode
            .at(&ground, &root.app.screen)
            .go(screen::Move::Read, &root.app.screen);
    }
}

/// What the page shows now: the one decision that drawing and the keys both take.
pub(crate) fn view(root: &mut SplatRoot) -> Option<View> {
    let played = root.app.sessions.played_session() != crate::sessions::page::Played::No;
    root.app.screen.view(
        root.app.campaigns.active_id(),
        played,
        &root.app.screen_kept,
    )
}

/// What the page stands on now (`screen::Ground`): the grid it shows and whether its room
/// stacks it, a file that cannot be read, or no grid. A handler passes it to `PageMode::at`
/// before it reads the mode for an act, so the mode is the page's as it is at the event.
pub(crate) fn ground(root: &mut SplatRoot, window: &Window, cx: &gpui::App) -> screen::Ground {
    let view = view(root);
    ground_of(root, view.as_ref(), window, cx)
}

/// The ground of `view`: its room's width is worked out now ([`room_width`]), from the panels'
/// state at this event, by the one function the draw lays the grid out by.
pub(super) fn ground_of(
    root: &SplatRoot,
    view: Option<&View>,
    window: &Window,
    cx: &gpui::App,
) -> screen::Ground {
    match view {
        Some(View::Grid(shown)) => screen::Ground::Grid {
            grid: shown.grid.id.clone(),
            stacked: stacked(room_width(root, window, cx)),
        },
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
        tiles_hidden(root);
    }
}

/// The DM screen's tiles leave the screen: another grid shows (`show_grid`), Arrange begins
/// (`arrange::go`), or another page shows (`SplatRoot::frame_logic`). The one event for every
/// state a tile holds that lives only while the tile shows, at the event that hides it, so no
/// later key of the same batch reaches it and none shows again when the tile does: each kind's
/// own (`tiles::Kept::hidden`, the entry tile's `+` search), the `/` menu opened in a section
/// tile (its owner, the Sessions note's menu), and an amount field opened in a tile and why a
/// tile's act recorded nothing (their owner, `Trackers::tiles_hidden`). A section tile's editor,
/// caret and scroll place stay: they are the grid's.
pub(crate) fn tiles_hidden(root: &mut SplatRoot) {
    root.pages.screen.tiles_hidden();
    crate::gui::pages::sessions::tiles_hidden(root);
    root.app.trackers.tiles_hidden();
}

/// The width the grid lays out in: the page less the scroll bar's lane, and the grid's gap
/// before the lane, so the last column is as clear of the lane as of another column. Worked out
/// at each call from the window and the panels as they are (`SplatRoot::page_width`): the draw
/// and every event read one width, and no event reads the last frame's.
fn room_width(root: &SplatRoot, window: &Window, cx: &gpui::App) -> Pixels {
    root.page_width(window, cx) - theme::SCROLL_BAR_WIDTH - L
}

/// The grid's measures now: the room's width and the row height as they are at this call, by
/// the function the grid's layout uses ([`gauge_of`]). A drag's every event takes them here.
pub(super) fn gauge(root: &SplatRoot, window: &Window, cx: &gpui::App) -> screen::Gauge {
    let row_height = screen::settings(&root.app.screen_kept).row_height.px();
    gauge_of(room_width(root, window, cx), row_height)
}

/// The measures of a grid laid out `width` wide with rows `row_height` high.
fn gauge_of(width: Pixels, row_height: f32) -> screen::Gauge {
    let gap = f32::from(L);
    screen::Gauge {
        column: screen::column_width(f32::from(width), gap),
        row_height,
        gap,
    }
}

/// Whether the grid shows as one column in a room `width` wide.
pub(crate) fn stacked(width: Pixels) -> bool {
    f32::from(width) < screen::STACK_BELOW
}

/// The Undo a footer line's press names (the page's footer or a tile's): the bytes go back,
/// and the screen shows again what the act's Undo names (a closed tab comes back shown).
pub(super) fn undo(root: &mut SplatRoot, ticket: crate::design::results::Ticket) {
    match root.app.screen.undo(ticket) {
        screen::Undone::PutBack(screen::Shows::Tab { tile, pin }) => {
            tiles::show_tab(root, &tile, pin);
        }
        screen::Undone::PutBack(screen::Shows::Nothing)
        | screen::Undone::NothingPutBack
        | screen::Undone::NotSaved
        | screen::Undone::NotRead
        | screen::Undone::Gone => {}
    }
}

/// Escape for a tile on the grid drawn that holds the keyboard (an entry tile's open `+` search
/// closes), before the shell's Escape closes another panel. True when a tile took it.
pub(crate) fn take_escape(root: &mut SplatRoot, window: &mut Window, cx: &mut gpui::App) -> bool {
    // A tile's own view, and so its search, is drawn only in Play.
    if root.app.page != crate::Page::Screen || mode(root, window, cx).arranging() {
        return false;
    }
    let Some(View::Grid(shown)) = view(root) else {
        return false;
    };
    shown
        .tiles()
        .into_iter()
        .any(|(key, tile)| tiles::take_escape(root, &key, tile, window, cx))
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
    if root.app.page != crate::Page::Screen
        || !matches!(view(root), Some(View::Grid(shown)) if shown.grid.has_lookup())
    {
        return Host::Free;
    }
    if mode(root, window, cx).arranging() {
        Host::Arranged
    } else {
        Host::Tile
    }
}

/// The page.
pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let view = view(root);
    // The mode first takes the page's ground: with no grid to arrange (no session played) or a
    // stacked grid, Arrange ends; while the file cannot be read it waits with its form; a drag
    // on another grid drops.
    let ground = ground_of(root, view.as_ref(), window, cx);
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
    let (body, band, tiles) = match view {
        None => (div().into_any_element(), None, Footed::default()),
        Some(View::NotPlayed) => (not_played(cx), None, Footed::default()),
        Some(View::Fault(unreadable)) => {
            (self::unreadable(root, &unreadable), None, Footed::default())
        }
        Some(View::Grid(shown)) => {
            let (area, band, tiles) = grid(root, shown, window, cx);
            (area, Some(band), tiles)
        }
    };
    // The page's result area is the shell's, drawn in every view: the answer to an act never
    // goes unseen because the view changed under it (a file that became unreadable). A tile drawn
    // this frame split its own lines (`tile::FooterShape::split`) and gave the rest here; a
    // line of a tile not drawn now shows here too.
    let results = footer(root, tiles, cx);
    let dialog = settings::dialog(root, window, cx).or_else(|| arrange::rename_dialog(root, cx));
    div()
        .id("screen-page")
        .key_context("DmScreen")
        .flex()
        .flex_col()
        .size_full()
        .child(div().flex_1().min_h_0().child(body))
        .children(results)
        .children(band)
        .children(dialog)
        .into_any_element()
}

/// No session is being played: the page's empty state, with `Go to Sessions`.
fn not_played(cx: &mut Context<SplatRoot>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .size_full()
        .child(kit::page_header(
            crate::Page::Screen.name(),
            None,
            Vec::new(),
        ))
        .child(kit::empty_state(
            icons::SCREEN,
            "No session is being played",
            "It holds the party, the fight and your notes while you play.",
            Some(
                kit::Button::primary("screen-go-sessions", "Go to Sessions").on_click(
                    cx.listener(|root, _, _, cx| root.show_page(crate::Page::Sessions, cx)),
                ),
            ),
        ))
        .into_any_element()
}

/// `DM screen.json` cannot be read: in the empty state's place, what is wrong and where in plain
/// words, the parser's words in muted `Small` (`outcome::fault_words`), the next step, and
/// `Open the folder`. The rest of the campaign works.
fn unreadable(root: &SplatRoot, unreadable: &screen::Unreadable) -> AnyElement {
    let c = colors();
    let (first, next) = match unreadable.line {
        Some(line) => (
            format!("Splat cannot read line {line} of {}.", screen::FILE),
            "Fix the line in an editor. Splat reads the file again when it changes.",
        ),
        None => (
            format!("Splat cannot read {}.", screen::FILE),
            "Splat reads the file again when it changes.",
        ),
    };
    let mut message = kit::Message::new(kit::Tone::Error, first)
        .detail(kit::text(Type::Small, c.muted, unreadable.words()))
        .detail(kit::text(Type::Body, c.text, next));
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
    div()
        .flex()
        .flex_col()
        .size_full()
        .child(kit::page_header(
            crate::Page::Screen.name(),
            None,
            Vec::new(),
        ))
        .child(div().max_w(theme::READER_MEASURE).child(message))
        .into_any_element()
}

/// The tiles drawn this frame, and the footer lines their rooms gave to the page's footer, in
/// the tiles' order, each with its tile's press handler (`tile::Drawn`).
#[derive(Default)]
struct Footed {
    drawn: Vec<TileKey>,
    to_page: Vec<tile::PageLine>,
}

/// The page's footer of the DM screen: the last write's result with its Undo, and a write that
/// did not land, when no tile drawn this frame owns them (a tile owns its own lines and split
/// them, `tile::FooterShape::split`); then the lines the drawn tiles gave the page. `None` while
/// it holds nothing.
fn footer(root: &SplatRoot, tiles: Footed, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    use crate::design::outcome::{Messages, PaneFrame};
    let frame = PaneFrame::new();
    let mut messages = Messages::new();
    root.app.screen.footer(
        &frame,
        &mut messages,
        &screen::Footer::Page,
        |grid, tile| {
            tiles
                .drawn
                .iter()
                .any(|key| key.grid() == grid && key.tile() == tile)
        },
        screen::FooterAct::Undo,
    );
    let lines = messages.into_plain();
    if lines.is_empty() && tiles.to_page.is_empty() {
        return None;
    }
    // Each line once, the first tile's (`tile::PageLine`).
    let mut shown = std::collections::HashSet::new();
    let to_page = tiles
        .to_page
        .into_iter()
        .filter(|line| shown.insert(line.key.clone()))
        .map(|line| line.element);
    let lines = kit::messages::lines(
        "screen-footer".to_owned(),
        lines,
        cx.listener(
            |root, pressed: &kit::messages::Pressed<screen::FooterAct>, _, cx| {
                if let Some(press) = pressed.take()
                    && let Some(ticket) = press.ticket
                {
                    match press.id {
                        screen::FooterAct::Undo => undo(root, ticket),
                    }
                    cx.notify();
                }
            },
        ),
    );
    Some(
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(S)
            .py(S)
            .border_t(theme::HAIRLINE_WIDTH)
            .border_color(colors().hairline)
            .children(lines)
            .children(to_page)
            .into_any_element(),
    )
}

/// The grid shown (its scrolling area) and the band under it, apart: the page's result area
/// goes between them (`render`); and the tiles drawn, with their lines for the page's footer.
fn grid(
    root: &mut SplatRoot,
    shown: ShownGrid,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, AnyElement, Footed) {
    let width = room_width(root, window, cx);
    let stacked = stacked(width);
    // `render` brought the mode up to date with this grid and room.
    let arranging = root.pages.screen.mode.last().arranging();
    let row_height = screen::settings(&root.app.screen_kept).row_height.px();
    let gap = f32::from(L);
    let order = shown.tiles();
    let (laid, height) = screen::lay(
        order
            .iter()
            .map(|(key, tile)| ((key, *tile), tile.place))
            .collect(),
        f32::from(width),
        row_height,
        gap,
        stacked,
    );
    let geometry = arrange::Geometry::new(gauge_of(width, row_height));
    // A tile just added comes whole into view.
    if let Some(added) = root.pages.screen.arrange.reveal.take()
        && let Some((_, rect)) = laid.iter().find(|((_, tile), _)| tile.id == added)
    {
        let handle = &root.pages.screen.grid_scroll;
        let view = f32::from(handle.bounds().size.height);
        let top = -f32::from(handle.offset().y);
        if rect.y < top || rect.y + rect.height > top + view {
            handle.set_offset(gpui::point(px(0.0), px(-rect.y)));
        }
    }
    let mut tiles = Vec::with_capacity(laid.len());
    let mut footed = Footed::default();
    for (number, ((key, tile), rect)) in laid.into_iter().enumerate() {
        let drawn = tile::render(root, key, tile, rect, number + 1, window, cx);
        footed.drawn.push(key.clone());
        footed.to_page.extend(drawn.to_page);
        tiles.push(
            div()
                .absolute()
                .left(px(rect.x))
                .top(px(rect.y))
                .w(px(rect.width))
                .h(px(rect.height))
                .child(drawn.element)
                .into_any_element(),
        );
    }
    let content: AnyElement = if arranging {
        // The rows shown: those in use and two more, or those that fill the room (as the last
        // frame measured it), whichever is more.
        let occupied = arrange::occupied(root, &shown);
        let room = f32::from(root.pages.screen.grid_scroll.bounds().size.height);
        let fill = ((room + gap) / (row_height + gap)).floor().max(0.0) as u32;
        let rows = (occupied.end() + 2).max(fill);
        // At least the room's height (less the `XS` the scroll reaches above the grid), so the
        // dots of the last row that fills it are drawn.
        let height = (rows as f32 * (row_height + gap) - gap).max(room - f32::from(XS));
        let outline = arrange::outline(root, &shown, geometry);
        let follow = arrange::follow_drag(root, cx);
        div()
            .relative()
            .w_full()
            .h(px(height.max(row_height)))
            .child(arrange::measure_grid(geometry, root))
            .child(arrange::free_cells(geometry, occupied))
            .children(tiles)
            .children(outline)
            .children(follow)
            .into_any_element()
    } else if tiles.is_empty() {
        // The next step: `Arrange`, or why it is blocked while the grid is stacked.
        let next = if stacked {
            kit::text(Type::Small, colors().muted, arrange::STACKED).into_any_element()
        } else {
            kit::Button::secondary("screen-empty-arrange", "Arrange")
                .name("Arrange this grid")
                .on_click(cx.listener(|root, _, window, cx| {
                    arrange::go(root, screen::Move::Arrange { stacked: false }, window, cx);
                }))
                .into_any_element()
        };
        div()
            .pt(S)
            .flex()
            .flex_col()
            .items_start()
            .gap(S)
            .child(kit::text(
                Type::Body,
                colors().muted,
                "This grid has no tiles.",
            ))
            .child(next)
            .into_any_element()
    } else {
        div()
            .relative()
            .w_full()
            .h(px(height))
            .children(tiles)
            .into_any_element()
    };
    let handle = root.pages.screen.grid_scroll.clone();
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
                    .child(kit::scroll::scroll_column_with(
                        "screen-grid",
                        &handle,
                        div().pl(XS).pt(XS).child(content),
                    )),
            ),
        ),
        "screen-grid",
    )
    .into_any_element();
    (
        area,
        band::render(root, &shown, width, stacked, window, cx),
        footed,
    )
}
