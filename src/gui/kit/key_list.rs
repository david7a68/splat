//! A long list that the keyboard walks (`docs/design-system.md`, Lists and rows): a window of
//! rows (`uniform_column`), one active row, and one Tab stop for the whole list. The page keeps a
//! [`KeyList`] in its GPUI state; [`Keys`] says where it is and what a row does; the list and the
//! search field over it take their keys through the same [`KeyList::key`].
//!
//! - Up, Down, Page Up and Page Down move the active row, from the field and from the list.
//! - Home and End move it from the list (in the field they move the caret).
//! - Enter acts on the active row, from the field and from the list; Space from the list.
//! - Tab leaves the list. The active row always comes into view.
use super::{
    ListCommand, ListEffect, Row, handle_list_key,
    virtual_list::{uniform_column, visible_rows},
};
use crate::gui::theme::{FOCUS_WIDTH, RADIUS_CONTROL, colors};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, Div, ElementId, FocusHandle, InteractiveElement, IntoElement,
    KeyDownEvent, Keystroke, ParentElement, Pixels, SharedString, StatefulInteractiveElement,
    Styled, UniformListScrollHandle, Window, div,
};
use std::ops::Range;
use std::rc::Rc;

/// A key list's state: its scroll and its active row. The one owner of both.
#[derive(Default)]
pub struct KeyList {
    scroll: UniformListScrollHandle,
    active: Option<usize>,
    focus: Option<FocusHandle>,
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
    ) -> Option<ListEffect> {
        let command = ListCommand::from_key(keystroke, from_field)?;
        let effect = command.effect(self.active.into(), count, page)?;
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
        self.active = Some(row);
        self.scroll
            .scroll_to_item(row, gpui::ScrollStrategy::Nearest);
    }

    /// The list's focus. A list box is a Tab stop; a page may track the focus of a virtual row.
    pub fn focus_handle(&mut self, cx: &App, tab_stop: bool) -> FocusHandle {
        self.focus
            .get_or_insert_with(|| cx.focus_handle().tab_stop(tab_stop))
            .clone()
    }

    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus
            .as_ref()
            .is_some_and(|focus| focus.is_focused(window))
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        if let Some(focus) = &self.focus {
            window.focus(focus, cx);
        }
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

    /// The handler of keys typed in the field (`from_field`) or in the list.
    fn handler(
        &self,
        from_field: bool,
        cx: &mut Context<V>,
    ) -> impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static {
        let keys = self.clone();
        handle_list_key(cx, move |view, key, window, cx| {
            let list = (keys.owner)(view);
            match list.key(key, keys.count, keys.page, from_field) {
                None => return false,
                Some(ListEffect::Select(_)) => {}
                Some(ListEffect::Open(row)) => (keys.act)(view, row, window, cx),
            }
            true
        })
    }

    /// `field` (the list's search) with the list's keys: Up, Down, Page Up, Page Down and Enter
    /// (`TextField::list_keys`: none while an input method composes).
    pub fn field(&self, field: super::TextField, cx: &mut Context<V>) -> Div {
        div().child(field.list_keys(self.handler(true, cx)))
    }

    /// Each visible row takes the active state and action from the same owner as the keys.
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
            let selected = (keys.owner)(view).active(keys.count) == Some(at);
            let act = keys.act.clone();
            Some(
                row(view, at, window, cx)?
                    .listed()
                    .height(row_height)
                    .selected(selected)
                    .on_click(cx.listener(move |view, _, window, cx| {
                        act(view, at, window, cx);
                    })),
            )
        });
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
