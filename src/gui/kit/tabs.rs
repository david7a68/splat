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
//! of a row of tabs from anywhere in its scope ([`scope`]): the element that holds the row and the
//! page under it. The innermost scope on the keyboard's path is the one stepped; outside every
//! scope the keys do nothing here. A small exclusive choice (Touchpad speed) has no scope, so it
//! heads nothing. A step starts where Left and Right start ([`start`]). Each window's rows are
//! the ones its last frame drew ([`begin_frame`]).
use super::{button::element_name, target};
use crate::gui::theme::{Density, RADIUS_CONTROL, S, Type, TypeExt, UNDERLINE_WIDTH, colors};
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
    single_stop: bool,
    on_select: Option<OnSelect>,
}

/// One row of segments a window's frame drew: its id (what a [`scope`] names), its segments'
/// focus, its chosen one, and its choice.
struct Row {
    id: SharedString,
    focus: Vec<FocusHandle>,
    count: usize,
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

/// The key context of a scope, and its key that names the row it holds.
const SCOPE: &str = "TabScope";
const SCOPE_ROW: &str = "tabs";

/// `element` as the scope of the row of tabs `row` (the `Segmented`'s id): it holds the row and
/// the page under it, so Ctrl+Tab from any control in it steps that row. Give it the narrowest
/// element that holds both, so a pane beside the page (Lookup, the notes) is outside it.
pub fn scope<E: InteractiveElement>(element: E, row: impl Into<ElementId>) -> E {
    element.key_context(context(gpui::KeyContext::default(), row.into()))
}

/// `scope`, for an element with a key context of its own (`own`, such as `"Timeline"`): one
/// element has one key context, so both go in it.
pub fn scope_with<E: InteractiveElement>(element: E, own: &str, row: impl Into<ElementId>) -> E {
    let own = gpui::KeyContext::parse(own).unwrap_or_default();
    element.key_context(context(own, row.into()))
}

fn context(mut context: gpui::KeyContext, row: ElementId) -> gpui::KeyContext {
    context.add(SCOPE);
    context.set(SCOPE_ROW, row.to_string());
    context
}

/// Where a step of a row starts: the segment with the keyboard, else (the keyboard is in the
/// page under the row) the chosen one. Ctrl+Tab and Left and Right both start here.
fn start(focus: &[FocusHandle], chosen: usize, window: &Window) -> usize {
    focus
        .iter()
        .position(|handle| handle.is_focused(window))
        .unwrap_or(chosen)
}

/// The segment after (`forward`) or before `from`, of `count`, wrapping at the ends. From no
/// segment (a row with none chosen, as a sheet's while its page is in More), the first or the last.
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

/// Ctrl+Tab (`forward`) or Ctrl+Shift+Tab: the next or the previous tab of the row whose scope
/// is the innermost on the keyboard's path; the keyboard goes to the chosen tab. False when the
/// keyboard is in no scope (a DM screen tile's own tabs take the key then).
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
            single_stop: false,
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
            single_stop: false,
            on_select: None,
        }
    }

    /// `Small` words, for sub-tabs in a narrow pane (a sheet's pages beside the run), so they
    /// keep one line where `Body` words would wrap.
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    /// Tab enters on the selected option. The arrow keys reach the other options.
    pub fn single_stop(mut self) -> Self {
        self.single_stop = true;
        self
    }

    /// The options moved into a menu. Keep Ctrl+Tab in the scope without
    /// giving the keyboard to a hidden segment.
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

    /// Width before wrapping. Each segment reserves the chosen label's width.
    pub fn width(&self, window: &Window) -> gpui::Pixels {
        let (_, strong) = self.faces();
        self.options.iter().fold(px(0.), |width, (_, label)| {
            width + super::measure::width(window, strong, label) + S * 2.
        })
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
                    .tab_stop(
                        !self.single_stop
                            || at == self.chosen
                            || (at == 0 && self.chosen >= self.options.len()),
                    )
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
                // The widest state's words keep the room (`Strong`), drawn invisibly under the shown
                // words, so a segment is as wide chosen or not.
                let (plain, strong) = self.faces();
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
