//! A segmented choice (`design::segmented`): words with an accent underline under the chosen one,
//! no pill. Each segment is as wide as its words in their widest state (`Strong`), and its words
//! start `S` from its left edge, so nothing moves when the choice changes. Use it for a page's
//! tabs (Settings, Campaign) and for a small exclusive choice (Touchpad speed); `small` for sub-tabs
//! in a narrow pane. The chosen segment shows no hover fill. With the keyboard on a segment, Left
//! and Right choose the one before or after it (wrapping at the ends), and the keyboard goes with
//! the choice ([`KEYS`], which the Keys panel lists). A field inside the chosen page keeps its own
//! Left and Right: the keys belong to the row of segments.
//!
//! **Ctrl+Tab and Ctrl+Shift+Tab** (the app's keys, [`step`]) choose the next or the previous tab
//! of the row with the keyboard, or of the row that heads the control with the keyboard (an editor,
//! a list in the tab's page): the nearest row before it in Tab order, in its pane or a pane around
//! it. A small exclusive choice ([`Segmented::choice`]) heads nothing. Each window's rows are the
//! ones its last frame drew ([`begin_frame`]).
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
        chords: &[super::Chord::Plain("right")],
        words: "The next tab",
    },
    super::KeyRow {
        action: TabKey::Previous,
        chords: &[super::Chord::Plain("left")],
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
    /// A small exclusive choice, not tabs: it heads no page, so Ctrl+Tab from below it passes it.
    choice: bool,
    on_select: Option<OnSelect>,
}

/// One row of tabs a window's frame drew: its segments' focus, its chosen one, and its choice.
struct Row {
    focus: Vec<FocusHandle>,
    chosen: usize,
    on_select: Option<OnSelect>,
}

/// Each window's rows of tabs, by its handle, in the order drawn.
#[derive(Default)]
struct Windows(std::collections::HashMap<gpui::AnyWindowHandle, Vec<Row>>);

impl gpui::Global for Windows {}

/// The window starts a frame (the root calls it): the last frame's rows go.
pub fn begin_frame(window: &Window, cx: &mut App) {
    if let Some(windows) = cx.try_global::<Windows>()
        && windows.0.contains_key(&window.window_handle())
    {
        cx.global_mut::<Windows>().0.remove(&window.window_handle());
    }
}

/// The window closed (`kit::window_closed`): its rows go.
pub(super) fn forget(id: gpui::WindowId, cx: &mut App) {
    if cx.has_global::<Windows>() {
        cx.global_mut::<Windows>()
            .0
            .retain(|handle, _| handle.window_id() != id);
    }
}

/// Whether the app keeps rows for the window `id`: for tests.
#[cfg(test)]
pub(super) fn keeps(id: gpui::WindowId, cx: &App) -> bool {
    cx.try_global::<Windows>()
        .is_some_and(|map| map.0.keys().any(|handle| handle.window_id() == id))
}

/// Ctrl+Tab (`forward`) or Ctrl+Shift+Tab: the next or the previous tab of the row with the
/// keyboard, or of the row that heads the control with it; the keyboard goes to the chosen tab.
/// False when no row has it or heads it (a DM screen tile's own tabs take the key then).
pub fn step(forward: bool, window: &mut Window, cx: &mut App) -> bool {
    let Some(focused) = window.focused(cx) else {
        return false;
    };
    let rows: Vec<(Vec<FocusHandle>, usize, Option<OnSelect>)> = cx
        .try_global::<Windows>()
        .and_then(|windows| windows.0.get(&window.window_handle()))
        .map(|rows| {
            rows.iter()
                .map(|row| (row.focus.clone(), row.chosen, row.on_select.clone()))
                .collect()
        })
        .unwrap_or_default();
    let on_row = |stop: &FocusHandle| rows.iter().position(|(focus, ..)| focus.contains(stop));
    let at = on_row(&focused).or_else(|| {
        // The nearest row before the keyboard in Tab order, in its pane or a pane around it.
        let around = super::pane_step::panes_on_path(window);
        let stops = super::pane_step::tab_map(window, cx);
        let here = stops.iter().position(|(stop, _)| *stop == focused)?;
        stops[..here].iter().rev().find_map(|(stop, pane)| {
            let mine = pane.as_ref().is_none_or(|pane| around.contains(pane));
            on_row(stop).filter(|_| mine)
        })
    });
    let Some((focus, chosen, on_select)) = at.map(|at| rows[at].clone()) else {
        return false;
    };
    let count = focus.len();
    let to = if forward {
        (chosen + 1) % count
    } else {
        (chosen + count - 1) % count
    };
    window.focus(&focus[to], cx);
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
            choice: false,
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
            choice: false,
            on_select: None,
        }
    }

    /// A small exclusive choice (Touchpad speed), not a row of tabs over a page: Ctrl+Tab from a
    /// control below it does not change it.
    pub fn choice(mut self) -> Self {
        self.choice = true;
        self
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
        if !self.choice {
            cx.default_global::<Windows>()
                .0
                .entry(window.window_handle())
                .or_default()
                .push(Row {
                    focus: focus.clone(),
                    chosen: self.chosen,
                    on_select: self.on_select.clone(),
                });
        }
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
