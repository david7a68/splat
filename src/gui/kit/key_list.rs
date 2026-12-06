//! A long list that the keyboard walks (`docs/design-system.md`, Lists and rows): a window of
//! rows (`uniform_column`), one active row, and one Tab stop for the whole list. The page keeps a
//! [`KeyList`] in its GPUI state; [`Keys`] says where it is and what a row does; the list and the
//! search field over it take their keys through the same [`KeyList::key`].
//!
//! - Up, Down, Page Up and Page Down move the active row, from the field and from the list.
//! - Home and End move it from the list (in the field they move the caret).
//! - Enter acts on the active row, from the field and from the list; Space from the list.
//! - Tab leaves the list. The active row always comes into view.
use super::virtual_list::uniform_column;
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

/// A key list's state: its scroll and its active row. The one owner of both.
#[derive(Default)]
pub struct KeyList {
    scroll: UniformListScrollHandle,
    active: Option<usize>,
    focus: Option<FocusHandle>,
}

/// What a key did to the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListKey {
    /// The active row moved (and came into view).
    Moved,
    /// Enter or Space on the active row.
    Act(usize),
}

impl KeyList {
    /// The active row of a list of `count` rows, if a key chose one.
    pub fn active(&self, count: usize) -> Option<usize> {
        self.active.filter(|&row| row < count)
    }

    /// No row is active: the rows changed (a new search, the list opened again).
    pub fn reset(&mut self) {
        self.active = None;
    }

    /// What `keystroke` does to a list of `count` rows with `page` rows in view, typed in the
    /// search field (`from_field`) or in the list. None: the key is not the list's.
    pub fn key(
        &mut self,
        keystroke: &Keystroke,
        count: usize,
        page: usize,
        from_field: bool,
    ) -> Option<ListKey> {
        if keystroke.modifiers.modified() || count == 0 {
            return None;
        }
        let last = count - 1;
        let page = page.max(1);
        let active = self.active(count);
        let row = match (keystroke.key.as_str(), active) {
            ("enter", Some(row)) => return Some(ListKey::Act(row)),
            ("space", Some(row)) if !from_field => return Some(ListKey::Act(row)),
            ("down", None) | ("pagedown", None) => 0,
            ("up", None) | ("pageup", None) => last,
            ("down", Some(row)) => (row + 1).min(last),
            ("up", Some(row)) => row.saturating_sub(1),
            ("pagedown", Some(row)) => (row + page).min(last),
            ("pageup", Some(row)) => row.saturating_sub(page),
            ("home", _) if !from_field => 0,
            ("end", _) if !from_field => last,
            _ => return None,
        };
        self.select(row);
        Some(ListKey::Moved)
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
        self.active = Some(row);
        self.scroll
            .scroll_to_item(row, gpui::ScrollStrategy::Nearest);
    }

    /// A dialog can choose this list as its first focus.
    pub fn focus_handle(&mut self, cx: &App) -> FocusHandle {
        self.focus
            .get_or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone()
    }

    /// Draw the rows that fit. The caller supplies a handler for this list's keys.
    pub fn draw<R: IntoElement + 'static>(
        &self,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        row_height: Pixels,
        (count, page): (usize, usize),
        rows: impl Fn(Range<usize>, &mut Window, &mut App) -> Vec<R> + 'static,
        handler: impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let c = colors();
        let id = id.into();
        let name = name.into();
        let list = div()
            .id(ElementId::NamedChild(
                std::sync::Arc::new(id.clone()),
                "keys".into(),
            ))
            .key_context(WALKS)
            .focusable()
            .tab_stop(true)
            .when_some(self.focus.as_ref(), |list, focus| list.track_focus(focus))
            .role(gpui::Role::ListBox)
            .aria_label(name.clone())
            .rounded(RADIUS_CONTROL)
            .border(FOCUS_WIDTH)
            .border_color(gpui::transparent_black())
            .focus_visible(|style| style.border_color(c.focus))
            .capture_key_down(handler)
            .h(row_height * count.min(page) as f32 + FOCUS_WIDTH * 2.0)
            .child(uniform_column(id, &self.scroll, count, rows));
        super::target(list, name).into_any_element()
    }

    /// `draw`, for a list that fills its parent's height (a page's list column) in place of a
    /// height of its own rows. The list's ring shows while no row is active; then the page draws
    /// the active row's ring.
    pub fn fill<R: IntoElement + 'static>(
        &self,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        count: usize,
        rows: impl Fn(Range<usize>, &mut Window, &mut App) -> Vec<R> + 'static,
        handler: impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let c = colors();
        let id = id.into();
        let name = name.into();
        let list = div()
            .id(ElementId::NamedChild(
                std::sync::Arc::new(id.clone()),
                "keys".into(),
            ))
            .key_context(WALKS)
            .focusable()
            .tab_stop(true)
            .when_some(self.focus.as_ref(), |list, focus| list.track_focus(focus))
            .role(gpui::Role::ListBox)
            .aria_label(name.clone())
            .rounded(RADIUS_CONTROL)
            .border(FOCUS_WIDTH)
            .border_color(gpui::transparent_black())
            .when(self.active(count).is_none(), |list| {
                list.focus_visible(|style| style.border_color(c.focus))
            })
            .capture_key_down(handler)
            .size_full()
            .child(uniform_column(id, &self.scroll, count, rows));
        super::target(list, name).into_any_element()
    }

    /// Whether the list holds the keyboard now.
    pub fn focused(&self, window: &Window) -> bool {
        self.focus
            .as_ref()
            .is_some_and(|focus| focus.is_focused(window))
    }
}

/// What a row of a view's key list does.
type RowAct<V> = Rc<dyn Fn(&mut V, usize, &mut Window, &mut Context<V>)>;

/// Where a view keeps a key list, and what its rows do: the keys' one way in.
pub struct Keys<V> {
    owner: Rc<dyn Fn(&mut V) -> &mut KeyList>,
    act: RowAct<V>,
    count: usize,
    page: usize,
}

impl<V> Clone for Keys<V> {
    fn clone(&self) -> Self {
        Self {
            owner: Rc::clone(&self.owner),
            act: Rc::clone(&self.act),
            count: self.count,
            page: self.page,
        }
    }
}

impl<V: 'static> Keys<V> {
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
            count,
            page,
        }
    }

    /// The active row, as the page draws it.
    pub fn active(&self, view: &mut V) -> Option<usize> {
        (self.owner)(view).active(self.count)
    }

    /// What row `row` does: a press on the row calls it, as Enter on the active row does.
    pub fn act(&self, view: &mut V, row: usize, window: &mut Window, cx: &mut Context<V>) {
        (self.act)(view, row, window, cx);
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
            match list.key(&event.keystroke, keys.count, keys.page, from_field) {
                None => return,
                Some(ListKey::Moved) => {}
                Some(ListKey::Act(row)) => (keys.act)(view, row, window, cx),
            }
            cx.stop_propagation();
            cx.notify();
        })
    }

    /// `field` (the list's search) with the list's keys: Up, Down, Page Up, Page Down and Enter
    /// (`TextField::list_keys`: none while an input method composes).
    pub fn field(&self, field: super::TextField, cx: &mut Context<V>) -> Div {
        div().child(field.list_keys(self.handler(true, cx)))
    }

    /// The list: `rows` makes the rows in view (`Row::listed`, the active one `selected`), each
    /// `row_height` tall; the list is as tall as its rows, `page` rows at most. Its name is its
    /// accessible name.
    pub fn list<R: IntoElement + 'static>(
        &self,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        view: &mut V,
        row_height: Pixels,
        rows: impl Fn(Range<usize>, &mut Window, &mut App) -> Vec<R> + 'static,
        cx: &mut Context<V>,
    ) -> AnyElement {
        (self.owner)(view).draw(
            id,
            name,
            row_height,
            (self.count, self.page),
            rows,
            self.handler(false, cx),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{KeyList, ListKey};
    use gpui::Keystroke;

    fn key(list: &mut KeyList, key: &'static str, from_field: bool) -> Option<ListKey> {
        list.key(&Keystroke::parse(key).unwrap(), 40, 10, from_field)
    }

    #[test]
    fn keys_move_one_active_row_and_act_on_it() {
        let mut list = KeyList::default();
        assert_eq!(key(&mut list, "enter", true), None, "no row is active yet");
        assert_eq!(key(&mut list, "down", true), Some(ListKey::Moved));
        assert_eq!(list.active(40), Some(0));
        assert_eq!(key(&mut list, "pagedown", true), Some(ListKey::Moved));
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
        assert_eq!(key(&mut list, "end", false), Some(ListKey::Moved));
        assert_eq!(list.active(40), Some(39));
        assert_eq!(key(&mut list, "down", false), Some(ListKey::Moved));
        assert_eq!(list.active(40), Some(39), "the last row stays the last");
        assert_eq!(key(&mut list, "enter", true), Some(ListKey::Act(39)));
        assert_eq!(key(&mut list, "space", false), Some(ListKey::Act(39)));
        assert_eq!(key(&mut list, "home", false), Some(ListKey::Moved));
        assert_eq!(list.active(40), Some(0));
        assert_eq!(key(&mut list, "tab", false), None, "Tab leaves the list");
        assert_eq!(key(&mut list, "ctrl-down", false), None);
        assert_eq!(list.active(3), Some(0));
        list.reset();
        assert_eq!(list.active(40), None);
        assert_eq!(key(&mut list, "up", true), Some(ListKey::Moved));
        assert_eq!(
            list.active(40),
            Some(39),
            "Up from no row starts at the end"
        );
    }
}
