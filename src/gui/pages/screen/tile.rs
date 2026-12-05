//! The tile contract: one owner draws every tile, and each kind gives it only its [`View`].
//!
//! - **Title line.** One `Read` row: the title in `Label` at the tile's text edge (muted, or in
//!   the text colour while the tile holds the keyboard): a kind's name in capitals, the DM's
//!   words as written (`screen::Title`), cut with `…` and whole in hover and its
//!   accessible name; then the kind's actions at its end. Under it a hairline, or the accent rule
//!   while the tile holds the keyboard, in one slot, so nothing changes size.
//! - **Body and footer.** A `Pane`: the body scrolls inside the tile beside its lane. Its
//!   footer holds only lines that its data's owner issued (`TileMessages`): a kept result of the
//!   owner's store, or the owner's typed answer. A kind keeps no act state and builds no message.
//!   The footer never takes the body's last row: it takes at most the room less one of the
//!   body's rows (a `Read` row, or one of [`rows`] at its height; `Pane::footer_room`). In a short
//!   tile ([`Room::short`]) the footer is its first line only, cut with `…` and whole in its
//!   hover and name, its Undo short and whole (`kit::messages::one_line`); with no room for
//!   that line, or no width for its Undo whole, there is none and its lines go to the page.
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
//! - **Handlers.** A tile drawn in Play has one gate around all it draws ([`gate`]): in the
//!   capture phase, before any handler under it runs (a kind's control, a row, a view the tile
//!   hosts, such as Lookup's Trackers), a press or a key goes on only while the page plays the
//!   tile's grid at that event ([`plays_on`]). So a control painted before Arrange began, before
//!   another grid showed or before another page showed does nothing until the next frame takes
//!   it away, whoever made its handler. What is not a press or a key does not pass the gate: a
//!   field's typed text and its leaving (the platform's input, a focus change). For those a
//!   kind's control gets its handler from the contract too ([`on`], [`on_act`]; a row's act runs
//!   through [`rows`] and [`picker`]; a settings form's through `settings::on_draft`), which
//!   checks [`plays_on`] at the event; a kind makes no handler of its own, and a source check
//!   holds the kinds to it. What lives only while a tile shows (a menu, a search, a draft, an
//!   answer) ends in its owner at one event, `screen::tiles_hidden`, at a change of grid, at
//!   Arrange and at another page: a kind's own (`tiles::Kept::hidden`), the `/` menu opened in a
//!   section tile, and a tile's amount field and answer in the trackers.
use super::{tabs, tiles};
use crate::gui::theme::{self, Density, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{GridId, Kind, Rect, TabKey, Tile, TileKey};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, Styled, Window, div, prelude::*, px,
};

/// What a kind gives its tile.
pub(super) struct View {
    /// Its own actions at the title line's end: 24 px icon buttons or a short status.
    pub actions: Vec<AnyElement>,
    /// A wrong reference beside a body that still shows (a section's heading gone, a quick
    /// action not in play, a pinned entry no package gives): what is wrong, by name. The title
    /// line draws its warning mark, as it does for [`Body::Missing`]'s words.
    pub warning: Option<SharedString>,
    pub body: Body,
}

impl View {
    pub fn body(body: Body) -> Self {
        Self {
            actions: Vec::new(),
            warning: None,
            body,
        }
    }

    /// With the warning mark of a wrong reference ([`View::warning`]).
    pub fn warning(mut self, words: impl Into<SharedString>) -> Self {
        self.warning = Some(words.into());
        self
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
pub(crate) struct Stamped<S: PartialEq, T> {
    stamp: S,
    value: T,
}

impl<S: PartialEq, T> Stamped<S, T> {
    pub fn new(stamp: S, value: T) -> Self {
        Self { stamp, value }
    }

    /// The value, while `now` is what it was made from.
    pub fn get(&self, now: &S) -> Option<&T> {
        (self.stamp == *now).then_some(&self.value)
    }

    /// What it was made from, and the value: for a reader that must find a value whatever it
    /// was made from (a composition in an editor, `tiles::composing`).
    pub fn parts(&self) -> (&S, &T) {
        (&self.stamp, &self.value)
    }

    /// The value to change, while `now` is what it was made from.
    #[cfg(test)]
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
    /// The kind's content, which fills the tile's body and scrolls inside itself (Lookup, with
    /// its own search, reader and footer; the entry tile, with its tabs over its Reader): the
    /// tile's body does not scroll around it. Its scroll draws the foot hairline itself
    /// (`kit::scroll::foot_rule`, `kit::Pane::scroll_ruled`).
    Fills(AnyElement),
    /// Nothing to show now (`No fight open`), with at most one next step.
    Empty {
        words: SharedString,
        action: Option<AnyElement>,
    },
    /// What the tile refers to is not there (a note, a heading, an entry), or its kind needs a
    /// newer Splat: what is missing, by name, and where the DM can mend it. Only this tile stops.
    Missing {
        words: SharedString,
        next: Option<SharedString>,
    },
}

/// What a kind's view knows of its tile.
pub(super) struct Room {
    pub key: TabKey,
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

    /// Too narrow for a row's second act beside its words: it goes under them.
    pub fn narrow(&self) -> bool {
        self.content_width() < NARROW_ROW
    }
}

struct FrameRoom {
    width: Pixels,
    height: Pixels,
    footer_least: Pixels,
    action_room: Pixels,
}

impl FrameRoom {
    /// The room under the title line: the body's and the footer's.
    fn under_title(&self) -> Pixels {
        self.height - title_height() - self.action_room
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

    /// The footer the tile draws beside a body that keeps a row of `keep`: none when one whole
    /// line has no room, or the tile is too narrow for a line's Undo whole beside its least words
    /// (`UndoWidths::least`); its first line only in a short tile, else all its lines
    /// ([`FooterShape::split`] gives the rest to the page's footer).
    fn footer_shape(&self, keep: Pixels) -> FooterShape {
        // Too low for one line, or too narrow for its Undo whole beside its least words.
        if self.footer_room(keep) < footer_line() || self.width < self.footer_least {
            FooterShape::None
        } else if self.short(keep) {
            FooterShape::FirstLine
        } else {
            FooterShape::All
        }
    }
}

/// The footer a tile draws (`Room::footer_shape`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FooterShape {
    /// No room for one line: its lines show in the page's footer.
    None,
    /// Its first line only, on one line (`kit::messages::one_line`).
    FirstLine,
    /// All its lines.
    All,
}

impl FooterShape {
    /// A tile's ordered footer lines, split once: those the tile draws, then those the page's
    /// footer draws. Every line is in exactly one of them, and keeps its order.
    pub(crate) fn split<T>(self, mut lines: Vec<T>) -> (Vec<T>, Vec<T>) {
        match self {
            Self::None => (Vec::new(), lines),
            Self::FirstLine => {
                let rest = lines.split_off(lines.len().min(1));
                (lines, rest)
            }
            Self::All => (lines, Vec::new()),
        }
    }
}

/// A tile as its build gives it: its element, and the lines of its footer that its room gave to
/// the page's footer (`FooterShape::split`), each with its own press handler.
pub(super) struct Drawn {
    pub element: AnyElement,
    pub to_page: Vec<PageLine>,
}

/// A line a tile gives the page's footer: its element, and what it says (`PageKey`). Two tiles
/// that offer one owner's acts can give the same kept line (two quick-action tiles with one
/// action: the trackers' one result): the page shows each once (`super::footer`). An owner's
/// answer comes from the one tile that asked (`trackers::view::AskedIn`).
pub(super) struct PageLine {
    pub key: PageKey,
    pub element: AnyElement,
}

/// What a page line says: the kept result it shows, by its order (`PlainLine::ticket_order`;
/// the app issues each order once), or, for a line with no ticket (an owner's answer), its words.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) enum PageKey {
    Kept(crate::design::ResultOrder),
    Said(String),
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

/// A row's identity in its tile, made only by [`RowList::new`] from the item's key its kind gives
/// (a player's id, a notice's reference), never from its place. The keyboard, the chosen row,
/// Enter, a press, the second act's key, and every element id of the row and of its controls go
/// with it, so GPUI's state of an element (its hover, its tooltip, a press in progress) stays with
/// its item when the rows move.
///
/// Equal keys are told apart here, not by the kind: each gets its place among its equals and
/// their count (`nth` of `of`), so no two rows share an identity, and when the count of equals
/// changes, every one of them is new: the keyboard goes to the tile and Enter acts on nothing.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct RowId {
    key: SharedString,
    nth: u32,
    of: u32,
}

impl RowId {
    /// Its words, as they name the row's elements (`screen-row-press-<tile>-<words>`): the key,
    /// then always `~<nth>of<count>`. The last such suffix is always the contract's, so two
    /// identities never give the same words (the first of two `x` is `x~1of2`; a row whose key is
    /// `x~1of2` is `x~1of2~1of1`).
    pub fn words(&self) -> String {
        format!("{}~{}of{}", self.key, self.nth, self.of)
    }
}

/// The parts of a row that take the keyboard besides the row itself, declared with the row
/// before it is drawn ([`RowList`]): its act shown as words (`RowContent::act_words`), its link
/// ([`RowControls::link`]), its second act ([`Aside`]). The contract decides the keyboard and the
/// rows' height from these, and draws a part only when its row declared it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RowParts {
    pub act: bool,
    pub link: bool,
    pub aside: bool,
}

impl RowParts {
    fn has(self, part: RowPart) -> bool {
        match part {
            RowPart::Row => true,
            RowPart::Act => self.act,
            RowPart::Link => self.link,
            RowPart::Aside => self.aside,
        }
    }
}

/// A tile's rows as its kind declares them, the only thing [`rows`] takes: each row's identity,
/// made distinct here, and its parts. A kind makes it once for each change of what it shows (in
/// its `Kept`), so an unchanged list is the same list and a frame does no work for it. Each new
/// list has a new revision, and a clone keeps it: [`RowFocus::follow`] compares revisions.
#[derive(Clone)]
pub(crate) struct RowList(std::sync::Arc<crate::design::memo::Revised<RowData>>);

/// What a [`RowList`] holds.
pub(crate) struct RowData {
    ids: Vec<RowId>,
    parts: Vec<RowParts>,
    /// Whether any row has a second act (a narrow tile's rows then all keep its line).
    any_aside: bool,
}

impl std::ops::Deref for RowList {
    type Target = RowData;
    fn deref(&self) -> &RowData {
        &self.0
    }
}

impl RowList {
    /// The rows of the items `keys`, in their order, each with its parts. Equal keys get their
    /// place among their equals and their count (`RowId`).
    pub fn new<K: Into<SharedString>>(items: impl IntoIterator<Item = (K, RowParts)>) -> Self {
        let items: Vec<(SharedString, RowParts)> = items
            .into_iter()
            .map(|(key, parts)| (key.into(), parts))
            .collect();
        let mut count: std::collections::HashMap<&SharedString, u32> =
            std::collections::HashMap::new();
        for (key, _) in &items {
            *count.entry(key).or_default() += 1;
        }
        let mut seen: std::collections::HashMap<&SharedString, u32> =
            std::collections::HashMap::new();
        let ids: Vec<RowId> = items
            .iter()
            .map(|(key, _)| {
                let nth = seen.entry(key).or_default();
                *nth += 1;
                RowId {
                    key: key.clone(),
                    nth: *nth,
                    of: count[key],
                }
            })
            .collect();
        Self(std::sync::Arc::new(crate::design::memo::Revised::new(
            RowData {
                any_aside: items.iter().any(|(_, parts)| parts.aside),
                parts: items.iter().map(|(_, parts)| *parts).collect(),
                ids,
            },
        )))
    }

    #[allow(
        clippy::len_without_is_empty,
        reason = "a kind with no rows gives no list"
    )]
    pub fn len(&self) -> usize {
        self.ids.len()
    }
}

/// The focus handles of one row: the row's own, and those of the controls in it, which the
/// contract makes (its act's button, its link, `RowControls::link`, and its second act,
/// [`Aside`]). A kind never makes a focus handle for something in a row.
#[derive(Clone)]
struct RowHandles {
    row: gpui::FocusHandle,
    act: gpui::FocusHandle,
    link: gpui::FocusHandle,
    aside: gpui::FocusHandle,
}

impl RowHandles {
    fn new(cx: &mut Context<SplatRoot>) -> Self {
        Self {
            row: cx.focus_handle().tab_stop(true),
            act: cx.focus_handle().tab_stop(true),
            link: cx.focus_handle().tab_stop(true),
            aside: cx.focus_handle().tab_stop(true),
        }
    }

    /// The part of the row that has the keyboard: the row, or which control in it.
    fn held_part(&self, window: &Window) -> Option<RowPart> {
        [
            (RowPart::Row, &self.row),
            (RowPart::Act, &self.act),
            (RowPart::Link, &self.link),
            (RowPart::Aside, &self.aside),
        ]
        .into_iter()
        .find_map(|(part, focus)| focus.is_focused(window).then_some(part))
    }
}

/// A part of a row that can have the keyboard: the row, or a control the contract made in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowPart {
    Row,
    Act,
    Link,
    Aside,
}

/// What the keyboard does at a change of the rows (`RowFocus::follow`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Follow {
    /// No row had it, or the rows did not change.
    Stays,
    /// Its item is now row `at` and still has the part that has it: it stays there, and the row
    /// comes into view.
    Moved(usize),
    /// Its item is gone, or no longer has that part: the tile takes it.
    ToTile,
}

/// The controls a row's content may hold that take the keyboard, made by the contract for that
/// row's item: their ids and focus handles go with the item (`RowId`), so Tab to one and a change
/// above it never move the keyboard to another item. A control the row did not declare
/// ([`RowParts`]) is not given.
pub(super) struct RowControls {
    /// `<tile>-<row id>`: the part of every element id of the row.
    name: String,
    /// The tile's grid: the row's link acts only while the page plays it ([`gated`]).
    presentation: tabs::Presentation,
    parts: RowParts,
    link: gpui::FocusHandle,
    /// Whether the kind made the row's link this frame; when it did not, the contract puts an
    /// empty target for its handle in the row (`row_element`).
    linked: std::cell::Cell<bool>,
}

impl RowControls {
    /// The row's one link (an item's name that opens it), when the row declared one: a Tab stop
    /// of its own inside the row's ring, whose press is its own from mouse down (`own_press`):
    /// it runs `act` and only `act`, and never the row's.
    pub fn link(
        &self,
        words: impl Into<SharedString>,
        act: RowAct,
        cx: &mut Context<SplatRoot>,
    ) -> Option<AnyElement> {
        debug_assert!(self.parts.link, "a link its row did not declare");
        self.parts.link.then(|| {
            self.linked.set(true);
            own_press(
                // A row has one height: a long name is cut with `…`, never wrapped.
                kit::Link::new(
                    ElementId::Name(format!("screen-row-link-{}", self.name).into()),
                    words,
                )
                .cut()
                .keyboard(self.link.clone(), None, None),
                InputOwner::Tab(self.presentation.clone()).row(act),
                cx,
            )
            .into_any_element()
        })
    }
}

/// A control the contract puts inside a row (the row's link, its act's button, its second act).
trait InRow: IntoElement {
    fn pressed(
        self,
        handler: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    ) -> Self;
}

impl InRow for kit::Link {
    fn pressed(
        self,
        handler: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    ) -> Self {
        self.on_click(handler)
    }
}

impl InRow for kit::Button {
    fn pressed(
        self,
        handler: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    ) -> Self {
        self.on_click(handler)
    }
}

/// The one way a control inside a row gets its press: it owns the press from mouse down. The
/// down stops at the control, so the row never starts a press of its own under it; a release
/// over the control runs `act` (and the click stops there too), and a release anywhere else
/// runs neither the control's act nor the row's.
fn own_press<C: InRow>(control: C, act: RowAct, cx: &mut Context<SplatRoot>) -> gpui::Div {
    div()
        .flex()
        .min_w_0()
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(control.pressed(cx.listener(move |root, _, window, cx| {
            cx.stop_propagation();
            act(root, window, cx);
            cx.notify();
        })))
}

/// An empty target that keeps a declared part's focus handle in the row when the kind's
/// content did not draw that part (a fault in a kind, which the debug assertions name): the
/// keyboard on it stays in the tracked row, so Up, Down and Tab still work in the tile.
fn stand_in_target(handle: &gpui::FocusHandle) -> gpui::Div {
    div().track_focus(handle)
}

#[cfg(test)]
thread_local! {
    /// How many times the rows' state went (`RowFocus::clear` past its early return).
    pub(crate) static CLEARED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many rows a look for the row with the keyboard read (`RowFocus::held`).
    pub(crate) static HELD_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The rows' keyboard focus in a tile's window state: the handles of each row's identity, in
/// the rows' order, kept while its item is there.
#[derive(Default)]
pub(crate) struct RowFocus {
    list: Option<RowList>,
    handles: Vec<RowHandles>,
    /// The rows' room (their height as last laid out), which [`Reveal::at`] compares with the
    /// room now. The rows' element sets it at its prepaint, where the room is known.
    room: std::rc::Rc<std::cell::Cell<Option<Pixels>>>,
    /// The row that had the keyboard at the last look, with the window's focus then
    /// ([`RowFocus::held`]). It is of these handles: a new list ends it ([`RowFocus::follow`]).
    seen: std::cell::RefCell<Option<Seen>>,
}

/// The row with the keyboard as a look found it, and the window's focus it was found under.
struct Seen {
    focus: Option<gpui::WeakFocusHandle>,
    held: Option<usize>,
}

/// Which row the rows bring whole into view, decided once for each frame in one function
/// ([`Reveal::at`]): the row with the keyboard, when its item moved at a change of the list, or
/// when the rows' room changed (a footer line came or went, the tile or the window was resized).
/// While neither changed, nothing is revealed, so a scroll by the DM stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Reveal {
    /// The row with the keyboard now, by its place.
    held: Option<usize>,
    /// Whether its item moved at a change of the list ([`Follow::Moved`]).
    moved: bool,
}

impl Reveal {
    /// The row to bring into view in rows `room` tall, `kept` the room of the last frame; `kept`
    /// becomes `room`.
    fn at(self, kept: &std::cell::Cell<Option<Pixels>>, room: Pixels) -> Option<usize> {
        let resized = kept.replace(Some(room)) != Some(room);
        self.held.filter(|_| self.moved || resized)
    }
}

impl RowFocus {
    /// No rows now (the kind shows its empty state, or Arrange its stand-in): the rows' state goes
    /// once, and returns whether a row had the keyboard, which then goes back to the tile. A
    /// later frame with no rows does nothing.
    fn clear(&mut self, window: &Window, cx: &gpui::App) -> bool {
        if self.list.is_none() {
            return false;
        }
        #[cfg(test)]
        CLEARED.with(|cleared| cleared.set(cleared.get() + 1));
        let held = self.held(window, cx).is_some();
        *self = Self::default();
        held
    }

    /// The identities' words of the rows, in their order.
    #[cfg(test)]
    pub(crate) fn words(&self) -> Vec<String> {
        self.list
            .iter()
            .flat_map(|list| list.ids.iter().map(RowId::words))
            .collect()
    }

    /// The row that has the keyboard (the row, or a control in it), by its place now. The rows
    /// are read only when the window's focus moved or the rows changed since the last look, so
    /// a frame where neither changed reads one focus, whatever the rows' count.
    pub(crate) fn held(&self, window: &Window, cx: &gpui::App) -> Option<usize> {
        let focus = window.focused(cx);
        if let Some(seen) = &*self.seen.borrow() {
            let same = match (&seen.focus, &focus) {
                (Some(seen), Some(now)) => seen == now,
                (None, None) => true,
                _ => false,
            };
            if same {
                return seen.held;
            }
        }
        #[cfg(test)]
        HELD_READS.with(|reads| reads.set(reads.get() + self.handles.len()));
        let held = self
            .handles
            .iter()
            .position(|row| row.held_part(window).is_some());
        *self.seen.borrow_mut() = Some(Seen {
            focus: focus.map(|focus| focus.downgrade()),
            held,
        });
        held
    }

    /// Follow the kind's rows `list`, before they are drawn: a row keeps its handles by its
    /// identity, wherever it moved; a new row gets new ones. The keyboard ([`Follow`]) stays on
    /// its part of its item while the item is there with that part, else the tile takes it.
    /// Only a new list does work (the kind keeps it while it does not change).
    fn follow(&mut self, list: &RowList, window: &Window, cx: &mut Context<SplatRoot>) -> Follow {
        if let Some(now) = &self.list
            && now.0.revision() == list.0.revision()
        {
            return Follow::Stays;
        }
        let old: &[RowId] = self.list.as_ref().map_or(&[], |now| now.ids.as_slice());
        let held = self
            .handles
            .iter()
            .zip(old)
            .find_map(|(handles, id)| handles.held_part(window).map(|part| (id.clone(), part)));
        let mut kept: std::collections::HashMap<RowId, RowHandles> = old
            .iter()
            .cloned()
            .zip(std::mem::take(&mut self.handles))
            .collect();
        self.handles = list
            .ids
            .iter()
            .map(|id| kept.remove(id).unwrap_or_else(|| RowHandles::new(cx)))
            .collect();
        self.list = Some(list.clone());
        // The rows moved: the last look's place is of the old order.
        self.seen.replace(None);
        match held {
            None => Follow::Stays,
            Some((held, part)) => match list.ids.iter().position(|id| *id == held) {
                Some(at) if list.parts[at].has(part) => Follow::Moved(at),
                _ => Follow::ToTile,
            },
        }
    }
}

/// Draw `tile` in its box `rect`; it is tile `number` in reading order (Alt+number).
pub(super) fn render(
    root: &mut SplatRoot,
    key: &TileKey,
    tile: &Tile,
    rect: Rect,
    (number, has_lookup): (usize, bool),
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Drawn {
    let c = colors();
    let selected = super::selected(root, key, tile).map(|selected| selected.tab());
    let active = selected.map(|tab| (key.tab_key(tab), tab.kind()));
    let arranging = root.pages.screen.mode.last().arranging();
    let revision = root.app.screen.revision();
    let state = root.pages.screen.tile(key, cx);
    state.undo_widths.frame();
    let footer_least = state.undo_widths.least(window);
    let focus = state.focus.clone();
    let focused = focus.contains_focused(window, cx);
    let presentation = active.as_ref().filter(|_| !arranging).map(|(key, _)| {
        let now = state
            .presented
            .get_or_insert_with(|| tabs::Presentation::new(key.clone(), revision));
        if !now.matches(key, revision) {
            *now = tabs::Presentation::new(key.clone(), revision);
        }
        now.clone()
    });
    let title = tile.title();
    let width = px(rect.width);
    let has_strip = tile.tabs().has_strip();
    let title_room = width - theme::SCROLL_BAR_WIDTH;
    let actions_below = has_strip
        && title_room
            < tabs::preferred_width(tile.tabs(), window) + (Density::Read.control() + S) * 4.0;
    let title_width = if has_strip {
        tabs::minimum_width()
    } else {
        match &title {
            crate::screen::Title::Kind(words) => {
                kit::measure::width(window, Type::Label, &words.to_uppercase())
            }
            crate::screen::Title::Words(words) => kit::measure::width(window, Type::Label, words),
        }
    };
    let entry_fits = tabs::too_small(tile, crate::screen::ENTRY_LEAST).is_none();
    let entry_actions = !arranging
        && entry_fits
        && !tile.tabs().as_slice().is_empty()
        && tile
            .tabs()
            .as_slice()
            .iter()
            .all(|tab| matches!(tab.kind(), Kind::Entry(_)));
    let picker = (!arranging)
        .then(|| tiles::entries::picker(root, key, tile.tabs(), cx))
        .flatten();
    let (tab_header, overlay) = if let Some((field, results)) = picker {
        (Some(field), results)
    } else if has_strip {
        (
            Some(tabs::strip(
                root,
                key,
                tile.tabs(),
                selected.map(|tab| tab.id()),
                if actions_below {
                    title_room
                } else {
                    title_room - theme::MIN_TARGET - S
                },
                arranging,
                cx,
            )),
            None,
        )
    } else {
        (None, None)
    };
    let height = px(rect.height);
    let mut controls = Vec::new();
    let view = if arranging {
        View {
            actions: super::arrange::tile_actions(key, &title, active.as_ref(), cx),
            warning: None,
            body: Body::Content(super::arrange::stand_in(
                key,
                tile,
                active.as_ref().map(|(_, kind)| *kind),
                cx,
            )),
        }
    } else {
        let mut view = if let Some((tab, kind)) = &active {
            let reserved = 1 + u32::from(entry_actions) + u32::from(!has_strip);
            let room = Room {
                key: tab.clone(),
                width,
                height,
                actions: if actions_below {
                    (title_room - S).max(px(0.0))
                } else {
                    (title_room - title_width - (theme::MIN_TARGET + XS) * reserved as f32 - S)
                        .max(px(0.0))
                },
            };
            let view = tiles::view(root, kind, &room, window, cx);
            if !matches!(view.body, Body::Rows(_))
                && root.pages.screen.tab(tab, cx).row_focus.clear(window, cx)
            {
                window.focus(&focus, cx);
            }
            view
        } else {
            View::body(Body::Empty {
                words: "No tabs".into(),
                action: entry_fits.then(|| tiles::entries::pin_first(key, cx)),
            })
        };
        if let Some((tab, kind)) = &active
            && !has_strip
        {
            controls.push(tabs::close_button(root, tab, kind.title().words(), cx));
        }
        if entry_actions {
            view.actions.push(tiles::entries::search_button(key, cx));
        }
        controls.push(tabs::add_menu(key, tile, has_lookup, cx));
        view
    };
    let name = format!("screen-tile-{}-{}", key.grid().0, key.tile().0);
    let part = |part: &str| ElementId::Name(format!("{name}-{part}").into());
    // A wrong reference's warning mark is the title line's first status, from the view's
    // warning or the missing body's words: one mark, drawn here only.
    let warning = view.warning.clone().or_else(|| match &view.body {
        Body::Missing { words, .. } => Some(words.clone()),
        _ => None,
    });
    let mark = warning.map(|words| missing_status(part("missing"), words));
    let heading = match tab_header {
        Some(header) => header,
        None => {
            let caption = div()
                .id(part("title-words"))
                .w_full()
                .child(title_words(&title, if focused { c.text } else { c.muted }))
                .with_tooltip(title.to_string());
            if let Some(tab) = selected {
                let name = tab.kind().title().to_string();
                kit::target(
                    caption
                        .role(gpui::Role::Tab)
                        .aria_label(name.clone())
                        .aria_selected(true),
                    format!("tab {name}"),
                )
                .into_any_element()
            } else {
                caption.into_any_element()
            }
        }
    };
    let actions = (!view.actions.is_empty()).then(|| {
        let actions = div()
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .gap(XS)
            .children(view.actions);
        if let Some(active) = &presentation {
            div()
                .flex_none()
                .child(gate(InputOwner::Tab(active.clone()), false, actions, cx))
                .into_any_element()
        } else {
            actions.into_any_element()
        }
    });
    let action_room = if actions_below {
        Density::Read.control()
    } else {
        px(0.0)
    };
    let (controls, inline, below) = if actions_below {
        let below = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .gap(S)
            .h(action_room)
            .flex_none()
            .pr(theme::SCROLL_BAR_WIDTH)
            .children(controls)
            .children(actions);
        (Vec::new(), None, Some(below))
    } else {
        (controls, actions, None)
    };
    let title_line = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(S)
        .h(Density::Read.row())
        .flex_none()
        .pr(theme::SCROLL_BAR_WIDTH)
        .child(div().flex_1().min_w_0().child(heading))
        .children(controls)
        .children(mark)
        .children(inline);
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
        .children(below)
        .child(rule)
        .child(kit::gap(S));
    let keep = match &view.body {
        Body::Rows(rows) => rows.1.max(Density::Read.row()),
        _ => Density::Read.row(),
    };
    let room = FrameRoom {
        width,
        height,
        footer_least,
        action_room,
    };
    let mut pane = kit::Pane::new(part("pane"))
        .flush()
        .footer_room(room.footer_room(keep))
        .header(header);
    let scroll = active
        .as_ref()
        .filter(|_| !arranging)
        .map(|(tab, _)| root.pages.screen.tab(tab, cx).body.clone());
    let (content, scroll) = match view.body {
        Body::Rows(rows) => {
            let (tab, _) = active.as_ref().expect("rows belong to a selected tab");
            let handle = root
                .pages
                .screen
                .tab(tab, cx)
                .rows
                .0
                .borrow()
                .base_handle
                .clone();
            (
                div()
                    .relative()
                    .size_full()
                    .child(rows.0)
                    .child(kit::scroll::foot_rule(&handle))
                    .into_any_element(),
                None,
            )
        }
        Body::Fills(content) => (content, None),
        other => (body(other), scroll),
    };
    let content = if let Some(active) = &presentation {
        gate(
            InputOwner::Tab(active.clone()),
            scroll.is_none(),
            content,
            cx,
        )
    } else {
        content
    };
    pane = match (scroll, overlay) {
        (Some(scroll), None) => pane.scroll_ruled(&scroll).child(content),
        (Some(scroll), Some(overlay)) => pane.fixed().child(
            div()
                .relative()
                .size_full()
                .child(kit::scroll::scroll_column_with(
                    part("body-scroll"),
                    &scroll,
                    content,
                ))
                .child(overlay),
        ),
        (None, Some(overlay)) => pane
            .fixed()
            .child(div().relative().size_full().child(content).child(overlay)),
        (None, None) => pane.fixed().child(content),
    };
    // A tile's footer shows while its content does (in Play), in the shape its room gives; in
    // Arrange, or with no room for one line, its lines show in the page's footer. The lines are
    // split once here: the tile draws the first part, and the rest goes to the page's footer with
    // the same press handler.
    let shape = if arranging {
        FooterShape::None
    } else {
        room.footer_shape(keep)
    };
    let (lines, on_press) = footer(root, key, active, presentation, cx);
    let (in_tile, to_page) = shape.split(lines);
    let id = format!("{name}-footer");
    if shape == FooterShape::FirstLine {
        let on_press = on_press.clone();
        if let Some(line) = kit::messages::one_line(
            id.clone(),
            in_tile,
            room.width,
            &mut root.pages.screen.tile(key, cx).undo_widths,
            window,
            move |pressed, window, cx| on_press(pressed, window, cx),
        ) {
            pane = pane.footer(line);
        }
    } else if !in_tile.is_empty() {
        let on_press = on_press.clone();
        pane = pane.footer(
            div()
                .flex()
                .flex_col()
                .gap(S)
                .children(kit::messages::lines_in(
                    id.clone(),
                    in_tile,
                    room.width,
                    &mut root.pages.screen.tile(key, cx).undo_widths,
                    window,
                    move |pressed, window, cx| on_press(pressed, window, cx),
                ))
                .into_any_element(),
        );
    }
    let keys: Vec<_> = to_page
        .iter()
        .map(|line| match line.ticket_order() {
            Some(order) => PageKey::Kept(order),
            None => PageKey::Said(line.words.clone()),
        })
        .collect();
    let to_page = keys
        .into_iter()
        .zip(kit::messages::lines(
            format!("{id}-page"),
            to_page,
            move |pressed, window, cx| on_press(pressed, window, cx),
        ))
        .map(|(key, element)| PageLine { key, element })
        .collect();
    let layer = if arranging {
        super::arrange::tile_layer(key, tile, (room.width, room.height), cx)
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
        .child(if arranging {
            pane.into_any_element()
        } else {
            gate(InputOwner::Tile(key.clone()), true, pane, cx)
        })
        .children(layer);
    // Named by its title, and by its id (`id:screen-tile-<grid>-<tile>-box`): two tiles of one
    // kind share a title.
    let tile_box = kit::target(tile_box, format!("tile {title}"));
    Drawn {
        element: kit::target(tile_box, kit::button::element_name(&part("box"))).into_any_element(),
        to_page,
    }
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
        // The warning mark is the title line's status (`render`): the words start at the text
        // edge, as every other state's do.
        Body::Missing { words, next } => div()
            .min_w_0()
            .flex()
            .flex_col()
            .child(missing_words(words))
            .children(next.map(|next| kit::text(Type::Body, c.muted, next)))
            .into_any_element(),
    }
}

/// What is missing, by name, at the empty state's place, its words at the text edge: the body of
/// a wrong reference, also for a part of a tile (an entry tile's tab whose entry no package
/// gives). Its warning mark is the title line's ([`View::warning`]).
pub(super) fn missing_words(words: impl Into<SharedString>) -> AnyElement {
    div()
        .min_w_0()
        .child(kit::text(Type::Body, colors().text, words.into()))
        .into_any_element()
}

/// The warning mark of a wrong reference at the title line's end: the warning icon, named by
/// what is missing (its accessible name and its hover), so it never stands for an icon alone.
fn missing_status(id: ElementId, words: SharedString) -> AnyElement {
    let c = colors();
    let status = div()
        .id(id)
        .flex_none()
        .role(gpui::Role::Status)
        .aria_label(words.clone())
        .child(kit::icon(icons::WARN, Type::Body, c.result.warning))
        .with_tooltip(words.clone());
    kit::target(status, format!("Warning: {words}")).into_any_element()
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

/// What a row's press and Enter do. The contract runs it only through [`gated`].
pub(super) type RowAct = std::rc::Rc<dyn Fn(&mut SplatRoot, &mut Window, &mut Context<SplatRoot>)>;

/// Whether a kind's control painted for grid `grid` may act at this event: the page plays (it is
/// not in Arrange, and not waiting for its file) and `grid` is the grid shown now
/// (`super::ground`, then `PageMode::at`). The Play twin of `arrange::acts_on`: a control keeps
/// the handler of the frame that painted it, so a press that comes after Arrange began, or after
/// another grid showed, and before the next frame, does nothing.
/// The contract's gate around a tile drawn in Play (see the module's **Handlers**): a press, a
/// release or a key under it goes on only while the page plays grid `grid` at that event. A key
/// it stops still reaches the page's own keys (`keys::key_down`), which take the mode at their
/// event, so Done, Escape and the grid keys work from a frame painted before the change.
#[derive(Clone)]
enum InputOwner {
    Tile(TileKey),
    Tab(tabs::Presentation),
}

impl InputOwner {
    fn current(&self, root: &mut SplatRoot, window: &Window, cx: &gpui::App) -> bool {
        let key = match self {
            Self::Tile(key) => key,
            Self::Tab(view) => view.key().tile_key(),
        };
        plays_on(root, window, cx, key.grid())
            && match self {
                Self::Tile(key) => root.app.screen.holds(key),
                Self::Tab(view) => view.is_current(root),
            }
    }

    fn on<E: ?Sized + 'static>(
        self,
        cx: &Context<SplatRoot>,
        act: impl Fn(&mut SplatRoot, &E, &mut Window, &mut Context<SplatRoot>) + 'static,
    ) -> impl Fn(&E, &mut Window, &mut gpui::App) + 'static {
        cx.listener(move |root, event, window, cx| {
            if self.current(root, window, cx) {
                act(root, event, window, cx);
            }
        })
    }

    fn row(self, act: RowAct) -> RowAct {
        std::rc::Rc::new(move |root, window, cx| {
            if self.current(root, window, cx) {
                act(root, window, cx);
            }
        })
    }
}

fn gate(
    owner: InputOwner,
    fill: bool,
    drawn: impl IntoElement,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let (down, up) = (owner.clone(), owner.clone());
    div()
        .w_full()
        .when(fill, |el| el.h_full())
        .capture_any_mouse_down(
            cx.listener(move |root, _: &gpui::MouseDownEvent, window, cx| {
                if !down.current(root, window, cx) {
                    cx.stop_propagation();
                }
            }),
        )
        .capture_any_mouse_up(
            cx.listener(move |root, _: &gpui::MouseUpEvent, window, cx| {
                if !up.current(root, window, cx) {
                    cx.stop_propagation();
                }
            }),
        )
        .capture_key_down(
            cx.listener(move |root, event: &gpui::KeyDownEvent, window, cx| {
                if !owner.current(root, window, cx) {
                    cx.stop_propagation();
                    super::key_down(root, event, window, cx);
                }
            }),
        )
        .child(drawn)
        .into_any_element()
}

pub(super) fn plays_on(
    root: &mut SplatRoot,
    window: &Window,
    cx: &gpui::App,
    grid: &GridId,
) -> bool {
    let on_page = root.app.page == crate::Page::Screen;
    let ground = super::ground(root, window, cx);
    let shown = ground.grid() == Some(grid);
    let mode = root.pages.screen.mode.at(&ground, &root.app.screen);
    on_page && shown && matches!(mode, crate::screen::Mode::Play)
}

/// The one way a kind's control gets a handler: `act` runs only while the page plays tile
/// `key`'s grid at the event ([`plays_on`]). A kind makes no listener of its own.
pub(super) fn on<E: ?Sized + 'static>(
    root: &SplatRoot,
    key: &TabKey,
    cx: &Context<SplatRoot>,
    act: impl Fn(&mut SplatRoot, &E, &mut Window, &mut Context<SplatRoot>) + 'static,
) -> impl Fn(&E, &mut Window, &mut gpui::App) + 'static {
    let bound = tabs::presentation(root, key).expect("rendering the selected body");
    InputOwner::Tab(bound).on(cx, act)
}

pub(super) fn on_act(
    root: &SplatRoot,
    key: &TabKey,
    cx: &Context<SplatRoot>,
    act: impl Fn(&mut SplatRoot, &mut Window, &mut Context<SplatRoot>) + 'static,
) -> impl Fn(&mut Window, &mut gpui::App) + 'static {
    let handler = on(root, key, cx, move |root, (): &(), window, cx| {
        act(root, window, cx)
    });
    move |window, cx| handler(&(), window, cx)
}

pub(super) fn on_tile<E: ?Sized + 'static>(
    key: &TileKey,
    cx: &Context<SplatRoot>,
    act: impl Fn(&mut SplatRoot, &E, &mut Window, &mut Context<SplatRoot>) + 'static,
) -> impl Fn(&E, &mut Window, &mut gpui::App) + 'static {
    InputOwner::Tile(key.clone()).on(cx, act)
}

pub(super) fn on_tile_act(
    key: &TileKey,
    cx: &Context<SplatRoot>,
    act: impl Fn(&mut SplatRoot, &mut Window, &mut Context<SplatRoot>) + 'static,
) -> impl Fn(&mut Window, &mut gpui::App) + 'static {
    let handler = on_tile(key, cx, move |root, (): &(), window, cx| {
        act(root, window, cx)
    });
    move |window, cx| handler(&(), window, cx)
}

/// The tile's rows, one for each row of `list`, each made from what `row` gives (by its place)
/// only while it is in view. Every row has one height: `height`, and in a narrow tile where any
/// row has a second act, that act's line under it too, so no row draws over the next. The chosen
/// row is the row with the keyboard ([`step_rows`]); each row is a Tab stop whose press and
/// Enter run its act. The rows' focus handles stay in the tile's state by identity
/// (`RowFocus`), and the keyboard follows `list` before it is drawn (`RowFocus::follow`). This and
/// [`picker`] are the only row helpers of a tile: a row a kind builds by hand (its own focus, its
/// own chosen look, its own press) is a review fault.
///
/// Each row hangs its side padding left of the body's edge, so its words start at the tile's
/// text edge (the title's); its fill and ring lie outside its content's box, and its ring takes
/// no room from it (`kit::Row::steady`), so the content does not move when the ring shows. A row
/// and its ring stop `XS` before the scroll lane at every size.
pub(super) fn rows(
    root: &mut SplatRoot,
    room: &Room,
    list: RowList,
    height: Pixels,
    row: impl Fn(
        &mut SplatRoot,
        usize,
        &RowControls,
        &mut Window,
        &mut Context<SplatRoot>,
    ) -> RowContent
    + 'static,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Body {
    let key = room.key.clone();
    let presentation = tabs::presentation(root, &key).expect("selected rows");
    let state = root.pages.screen.tab(&key, cx);
    let reveal = match state.row_focus.follow(&list, window, cx) {
        Follow::Stays => Reveal {
            held: state.row_focus.held(window, cx),
            moved: false,
        },
        Follow::Moved(at) => Reveal {
            held: Some(at),
            moved: true,
        },
        Follow::ToTile => {
            let tile = state.focus.clone();
            window.focus(&tile, cx);
            Reveal {
                held: None,
                moved: false,
            }
        }
    };
    let kept_room = state.row_focus.room.clone();
    let scroll = state.rows.clone();
    // Before the rows' list in paint order, so its prepaint takes the reveal in this frame: the
    // rows' room is known only once they are laid out.
    let revealer = {
        let scroll = scroll.clone();
        gpui::canvas(
            move |bounds, _, _| {
                if let Some(at) = reveal.at(&kept_room, bounds.size.height) {
                    scroll.scroll_to_item(at, gpui::ScrollStrategy::Nearest);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    };
    let name = key.element_name();
    // A narrow tile's second acts take a line under the words, in every row when any row has one.
    let under = (room.narrow() && list.any_aside).then_some(Density::Read.control() + XS);
    let slot = height + under.unwrap_or_default();
    let count = list.len();
    Body::Rows(Rows(
        div()
            .relative()
            .size_full()
            .child(revealer)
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
                        count,
                        cx.processor(move |root, range: std::ops::Range<usize>, window, cx| {
                            range
                                .filter_map(|at| {
                                    let handles = root
                                        .pages
                                        .screen
                                        .tab_if(&key)?
                                        .row_focus
                                        .handles
                                        .get(at)?
                                        .clone();
                                    // Every element id of the row is named by its item.
                                    let controls = RowControls {
                                        name: format!("{name}-{}", list.ids.get(at)?.words()),
                                        presentation: presentation.clone(),
                                        parts: *list.parts.get(at)?,
                                        link: handles.link.clone(),
                                        linked: std::cell::Cell::new(false),
                                    };
                                    let mut given = row(root, at, &controls, window, cx);
                                    given.act =
                                        InputOwner::Tab(presentation.clone()).row(given.act);
                                    if let Some(aside) = &mut given.aside {
                                        aside.act = InputOwner::Tab(presentation.clone())
                                            .row(aside.act.clone());
                                    }
                                    Some(row_element(
                                        &controls.name,
                                        (controls.parts, controls.linked.get()),
                                        given,
                                        &handles,
                                        (height, slot),
                                        under.is_some(),
                                        window,
                                        cx,
                                    ))
                                })
                                .collect::<Vec<_>>()
                        }),
                    )),
            )
            .into_any_element(),
        slot,
    ))
}

/// The tile's `count` rows of one `height` under a field that keeps the keyboard (the entry
/// tile's `+` search), shown with the row `chosen` chosen; a press runs a row's act, and the
/// field's own Up, Down and Enter choose and act. No row here takes the keyboard: the field's
/// search owns which row is chosen, so the rows' keyboard and identity ([`rows`]) are not
/// needed. The kind draws the returned list over its body.
pub(super) fn picker(
    root: &mut SplatRoot,
    key: &TileKey,
    count: usize,
    height: Pixels,
    chosen: Option<usize>,
    row: impl Fn(&mut SplatRoot, usize, &mut Window, &mut Context<SplatRoot>) -> RowContent + 'static,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let scroll = root.pages.screen.tile(key, cx).tabs.search_rows.clone();
    let name = format!("{}-{}", key.grid().0, key.tile().0);
    let key = key.clone();
    kit::uniform_column(
        ElementId::Name(format!("screen-rows-{name}").into()),
        &scroll,
        count,
        cx.processor(move |root, range: std::ops::Range<usize>, window, cx| {
            range
                .map(|at| {
                    let given = row(root, at, window, cx);
                    let act = InputOwner::Tile(key.clone()).row(given.act);
                    let content = div()
                        .id(ElementId::Name(format!("screen-row-{name}-{at}").into()))
                        .size_full()
                        .flex()
                        .items_center()
                        .child(given.content)
                        .when_some(given.hover, |content, hover| {
                            content.tooltip(kit::tooltip::tip(hover.into()))
                        });
                    kit::Row::new(
                        ElementId::Name(format!("screen-row-press-{name}-{at}").into()),
                        given.name,
                    )
                    .selected(chosen == Some(at))
                    .height(height)
                    .on_click(cx.listener(move |root, _, window, cx| act(root, window, cx)))
                    .child(content)
                    .into_any_element()
                })
                .collect::<Vec<_>>()
        }),
    )
    .into_any_element()
}

/// One row, `slot` tall: the row and its ring (`height`) around the content and the act's
/// button, then the second act outside the ring, beside it or (`under`) under the words. Only the
/// parts the row declared are drawn, and each declared part has its focus target in the row:
/// its control, or an empty target when the kind did not give it (`linked`: the kind made the
/// link). Every control's press is its own from mouse down (`own_press`).
#[allow(
    clippy::too_many_arguments,
    reason = "the parts of one row, from `rows` alone"
)]
fn row_element(
    item: &str,
    (parts, linked): (RowParts, bool),
    given: RowContent,
    handles: &RowHandles,
    (height, slot): (Pixels, Pixels),
    under: bool,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    debug_assert_eq!(
        parts.act,
        given.act_words.is_some(),
        "act words as declared"
    );
    debug_assert_eq!(
        parts.aside,
        given.aside.is_some(),
        "a second act as declared"
    );
    let act = given.act.clone();
    let content = div()
        .id(ElementId::Name(format!("screen-row-{item}").into()))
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
        ElementId::Name(format!("screen-row-press-{item}").into()),
        given.name,
    )
    .steady()
    .focus_handle(&handles.row)
    .selected(handles.row.is_focused(window))
    .height(height)
    .on_click(cx.listener(move |root, _, window, cx| act(root, window, cx)))
    .child(content);
    match given.act_words.filter(|_| parts.act) {
        // The row's own act, as words: its press is the button's own.
        Some(words) => {
            row = row.child(own_press(
                kit::Button::quiet(
                    ElementId::Name(format!("screen-row-act-{item}").into()),
                    words,
                )
                .focus_handle(&handles.act)
                .density(Density::Read),
                given.act.clone(),
                cx,
            ));
        }
        None if parts.act => row = row.child(stand_in_target(&handles.act)),
        None => {}
    }
    if parts.link && !linked {
        row = row.child(stand_in_target(&handles.link));
    }
    // Every row stops `XS` before the scroll lane, so its ring never touches the scroll bar; it
    // is `slot` tall, as every row of the tile is.
    let line = div().w_full().h(slot).pr(XS);
    let Some(aside) = given.aside.filter(|_| parts.aside) else {
        return line
            .child(row)
            .when(parts.aside, |line| {
                line.child(stand_in_target(&handles.aside))
            })
            .into_any_element();
    };
    let (keyed, key) = (aside.act.clone(), aside.key);
    let button = kit::Button::quiet(
        ElementId::Name(format!("screen-row-aside-{item}").into()),
        aside.label,
    )
    .name(aside.name)
    .focus_handle(&handles.aside)
    .density(Density::Read);
    // Under the words, it starts at their edge (`line_start`).
    let button = own_press(
        if under { button.line_start() } else { button },
        aside.act,
        cx,
    );
    let keys = cx.listener(move |root, event: &gpui::KeyDownEvent, window, cx| {
        let keystroke = &event.keystroke;
        if keystroke.key == key && !keystroke.modifiers.modified() {
            cx.stop_propagation();
            keyed(root, window, cx);
            cx.notify();
        }
    });
    if under {
        // Under the words, at their edge: the row's padding, less the button's own.
        line.flex()
            .flex_col()
            .on_key_down(keys)
            .child(row)
            .child(
                div()
                    .flex_1()
                    .pl(kit::list::STEADY_INSET)
                    .flex()
                    .items_start()
                    .child(button),
            )
            .into_any_element()
    } else {
        line.flex()
            .flex_row()
            .items_center()
            .gap(XS)
            .on_key_down(keys)
            .child(div().flex_1().min_w_0().child(row))
            .child(div().flex_none().child(button))
            .into_any_element()
    }
}

/// Up (`step` -1) or Down (1) in tile `key`'s rows: the keyboard goes to the row before or
/// after the one that has it (from the tile itself, the first or the last), and that row comes
/// into view. False when the tile has no rows.
pub(super) fn step_rows(
    root: &mut SplatRoot,
    key: &TabKey,
    step: isize,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let state = root.pages.screen.tab(key, cx);
    let count = state.row_focus.handles.len();
    if count == 0 {
        return false;
    }
    let next = match state.row_focus.held(window, cx) {
        Some(at) => (at as isize + step).clamp(0, count as isize - 1) as usize,
        None if step > 0 => 0,
        None => count - 1,
    };
    state
        .rows
        .scroll_to_item(next, gpui::ScrollStrategy::Nearest);
    let focus = state.row_focus.handles[next].row.clone();
    window.focus(&focus, cx);
    true
}

use kit::WithTooltip as _;

/// A tile's title on one line: a kind's name in the title's capitals, the DM's words as they
/// wrote them (`NPCs`). Every place that draws a tile's title draws it here.
pub(super) fn title_words(title: &crate::screen::Title, color: gpui::Hsla) -> gpui::Div {
    match title {
        crate::screen::Title::Kind(words) => kit::text::one_line(Type::Label, color, words.clone()),
        crate::screen::Title::Words(words) => {
            kit::text::as_written(Type::Label, color, words.clone()).truncate()
        }
    }
}

/// The tile's footer lines in their one order: the DM screen file's own result of this tile's
/// act, with its Undo, then the lines the kind's data owner issued (`tiles::footer`); and the one
/// press handler of them all, wherever a line is drawn (`FooterShape::split`). Presses come back
/// to their owners: the file's Undo to the DM screen, the others to the kind (`tiles::press`),
/// each by ticket.
fn footer(
    root: &mut SplatRoot,
    key: &TileKey,
    active: Option<(TabKey, &Kind)>,
    presentation: Option<tabs::Presentation>,
    cx: &mut Context<SplatRoot>,
) -> (
    Vec<crate::design::outcome::plain::PlainLine<TileAct>>,
    kit::messages::OnPress<TileAct>,
) {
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
    if let Some((tab, kind)) = &active {
        root.app.screen.tab_refusal(tab, &mut lines.messages);
        tiles::footer(root, tab, kind, &frame, &mut lines, cx);
    }
    let plain = lines.messages.into_plain();
    let active = active.map(|(tab, kind)| (tab, kind.clone()));
    let on_press = cx.listener(
        move |root, pressed: &kit::messages::Pressed<TileAct>, window, cx| {
            if let Some(press) = pressed.take() {
                if press.id == TileAct::Screen {
                    if let Some(ticket) = press.ticket {
                        super::undo(root, ticket, window, cx);
                    }
                } else if let Some((key, kind)) = &active
                    && presentation.as_ref().is_some_and(|p| p.is_current(root))
                {
                    tiles::press(root, key, kind, press, cx);
                }
                cx.notify();
            }
        },
    );
    (plain, std::rc::Rc::new(on_press))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::Seed;
    use crate::gui::harness::Shell;

    const ROW: RowParts = RowParts {
        act: false,
        link: false,
        aside: false,
    };
    const LINKED: RowParts = RowParts {
        act: false,
        link: true,
        aside: false,
    };

    fn list(rows: &[(&str, RowParts)]) -> RowList {
        RowList::new(rows.iter().map(|(key, parts)| (key.to_string(), *parts)))
    }

    /// The rows' keyboard at a change of the rows, decided before they are drawn: it stays on its
    /// part of its item wherever the item moved, and goes to the tile when the item is gone or no
    /// longer has that part. Equal keys get distinct identities, all new when their count
    /// changes. An unchanged list does no work, and no rows let the state go once.
    #[test]
    fn the_keyboard_follows_the_rows_item() {
        let mut shell = Shell::new("tile-row-focus", Seed::Campaign);
        shell.update(|_, window, cx| {
            let mut rows = RowFocus::default();
            let first = list(&[("a", ROW), ("b", LINKED), ("c", ROW)]);
            assert_eq!(rows.follow(&first, window, cx), Follow::Stays);
            let b = rows.handles[1].clone();
            window.focus(&b.link, cx);
            assert_eq!(rows.held(window, cx), Some(1));
            // The same list: nothing is made again.
            assert_eq!(rows.follow(&first, window, cx), Follow::Stays);
            assert_eq!(rows.handles[1].link, b.link);
            // `a` goes: `b`'s link keeps the keyboard, now in row 0.
            let moved = list(&[("b", LINKED), ("c", ROW)]);
            assert_eq!(rows.follow(&moved, window, cx), Follow::Moved(0));
            assert_eq!(rows.handles[0].link, b.link, "the item keeps its handles");
            assert_eq!(rows.held(window, cx), Some(0));
            // `b` is there, but its name is no longer a link: the tile takes the keyboard.
            let plain = list(&[("b", ROW), ("c", ROW)]);
            assert_eq!(rows.follow(&plain, window, cx), Follow::ToTile);
            // `b` goes while its row has the keyboard: the tile takes it.
            window.focus(&rows.handles[0].row, cx);
            assert_eq!(
                rows.follow(&list(&[("c", ROW)]), window, cx),
                Follow::ToTile
            );
            // Two equal keys are two identities; when the first goes, the second is new too.
            let twins = list(&[("x", ROW), ("x", ROW)]);
            assert_ne!(twins.ids[0], twins.ids[1]);
            assert_eq!(rows.follow(&twins, window, cx), Follow::Stays);
            window.focus(&rows.handles[1].row, cx);
            assert_eq!(
                rows.follow(&list(&[("x", ROW)]), window, cx),
                Follow::ToTile
            );
            // A long list: a look reads the rows once for each move of the focus, and a look
            // with no change reads none.
            let long = RowList::new((0..5_000).map(|n| (format!("r{n}"), ROW)));
            assert_eq!(rows.follow(&long, window, cx), Follow::Stays);
            window.focus(&rows.handles[4_999].row, cx);
            let reads = || HELD_READS.with(std::cell::Cell::get);
            let before = reads();
            assert_eq!(rows.held(window, cx), Some(4_999));
            assert_eq!(reads() - before, 5_000, "the focus moved: one look");
            let before = reads();
            for _ in 0..3 {
                assert_eq!(rows.held(window, cx), Some(4_999));
            }
            assert_eq!(reads() - before, 0, "no change: no row is read");
            window.focus(&rows.handles[7].act, cx);
            assert_eq!(
                rows.held(window, cx),
                Some(7),
                "a move of the focus is seen"
            );
            // No rows, with a row holding the keyboard: the state goes once.
            window.focus(&rows.handles[0].row, cx);
            let before = CLEARED.with(|cleared| cleared.get());
            assert!(rows.clear(window, cx), "a row had the keyboard");
            assert!(rows.handles.is_empty() && rows.list.is_none());
            assert!(
                !rows.clear(window, cx),
                "a second frame with no rows does nothing"
            );
            assert_eq!(
                CLEARED.with(|cleared| cleared.get()) - before,
                1,
                "the rows' state goes once across two frames with no rows"
            );
        });
    }
}
