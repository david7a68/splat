use super::{button::element_name, target};
use crate::gui::theme::{Density, RADIUS_CONTROL, S, Type, TypeExt, UNDERLINE_WIDTH, colors};
use gpui::{
    App, ElementId, FocusHandle, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};
use std::rc::Rc;

type OnSelect = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabKey {
    Next,
    Previous,
}

pub const KEYS: &[super::KeyRow<TabKey>] = &[
    super::KeyRow {
        action: TabKey::Next,
        chords: &[super::Chord::Plain("right")],
        words: "The next tab",
    },
    super::KeyRow {
        action: TabKey::Previous,
        chords: &[super::Chord::Plain("left")],
        words: "The tab before",
    },
];

#[derive(IntoElement)]
pub struct Segmented {
    id: ElementId,
    options: Vec<(SharedString, SharedString)>,
    chosen: usize,
    small: bool,
    on_select: Option<OnSelect>,
}

struct Row {
    id: SharedString,
    focus: Vec<FocusHandle>,
    count: usize,
    chosen: usize,
    on_select: Option<OnSelect>,
}

#[derive(Default)]
struct Windows(std::collections::HashMap<gpui::AnyWindowHandle, Vec<Row>>);

impl gpui::Global for Windows {}

pub fn begin_frame(window: &Window, cx: &mut App) {
    if let Some(windows) = cx.try_global::<Windows>()
        && windows.0.contains_key(&window.window_handle())
    {
        cx.global_mut::<Windows>().0.remove(&window.window_handle());
    }
}

pub(super) fn forget(id: gpui::WindowId, cx: &mut App) {
    if cx.has_global::<Windows>() {
        cx.global_mut::<Windows>()
            .0
            .retain(|handle, _| handle.window_id() != id);
    }
}

#[cfg(test)]
pub(super) fn keeps(id: gpui::WindowId, cx: &App) -> bool {
    cx.try_global::<Windows>()
        .is_some_and(|map| map.0.keys().any(|handle| handle.window_id() == id))
}

const SCOPE: &str = "TabScope";
const SCOPE_ROW: &str = "tabs";

pub fn scope<E: InteractiveElement>(element: E, row: impl Into<ElementId>) -> E {
    element.key_context(context(gpui::KeyContext::default(), row.into()))
}

pub fn scope_with<E: InteractiveElement>(element: E, own: &str, row: impl Into<ElementId>) -> E {
    let own = gpui::KeyContext::parse(own).unwrap_or_default();
    element.key_context(context(own, row.into()))
}

fn context(mut context: gpui::KeyContext, row: ElementId) -> gpui::KeyContext {
    context.add(SCOPE);
    context.set(SCOPE_ROW, row.to_string());
    context
}

fn start(focus: &[FocusHandle], chosen: usize, window: &Window) -> usize {
    focus
        .iter()
        .position(|handle| handle.is_focused(window))
        .unwrap_or(chosen)
}

fn next(from: usize, count: usize, forward: bool) -> usize {
    if from >= count {
        return if forward { 0 } else { count - 1 };
    }
    if forward {
        (from + 1) % count
    } else {
        (from + count - 1) % count
    }
}

pub fn step(forward: bool, window: &mut Window, cx: &mut App) -> bool {
    let Some(row) = window
        .context_stack()
        .iter()
        .rev()
        .find_map(|context| {
            context
                .contains(SCOPE)
                .then(|| context.get(SCOPE_ROW).cloned())
        })
        .flatten()
    else {
        return false;
    };
    let Some((focus, count, chosen, on_select)) = cx
        .try_global::<Windows>()
        .and_then(|windows| windows.0.get(&window.window_handle()))
        .and_then(|rows| rows.iter().find(|drawn| drawn.id == row))
        .map(|row| {
            (
                row.focus.clone(),
                row.count,
                row.chosen,
                row.on_select.clone(),
            )
        })
        .filter(|(_, count, ..)| *count > 0)
    else {
        return false;
    };
    let to = next(start(&focus, chosen, window), count, forward);
    if let Some(tab) = focus.get(to) {
        window.focus(tab, cx);
    }
    if to != chosen
        && let Some(on_select) = on_select
    {
        // After the key's handler: the choice's handler may update the view that handles it.
        window.defer(cx, move |window, cx| on_select(to, window, cx));
    }
    window.refresh();
    true
}

impl Segmented {
    pub fn new(
        id: impl Into<ElementId>,
        options: impl IntoIterator<Item = impl Into<SharedString>>,
        chosen: usize,
    ) -> Self {
        Self {
            id: id.into(),
            options: options
                .into_iter()
                .map(|words| {
                    let words: SharedString = words.into();
                    (words.clone(), words)
                })
                .collect(),
            chosen,
            small: false,
            on_select: None,
        }
    }

    pub fn keyed(
        id: impl Into<ElementId>,
        options: impl IntoIterator<Item = (impl Into<SharedString>, impl Into<SharedString>)>,
        chosen: usize,
    ) -> Self {
        Self {
            id: id.into(),
            options: options
                .into_iter()
                .map(|(key, words)| (key.into(), words.into()))
                .collect(),
            chosen,
            small: false,
            on_select: None,
        }
    }

    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    pub fn in_menu(self, window: &Window, cx: &mut App) {
        self.register(Vec::new(), window, cx);
    }

    fn register(&self, focus: Vec<FocusHandle>, window: &Window, cx: &mut App) {
        cx.default_global::<Windows>()
            .0
            .entry(window.window_handle())
            .or_default()
            .push(Row {
                id: self.id.to_string().into(),
                focus,
                count: self.options.len(),
                chosen: self.chosen,
                on_select: self.on_select.clone(),
            });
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

    pub fn on_select(mut self, handler: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(move |index, window, cx| {
            handler(&index, window, cx)
        }));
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
        .child(
            div()
                .ty(if chosen { strong } else { plain })
                .text_color(if chosen { c.text } else { c.muted })
                .whitespace_nowrap()
                .child(words.clone()),
        )
        .child(room)
        .when(chosen, |segment| {
            segment.child(
                div()
                    .absolute()
                    .bottom_0()
                    .left(px(2.0))
                    .right(px(2.0))
                    .h(UNDERLINE_WIDTH)
                    .bg(c.accent),
            )
        })
}

impl RenderOnce for Segmented {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // Each segment's own keyboard focus, kept under its key, so Left and Right can move it.
        let focus: Vec<FocusHandle> = self
            .options
            .iter()
            .enumerate()
            .map(|(at, (key, _))| {
                let id = ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), key.clone());
                window
                    .use_keyed_state(
                        ElementId::NamedChild(std::sync::Arc::new(id), "focus".into()),
                        cx,
                        |_, cx| cx.focus_handle(),
                    )
                    .read(cx)
                    .clone()
                    .tab_stop(at == self.chosen || (at == 0 && self.chosen >= self.options.len()))
            })
            .collect();
        self.register(focus.clone(), window, cx);
        let keys = {
            let (focus, on_select, chosen) = (focus.clone(), self.on_select.clone(), self.chosen);
            move |event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut App| {
                let keys = &event.keystroke;
                let ctrl = keys.modifiers.secondary(cx);
                let Some(step) = super::key_table::find(KEYS, &keys.key, keys.modifiers, ctrl)
                else {
                    return;
                };
                let to = next(
                    start(&focus, chosen, window),
                    focus.len(),
                    step == TabKey::Next,
                );
                cx.stop_propagation();
                window.focus(&focus[to], cx);
                if to != chosen
                    && let Some(on_select) = &on_select
                {
                    on_select(to, window, cx);
                }
                window.refresh();
            }
        };
        let segments = self
            .options
            .iter()
            .enumerate()
            .map(|(index, (key, words))| {
                let chosen = index == self.chosen;
                let id = ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), key.clone());
                let segment = segment(id.clone(), words, chosen, self.faces());
                let mut segment = super::focus::tab_stop(
                    segment,
                    &focus[index],
                    super::focus::Ring::Border,
                    window,
                    cx,
                );
                if let Some(on_select) = self.on_select.clone().filter(|_| !chosen) {
                    segment = segment.on_click(move |_, window, cx| on_select(index, window, cx));
                }
                let segment = target(segment, words.clone());
                target(segment, element_name(&id))
            });
        div()
            .id(self.id.clone())
            .flex()
            .flex_row()
            .flex_wrap()
            .on_key_down(keys)
            .children(segments)
    }
}
