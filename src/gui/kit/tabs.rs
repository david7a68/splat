use super::{button::element_name, target};
use crate::gui::theme::{Density, RADIUS_CONTROL, S, Type, TypeExt, UNDERLINE_WIDTH, XS, colors};
use gpui::{
    App, ElementId, FocusHandle, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};

type OnSelect = super::OnSelect<usize>;
type MenuOf = std::rc::Rc<dyn Fn(usize, &mut Window, &mut App) -> Vec<super::MenuItem>>;

use super::Chord::Plain;

super::key_table::actions!(pub TabKey, KEYS {
    Next [Plain("right")] => "The next tab",
    Previous [Plain("left")] => "The tab before",
    Rename [Plain("f2")] => "Rename the tab, if available",
});

#[derive(IntoElement)]
pub struct Segmented {
    id: ElementId,
    options: Vec<(SharedString, SharedString)>,
    chosen: usize,
    small: bool,
    listed: bool,
    toggle: Option<super::Button>,
    on_select: Option<OnSelect>,
    on_rename: Option<OnSelect>,
    menu: Option<MenuOf>,
}

#[derive(Clone)]
pub(super) struct Row {
    id: SharedString,
    /// Empty for a row in a menu or a picker.
    focus: Vec<FocusHandle>,
    count: usize,
    chosen: usize,
    on_select: Option<OnSelect>,
}

pub fn begin_frame(window: &Window, cx: &mut App) {
    super::layer::of(window, cx).tabs.clear();
}

const SCOPE: &str = "tabs";

pub fn scope<E: InteractiveElement>(element: E, row: impl Into<ElementId>) -> E {
    scope_with(element, "", row)
}

pub fn scope_with<E: InteractiveElement>(element: E, own: &str, row: impl Into<ElementId>) -> E {
    let mut context = gpui::KeyContext::parse(own).unwrap_or_default();
    context.set(SCOPE, row.into().to_string());
    element.key_context(context)
}

impl Row {
    fn step(&self, forward: bool, window: &mut Window, cx: &mut App) -> bool {
        use super::ListCommand;
        let mut tabs = self.focus.iter();
        let from = tabs.position(|tab| tab.is_focused(window));
        let step = match forward {
            true => ListCommand::Down,
            false => ListCommand::Up,
        };
        let from = Some(from.unwrap_or(self.chosen));
        let Some(to) = step.step(from, self.count, 1, true) else {
            return false;
        };
        if let Some(tab) = self.focus.get(to) {
            window.focus(tab, cx);
        }
        if to != self.chosen
            && let Some(select) = self.on_select.clone()
        {
            window.defer(cx, move |window, cx| select(&to, window, cx));
        }
        window.refresh();
        true
    }
}

pub fn step(forward: bool, window: &mut Window, cx: &mut App) -> bool {
    let scopes = window.context_stack();
    let Some(id) = scopes.iter().rev().find_map(|scope| scope.get(SCOPE)) else {
        return false;
    };
    super::layer::get(window, cx)
        .and_then(|state| state.tabs.iter().find(|row| &row.id == id))
        .cloned()
        .is_some_and(|row| row.step(forward, window, cx))
}

/// Step the first row of tabs inside `area`, for a keyboard that is on none. A row in a menu or a
/// picker has no tab to look for. Only a page draws one, so it counts as inside.
pub fn step_first(area: &FocusHandle, forward: bool, window: &mut Window, cx: &mut App) -> bool {
    let inside = |row: &&Row| {
        let mut tabs = row.focus.iter();
        row.focus.is_empty() || tabs.any(|tab| area.contains(tab, window))
    };
    let row = super::layer::get(window, cx).and_then(|state| state.tabs.iter().find(inside));
    row.cloned()
        .is_some_and(|row| row.step(forward, window, cx))
}

/// Keep Ctrl+Tab for a picker without building a segment for every choice.
pub fn menu_row(
    id: impl Into<ElementId>,
    count: usize,
    chosen: usize,
    select: impl Fn(&usize, &mut Window, &mut App) + 'static,
    window: &Window,
    cx: &mut App,
) {
    super::layer::of(window, cx).tabs.push(Row {
        id: id.into().to_string().into(),
        focus: Vec::new(),
        count,
        chosen,
        on_select: Some(std::rc::Rc::new(select)),
    });
}

impl Segmented {
    pub fn new(
        id: impl Into<ElementId>,
        options: impl IntoIterator<Item = impl Into<SharedString>>,
        chosen: usize,
    ) -> Self {
        Self::keyed(
            id,
            options.into_iter().map(|words| {
                let words = words.into();
                (words.clone(), words)
            }),
            chosen,
        )
    }

    pub fn keyed(
        id: impl Into<ElementId>,
        options: impl IntoIterator<Item = (impl Into<SharedString>, impl Into<SharedString>)>,
        chosen: usize,
    ) -> Self {
        let options = options.into_iter();
        Self {
            id: id.into(),
            options: options
                .map(|(key, words)| (key.into(), words.into()))
                .collect(),
            chosen,
            small: false,
            listed: false,
            toggle: None,
            on_select: None,
            on_rename: None,
            menu: None,
        }
    }

    properties! { small, }

    /// A view toggle for what the tabs show. It stands after the row, or last in the drop-down.
    pub fn toggle(mut self, toggle: super::Button) -> Self {
        self.toggle = Some(toggle);
        self
    }

    pub fn in_menu(self, window: &Window, cx: &mut App) {
        self.register(Vec::new(), window, cx);
    }

    fn id_for(&self, key: &SharedString) -> ElementId {
        ElementId::from((self.id.clone(), key.clone()))
    }

    fn handles(&self, window: &mut Window, cx: &mut App) -> Vec<FocusHandle> {
        let options = self.options.iter().enumerate();
        let handles = options.map(|(at, (key, _))| {
            let tab = at == self.chosen || (at == 0 && self.chosen >= self.options.len());
            super::focus::own_handle(&self.id_for(key), window, cx).tab_stop(tab)
        });
        handles.collect()
    }

    /// The row, or one button when `room` is too small for it, and whether that form fits.
    pub fn fit(self, room: gpui::Pixels, window: &Window) -> (Self, bool) {
        let toggle = self.toggle.as_ref();
        let toggle = toggle.map_or(px(0.), |toggle| XS + toggle.width(window));
        let row = self.width(window) + toggle <= room;
        let fits = row || self.list_width(window) <= room;
        (self.listed(!row), fits)
    }

    /// One button in place of the row. It shows the chosen tab, and its menu has them all.
    pub(super) fn listed(mut self, listed: bool) -> Self {
        self.listed = listed;
        self
    }

    fn list_button(&self) -> super::Button {
        let chosen = self.options.get(self.chosen).or(self.options.first());
        let words = chosen.map(|(_, words)| words.clone()).unwrap_or_default();
        super::Button::quiet((self.id.clone(), "list-button"), words)
            .icon_after(crate::gui::icons::DOWN)
    }

    pub(super) fn list_width(&self, window: &Window) -> gpui::Pixels {
        self.list_button().width(window)
    }

    fn list(&self, focus: &[FocusHandle]) -> super::MenuButton {
        let mut button = self.list_button();
        button.press.keyboard = focus.get(self.chosen).or(focus.first()).cloned();
        let list = super::MenuButton::new((self.id.clone(), "list"), button);
        let tabs = self.options.iter().enumerate().map(|(at, (key, words))| {
            let select = self.on_select.clone().filter(|_| at != self.chosen);
            let tab = focus[at].clone();
            super::MenuItem::keyed(key.clone(), words.clone())
                .checked(at == self.chosen)
                .on_click(move |_, window, cx| {
                    // Also after a click, as on a tab in the row.
                    window.focus(&tab, cx);
                    if let Some(select) = &select {
                        select(&at, window, cx);
                    }
                })
        });
        tabs.fold(list, super::MenuButton::item)
    }

    fn register(&self, focus: Vec<FocusHandle>, window: &Window, cx: &mut App) -> Row {
        let row = Row {
            id: self.id.to_string().into(),
            focus,
            count: self.options.len(),
            chosen: self.chosen,
            on_select: self.on_select.clone(),
        };
        // The page's list or document has first choice. Otherwise start at its chosen tab.
        if let Some(chosen) = row.focus.get(row.chosen) {
            super::pane_step::home(chosen.clone(), window, cx);
        }
        super::layer::of(window, cx).tabs.push(row.clone());
        row
    }

    fn faces(&self) -> (Type, Type) {
        if self.small {
            (Type::Small, Type::Small)
        } else {
            (Type::Body, Type::Strong)
        }
    }

    pub fn width(&self, window: &Window) -> gpui::Pixels {
        let (_, strong) = self.faces();
        self.options.iter().fold(px(0.), |width, (_, label)| {
            width + super::measure::width(window, strong, label) + S * 2.
        })
    }

    event_handler!(on_select(&usize));
    event_handler!(on_rename(&usize));

    /// The menu of each tab, by its place in the row.
    pub fn menus(
        mut self,
        make: impl Fn(usize, &mut Window, &mut App) -> Vec<super::MenuItem> + 'static,
    ) -> Self {
        self.menu = Some(std::rc::Rc::new(make));
        self
    }
}

pub(crate) fn segment(
    id: ElementId,
    words: &SharedString,
    chosen: bool,
    (plain, strong): (Type, Type),
) -> gpui::Stateful<gpui::Div> {
    let c = colors();
    let (ty, ink) = if chosen {
        (strong, c.text)
    } else {
        (plain, c.muted)
    };
    // The room of the strong words, so that a choice moves nothing.
    let room = div()
        .ty(strong)
        .text_color(gpui::transparent_black())
        .h(px(0.0))
        .overflow_hidden()
        .child(words.clone());
    div()
        .id(id)
        .relative()
        .flex()
        .flex_col()
        .justify_center()
        .h(Density::Read.control())
        .px(S)
        .rounded(RADIUS_CONTROL)
        .when(!chosen, |segment| {
            segment.cursor_pointer().hover(|s| s.bg(c.hover))
        })
        .role(gpui::Role::Tab)
        .aria_label(words.clone())
        .aria_selected(chosen)
        .child(super::text(ty, ink, words.clone()).whitespace_nowrap())
        .child(room)
        .when(chosen, |segment| {
            let line = div().absolute().bottom_0().left(px(2.0)).right(px(2.0));
            segment.child(line.h(UNDERLINE_WIDTH).bg(c.accent))
        })
}

impl RenderOnce for Segmented {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let toggle = self.toggle.take();
        let focus = self.handles(window, cx);
        // Where a tab has the keyboard, the chosen one has it: after a choice in the row or in its
        // list, when one takes the place of the other, and when a tab goes.
        let last = ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "last".into());
        let last = window.use_keyed_state(last, cx, |_, _| Vec::new());
        let last = last.update(cx, |last, _| std::mem::replace(last, focus.clone()));
        let mut tabs = last.iter().chain(&focus);
        if let Some(chosen) = focus.get(self.chosen)
            && !chosen.is_focused(window)
            && tabs.any(|tab| tab.is_focused(window))
        {
            window.focus(chosen, cx);
        }
        let tabs = self.register(focus.clone(), window, cx);
        let rename = self.on_rename.clone();
        let keys = move |event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut App| {
            let key = &event.keystroke;
            // The open list has its own keys.
            let on_tab = tabs.focus.iter().any(|tab| tab.is_focused(window));
            if let Some(step) =
                super::key_table::find(KEYS, &key.key, key.modifiers, key.modifiers.secondary(cx))
                && on_tab
            {
                if step == TabKey::Rename {
                    let Some(rename) = &rename else { return };
                    rename(&tabs.chosen, window, cx);
                } else {
                    tabs.step(step == TabKey::Next, window, cx);
                }
                cx.stop_propagation();
            }
        };
        let frame = super::flex_row()
            .id(self.id.clone())
            .flex_wrap()
            .on_key_down(keys);
        if self.listed {
            let list = self.list(&focus);
            let toggle = toggle.map(super::MenuItem::from);
            let toggle = toggle.map(super::MenuItem::rule_before);
            return frame.child(toggle.into_iter().fold(list, super::MenuButton::item));
        }
        let segments = self
            .options
            .iter()
            .enumerate()
            .map(|(index, (key, words))| {
                let chosen = index == self.chosen;
                let id = self.id_for(key);
                let segment = segment(id.clone(), words, chosen, self.faces());
                let ring = super::focus::Ring::Border;
                let mut segment = super::focus::tab_stop(segment, &focus[index], ring, window, cx);
                let select = self.on_select.clone().filter(|_| !chosen);
                if let Some(rename) = self.on_rename.clone() {
                    let right = rename.clone();
                    let opener = focus[index].clone();
                    let handle = focus[index].clone();
                    if self.menu.is_none() {
                        let ask =
                            move |_: &gpui::MouseDownEvent, window: &mut Window, cx: &mut App| {
                                window.focus(&opener, cx);
                                right(&index, window, cx);
                                cx.stop_propagation();
                            };
                        segment = segment.on_mouse_down(gpui::MouseButton::Right, ask);
                    }
                    segment = segment.on_click(move |event, window, cx| {
                        window.focus(&handle, cx);
                        if event.click_count() == 2 {
                            rename(&index, window, cx);
                        } else if let Some(select) = &select {
                            select(&index, window, cx);
                        }
                    });
                } else if let Some(select) = select {
                    segment = segment.on_click(move |_, window, cx| select(&index, window, cx));
                }
                if let Some(make) = self.menu.clone() {
                    let menu = ElementId::from((id.clone(), "menu"));
                    let make = move |window: &mut Window, cx: &mut App| make(index, window, cx);
                    segment = super::menu::name_menu(segment, menu, make, window, cx);
                }
                let segment = super::target_as(segment, words.clone(), Some(gpui::Role::Tab));
                target(segment, element_name(&id))
            });
        let toggle = toggle.map(|toggle| div().ml(XS).child(toggle));
        frame.children(segments).children(toggle)
    }
}
