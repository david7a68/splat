//! The tile contract: one owner draws every tile, and each kind gives it only its [`View`].
//!
//! - **Title line.** One `Read` row: the title in `Label` at the tile's text edge (muted, or in
//!   the text colour while the tile holds the keyboard), cut with `…` and whole in hover and its
//!   accessible name; then the kind's actions at its end. Under it a hairline, or the accent rule
//!   while the tile holds the keyboard, in one slot, so nothing changes size.
//! - **Body and footer.** A `Pane`: the body scrolls inside the tile beside its lane, and the
//!   kind's results and notices are in the tile's own footer.
//! - **Nothing to show, or a wrong reference.** [`Body::Empty`] and [`Body::Missing`] stand at
//!   the empty state's place; every other tile works.
//! - **Rows.** A tile's list is made only by [`rows`]: its rows are built only while in view,
//!   and the chosen row is the row with the keyboard (Up and Down move the keyboard and bring
//!   the row into view; Enter and a press are the row's own), so no index can point at another
//!   row than the one that acts.
use super::tiles;
use crate::gui::theme::{self, Density, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{Rect, Tile, TileKey};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, Styled, Window, div, prelude::*, px,
};

/// The height of a tile's header: its title line, its rule and the gap under them. In Arrange
/// mode the cover that starts a move lies under it.
pub(super) fn header_height() -> Pixels {
    Density::Read.row() + theme::UNDERLINE_WIDTH + S
}

/// What a kind gives its tile.
pub(super) struct View {
    /// Its own actions at the title line's end: 24 px icon buttons or a short status.
    pub actions: Vec<AnyElement>,
    pub body: Body,
    /// Its results, reasons and notices (`kit::messages`): no tile shows another's.
    pub footer: Vec<AnyElement>,
}

impl View {
    pub fn body(body: Body) -> Self {
        Self {
            actions: Vec::new(),
            body,
            footer: Vec::new(),
        }
    }
}

/// A tile's body.
pub(super) enum Body {
    /// The kind's content, in the tile's scroll.
    Content(AnyElement),
    /// The kind's rows, which scroll by themselves: only [`rows`] makes it.
    Rows(Rows),
    /// The kind's content, which fills the tile's body and scrolls inside itself (Lookup, with
    /// its own search, reader and footer; the entry tile, with its tabs over its Reader): the
    /// tile's body does not scroll around it.
    Fills(AnyElement),
    /// Nothing to show now (`No fight open`), with at most one next step.
    Empty {
        words: SharedString,
        action: Option<AnyElement>,
    },
    /// What the tile refers to is not there (a note, a heading, an entry), or its kind needs a
    /// newer Splat: what is missing, by name. Only this tile stops.
    Missing(SharedString),
}

/// What a kind's view knows of its tile.
pub(super) struct Room {
    pub key: TileKey,
    /// The tile's box.
    pub width: Pixels,
    pub height: Pixels,
    /// The width the title line leaves for the kind's actions.
    pub actions: Pixels,
}

impl Room {
    /// The width the body gives its content: the tile less its scroll bar's lane.
    pub fn content_width(&self) -> Pixels {
        self.width - theme::SCROLL_BAR_WIDTH
    }
}

/// Draw `tile` in its box `rect`; it is tile `number` in reading order (Alt+number).
pub(super) fn render(
    root: &mut SplatRoot,
    key: &TileKey,
    tile: &Tile,
    rect: Rect,
    number: usize,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let state = root.pages.screen.tile(key, cx);
    let (focus, scroll) = (state.focus.clone(), state.body.clone());
    let focused = focus.contains_focused(window, cx);
    let title = tile.kind.title();
    let width = px(rect.width);
    let title_width = kit::measure::width(window, Type::Label, &title.to_uppercase());
    let room = Room {
        key: key.clone(),
        width,
        height: px(rect.height),
        actions: (width - title_width - S).max(px(0.0)),
    };
    let arranging = root.app.screen_mode.arranging();
    let mut view = tiles::view(root, tile, &room, window, cx);
    // In Arrange mode no tile acts: its own actions give way to Settings and Remove.
    if arranging {
        view.actions = super::arrange::tile_actions(key, tile, cx);
    }
    let name = format!("screen-tile-{}-{}", key.grid().0, key.tile().0);
    let part = |part: &str| ElementId::Name(format!("{name}-{part}").into());
    let title_line = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(S)
        .h(Density::Read.row())
        .flex_none()
        .child(
            div()
                .id(part("title-words"))
                .flex_1()
                .min_w_0()
                .child(kit::text::one_line(
                    Type::Label,
                    if focused { c.text } else { c.muted },
                    title.clone(),
                ))
                .with_tooltip(title.clone()),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .flex_none()
                .items_center()
                .gap(XS)
                .children(view.actions),
        );
    // The rule under the title line: a hairline, or the accent while the tile holds the
    // keyboard, in one slot of the accent's width.
    let rule = div()
        .h(theme::UNDERLINE_WIDTH)
        .w_full()
        .flex_none()
        .flex()
        .flex_col()
        .justify_end()
        .child(
            div()
                .w_full()
                .h(if focused {
                    theme::UNDERLINE_WIDTH
                } else {
                    theme::HAIRLINE_WIDTH
                })
                .bg(if focused { c.accent } else { c.hairline }),
        );
    let header = div()
        .flex()
        .flex_col()
        .child(title_line)
        .child(rule)
        .child(kit::gap(S));
    let mut pane = kit::Pane::new(part("pane")).flush().header(header);
    // In Arrange mode the content is drawn at the disabled opacity, and takes no press (the
    // move cover lies over it) and no key (its rows are inert).
    let dim = |element: AnyElement| {
        div()
            .size_full()
            .when(arranging, |content| {
                content.opacity(kit::button::DISABLED_OPACITY)
            })
            .child(element)
            .into_any_element()
    };
    pane = match view.body {
        // Rows scroll by themselves, building only those in view.
        Body::Rows(rows) => pane.fixed().child(dim(rows.0)),
        Body::Fills(content) => pane.fixed().child(dim(content)),
        other => pane.scroll(&scroll).child(dim(body(other))),
    };
    for message in view.footer {
        pane = pane.footer(message);
    }
    // The tile's own change and its Undo (`DmScreen::edit_tile`), in this tile's footer only.
    let own = crate::screen::Footer::Tile {
        grid: key.grid().clone(),
        tile: key.tile().clone(),
    };
    if let Some(lines) = super::footer(root, own, &format!("{name}-footer"), cx) {
        pane = pane.footer(lines);
    }
    let layer = if arranging {
        super::arrange::tile_layer(root, key, tile, cx)
    } else {
        Vec::new()
    };
    let tile_box = div()
        .id(part("box"))
        .relative()
        .size_full()
        .track_focus(&focus)
        .aria_label(format!("{title}, tile {number}"))
        .role(gpui::Role::Group)
        .child(pane)
        .children(layer);
    kit::target(tile_box, format!("tile {title}")).into_any_element()
}

/// The body at its place: the kind's content, or its empty or missing state at the top.
fn body(body: Body) -> AnyElement {
    let c = colors();
    match body {
        Body::Content(content) | Body::Fills(content) => content,
        Body::Rows(rows) => rows.0,
        Body::Empty { words, action } => div()
            .flex()
            .flex_col()
            .items_start()
            .gap(S)
            .child(kit::text(Type::Body, c.muted, words))
            .children(action)
            .into_any_element(),
        Body::Missing(words) => missing(words),
    }
}

/// What is missing, by name, at the empty state's place: the wrong-reference look, also for a
/// part of a tile (an entry tile's tab whose entry no package gives).
pub(super) fn missing(words: impl Into<SharedString>) -> AnyElement {
    let c = colors();
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap(XS)
        .child(kit::icon(icons::WARN, Type::Body, c.result.warning))
        .child(
            div()
                .min_w_0()
                .child(kit::text(Type::Body, c.text, words.into())),
        )
        .into_any_element()
}

/// A tile's rows, made only by [`rows`].
pub(super) struct Rows(AnyElement);

/// One row as a kind gives it: its accessible name, its hover, its content and its act. The
/// contract makes the row around it (`rows`): its focus, its chosen look, its press and Enter.
pub(super) struct RowContent {
    pub name: String,
    pub hover: Option<String>,
    pub content: AnyElement,
    pub act: RowAct,
}

/// What a row's press and Enter do.
pub(super) type RowAct = std::rc::Rc<dyn Fn(&mut SplatRoot, &mut Context<SplatRoot>)>;

/// The tile's `count` rows of one `height`, each made from what `row` gives only while it is in
/// view. The chosen row is the row with the keyboard ([`step_rows`]); each row is a Tab stop
/// whose press and Enter run its act. In Arrange mode the rows take no press and no keyboard.
/// The rows' focus handles stay in the tile's state from frame to frame.
pub(super) fn rows(
    root: &mut SplatRoot,
    key: &TileKey,
    count: usize,
    height: Pixels,
    row: impl Fn(&mut SplatRoot, usize, &mut Window, &mut Context<SplatRoot>) -> RowContent + 'static,
    cx: &mut Context<SplatRoot>,
) -> Body {
    let state = root.pages.screen.tile(key, cx);
    while state.row_focus.len() < count {
        state.row_focus.push(cx.focus_handle().tab_stop(true));
    }
    state.row_focus.truncate(count);
    let scroll = state.rows.clone();
    let name = format!("{}-{}", key.grid().0, key.tile().0);
    let key = key.clone();
    Body::Rows(Rows(
        kit::uniform_column(
            ElementId::Name(format!("screen-rows-{name}").into()),
            &scroll,
            count,
            cx.processor(move |root, range: std::ops::Range<usize>, window, cx| {
                let inert = !root.app.screen_mode.tiles_act();
                range
                    .filter_map(|at| {
                        let focus = root.pages.screen.tile_if(&key)?.row_focus.get(at)?.clone();
                        let given = row(root, at, window, cx);
                        let act = given.act.clone();
                        let content = div()
                            .id(ElementId::Name(format!("screen-row-{name}-{at}").into()))
                            .size_full()
                            .flex()
                            .items_center()
                            .child(given.content)
                            .when_some(given.hover, |content, hover| {
                                content.tooltip(kit::tooltip::tip(hover.into()))
                            });
                        Some(
                            kit::Row::new(
                                ElementId::Name(format!("screen-row-press-{name}-{at}").into()),
                                given.name,
                            )
                            .focus_handle(&focus)
                            .inert(inert)
                            .selected(!inert && focus.is_focused(window))
                            .height(height)
                            .on_click(cx.listener(move |root, _, _, cx| act(root, cx)))
                            .child(content)
                            .into_any_element(),
                        )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .into_any_element(),
    ))
}

/// Up (`step` -1) or Down (1) in tile `key`'s rows: the keyboard goes to the row before or
/// after the one that has it (from the tile itself, the first or the last), and that row comes
/// into view. False when the tile has no rows.
pub(super) fn step_rows(
    root: &mut SplatRoot,
    key: &TileKey,
    step: isize,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let state = root.pages.screen.tile(key, cx);
    let count = state.row_focus.len();
    if count == 0 {
        return false;
    }
    let held = state
        .row_focus
        .iter()
        .position(|focus| focus.is_focused(window));
    let next = match held {
        Some(at) => (at as isize + step).clamp(0, count as isize - 1) as usize,
        None if step > 0 => 0,
        None => count - 1,
    };
    state
        .rows
        .scroll_to_item(next, gpui::ScrollStrategy::Nearest);
    let focus = state.row_focus[next].clone();
    window.focus(&focus, cx);
    true
}

use kit::WithTooltip as _;
