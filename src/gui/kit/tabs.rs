use super::{button::element_name, target};
use crate::gui::theme::{Density, RADIUS_CONTROL, S, Type, TypeExt, UNDERLINE_WIDTH, colors};
use gpui::{
    App, ElementId, FocusHandle, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};

type OnSelect = super::OnSelect<usize>;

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

#[derive(Clone)]
pub(super) struct Row {
    id: SharedString,
    focus: Vec<FocusHandle>,
    count: usize,
    chosen: usize,
    on_select: Option<OnSelect>,
}

pub fn begin_frame(window: &Window, cx: &mut App) {
    super::layer::of(window, cx).tabs.clear();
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

impl Row {
    fn step(&self, forward: bool, window: &mut Window, cx: &mut App) -> bool {
        use super::{ListCommand, ListEffect};
        let from = self
            .focus
            .iter()
            .position(|handle| handle.is_focused(window))
            .unwrap_or(self.chosen);
        let command = if forward {
            ListCommand::Down
        } else {
            ListCommand::Up
        };
        let Some(ListEffect::Select(to)) = command.navigate(Some(from).into(), self.count, 1, true)
        else {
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
    let Some(id) = scopes
        .iter()
        .rev()
        .find(|context| context.contains(SCOPE))
        .and_then(|context| context.get(SCOPE_ROW))
    else {
        return false;
    };
    super::layer::get(window, cx)
        .and_then(|state| state.tabs.iter().find(|row| &row.id == id))
        .cloned()
        .is_some_and(|row| row.step(forward, window, cx))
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

    properties! { small, }

    pub fn in_menu(self, window: &Window, cx: &mut App) {
        self.register(Vec::new(), window, cx);
    }

    fn register(&self, focus: Vec<FocusHandle>, window: &Window, cx: &mut App) -> Row {
        let row = Row {
            id: self.id.to_string().into(),
            focus,
            count: self.options.len(),
            chosen: self.chosen,
            on_select: self.on_select.clone(),
        };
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
        let id_for = |key: &SharedString| ElementId::from((self.id.clone(), key.clone()));
        let focus: Vec<_> = self
            .options
            .iter()
            .enumerate()
            .map(|(at, (key, _))| {
                let tab = at == self.chosen || (at == 0 && self.chosen >= self.options.len());
                super::focus::own_handle(&id_for(key), window, cx).tab_stop(tab)
            })
            .collect();
        let tabs = self.register(focus.clone(), window, cx);
        let keys = move |event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut App| {
            let key = &event.keystroke;
            if let Some(step) =
                super::key_table::find(KEYS, &key.key, key.modifiers, key.modifiers.secondary(cx))
            {
                tabs.step(step == TabKey::Next, window, cx);
                cx.stop_propagation();
            }
        };
        let segments = self
            .options
            .iter()
            .enumerate()
            .map(|(index, (key, words))| {
                let chosen = index == self.chosen;
                let id = id_for(key);
                let segment = segment(id.clone(), words, chosen, self.faces());
                let mut segment = super::focus::tab_stop(
                    segment,
                    &focus[index],
                    super::focus::Ring::Border,
                    window,
                    cx,
                );
                if let Some(on_select) = self.on_select.clone().filter(|_| !chosen) {
                    segment = segment.on_click(move |_, window, cx| on_select(&index, window, cx));
                }
                let segment = target(segment, words.clone());
                target(segment, element_name(&id))
            });
        super::flex_row()
            .id(self.id.clone())
            .flex_wrap()
            .on_key_down(keys)
            .children(segments)
    }
}
