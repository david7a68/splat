//! The tile contract: one owner draws every tile, and each kind gives it only its [`View`].
//!
//! - **Title line.** One `Read` row: the title in `Label` at the tile's text edge (muted, or in
//!   the text colour while the tile holds the keyboard): a kind's name in capitals, the DM's
//!   words as written (`screen::Title`), cut with `…` and whole in hover and its
//!   accessible name; then the kind's actions at its end. Under it a hairline, or the accent rule
//!   while the tile holds the keyboard, in one slot, so nothing changes size.
//! - **Body.** The body scrolls inside the tile. Results go to the DM screen footer.
//! - **View state.** A kind keeps only view state in its tile's state (`tiles::Kept`): what lives
//!   while the tile lives (a scroll place, a caret), caches keyed by revisions, and values that
//!   name something in the tile's data, which are [`Stamped`] with what they were made from and
//!   read as empty once that changed. The types hold the kinds to it: each kept state is
//!   declared with [`view_state!`](crate::view_state), and only a type with a [`ViewState`]
//!   impl fits in one.
//! - **Nothing to show, or a wrong reference.** [`Body::Empty`] and [`Body::Missing`] stand at
//!   the empty state's place; every other tile works.
//! - **Rows.** A tile's list is made only by [`rows`]: its rows are built only while in view,
//!   and the chosen row is the row with the keyboard (Up and Down move the keyboard and bring
//!   the row into view; Enter and a press are the row's own), so no index can point at another
//!   row than the one that acts. Each row has an identity its kind gives ([`RowId`]): the
//!   keyboard stays with the item when rows come and go, and goes back to the tile when its item
//!   is gone. A row a kind builds by hand is a review fault.
//! - **Arrange.** The title line holds layout controls. The body shows the same data without
//!   the editors, actions or Tab stops. The pointer moves the box.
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
use crate::gui::theme::{self, Density, S, Type, TypeFace, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{GridId, Kind, Rect, TabKey, Tile, TileKey};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, Styled, Window, div, prelude::*, px,
};

/// What a kind gives its tile.
pub(super) struct View {
    /// Its own actions at the title line's end: icon buttons or a short status.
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

/// An action on a result line issued by a tab's data owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TileAct {
    #[cfg(test)]
    Undo,
    Tracker(crate::trackers::view::TrackerPress),
    /// A press of the party's rests' line (`crate::rests`).
    Rest(crate::rests::RestPress),
}

/// What a tab sends to the page footer: only lines its data's owner issued. A kept result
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
    /// was made from (a composition in an editor, `tiles::poll_editor`).
    pub fn parts(&self) -> (&S, &T) {
        (&self.stamp, &self.value)
    }

    /// The value to change, while `now` is what it was made from.
    pub fn get_mut(&mut self, now: &S) -> Option<&mut T> {
        (self.stamp == *now).then_some(&mut self.value)
    }
}

/// A type a tile kind may keep from frame to frame (`tiles::Kept`, each kind's `Kept`, the tab
/// strip's state): a handle that lives while the tile lives, a cache keyed by revisions, or a
/// [`Stamped`] value. Each impl names its type whole, with what its value holds, not only its
/// wrapper: a cache or a stamp of a chosen index (`Option<Revised<usize>>`) has none. An index,
/// a reference into the tile's data, a result, an Undo, a draft or a message of a kind's own has
/// none either.
///
/// An impl by hand is the list of allowed types: the design lint counts each file's
/// (`hand-view-state` in `src/design/lint_allowlist.txt`), so a new one is a reviewed decision.
/// A kept state declared with [`view_state!`](crate::view_state) gets its impl from the macro,
/// after each of its fields was checked.
pub trait ViewState {}

/// Declares a tile kind's kept state: the struct, a check at compile time that each field's type
/// is [`ViewState`], and the struct's own impl, so it fits in the kept state that holds it.
///
/// A field of a type with no impl does not compile (its twin below compiles and differs only in
/// the field's type):
///
/// ```compile_fail
/// splat::view_state! {
///     struct Kept {
///         chosen: Option<splat::ownership::Revised<usize>>, // <- a chosen index
///     }
/// }
/// ```
///
/// ```
/// splat::view_state! {
///     struct Kept {
///         scroll: gpui::ScrollHandle,
///     }
/// }
/// ```
#[doc(hidden)]
#[macro_export]
macro_rules! view_state {
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident {
            $(
                $(#[$field_meta:meta])*
                $field_vis:vis $field:ident: $ty:ty
            ),* $(,)?
        }
    ) => {
        $(#[$meta])*
        $vis struct $name {
            $(
                $(#[$field_meta])*
                $field_vis $field: $ty,
            )*
        }
        const _: () = {
            const fn view_state<T: $crate::tile_state::ViewState>() {}
            $(view_state::<$ty>();)*
        };
        impl $crate::tile_state::ViewState for $name {}
    };
}

// The view state that more than one kind keeps; a kind's own is beside its type.
/// The encounters' rows, by the revision of what they were laid from.
impl ViewState for crate::design::memo::Memo<crate::design::memo::Revision, RowList> {}
/// The tab strip's scroll.
impl ViewState for gpui::ScrollHandle {}
/// The tab strip's measure.
impl ViewState for std::rc::Rc<std::cell::Cell<Pixels>> {}
/// The tab strip's stamped reveal: the tabs and the tab it brought into view, and where.
impl ViewState for Option<(crate::screen::Tabs, crate::screen::TabId, i32)> {}
/// The entry picker's rows' scroll.
impl ViewState for gpui::UniformListScrollHandle {}

/// A tile's body.
pub(super) enum Body {
    /// The kind's content, in the tile's scroll.
    Content(AnyElement),
    /// The kind's rows, which scroll by themselves: only [`rows`] makes it.
    Rows(Rows),
    /// The kind's content, which fills the tile's body and scrolls inside itself (Lookup, with
    /// its own search and reader; the entry tile, with its tabs over its Reader): the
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
    pub arranging: bool,
    /// The tile's box.
    pub width: Pixels,
    pub height: Pixels,
    /// The space below this tile's title, controls and gap.
    pub body_height: Pixels,
    /// The width the title line leaves for the kind's actions.
    pub actions: Pixels,
    pub compact_entry: bool,
}

impl Room {
    pub fn preview(&self, words: &str) -> AnyElement {
        kit::TileProse::preview(words, self.content_width(), self.height)
    }

    /// The width the body gives its content: the tile less its scroll bar's lane.
    pub fn content_width(&self) -> Pixels {
        self.width - theme::SCROLL_BAR_WIDTH
    }

    /// Too narrow for a row's second act beside its words: it goes under them.
    pub fn narrow(&self) -> bool {
        self.content_width() < NARROW_ROW
    }

    /// An action beside a row needs its own line when the tile is narrow.
    pub fn aside_height(&self) -> Option<Pixels> {
        self.narrow().then_some(Density::Read.control() + XS)
    }
}

/// A line for the page footer, with its owner's press handler: a kept result, by its order, or
/// an owner's answer, by its words (`said`). Two tabs that offer one owner's acts give the same
/// line, and the page shows it once.
pub(super) struct PageLine {
    pub order: Option<crate::design::ResultOrder>,
    pub said: Option<String>,
    pub element: AnyElement,
}

/// A row narrower than this puts its second act under its words.
const NARROW_ROW: Pixels = px(320.0);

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
/// before it is drawn ([`RowList`]): its button ([`RowButton`]), its link
/// ([`RowControls::link`]), its second act ([`Aside`]). The contract decides the keyboard and the
/// rows' height from these, and draws a part only when its row declared it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RowParts {
    pub act: bool,
    pub link: bool,
    /// How many acts stand beside the row, at most [`ASIDES`].
    pub asides: u8,
    /// The row has a menu ([`RowMenu`]).
    pub menu: bool,
}

/// The most acts a row has beside it.
pub(crate) const ASIDES: usize = 2;

impl RowParts {
    fn has(self, part: RowPart) -> bool {
        match part {
            RowPart::Row => true,
            RowPart::Act => self.act,
            RowPart::Link => self.link,
            RowPart::Aside(at) => at < self.asides,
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
    /// Rows measured separately keep all controls inside the ring.
    spans: Option<Vec<(f32, f32)>>,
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
        Self::build(items, None)
    }

    /// Each secondary action fits inside its row. A menu replaces the
    /// button in narrow rows, but its key still invokes the same act.
    pub fn inside<K: Into<SharedString>>(
        items: impl IntoIterator<Item = (K, RowParts, Pixels)>,
    ) -> Self {
        let mut top = 0.;
        let (items, spans): (Vec<_>, Vec<_>) = items
            .into_iter()
            .map(|(key, parts, height)| {
                let start = top;
                top += f32::from(height);
                ((key, parts), (start, top))
            })
            .unzip();
        Self::build(items, Some(spans))
    }

    fn height_at(&self, at: usize, uniform: Pixels) -> Pixels {
        self.spans.as_ref().map_or(uniform, |spans| {
            let (top, bottom) = spans[at];
            px(bottom - top)
        })
    }

    fn reveal(&self, scroll: &gpui::UniformListScrollHandle, at: usize) {
        if let Some(spans) = &self.spans {
            let (top, bottom) = spans[at];
            let handle = scroll.0.borrow().base_handle.clone();
            let mut offset = handle.offset();
            offset.y = offset
                .y
                .max(-px(top))
                .min(handle.bounds().size.height - px(bottom));
            handle.set_offset(offset);
        } else {
            scroll.scroll_to_item(at, gpui::ScrollStrategy::Nearest);
        }
    }

    fn build<K: Into<SharedString>>(
        items: impl IntoIterator<Item = (K, RowParts)>,
        spans: Option<Vec<(f32, f32)>>,
    ) -> Self {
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
                spans,
                any_aside: items.iter().any(|(_, parts)| parts.asides > 0),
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
    asides: [gpui::FocusHandle; ASIDES],
}

impl RowHandles {
    fn new(cx: &mut Context<SplatRoot>) -> Self {
        Self {
            row: cx.focus_handle().tab_stop(true),
            act: cx.focus_handle().tab_stop(true),
            link: cx.focus_handle().tab_stop(true),
            asides: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
        }
    }

    /// The part of the row that has the keyboard: the row, or which control in it.
    fn held_part(&self, window: &Window) -> Option<RowPart> {
        [
            (RowPart::Row, &self.row),
            (RowPart::Act, &self.act),
            (RowPart::Link, &self.link),
        ]
        .into_iter()
        .chain(
            self.asides
                .iter()
                .enumerate()
                .map(|(at, focus)| (RowPart::Aside(at as u8), focus)),
        )
        .find_map(|(part, focus)| focus.is_focused(window).then_some(part))
    }
}

/// A part of a row that can have the keyboard: the row, or a control the contract made in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowPart {
    Row,
    Act,
    Link,
    /// An act beside the row, by its place.
    Aside(u8),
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
    /// The row itself has focus. Its buttons and links have their own hints.
    pub focused: bool,
    /// `<tile>-<row id>`: the part of every element id of the row.
    name: String,
    /// The tile's grid: the row's link acts only while the page plays it ([`gated`]).
    presentation: Option<tabs::Presentation>,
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
    /// The row's link: `to` where it goes when it names an object (its card, `kit::link_card`),
    /// `None` for an act's link.
    pub fn link(
        &self,
        words: impl Into<SharedString>,
        to: Option<crate::lookup::card::Destination>,
        act: RowAct,
        cx: &mut Context<SplatRoot>,
    ) -> Option<AnyElement> {
        debug_assert!(self.parts.link, "a link its row did not declare");
        let presentation = self.presentation.clone()?;
        self.parts.link.then(|| {
            self.linked.set(true);
            own_press(
                // A row has one height: a long name is cut with `…`, never wrapped.
                kit::Link::object(
                    ElementId::Name(format!("screen-row-link-{}", self.name).into()),
                    words,
                    to,
                )
                .cut()
                .keyboard(self.link.clone(), None, None),
                InputOwner::Tab(presentation).row(act),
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

impl InRow for kit::IconButton {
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
    own_press_as(control, act, cx, std::convert::identity)
}

fn own_press_as<C: InRow, E: IntoElement>(
    control: C,
    act: RowAct,
    cx: &mut Context<SplatRoot>,
    draw: impl FnOnce(C) -> E,
) -> gpui::Div {
    div()
        .flex()
        .min_w_0()
        .map(kit::row_control)
        .child(draw(control.pressed(cx.listener(
            move |root, _, window, cx| {
                cx.stop_propagation();
                act(root, window, cx);
                cx.notify();
            },
        ))))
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
/// when the rows' room changed (the tile or the window was resized).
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
    /// No rows now (the kind shows its empty state): the rows' state goes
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

    /// The row and the act beside it that has the keyboard, by their places.
    #[cfg(test)]
    pub(crate) fn handles_focused_aside(&self, window: &Window) -> Option<(usize, usize)> {
        self.handles.iter().enumerate().find_map(|(row, handles)| {
            handles
                .asides
                .iter()
                .position(|focus| focus.is_focused(window))
                .map(|at| (row, at))
        })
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

/// Keep one whole control under the title. Only the shortest rows need part of the
/// gap below them. Their neighbours stay put, including the next row's frame in Arrange.
fn body_min(arranging: bool) -> Pixels {
    if arranging {
        theme::MIN_TARGET
    } else {
        Density::Read.control() + theme::HAIRLINE_WIDTH
    }
}

pub(super) fn height(saved: f32, arranging: bool) -> f32 {
    let minimum = Density::Read.row() + theme::UNDERLINE_WIDTH + body_min(arranging);
    saved.max(f32::from(minimum))
}

/// Draw `tile` in its box `rect`, with text wrapped to `reading`. In Arrange the
/// frame and its move and resize targets stay on the grid even for a wide tile.
pub(super) fn render(
    root: &mut SplatRoot,
    key: &TileKey,
    tile: &Tile,
    (rect, reading): (Rect, Rect),
    (number, has_lookup, swaps, headings): (
        usize,
        bool,
        Option<&std::rc::Rc<super::Swaps>>,
        &std::collections::HashMap<&str, usize>,
    ),
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let selected = super::selected(root, key, tile).map(|selected| selected.tab());
    let active = selected.map(|tab| (key.tab_key(tab), tab.kind()));
    let arranging = swaps.is_some();
    let revision = root.app.screen.revision();
    let state = root.pages.screen.tile(key, cx);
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
    let title = if tile.tabs().has_strip() {
        tile.title()
    } else {
        selected.map_or_else(|| tile.title(), |tab| super::live_title(root, tab.kind()))
    };
    let width = px(rect.width);
    let has_strip = tile.tabs().has_strip();
    let title_room = width - theme::SCROLL_BAR_WIDTH;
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
    let header_width = if has_strip {
        tabs::preferred_width(tile.tabs(), window) + (kit::IconButton::SIZE + S) * 4.0
    } else {
        title_width + (kit::IconButton::SIZE + S) * 3.0
    };
    let (settings_button, settings_room) = active
        .as_ref()
        .filter(|(_, kind)| {
            !arranging
                && !root.app.screen.temporary()
                && matches!(kind, Kind::Section(_))
                && (!has_strip
                    || title_room
                        >= tabs::minimum_width()
                            + kit::IconButton::SIZE * 4.
                            + tabs::marks_width(tile.tabs()))
        })
        .map_or((None, px(0.0)), |(tab, _)| {
            (
                Some(super::settings::section_button(root, tab, cx)),
                kit::IconButton::SIZE + S,
            )
        });
    let compact = title_room < tabs::minimum_width() + (kit::IconButton::SIZE + S) * 5.0;
    let compact_entry =
        compact && has_strip && !arranging && matches!(active, Some((_, Kind::Entry(_))));
    let picker = (!arranging)
        .then(|| tiles::entries::picker(root, key, cx))
        .flatten();
    let searching = picker.is_some();
    let (tab_header, overlay) = if let Some((field, results)) = picker {
        (Some(field), results)
    } else if has_strip {
        (
            Some(tabs::strip(
                root,
                key,
                tile.tabs(),
                selected.map(|tab| tab.id()),
                (
                    title_room - kit::IconButton::SIZE - S - settings_room,
                    arranging,
                ),
                window,
                cx,
            )),
            None,
        )
    } else {
        (None, None)
    };
    let height = px(rect.height);
    let actions_room =
        (title_room - title_width - (kit::IconButton::SIZE + S) * 2. - settings_room - S)
            .max(px(0.));
    // A two-column Party tile can have just enough title space for its two controls.
    let second_line = !arranging
        && !searching
        && matches!(active, Some((_, Kind::Party)))
        && actions_room < theme::MIN_TARGET + S * 2.
        && height
            >= Density::Read.row()
                + theme::UNDERLINE_WIDTH
                + Type::Small.line_px()
                + body_min(false);
    let extra = if second_line {
        Type::Small.line_px()
    } else {
        px(0.)
    };
    let body_room = height - Density::Read.row() - theme::UNDERLINE_WIDTH - extra;
    let gap = (body_room - body_min(arranging)).clamp(px(0.0), S);
    let mut controls = Vec::new();
    let mut view = if let Some((tab, kind)) = &active {
        let room = Room {
            key: tab.clone(),
            arranging,
            compact_entry,
            width: px(reading.width),
            body_height: body_room - gap,
            height: if arranging {
                height.min(window.viewport_size().height)
            } else {
                height
            },
            actions: if second_line {
                title_room
            } else {
                actions_room
            },
        };
        let view = tiles::view(root, kind, &room, window, cx);
        if !arranging
            && !matches!(view.body, Body::Rows(_))
            && root.pages.screen.tab(tab, cx).row_focus.clear(window, cx)
        {
            window.focus(&focus, cx);
        }
        view
    } else {
        View::body(Body::Empty {
            words: "No tabs.".into(),
            action: (!arranging && !searching)
                .then(|| tabs::add_menu(key, tile, has_lookup, false, cx)),
        })
    };
    if let Some(swaps) = swaps {
        view.actions = super::arrange::tile_actions(
            swaps,
            (key, tile),
            active.as_ref(),
            has_lookup,
            title_room < (kit::IconButton::SIZE + XS) * 5.,
            cx,
        );
        if let Body::Empty { action, .. } = &mut view.body {
            *action = None;
        }
    } else if searching {
        // The picker owns the strip until it closes. Leaving the previous tab's
        // controls here can squeeze all the typed words out of a narrow field.
        view.actions.clear();
    } else if !root.app.screen.temporary() {
        if let Some((tab, kind)) = &active {
            let title = super::live_title(root, kind);
            let (menu, overflow) =
                tabs::tab_actions(root, tab, title.words(), tile.tabs(), compact, cx);
            if let Some(button) = settings_button {
                controls.push((button, false));
            }
            controls.push((menu, overflow));
            controls.push((tabs::add_menu(key, tile, has_lookup, false, cx), false));
        } else {
            // An empty tile needs no mode switch to remove. A newly populated
            // tile must never inherit the old frame's Remove action.
            let target = key.clone();
            let remove = kit::IconButton::new(
                ElementId::Name(format!("screen-remove-empty-{}", key.tile().0).into()),
                icons::REMOVE,
                "Remove empty tile",
            )
            .on_click(on_tile(key, cx, move |root, _, _, cx| {
                if root.app.screen.revision() == revision
                    && let Some(held) = root.app.screen.hold(target.clone())
                    && held.was().tabs().as_slice().is_empty()
                {
                    let _ = root.app.screen.commit(held, crate::screen::OnTile::Remove);
                    cx.notify();
                }
            }));
            controls.push((remove.into_any_element(), true));
        }
    }
    let name = format!("screen-tile-{}-{}", key.grid().0, key.tile().0);
    let part = |part: &str| ElementId::Name(format!("{name}-{part}").into());
    // A wrong reference's warning mark is the title line's first status, from the view's
    // warning or the missing body's words: one mark, drawn here only.
    let warning = view.warning.clone().or_else(|| match &view.body {
        Body::Missing { words, .. } => Some(words.clone()),
        _ => None,
    });
    let mark = warning
        .filter(|_| !searching)
        .map(|words| missing_status(part("missing"), words));
    let heading = match tab_header {
        Some(header) => header,
        None => {
            // On a two-column tile the title can shrink to a second ellipsis
            // beside the swap menu. Keep the count above the action labels.
            let compact = match &active {
                Some((_, Kind::QuickActions(_))) if !arranging && title_room < header_width => {
                    // The two tab controls keep their room even while quiet.
                    let available = title_room - kit::IconButton::SIZE * controls.len() as f32;
                    let short =
                        if kit::measure::width(window, Type::Label, "ACTIONS") + S <= available {
                            "Actions"
                        } else {
                            "Quick"
                        };
                    Some(crate::screen::Title::Kind(short.to_owned()))
                }
                Some((_, Kind::QuickActions(quick))) if arranging && title_room < header_width => {
                    let count = quick.held().as_slice().len();
                    let words = if count == 1 {
                        "1 action".to_owned()
                    } else {
                        format!("{count} actions")
                    };
                    let controls = (kit::IconButton::SIZE + XS) * view.actions.len() as f32;
                    let fits = kit::measure::width(window, Type::Label, &words.to_uppercase())
                        + controls
                        <= title_room;
                    Some(crate::screen::Title::Kind(if fits {
                        words
                    } else {
                        count.to_string()
                    }))
                }
                _ => None,
            };
            let compact = match &active {
                Some((_, Kind::Lookup)) if root.app.lookup.tracker_view() => {
                    Some(crate::screen::Title::Kind("Trackers".into()))
                }
                Some((_, Kind::Section(section)))
                    if matches!(&section.target, crate::screen::Target::Note(_))
                        || headings
                            .get(section.heading.as_str())
                            .copied()
                            .unwrap_or_default()
                            > 1 =>
                {
                    let source = match &section.target {
                        crate::screen::Target::ThisSession => "This session",
                        crate::screen::Target::Note(path) => {
                            let file = path.rsplit('/').next().unwrap_or(path);
                            file.strip_suffix(".md").unwrap_or(file)
                        }
                    };
                    Some(crate::screen::Title::Words(format!("{title} · {source}")))
                }
                _ => compact,
            };
            let caption = div()
                .id(part("title-words"))
                .w_full()
                .child(title_words(
                    compact.as_ref().unwrap_or(&title),
                    if focused { c.text } else { c.muted },
                ))
                .with_tooltip(if arranging {
                    active
                        .as_ref()
                        .and_then(|(_, kind)| kind.summary())
                        .map_or_else(
                            || title.to_string(),
                            |summary| {
                                if compact.is_some() {
                                    format!("{title} · {summary}")
                                } else {
                                    summary
                                }
                            },
                        )
                } else {
                    let words = selected
                        .and_then(|tab| super::source_name(root, tab.kind()))
                        .map_or_else(|| title.to_string(), |source| format!("{title} · {source}"));
                    if number <= 9 {
                        format!("{words} · Alt+{number}")
                    } else {
                        words
                    }
                });
            if let Some(tab) = selected {
                let name = title.to_string();
                let full = super::source_name(root, tab.kind())
                    .map_or_else(|| name.clone(), |source| format!("{name} · {source}"));
                kit::target(
                    caption
                        .role(gpui::Role::Tab)
                        .aria_label(full)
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
        let actions = kit::flex_row()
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
    // Reserve the same space while the layout controls are quiet. The title and the tile's
    // everyday actions stay put as the pointer and the keyboard move between tiles.
    let controls: Vec<AnyElement> = controls
        .into_iter()
        .map(|(control, always)| {
            if focused || always {
                return control;
            }
            div()
                .flex_none()
                .opacity(0.)
                .group_hover(SharedString::from(name.clone()), |style| style.opacity(1.))
                .child(control)
                .into_any_element()
        })
        .collect();
    let title_gap = if compact
        || title_room < title_width + (kit::IconButton::SIZE + S) * 3.0 + settings_room
    {
        px(0.0)
    } else {
        S
    };
    let mut actions = actions;
    let below = if second_line { actions.take() } else { None };
    let title_line = kit::h_flex()
        .gap(title_gap)
        .h(Density::Read.row())
        .flex_none()
        .pr(theme::SCROLL_BAR_WIDTH)
        .children(
            (number <= 9
                && (window.modifiers().alt || (arranging && title_room >= theme::MIN_TARGET * 6.)))
                .then(|| {
                    kit::target(
                        div()
                            .pr(XS)
                            .child(kit::text(Type::Small, c.muted, number.to_string())),
                        format!("Tile number {number}"),
                    )
                }),
        )
        .child(div().flex_1().min_w_0().child(heading))
        .children(actions)
        .children(controls)
        .children(mark);
    // The rule under the title line: a hairline, or the accent while the tile holds the
    // keyboard, in one slot of the accent's width.
    let rule = kit::v_flex()
        .h(theme::UNDERLINE_WIDTH)
        .w_full()
        .flex_none()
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
    let header = kit::v_flex()
        .child(title_line)
        .children(below)
        .child(rule)
        .child(kit::gap(gap));
    let mut pane = kit::Pane::new(pane_id(&key.grid().0, &key.tile().0))
        .flush()
        .header(header);
    let find = active
        .as_ref()
        .filter(|(_, kind)| {
            !arranging && matches!(kind, Kind::CurrentScene | Kind::Section(_) | Kind::Entry(_))
        })
        .map(|(tab, _)| root.pages.screen.tab(tab, cx).find.clone());
    if let Some(handle) = &find {
        pane = pane.find(handle, "Find in tile");
    }
    let scroll = active
        .as_ref()
        .filter(|_| !arranging)
        .map(|(tab, _)| root.pages.screen.tab(tab, cx).body.clone());
    let (content, scroll) = match view.body {
        Body::Rows(Rows {
            rows,
            slot,
            foot,
            handle,
        }) => {
            let rows = div()
                .relative()
                .size_full()
                .child(rows)
                .child(kit::scroll::foot_rule(&handle));
            // The foot shows while the tile keeps one row beside it.
            let room = body_room - gap;
            let foot_height = Density::Read.control() + S;
            let content = match foot.filter(|_| room >= slot + foot_height) {
                Some(foot) => kit::v_flex()
                    .size_full()
                    .child(div().flex_1().min_h_0().child(rows))
                    .child(
                        div()
                            .id(ElementId::Name(
                                format!("screen-tile-{}-{}-foot", key.grid().0, key.tile().0)
                                    .into(),
                            ))
                            .flex_none()
                            .h(foot_height)
                            .pt(S)
                            .flex()
                            .flex_row()
                            .items_start()
                            .child(foot),
                    )
                    .into_any_element(),
                None => rows.into_any_element(),
            };
            (content, None)
        }
        Body::Fills(content) => (content, None),
        other => (body(other), scroll),
    };
    let content = if let Some(swaps) = swaps {
        let preview = kit::target(
            div()
                .h_full()
                .ml(px(reading.x - rect.x))
                .w(px(reading.width) - theme::MIN_TARGET)
                .child(content),
            format!("preview {title}"),
        );
        super::arrange::movable(key, &swaps.titles[&tile.id], preview.into_any_element(), cx)
    } else if let Some(active) = &presentation {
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
    // The tile a drag moves or resizes is faded until the drag ends; its outline holds its title.
    let dragged = root
        .pages
        .screen
        .mode
        .last()
        .drag()
        .is_some_and(|drag| drag.key() == key);
    // The whole Lookup tile, title included, is where Lookup takes its keys and the mouse's
    // side buttons, as the side panel's frame is (`pages::lookup::takes_input`).
    // The box is the tile's Undo surface: the box itself has the keyboard after F6.
    let lookup = !arranging && matches!(&active, Some((_, Kind::Lookup)));
    let tile_scope = scope_of(&key.grid().0, &key.tile().0);
    let tile_box = div()
        .id(part("box"))
        .group(SharedString::from(name.clone()));
    let tile_box = tile_box.when_some(find, |tile, handle| {
        tile.on_action(handle.on_find())
            .on_action(handle.on_replace())
    });
    let tile_box = if arranging {
        // Keep the tile as an F6 stop while inheriting the page's layout Undo.
        kit::pane_step::stop(tile_scope.name().clone(), tile_box)
    } else if lookup {
        crate::gui::pages::lookup::takes_input(tile_box, &tile_scope, cx)
    } else {
        tile_scope.surface(tile_box)
    };
    let tile_box = kit::focus::tab_stop(tile_box, &focus, kit::focus::Ring::None, window, cx)
        .size_full()
        .child(kit::pane_step::takes_keyboard(tile_scope.name(), &focus))
        .aria_label(format!("{title}, tile {number}"))
        .role(gpui::Role::Group)
        .when(dragged, |tile| tile.opacity(kit::button::DISABLED_OPACITY));
    let tile_box = if let Some(swaps) = swaps {
        // The frame lies `XS` outside the tile so its title keeps its place in both modes.
        let layer = super::arrange::tile_layer(key, &swaps.titles[&tile.id], (width, height), cx);
        capture(
            InputOwner::Arrange(swaps.shown.clone()),
            tile_box.child(pane).children(layer),
            cx,
        )
    } else {
        // The children scroll first. Stop the event before it also moves the grid.
        let target = key.clone();
        tile_box
            .capture_key_down(
                cx.listener(move |root, event: &gpui::KeyDownEvent, window, cx| {
                    let stroke = &event.keystroke;
                    if stroke.modifiers.modified()
                        || kit::field::typing(window)
                        || !(matches!(stroke.key.as_str(), "delete" | "enter" | "space")
                            || matches!(stroke.key.as_bytes(), [b'1'..=b'9']))
                    {
                        return;
                    }
                    let grid = root.pages.screen.grid(target.grid());
                    if grid.outside(rect) {
                        grid.reveal = Some(target.tile().clone());
                        cx.stop_propagation();
                        cx.notify();
                    }
                }),
            )
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(gate(InputOwner::Tile(key.clone()), true, pane, cx))
    };
    // Named by its title, and by its id (`id:screen-tile-<grid>-<tile>-box`): two tiles of one
    // kind share a title.
    let tile_box = kit::target(tile_box, format!("tile {title}"));
    kit::target(tile_box, kit::button::element_name(&part("box"))).into_any_element()
}

/// The body at its place: the kind's content, or its empty or missing state at the top.
pub(super) fn body(body: Body) -> AnyElement {
    let c = colors();
    match body {
        Body::Content(content) | Body::Fills(content) => content,
        Body::Rows(rows) => rows.rows,
        Body::Empty { words, action } => kit::v_flex()
            .items_start()
            .gap(S)
            .child(kit::text(
                Type::Body,
                c.muted,
                if words.ends_with(['.', '?', '!', '…']) {
                    words
                } else {
                    format!("{words}.").into()
                },
            ))
            .children(action)
            .into_any_element(),
        // The warning mark is the title line's status (`render`): the words start at the text
        // edge, as every other state's do.
        Body::Missing { words, next } => kit::v_flex()
            .min_w_0()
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
        .child(kit::body_text(words.into()))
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
pub(super) struct Rows {
    rows: AnyElement,
    handle: gpui::ScrollHandle,
    /// One row's height, with its acts' line in a narrow tile.
    slot: Pixels,
    foot: Option<AnyElement>,
}

impl Body {
    /// Rows with a line of the kind's own controls under them (the party tile's rests for the
    /// whole party): one `Read` control high, its controls from the text edge. The contract draws
    /// it only while the tile keeps one row beside it; the kind offers its acts another way too
    /// (a row's menu). Any other body takes no foot.
    pub fn foot(self, foot: AnyElement) -> Self {
        match self {
            Self::Rows(rows) => Self::Rows(Rows {
                foot: Some(foot),
                ..rows
            }),
            other => other,
        }
    }
}

/// The row's press and Enter open its content. Each action on that content has its own control.
pub(super) struct RowContent {
    pub name: String,
    pub hover: Option<String>,
    pub content: AnyElement,
    pub act: RowAct,
    pub button: Option<RowButton>,
    /// The acts beside the row, at most [`ASIDES`].
    pub asides: Vec<Aside>,
    pub menu: Option<RowMenu>,
}

/// When the controls need their own line the row's link can lead that line.
pub(super) enum Placement {
    Beside,
    Below(Option<AnyElement>),
}

/// A quiet button inside the row's ring. The row never runs this action on its behalf.
pub(super) struct RowButton {
    pub place: Placement,
    pub label: SharedString,
    pub icon: Option<&'static str>,
    pub hint: Option<String>,
    pub name: String,
    pub act: RowAct,
}

/// A row's second act (a Due notice's `Dismiss`): a quiet button outside the row's focus ring
/// (each ring holds one act), at the row's end, or under its words at their edge in a narrow
/// tile (`Room::narrow`). Tab reaches it after the row, its press is its own (never the row's
/// act), and a plain key runs it while the row or that button has the keyboard.
pub(super) struct Aside {
    pub control: AsideControl,
    /// Its key, as GPUI names it (`delete`).
    pub key: Option<&'static str>,
    /// Why it cannot act now: it is drawn off, with the reason on hover.
    pub blocked: Option<String>,
    pub act: RowAct,
}

/// Opening the row menu is distinct from pressing a command such as Dismiss.
/// In either case the row's shortcut can still invoke that command directly.
pub(super) enum AsideControl {
    Text { label: &'static str, name: String },
    Icon { icon: &'static str, name: String },
    More(String),
}

/// A row's menu (`kit::LayerMenu`): a right-click on the row opens it, and so do Shift+F10 and
/// the Menu key while the row or a control in it has the keyboard. The kit's menu takes the
/// keyboard and gives it back to the row. It holds the row's acts that may not stand beside it,
/// so a row whose acts do not fit keeps them (the party tile's rests).
pub(super) struct RowMenu {
    /// At this width the shortcuts fit immediately after the data. Reveal
    /// them only while the pointer or keyboard is on the row.
    pub shortcut_width: Option<Pixels>,
    pub choices: Vec<MenuChoice>,
}

/// One choice of a row's menu: its words, why it cannot act now (shown under its words), a rule
/// before it that starts a group, and its act.
pub(super) struct MenuChoice {
    pub label: String,
    pub blocked: Option<String>,
    pub rule_before: bool,
    pub act: RowAct,
}

/// What a row's press and Enter do. The contract runs it only through [`gated`].
pub(super) type RowAct = std::rc::Rc<dyn Fn(&mut SplatRoot, &mut Window, &mut Context<SplatRoot>)>;

/// Arrange controls belong to the layout that placed them. Play controls
/// belong to a tile or to the particular tab body that drew them.
#[derive(Clone)]
enum InputOwner {
    Arrange(std::rc::Rc<crate::screen::ShownGrid>),
    Tile(TileKey),
    Tab(tabs::Presentation),
    Preview,
}

impl InputOwner {
    fn current(&self, root: &mut SplatRoot, window: &Window, cx: &gpui::App) -> bool {
        match self {
            Self::Arrange(shown) => {
                shown.revision() == root.app.screen.revision()
                    && super::arrange::acts_on(root, window, cx, &shown.grid.id)
            }
            Self::Tile(key) => plays_on(root, window, cx, key.grid()) && root.app.screen.holds(key),
            Self::Tab(view) => {
                plays_on(root, window, cx, view.key().grid()) && view.is_current(root)
            }
            Self::Preview => false,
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
    let frame = div().w_full().when(fill, |el| el.h_full());
    capture(owner, frame, cx).child(drawn).into_any_element()
}

/// An old tile must not take a press or release for a different layout.
/// Page keys still act on the current layout, including repeated arrow keys.
fn capture<E: InteractiveElement>(owner: InputOwner, frame: E, cx: &mut Context<SplatRoot>) -> E {
    let (down, up) = (owner.clone(), owner.clone());
    frame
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
    let owner = if root.pages.screen.mode.last().arranging() {
        InputOwner::Preview
    } else {
        InputOwner::Tab(tabs::presentation(root, key).expect("rendering the selected body"))
    };
    owner.on(cx, act)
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
/// only while it is in view. Rows use their measured spans or the common `height`. In a narrow tile where any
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
    if room.arranging {
        // Only the visible data. No row controls, focus changes or scroll updates.
        let visible = (f32::from(room.height.min(window.viewport_size().height))
            / f32::from(height))
        .ceil() as usize;
        let focus = root.pages.screen.tab(&key, cx).focus.clone();
        let mut rows = kit::v_flex().w_full();
        for (at, &parts) in list.parts.iter().take(visible).enumerate() {
            let controls = RowControls {
                focused: false,
                name: String::new(),
                presentation: None,
                parts,
                link: focus.clone(),
                linked: Default::default(),
            };
            let content = row(root, at, &controls, window, cx).content;
            let height = list.height_at(at, height);
            rows = rows.child(
                kit::v_flex()
                    .h(height)
                    .flex_none()
                    .justify_center()
                    .child(content),
            );
        }
        return Body::Content(rows.into_any_element());
    }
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
        let list = list.clone();
        kit::on_prepaint(move |bounds, _, _| {
            if let Some(at) = reveal.at(&kept_room, bounds.size.height) {
                list.reveal(&scroll, at);
            }
        })
    };
    let name = key.element_name();
    // A narrow tile's second acts take a line under the words, in every row when any row has one.
    let under = room
        .aside_height()
        .filter(|_| list.any_aside && list.spans.is_none());
    let slot = height + under.unwrap_or_default();
    let owner = list.clone();
    let id = ElementId::Name(format!("screen-rows-{name}").into());
    let draw =
        move |root: &mut SplatRoot, at: usize, window: &mut Window, cx: &mut Context<SplatRoot>| {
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
                focused: handles.row.is_focused(window),
                name: format!("{name}-{}", list.ids.get(at)?.words()),
                presentation: Some(presentation.clone()),
                parts: *list.parts.get(at)?,
                link: handles.link.clone(),
                linked: std::cell::Cell::new(false),
            };
            let mut given = row(root, at, &controls, window, cx);
            given.act = InputOwner::Tab(presentation.clone()).row(given.act);
            if let Some(button) = &mut given.button {
                button.act = InputOwner::Tab(presentation.clone()).row(button.act.clone());
            }
            for aside in &mut given.asides {
                aside.act = InputOwner::Tab(presentation.clone()).row(aside.act.clone());
            }
            for choice in given.menu.iter_mut().flat_map(|menu| &mut menu.choices) {
                choice.act = InputOwner::Tab(presentation.clone()).row(choice.act.clone());
            }
            Some(row_element(
                &controls,
                given,
                &handles,
                (list.height_at(at, height), list.height_at(at, slot)),
                (under.is_some(), list.spans.is_some()),
                window,
                cx,
            ))
        };
    let handle = scroll.0.borrow().base_handle.clone();
    let column = if let Some(spans) = &owner.spans {
        let rows = kit::placed_rows(spans, &handle, f32::from(room.body_height), |at| {
            draw(root, at, window, cx).expect("a declared row has its focus handles")
        });
        kit::scroll::scroll_column_with(id, &handle, rows).into_any_element()
    } else {
        kit::uniform_column(
            id,
            &scroll,
            owner.len(),
            kit::virtual_list::visible_rows(cx, draw),
        )
        .into_any_element()
    };
    Body::Rows(Rows {
        handle,
        rows: div()
            .relative()
            .size_full()
            .child(revealer)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    // The grid's scroll room extends XS past its first tile.
                    // Keep the whole row and its focus ring inside that lane.
                    .left(-XS)
                    .right_0()
                    .child(column),
            )
            .into_any_element(),
        slot,
        foot: None,
    })
}

/// The tile's `count` rows of one `height` under a field that keeps the keyboard (the entry
/// tile's `+` search), shown with the row `chosen` chosen; a press runs a row's act, and the
/// field's own Up, Down and Enter choose and act. No row here takes the keyboard: the field's
/// search owns which row is chosen, so the rows' keyboard and identity ([`rows`]) are not
/// needed. The kind draws the returned list over its body.
pub(super) fn picker(
    scroll: &gpui::UniformListScrollHandle,
    key: &TileKey,
    count: usize,
    height: Pixels,
    chosen: Option<usize>,
    row: impl Fn(&mut SplatRoot, usize, &mut Window, &mut Context<SplatRoot>) -> RowContent + 'static,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let name = format!("{}-{}", key.grid().0, key.tile().0);
    let key = key.clone();
    kit::uniform_column(
        ElementId::Name(format!("screen-rows-{name}").into()),
        scroll,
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
fn row_element(
    controls: &RowControls,
    given: RowContent,
    handles: &RowHandles,
    (height, slot): (Pixels, Pixels),
    (under, inside): (bool, bool),
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let item = controls.name.as_str();
    let parts = controls.parts;
    let linked = controls.linked.get();
    debug_assert_eq!(parts.act, given.button.is_some(), "button as declared");
    debug_assert!(
        given.asides.len() <= usize::from(parts.asides),
        "acts beside the row as declared"
    );
    debug_assert_eq!(parts.menu, given.menu.is_some(), "a menu as declared");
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
    .selected(controls.focused)
    .height(height)
    .on_click(cx.listener(move |root, _, window, cx| act(root, window, cx)));
    if parts.link && !linked {
        row = row.child(stand_in_target(&handles.link));
    }
    // Every row stops `XS` before the scroll lane, so its ring never touches the scroll bar; it
    // is `slot` tall, as every row of the tile is.
    let mut line = div().w_full().h(slot).pr(XS);
    // The row's menu: a right-click on the row, and Shift+F10 or the Menu key while the row or a
    // control in it has the keyboard. Its layer is drawn after the line while it is open.
    let mut menu_layer = None;
    let shortcuts = given
        .menu
        .as_ref()
        .and_then(|menu| menu.shortcut_width)
        .map(|width| (width, SharedString::from(format!("shortcuts-{item}"))));
    if let Some((width, group)) = &shortcuts {
        line = line.max_w(*width).group(group.clone());
    }
    if let Some(menu) = given.menu.filter(|_| parts.menu) {
        let id = ElementId::Name(format!("screen-row-menu-{item}").into());
        let (opener, keyed) = (id.clone(), id.clone());
        line = line
            .on_mouse_down(gpui::MouseButton::Right, move |_, window, cx| {
                kit::menu::open_popup(opener.clone(), window, cx);
            })
            .on_key_down(move |event: &gpui::KeyDownEvent, window, cx| {
                let (key, m) = (&event.keystroke.key, &event.keystroke.modifiers);
                let shift_f10 =
                    key == "f10" && m.shift && !m.control && !m.alt && !m.platform && !m.function;
                if shift_f10 || (key == "menu" && !m.modified()) {
                    cx.stop_propagation();
                    kit::menu::open_popup(keyed.clone(), window, cx);
                }
            });
        if kit::menu::is_open(&id, window, cx) {
            let mut layer = kit::LayerMenu::new(id);
            for choice in menu.choices {
                let act = choice.act;
                // Named by its words: a row's menu holds each of its words once.
                let mut item = kit::MenuItem::new(choice.label)
                    .blocked(choice.blocked)
                    .on_click(cx.listener(move |root, _, window, cx| {
                        act(root, window, cx);
                        cx.notify();
                    }));
                if choice.rule_before {
                    item = item.rule_before();
                }
                layer = layer.item(item);
            }
            menu_layer = Some(layer.into_any_element());
        }
    }
    let declared = usize::from(parts.asides);
    let asides: Vec<Aside> = given.asides.into_iter().take(declared).collect();
    // A declared act the kind did not give keeps its focus handle in the row.
    let missing: Vec<gpui::Div> = handles.asides[..declared.min(ASIDES)]
        .iter()
        .skip(asides.len())
        .map(stand_in_target)
        .collect();
    let mut keyed: Vec<(&'static str, RowAct)> = Vec::new();
    let buttons: Vec<gpui::Div> = asides
        .into_iter()
        .zip(&handles.asides)
        .enumerate()
        .map(|(at, (aside, focus))| {
            // The first keeps the one-act id, so a row's first act is named alike everywhere.
            let id = match at {
                0 => format!("screen-row-aside-{item}"),
                _ => format!("screen-row-aside-{item}-{at}"),
            };
            let id = ElementId::Name(id.into());
            if let Some(key) = aside.key {
                keyed.push((key, aside.act.clone()));
            }
            let button = match aside.control {
                AsideControl::More(subject) => {
                    debug_assert!(parts.menu, "a menu button needs the row menu");
                    let menu = ElementId::Name(format!("screen-row-menu-{item}").into());
                    return own_press(
                        kit::IconButton::more(id, &subject)
                            .row_menu(&menu, window, cx)
                            .track(focus)
                            .blocked(aside.blocked),
                        std::rc::Rc::new(move |_, window, cx| {
                            kit::menu::open_popup(menu.clone(), window, cx);
                        }),
                        cx,
                    );
                }
                AsideControl::Text { label, name } => kit::Button::quiet(id, label)
                    .name(name.clone())
                    .when(inside, |button| button.hint(name)),
                AsideControl::Icon { icon, name } => kit::Button::quiet(id, "")
                    .icon(icon)
                    .name(name.clone())
                    .hint(name),
            }
            .focus_handle(focus)
            .blocked(aside.blocked)
            .density(Density::Read);
            if under && at == 0 {
                own_press_as(button, aside.act, cx, kit::button::toolbar)
            } else {
                own_press(button, aside.act, cx)
            }
        })
        .collect();
    let keys = cx.listener(move |root, event: &gpui::KeyDownEvent, window, cx| {
        let keystroke = &event.keystroke;
        if keystroke.modifiers.modified() {
            return;
        }
        if let Some((_, act)) = keyed.iter().find(|(key, _)| keystroke.key == *key) {
            cx.stop_propagation();
            act(root, window, cx);
            cx.notify();
        }
    });
    match given.button.filter(|_| parts.act) {
        Some(button) => {
            let mut action = kit::Button::quiet(
                ElementId::Name(format!("screen-row-act-{item}").into()),
                button.label,
            )
            .name(button.name)
            .focus_handle(&handles.act)
            .density(Density::Read);
            if let Some(icon) = button.icon {
                action = action.icon(icon);
            }
            if let Some(hint) = button.hint {
                action = action.hint(hint);
            }
            if let Placement::Below(link) = button.place {
                let actions = if let Some(link) = link {
                    kit::h_flex()
                        .child(link)
                        .child(own_press(action, button.act, cx))
                } else {
                    // The row already supplies XS of the gutter.
                    own_press_as(action, button.act, cx, kit::button::inset_toolbar).ml(-XS)
                }
                .flex_none()
                .items_center()
                .gap(XS)
                .children(buttons)
                .children(missing);
                let row = row.child(
                    kit::v_flex()
                        .size_full()
                        .items_start()
                        .child(content.w_full().h_auto())
                        .child(actions),
                );
                return with_menu(line.on_key_down(keys).child(row), menu_layer);
            }
            row = row.child(content).child(own_press(action, button.act, cx));
        }
        None if parts.act => row = row.child(content).child(stand_in_target(&handles.act)),
        None => row = row.child(content),
    }
    if buttons.is_empty() {
        return with_menu(line.child(row).children(missing), menu_layer);
    }
    let line = if inside {
        let gap = if parts.menu { XS } else { theme::L };
        line.on_key_down(keys).child(
            row.child(
                kit::h_flex()
                    .ml(gap)
                    .flex_none()
                    .children(buttons)
                    .children(missing),
            ),
        )
    } else if under {
        // Under the words, at their edge: the row's padding, less the button's own.
        line.flex().flex_col().on_key_down(keys).child(row).child(
            kit::flex_row()
                .flex_1()
                .pl(kit::list::STEADY_INSET)
                .items_start()
                .gap(XS)
                .children(buttons)
                .children(missing),
        )
    } else {
        line.flex()
            .flex_row()
            .items_center()
            .gap(XS)
            .on_key_down(keys)
            .child(div().flex_1().min_w_0().child(row))
            .children(buttons.into_iter().map(|button| {
                let slot = div().flex_none().child(button);
                if let Some((_, group)) = &shortcuts
                    && handles.held_part(window).is_none()
                {
                    slot.opacity(0.)
                        .group_hover(group.clone(), |style| style.opacity(1.))
                } else {
                    slot
                }
            }))
            .children(missing)
    };
    with_menu(line, menu_layer)
}

/// A row's line with its open menu's layer after it, which opens from there.
fn with_menu(line: gpui::Div, layer: Option<AnyElement>) -> AnyElement {
    match layer {
        Some(layer) => kit::v_flex()
            .w_full()
            .child(line)
            .child(layer)
            .into_any_element(),
        None => line.into_any_element(),
    }
}

/// Up or Down in a tile's rows: focus the next row and bring it into view.
pub(super) fn step_rows(
    root: &mut SplatRoot,
    key: &TabKey,
    command: kit::ListCommand,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let state = root.pages.screen.tab(key, cx);
    let active = state.row_focus.held(window, cx);
    let count = state.row_focus.handles.len();
    let Some(kit::ListEffect::Select(next)) = command.effect(active.into(), count, 1) else {
        return false;
    };
    if let Some(list) = &state.row_focus.list {
        list.reveal(&state.rows, next);
    }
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

/// The pane of the tile `tile` of grid `grid`.
fn pane_id(grid: &str, tile: &str) -> ElementId {
    ElementId::Name(format!("screen-tile-{grid}-{tile}-pane").into())
}

/// The Undo scope of the tile `tile` of grid `grid`: its box (where the tile's keyboard is) is
/// its surface, and its results in the page footer are in it, so Ctrl+Z in the tile presses
/// their Undo and no other tile's (`kit::undo_key`).
pub(super) fn scope_of(grid: &str, tile: &str) -> kit::UndoScope {
    kit::UndoScope::new(pane_id(grid, tile))
}

/// [`scope_of`] the tile of `key`.
pub(crate) fn scope(key: &TabKey) -> kit::UndoScope {
    scope_of(&key.grid().0, &key.tile().0)
}

/// Results issued by a tab's data owner, drawn and pressed in the page footer.
pub(super) fn result_lines_at(
    root: &mut SplatRoot,
    key: &TabKey,
    kind: &Kind,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Vec<PageLine> {
    use crate::design::outcome::{Messages, PaneFrame};

    let frame = PaneFrame::new();
    let mut lines = TileMessages {
        messages: Messages::new(),
    };
    root.app.screen.tab_refusal(key, &mut lines.messages);
    tiles::footer(root, key, kind, &frame, &mut lines, cx);
    let lines = lines.messages.into_plain();
    let (target, owner) = (key.clone(), kind.clone());
    let id = format!("screen-result-{}", key.element_name());
    super::result_elements(
        root,
        window,
        cx,
        id,
        &scope(key),
        lines,
        kit::messages::handler(cx, move |root, press, _, cx| {
            if root.app.page == crate::Page::Screen {
                tiles::press(root, &target, &owner, press, cx);
                cx.notify();
            }
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::Seed;
    use crate::gui::harness::Shell;

    const ROW: RowParts = RowParts {
        act: false,
        link: false,
        asides: 0,
        menu: false,
    };
    const LINKED: RowParts = RowParts {
        act: false,
        link: true,
        asides: 0,
        menu: false,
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
            let reads = || HELD_READS.get();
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
            let before = CLEARED.get();
            assert!(rows.clear(window, cx), "a row had the keyboard");
            assert!(rows.handles.is_empty() && rows.list.is_none());
            assert!(
                !rows.clear(window, cx),
                "a second frame with no rows does nothing"
            );
            assert_eq!(
                CLEARED.get() - before,
                1,
                "the rows' state goes once across two frames with no rows"
            );
        });
    }
}
