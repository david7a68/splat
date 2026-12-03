//! The tile contract: one owner draws every tile, and each kind gives it only its [`View`].
//!
//! - **Title line.** One `Read` row: the title in `Label` at the tile's text edge (muted, or in
//!   the text colour while the tile holds the keyboard), cut with `…` and whole in hover and its
//!   accessible name; then the kind's actions at its end. Under it a hairline, or the accent rule
//!   while the tile holds the keyboard, in one slot, so nothing changes size.
//! - **Body and footer.** A `Pane`: the body scrolls inside the tile beside its lane. Its
//!   footer holds only lines that its data's owner issued (`TileMessages`): a kept result of the
//!   owner's store, or the owner's typed answer. A kind keeps no act state and builds no message.
//!   The footer never takes the body's last row: it takes at most the room less one of the
//!   body's rows (a `Read` row, or one of [`rows`] at its height; `Pane::footer_room`). In a short
//!   tile ([`Room::short`]) the footer is its first line only, cut with `…` and whole in its
//!   hover and name (`kit::messages::one_line`); with no room for that line, there is none.
//! - **View state.** A kind keeps only view state in its tile's state (`tiles::Kept`): what lives
//!   while the tile lives (a scroll place, a caret), caches keyed by revisions, and values that
//!   name something in the tile's data, which are [`Stamped`] with what they were made from and
//!   read as empty once that changed. A source check holds the kinds to it.
//! - **Nothing to show, or a wrong reference.** [`Body::Empty`] and [`Body::Missing`] stand at
//!   the empty state's place; every other tile works.
//! - **Rows.** A tile's list is made only by [`rows`]: its rows are built only while in view,
//!   and the chosen row is the row with the keyboard (Up and Down move the keyboard and bring
//!   the row into view; Enter and a press are the row's own), so no index can point at another
//!   row than the one that acts. Each row has an identity its kind gives ([`RowId`]): the
//!   keyboard stays with the item when rows come and go, and goes back to the tile when its item
//!   is gone. A row a kind builds by hand is a review fault.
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

    /// The room under the title line: the body's and the footer's.
    fn under_title(&self) -> Pixels {
        self.height - title_height()
    }

    /// The most the footer takes: the room under the title line less the body's one row
    /// (`keep`), which the body keeps.
    fn footer_room(&self, keep: Pixels) -> Pixels {
        (self.under_title() - keep).max(px(0.0))
    }

    /// Too short for a footer at its whole words beside a body that keeps a row of `keep`: the
    /// footer is then one line (`kit::messages::one_line`).
    fn short(&self, keep: Pixels) -> bool {
        self.footer_room(keep) < Density::Read.row() * SHORT_ROWS
    }

    /// Too narrow for a row's second act beside its words: it goes under them.
    pub fn narrow(&self) -> bool {
        self.content_width() < NARROW_ROW
    }
}

/// A tile whose footer has less room than this many `Read` rows is short (`Room::short`).
const SHORT_ROWS: f32 = 3.0;

/// A row narrower than this puts its second act under its words (`Room::narrow`).
const NARROW_ROW: Pixels = px(320.0);

/// One footer line: a `Read` control, the footer's padding and its hairline.
fn footer_line() -> Pixels {
    Density::Read.control() + S * 2.0 + theme::HAIRLINE_WIDTH
}

/// The title line, its rule and the gap under it.
fn title_height() -> Pixels {
    Density::Read.row() + theme::UNDERLINE_WIDTH + S
}

/// A row's identity in its tile: a value its kind gives that names the row's item (a player's
/// id, a notice's reference), never its place. The keyboard, the chosen row, Enter, a press and
/// the second act's key go with it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct RowId(SharedString);

impl RowId {
    pub fn new(id: impl Into<SharedString>) -> Self {
        Self(id.into())
    }
}

/// The rows' keyboard focus in a tile's window state: one handle for each row's identity, in the
/// rows' order, kept while its item is there.
pub(crate) struct RowFocus {
    ids: std::sync::Arc<[RowId]>,
    handles: Vec<gpui::FocusHandle>,
}

impl Default for RowFocus {
    fn default() -> Self {
        Self {
            ids: std::sync::Arc::from([]),
            handles: Vec::new(),
        }
    }
}

impl RowFocus {
    /// No rows now (the kind shows its empty state, or Arrange its stand-in): returns whether a
    /// row had the keyboard, which then goes back to the tile.
    fn clear(&mut self, window: &Window) -> bool {
        let held = self.held(window).is_some();
        *self = Self::default();
        held
    }

    /// The row that has the keyboard, by its place now.
    pub(crate) fn held(&self, window: &Window) -> Option<usize> {
        self.handles
            .iter()
            .position(|focus| focus.is_focused(window))
    }

    /// Follow the kind's rows `ids`: a row keeps its handle by its identity, wherever it moved; a
    /// new row gets a new one. Returns whether the row with the keyboard is gone. Only a new list
    /// does work (the kind keeps its ids in one `Arc` while they do not change).
    fn follow(
        &mut self,
        ids: &std::sync::Arc<[RowId]>,
        window: &Window,
        cx: &mut Context<SplatRoot>,
    ) -> bool {
        if std::sync::Arc::ptr_eq(&self.ids, ids) {
            return false;
        }
        let held = self.held(window).map(|at| self.ids[at].clone());
        let mut kept: std::collections::HashMap<RowId, gpui::FocusHandle> = self
            .ids
            .iter()
            .cloned()
            .zip(std::mem::take(&mut self.handles))
            .collect();
        self.handles = ids
            .iter()
            .map(|id| {
                kept.remove(id)
                    .unwrap_or_else(|| cx.focus_handle().tab_stop(true))
            })
            .collect();
        self.ids = ids.clone();
        held.is_some_and(|held| !ids.contains(&held))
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
    // A kind with no rows now: a row that had the keyboard is gone, and the tile takes it.
    if !matches!(view.body, Body::Rows(_)) {
        let state = root.pages.screen.tile(key, cx);
        if state.row_focus.clear(window) {
            let tile = state.focus.clone();
            window.focus(&tile, cx);
        }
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
    // The body's one row, which the footer never takes: a row of `rows` at its height.
    let keep = match &view.body {
        Body::Rows(rows) => rows.1.max(Density::Read.row()),
        _ => Density::Read.row(),
    };
    let mut pane = kit::Pane::new(part("pane"))
        .flush()
        .footer_room(room.footer_room(keep))
        .header(header);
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
    // A tile with no room for one whole footer line beside its body's row shows none.
    if !arranging
        && room.footer_room(keep) >= footer_line()
        && let Some(lines) = footer(
            root,
            key,
            tile,
            &format!("{name}-footer"),
            room.short(keep),
            cx,
        )
    {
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
/// The rows' element and one row's height (with its second act's line in a narrow tile).
pub(super) struct Rows(AnyElement, Pixels);

/// One row as a kind gives it: its accessible name, its hover, its content and its act (with the
/// act's words when the row shows it as a quiet button, `Done`), and at most one second act
/// ([`Aside`]). The contract makes the row around it (`rows`): its focus, its chosen look, its
/// press and Enter, the act's button, and the second act's control and key.
pub(super) struct RowContent {
    pub name: String,
    pub hover: Option<String>,
    pub content: AnyElement,
    pub act: RowAct,
    /// The act's words, shown as a quiet button at the row's end, inside its ring.
    pub act_words: Option<SharedString>,
    pub aside: Option<Aside>,
}

/// A row's second act (a Due notice's `Dismiss`): a quiet button outside the row's focus ring
/// (each ring holds one act), at the row's end, or under its words at their edge in a narrow
/// tile (`Room::narrow`). Tab reaches it after the row, its press is its own (never the row's
/// act), and a plain key runs it while the row or that button has the keyboard.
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

/// The tile's rows, one for each identity in `ids`, each `height` tall and made from what `row`
/// gives (by its place in `ids`) only while it is in view. The chosen row is the row with the
/// keyboard ([`step_rows`]); each row is a Tab stop whose press and Enter run its act. The rows'
/// focus handles stay in the tile's state by identity (`RowFocus`): when the item that had the
/// keyboard is gone, the keyboard goes back to the tile. This is the only row helper of a tile:
/// a row a kind builds by hand (its own focus, its own chosen look, its own press) is a review
/// fault.
///
/// Each row hangs its side padding left of the body's edge, so its words start at the tile's
/// text edge (the title's); its fill and ring lie outside its content's box, and its ring takes
/// no room from it (`kit::Row::steady`), so the content does not move when the ring shows. A row
/// and its ring stop `XS` before the scroll lane at every size.
pub(super) fn rows(
    root: &mut SplatRoot,
    room: &Room,
    ids: std::sync::Arc<[RowId]>,
    height: Pixels,
    row: impl Fn(&mut SplatRoot, usize, &mut Window, &mut Context<SplatRoot>) -> RowContent + 'static,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Body {
    let key = room.key.clone();
    let narrow = room.narrow();
    let state = root.pages.screen.tile(&key, cx);
    if state.row_focus.follow(&ids, window, cx) {
        let tile = state.focus.clone();
        window.focus(&tile, cx);
    }
    let scroll = state.rows.clone();
    let name = format!("{}-{}", key.grid().0, key.tile().0);
    // A narrow row's second act takes a line under its words.
    let under = Density::Read.control() + XS;
    let whole = if narrow { height + under } else { height };
    Body::Rows(Rows(
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(-kit::list::STEADY_INSET)
                    .right_0()
                    .child(kit::uniform_column(
                        ElementId::Name(format!("screen-rows-{name}").into()),
                        &scroll,
                        ids.len(),
                        cx.processor(move |root, range: std::ops::Range<usize>, window, cx| {
                            range
                                .filter_map(|at| {
                                    let focus = root
                                        .pages
                                        .screen
                                        .tile_if(&key)?
                                        .row_focus
                                        .handles
                                        .get(at)?
                                        .clone();
                                    let given = row(root, at, window, cx);
                                    Some(row_element(
                                        &name,
                                        at,
                                        given,
                                        &focus,
                                        height,
                                        narrow.then_some(under),
                                        window,
                                        cx,
                                    ))
                                })
                                .collect::<Vec<_>>()
                        }),
                    )),
            )
            .into_any_element(),
        whole,
    ))
}

/// One row: the row and its ring around the content and the act's button, then the second act
/// outside the ring, beside it or (`under`: the line's height) under the words.
#[allow(
    clippy::too_many_arguments,
    reason = "one row's parts, from `rows` alone"
)]
fn row_element(
    name: &str,
    at: usize,
    given: RowContent,
    focus: &gpui::FocusHandle,
    height: Pixels,
    under: Option<Pixels>,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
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
    let mut row = kit::Row::new(
        ElementId::Name(format!("screen-row-press-{name}-{at}").into()),
        given.name,
    )
    .steady()
    .focus_handle(focus)
    .selected(focus.is_focused(window))
    .height(height)
    .on_click(cx.listener(move |root, _, _, cx| act(root, cx)))
    .child(content);
    if let Some(words) = given.act_words {
        let pressed = given.act.clone();
        // The row's own act, as words: its press goes no further, to the row's press.
        row = row.child(
            kit::Button::quiet(
                ElementId::Name(format!("screen-row-act-{name}-{at}").into()),
                words,
            )
            .density(Density::Read)
            .on_click(cx.listener(move |root, _, _, cx| {
                cx.stop_propagation();
                pressed(root, cx);
                cx.notify();
            })),
        );
    }
    // Every row stops `XS` before the scroll lane, so its ring never touches the scroll bar.
    let before_lane = |row: AnyElement| div().w_full().pr(XS).child(row).into_any_element();
    let Some(aside) = given.aside else {
        return before_lane(row.into_any_element());
    };
    let (pressed, keyed, key) = (aside.act.clone(), aside.act, aside.key);
    let button = kit::Button::quiet(
        ElementId::Name(format!("screen-row-aside-{name}-{at}").into()),
        aside.label,
    )
    .name(aside.name)
    .density(Density::Read)
    .on_click(cx.listener(move |root, _, _, cx| {
        pressed(root, cx);
        cx.notify();
    }));
    let keys = cx.listener(move |root, event: &gpui::KeyDownEvent, _, cx| {
        let keystroke = &event.keystroke;
        if keystroke.key == key && !keystroke.modifiers.modified() {
            cx.stop_propagation();
            keyed(root, cx);
            cx.notify();
        }
    });
    let row = match under {
        // Under the words, at their edge: the row's padding, less the button's own.
        Some(line) => div()
            .w_full()
            .h(height + line)
            .flex()
            .flex_col()
            .on_key_down(keys)
            .child(row)
            .child(
                div()
                    .h(line)
                    .pl(kit::list::STEADY_INSET)
                    .flex()
                    .items_start()
                    .child(button.line_start()),
            )
            .into_any_element(),
        None => div()
            .w_full()
            .h(height)
            .flex()
            .flex_row()
            .items_center()
            .gap(XS)
            .on_key_down(keys)
            .child(div().flex_1().min_w_0().child(row))
            .child(div().flex_none().child(button))
            .into_any_element(),
    };
    before_lane(row)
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
    let count = state.row_focus.handles.len();
    if count == 0 {
        return false;
    }
    let next = match state.row_focus.held(window) {
        Some(at) => (at as isize + step).clamp(0, count as isize - 1) as usize,
        None if step > 0 => 0,
        None => count - 1,
    };
    state
        .rows
        .scroll_to_item(next, gpui::ScrollStrategy::Nearest);
    let focus = state.row_focus.handles[next].clone();
    window.focus(&focus, cx);
    true
}

use kit::WithTooltip as _;

/// The tile's footer: the DM screen file's own result of this tile's act, with its Undo, and the
/// lines the kind's data owner issued (`tiles::footer`), in the one order; in a `short` tile, its
/// first line only, as one line. Presses come back to their owners: the file's Undo to the DM
/// screen, the others to the kind (`tiles::press`), each by ticket.
fn footer(
    root: &mut SplatRoot,
    key: &TileKey,
    tile: &Tile,
    id: &str,
    short: bool,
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
    tiles::footer(root, key, tile, &frame, &mut lines, cx);
    let plain = lines.messages.into_plain();
    if plain.is_empty() {
        return None;
    }
    let (key, tile) = (key.clone(), tile.clone());
    let on_press = cx.listener(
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
    );
    if short {
        return kit::messages::one_line(id.to_owned(), plain, on_press);
    }
    let lines = kit::messages::lines(id.to_owned(), plain, on_press);
    Some(
        div()
            .flex()
            .flex_col()
            .gap(S)
            .children(lines)
            .into_any_element(),
    )
}
