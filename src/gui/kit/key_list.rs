use super::key_table::{Chord, Held, KeyRow};
use super::virtual_list::{uniform_column, visible_rows};
use super::{ListCommand, Row};
use crate::gui::theme::{FOCUS_WIDTH, RADIUS_CONTROL, SCROLL_BAR_WIDTH, colors};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, Div, ElementId, FocusHandle, InteractiveElement, IntoElement,
    KeyDownEvent, Keystroke, ParentElement, Pixels, SharedString, StatefulInteractiveElement,
    Styled, UniformListScrollHandle, Window, div,
};
use std::ops::Range;
use std::rc::Rc;

const WALKS: &str = "KeyList";

pub(super) fn walking(window: &Window) -> bool {
    window
        .context_stack()
        .iter()
        .any(|context| context.contains(WALKS))
}

/// The active row of a list, its keyboard and its place. The active row follows its object's id.
#[derive(Default)]
pub struct KeyList {
    scroll: UniformListScrollHandle,
    active: Option<usize>,
    active_id: Option<SharedString>,
    /// The page chose the active row, and may choose another one.
    suggested: bool,
    pub(super) wrap_arrows: bool,
    focus: Option<FocusHandle>,
    field: Option<FocusHandle>,
    id: Option<ElementId>,
    copied: Option<super::Copied<SharedString>>,
    measured: Option<gpui::ListState>,
    columns: Option<Rc<Vec<Line>>>,
    strip: Option<Strip>,
    reflow: Option<usize>,
}

#[derive(Default)]
struct Strip {
    scroll: gpui::ScrollHandle,
    revealed: Option<(usize, Pixels, Pixels)>,
}

/// One line of a list in two columns.
struct Line {
    first: usize,
    second: Option<usize>,
    split: bool,
}

impl KeyList {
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
        count: usize,
        changed: bool,
        wide: bool,
        minimum: usize,
        item: impl Fn(usize) -> bool,
    ) -> usize {
        if !changed && wide != self.columns.is_some() {
            self.reflow = self.visible_active();
        }
        if !wide {
            self.columns = None;
            return count;
        }
        if let Some(lines) = self.columns.as_ref().filter(|_| !changed) {
            return lines.len();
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
        self.columns = Some(Rc::new(lines));
        count
    }

    pub fn full_line_in_columns(&self, row: usize) -> bool {
        let line = self.line_for(row);
        let lines = self.columns.as_ref();
        lines.is_some_and(|lines| lines.get(line).is_some_and(|line| !line.split))
    }

    fn line_for(&self, row: usize) -> usize {
        let Some(lines) = &self.columns else {
            return row;
        };
        let holds = |line: &Line| line.first == row || line.second == Some(row);
        lines.iter().position(holds).unwrap_or(row)
    }

    fn top_row(&self, state: &gpui::ListState) -> usize {
        let top = state.logical_scroll_top().item_ix;
        let line = self.columns.as_ref().and_then(|lines| lines.get(top));
        line.map_or(top, |line| line.first)
    }

    fn visible_active(&self) -> Option<usize> {
        let row = self.active?;
        let list = self.measured.as_ref()?;
        let bounds = list.bounds_for_item(self.line_for(row))?;
        list.viewport_bounds().intersects(&bounds).then_some(row)
    }

    pub fn active(&self, count: usize) -> Option<usize> {
        self.active.filter(|&row| row < count)
    }

    pub fn reset(&mut self) {
        self.active = None;
        self.active_id = None;
        self.suggested = false;
        self.reflow = None;
        self.copied = None;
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
    pub fn key(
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

    pub fn select(&mut self, row: usize) {
        self.track_row(row, None);
        self.reveal(row);
    }

    pub fn replace_results(&mut self, row: Option<usize>, id: Option<SharedString>, reveal: bool) {
        self.reset();
        if let Some(row) = row {
            self.track_row(row, id);
            if reveal {
                self.reveal(row);
            }
        }
    }

    fn track_row(&mut self, row: usize, id: Option<SharedString>) {
        self.active = Some(row);
        self.active_id = id;
        self.suggested = false;
    }

    pub fn suggested(&self) -> bool {
        self.suggested
    }

    pub(super) fn mark_suggested(&mut self) {
        self.suggested = true;
    }

    fn reveal(&mut self, row: usize) {
        if let Some(strip) = &mut self.strip {
            // Explicitly choosing the same object again reveals it too.
            strip.revealed = None;
            return;
        }
        let row = self.line_for(row);
        match &self.measured {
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

    /// A short list whose owner draws and marks its rows.
    pub fn draw<R: IntoElement + 'static>(
        &self,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        row_height: Pixels,
        (count, page): (usize, usize),
        rows: impl Fn(Range<usize>, &mut Window, &mut App) -> Vec<R> + 'static,
        handler: impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let (id, name) = (id.into(), name.into());
        let list = frame(&id, &name, gpui::Role::ListBox, handler)
            .rounded(RADIUS_CONTROL)
            .h(Self::height_for_rows(row_height, count.min(page)))
            .child(uniform_column(id.clone(), &self.scroll, count, rows));
        let list = super::target(list, name);
        let keys = ElementId::from((id, "keys"));
        super::focus::stop(list, keys, self.focus.clone(), super::focus::Ring::Edge)
            .into_any_element()
    }

    pub fn focused(&self, window: &Window) -> bool {
        self.focus
            .as_ref()
            .is_some_and(|focus| focus.is_focused(window))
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

fn frame(
    id: &ElementId,
    name: &SharedString,
    role: gpui::Role,
    handler: impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static,
) -> gpui::Stateful<Div> {
    div()
        .id((id.clone(), "keys"))
        .key_context(WALKS)
        .role(role)
        .aria_label(name.clone())
        .border(FOCUS_WIDTH)
        .border_color(gpui::transparent_black())
        .capture_key_down(handler)
        .size_full()
}

type RowAct<V> = Rc<dyn Fn(&mut V, usize, &mut Window, &mut Context<V>)>;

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
use RowGesture::Command;

super::key_table::actions!(pub TreeKey, TREE_KEYS {
    Left [Plain("left")] => "Collapse or move to the parent",
    Right [Plain("right")] => "Expand or move to the first child",
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowGesture {
    Move,
    Open,
    Menu,
    Command(RowAction),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowAction {
    Alternate,
    CopyLink,
    Rename,
    Earlier,
    Later,
    Delete,
    Beside,
}

pub(crate) const ALTERNATE_KEY: KeyRow<RowGesture> = KeyRow::new(
    Command(Alternate),
    &[Ctrl("enter")],
    "Use the alternate action",
);

pub const ROW_KEYS: &[KeyRow<RowGesture>] = &[
    KeyRow::new(
        RowGesture::Move,
        &[
            Plain("up"),
            Plain("down"),
            Plain("pageup"),
            Plain("pagedown"),
            Plain("home"),
            Plain("end"),
        ],
        "Move in the list",
    ),
    KeyRow::new(
        RowGesture::Open,
        &[Plain("enter"), Plain("space")],
        "Open the row",
    ),
    KeyRow::new(
        RowGesture::Menu,
        &[Shift("f10"), Plain("menu")],
        "Show available actions and shortcuts, if any",
    ),
    ALTERNATE_KEY,
    KeyRow::new(Command(CopyLink), &[Ctrl("c")], "Copy a link to it"),
    KeyRow::new(Command(Rename), &[Plain("f2")], "Rename"),
    ORDER_KEYS[0],
    ORDER_KEYS[1],
    KeyRow::new(Command(Delete), &[Plain("delete")], "Remove or delete it"),
    KeyRow::new(
        Command(Beside),
        &[Chord::Click(Held::Ctrl)],
        "Open it beside, in Lookup (or a middle click)",
    ),
];

pub const ORDER_KEYS: &[KeyRow<RowGesture>] = &[
    KeyRow::new(Command(Earlier), &[Alt("up")], "Move up"),
    KeyRow::new(Command(Later), &[Alt("down")], "Move down"),
];

pub fn move_up(event: &KeyDownEvent, cx: &App) -> Option<bool> {
    let stroke = &event.keystroke;
    let ctrl = stroke.modifiers.secondary(cx);
    super::key_table::find(ORDER_KEYS, &stroke.key, stroke.modifiers, ctrl)
        .map(|action| action == Command(Earlier))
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

pub(crate) fn keys_of(key: RowAction) -> Option<String> {
    ROW_KEYS
        .iter()
        .find(|row| row.action == RowGesture::Command(key))
        .map(KeyRow::keys)
}

pub struct RowCommand<V> {
    key: Option<RowAction>,
    words: SharedString,
    blocked: Option<SharedString>,
    destructive: bool,
    act: Rc<dyn Fn(&mut V, &mut Window, &mut Context<V>)>,
}

impl<V: 'static> RowCommand<V> {
    fn new(
        key: Option<RowAction>,
        words: SharedString,
        act: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        Self {
            key,
            words,
            blocked: None,
            destructive: false,
            act: Rc::new(act),
        }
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

    pub fn unavailable_link() -> Self {
        Self::menu("Copy link", |_, _, _| {}).blocked(Some("This entry has no unique link."))
    }

    properties! {
        blocked(reason),
        destructive,
    }
}

// Tests: a key costs the rows on screen, whatever the count of rows.
#[cfg(test)]
thread_local! { static VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) } }

#[cfg(test)]
pub fn take_visits() -> usize {
    VISITS.replace(0)
}

fn visit(_rows: usize) {
    #[cfg(test)]
    VISITS.set(VISITS.get() + _rows);
}

pub trait RowIds {
    fn id(&self, row: usize) -> Option<SharedString>;
    fn row_of(&self, id: &str) -> Option<usize>;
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
}

impl RowIds for RowIndex {
    fn id(&self, row: usize) -> Option<SharedString> {
        visit(1);
        self.ids.get(row).cloned().flatten()
    }

    fn row_of(&self, id: &str) -> Option<usize> {
        visit(1);
        self.rows.get(id).copied()
    }
}

#[derive(Default)]
pub struct KeptIndex {
    stamp: Option<Box<dyn std::any::Any>>,
    index: Rc<RowIndex>,
}

impl KeptIndex {
    pub fn row_of(&self, id: &str) -> Option<usize> {
        self.index.row_of(id)
    }

    pub fn of<T: 'static>(
        &mut self,
        source: &std::sync::Arc<T>,
        ids: impl FnOnce(&T) -> Vec<Option<SharedString>>,
    ) -> (Rc<RowIndex>, bool) {
        struct Source<T>(std::sync::Arc<T>);
        impl<T> PartialEq for Source<T> {
            fn eq(&self, other: &Self) -> bool {
                std::sync::Arc::ptr_eq(&self.0, &other.0)
            }
        }
        self.made(Source(source.clone()), || ids(source))
    }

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
        }
        (Rc::clone(&self.index), !same)
    }
}

struct Rows<V> {
    index: Box<dyn Fn(&mut V) -> Rc<dyn RowIds>>,
    commands: Box<dyn Fn(&mut V, &SharedString) -> Vec<RowCommand<V>>>,
    /// Whether a row shows a menu button, and where the row takes it from.
    trigger: Option<(Box<dyn Fn(&SharedString) -> bool>, super::list::MenuSlot)>,
}

pub struct Keys<V> {
    owner: Rc<dyn Fn(&mut V) -> &mut KeyList>,
    act: RowAct<V>,
    toggle: Option<RowAct<V>>,
    count: usize,
    page: usize,
    rows: Option<Rc<Rows<V>>>,
    start: Option<SharedString>,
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

fn menu_id(list: &ElementId, id: &str) -> ElementId {
    (list.clone(), format!("menu:{id}")).into()
}

impl<V: 'static> Keys<V> {
    pub fn listed(&self) -> super::list::Listed {
        let slot = self
            .rows
            .as_ref()
            .and_then(|rows| rows.trigger.as_ref())
            .map(|(_, slot)| slot.clone());
        super::list::Listed::in_list(self.tree.is_some(), slot)
    }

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

    pub fn toggle_on_space(
        mut self,
        toggle: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        self.toggle = Some(Rc::new(toggle));
        self
    }

    pub fn indexed<I: RowIds + 'static>(self, index: impl Fn(&mut V) -> Rc<I> + 'static) -> Self {
        self.rows_with_controls(index, |_, _| Vec::new())
    }

    pub fn rows_with_controls<I: RowIds + 'static>(
        self,
        index: impl Fn(&mut V) -> Rc<I> + 'static,
        commands: impl Fn(&mut V, &str) -> Vec<RowCommand<V>> + 'static,
    ) -> Self {
        self.bind(index, None, move |view, id| commands(view, id))
    }

    pub fn rows<I: RowIds + 'static>(
        self,
        index: impl Fn(&mut V) -> Rc<I> + 'static,
        commands: impl Fn(&mut V, &str) -> Vec<RowCommand<V>> + 'static,
    ) -> Self {
        self.row_menus(
            index,
            |id| Some(id.clone()),
            move |view, id| commands(view, &id),
        )
    }

    pub fn row_menus<I: RowIds + 'static, T: 'static>(
        self,
        index: impl Fn(&mut V) -> Rc<I> + 'static,
        target: impl Fn(&SharedString) -> Option<T> + 'static,
        commands: impl Fn(&mut V, T) -> Vec<RowCommand<V>> + 'static,
    ) -> Self {
        let target = Rc::new(target);
        let shown = target.clone();
        self.bind(
            index,
            Some(Box::new(move |id| shown(id).is_some())),
            move |view, id| target(id).map_or_else(Vec::new, |target| commands(view, target)),
        )
    }

    fn bind<I: RowIds + 'static>(
        mut self,
        index: impl Fn(&mut V) -> Rc<I> + 'static,
        trigger: Option<Box<dyn Fn(&SharedString) -> bool>>,
        commands: impl Fn(&mut V, &SharedString) -> Vec<RowCommand<V>> + 'static,
    ) -> Self {
        self.rows = Some(Rc::new(Rows {
            index: Box::new(move |view| index(view) as Rc<dyn RowIds>),
            trigger: trigger.map(|show| (show, super::list::MenuSlot::default())),
            commands: Box::new(commands),
        }));
        self
    }

    pub fn opens_as_it_moves(
        mut self,
        total: usize,
        open: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        self.live = Some((total, Rc::new(open)));
        self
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
                let list = (self.owner)(view);
                if list.measured.is_none() {
                    list.reveal(at);
                } else if list.visible_active().is_none() {
                    list.reflow = Some(at);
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
        if list.active.is_some() && !list.suggested {
            return self.follow(view);
        }
        let id = row.and_then(|row| self.id(view, row));
        let list = (self.owner)(view);
        list.replace_results(row, id, reveal);
        list.mark_suggested();
    }

    pub fn active(&self, view: &mut V) -> Option<usize> {
        (self.owner)(view).active(self.count)
    }

    pub fn act(&self, view: &mut V, row: usize, window: &mut Window, cx: &mut Context<V>) {
        let focus = (self.owner)(view).focus_handle(cx, true);
        window.focus(&focus, cx);
        self.act_on(view, row, window, cx);
    }

    fn act_on(&self, view: &mut V, row: usize, window: &mut Window, cx: &mut Context<V>) {
        self.set_active(view, row);
        (self.act)(view, row, window, cx);
    }

    fn id(&self, view: &mut V, row: usize) -> Option<SharedString> {
        (self.rows.as_ref()?.index)(view).id(row)
    }

    pub fn track_active(&self, view: &mut V, row: usize) {
        let id = self.id(view, row);
        (self.owner)(view).track_row(row, id);
    }

    /// The active row is its object's row now.
    fn follow(&self, view: &mut V) {
        if let Some(rows) = &self.rows
            && let Some(id) = (self.owner)(view).active_id.clone()
        {
            let now = (rows.index)(view).row_of(&id);
            let list = (self.owner)(view);
            match now {
                Some(_) => list.active = now,
                None => list.reset(),
            }
        }
    }

    /// The nearest row with an object, first in the direction of the step.
    fn object_row(&self, view: &mut V, row: usize, down: bool) -> usize {
        let Some(rows) = &self.rows else {
            return row;
        };
        let index = (rows.index)(view);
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
        key: RowGesture,
        id: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> bool {
        let Some(rows) = self.rows.clone() else {
            return false;
        };
        let Some(id) = id.or_else(|| (self.owner)(view).active_id.clone()) else {
            return false;
        };
        let Some(row) = (rows.index)(view).row_of(&id) else {
            return false;
        };
        let commands = (rows.commands)(view, &id);
        if key == RowGesture::Menu {
            if commands.is_empty() {
                return false;
            }
            self.set_active(view, row);
            let list = (self.owner)(view);
            let Some(list_id) = list.id.clone() else {
                return false;
            };
            let items = commands
                .into_iter()
                .map(|command| command.into_item(&id, cx))
                .collect();
            super::menu::open_row(menu_id(&list_id, &id), items, window, cx);
            return true;
        }
        let RowGesture::Command(key) = key else {
            return false;
        };
        let Some(command) = commands
            .into_iter()
            .find(|command| command.key == Some(key))
        else {
            return false;
        };
        if command.blocked.is_none() {
            (command.act)(view, window, cx);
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
            } else if !list.focus_handle(cx, true).is_focused(window) {
                return;
            }
            if keys.on_key(view, &event.keystroke, from_field, window, cx) {
                cx.stop_propagation();
                cx.notify();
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
        let focus = (self.owner)(view).focus_handle(cx, true);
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
        if !from_field
            && let Some(tree) = &self.tree
            && let Some(key) =
                super::key_table::find(TREE_KEYS, &keystroke.key, keystroke.modifiers, false)
        {
            return self.tree_key(view, tree, key);
        }
        let ctrl = keystroke.modifiers.secondary(cx);
        let found = super::key_table::find(ROW_KEYS, &keystroke.key, keystroke.modifiers, ctrl)
            .filter(|key| !matches!(key, RowGesture::Move | RowGesture::Open))
            .filter(|key| !from_field || matches!(key, RowGesture::Menu | Command(Alternate)));
        if let Some(key) = found {
            return self.command(view, key, None, window, cx);
        }
        let Some(command) = ListCommand::from_key(keystroke, from_field) else {
            return false;
        };
        let count = self.live.as_ref().map_or(self.count, |(total, _)| *total);
        let list = (self.owner)(view);
        let (active, wrap) = (list.active(count), list.wrap_arrows);
        if command == ListCommand::Open {
            let Some(row) = active else {
                return false;
            };
            match &self.toggle {
                Some(toggle) if keystroke.key == "space" => toggle(view, row, window, cx),
                _ => self.act_on(view, row, window, cx),
            }
            return true;
        }
        // The first step enters the list at the open object.
        let start = match (&self.rows, &self.start) {
            (Some(rows), Some(id)) if active.is_none() && command.is_step() => {
                (rows.index)(view).row_of(id).filter(|&at| at < self.count)
            }
            _ => None,
        };
        let Some(mut row) = start.or_else(|| command.step(active, count, self.page, wrap)) else {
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
        if let Some((_, open)) = &self.live {
            open(view, row, window, cx);
        }
        true
    }

    pub fn field(&self, field: super::TextField, cx: &mut Context<V>) -> Div {
        div().child(field.list_keys(self.handler(true, cx)))
    }

    /// Draws each row's ring, menu and mouse presses. `range` is what can be on screen: Tab stops
    /// at the active row in it, or at its first object.
    fn decorate(
        &self,
        list_id: &ElementId,
        view: &mut V,
        cx: &mut Context<V>,
    ) -> impl Fn(usize, AnyElement, Option<usize>, &mut Window, &mut App) -> AnyElement + 'static
    {
        let keys = self.clone();
        let list_id = list_id.clone();
        let list = (self.owner)(view);
        list.id = Some(list_id.clone());
        let entity = cx.entity().downgrade();
        let focus = list.focus_handle(cx, true);
        let field = list.field.clone();
        let copied = list.copied_row().map(str::to_owned);
        let active = list.active(self.count);
        let index = self.rows.as_ref().map(|rows| (rows.index)(view));
        move |at, row, stop, window, cx| {
            visit(1);
            let selected = active == Some(at);
            let c = colors();
            let object = index.as_ref().and_then(|index| index.id(at));
            let stop = stop == Some(at);
            let ring = active.map_or(stop, |i| i == at)
                && row_has_keyboard(&focus, field.as_ref().filter(|_| active.is_some()), window);
            let receipt = copied.is_some() && copied.as_deref() == object.as_deref();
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
            let slot = keys.rows.as_ref().and_then(|rows| rows.trigger.as_ref());
            let row = if let (Some(id), Some((show, slot))) = (&object, slot)
                && show(id)
            {
                let menu = gesture(id, RowGesture::Menu);
                let mid = menu_id(&list_id, id);
                let expanded = super::menu::is_open(&mid, window, cx);
                let button = (mid.clone(), "actions");
                let trigger = if selected {
                    super::IconButton::more(button, "the selected row")
                } else {
                    super::IconButton::overflow(button, "More row actions")
                };
                let trigger = trigger
                    .listed(keys.listed())
                    .row_menu(&mid, window, cx)
                    .on_click(move |_, window, cx| {
                        menu(window, cx);
                        cx.stop_propagation();
                    });
                let menu = super::h_flex()
                    .flex_none()
                    .when(receipt, |slot| {
                        slot.pl(crate::gui::theme::XS)
                            .child(super::secondary_text("Copied"))
                    })
                    .child(
                        div()
                            .flex_none()
                            .child(trigger)
                            .when(!selected && !expanded, |slot| {
                                slot.invisible().group_hover(GROUP, |slot| slot.visible())
                            }),
                    );
                super::list::WithMenu(slot.clone(), row, menu).into_any_element()
            } else if receipt {
                super::h_flex()
                    .gap(crate::gui::theme::XS)
                    .child(div().flex_1().min_w_0().child(row))
                    .child(super::secondary_text("Copied").flex_none())
                    .into_any_element()
            } else {
                row
            };
            let mut frame = div()
                .id((list_id.clone(), format!("row-{at}")))
                .relative()
                .group(GROUP)
                .when(stop, |row| row.track_focus(&focus))
                .w_full()
                .child(row);
            if ring {
                frame = frame.child(super::target(super::focus::stroke(c.focus), "Keyboard row"));
            }
            let Some(object) = object else {
                return frame.into_any_element();
            };
            let menu = gesture(&object, RowGesture::Menu);
            let beside = gesture(&object, Command(Beside));
            let held = beside.clone();
            frame = frame
                .on_mouse_down(gpui::MouseButton::Right, move |_, window, cx| {
                    menu(window, cx);
                })
                .on_mouse_up(gpui::MouseButton::Middle, move |_, window, cx| {
                    beside(window, cx);
                })
                // Ctrl+click is the row's beside, before the row's own press hears it.
                .capture_any_mouse_down(move |event, window, cx| {
                    if event.button == gpui::MouseButton::Left && event.modifiers.secondary(cx) {
                        held(window, cx);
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
        let decorate = self.decorate(&id, view, cx);
        let active = self.active(view);
        let stop = self.tab_row(view, active);
        let rows = move |range: Range<usize>, window: &mut Window, cx: &mut App| {
            let stop = stop(range.clone());
            let drawn = rows(range.clone(), window, cx);
            range
                .zip(drawn)
                .map(|(at, row)| decorate(at, row.into_any_element(), stop, window, cx))
                .collect::<Vec<_>>()
        };
        let scroll = (self.owner)(view).scroll.clone();
        let rows = uniform_column(id.clone(), &scroll, self.count, rows);
        self.named(&id, name, |frame| frame.child(rows), cx)
    }

    /// The row of the list's Tab stop, among the rows in a range: one that is drawn, so that the
    /// list hears its keys.
    fn tab_row(
        &self,
        view: &mut V,
        active: Option<usize>,
    ) -> impl Fn(Range<usize>) -> Option<usize> + 'static {
        let index = self.rows.as_ref().map(|rows| (rows.index)(view));
        move |mut range| {
            active.filter(|at| range.contains(at)).or_else(|| {
                range.find(|&at| index.as_ref().is_none_or(|index| index.id(at).is_some()))
            })
        }
    }

    fn named(
        &self,
        id: &ElementId,
        name: impl Into<SharedString>,
        body: impl FnOnce(gpui::Stateful<Div>) -> gpui::Stateful<Div>,
        cx: &mut Context<V>,
    ) -> AnyElement {
        let name = name.into();
        let role = if self.tree.is_some() {
            gpui::Role::Tree
        } else {
            gpui::Role::ListBox
        };
        let element = body(frame(id, &name, role, self.handler(false, cx)));
        super::target(element, name).into_any_element()
    }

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
        self.follow(view);
        let decorate = self.decorate(&id, view, cx);
        let active = self.active(view);
        let stop = self.tab_row(view, active)(0..self.count);
        let rows = (0..)
            .zip(rows)
            .map(|(at, row)| decorate(at, row, stop, window, cx));
        let rows = rows.collect::<Vec<_>>();
        let column = |frame: gpui::Stateful<Div>| frame.h_auto().flex().flex_col().children(rows);
        self.named(&id, name, column, cx)
    }

    /// One line of equal cards that scrolls sideways. Returns the cards that are whole on screen.
    pub fn strip(
        &self,
        (id, name): (&'static str, &'static str),
        view: &mut V,
        (room, width): (Pixels, Pixels),
        row: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) -> AnyElement,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> (AnyElement, Range<usize>) {
        use gpui_component::scroll::ScrollableElement as _;

        self.follow(view);
        let id = ElementId::from(id);
        let list = (self.owner)(view);
        let active = list.active(self.count);
        let focus = list.focus_handle(cx, true);
        let strip = list.strip.get_or_insert_with(Default::default);
        let scroll = strip.scroll.clone();
        let extent = width * self.count as f32;
        let mut left = -scroll.offset().x;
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
        let start = (left / width).floor() as usize;
        let end = (((left + room) / width).ceil() as usize).min(self.count);
        let decorate = self.decorate(&id, view, cx);
        let stop = self.tab_row(view, active)(start..end);
        let space = |count: usize| div().flex_none().w(width * count as f32);
        let rows = (start..end)
            .map(|at| {
                let row = row(view, at, window, cx);
                space(1).child(decorate(at, row, stop, window, cx))
            })
            .collect::<Vec<_>>();
        let (before, after) = super::scroll::takes_asks(&scroll, gpui::Axis::Horizontal);
        let handler = self.handler(false, cx);
        let line = super::h_flex()
            .id(id.clone())
            .w_full()
            .overflow_x_scroll()
            .track_scroll(&scroll)
            .child(space(start))
            .children(rows)
            .child(space(self.count - end));
        let sideways = move |event: &KeyDownEvent, window: &mut Window, cx: &mut App| {
            let mut event = event.clone();
            event.keystroke.key = match event.keystroke.key.as_str() {
                "left" => "up".to_owned(),
                "right" => "down".to_owned(),
                _ => return handler(&event, window, cx),
            };
            handler(&event, window, cx);
        };
        let element = frame(&id, &name.into(), gpui::Role::ListBox, sideways)
            .border_0()
            .relative()
            .child(before)
            .child(line)
            .child(after)
            .when(extent > room, |line| {
                line.pb(SCROLL_BAR_WIDTH).horizontal_scrollbar(&scroll)
            });
        let whole =
            (left / width).ceil() as usize..(((left + room) / width).floor() as usize).min(end);
        (super::target(element, name).into_any_element(), whole)
    }

    /// A list of rows of any height.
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
        (self.owner)(view).measured = Some(state.clone());
        self.follow(view);
        let list = (self.owner)(view);
        let columns = list.columns.clone();
        if let Some(row) = list.reflow.take()
            && list.active == Some(row)
        {
            list.reveal(row);
        }
        let (top, shown) = (list.top_row(state), list.visible_active());
        let stop = shown.or_else(|| self.tab_row(view, None)(top..self.count));
        let decorate = self.decorate(&id, view, cx);
        let rows =
            super::virtual_list::measured_column(id.clone(), state, move |at, window, cx| {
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
        self.named(&id, name, |frame| frame.child(rows), cx)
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
