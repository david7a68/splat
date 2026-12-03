//! The tile contract: one owner draws every tile, and each kind gives it only its [`View`].
//!
//! - **Title line.** One `Read` row: the title in `Label` at the tile's text edge (muted, or in
//!   the text colour while the tile holds the keyboard), cut with `…` and whole in hover and its
//!   accessible name; then the kind's actions at its end. Under it a hairline, or the accent rule
//!   while the tile holds the keyboard, in one slot, so nothing changes size.
//! - **Body and footer.** A `Pane`: the body scrolls inside the tile beside its lane. Its
//!   footer holds only lines that its data's owner issued (`TileMessages`): a kept result of the
//!   owner's store, or the owner's typed answer. A kind keeps no act state and builds no message.
//! - **View state.** A kind keeps only view state in its tile's state (`tiles::Kept`): what lives
//!   while the tile lives (a scroll place, a caret), caches keyed by revisions, and values that
//!   name something in the tile's data, which are [`Stamped`] with what they were made from and
//!   read as empty once that changed. A source check holds the kinds to it.
//! - **Nothing to show, or a wrong reference.** [`Body::Empty`] and [`Body::Missing`] stand at
//!   the empty state's place; every other tile works.
//! - **Rows.** A tile's list is made only by [`rows`]: its rows are built only while in view,
//!   and the chosen row is the row with the keyboard (Up and Down move the keyboard and bring
//!   the row into view; Enter and a press are the row's own), so no index can point at another
//!   row than the one that acts. A row a kind builds by hand is a review fault.
//! - **Arrange.** The contract draws the tile: its title line with `Settings` and `Remove`, and a
//!   stand-in of one line from the kind's data (`Kind::summary`). The kind's view is not built,
//!   so nothing of it can act while the tile can move.
use super::tiles;
use crate::gui::theme::{self, Density, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{Rect, Tile, TileKey};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, Styled, Window, div, prelude::*, px,
};

/// What a kind gives its tile.
pub(super) struct View {
    /// Its own actions at the title line's end: 24 px icon buttons or a short status.
    pub actions: Vec<AnyElement>,
    pub body: Body,
}

impl View {
    pub fn body(body: Body) -> Self {
        Self {
            actions: Vec::new(),
            body,
        }
    }
}

/// The press of a tile footer's line: the DM screen file's own Undo (a tile's own act), or
/// the Undo or a choice of a line the kind's data owner issued.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(
    dead_code,
    reason = "the first kind whose owner keeps results presses Undo and choices"
)]
pub(crate) enum TileAct {
    Screen,
    Undo,
    Choice(usize),
}

/// What a tile's footer takes from its kind: only lines its data's owner issued. A kept result
/// comes from the owner's `Results` store (`Shown::outcome`, which alone makes a `KeptLine`), so
/// its presses come back by ticket to that store; an answer is the owner's typed fault. A kind
/// cannot put words of its own here.
pub(super) struct TileMessages<'f> {
    messages: crate::design::outcome::Messages<'f, TileAct>,
}

impl<'f> TileMessages<'f> {
    /// A kept result its owner's store issued.
    pub fn kept(&mut self, line: crate::design::outcome::KeptLine<'f, TileAct>) {
        self.messages.kept(line);
    }

    /// A typed answer of its owner (a fault the owner keeps).
    pub fn answer(&mut self, answer: crate::design::outcome::FaultMessage<TileAct>) {
        self.messages.outcome(answer);
    }
}

/// A view value that names something in its tile's data (the shown tab's pin, the chosen item,
/// the words of a search over pins): kept with what it was made from, and read only while that
/// is still so. A kind keeps such a value only this way.
#[allow(dead_code, reason = "the shown tab of the entry tile is the first")]
pub(crate) struct Stamped<S: PartialEq, T> {
    stamp: S,
    value: T,
}

#[allow(dead_code, reason = "the shown tab of the entry tile is the first")]
impl<S: PartialEq, T> Stamped<S, T> {
    pub fn new(stamp: S, value: T) -> Self {
        Self { stamp, value }
    }

    /// The value, while `now` is what it was made from.
    pub fn get(&self, now: &S) -> Option<&T> {
        (self.stamp == *now).then_some(&self.value)
    }

    /// The value to change, while `now` is what it was made from.
    pub fn get_mut(&mut self, now: &S) -> Option<&mut T> {
        (self.stamp == *now).then_some(&mut self.value)
    }
}

/// A tile's body.
pub(super) enum Body {
    /// The kind's content, in the tile's scroll.
    Content(AnyElement),
    /// The kind's rows, which scroll by themselves: only [`rows`] makes it.
    Rows(Rows),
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
    // In Arrange the kind's view is not built: the contract draws a stand-in, so nothing of the
    // kind can take a press, a key or the keyboard.
    let arranging = root.pages.screen.mode.last().arranging();
    let (actions, arranged) = if arranging {
        (
            super::arrange::tile_actions(key, tile, cx),
            Some(super::arrange::stand_in(root, key, tile, cx)),
        )
    } else {
        (Vec::new(), None)
    };
    let view = match arranged {
        Some(stand_in) => View {
            actions,
            body: Body::Content(stand_in),
        },
        None => tiles::view(root, tile, &room, window, cx),
    };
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
    pane = match view.body {
        // Rows scroll by themselves, building only those in view.
        Body::Rows(rows) => pane.fixed().child(rows.0),
        // The stand-in does not scroll: the body's scroll place is the kind's view's, and it
        // stays where Play left it.
        other if arranging => pane.fixed().child(body(other)),
        other => pane.scroll(&scroll).child(body(other)),
    };
    // A tile's footer shows while its content does (in Play); in Arrange its lines show in the
    // page's footer (`DmScreen::footer`).
    if !arranging && let Some(lines) = footer(root, key, tile, &format!("{name}-footer"), cx) {
        pane = pane.footer(lines);
    }
    let layer = if arranging {
        super::arrange::tile_layer(root, key, tile, (room.width, room.height), cx)
    } else {
        Vec::new()
    };
    // The tile a drag moves or resizes is faded until the drag ends; its outline holds its title.
    let dragged = root
        .pages
        .screen
        .mode
        .last()
        .drag()
        .is_some_and(|drag| drag.key() == key);
    let tile_box = div()
        .id(part("box"))
        .relative()
        .size_full()
        .track_focus(&focus)
        .aria_label(format!("{title}, tile {number}"))
        .role(gpui::Role::Group)
        // In Arrange the frame lies `XS` outside the tile (`arrange::tile_layer`), so its title
        // keeps its place in both modes.
        .when(dragged, |tile| tile.opacity(kit::button::DISABLED_OPACITY))
        .child(pane)
        .children(layer);
    // Named by its title, and by its id (`id:screen-tile-<grid>-<tile>-box`): two tiles of one
    // kind share a title.
    let tile_box = kit::target(tile_box, format!("tile {title}"));
    kit::target(tile_box, kit::button::element_name(&part("box"))).into_any_element()
}

/// The body at its place: the kind's content, or its empty or missing state at the top.
fn body(body: Body) -> AnyElement {
    let c = colors();
    match body {
        Body::Content(content) => content,
        Body::Rows(rows) => rows.0,
        Body::Empty { words, action } => div()
            .flex()
            .flex_col()
            .items_start()
            .gap(S)
            .child(kit::text(Type::Body, c.muted, words))
            .children(action)
            .into_any_element(),
        Body::Missing(words) => div()
            .flex()
            .flex_row()
            .items_start()
            .gap(XS)
            .child(kit::icon(icons::WARN, Type::Body, c.result.warning))
            .child(div().min_w_0().child(kit::text(Type::Body, c.text, words)))
            .into_any_element(),
    }
}

/// A tile's rows, made only by [`rows`].
pub(super) struct Rows(AnyElement);

/// One row as a kind gives it: its accessible name, its hover, its content and its act, and at
/// most one second act ([`Aside`]). The contract makes the row around it (`rows`): its focus, its
/// chosen look, its press and Enter, and the second act's control and key.
pub(super) struct RowContent {
    pub name: String,
    pub hover: Option<String>,
    pub content: AnyElement,
    pub act: RowAct,
    pub aside: Option<Aside>,
}

/// A row's second act (a Due notice's `Dismiss`): a quiet button at the row's end, which Tab
/// reaches after the row and whose press is its own (never the row's act), and a plain key that
/// runs it while the row or that button has the keyboard.
pub(super) struct Aside {
    pub label: &'static str,
    /// Its accessible name: the label with what it acts on (`Dismiss: Bell`).
    pub name: String,
    /// Its key, as GPUI names it (`delete`).
    pub key: &'static str,
    pub act: RowAct,
}

/// What a row's press and Enter do.
pub(super) type RowAct = std::rc::Rc<dyn Fn(&mut SplatRoot, &mut Context<SplatRoot>)>;

/// The tile's `count` rows of one `height`, each made from what `row` gives only while it is in
/// view. The chosen row is the row with the keyboard ([`step_rows`]); each row is a Tab stop
/// whose press and Enter run its act. The rows' focus handles stay in the tile's state from frame
/// to frame. This is the only row helper of a tile: a row a kind builds by hand (its own focus,
/// its own chosen look, its own press) is a review fault.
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
                range
                    .filter_map(|at| {
                        let focus = root.pages.screen.tile_if(&key)?.row_focus.get(at)?.clone();
                        let given = row(root, at, window, cx);
                        let act = given.act.clone();
                        let content = div()
                            .id(ElementId::Name(format!("screen-row-{name}-{at}").into()))
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .items_center()
                            .child(given.content)
                            .when_some(given.hover, |content, hover| {
                                content.tooltip(kit::tooltip::tip(hover.into()))
                            });
                        let row = kit::Row::new(
                            ElementId::Name(format!("screen-row-press-{name}-{at}").into()),
                            given.name,
                        )
                        .focus_handle(&focus)
                        .selected(focus.is_focused(window))
                        .height(height)
                        .on_click(cx.listener(move |root, _, _, cx| act(root, cx)))
                        .child(content);
                        let Some(aside) = given.aside else {
                            return Some(row.into_any_element());
                        };
                        let (pressed, keyed, key) = (aside.act.clone(), aside.act, aside.key);
                        // Its press is its own: it goes no further, to the row's act.
                        let button = kit::Button::quiet(
                            ElementId::Name(format!("screen-row-aside-{name}-{at}").into()),
                            aside.label,
                        )
                        .name(aside.name)
                        .density(theme::Density::Read)
                        .on_click(cx.listener(move |root, _, _, cx| {
                            cx.stop_propagation();
                            pressed(root, cx);
                        }));
                        Some(
                            div()
                                .w_full()
                                .on_key_down(cx.listener(
                                    move |root, event: &gpui::KeyDownEvent, _, cx| {
                                        let keystroke = &event.keystroke;
                                        if keystroke.key == key && !keystroke.modifiers.modified() {
                                            cx.stop_propagation();
                                            keyed(root, cx);
                                            cx.notify();
                                        }
                                    },
                                ))
                                .child(row.child(button))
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

/// The tile's footer: the DM screen file's own result of this tile's act, with its Undo, and the lines the kind's data owner issued (`tiles::footer`), in the
/// one order. Presses come back to their owners: the file's Undo to the DM screen, the others to
/// the kind (`tiles::press`), each by ticket.
fn footer(
    root: &mut SplatRoot,
    key: &TileKey,
    tile: &Tile,
    id: &str,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    use crate::design::outcome::{Messages, PaneFrame};
    let frame = PaneFrame::new();
    let mut lines = TileMessages {
        messages: Messages::new(),
    };
    let own = crate::screen::Footer::Tile {
        grid: key.grid().clone(),
        tile: key.tile().clone(),
    };
    root.app.screen.footer(
        &frame,
        &mut lines.messages,
        &own,
        |_, _| true,
        TileAct::Screen,
    );
    tiles::footer(root, key, tile, &frame, &mut lines);
    let plain = lines.messages.into_plain();
    if plain.is_empty() {
        return None;
    }
    let (key, tile) = (key.clone(), tile.clone());
    let lines = kit::messages::lines(
        id.to_owned(),
        plain,
        cx.listener(
            move |root, pressed: &kit::messages::Pressed<TileAct>, _, cx| {
                if let Some(press) = pressed.take() {
                    if press.id == TileAct::Screen {
                        if let Some(ticket) = press.ticket {
                            let _ = root.app.screen.undo(ticket);
                        }
                    } else {
                        tiles::press(root, &key, &tile, press, cx);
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
            .gap(S)
            .children(lines)
            .into_any_element(),
    )
}
