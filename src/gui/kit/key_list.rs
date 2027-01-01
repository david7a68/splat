use super::key_table::{Chord, Held, KeyRow};
use super::list::Item;
use super::virtual_list::{uniform_column, visible_rows};
use super::{ListCommand, Row};
use crate::gui::theme::{FOCUS_WIDTH, RADIUS_CONTROL, SCROLL_BAR_WIDTH, colors};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, Div, ElementId, FocusHandle, InteractiveElement, IntoElement,
    KeyDownEvent, KeyUpEvent, Keystroke, ParentElement, Pixels, SharedString, Stateful,
    StatefulInteractiveElement, Styled, UniformListScrollHandle, Window, div,
};
use std::ops::Range;
use std::rc::Rc;

const WALKS: &str = "KeyList";
const ENTER_WORDS: &str = "row-enter";
const SPACE_WORDS: &str = "row-space";

/// Read before the Keys panel takes focus. Without a separate Space action,
/// both keys do what a click on the row does.
pub fn action_words(window: &Window) -> (Option<SharedString>, Option<SharedString>) {
    let stack = window.context_stack();
    let list = stack.iter().rev().find(|context| context.contains(WALKS));
    let get = |name| list.and_then(|context| context.get(name).cloned());
    (get(ENTER_WORDS), get(SPACE_WORDS))
}

pub(super) fn walking(window: &Window) -> bool {
    super::field::in_context(WALKS, window)
}

/// The active row of a list, its keyboard and its place. The active row follows its object's id.
#[derive(Default)]
pub struct KeyList {
    scroll: UniformListScrollHandle,
    active: Option<usize>,
    active_id: Option<SharedString>,
    /// The object open beside this list on its last draw.
    open: Option<SharedString>,
    /// Only a step with the keyboard starts this timer. A new target cancels it.
    reading: Option<gpui::Task<()>>,
    choice: Choice,
    pub(super) wrap_arrows: bool,
    focus: Option<FocusHandle>,
    field: Option<FocusHandle>,
    id: Option<ElementId>,
    copied: Option<super::Copied<SharedString>>,
    /// The row whose command could not act on the last key, and why.
    refused: Option<Refusal>,
    measured: Option<gpui::ListState>,
    columns: Option<(Rc<RowIndex>, Rc<[Line]>)>,
    /// The place of a strip, and the card that it shows next.
    strip: Option<(gpui::ScrollHandle, Option<usize>)>,
    /// The columns changed: keep the active row in view.
    reflow: bool,
}

struct Refusal {
    command: RowAction,
    object: SharedString,
    why: SharedString,
    reveal: bool,
}

#[derive(Default, PartialEq)]
enum Choice {
    #[default]
    Follow,
    /// The page ranked its results and may rank them again.
    Suggested,
    /// A press, a key or an act named this row.
    Target,
    /// The request waits while this list and the same reader stay on screen.
    Waiting,
}

/// One line of a list in two columns.
struct Line {
    first: usize,
    second: Option<usize>,
    split: bool,
}

impl KeyList {
    pub fn moving(key: &Keystroke) -> bool {
        ListCommand::from_key(key, false).is_some_and(|act| act != ListCommand::Open)
            || super::key_table::find(TREE_KEYS, &key.key, key.modifiers, false).is_some()
    }

    pub fn menu_room(column: impl IntoElement) -> Div {
        super::layer::scroll_room(column, FOCUS_WIDTH)
    }

    pub fn menu_row_width(width: Pixels) -> Pixels {
        width - FOCUS_WIDTH * 2.0 - SCROLL_BAR_WIDTH - super::IconButton::SIZE
    }

    pub fn height_for_rows(height: Pixels, rows: usize) -> Pixels {
        height * rows as f32 + FOCUS_WIDTH * 2.0
    }

    /// Lay a wide list out in two columns: each run of `minimum` items or more fills the left
    /// column first. Returns the count of lines.
    pub fn two_columns(
        &mut self,
        rows: &Rc<RowIndex>,
        wide: bool,
        minimum: usize,
        item: impl Fn(usize) -> bool,
    ) -> usize {
        let count = rows.len();
        self.reflow |= wide != self.columns.is_some() && self.shown().is_some();
        self.columns = self.columns.take().filter(|_| wide);
        if let Some((_, lines)) = self.columns.as_ref().filter(|(of, _)| Rc::ptr_eq(of, rows)) {
            return lines.len();
        }
        if !wide {
            return count;
        }
        let mut lines = Vec::new();
        let mut start = 0;
        while start < count {
            let run = (start..count).take_while(|&row| item(row)).count().max(1);
            let split = run >= minimum;
            let left = if split { run.div_ceil(2) } else { run };
            lines.extend((start..start + left).map(|first| Line {
                first,
                second: Some(first + left).filter(|&row| split && row < start + run),
                split,
            }));
            start += run;
        }
        let count = lines.len();
        self.columns = Some((rows.clone(), lines.into()));
        count
    }

    pub fn full_line_in_columns(&self, row: usize) -> bool {
        self.line_of(row).is_some_and(|(_, line)| !line.split)
    }

    fn line_of(&self, row: usize) -> Option<(usize, &Line)> {
        let (_, lines) = self.columns.as_ref()?;
        let holds = |(_, line): &(usize, &Line)| line.first == row || line.second == Some(row);
        lines.iter().enumerate().find(holds)
    }

    fn line_for(&self, row: usize) -> usize {
        self.line_of(row).map_or(row, |(line, _)| line)
    }

    /// The active row, when a part of it is on screen.
    fn shown(&self) -> Option<usize> {
        let list = self.measured.as_ref()?;
        let row = self.active?;
        let line = list.bounds_for_item(self.line_for(row))?;
        list.viewport_bounds().intersects(&line).then_some(row)
    }

    fn top_row(&self, state: &gpui::ListState) -> usize {
        let top = state.logical_scroll_top().item_ix;
        let columns = self.columns.as_ref();
        let line = columns.and_then(|(_, lines)| lines.get(top));
        line.map_or(top, |line| line.first)
    }

    pub fn active(&self, count: usize) -> Option<usize> {
        self.active.filter(|&row| row < count)
    }

    pub fn reset(&mut self) {
        self.reading = None;
        self.active = None;
        self.active_id = None;
        self.choice = Choice::Follow;
        self.copied = None;
        self.refused = None;
    }

    pub fn copy_link(&mut self, id: SharedString, link: String, window: &mut Window, cx: &mut App) {
        self.copied = Some(super::Copied::write(id, link, window, cx));
    }

    /// The object of a copied link changed.
    pub fn forget_copy(&mut self) {
        self.copied = None;
    }

    pub fn copied_row(&self) -> Option<&str> {
        Some(self.copied.as_ref()?.owner()?)
    }

    /// The command that the key gave: a step has moved the active row.
    pub(super) fn key(
        &mut self,
        keystroke: &Keystroke,
        count: usize,
        page: usize,
        from_field: bool,
    ) -> Option<ListCommand> {
        let command = ListCommand::from_key(keystroke, from_field)?;
        if command == ListCommand::Open {
            self.active(count)?;
        } else {
            self.select(command.step(self.active, count, page, self.wrap_arrows)?);
        }
        Some(command)
    }

    pub fn scroll(&self) -> &UniformListScrollHandle {
        &self.scroll
    }

    pub fn page(&self, row_height: Pixels, fallback: usize) -> usize {
        let height = self.scroll.0.borrow().base_handle.bounds().size.height;
        if height > Pixels::ZERO {
            ((height / row_height).floor() as usize).max(1)
        } else {
            fallback
        }
    }

    /// A row by its place, for the kit only: a page chooses an object with [`Keys`].
    pub(super) fn select(&mut self, row: usize) {
        self.track_row(row, None);
        self.reveal(row);
    }

    pub fn replace_results(&mut self, row: Option<(usize, Option<SharedString>)>, reveal: bool) {
        self.reset();
        if let Some((row, id)) = row {
            self.track_row(row, id);
            if reveal {
                self.reveal(row);
            }
        }
    }

    fn track_row(&mut self, row: usize, id: Option<SharedString>) {
        self.reading = None;
        self.refused = None;
        self.active = Some(row);
        self.active_id = id;
        self.choice = Choice::Follow;
    }

    /// A named target wins the first time the keyboard arrives, including after
    /// a sort or an Undo whose button still has the keyboard during this draw.
    fn take_target(&mut self, changed: bool, window: &Window) -> bool {
        let take = match &self.choice {
            Choice::Target => true,
            Choice::Waiting => {
                !changed && self.focus.as_ref().is_some_and(|f| f.is_rendered(window))
            }
            _ => return false,
        };
        self.choice = if take && !self.focused(window) {
            Choice::Waiting
        } else {
            Choice::Follow
        };
        take
    }

    fn start_at<V>(&mut self, id: Option<&SharedString>, index: &dyn RowIds<V>) {
        if let Some(id) = id
            && let Some(row) = index.row_of(id)
        {
            self.track_row(row, Some(id.clone()));
        }
    }

    pub fn suggested(&self) -> bool {
        self.choice == Choice::Suggested
    }

    pub(super) fn mark_suggested(&mut self) {
        self.choice = Choice::Suggested;
    }

    fn reveal(&mut self, row: usize) {
        if let Some(strip) = &mut self.strip {
            return strip.1 = Some(row);
        }
        let row = self.line_for(row);
        match &self.measured {
            Some(state) => super::virtual_list::reveal(state, row),
            None => self
                .scroll
                .scroll_to_item(row, gpui::ScrollStrategy::Nearest),
        }
    }

    pub fn focus_handle(&mut self, cx: &App) -> FocusHandle {
        let focus = self
            .focus
            .get_or_insert_with(|| cx.focus_handle().tab_stop(true));
        focus.clone()
    }

    /// The same list stop while its first rows load. A press elsewhere wins.
    pub fn loading(&mut self, words: Div, window: &Window, cx: &mut App) -> Div {
        let focus = self.focus_handle(cx);
        super::pane_step::home(focus.clone(), window, cx);
        super::focus::tab_stop(words, &focus, super::focus::Ring::Edge, window, cx)
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        if let Some(focus) = &self.focus {
            window.focus(focus, cx);
        }
    }

    /// The keyboard came to the list. The wheel, a narrower pane or a save can have moved the active
    /// row out of view.
    pub(super) fn enter(&mut self, count: usize, window: &mut Window, cx: &mut App) {
        let focus = self.focus_handle(cx);
        if (super::focus::arrived(&focus, window, cx) || super::focus::due(&focus, window, cx))
            && let Some(row) = self.active(count)
        {
            self.reveal(row);
            super::refresh_next_frame(window);
        }
    }

    /// A short list whose owner draws and marks its rows. `enter` calls [`Self::enter`].
    pub(super) fn draw<R: IntoElement + 'static>(
        &mut self,
        (id, name): (ElementId, SharedString),
        row_height: Pixels,
        (count, page, removal): (usize, usize, Option<Div>),
        rows: impl Fn(Range<usize>, &mut Window, &mut App) -> Vec<R> + 'static,
        (handler, enter): (
            impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static,
            impl Fn(&(), &mut Window, &mut App) + 'static,
        ),
        cx: &App,
    ) -> AnyElement {
        // A fixed removal below the scrolling rows is another choice of this list.
        // Both must belong to the same focused list for an active descendant to be announced.
        let scrolling = (count > 0).then(|| {
            let rows = uniform_column(id.clone(), &self.scroll, count, rows);
            let height = Self::height_for_rows(row_height, count.min(page));
            let list = div().h(height).min_h_0().p(FOCUS_WIDTH).child(rows);
            super::target(list, name.clone())
        });
        let body = |frame: gpui::Stateful<Div>| {
            frame
                .h_auto()
                .min_h_0()
                .border_0()
                .relative()
                .flex()
                .flex_col()
                .children(scrolling)
                .children(removal)
        };
        let list = frame(&id, &name, gpui::Role::ListBox, handler, body, enter).key_context(WALKS);
        let keys = ElementId::from((id, "keys"));
        let focus = Some(self.focus_handle(cx));
        super::focus::stop(list, keys, focus, super::focus::Ring::Border).into_any_element()
    }

    pub fn focused(&self, window: &Window) -> bool {
        self.focus
            .as_ref()
            .is_some_and(|focus| focus.is_focused(window))
    }

    /// A search answer need not open its first match while this choice waits.
    pub fn pending_reader(&self, window: &Window) -> Option<&str> {
        self.reading.as_ref()?;
        self.keyboard_row(window)?;
        self.active_id.as_deref()
    }

    pub(super) fn keyboard_row(&self, window: &Window) -> Option<usize> {
        row_has_keyboard(self.focus.as_ref()?, self.field.as_ref(), window)
            .then_some(self.active)?
    }
}

fn row_has_keyboard(focus: &FocusHandle, field: Option<&FocusHandle>, window: &Window) -> bool {
    window.last_input_was_keyboard()
        && (focus.is_focused(window) || field.is_some_and(|field| field.is_focused(window)))
}

/// Every list has this frame: it takes the keys, and `enter` hears when the keyboard comes.
fn frame(
    id: &ElementId,
    name: &SharedString,
    role: gpui::Role,
    handler: impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static,
    body: impl FnOnce(gpui::Stateful<Div>) -> gpui::Stateful<Div>,
    enter: impl Fn(&(), &mut Window, &mut App) + 'static,
) -> gpui::Stateful<Div> {
    let frame = div()
        .id((id.clone(), "keys"))
        .role(role)
        .aria_label(name.clone())
        .border(FOCUS_WIDTH)
        .border_color(gpui::transparent_black())
        .capture_key_down(handler)
        .size_full();
    body(frame).child(super::on_prepaint(move |_, window, cx| {
        enter(&(), window, cx);
    }))
}

type Act<V> = Rc<dyn Fn(&mut V, &mut Window, &mut Context<V>)>;
type RowAct<V> = Rc<dyn Fn(&mut V, usize, &mut Window, &mut Context<V>)>;
type Choose<V> = Rc<dyn Fn(&mut V, usize, &mut Window, &mut Context<V>) -> bool>;

pub struct TreeNode {
    pub parent: Option<usize>,
    pub open: Option<bool>,
}

struct Tree<V> {
    node: fn(&V, usize) -> Option<TreeNode>,
    set_open: fn(&mut V, usize, bool),
}

use Chord::{Alt, Ctrl, Plain, Shift};
use RowAction::*;

super::key_table::actions!(pub TreeKey, TREE_KEYS {
    Left [Plain("left")] => "Collapse or move to the parent",
    Right [Plain("right")] => "Expand or move to the first child",
});

super::key_table::actions!(pub RowAction, ROW_KEYS {
    Move [
        Plain("up"), Plain("down"), Plain("pageup"), Plain("pagedown"), Plain("home"), Plain("end")
    ] => "Move in the list",
    Open [Plain("enter"), Plain("space")] => "Open the row",
    Menu [Shift("f10"), Plain("menu")] => "Show available actions and shortcuts, if any",
    Alternate [Ctrl("enter")] => "Use the alternate action",
    CopyLink [Ctrl("c")] => "Copy a link to it",
    Rename [Plain("f2")] => "Rename",
    Earlier [Alt("up")] => "Move up",
    Later [Alt("down")] => "Move down",
    Delete [Plain("delete")] => "Remove or delete it",
    Beside [Chord::Click(Held::Ctrl)] => "Open it beside, in Lookup (or a middle click)",
});

pub const ORDER_KEYS: &[KeyRow<RowAction>] = &[ROW_KEYS[6], ROW_KEYS[7]];

pub fn move_up(event: &KeyDownEvent, cx: &App) -> Option<bool> {
    let stroke = &event.keystroke;
    let ctrl = stroke.modifiers.secondary(cx);
    super::key_table::find(ORDER_KEYS, &stroke.key, stroke.modifiers, ctrl)
        .map(|action| action == Earlier)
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

pub fn keys_of(key: RowAction) -> String {
    let row = ROW_KEYS.iter().find(|row| row.action == key);
    row.map(KeyRow::keys).unwrap_or_default()
}

/// Where a command stands in the menu of its row. The menu sorts by this, so no page chooses an order.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    Own,
    Pin,
    Lookup,
    Link,
    File,
    Rename,
    Delete,
}

pub fn in_order<T>(items: impl IntoIterator<Item = (Place, T)>) -> Vec<T> {
    let mut items: Vec<_> = items.into_iter().collect();
    items.sort_by_key(|(place, _)| *place);
    items.into_iter().map(|(_, item)| item).collect()
}

pub struct RowCommand<V> {
    key: Option<RowAction>,
    pub place: Place,
    words: SharedString,
    blocked: Option<SharedString>,
    detail: Option<SharedString>,
    destructive: bool,
    act: Act<V>,
}

impl<V: 'static> RowCommand<V> {
    fn new(
        key: Option<RowAction>,
        words: SharedString,
        act: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        let place = match key {
            Some(Beside) => Place::Lookup,
            Some(CopyLink) => Place::Link,
            Some(Rename) => Place::Rename,
            Some(Delete) => Place::Delete,
            _ => Place::Own,
        };
        Self {
            key,
            place,
            words,
            blocked: None,
            detail: None,
            destructive: false,
            act: Rc::new(act),
        }
    }

    pub fn at(mut self, place: Place) -> Self {
        self.place = place;
        self
    }

    pub fn keyed(
        key: RowAction,
        words: impl Into<SharedString>,
        act: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        Self::new(Some(key), words.into(), act)
    }

    pub fn menu(
        words: impl Into<SharedString>,
        act: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        Self::new(None, words.into(), act)
    }

    /// The same name and key lead to the existing editor on each page.
    pub fn rename(act: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static) -> Self {
        Self::keyed(Rename, "Rename…", act)
    }

    pub fn copy(id: SharedString, link: String, list: fn(&mut V) -> &mut KeyList) -> Self {
        Self::keyed(CopyLink, "Copy link", move |view, window, cx| {
            list(view).copy_link(id.clone(), link.clone(), window, cx);
        })
    }

    pub fn into_item(self, object: &str, cx: &Context<V>) -> super::MenuItem {
        let act = self.act;
        let mut item = super::MenuItem::keyed(format!("{object}:{}", self.words), self.words)
            .blocked(self.blocked)
            .on_click(cx.listener(move |view, _, window, cx| act(view, window, cx)));
        if let Some(keys) = self.key.map(keys_of) {
            item = item.key(keys);
        }
        if self.key == Some(Delete) {
            item = item.removal();
        }
        if let Some(detail) = self.detail {
            item = item.detail(detail);
        }
        if self.destructive {
            item = item.destructive();
        }
        item
    }

    pub fn unavailable_link() -> Self {
        let link = Self::keyed(CopyLink, "Copy link", |_, _, _| {});
        link.blocked(Some("This entry has no unique link."))
    }

    properties! {
        blocked(reason),
        /// The small second line.
        detail(text),
        destructive,
    }
}

// Tests: a frame and a key cost the rows on screen, whatever the count of rows.
#[cfg(feature = "test-support")]
thread_local! { static VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) } }

#[cfg(feature = "test-support")]
pub fn take_visits() -> usize {
    VISITS.replace(0)
}

pub fn visit(_rows: usize) {
    #[cfg(feature = "test-support")]
    VISITS.set(VISITS.get() + _rows);
}

/// The stable keys of the rows in a view. A view can use its model's existing index.
pub trait RowIds<V> {
    fn id(&self, row: usize) -> Option<SharedString>;
    fn row_of(&self, id: &str) -> Option<usize>;
    /// The object does not exist now. A page says it when it then opens another object by itself.
    fn gone(&self, _id: &str) -> bool {
        false
    }
}

#[derive(Clone, Default)]
pub struct RowIndex {
    ids: Vec<Option<SharedString>>,
    rows: std::collections::HashMap<SharedString, usize>,
}

impl RowIndex {
    pub fn new(ids: impl IntoIterator<Item = Option<SharedString>>) -> Self {
        let ids: Vec<Option<SharedString>> = ids.into_iter().collect();
        visit(ids.len());
        let rows = ids
            .iter()
            .enumerate()
            .rev()
            .filter_map(|(row, id)| Some((id.clone()?, row)))
            .collect();
        Self { ids, rows }
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn id(&self, row: usize) -> Option<SharedString> {
        visit(1);
        self.ids.get(row).cloned().flatten()
    }

    pub fn row_of(&self, id: &str) -> Option<usize> {
        visit(1);
        self.rows.get(id).copied()
    }
}

impl<V> RowIds<V> for RowIndex {
    fn id(&self, row: usize) -> Option<SharedString> {
        self.id(row)
    }

    fn row_of(&self, id: &str) -> Option<usize> {
        self.row_of(id)
    }
}

#[derive(Default)]
pub struct KeptIndex {
    source: Option<Box<dyn std::any::Any>>,
    index: Rc<RowIndex>,
}

impl KeptIndex {
    pub fn row_of(&self, id: &str) -> Option<usize> {
        self.index.row_of(id)
    }

    /// Reads the ids again when the source, an `Rc` or an `Arc`, is another one.
    pub fn of<P: std::ops::Deref + Clone + 'static>(
        &mut self,
        source: &P,
        ids: impl FnOnce(&P::Target) -> Vec<Option<SharedString>>,
    ) -> Rc<RowIndex> {
        let kept = self.source.as_ref();
        let kept = kept.and_then(|kept| kept.downcast_ref::<P>());
        if !kept.is_some_and(|kept| std::ptr::eq(&raw const **kept, &raw const **source)) {
            self.index = Rc::new(RowIndex::new(ids(source)));
            self.source = Some(Box::new(source.clone()));
        }
        Rc::clone(&self.index)
    }
}

/// In each test: a row that moves takes its key along. A key that stays at the place, such as
/// `row-3`, gives Enter another object when a sync puts a row above.
#[cfg(feature = "test-support")]
mod keys_move {
    use gpui::{ElementId, EntityId, SharedString};
    use std::{cell::RefCell, collections::HashMap};

    /// The keys of the rows in one draw, by the name of the row. `None`: two rows have the name.
    type Names = HashMap<SharedString, Option<SharedString>>;

    thread_local! {
        static DRAWN: RefCell<HashMap<(EntityId, ElementId), [Names; 2]>> = RefCell::default();
    }

    pub fn drawn(view: EntityId, id: &ElementId, name: &SharedString, key: &SharedString) {
        DRAWN.with_borrow_mut(|drawn| {
            let [_, now] = drawn.entry((view, id.clone())).or_default();
            let names = now.entry(name.clone()).or_insert_with(|| Some(key.clone()));
            names.take_if(|other| other != key);
        });
    }

    /// The next draw begins: compare the last two.
    pub fn check(view: EntityId, id: &ElementId) {
        let moved = DRAWN.with_borrow_mut(|drawn| {
            let [before, now] = drawn.entry((view, id.clone())).or_default();
            let moved = stayed(before, now);
            *before = std::mem::take(now);
            moved
        });
        if let Some((name, old, new)) = moved {
            panic!("{id}: the key of “{name}” is its place. It was {old} and is now {new}.");
        }
    }

    /// A row with a new key, while a row with another name has its old key.
    pub fn stayed(
        before: &Names,
        now: &Names,
    ) -> Option<(SharedString, SharedString, SharedString)> {
        now.iter().find_map(|(name, key)| {
            let (new, old) = (key.as_ref()?, before.get(name)?.as_ref()?);
            let taken = || now.values().flatten().any(|key| key == old);
            (new != old && taken()).then(|| (name.clone(), old.clone(), new.clone()))
        })
    }
}

type IndexOf<V> = Rc<dyn Fn(&mut V) -> Rc<dyn RowIds<V>>>;
type CommandsOf<V> = Rc<dyn Fn(&mut V, &str) -> Vec<RowCommand<V>>>;
type ShowsMenu = Rc<dyn Fn(&str) -> bool>;
type Keeps<V> = Rc<dyn Fn(&mut V) -> bool>;

enum Follow<V> {
    Press,
    Each(usize, RowAct<V>),
    Pause(fn(&mut V) -> bool),
}

struct Toggle<V> {
    words: &'static str,
    act: RowAct<V>,
    /// Tab can land on the first visible object before any arrow chose a row.
    stop: std::cell::Cell<Option<usize>>,
}

/// A measured row has room below its content for the reason a key could not act.
pub fn measured_refusal(why: SharedString) -> Div {
    use crate::gui::theme::{S, Type, XS};
    super::text(Type::Small, colors().result.warning, why)
        .px(S)
        .pb(XS)
}

pub struct Keys<V> {
    owner: Rc<dyn Fn(&mut V) -> &mut KeyList>,
    act: Choose<V>,
    open_words: Option<&'static str>,
    toggle: Option<Rc<Toggle<V>>>,
    count: usize,
    page: usize,
    index: IndexOf<V>,
    commands: Option<CommandsOf<V>>,
    /// The objects whose rows show a menu button.
    menus: Option<ShowsMenu>,
    start: Option<SharedString>,
    follow: Follow<V>,
    tree: Option<Rc<Tree<V>>>,
    keeps_enter: Option<Keeps<V>>,
    open_row: super::list::OpenRow,
}

impl<V> Clone for Keys<V> {
    fn clone(&self) -> Self {
        Self {
            owner: Rc::clone(&self.owner),
            act: Rc::clone(&self.act),
            open_words: self.open_words,
            toggle: self.toggle.clone(),
            count: self.count,
            page: self.page,
            index: Rc::clone(&self.index),
            commands: self.commands.clone(),
            menus: self.menus.clone(),
            start: self.start.clone(),
            follow: match &self.follow {
                Follow::Press => Follow::Press,
                Follow::Each(total, act) => Follow::Each(*total, act.clone()),
                Follow::Pause(allow) => Follow::Pause(*allow),
            },
            tree: self.tree.clone(),
            keeps_enter: self.keeps_enter.clone(),
            open_row: self.open_row.clone(),
        }
    }
}

fn menu_id(list: &ElementId, id: &str) -> ElementId {
    (list.clone(), format!("menu:{id}")).into()
}

impl<V: 'static> Keys<V> {
    pub fn listed(&self) -> super::list::Listed {
        let open = self.open_row.clone();
        super::list::Listed::in_list(self.tree.is_some(), self.menus.is_some(), open)
    }

    /// `act` answers whether the page took the pressed row. False: it refused, and the keyboard
    /// goes to the row of the open object ([`Self::start_at`]), while the list shows it.
    /// `index` names the object of each row, never its place: the list may change between an arrow
    /// and Enter, and the chosen row goes with its object.
    pub fn new<I: RowIds<V> + 'static>(
        count: usize,
        page: usize,
        owner: impl Fn(&mut V) -> &mut KeyList + 'static,
        index: impl Fn(&mut V) -> Rc<I> + 'static,
        act: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) -> bool + 'static,
    ) -> Self {
        Self {
            owner: Rc::new(owner),
            act: Rc::new(act),
            open_words: None,
            toggle: None,
            count,
            page,
            index: Rc::new(move |view| index(view) as Rc<dyn RowIds<V>>),
            commands: None,
            menus: None,
            start: None,
            follow: Follow::Press,
            tree: None,
            keeps_enter: None,
            open_row: Default::default(),
        }
    }

    /// Enter before the DM chose a row, while the rows for the words are still to come: the page
    /// answers whether it keeps the key for them. A click and a chosen row still open at once.
    pub fn keeps_enter(mut self, keeps: impl Fn(&mut V) -> bool + 'static) -> Self {
        self.keeps_enter = Some(Rc::new(keeps));
        self
    }

    /// What a click on a row does, for F1.
    pub fn open_words(mut self, words: &'static str) -> Self {
        self.open_words = Some(words);
        self
    }

    pub fn toggle_on_space(
        mut self,
        words: &'static str,
        toggle: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        self.toggle = Some(Rc::new(Toggle {
            words,
            act: Rc::new(toggle),
            stop: Default::default(),
        }));
        self
    }

    pub fn commands(
        mut self,
        commands: impl Fn(&mut V, &str) -> Vec<RowCommand<V>> + 'static,
    ) -> Self {
        self.commands = Some(Rc::new(commands));
        self.menus_on(|_| true)
    }

    pub fn menus_on(mut self, shows: impl Fn(&str) -> bool + 'static) -> Self {
        self.menus = Some(Rc::new(shows));
        self
    }

    /// The rows draw their own controls: only a right click or a key opens a row's menu.
    pub fn no_menus(mut self) -> Self {
        self.menus = None;
        self
    }

    pub fn opens_as_it_moves(
        mut self,
        total: usize,
        open: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        self.follow = Follow::Each(total, Rc::new(open));
        self
    }

    /// Follow a pause in the arrows while the reader is beside the list.
    /// When a draft keeps the reader, say why and leave the ring where it is.
    pub fn with_reader(mut self, beside: bool, may_leave: fn(&mut V) -> bool) -> Self {
        if beside {
            self.follow = Follow::Pause(may_leave);
        }
        self
    }

    fn after_move(&self, view: &mut V, window: &mut Window, cx: &mut Context<V>) {
        let Follow::Pause(may_leave) = self.follow else {
            return;
        };
        let list = (self.owner)(view);
        let Some(chosen) = list
            .active_id
            .clone()
            .filter(|id| Some(id) != list.open.as_ref())
        else {
            return;
        };
        let keys = self.clone();
        let read = move |view: &mut V, window: &mut Window, cx: &mut Context<V>| {
            let list = (keys.owner)(view);
            list.reading = None;
            list.keyboard_row(window)?;
            if list.active_id.as_ref()? != &chosen {
                return None;
            }
            if !list.focus.as_ref()?.is_rendered(window) || super::layer::raised_drawn(window, cx) {
                return None;
            }
            let row = (keys.index)(view).row_of(&chosen)?;
            if may_leave(view) && (keys.act)(view, row, window, cx) {
                super::pane_step::preview((keys.owner)(view).id.clone()?, window, cx);
            }
            cx.notify();
            Some(())
        };
        list.reading = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(100))
                .await;
            let _ = this.update_in(cx, read);
        }));
    }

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
            let top = list.top_row(list.measured.as_ref()?);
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
                (self.owner)(view).reveal(at);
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

    pub fn start_at(mut self, id: Option<impl Into<SharedString>>) -> Self {
        self.start = id.map(Into::into);
        self
    }

    pub fn set_active(&self, view: &mut V, row: usize) {
        self.track_active(view, row);
        (self.owner)(view).reveal(row);
    }

    pub fn suggest(&self, view: &mut V, row: Option<usize>, reveal: bool) {
        let list = (self.owner)(view);
        if list.active.is_some() && !list.suggested() {
            return self.follow(view);
        }
        let row = row.map(|row| (row, self.id(view, row)));
        let list = (self.owner)(view);
        list.replace_results(row, reveal);
        list.mark_suggested();
    }

    pub fn active(&self, view: &mut V) -> Option<usize> {
        (self.owner)(view).active(self.count)
    }

    /// The press of a row that shows its details beside the list: one click chooses the row, and a
    /// double click acts as Enter.
    pub fn choose(
        &self,
        view: &mut V,
        row: usize,
        press: &gpui::ClickEvent,
        window: &mut Window,
        cx: &mut Context<V>,
    ) {
        if press.click_count() == 2 {
            return self.act(view, row, window, cx);
        }
        self.set_active(view, row);
        (self.owner)(view).focus(window, cx);
    }

    /// The buttons that a row draws itself. A press on one is not a press on the row, so a double
    /// click there does not act as Enter. It chooses the row and gives the list the keyboard, as a
    /// press on the row does: the next key is for the row that the DM used.
    pub fn row_buttons(
        &self,
        row: usize,
        buttons: Stateful<Div>,
        cx: &mut Context<V>,
    ) -> Stateful<Div> {
        let (press, key) = (self.clone(), self.clone());
        super::row_control(buttons)
            .on_click(cx.listener(move |view, _, window, cx| press.used(view, row, window, cx)))
            // GPUI gives a button its Enter or Space on release.
            .on_key_up(cx.listener(move |view, event: &KeyUpEvent, window, cx| {
                if matches!(&*event.keystroke.key, "enter" | "space") {
                    key.used(view, row, window, cx);
                }
            }))
    }

    /// The DM used a button of this row.
    fn used(&self, view: &mut V, row: usize, window: &mut Window, cx: &mut Context<V>) {
        self.set_active(view, row);
        let list = (self.owner)(view).focus_handle(cx);
        super::menu::opened_from(&list, window, cx);
        cx.notify();
    }

    pub fn act(&self, view: &mut V, row: usize, window: &mut Window, cx: &mut Context<V>) {
        let focus = (self.owner)(view).focus_handle(cx);
        window.focus(&focus, cx);
        self.act_on(view, row, window, cx);
    }

    fn act_on(&self, view: &mut V, row: usize, window: &mut Window, cx: &mut Context<V>) -> bool {
        self.set_active(view, row);
        // Opening a row can replace the whole list on a narrow page.
        (self.owner)(view).choice = Choice::Waiting;
        let taken = (self.act)(view, row, window, cx);
        if !taken && let Some(open) = self.open_row(view) {
            self.set_active(view, open);
        }
        taken
    }

    /// The row of the open object, while the list shows it.
    fn open_row(&self, view: &mut V) -> Option<usize> {
        (self.index)(view)
            .row_of(self.start.as_ref()?)
            .filter(|&at| at < self.count)
    }

    fn id(&self, view: &mut V, row: usize) -> Option<SharedString> {
        (self.index)(view).id(row)
    }

    /// A heading gives way to the first row after it.
    pub fn track_active(&self, view: &mut V, row: usize) {
        let row = self.object_row(view, row, true);
        let id = self.id(view, row);
        let list = (self.owner)(view);
        list.track_row(row, id);
        list.choice = Choice::Target;
    }

    /// The active row is its object's row now.
    fn follow(&self, view: &mut V) {
        let index = (self.index)(view);
        let list = (self.owner)(view);
        let gone = |open: &SharedString| list.active_id.as_ref() != Some(open) && index.gone(open);
        if list.open.as_ref().is_some_and(gone) {
            // The page opened another object in its place, and the DM chose this row.
            list.open.clone_from(&self.start);
        }
        if let Some(id) = &list.active_id {
            // Two copies of a file can have one id: the second row keeps the place.
            let stays = |row: &usize| index.id(*row).as_ref() == Some(id);
            if let Some(row) = list.active.filter(stays).or_else(|| index.row_of(id)) {
                list.active = Some(row);
            } else if let Some(row) = list
                .active
                .and_then(|at| super::pane_step::neighbor(at, self.count))
            {
                let next = self.object_row(view, row, true);
                let list = (self.owner)(view);
                list.track_row(next, index.id(next));
                list.reveal(next);
            } else {
                list.reset();
            }
        } else if list.active.is_none() {
            list.start_at(self.start.as_ref(), index.as_ref());
        }
    }

    /// The nearest row with an object, first in the direction of the step.
    fn object_row(&self, view: &mut V, row: usize, down: bool) -> usize {
        let index = (self.index)(view);
        let is_object = |at: &usize| index.id(*at).is_some();
        let after = (row..self.count).find(is_object);
        let before = || (0..=row).rev().find(is_object);
        let found = if down {
            after.or_else(before)
        } else {
            before().or(after)
        };
        found.unwrap_or(row)
    }

    fn command(
        &self,
        view: &mut V,
        key: RowAction,
        id: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> bool {
        let from_key = id.is_none();
        let id = id.or_else(|| (self.owner)(view).active_id.clone());
        let (Some(commands), Some(id)) = (self.commands.clone(), id) else {
            return false;
        };
        let Some(row) = (self.index)(view).row_of(&id) else {
            return false;
        };
        let mut commands = commands(view, &id).into_iter();
        if key != Menu {
            if from_key {
                (self.owner)(view).reveal(row);
            }
            let Some(command) = commands.find(|command| command.key == Some(key)) else {
                return false;
            };
            match command.blocked {
                Some(why) => {
                    (self.owner)(view).refused = Some(Refusal {
                        command: key,
                        object: id,
                        why,
                        reveal: true,
                    });
                }
                None => (command.act)(view, window, cx),
            }
            return true;
        }
        let items = in_order(commands.map(|it| (it.place, it.into_item(&id, cx))));
        if items.is_empty() {
            return false;
        }
        // A list that opens each row it moves to marks the open one, and its keys act on that row.
        // The menu of another row leaves the mark there.
        if !matches!(self.follow, Follow::Each(..)) {
            self.set_active(view, row);
        } else if from_key {
            (self.owner)(view).reveal(row);
        }
        if let Some(list) = &(self.owner)(view).id {
            super::menu::open_row(menu_id(list, &id), items, window, cx);
        }
        true
    }

    fn handler(
        &self,
        from_field: bool,
        cx: &mut Context<V>,
    ) -> impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static {
        let keys = self.clone();
        cx.listener(move |view, event: &KeyDownEvent, window, cx| {
            let list = (keys.owner)(view);
            if from_field {
                list.field = window.focused(cx);
            } else if !list.focus_handle(cx).is_focused(window) {
                return;
            }
            let told = list.refused.take().is_some();
            let taken = keys.on_key(view, &event.keystroke, from_field, window, cx);
            if taken {
                cx.stop_propagation();
            }
            if taken || told {
                cx.notify();
            }
        })
    }

    /// Follow a change from outside the list even when it already has the keyboard.
    fn arrive(&self, view: &mut V, window: &Window, cx: &mut App) -> bool {
        let list = (self.owner)(view);
        let focus = list.focus_handle(cx);
        let changed = list.open != self.start;
        if list.keyboard_row(window).is_none() {
            list.refused = None;
        }
        if changed
            || !matches!(self.follow, Follow::Pause(_))
            || list.keyboard_row(window).is_none()
        {
            list.reading = None;
        }
        list.open.clone_from(&self.start);
        let arrived = super::focus::arrived(&focus, window, cx);
        let target = list.take_target(changed, window);
        if !target && (changed || arrived) {
            let index = (self.index)(view);
            (self.owner)(view).start_at(self.start.as_ref(), index.as_ref());
        }
        arrived || super::focus::due(&focus, window, cx) || changed && focus.is_focused(window)
    }

    fn enter(&self, cx: &mut Context<V>) -> impl Fn(&(), &mut Window, &mut App) + 'static {
        let keys = self.clone();
        cx.listener(move |view, (), window, cx| {
            if keys.arrive(view, window, cx)
                && let Some(row) = keys.active(view)
            {
                (keys.owner)(view).reveal(row);
                super::refresh_next_frame(window);
            }
        })
    }

    pub fn page_key(
        &self,
        view: &mut V,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> bool {
        let focus = (self.owner)(view).focus_handle(cx);
        window.focus(&focus, cx);
        let taken = self.on_key(view, keystroke, false, window, cx);
        if taken {
            cx.notify();
        }
        taken
    }

    fn on_key(
        &self,
        view: &mut V,
        keystroke: &Keystroke,
        from_field: bool,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> bool {
        self.follow(view);
        (self.owner)(view).reading = None;
        if !from_field
            && let Some(tree) = &self.tree
            && let Some(key) =
                super::key_table::find(TREE_KEYS, &keystroke.key, keystroke.modifiers, false)
        {
            let taken = self.tree_key(view, tree, key);
            if taken {
                self.after_move(view, window, cx);
            }
            return taken;
        }
        let ctrl = keystroke.modifiers.secondary(cx);
        let found = super::key_table::find(ROW_KEYS, &keystroke.key, keystroke.modifiers, ctrl)
            .filter(|key| !matches!(key, Move | Open))
            .filter(|key| !from_field || matches!(key, Menu | Alternate));
        if let Some(key) = found {
            return self.command(view, key, None, window, cx);
        }
        let Some(command) = ListCommand::from_key(keystroke, from_field) else {
            return false;
        };
        let count = match self.follow {
            Follow::Each(total, _) => total,
            _ => self.count,
        };
        let list = (self.owner)(view);
        let (active, wrap) = (list.active(count), list.wrap_arrows);
        let chosen = active.is_some() && !list.suggested();
        if command == ListCommand::Open {
            if let Some(keeps) = self.keeps_enter.as_ref().filter(|_| !chosen)
                && keeps(view)
            {
                return true;
            }
            let stop = self.toggle.as_ref().filter(|_| !from_field);
            let Some(row) = active.or_else(|| stop.and_then(|toggle| toggle.stop.get())) else {
                return false;
            };
            match &self.toggle {
                Some(toggle) if keystroke.key == "space" => {
                    self.track_active(view, row);
                    (toggle.act)(view, row, window, cx);
                }
                _ => {
                    if self.act_on(view, row, window, cx)
                        && !from_field
                        && matches!(self.follow, Follow::Pause(_))
                        && keystroke.key == "enter"
                    {
                        super::pane_step::enter_reader(window, cx);
                    }
                }
            }
            return true;
        }
        let Some(mut row) = command.step(active, count, self.page, wrap) else {
            return false;
        };
        if row < self.count {
            let up = matches!(
                command,
                ListCommand::Up | ListCommand::PageUp | ListCommand::First
            );
            row = self.object_row(view, row, !up);
            self.set_active(view, row);
        } else {
            (self.owner)(view).select(row);
        }
        if let Follow::Each(_, open) = &self.follow {
            open(view, row, window, cx);
        } else {
            self.after_move(view, window, cx);
        }
        true
    }

    pub fn field(&self, field: super::TextField, cx: &mut Context<V>) -> Div {
        let (keys, taken) = (self.clone(), field.escape_is_taken());
        // Ctrl+C with no selected words copies the link of the active row.
        let (rows, view) = (self.clone(), cx.entity().downgrade());
        let copy = move |window: &mut Window, cx: &mut App| {
            let copied = view.update(cx, |view, cx| {
                rows.follow(view);
                let copied = rows.command(view, CopyLink, None, window, cx);
                if copied {
                    cx.notify();
                }
                copied
            });
            copied.unwrap_or(false)
        };
        let field = field.list_copy(copy).list_keys(self.handler(true, cx));
        let field = div().child(field);
        if taken {
            return field;
        }
        // The first Escape empties the search, and the next one goes to the list.
        field.on_key_down(cx.listener(move |view, event: &KeyDownEvent, window, cx| {
            let key = &event.keystroke;
            if key.key == "escape"
                && !key.modifiers.modified()
                && keys.count > 0
                && !super::field::has_own_escape(window)
            {
                let focus = (keys.owner)(view).focus_handle(cx);
                window.focus(&focus, cx);
                cx.stop_propagation();
                cx.notify();
            }
        }))
    }

    /// Draws each row's ring, menu and mouse presses. `range` is what can be on screen: Tab stops
    /// at the active row in it, or at its first object.
    fn decorate(
        &self,
        list_id: &ElementId,
        view: &mut V,
        cx: &mut Context<V>,
    ) -> impl Fn(usize, Item, Option<usize>, &mut Window, &mut App) -> AnyElement + 'static {
        let keys = self.clone();
        let list_id = list_id.clone();
        let list = (self.owner)(view);
        list.id = Some(list_id.clone());
        let entity = cx.entity().downgrade();
        #[cfg(feature = "test-support")]
        keys_move::check(entity.entity_id(), &list_id);
        let focus = list.focus_handle(cx);
        // Each row that the keys reach from the field opens, so the chosen look is its mark.
        let field = list
            .field
            .clone()
            .filter(|_| !matches!(keys.follow, Follow::Each(..)));
        let copied = list.copied_row().map(str::to_owned);
        let refused = list.refused.as_mut().map(|reason| {
            (
                reason.object.clone(),
                reason.why.clone(),
                std::mem::take(&mut reason.reveal),
            )
        });
        // Move keys keep the list still and leave the next title clear.
        let moving = list
            .refused
            .as_ref()
            .is_some_and(|r| matches!(r.command, Earlier | Later));
        let measured = list.measured.is_some() && !moving;
        let active = list.active(self.count);
        let index = (self.index)(view);
        move |at, row, stop, window, cx| {
            visit(1);
            let c = colors();
            let object = index.id(at);
            #[cfg(feature = "test-support")]
            if let Some(key) = &object {
                let name = row.name.as_ref().expect("an object needs a named row");
                assert!(!name.is_empty(), "{list_id}: an unnamed object at {at}");
                keys_move::drawn(entity.entity_id(), &list_id, name, key);
            }
            let stop = stop == Some(at);
            if stop && let Some(toggle) = &keys.toggle {
                toggle.stop.set(Some(at));
            }
            let ring = active.map_or(stop, |i| i == at)
                && row_has_keyboard(&focus, field.as_ref().filter(|_| active.is_some()), window);
            let receipt = copied.is_some() && copied.as_deref() == object.as_deref();
            let gesture = |object: &SharedString, key: RowAction| {
                let (keys, entity, object) = (keys.clone(), entity.clone(), object.clone());
                move |window: &mut Window, cx: &mut App| {
                    let done = entity.update(cx, |view, cx| {
                        let done = keys.command(view, key, Some(object.clone()), window, cx);
                        if done {
                            cx.notify();
                        }
                        done
                    });
                    done.unwrap_or_default()
                }
            };
            let mut end = super::h_flex().absolute().top_0().right_0().h_full();
            if receipt {
                let copied = super::secondary_text("Copied").px(crate::gui::theme::XS);
                end = end.child(copied.rounded(RADIUS_CONTROL).bg(c.raised));
            }
            let shows = |id: &&SharedString| keys.menus.as_ref().is_some_and(|shows| shows(id));
            let mut menu_button = None;
            if let (Some(id), Some(subject)) = (object.as_ref().filter(shows), &row.name) {
                let menu = gesture(id, Menu);
                let mid = menu_id(&list_id, id);
                let expanded = super::menu::is_open(&mid, window, cx);
                let button = (mid.clone(), "actions");
                let trigger = super::IconButton::more(button, subject);
                let trigger = trigger.row_menu(&mid, window, cx);
                let trigger = trigger.on_click(move |_, window, cx| {
                    menu(window, cx);
                    cx.stop_propagation();
                });
                let stands = ring || expanded;
                if stands {
                    keys.open_row.set(Some(at));
                } else if keys.open_row.get() == Some(at) {
                    keys.open_row.set(None);
                }
                let slot = match stands {
                    true => div().child(trigger.listed()),
                    false => trigger.on_row_hover(),
                };
                // It covers the end of a long name with the fill of the row: also of the row that
                // Enter opens from the search field.
                let live = ring && !focus.is_focused(window);
                let ground = if live || object == keys.start {
                    c.selected
                } else {
                    c.hover
                };
                let slot = slot.flex().items_center().rounded(RADIUS_CONTROL);
                menu_button = Some(slot.bg(ground));
            }
            let due = ring && super::focus::due(&focus, window, cx);
            let row = (row.draw)(stop.then(|| (focus.clone(), due)), &mut menu_button);
            if let Some(button) = menu_button {
                end = end.child(button.h_full());
            }
            let refusal = refused
                .as_ref()
                .filter(|(id, ..)| ring && object.as_ref() == Some(id));
            let mut frame = super::menu::shows_on_hover(div())
                .id((list_id.clone(), format!("row-{at}")))
                .relative()
                .w_full();
            let end = super::row_control(end);
            frame = if measured && refusal.is_some() {
                // The menu still ends the original row, clear of the reason below it.
                frame.child(div().relative().w_full().child(row).child(end))
            } else {
                frame.child(row).child(end)
            };
            if ring {
                frame = frame.child(super::results::keep_clear_of_keyboard(due));
                // The frame shows where the keys go. While they go to the search field, the row
                // that Enter opens has a fill and a bar.
                let mark = if focus.is_focused(window) {
                    super::focus::stroke(c.focus)
                } else {
                    frame = frame.rounded(RADIUS_CONTROL).bg(c.selected);
                    let mark = div().absolute().inset_0();
                    mark.child(super::list::selected_mark().bg(c.focus))
                };
                frame = frame.child(super::target(mark, "Keyboard row"));
                if let Some((_, why, reveal)) = refusal {
                    frame = if measured {
                        frame
                            .child(measured_refusal(why.clone()))
                            .when(*reveal, |frame| {
                                frame.child(super::reveal::reveal(super::reveal::Align::Least))
                            })
                    } else {
                        let id = (list_id.clone(), "refused");
                        let side = if moving {
                            super::layer::Side::Trailing
                        } else {
                            super::layer::Side::Below
                        };
                        frame.child(super::tooltip::anchored_at(id, why.clone(), "", side))
                    };
                }
            }
            let Some(object) = object else {
                return frame.into_any_element();
            };
            let menu = gesture(&object, Menu);
            let beside = gesture(&object, Beside);
            let held = beside.clone();
            frame = frame
                .on_mouse_down(gpui::MouseButton::Right, move |_, window, cx| {
                    menu(window, cx);
                })
                .on_mouse_up(gpui::MouseButton::Middle, move |_, window, cx| {
                    beside(window, cx);
                })
                // Ctrl+click is the row's beside, before the row's own press hears it. A row that
                // shows nothing beside takes it as a click.
                .capture_any_mouse_down(move |event, window, cx| {
                    let left = event.button == gpui::MouseButton::Left;
                    if left && event.modifiers.secondary(cx) && held(window, cx) {
                        cx.stop_propagation();
                    }
                });
            let shown = super::menu::row_menu(|| menu_id(&list_id, &object), window, cx);
            frame.children(shown).into_any_element()
        }
    }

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
        let height = KeyList::height_for_rows(row_height, self.count.min(self.page));
        div()
            .h(height)
            .child(self.fill(id, name, view, rows, cx))
            .into_any_element()
    }

    pub fn fill<R: Into<Item> + 'static>(
        &self,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        view: &mut V,
        rows: impl Fn(Range<usize>, &mut Window, &mut App) -> Vec<R> + 'static,
        cx: &mut Context<V>,
    ) -> AnyElement {
        let id = id.into();
        self.follow(view);
        let list = (self.owner)(view);
        if let (Some(_), Some(row)) = (list.strip.take(), list.active) {
            list.reveal(row);
        }
        let decorate = self.decorate(&id, view, cx);
        let active = self.active(view);
        let stop = self.tab_row(view, active);
        let rows = move |range: Range<usize>, window: &mut Window, cx: &mut App| {
            let stop = stop(range.clone());
            let drawn = rows(range.clone(), window, cx);
            range
                .zip(drawn)
                .map(|(at, row)| decorate(at, row.into(), stop, window, cx))
                .collect::<Vec<_>>()
        };
        let scroll = (self.owner)(view).scroll.clone();
        let rows = uniform_column(id.clone(), &scroll, self.count, rows);
        self.named(&id, name, |frame| frame.child(rows), self.enter(cx), cx)
    }

    /// The row of the list's Tab stop, among the rows in a range: one that is drawn, so that the
    /// list hears its keys.
    fn tab_row(
        &self,
        view: &mut V,
        active: Option<usize>,
    ) -> impl Fn(Range<usize>) -> Option<usize> + 'static {
        let index = (self.index)(view);
        move |mut range| {
            active
                .filter(|at| range.contains(at))
                .or_else(|| range.find(|&at| index.id(at).is_some()))
        }
    }

    fn context(&self) -> gpui::KeyContext {
        let mut context = gpui::KeyContext::default();
        context.add(WALKS);
        if let Some(words) = self.open_words {
            context.set(ENTER_WORDS, words);
        }
        if let Some(toggle) = &self.toggle {
            context.set(SPACE_WORDS, toggle.words);
        }
        context
    }

    fn named(
        &self,
        id: &ElementId,
        name: impl Into<SharedString>,
        body: impl FnOnce(gpui::Stateful<Div>) -> gpui::Stateful<Div>,
        enter: impl Fn(&(), &mut Window, &mut App) + 'static,
        cx: &mut Context<V>,
    ) -> AnyElement {
        let name = name.into();
        let role = if self.tree.is_some() {
            gpui::Role::Tree
        } else {
            gpui::Role::ListBox
        };
        let handler = self.handler(false, cx);
        let element = frame(id, &name, role, handler, body, enter).key_context(self.context());
        super::target(element, name).into_any_element()
    }

    pub fn column(
        &self,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        view: &mut V,
        rows: Vec<Item>,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> AnyElement {
        let id = id.into();
        // The containing ScrollColumn takes a request from the row itself.
        let target = (self.owner)(view).choice == Choice::Target;
        let show = self.arrive(view, window, cx) || target;
        let rows = self.decorated(&id, view, (0..self.count, rows), window, cx);
        let active = self.active(view).filter(|_| show);
        let rows = rows.into_iter().enumerate().map(move |(at, row)| {
            let align = (Some(at) == active).then_some(super::reveal::Align::Least);
            super::reveal::revealed(row, align)
        });
        let column = |frame: gpui::Stateful<Div>| frame.h_auto().flex().flex_col().children(rows);
        self.named(&id, name, column, |_, _, _| {}, cx)
    }

    fn decorated(
        &self,
        id: &ElementId,
        view: &mut V,
        (range, rows): (Range<usize>, Vec<Item>),
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Vec<AnyElement> {
        self.follow(view);
        let decorate = self.decorate(id, view, cx);
        let active = self.active(view);
        let stop = self.tab_row(view, active)(range.clone());
        let rows = range.zip(rows);
        rows.map(|(at, row)| decorate(at, row, stop, window, cx))
            .collect()
    }

    /// One line of cards that scrolls sideways. It makes only the cards in view.
    pub fn strip(
        &self,
        (id, name): (&'static str, &'static str),
        view: &mut V,
        (room, width): (Pixels, Pixels),
        card: impl Fn(&mut V, usize, &Window, &mut Context<V>) -> Item,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> AnyElement {
        let id = ElementId::from(id);
        self.follow(view);
        let active = self.active(view);
        let (scroll, next) = (self.owner)(view).strip.get_or_insert_default();
        let scroll = scroll.clone();
        let resized = (scroll.bounds().size.width - room).abs() > gpui::px(1.);
        let mut left = -scroll.offset().x;
        if let Some(at) = next.take().or(active.filter(|_| resized)) {
            let start = width * at as f32;
            left = left.min(start).max(start + width - room);
        }
        let most = width * self.count as f32 - room;
        let left = left.min(most).max(Pixels::ZERO);
        scroll.set_offset(gpui::point(-left, Pixels::ZERO));
        let end = ((left + room) / width).ceil() as usize;
        let shown = (left / width).floor() as usize..end.min(self.count);
        let cards = shown.clone().map(|at| card(view, at, window, cx)).collect();
        let cards = self.decorated(&id, view, (shown.clone(), cards), window, cx);
        let (before, after) = super::scroll::takes_asks(&scroll, gpui::Axis::Horizontal);
        let space = |cards: usize| div().flex_none().w(width * cards as f32);
        let line = super::h_flex()
            .id(id.clone())
            .w_full()
            .overflow_x_scroll()
            .track_scroll(&scroll)
            .child(space(shown.start))
            .children(cards.into_iter().map(|card| space(1).child(card)))
            .child(space(self.count - shown.end));
        let handler = self.handler(false, cx);
        let sideways = move |event: &KeyDownEvent, window: &mut Window, cx: &mut App| {
            let mut event = event.clone();
            event.keystroke.key = match event.keystroke.key.as_str() {
                "left" => "up".to_owned(),
                "right" => "down".to_owned(),
                _ => return handler(&event, window, cx),
            };
            handler(&event, window, cx);
        };
        let body = |frame: gpui::Stateful<Div>| {
            let frame = frame.border_0().relative().child(before).child(line);
            frame.child(after).when(most > Pixels::ZERO, |line| {
                let line = line.pb(SCROLL_BAR_WIDTH);
                let bar = super::scroll::Bar::new(&scroll);
                super::scroll::barred(line, &id, &bar, gpui::Axis::Horizontal)
            })
        };
        let role = gpui::Role::ListBox;
        let element = frame(&id, &name.into(), role, sideways, body, self.enter(cx))
            .key_context(self.context());
        super::target(element, name).into_any_element()
    }

    /// A list of rows of any height.
    pub fn measured(
        &self,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        view: &mut V,
        state: &gpui::ListState,
        row: impl Fn(usize, &mut Window, &mut App) -> Item + 'static,
        cx: &mut Context<V>,
    ) -> AnyElement {
        let id = id.into();
        (self.owner)(view).measured = Some(state.clone());
        self.follow(view);
        let list = (self.owner)(view);
        let columns = list.columns.as_ref().map(|(_, lines)| lines.clone());
        let top = list.top_row(state);
        if std::mem::take(&mut list.reflow)
            && let Some(row) = list.active
        {
            list.reveal(row);
        }
        // Only the frame that opens the reader owns the chosen row's position.
        let hold = list
            .active
            .filter(|_| {
                list.open.is_none()
                    && self.start.is_some()
                    && self.start == list.active_id
                    && matches!(self.follow, Follow::Pause(_))
            })
            .map(|at| list.line_for(at));
        let stop = list
            .shown()
            .or_else(|| self.tab_row(view, None)(top..self.count));
        let decorate = self.decorate(&id, view, cx);
        let rows =
            super::virtual_list::measured_rows(id.clone(), state, hold, move |at, window, cx| {
                let mut cell = |at| decorate(at, row(at, window, cx), stop, window, cx);
                let Some(line) = columns.as_ref().and_then(|lines| lines.get(at)) else {
                    return cell(at);
                };
                if !line.split {
                    return cell(line.first);
                }
                let slot = || div().flex_1().min_w_0();
                let rule = div().w(crate::gui::theme::HAIRLINE_WIDTH);
                super::flex_row()
                    .w_full()
                    .child(slot().child(cell(line.first)))
                    .child(rule.bg(colors().hairline))
                    .child(slot().children(line.second.map(cell)))
                    .into_any_element()
            });
        self.named(&id, name, |frame| frame.child(rows), self.enter(cx), cx)
    }
}

#[cfg(test)]
mod tests {
    use super::{KeyList, ListCommand::Open};
    use gpui::Keystroke;

    /// The active row after a key that the list takes, and whether the key opens it.
    fn key(list: &mut KeyList, key: &'static str, from_field: bool) -> Option<(usize, bool)> {
        let taken = list.key(&Keystroke::parse(key).unwrap(), 40, 10, from_field)?;
        Some((list.active(40).unwrap(), taken == Open))
    }

    #[test]
    fn a_key_of_a_place_does_not_move_with_its_row() {
        use super::keys_move::stayed;
        let names = |rows: &[(&'static str, &'static str)]| {
            let rows = rows.iter();
            rows.map(|&(name, key)| (name.into(), Some(key.into())))
                .collect()
        };
        let before = names(&[("Ford", "row-0"), ("Mill", "row-1")]);
        for (rows, wrong) in [
            (
                &[("Camp", "row-0"), ("Ford", "row-1"), ("Mill", "row-2")][..],
                true,
            ),
            (
                &[("Camp", "camp"), ("Ford", "row-0"), ("Mill", "row-1")],
                false,
            ),
            (&[("Old ford", "row-0"), ("Mill", "row-1")], false),
            // Another set of results names each row again.
            (&[("Mill", "next-0"), ("Ford", "next-1")], false),
        ] {
            assert_eq!(stayed(&before, &names(rows)).is_some(), wrong, "{rows:?}");
        }
    }

    #[test]
    fn keys_move_one_active_row_and_act_on_it() {
        let mut list = KeyList::default();
        for (stroke, from_field, expected) in [
            // No row is active yet.
            ("enter", true, None),
            ("down", true, Some((0, false))),
            ("pagedown", true, Some((10, false))),
            // In a field, End moves the caret and Space types.
            ("end", true, None),
            ("space", true, None),
            ("end", false, Some((39, false))),
            ("down", false, Some((39, false))),
            ("enter", true, Some((39, true))),
            ("space", false, Some((39, true))),
            ("home", false, Some((0, false))),
            ("tab", false, None),
            ("ctrl-down", false, None),
        ] {
            assert_eq!(key(&mut list, stroke, from_field), expected, "{stroke}");
        }
        list.reset();
        assert_eq!(list.active(40), None);
        assert_eq!(key(&mut list, "up", true), Some((39, false)));
    }
}
