//! A segmented choice (`design::segmented`): words with an accent underline under the chosen one,
//! no pill. Each segment is as wide as its words in their widest state (`Strong`), and its words
//! start `S` from its left edge, so nothing moves when the choice changes. Use it for a page's
//! tabs (Settings, Campaign) and for a small exclusive choice (Touchpad speed); `small` for sub-tabs
//! in a narrow pane. The chosen segment shows no hover fill. With the keyboard on a segment, Left
//! and Right, or Ctrl+Tab and Ctrl+Shift+Tab, choose the one before or after it (wrapping at the
//! ends), and the keyboard goes with the choice ([`KEYS`], which the Keys panel lists). A field
//! inside the chosen page keeps its own Left and Right: the keys belong to the row of segments.
use super::{button::element_name, target};
use crate::gui::theme::{
    Density, FOCUS_WIDTH, RADIUS_CONTROL, S, Type, TypeExt, UNDERLINE_WIDTH, colors,
};
use gpui::{
    App, ElementId, FocusHandle, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};
use std::rc::Rc;

type OnSelect = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// A key of a row of segments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabKey {
    Next,
    Previous,
}

/// The keys of a row of segments, while one of them has the keyboard.
pub const KEYS: &[super::KeyRow<TabKey>] = &[
    super::KeyRow {
        action: TabKey::Next,
        chords: &[super::Chord::Plain("right"), super::Chord::Ctrl("tab")],
        words: "The next tab",
    },
    super::KeyRow {
        action: TabKey::Previous,
        chords: &[super::Chord::Plain("left"), super::Chord::CtrlShift("tab")],
        words: "The tab before",
    },
];

/// `Segmented::new("settings-tabs", ["Account and campaigns", …], chosen)
///     .on_select(cx.listener(|root, index: &usize, _, cx| …))`. A segment's id is its key: its
/// words in a fixed list of the app's own words (`new`), or the caller's own stable key for a
/// list the DM names (`keyed`: a grid's id), so two segments of the same words never share an id.
#[derive(IntoElement)]
pub struct Segmented {
    id: ElementId,
    /// Each segment's key and words.
    options: Vec<(SharedString, SharedString)>,
    chosen: usize,
    small: bool,
    on_select: Option<OnSelect>,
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

    /// Segments the DM names (and may name alike), each with a stable key of the caller's.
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

    /// `Small` words, for sub-tabs in a narrow pane (a sheet's pages beside the run), so they
    /// keep one line where `Body` words would wrap.
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    /// Called with the index of a segment the DM chose that was not already chosen. Its
    /// signature fits `cx.listener(|root, index: &usize, window, cx| …)`.
    pub fn on_select(mut self, handler: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(move |index, window, cx| {
            handler(&index, window, cx)
        }));
        self
    }
}

impl RenderOnce for Segmented {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors();
        // Each segment's own keyboard focus, kept under its key, so Left and Right can move it.
        let focus: Vec<FocusHandle> = self
            .options
            .iter()
            .map(|(key, _)| {
                let id = ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), key.clone());
                window
                    .use_keyed_state(
                        ElementId::NamedChild(std::sync::Arc::new(id), "focus".into()),
                        cx,
                        |_, cx| cx.focus_handle().tab_stop(true),
                    )
                    .read(cx)
                    .clone()
            })
            .collect();
        let keys = {
            let (focus, on_select, chosen) = (focus.clone(), self.on_select.clone(), self.chosen);
            move |event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut App| {
                let keys = &event.keystroke;
                let ctrl = keys.modifiers.secondary(cx);
                let Some(step) = super::key_table::find(KEYS, &keys.key, keys.modifiers, ctrl)
                else {
                    return;
                };
                let count = focus.len();
                let Some(at) = focus.iter().position(|handle| handle.is_focused(window)) else {
                    return;
                };
                let to = match step {
                    TabKey::Next => (at + 1) % count,
                    TabKey::Previous => (at + count - 1) % count,
                };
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
                // The widest state's words keep the room (`Strong`), drawn invisibly under the shown
                // words, so a segment is as wide chosen or not.
                let (plain, strong) = if self.small {
                    (Type::Small, Type::Small)
                } else {
                    (Type::Body, Type::Strong)
                };
                let room = div()
                    .ty(strong)
                    .text_color(gpui::transparent_black())
                    .h(px(0.0))
                    .overflow_hidden()
                    .child(words.clone());
                let segment = div()
                    .id(id.clone())
                    .relative()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .h(Density::Read.control())
                    .px(S)
                    .rounded(RADIUS_CONTROL)
                    // The chosen segment is no target, so it shows no hover fill: under the pointer
                    // that chose it, it keeps the underline alone.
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
                    });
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
