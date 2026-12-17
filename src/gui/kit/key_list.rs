//! A long list that the keyboard walks (`docs/design-system.md`, Lists and rows): a window of
//! rows (`uniform_column`), one active row, and one Tab stop for the whole list. The page keeps a
//! [`KeyList`] in its GPUI state; [`Keys`] says where it is and what a row does; the list and the
//! search field over it take their keys through the same [`KeyList::key`].
//!
//! - Up, Down, Page Up and Page Down move the active row, from the field and from the list.
//! - Home and End move it from the list (in the field they move the caret).
//! - Enter acts on the active row, from the field and from the list; Space from the list.
//! - Tab leaves the list. A keyboard move brings the active row into view.
use super::key_table::{Chord, Held, KeyRow};
use super::virtual_list::{uniform_column, visible_rows};
use super::{ListCommand, ListEffect, Row};
use crate::gui::theme::{FOCUS_WIDTH, RADIUS_CONTROL, colors};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, Div, ElementId, FocusHandle, InteractiveElement, IntoElement,
    KeyDownEvent, Keystroke, ParentElement, Pixels, SharedString, StatefulInteractiveElement,
    Styled, UniformListScrollHandle, Window, div,
};
use std::ops::Range;
use std::rc::Rc;

/// The key context of a key list: it takes its own arrows ([`walking`]).
const WALKS: &str = "KeyList";

/// Whether a key list has the keyboard: Up and Down are its own, so a layer around it (a popover)
/// leaves them to it.
pub(super) fn walking(window: &Window) -> bool {
    window
        .context_stack()
        .iter()
        .any(|context| context.contains(WALKS))
}

/// An implicit search result can change when files arrive. A deliberate
/// choice follows its object, even if another row would now rank higher.
#[derive(Clone, Copy, Default)]
enum ActiveRow {
    #[default]
    None,
    Suggested(Option<usize>),
    Chosen(usize),
}

impl ActiveRow {
    fn row(self) -> Option<usize> {
        match self {
            Self::None => None,
            Self::Suggested(row) => row,
            Self::Chosen(row) => Some(row),
        }
    }
}

/// A key list's state: its scroll and its active row. The one owner of both.
#[derive(Default)]
pub struct KeyList {
    scroll: UniformListScrollHandle,
    active: ActiveRow,
    pub(super) wrap_arrows: bool,
    focus: Option<FocusHandle>,
    /// A page list's objects (`Keys::rows`), kept apart so a list stays small in a page's state.
    objects: Box<Objects>,
}

/// What a page list (`Keys::rows`) keeps beside its active row.
#[derive(Default)]
struct Objects {
    /// The active row's object: when the rows change under it (a sync edit, a new note), the
    /// active row follows its object, or goes when the object went.
    active_id: Option<SharedString>,
    copied: Option<super::Copied<(SharedString, String)>>,
    menu: Option<OpenRowMenu>,
    /// The list's element id, as it last drew: its rows' menus are named from it.
    id: Option<ElementId>,
    /// The search field over the list (`Keys::field`), as its last key found it: while it has
    /// the keyboard, the active row shows its mark.
    field: Option<FocusHandle>,
    /// A list of rows of their own heights (`Keys::measured`): its state, which a move scrolls.
    measured: Option<gpui::ListState>,
    columns: Option<Rc<Columns>>,
    strip: Option<Box<Strip>>,
    /// A row to reveal after a resize or a keyboard fold changes the line count.
    reflow: Option<usize>,
}

#[derive(Default)]
struct Strip {
    scroll: gpui::ScrollHandle,
    revealed: Option<(usize, Pixels, Pixels)>,
}

/// Bind actions once, when the menu opens. A reload may move the row but
/// cannot substitute the new file's actions under the original menu.
struct OpenRowMenu {
    object: SharedString,
    items: Vec<super::MenuItem>,
}

/// A section reads down the first column, then down the second. A list still has one
/// keyboard stop and menu per object. Only layout and scrolling use physical lines.
struct Columns {
    minimum: usize,
    lines: Vec<Line>,
    positions: Vec<usize>,
}

struct Line {
    first: usize,
    second: Option<usize>,
    split: bool,
}

impl KeyList {
    /// A menu in a list or its header can use the whole column's height.
    /// The scroll bar sits inside the list's focus border, even without focus.
    pub fn menu_room(column: impl IntoElement) -> Div {
        super::layer::scroll_room(column, FOCUS_WIDTH)
    }

    /// Width left for a row with an actions button in a scrolling list.
    pub fn menu_row_width(width: Pixels) -> Pixels {
        width - FOCUS_WIDTH * 2.0 - crate::gui::theme::SCROLL_BAR_WIDTH - super::IconButton::SIZE
    }

    /// A full set of rows needs room for the list's focus ring on both edges.
    pub fn height_for_rows(height: Pixels, rows: usize) -> Pixels {
        height * rows as f32 + FOCUS_WIDTH * 2.0
    }

    /// Give long runs of related objects two equal columns. Rebuild the mapping only
    /// when the caller's index changes or the list crosses the width threshold.
    pub fn two_columns(
        &mut self,
        count: usize,
        changed: bool,
        wide: bool,
        minimum: usize,
        item: impl Fn(usize) -> bool,
    ) -> usize {
        // A resize can put the active object on another line. Check the old
        // viewport before the caller splices the list to its new length.
        if !changed && wide != self.objects.columns.is_some() {
            self.objects.reflow = self.visible_active();
        }
        if !wide {
            self.objects.columns = None;
            return count;
        }
        if let Some(plan) = &self.objects.columns
            && minimum == plan.minimum
            && !changed
        {
            return plan.lines.len();
        }
        let mut positions = vec![0; count];
        let mut lines = Vec::new();
        let mut start = 0;
        while start < count {
            let end = (start..count)
                .find(|&i| !item(i))
                .unwrap_or(count)
                .max(start + 1);
            let split = end - start >= minimum;
            let middle = if split {
                start + (end - start).div_ceil(2)
            } else {
                end
            };
            for first in start..middle {
                let second = middle + (first - start);
                let second = (second < end).then_some(second);
                positions[first] = lines.len();
                if let Some(at) = second {
                    positions[at] = lines.len();
                }
                lines.push(Line {
                    first,
                    second,
                    split,
                });
            }
            start = end;
        }
        let count = lines.len();
        self.objects.columns = Some(Rc::new(Columns {
            minimum,
            lines,
            positions,
        }));
        count
    }

    /// A short group gets a full-width hit target, with its values in column one.
    pub fn full_line_in_columns(&self, row: usize) -> bool {
        self.objects
            .columns
            .as_ref()
            .and_then(|plan| plan.lines.get(self.line_for(row)))
            .is_some_and(|line| !line.split)
    }

    pub fn line_for(&self, row: usize) -> usize {
        self.objects
            .columns
            .as_ref()
            .and_then(|plan| plan.positions.get(row))
            .copied()
            .unwrap_or(row)
    }

    /// Focus and tree keys start on the first object of the top visible line.
    fn top_row(&self, state: &gpui::ListState) -> usize {
        let top = state.logical_scroll_top().item_ix;
        self.objects
            .columns
            .as_ref()
            .and_then(|plan| plan.lines.get(top))
            .map_or(top, |line| line.first)
    }

    /// A measured list can only give focus to a row it draws.
    fn visible_active(&self) -> Option<usize> {
        let row = self.active.row()?;
        let list = self.objects.measured.as_ref()?;
        let bounds = list.bounds_for_item(self.line_for(row))?;
        list.viewport_bounds().intersects(&bounds).then_some(row)
    }

    /// The active row of a list of `count` rows, if a key chose one.
    pub fn active(&self, count: usize) -> Option<usize> {
        self.active.row().filter(|&row| row < count)
    }

    /// No row is active: the rows changed (a new search, the list opened again).
    pub fn reset(&mut self) {
        self.active = ActiveRow::None;
        self.objects.active_id = None;
        self.objects.reflow = None;
        self.objects.copied = None;
    }

    /// The row that supplied the link gets the receipt, from either its menu or Ctrl+C.
    pub fn copy_link(&mut self, id: SharedString, link: String, window: &mut Window, cx: &mut App) {
        self.objects.copied = Some(super::Copied::write((id, link.clone()), link, window, cx));
    }

    /// A row can survive a rename while its clipboard text changes.
    pub fn retain_copy(&mut self, valid: impl FnOnce(&str, &str) -> bool) {
        if let Some((id, link)) = self.objects.copied.as_ref().and_then(super::Copied::owner)
            && !valid(id, link)
        {
            self.objects.copied = None;
        }
    }

    pub fn copied_row(&self) -> Option<&str> {
        Some(&self.objects.copied.as_ref()?.owner()?.0)
    }

    /// What `keystroke` does to a list of `count` rows with `page` rows in view, typed in the
    /// search field (`from_field`) or in the list. None: the key is not the list's.
    pub fn key(
        &mut self,
        keystroke: &Keystroke,
        count: usize,
        page: usize,
        from_field: bool,
    ) -> Option<ListEffect> {
        let command = ListCommand::from_key(keystroke, from_field)?;
        let command = match (command, self.active(count)) {
            (ListCommand::Up, Some(0)) if self.wrap_arrows => ListCommand::Last,
            (ListCommand::Down, Some(row)) if self.wrap_arrows && row + 1 == count => {
                ListCommand::First
            }
            _ => command,
        };
        let effect = command.effect(self.active.row().into(), count, page)?;
        self.apply(effect);
        Some(effect)
    }

    pub fn apply(&mut self, effect: ListEffect) {
        if let ListEffect::Select(row) = effect {
            self.select(row);
        }
    }

    /// The list's scroll, for a page that moves it itself (a reveal, a restored place).
    pub fn scroll(&self) -> &UniformListScrollHandle {
        &self.scroll
    }

    /// The rows in view, from the list's last layout; `fallback` before it has one.
    pub fn page(&self, row_height: Pixels, fallback: usize) -> usize {
        let height = self.scroll.0.borrow().base_handle.bounds().size.height;
        if height > Pixels::ZERO {
            ((height / row_height).floor() as usize).max(1)
        } else {
            fallback
        }
    }

    /// Open a list on this row and bring it into view.
    pub fn select(&mut self, row: usize) {
        self.track_row(row, None);
        self.reveal(row);
    }

    /// Bind a fresh result set to the row its source chose. Only a new search
    /// or an explicit open brings it into view. A picker keeps its own typed
    /// identity, while an indexed list needs the id from this set of results.
    pub fn replace_results(
        &mut self,
        row: Option<usize>,
        index: Option<&dyn RowIds>,
        requested: bool,
    ) {
        self.reset();
        let Some(row) = row else { return };
        let id = match index {
            Some(index) => {
                let Some(id) = index.id(row) else { return };
                Some(id)
            }
            None => None,
        };
        self.track_row(row, id);
        if requested {
            self.reveal(row);
        }
    }

    fn track_row(&mut self, row: usize, id: Option<SharedString>) {
        self.active = ActiveRow::Chosen(row);
        self.objects.active_id = id;
    }

    /// A ranked search supplied the row, or left a tie for the DM to resolve.
    pub fn suggested(&self) -> bool {
        matches!(self.active, ActiveRow::Suggested(_))
    }

    pub(super) fn mark_suggested(&mut self) {
        self.active = ActiveRow::Suggested(self.active.row());
    }

    fn reveal(&mut self, row: usize) {
        if let Some(strip) = &mut self.objects.strip {
            // Explicitly choosing the same object again reveals it too.
            strip.revealed = None;
            return;
        }
        let row = self.line_for(row);
        match &self.objects.measured {
            // A row the list has measured comes into view at the nearest edge. GPUI counts a row
            // it has not measured yet as no height, so its reveal stops short: such a row comes
            // to the top, by its index, which is exact.
            Some(state)
                if row > state.logical_scroll_top().item_ix
                    && state.bounds_for_item(row).is_none() =>
            {
                state.scroll_to(gpui::ListOffset {
                    item_ix: row,
                    offset_in_item: Pixels::ZERO,
                });
            }
            Some(state) => state.scroll_to_reveal_item(row),
            None => self
                .scroll
                .scroll_to_item(row, gpui::ScrollStrategy::Nearest),
        }
    }

    /// The list's focus. A list box is a Tab stop; a page may track the focus of a virtual row.
    pub fn focus_handle(&mut self, cx: &App, tab_stop: bool) -> FocusHandle {
        self.focus
            .get_or_insert_with(|| cx.focus_handle().tab_stop(tab_stop))
            .clone()
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        if let Some(focus) = &self.focus {
            window.focus(focus, cx);
        }
    }

    /// Draw the rows that fit. The caller supplies a handler for this list's keys. The list
    /// shows the focus ring while it has the keyboard: these rows have no ring of their own
    /// (a picker's choices, the DM screen's headings).
    pub fn draw<R: IntoElement + 'static>(
        &self,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        row_height: Pixels,
        (count, page): (usize, usize),
        rows: impl Fn(Range<usize>, &mut Window, &mut App) -> Vec<R> + 'static,
        handler: impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        self.draw_list(
            id,
            name,
            (count, Some((row_height, page)), true),
            rows,
            handler,
        )
    }

    /// A page list fills its column and draws its own ring on the active row.
    pub fn fill<R: IntoElement + 'static>(
        &self,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        count: usize,
        rows: impl Fn(Range<usize>, &mut Window, &mut App) -> Vec<R> + 'static,
        handler: impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        self.draw_list(
            id,
            name,
            (count, None, self.active(count).is_none()),
            rows,
            handler,
        )
    }

    fn draw_list<R: IntoElement + 'static>(
        &self,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        (count, page, show_ring): (usize, Option<(Pixels, usize)>, bool),
        rows: impl Fn(Range<usize>, &mut Window, &mut App) -> Vec<R> + 'static,
        handler: impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let id = id.into();
        let name = name.into();
        let keys = ElementId::NamedChild(std::sync::Arc::new(id.clone()), "keys".into());
        let list = div()
            .id(keys.clone())
            .key_context(WALKS)
            .role(gpui::Role::ListBox)
            .aria_label(name.clone())
            .rounded(RADIUS_CONTROL)
            .border(FOCUS_WIDTH)
            .border_color(gpui::transparent_black())
            .capture_key_down(handler)
            .child(uniform_column(id, &self.scroll, count, rows));
        let list = match page {
            Some((height, rows)) => list.h(Self::height_for_rows(height, count.min(rows))),
            None => list.size_full(),
        };
        let ring = if show_ring {
            super::focus::Ring::Edge
        } else {
            super::focus::Ring::None
        };
        let list = super::target(list, name);
        super::focus::stop(list, keys, self.focus.clone(), ring).into_any_element()
    }

    /// Whether the list holds the keyboard now.
    pub fn focused(&self, window: &Window) -> bool {
        self.focus
            .as_ref()
            .is_some_and(|focus| focus.is_focused(window))
    }

    /// Cards and focus rings follow the same row, including when the search
    /// field moves it. The stored selection alone does not own the keyboard.
    pub(super) fn keyboard_row(&self, window: &Window) -> Option<usize> {
        let active = self.active.row()?;
        row_has_keyboard(self.focus.as_ref()?, self.objects.field.as_ref(), window)
            .then_some(active)
    }
}

fn row_has_keyboard(focus: &FocusHandle, field: Option<&FocusHandle>, window: &Window) -> bool {
    window.last_input_was_keyboard()
        && (focus.is_focused(window) || field.is_some_and(|field| field.is_focused(window)))
}

/// What a row of a view's key list does.
type RowAct<V> = Rc<dyn Fn(&mut V, usize, &mut Window, &mut Context<V>)>;

/// A tree in display order. An open branch's first child immediately follows it.
pub struct TreeNode {
    pub parent: Option<usize>,
    /// None for a leaf.
    pub open: Option<bool>,
}

struct Tree<V> {
    node: fn(&V, usize) -> Option<TreeNode>,
    set_open: fn(&mut V, usize, bool),
}

#[derive(Clone, Copy)]
pub enum TreeKey {
    Left,
    Right,
}

pub const TREE_KEYS: &[KeyRow<TreeKey>] = &[
    KeyRow::new(
        TreeKey::Left,
        &[Chord::Plain("left")],
        "Collapse or move to the parent",
    ),
    KeyRow::new(
        TreeKey::Right,
        &[Chord::Plain("right")],
        "Expand or move to the first child",
    ),
];

/// What a key, a row's menu or a pointer gesture asks of a key list's row: the rows of
/// [`ROW_KEYS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowGesture {
    /// Up, Down, Page Up, Page Down, Home and End: the active row moves ([`KeyList::key`]).
    Move,
    /// Enter, or Space in the list: the row's own act (`Keys::new`).
    Open,
    /// Shift+F10 or the Menu key: the row's menu, which a right-click opens too.
    Menu,
    Command(RowAction),
}

/// Page commands cannot shadow list navigation, opening a row or showing its menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowAction {
    /// Ctrl+Enter: an explicit second action, distinct from opening the object.
    Alternate,
    /// Ctrl+C: a `[[link]]` to the row's object, in the form the Reader resolves.
    CopyLink,
    /// F2: edit the name of the row’s object.
    Rename,
    /// Move one place in an ordered list.
    Earlier,
    Later,
    /// Delete: the row's object is removed, with its Undo or its question.
    Delete,
    /// Ctrl+click, or a middle click: the row's object opens beside, in Lookup.
    Beside,
}

pub(crate) const ALTERNATE_KEY: KeyRow<RowGesture> = KeyRow::new(
    RowGesture::Command(RowAction::Alternate),
    &[Chord::Ctrl("enter")],
    "Use the alternate action",
);

/// The one table of a key list's row keys (`kit::key_table`): every list built by [`Keys`]
/// takes the shared keys. Each row menu lists the shortcuts for that row's commands.
pub const ROW_KEYS: &[KeyRow<RowGesture>] = &[
    KeyRow {
        action: RowGesture::Move,
        chords: &[
            Chord::Plain("up"),
            Chord::Plain("down"),
            Chord::Plain("pageup"),
            Chord::Plain("pagedown"),
            Chord::Plain("home"),
            Chord::Plain("end"),
        ],
        words: "Move in the list",
    },
    KeyRow {
        action: RowGesture::Open,
        chords: &[Chord::Plain("enter"), Chord::Plain("space")],
        words: "Open the row",
    },
    KeyRow {
        action: RowGesture::Menu,
        chords: &[Chord::Shift("f10"), Chord::Plain("menu")],
        words: "Show available actions and shortcuts, if any",
    },
    ALTERNATE_KEY,
    KeyRow {
        action: RowGesture::Command(RowAction::CopyLink),
        chords: &[Chord::Ctrl("c")],
        words: "Copy a link to it",
    },
    KeyRow::new(
        RowGesture::Command(RowAction::Rename),
        &[Chord::Plain("f2")],
        "Rename",
    ),
    ORDER_KEYS[0],
    ORDER_KEYS[1],
    KeyRow {
        action: RowGesture::Command(RowAction::Delete),
        chords: &[Chord::Plain("delete")],
        words: "Remove or delete it",
    },
    KeyRow {
        action: RowGesture::Command(RowAction::Beside),
        chords: &[Chord::Click(Held::Ctrl)],
        words: "Open it beside, in Lookup (or a middle click)",
    },
];

/// All ordered rows, including plans, rosters and groups, share the list's keys.
pub const ORDER_KEYS: &[KeyRow<RowGesture>] = &[
    KeyRow::new(
        RowGesture::Command(RowAction::Earlier),
        &[Chord::Alt("up")],
        "Move up",
    ),
    KeyRow::new(
        RowGesture::Command(RowAction::Later),
        &[Chord::Alt("down")],
        "Move down",
    ),
];

pub fn move_up(event: &KeyDownEvent, cx: &App) -> Option<bool> {
    let stroke = &event.keystroke;
    let ctrl = stroke.modifiers.secondary(cx);
    super::key_table::find(ORDER_KEYS, &stroke.key, stroke.modifiers, ctrl)
        .map(|action| action == RowGesture::Command(RowAction::Earlier))
}

pub fn move_blocked(up: bool, at_edge: bool) -> Option<&'static str> {
    at_edge.then_some(if up {
        "Already first."
    } else {
        "Already last."
    })
}

pub fn move_at_edge(up: bool, at_edge: bool) -> super::MenuItem {
    move_item(up).blocked(move_blocked(up, at_edge))
}

pub fn move_item(up: bool) -> super::MenuItem {
    let (row, icon) = if up {
        (&ORDER_KEYS[0], crate::gui::icons::MOVE_UP)
    } else {
        (&ORDER_KEYS[1], crate::gui::icons::MOVE_DOWN)
    };
    super::MenuItem::new(row.words).icon(icon).key(row.keys())
}

/// The keys of `key` as a menu item shows them (`Shift+F10 or Menu`).
pub(crate) fn keys_of(key: RowAction) -> Option<String> {
    ROW_KEYS
        .iter()
        .find(|row| row.action == RowGesture::Command(key))
        .map(KeyRow::keys)
}

/// One thing a row's object can do, as the page already offers it (a button, a menu item): its
/// words in the row's menu, the key that does it (`RowAction`), and why it cannot now.
pub struct RowCommand<V> {
    key: Option<RowAction>,
    words: SharedString,
    blocked: Option<SharedString>,
    destructive: bool,
    act: CommandAct<V>,
}

/// What a row command does.
type CommandAct<V> = Rc<dyn Fn(&mut V, &mut Window, &mut Context<V>)>;

impl<V: 'static> RowCommand<V> {
    /// A command that `key` does from the list, and that the row's menu lists with its key.
    pub fn keyed(
        key: RowAction,
        words: impl Into<SharedString>,
        act: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        Self {
            key: Some(key),
            words: words.into(),
            blocked: None,
            destructive: false,
            act: Rc::new(act),
        }
    }

    fn into_item(self, object: &str, cx: &Context<V>) -> super::MenuItem {
        let act = self.act;
        let mut item = super::MenuItem::keyed(format!("{object}:{}", self.words), self.words)
            .blocked(self.blocked)
            .on_click(cx.listener(move |view, _, window, cx| act(view, window, cx)));
        if let Some(keys) = self.key.and_then(keys_of) {
            item = item.key(keys);
        }
        if self.key == Some(RowAction::Delete) {
            item = item.removal();
        }
        if self.destructive {
            item = item.destructive();
        }
        item
    }

    /// Some matching files cannot be named unambiguously in a link. Explain
    /// this at the same trigger as a working copy, without resolving on draw.
    pub fn unavailable_link() -> Self {
        Self::menu("Copy link", |_, _, _| {}).blocked(Some("This entry has no unique link."))
    }

    /// A command only the row's menu lists.
    pub fn menu(
        words: impl Into<SharedString>,
        act: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        Self {
            key: None,
            words: words.into(),
            blocked: None,
            destructive: false,
            act: Rc::new(act),
        }
    }

    properties! {
        /// Why it cannot now: its key does nothing and its menu item shows the reason.
        blocked(reason),
        /// Red words in the menu for an action without Undo.
        destructive,
    }
}

#[cfg(test)]
thread_local! {
    /// The rows this thread's key lists asked about (an id, a position) or drew: a test counts
    /// the work of a key press itself.
    static VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// The rows this thread's row indexes were made with (`RowIndex::new`).
    pub static ROWS_INDEXED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Count one row of work (`VISITS`).
pub(crate) fn visit() {
    #[cfg(test)]
    VISITS.with(|visits| visits.set(visits.get() + 1));
}

/// The rows visited since the last call, and start counting again.
#[cfg(test)]
pub fn take_visits() -> usize {
    VISITS.with(|visits| visits.replace(0))
}

/// A page list's objects by row, as a key list reads them: each row's object id (`None`: a
/// heading, no stop for the keys), and each id's row. A lookup must not read the rows one by
/// one: [`RowIndex`] keeps a map, built once when the rows change; a page whose own index already
/// finds a row by its object (the Library's) gives that.
pub trait RowIds {
    /// The object on row `row`.
    fn id(&self, row: usize) -> Option<SharedString>;
    /// The row of object `id` now.
    fn row_of(&self, id: &str) -> Option<usize>;
}

/// A page list's objects by row, in a map: the one way most key lists find an object's row. A
/// page builds it once when its rows change (O(rows)), and a lookup then reads one id, however
/// long the list.
#[derive(Clone, Default)]
pub struct RowIndex {
    ids: Vec<Option<SharedString>>,
    rows: std::collections::HashMap<SharedString, usize>,
}

impl RowIndex {
    /// The index of rows whose objects are `ids`, in row order. An id is its object's identity,
    /// one in the list (a note's id with its file, a creature's entry, a recent place): two rows
    /// with one id would leave one out of the keys' reach, so the second is refused (a debug
    /// build stops; a release build keeps the id on its first row only).
    pub fn new(ids: impl IntoIterator<Item = Option<SharedString>>) -> Self {
        let ids: Vec<Option<SharedString>> = ids.into_iter().collect();
        #[cfg(test)]
        ROWS_INDEXED.with(|indexed| indexed.set(indexed.get() + ids.len()));
        let mut rows = std::collections::HashMap::with_capacity(ids.len());
        for (row, id) in ids.iter().enumerate() {
            if let Some(id) = id {
                let first = rows.insert(id.clone(), row);
                debug_assert!(first.is_none(), "two rows of one key list have the id {id}");
                if let Some(first) = first {
                    rows.insert(id.clone(), first);
                }
            }
        }
        Self { ids, rows }
    }

    /// How many rows it has.
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// True when it has no row.
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// Row `row` holds object `id` now (or none): one row's change, with no other row moved.
    pub fn set(&mut self, row: usize, id: Option<SharedString>) {
        let Some(held) = self.ids.get_mut(row) else {
            return;
        };
        if let Some(old) = held.take() {
            self.rows.remove(&old);
        }
        if let Some(id) = &id {
            let other = self.rows.insert(id.clone(), row);
            debug_assert!(
                other.is_none_or(|other| other == row),
                "two rows of one key list have the id {id}"
            );
        }
        *held = id;
    }
}

impl RowIds for RowIndex {
    fn id(&self, row: usize) -> Option<SharedString> {
        visit();
        self.ids.get(row).cloned().flatten()
    }

    /// Each id it reads counts one visit (`take_visits`).
    fn row_of(&self, id: &str) -> Option<usize> {
        visit();
        self.rows.get(id).copied()
    }
}

/// A [`RowIndex`] kept for the rows a page keeps in an `Arc` (a view it builds again when its
/// data changes): made again only when the `Arc` is another one.
#[derive(Default)]
pub struct KeptIndex {
    source: Option<std::sync::Arc<dyn std::any::Any>>,
    /// What the rows were made from, for rows a page knows by a stamp (`made`).
    stamp: Option<Box<dyn std::any::Any>>,
    index: Rc<RowIndex>,
}

impl KeptIndex {
    /// Find a parent in the same visible rows as the keyboard.
    pub fn row_of(&self, id: &str) -> Option<usize> {
        self.index.row_of(id)
    }

    /// The index of `source`'s rows, whose ids `ids` gives, in row order.
    pub fn of<T: 'static>(
        &mut self,
        source: &std::sync::Arc<T>,
        ids: impl FnOnce(&T) -> Vec<Option<SharedString>>,
    ) -> Rc<RowIndex> {
        self.of_changed(source, ids).0
    }

    /// As `of`, with a change flag for layout derived from exactly these rows.
    pub fn of_changed<T: 'static>(
        &mut self,
        source: &std::sync::Arc<T>,
        ids: impl FnOnce(&T) -> Vec<Option<SharedString>>,
    ) -> (Rc<RowIndex>, bool) {
        let same = self.source.as_ref().is_some_and(|kept| {
            std::ptr::addr_eq(std::sync::Arc::as_ptr(kept), std::sync::Arc::as_ptr(source))
        });
        if !same {
            self.index = Rc::new(RowIndex::new(ids(source)));
            self.source = Some(source.clone());
        }
        (Rc::clone(&self.index), !same)
    }

    /// The index of rows that a page knows by `stamp` (what they were made from: a search's
    /// number and its row count), made again only for another stamp; and whether it is new.
    pub fn made<S: PartialEq + 'static>(
        &mut self,
        stamp: S,
        ids: impl FnOnce() -> Vec<Option<SharedString>>,
    ) -> (Rc<RowIndex>, bool) {
        let same = self
            .stamp
            .as_ref()
            .and_then(|kept| kept.downcast_ref::<S>())
            .is_some_and(|kept| *kept == stamp);
        if !same {
            self.index = Rc::new(RowIndex::new(ids()));
            self.stamp = Some(Box::new(stamp));
            self.source = None;
        }
        (Rc::clone(&self.index), !same)
    }
}

/// A page list's rows by their objects: the page's current [`RowIndex`], and what an object can
/// do, asked by its id.
struct Rows<V> {
    index: RowIndexOf<V>,
    commands: RowCommands<V>,
    trigger: Option<(RowMenu, super::list::MenuSlot)>,
}

/// The page's current index of its rows (`Keys::rows`).
type RowIndexOf<V> = Box<dyn Fn(&mut V) -> Rc<dyn RowIds>>;
/// An object's commands, by its id (`Keys::rows`).
type RowCommands<V> = Box<dyn Fn(&mut V, &SharedString) -> Vec<RowCommand<V>>>;

type RowMenu = Box<dyn Fn(&SharedString) -> bool>;

/// Where a view keeps a key list, and what its rows do: the keys' one way in.
pub struct Keys<V> {
    owner: Rc<dyn Fn(&mut V) -> &mut KeyList>,
    act: RowAct<V>,
    toggle: Option<RowAct<V>>,
    count: usize,
    page: usize,
    rows: Option<Rc<Rows<V>>>,
    start: Option<SharedString>,
    /// What a move does to the row it lands on (`opens_as_it_moves`).
    live: Option<(usize, RowAct<V>)>,
    tree: Option<Rc<Tree<V>>>,
}

impl<V> Clone for Keys<V> {
    fn clone(&self) -> Self {
        Self {
            owner: Rc::clone(&self.owner),
            act: Rc::clone(&self.act),
            toggle: self.toggle.clone(),
            count: self.count,
            page: self.page,
            rows: self.rows.clone(),
            start: self.start.clone(),
            live: self.live.clone(),
            tree: self.tree.clone(),
        }
    }
}

/// What holds a key list's keyboard place (its focus handle).
enum Holder {
    /// The list's frame: a list as tall as its rows (`Keys::list`).
    Frame,
    /// A row in view (`Keys::fill`): so a press on the blank room under the rows is the page's.
    FirstInRange,
    /// A visible active row holds focus so its menu can return the keyboard to it.
    Active(usize),
    /// A measured list builds one row at a time. When the active row is
    /// offscreen or gone, the first visible object holds the list's focus.
    Top(usize),
}

/// Where a list's rows find the open row menu as they are made.
enum Menus {
    /// The view is asked, as each row comes into view (a virtual list lays out its rows after
    /// the view's draw).
    Asked,
    /// Made with the rows, in the view's own draw (`Keys::column`): the open row and its menu.
    Made(std::cell::RefCell<Option<(usize, AnyElement)>>),
}

/// The id of the menu of the row of object `id` in the list `list`.
fn menu_id(list: &ElementId, id: &str) -> ElementId {
    ElementId::NamedChild(
        std::sync::Arc::new(list.clone()),
        SharedString::from(format!("menu:{id}")),
    )
}

impl<V: 'static> Keys<V> {
    /// The mark its rows take (`Row::listed`): a row with it is one of this list's.
    pub fn listed(&self) -> super::list::Listed {
        let slot = self
            .rows
            .as_ref()
            .and_then(|rows| rows.trigger.as_ref())
            .map(|(_, slot)| slot.clone());
        super::list::Listed::in_list(self.tree.is_some(), slot)
    }

    /// A list of `count` rows, `page` of them in view at most, kept at `owner`; `act` is what a
    /// row does (a press on the row does the same).
    pub fn new(
        count: usize,
        page: usize,
        owner: impl Fn(&mut V) -> &mut KeyList + 'static,
        act: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        Self {
            owner: Rc::new(owner),
            act: Rc::new(act),
            toggle: None,
            count,
            page,
            rows: None,
            start: None,
            live: None,
            tree: None,
        }
    }

    /// Rows with a separate checkbox use Space for the box. Enter still opens the row.
    pub fn toggle_on_space(
        mut self,
        toggle: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        self.toggle = Some(Rc::new(toggle));
        self
    }

    /// Follow objects by identity even when this list has no row commands.
    pub fn indexed<I: RowIds + 'static>(self, index: impl Fn(&mut V) -> Rc<I> + 'static) -> Self {
        self.rows_with_controls(index, |_, _| Vec::new())
    }

    /// The page already draws the controls. The same commands remain
    /// available by key, right-click and the Menu key.
    pub fn rows_with_controls<I: RowIds + 'static>(
        self,
        index: impl Fn(&mut V) -> Rc<I> + 'static,
        commands: impl Fn(&mut V, &str) -> Vec<RowCommand<V>> + 'static,
    ) -> Self {
        self.bind(index, None, move |view, id| commands(view, id))
    }

    /// Every object has a menu. A heading has no object and no trigger.
    pub fn rows<I: RowIds + 'static>(
        self,
        index: impl Fn(&mut V) -> Rc<I> + 'static,
        commands: impl Fn(&mut V, &str) -> Vec<RowCommand<V>> + 'static,
    ) -> Self {
        self.bind(index, Some(Box::new(|_| true)), move |view, id| {
            commands(view, id)
        })
    }

    /// One identity check decides both whether to draw the trigger and
    /// which object can receive a command. Keep it cheap. Only a press
    /// reads files and makes the commands, including for keyboard users.
    pub fn row_menus<I: RowIds + 'static, T: 'static>(
        self,
        index: impl Fn(&mut V) -> Rc<I> + 'static,
        target: impl Fn(&SharedString) -> Option<T> + 'static,
        commands: impl Fn(&mut V, T) -> Vec<RowCommand<V>> + 'static,
    ) -> Self {
        let target = Rc::new(target);
        let visible = target.clone();
        self.bind(
            index,
            Some(Box::new(move |id| visible(id).is_some())),
            move |view, id| target(id).map_or_else(Vec::new, |target| commands(view, target)),
        )
    }

    fn bind<I: RowIds + 'static>(
        mut self,
        index: impl Fn(&mut V) -> Rc<I> + 'static,
        trigger: Option<RowMenu>,
        commands: impl Fn(&mut V, &SharedString) -> Vec<RowCommand<V>> + 'static,
    ) -> Self {
        self.rows = Some(Rc::new(Rows {
            index: Box::new(move |view| index(view) as Rc<dyn RowIds>),
            trigger: trigger.map(|show| (show, super::list::MenuSlot::default())),
            commands: Box::new(commands),
        }));
        self
    }

    /// Each move opens the row it lands on with `open` (Lookup's results: the reader shows each
    /// match as the arrows reach it, and the list stays open). The keyboard stays where it is.
    /// When only a prefix is listed, `open` reveals the rest on reaching a row beyond it.
    pub fn opens_as_it_moves(
        mut self,
        total: usize,
        open: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        self.live = Some((total, Rc::new(open)));
        self
    }

    /// Add Left and Right to a tree list. Read only the current node and its neighbour.
    pub fn tree(
        mut self,
        node: fn(&V, usize) -> Option<TreeNode>,
        set_open: fn(&mut V, usize, bool),
    ) -> Self {
        self.tree = Some(Rc::new(Tree { node, set_open }));
        self
    }

    fn tree_key(&self, view: &mut V, tree: &Tree<V>, key: TreeKey) -> bool {
        let Some(at) = self.active(view).or_else(|| {
            let list = (self.owner)(view);
            let top = list.top_row(list.objects.measured.as_ref()?);
            (top < self.count).then(|| self.object_row(view, top, true))
        }) else {
            return false;
        };
        let Some(node) = (tree.node)(view, at) else {
            return false;
        };
        match (key, node.open) {
            (TreeKey::Left, Some(true)) | (TreeKey::Right, Some(false)) => {
                self.track_active(view, at);
                // Keep a visible branch still. Reveal an offscreen branch after
                // the rebuilt list restores its position from before the fold.
                let list = (self.owner)(view);
                if list.objects.measured.is_none() {
                    list.reveal(at);
                } else if list.visible_active().is_none() {
                    list.objects.reflow = Some(at);
                }
                (tree.set_open)(view, at, matches!(key, TreeKey::Right));
            }
            (TreeKey::Left, _) => {
                if let Some(parent) = node.parent {
                    self.set_active(view, parent);
                }
            }
            (TreeKey::Right, Some(true)) => {
                if at + 1 < self.count
                    && (tree.node)(view, at + 1).is_some_and(|child| child.parent == Some(at))
                {
                    self.set_active(view, at + 1);
                }
            }
            (TreeKey::Right, None) => {}
        }
        true
    }

    /// The object the arrows start from while no row is active: the open object.
    pub fn start_at(mut self, id: Option<impl Into<SharedString>>) -> Self {
        self.start = id.map(Into::into);
        self
    }

    /// Move the keyboard to a row and bring it into view.
    pub fn set_active(&self, view: &mut V, row: usize) {
        self.track_active(view, row);
        (self.owner)(view).reveal(row);
    }

    /// A new search supplies a default. On a refresh, replace only the
    /// default. Once the user moves, the index follows their choice by id.
    pub fn suggest(&self, view: &mut V, row: Option<usize>, reveal: bool) {
        if matches!((self.owner)(view).active, ActiveRow::Chosen(_)) {
            self.follow(view);
            return;
        }
        (self.owner)(view).reset();
        if let Some(row) = row {
            self.track_active(view, row);
            if reveal {
                (self.owner)(view).reveal(row);
            }
        }
        (self.owner)(view).mark_suggested();
    }

    /// The active row, as the page draws it.
    pub fn active(&self, view: &mut V) -> Option<usize> {
        (self.owner)(view).active(self.count)
    }

    /// What row `row` does: a press on the row calls it, as Enter on the active row does.
    /// A press on a row gives the list the keyboard, so the arrows go on from that row.
    pub fn act(&self, view: &mut V, row: usize, window: &mut Window, cx: &mut Context<V>) {
        let focus = (self.owner)(view).focus_handle(cx, true);
        window.focus(&focus, cx);
        self.act_on(view, row, window, cx);
    }

    /// What row `row` does, from a key: the keyboard stays where it is (the list, or its search).
    fn act_on(&self, view: &mut V, row: usize, window: &mut Window, cx: &mut Context<V>) {
        self.set_active(view, row);
        (self.act)(view, row, window, cx);
    }

    /// Move the keyboard to a row without scrolling, e.g. after a refresh or a pointer press.
    pub fn track_active(&self, view: &mut V, row: usize) {
        let id = self
            .rows
            .as_ref()
            .and_then(|rows| (rows.index)(view).id(row));
        (self.owner)(view).track_row(row, id);
    }

    /// The keyboard follows the object by id. A fold or a background update
    /// can change its row while the user is reading elsewhere in the list.
    fn follow(&self, view: &mut V) {
        let Some(rows) = &self.rows else {
            return;
        };
        let Some(id) = (self.owner)(view).objects.active_id.clone() else {
            return;
        };
        let now = (rows.index)(view).row_of(&id);
        let list = (self.owner)(view);
        match now {
            Some(row) if list.suggested() => list.active = ActiveRow::Suggested(Some(row)),
            Some(row) => list.active = ActiveRow::Chosen(row),
            None => list.reset(),
        }
    }

    /// The nearest row from `row` that is an object, going `down` first, then the other way: a
    /// group's heading is no stop for the keyboard. Costs the headings it passes.
    fn object_row(&self, view: &mut V, row: usize, down: bool) -> usize {
        let Some(rows) = self.rows.clone() else {
            return row;
        };
        let index = (rows.index)(view);
        let is_object = |_: &mut V, at: usize| index.id(at).is_some();
        if is_object(view, row) {
            return row;
        }
        let ahead: Box<dyn Iterator<Item = usize>> = if down {
            Box::new(row + 1..self.count)
        } else {
            Box::new((0..row).rev())
        };
        let behind: Box<dyn Iterator<Item = usize>> = if down {
            Box::new((0..row).rev())
        } else {
            Box::new(row + 1..self.count)
        };
        ahead
            .chain(behind)
            .find(|&at| is_object(view, at))
            .unwrap_or(row)
    }

    /// Do `key` to object `id` (the active row's object when `None`); true when the list took
    /// it. The object is found by its id in the page's current rows, never by a row number: a
    /// key pressed again before the list draws again cannot reach the object that moved into
    /// the row.
    fn command(
        &self,
        view: &mut V,
        key: RowGesture,
        id: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> bool {
        let Some(rows) = self.rows.clone() else {
            return false;
        };
        let Some(id) = id.or_else(|| (self.owner)(view).objects.active_id.clone()) else {
            return false;
        };
        let Some(row) = (rows.index)(view).row_of(&id) else {
            return false;
        };
        let mut commands = (rows.commands)(view, &id);
        if key == RowGesture::Menu {
            if commands.is_empty() {
                return false;
            }
            self.set_active(view, row);
            let list = (self.owner)(view);
            let Some(list_id) = list.objects.id.clone() else {
                return false;
            };
            let items = commands
                .into_iter()
                .map(|command| command.into_item(&id, cx))
                .collect();
            list.objects.menu = Some(OpenRowMenu {
                object: id.clone(),
                items,
            });
            super::menu::open_popup(menu_id(&list_id, &id), window, cx);
            return true;
        }
        let RowGesture::Command(key) = key else {
            return false;
        };
        let Some(at) = commands.iter().position(|command| command.key == Some(key)) else {
            return false;
        };
        let command = commands.swap_remove(at);
        if command.blocked.is_none() {
            (command.act)(view, window, cx);
        }
        true
    }

    /// The menu of the row whose menu is open, if it is row `row`: its commands, each with its
    /// key.
    fn menu(
        &self,
        view: &mut V,
        list_id: &ElementId,
        row: usize,
        window: &Window,
        cx: &mut Context<V>,
    ) -> Option<AnyElement> {
        let rows = self.rows.as_ref()?;
        let object = (self.owner)(view).objects.menu.as_ref()?.object.clone();
        let id = menu_id(list_id, &object);
        if !super::menu::is_open(&id, window, cx) {
            (self.owner)(view).objects.menu = None;
            return None;
        }
        if (rows.index)(view).id(row).as_ref() != Some(&object) {
            return None;
        }
        let open = (self.owner)(view).objects.menu.as_ref()?;
        let menu = open
            .items
            .iter()
            .cloned()
            .fold(super::LayerMenu::new(id), super::LayerMenu::item);
        Some(menu.into_any_element())
    }

    /// The handler of keys typed in the field (`from_field`) or in the list.
    fn handler(
        &self,
        from_field: bool,
        cx: &mut Context<V>,
    ) -> impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static {
        let keys = self.clone();
        cx.listener(move |view, event: &KeyDownEvent, window, cx| {
            let list = (keys.owner)(view);
            if from_field {
                // The field that controls the list: while it has the keyboard, the active row
                // shows its mark (`framed`).
                list.objects.field = window.focused(cx);
            } else if !list.focus_handle(cx, true).is_focused(window) {
                // A control inside a row (a link, a button) has the keyboard: its Enter and
                // Space are its own, and no row command acts.
                return;
            }
            if keys.on_key(view, &event.keystroke, from_field, window, cx) {
                cx.stop_propagation();
                cx.notify();
            }
        })
    }

    /// A list key that the page heard while nothing in it held the keyboard (the Library's page
    /// area): the list takes the keyboard and the key, as if it were typed there. Whether the
    /// list took the key.
    pub fn page_key(
        &self,
        view: &mut V,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> bool {
        let focus = (self.owner)(view).focus_handle(cx, true);
        window.focus(&focus, cx);
        let taken = self.on_key(view, keystroke, false, window, cx);
        if taken {
            cx.notify();
        }
        taken
    }

    /// What `keystroke` does to the list, typed in its field (`from_field`) or in the list: the
    /// one rule of every key list. Whether the list took it.
    fn on_key(
        &self,
        view: &mut V,
        keystroke: &Keystroke,
        from_field: bool,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> bool {
        // The active row is its object's row now, before any key reads it.
        self.follow(view);
        if !from_field
            && let Some(tree) = &self.tree
            && let Some(key) =
                super::key_table::find(TREE_KEYS, &keystroke.key, keystroke.modifiers, false)
        {
            return self.tree_key(view, tree, key);
        }
        // In search, preserve the field's editing commands. The active row may
        // also offer a distinct Ctrl+Enter action alongside Enter.
        let ctrl = keystroke.modifiers.secondary(cx);
        let found = super::key_table::find(ROW_KEYS, &keystroke.key, keystroke.modifiers, ctrl)
            .filter(|key| !matches!(key, RowGesture::Move | RowGesture::Open))
            .filter(|key| {
                !from_field
                    || matches!(
                        key,
                        RowGesture::Menu | RowGesture::Command(RowAction::Alternate)
                    )
            });
        if let Some(key) = found {
            return self.command(view, key, None, window, cx);
        }
        let moves = matches!(
            keystroke.key.as_str(),
            "up" | "down" | "pageup" | "pagedown"
        ) && !keystroke.modifiers.modified();
        let idle = self.active(view).is_none();
        let start = match (&self.rows, &self.start) {
            (Some(rows), Some(id)) if moves && idle => (rows.index)(view).row_of(id),
            _ => None,
        }
        .filter(|&row| row < self.count);
        if let Some(row) = start {
            // The first move starts at the open object's row.
            self.set_active(view, row);
            if let Some((_, open)) = &self.live {
                open(view, row, window, cx);
            }
            return true;
        }
        let list = (self.owner)(view);
        let count = self.live.as_ref().map_or(self.count, |(total, _)| *total);
        match list.key(keystroke, count, self.page, from_field) {
            None => return false,
            Some(ListEffect::Select(row)) => {
                let down = !matches!(keystroke.key.as_str(), "up" | "pageup" | "home");
                // A row beyond the preview has no object in this frame's index.
                // The live list binds it in the expanded index on the next draw.
                let row = if row < self.count {
                    let row = self.object_row(view, row, down);
                    self.set_active(view, row);
                    row
                } else {
                    row
                };
                if let Some((_, open)) = &self.live {
                    open(view, row, window, cx);
                }
            }
            Some(ListEffect::Open(row)) => {
                if keystroke.key == "space"
                    && let Some(toggle) = &self.toggle
                {
                    toggle(view, row, window, cx);
                } else {
                    self.act_on(view, row, window, cx);
                }
            }
        }
        true
    }

    /// `field` (the list's search) with the list's keys: Up, Down, Page Up, Page Down and Enter
    /// (`TextField::list_keys`: none while an input method composes).
    pub fn field(&self, field: super::TextField, cx: &mut Context<V>) -> Div {
        div().child(field.list_keys(self.handler(true, cx)))
    }

    /// Each row as the list draws it: the page's row, the ring of the active row while the list
    /// has the keyboard, the row's menu while it is open (under the row), and the pointer's
    /// gestures: a right-click opens the same menu Shift+F10 does, and a middle click or a
    /// Ctrl+click opens the row's object beside, in Lookup, where it has that command. One
    /// function for every key list, so a list cannot lack them or do them differently.
    fn framed<R: IntoElement + 'static>(
        &self,
        list_id: &ElementId,
        view: &mut V,
        holder: Holder,
        rows: impl Fn(Range<usize>, &mut Window, &mut App) -> Vec<R> + 'static,
        menus: Menus,
        cx: &mut Context<V>,
    ) -> impl Fn(Range<usize>, &mut Window, &mut App) -> Vec<AnyElement> + 'static {
        let keys = self.clone();
        let list_id = list_id.clone();
        let entity = cx.entity().downgrade();
        let focus = (self.owner)(view).focus_handle(cx, true);
        let field = (self.owner)(view).objects.field.clone();
        let copied = (self.owner)(view)
            .objects
            .copied
            .as_ref()
            .and_then(super::Copied::owner)
            .map(|(id, _)| id.clone());
        let active = self.active(view);
        let index = self.rows.as_ref().map(|rows| (rows.index)(view));
        // A measured list builds one row per call, starting at its scroll top.
        // Remember the first real stop across those calls for this draw only.
        let measured_stop = std::cell::OnceCell::new();
        move |range, window, cx| {
            // The keyboard's row shows its ring while the list has the keyboard, or its search
            // field does (the field moves the active row: the DM sees which one Enter takes).
            let ring =
                row_has_keyboard(&focus, field.as_ref().filter(|_| active.is_some()), window);
            let in_range = active.filter(|row| range.contains(row));
            let mut range_stop = None;
            let drawn = rows(range.clone(), window, cx);
            range
                .zip(drawn)
                .map(|(at, row)| {
                    visit();
                    let c = colors();
                    let object = index.as_ref().and_then(|index| index.id(at));
                    let receipt = copied.is_some() && copied == object;
                    let gesture = |object: &SharedString, key: RowGesture| {
                        let (keys, entity, object) = (keys.clone(), entity.clone(), object.clone());
                        move |window: &mut Window, cx: &mut App| {
                            let _ = entity.update(cx, |view, cx| {
                                if keys.command(view, key, Some(object.clone()), window, cx) {
                                    cx.notify();
                                }
                            });
                        }
                    };
                    const GROUP: &str = "list-actions";
                    let toggle = object
                        .as_ref()
                        .and_then(|id| {
                            let (show, slot) = keys.rows.as_ref()?.trigger.as_ref()?;
                            show(id).then_some((id, slot))
                        })
                        .map(|(id, slot)| {
                            let menu = gesture(id, RowGesture::Menu);
                            let menu_id = menu_id(&list_id, id);
                            let expanded = super::menu::is_open(&menu_id, window, cx);
                            let button = ElementId::NamedChild(
                                std::sync::Arc::new(menu_id.clone()),
                                "actions".into(),
                            );
                            let button = if active == Some(at) {
                                super::IconButton::more(button, "the selected row")
                            } else {
                                super::IconButton::overflow(button, "More row actions")
                            }
                            .listed(keys.listed())
                            .row_menu(&menu_id, window, cx)
                            .on_click(move |_, window, cx| {
                                menu(window, cx);
                                cx.stop_propagation();
                            });
                            let button = div()
                                .flex_none()
                                .child(button)
                                .when(active != Some(at) && !expanded, |slot| {
                                    slot.invisible().group_hover(GROUP, |slot| slot.visible())
                                });
                            (slot, button)
                        });
                    let row = row.into_any_element();
                    let row = match toggle {
                        Some((slot, button)) => {
                            let menu = super::h_flex()
                                .flex_none()
                                .when(receipt, |slot| {
                                    slot.pl(crate::gui::theme::XS)
                                        .child(super::secondary_text("Copied"))
                                })
                                .child(button);
                            slot.attach(row, menu)
                        }
                        None if receipt => super::h_flex()
                            .gap(crate::gui::theme::XS)
                            .child(div().flex_1().min_w_0().child(row))
                            .child(super::secondary_text("Copied").flex_none())
                            .into_any_element(),
                        None => row,
                    };
                    let mut frame = div()
                        .id(ElementId::NamedChild(
                            std::sync::Arc::new(list_id.clone()),
                            SharedString::from(format!("row-{at}")),
                        ))
                        .relative()
                        .group(GROUP)
                        .w_full()
                        .child(row);
                    // After an object goes away the list keeps the keyboard, but no
                    // other object inherits its commands. Skip headings and empty
                    // slots without searching beyond the rows being drawn.
                    let stop = index.is_none() || object.is_some();
                    let holds = match holder {
                        Holder::Frame => false,
                        Holder::FirstInRange => in_range.map_or_else(
                            || stop && *range_stop.get_or_insert(at) == at,
                            |row| row == at,
                        ),
                        Holder::Active(row) => row == at,
                        Holder::Top(first) => {
                            at >= first && stop && *measured_stop.get_or_init(|| at) == at
                        }
                    };
                    if holds {
                        frame = frame.track_focus(&focus);
                    }
                    if ring && active.map_or(holds, |row| row == at) {
                        // The keyboard's row: the ring inside its edge, over its content.
                        frame = frame.child(super::target(
                            div()
                                .absolute()
                                .inset_0()
                                .rounded(RADIUS_CONTROL)
                                .border(FOCUS_WIDTH)
                                .border_color(c.focus),
                            "Keyboard row",
                        ));
                    }
                    let Some(object) = object else {
                        return frame.into_any_element();
                    };
                    let menu = gesture(&object, RowGesture::Menu);
                    let beside = gesture(&object, RowGesture::Command(RowAction::Beside));
                    let held = gesture(&object, RowGesture::Command(RowAction::Beside));
                    frame = frame
                        .on_mouse_down(gpui::MouseButton::Right, move |_, window, cx| {
                            menu(window, cx);
                        })
                        .on_mouse_up(gpui::MouseButton::Middle, move |_, window, cx| {
                            beside(window, cx);
                        })
                        // Ctrl+click is the row's beside, before the row's own press hears it.
                        .capture_any_mouse_down(move |event, window, cx| {
                            if event.button == gpui::MouseButton::Left
                                && event.modifiers.secondary(cx)
                            {
                                held(window, cx);
                                cx.stop_propagation();
                            }
                        });
                    let menu = match &menus {
                        Menus::Asked => entity
                            .update(cx, |view, cx| keys.menu(view, &list_id, at, window, cx))
                            .ok()
                            .flatten(),
                        Menus::Made(made) => {
                            let mut made = made.borrow_mut();
                            match made.take() {
                                Some((row, menu)) if row == at => Some(menu),
                                other => {
                                    *made = other;
                                    None
                                }
                            }
                        }
                    };
                    frame.children(menu).into_any_element()
                })
                .collect()
        }
    }

    /// The list, one `Row` for each index in view (`row`): each row is `Row::listed`, `row_height`
    /// tall, and a press on it acts as the keys do. A row says itself whether it is `selected`
    /// (the active one, where it is not an open object's row).
    pub fn list(
        &self,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        view: &mut V,
        row_height: Pixels,
        row: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) -> Option<Row> + 'static,
        cx: &mut Context<V>,
    ) -> AnyElement {
        let keys = self.clone();
        let rows = visible_rows(cx, move |view, at, window, cx| {
            Some(
                row(view, at, window, cx)?
                    .bind(&keys, at, cx.weak_entity())
                    .height(row_height),
            )
        });
        self.list_of(id, name, view, row_height, rows, cx)
    }

    /// `list`, for rows the caller makes whole (`rows` makes the rows of a range in view, each
    /// `row_height` tall); the list is as tall as its rows, `page` rows at most.
    pub fn list_of<R: IntoElement + 'static>(
        &self,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        view: &mut V,
        row_height: Pixels,
        rows: impl Fn(Range<usize>, &mut Window, &mut App) -> Vec<R> + 'static,
        cx: &mut Context<V>,
    ) -> AnyElement {
        let id = id.into();
        self.follow(view);
        (self.owner)(view).objects.id = Some(id.clone());
        let rows = self.framed(&id, view, Holder::Frame, rows, Menus::Asked, cx);
        let handler = self.handler(false, cx);
        let list = (self.owner)(view);
        let ring = list.active(self.count).is_none();
        list.draw_list(
            id,
            name,
            (self.count, Some((row_height, self.page)), ring),
            rows,
            handler,
        )
    }

    /// `list`, for a page's list that fills its column (World, Timeline, Party): its height is
    /// its parent's.
    pub fn fill<R: IntoElement + 'static>(
        &self,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        view: &mut V,
        rows: impl Fn(Range<usize>, &mut Window, &mut App) -> Vec<R> + 'static,
        cx: &mut Context<V>,
    ) -> AnyElement {
        let id = id.into();
        self.follow(view);
        (self.owner)(view).objects.id = Some(id.clone());
        let rows = self.framed(&id, view, Holder::FirstInRange, rows, Menus::Asked, cx);
        let handler = self.handler(false, cx);
        let name = name.into();
        let element = self.frame(view, &id, &name, handler).child(uniform_column(
            id,
            (self.owner)(view).scroll(),
            self.count,
            rows,
        ));
        super::target(element, name).into_any_element()
    }

    /// A page list's frame: the list's keys and its accessible name. A row in view holds the
    /// list's keyboard place (`Holder`), so a press on the blank room under the rows does not
    /// take the keyboard: it goes to the page area, as a press on any blank room does. A press on
    /// a row does take it (`act`), and the keyboard's row has the ring.
    fn frame(
        &self,
        _view: &mut V,
        id: &ElementId,
        name: &SharedString,
        handler: impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static,
    ) -> gpui::Stateful<Div> {
        div()
            .id(ElementId::NamedChild(
                std::sync::Arc::new(id.clone()),
                "keys".into(),
            ))
            .role(if self.tree.is_some() {
                gpui::Role::Tree
            } else {
                gpui::Role::ListBox
            })
            .aria_label(name.clone())
            .border(FOCUS_WIDTH)
            .border_color(gpui::transparent_black())
            .capture_key_down(handler)
            .size_full()
    }

    /// A short list whose rows are all built (a column of packages, a page's sections): `rows`
    /// holds one element for each of the list's `count` rows, of any heights, in a column as tall
    /// as they are. The column around it scrolls. Use `list`, `fill` or `measured` for lists
    /// that grow with the campaign or a search. They build only the rows in view.
    pub fn column(
        &self,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        view: &mut V,
        rows: Vec<AnyElement>,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> AnyElement {
        let id = id.into();
        let name = name.into();
        debug_assert_eq!(
            rows.len(),
            self.count,
            "each keyboard row needs its element"
        );
        self.follow(view);
        (self.owner)(view).objects.id = Some(id.clone());
        let rows = self.ready_rows(&id, view, 0, rows, window, cx);
        let handler = self.handler(false, cx);
        let element = self
            .frame(view, &id, &name, handler)
            .h_auto()
            .flex()
            .flex_col()
            .children(rows);
        super::target(element, name).into_any_element()
    }

    /// Frame rows the caller has already built, preserving their full-list
    /// indices even when the viewport starts in the middle of a strip.
    fn ready_rows(
        &self,
        id: &ElementId,
        view: &mut V,
        start: usize,
        rows: Vec<AnyElement>,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Vec<AnyElement> {
        let end = start + rows.len();
        let built = std::cell::RefCell::new(rows);
        // The rows are made now, in the view's own draw: the open menu is made here too, not
        // asked of the view while it draws.
        let made = self.rows.as_ref().and_then(|rows| {
            let index = (rows.index)(view);
            let open = (self.owner)(view).objects.menu.as_ref()?;
            let row = index.row_of(&open.object)?;
            Some((row, self.menu(view, id, row, window, cx)?))
        });
        let framed = self.framed(
            id,
            view,
            Holder::FirstInRange,
            move |_, _, _| std::mem::take(&mut *built.borrow_mut()),
            Menus::Made(std::cell::RefCell::new(made)),
            cx,
        );
        framed(start..end, window, cx)
    }

    /// Horizontal list of equal-width choices. An ordinary wheel, a horizontal
    /// gesture or a scrollbar drag moves the strip without changing the choice.
    /// Left and Right walk the same objects as Up and Down. Return the range
    /// of whole cards so a host can identify an offscreen selection.
    pub fn strip(
        &self,
        (id, name): (&'static str, &'static str),
        view: &mut V,
        (room, width): (Pixels, Pixels),
        row: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) -> AnyElement,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> (AnyElement, Range<usize>) {
        use crate::gui::theme::SCROLL_BAR_WIDTH;
        use gpui_component::scroll::ScrollableElement as _;

        self.follow(view);
        let id = ElementId::from(id);
        let list = (self.owner)(view);
        list.objects.id = Some(id.clone());
        let active = list.active(self.count);
        let focus = list.focus_handle(cx, true);
        let strip = list.objects.strip.get_or_insert_with(Default::default);
        let scroll = &strip.scroll;
        let extent = width * self.count as f32;
        let overflow = extent > room;
        let mut left = -scroll.offset().x;
        // Reveal once per move or resize. A wheel must be free to take
        // even the selected object out of view afterwards.
        let target = active.map(|at| (at, room, width));
        if let Some((at, ..)) = target
            && (strip.revealed != target || super::focus::due(&focus, window, cx))
        {
            let start = width * at as f32;
            left = left.min(start).max(start + width - room);
        }
        strip.revealed = target;
        let left = left.clamp(Pixels::ZERO, (extent - room).max(Pixels::ZERO));
        scroll.set_offset(gpui::point(-left, Pixels::ZERO));
        let scroll = scroll.clone();
        let start = (left / width).floor() as usize;
        let end = (((left + room) / width).ceil() as usize).min(self.count);
        // The spacers represent all the objects outside the viewport.
        let rows = (start..end).map(|at| row(view, at, window, cx)).collect();
        let rows = self.ready_rows(&id, view, start, rows, window, cx);
        let (before, after) = super::scroll::takes_asks(&scroll, gpui::Axis::Horizontal);
        let handler = self.handler(false, cx);
        let element = self
            .frame(view, &id, &name.into(), move |event, window, cx| {
                let direction = match event.keystroke.key.as_str() {
                    "left" => "up",
                    "right" => "down",
                    _ => return handler(event, window, cx),
                };
                let mut event = event.clone();
                event.keystroke.key = direction.to_owned();
                handler(&event, window, cx);
            })
            .border_0()
            .relative()
            .child(before)
            .child(
                super::h_flex()
                    .id(id)
                    .w_full()
                    .overflow_x_scroll()
                    .track_scroll(&scroll)
                    .child(div().flex_none().w(width * start as f32))
                    .children(
                        rows.into_iter()
                            .map(|row| div().flex_none().w(width).child(row)),
                    )
                    .child(div().flex_none().w(width * (self.count - end) as f32)),
            )
            .child(after)
            .when(overflow, |line| {
                line.pb(SCROLL_BAR_WIDTH).horizontal_scrollbar(&scroll)
            });
        let whole =
            (left / width).ceil() as usize..(((left + room) / width).floor() as usize).min(end);
        (super::target(element, name).into_any_element(), whole)
    }

    /// `fill`, for rows of their own heights (World's headings and notes): `state` is the
    /// page's `ListState`, spliced when the rows change; `row` makes one row as it comes into
    /// view. A row whose object is `None` (a heading) is no stop for the keys.
    pub fn measured(
        &self,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        view: &mut V,
        state: &gpui::ListState,
        row: impl Fn(usize, &mut Window, &mut App) -> AnyElement + 'static,
        cx: &mut Context<V>,
    ) -> AnyElement {
        let id = id.into();
        let name = name.into();
        let list = (self.owner)(view);
        list.objects.measured = Some(state.clone());
        let columns = list.objects.columns.clone();
        list.objects.id = Some(id.clone());
        self.follow(view);
        let list = (self.owner)(view);
        if let Some(row) = list.objects.reflow.take()
            && list.active.row() == Some(row)
        {
            list.reveal(row);
        }
        // The list must still receive keys if the active row is offscreen.
        let holder = list
            .visible_active()
            .map_or_else(|| Holder::Top(list.top_row(state)), Holder::Active);
        let rows = self.framed(
            &id,
            view,
            holder,
            move |range: Range<usize>, window: &mut Window, cx: &mut App| {
                range.map(|at| row(at, window, cx)).collect::<Vec<_>>()
            },
            Menus::Asked,
            cx,
        );
        let handler = self.handler(false, cx);
        let element =
            self.frame(view, &id, &name, handler)
                .child(super::virtual_list::measured_column(
                    id,
                    state,
                    move |at, window, cx| {
                        let mut cell =
                            |i| rows(i..i + 1, window, cx).pop().expect("one measured row");
                        let Some(line) = columns.as_ref().and_then(|plan| plan.lines.get(at))
                        else {
                            return cell(at);
                        };
                        if !line.split {
                            return cell(line.first);
                        }
                        let slot = || div().flex_1().min_w_0();
                        super::flex_row()
                            .w_full()
                            .child(slot().child(cell(line.first)))
                            .child(
                                div()
                                    .w(crate::gui::theme::HAIRLINE_WIDTH)
                                    .bg(colors().hairline),
                            )
                            .child(slot().children(line.second.map(cell)))
                            .into_any_element()
                    },
                ));
        super::target(element, name).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{KeyList, ListEffect};
    use gpui::Keystroke;

    fn key(list: &mut KeyList, key: &'static str, from_field: bool) -> Option<ListEffect> {
        list.key(&Keystroke::parse(key).unwrap(), 40, 10, from_field)
    }

    #[test]
    fn keys_move_one_active_row_and_act_on_it() {
        let mut list = KeyList::default();
        assert_eq!(key(&mut list, "enter", true), None, "no row is active yet");
        assert_eq!(key(&mut list, "down", true), Some(ListEffect::Select(0)));
        assert_eq!(list.active(40), Some(0));
        assert_eq!(
            key(&mut list, "pagedown", true),
            Some(ListEffect::Select(10))
        );
        assert_eq!(list.active(40), Some(10));
        assert_eq!(
            key(&mut list, "end", true),
            None,
            "End moves the caret in the field"
        );
        assert_eq!(
            key(&mut list, "space", true),
            None,
            "Space types in the field"
        );
        assert_eq!(key(&mut list, "end", false), Some(ListEffect::Select(39)));
        assert_eq!(list.active(40), Some(39));
        assert_eq!(key(&mut list, "down", false), Some(ListEffect::Select(39)));
        assert_eq!(list.active(40), Some(39), "the last row stays the last");
        assert_eq!(key(&mut list, "enter", true), Some(ListEffect::Open(39)));
        assert_eq!(key(&mut list, "space", false), Some(ListEffect::Open(39)));
        assert_eq!(key(&mut list, "home", false), Some(ListEffect::Select(0)));
        assert_eq!(list.active(40), Some(0));
        assert_eq!(key(&mut list, "tab", false), None, "Tab leaves the list");
        assert_eq!(key(&mut list, "ctrl-down", false), None);
        assert_eq!(list.active(3), Some(0));
        list.reset();
        assert_eq!(list.active(40), None);
        assert_eq!(key(&mut list, "up", true), Some(ListEffect::Select(39)));
        assert_eq!(
            list.active(40),
            Some(39),
            "Up from no row starts at the end"
        );
    }
}
