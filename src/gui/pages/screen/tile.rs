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
use super::tiles;
use crate::gui::theme::{self, Density, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{Rect, Tile, TileId};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, Styled, Window, div, prelude::*, px,
};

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
    /// The kind's content.
    Content(AnyElement),
    /// The kind's content, which fills the tile's body and scrolls inside itself (Lookup, with
    /// its own search, reader and footer): the tile's body does not scroll around it.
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
    pub id: TileId,
    /// The tile's box.
    pub width: Pixels,
    pub height: Pixels,
    /// The width the title line leaves for the kind's actions.
    pub actions: Pixels,
    /// Whether the tile holds the keyboard.
    pub focused: bool,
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
    tile: &Tile,
    rect: Rect,
    number: usize,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let state = root.pages.screen.tile(&tile.id, cx);
    let (focus, scroll) = (state.focus.clone(), state.scroll.clone());
    let focused = focus.contains_focused(window, cx);
    let title = tile.kind.title();
    let width = px(rect.width);
    let title_width = kit::measure::width(window, Type::Label, &title.to_uppercase());
    let room = Room {
        id: tile.id.clone(),
        width,
        height: px(rect.height),
        actions: (width - title_width - S).max(px(0.0)),
        focused,
    };
    let view = tiles::view(root, tile, &room, window, cx);
    let key = |part: &str| ElementId::Name(format!("screen-tile-{}-{part}", tile.id.0).into());
    let title_line = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(S)
        .h(Density::Read.row())
        .flex_none()
        .child(
            div()
                .id(key("title-words"))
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
    let fills = matches!(view.body, Body::Fills(_));
    let mut pane = kit::Pane::new(key("pane"))
        .flush()
        .scroll(&scroll)
        .header(header)
        .when(fills, kit::Pane::fixed)
        .child(body(view.body));
    for message in view.footer {
        pane = pane.footer(message);
    }
    let tile_box = div()
        .id(key("box"))
        .size_full()
        .track_focus(&focus)
        .aria_label(format!("{title}, tile {number}"))
        .role(gpui::Role::Group)
        .child(pane);
    kit::target(tile_box, format!("tile {title}")).into_any_element()
}

/// The body at its place: the kind's content, or its empty or missing state at the top.
fn body(body: Body) -> AnyElement {
    let c = colors();
    match body {
        Body::Content(content) | Body::Fills(content) => content,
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

use kit::WithTooltip as _;
