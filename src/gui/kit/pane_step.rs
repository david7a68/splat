//! F6 and Shift+F6: the keyboard to the next or the previous pane, on every page.
//!
//! **The panes are the ones the frame drew.** Every `kit::Pane`, every column of a split part
//! (`kit::ListDetail` and `kit::EdgeColumn` mark theirs through [`column`]), and every focus
//! surface of an [`UndoScope`](super::UndoScope) (a side panel, a tile, a form, the run strip):
//! a surface is a pane by its scope's name, the others by their own ([`stop`]). The keyboard is in
//! the innermost pane on its key-context path.
//!
//! **One walk of the Tab stops per press** ([`tab_map`]) says, for each pane drawn, which Tab
//! stops are its own (the innermost pane of each) and its first one. A splitter is never a first
//! stop ([`not_first`]). The panes go in the order of their first stops, which is the order Tab
//! takes (a page's own rows before its side panel, the DM screen's tiles before its band); a
//! pane with no stop but its own focus ([`takes_keyboard`]: a DM screen tile's box) keeps its place
//! among the panes as drawn.
//!
//! **Where the keyboard goes in a pane**, in this order: the control it had when F6 left it, while
//! that control is still one of the pane's Tab stops (including a blocked button); the pane's own
//! focus; its first stop. A pane with none of these is passed over.
//!
//! **Over a raised layer** (a menu, a popover, a picker's results, a dialog, the close prompt) F6
//! does nothing: every raised layer is drawn from `kit::menu::raised`, which marks the window
//! (`kit::layer::raised_drawn`), and the step asks only that.
//!
//! The panes are kept per window, by its handle; the control each pane had is a weak handle, kept
//! only for the panes the last step saw drawn, and the window's entry goes with the window
//! ([`forget`]). Each frame lists the panes it paints; the walk runs only on the key press, over
//! the window's Tab stops.
use gpui::{
    AnyElement, AnyWindowHandle, App, FocusHandle, InteractiveElement, IntoElement, KeyContext,
    ParentElement, SharedString, Styled, WeakFocusHandle, Window, div,
};
use std::collections::HashMap;

/// The key context of a pane with no Undo scope, with its name under [`STOP_ID`].
const STOP: &str = "PaneStop";
const STOP_ID: &str = "pane-stop";

/// The most Tab stops a walk takes.
const WALK: usize = 4096;

/// An interruption belongs to the view that opened it. Keep its control weakly.
/// A field or an editor can still exist while its page no longer draws it.
#[derive(Clone)]
pub(crate) struct Origin(WeakFocusHandle);

impl Origin {
    pub(crate) fn here(window: &Window, cx: &App) -> Option<Self> {
        window.focused(cx).map(|focus| Self(focus.downgrade()))
    }

    fn trigger(window: &Window, cx: &mut App) -> Option<Self> {
        if !window.last_input_was_keyboard()
            && let Some(origin) = drawn(window, cx, |drawn| drawn.writing.take())
        {
            return Some(origin);
        }
        Self::here(window, cx)
    }

    /// Wait for the new focus tree. Do not take the keyboard from a surviving control,
    /// or from a new editor that opened in place of the form.
    pub(crate) fn resume(self, page: &FocusHandle, window: &mut Window, cx: &mut App) {
        let page = page.clone();
        window.defer(cx, move |window, cx| {
            if let Some(target) = self.0.upgrade()
                && target.is_rendered(window)
                && window
                    .focused(cx)
                    .is_none_or(|now| now == page || !now.is_rendered(window))
            {
                window.focus(&target, cx);
                // A grid restores its own scroll when the panel closes. Its tile
                // frame takes the keyboard back without a second reveal. Controls
                // inside the tile still come into view as usual.
                if drawn(window, cx, |drawn| {
                    drawn.own.iter().any(|(_, focus)| *focus == target)
                }) {
                    super::focus::restored(&target, window, cx);
                }
            }
        });
    }
}

/// Watch one temporary form or panel as part of drawing its host. A change of owner
/// abandons the previous return, even when the new view displays the same form.
#[derive(Default)]
pub(crate) struct Detour<K> {
    open: Option<(K, Option<Origin>)>,
}

impl<K: Eq> Detour<K> {
    pub(crate) fn show(
        &mut self,
        owner: K,
        open: bool,
        page: &FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.open.as_ref().is_some_and(|(key, _)| *key != owner) {
            self.open = None;
        }
        if open {
            self.open
                .get_or_insert_with(|| (owner, Origin::trigger(window, cx)));
        } else if let Some((_, Some(origin))) = self.open.take() {
            origin.resume(page, window, cx);
        }
    }
}

/// What one window painted in its last frame, and where F6 left each pane.
#[derive(Default)]
struct Drawn {
    /// A pointer may move focus to the trigger before its click opens a field.
    writing: Option<Origin>,
    /// Each pane's name, in paint order (a pane before the panes inside it), once.
    panes: Vec<SharedString>,
    /// The panes that take the keyboard themselves (`takes_keyboard`).
    own: Vec<(SharedString, FocusHandle)>,
    /// The Tab stops that are never a pane's first (the splitters).
    not_first: Vec<FocusHandle>,
    /// The control each pane had when F6 left it.
    left_at: HashMap<SharedString, WeakFocusHandle>,
}

/// Keep the field or note that held the keyboard before this press. A menu
/// item completes the press on its trigger and keeps the same return control.
pub(crate) fn before_press(window: &Window, cx: &mut App) {
    if !super::menu::any_open(window, cx) {
        let writing = super::field::typing(window)
            .then(|| Origin::here(window, cx))
            .flatten();
        drawn(window, cx, |drawn| drawn.writing = writing);
    }
}

#[derive(Default)]
struct Windows(HashMap<AnyWindowHandle, Drawn>);

impl gpui::Global for Windows {}

fn drawn<R>(window: &Window, cx: &mut App, act: impl FnOnce(&mut Drawn) -> R) -> R {
    let handle = window.window_handle();
    act(cx.default_global::<Windows>().0.entry(handle).or_default())
}

/// The window starts a frame (`undo_key::begin_frame`): the last frame's panes go.
pub(super) fn begin_frame(window: &Window, cx: &mut App) {
    drawn(window, cx, |drawn| {
        if window.last_input_was_keyboard() {
            drawn.writing = None;
        }
        drawn.panes.clear();
        drawn.own.clear();
        drawn.not_first.clear();
    });
}

/// The window closed (`kit::window_closed`): its entry goes.
pub(super) fn forget(id: gpui::WindowId, cx: &mut App) {
    if cx.has_global::<Windows>() {
        cx.global_mut::<Windows>()
            .0
            .retain(|handle, _| handle.window_id() != id);
    }
}

/// Whether the app keeps an entry for the window `id`: for tests.
#[cfg(test)]
pub(super) fn keeps(id: gpui::WindowId, cx: &App) -> bool {
    cx.try_global::<Windows>()
        .is_some_and(|map| map.0.keys().any(|handle| handle.window_id() == id))
}

/// Make `element` the pane `name`, for a pane with no Undo scope (`kit::Pane`). It sets the
/// element's key context and makes it `relative`.
pub fn stop<E: InteractiveElement + ParentElement + Styled>(
    name: impl Into<SharedString>,
    element: E,
) -> E {
    let name = name.into();
    let mut context = KeyContext::default();
    context.add(STOP);
    context.set(STOP_ID, name.clone());
    element.key_context(context).relative().child(region(name))
}

/// A column of a split part (`kit::ListDetail`, `kit::EdgeColumn`), holding `content`: a pane named
/// `name`. Every part that splits a page into columns marks each column's content with this.
pub fn column(name: impl Into<SharedString>, content: impl IntoElement) -> AnyElement {
    stop(name, div().size_full())
        .child(content)
        .into_any_element()
}

/// A pane tells the window it was painted (a child of the pane).
pub(super) fn region(name: SharedString) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        move |_, _, window, cx| {
            let name = name.clone();
            drawn(window, cx, |drawn| {
                if !drawn.panes.contains(&name) {
                    drawn.panes.push(name);
                }
            });
        },
    )
    .absolute()
    .size_0()
}

/// The pane `name` takes the keyboard itself (a DM screen tile's box): F6 gives it `focus` when
/// it has no control to go back to. A child of the pane; the pane tracks `focus`.
pub fn takes_keyboard(name: &SharedString, focus: &FocusHandle) -> impl IntoElement {
    let (name, focus) = (name.clone(), focus.clone());
    gpui::canvas(
        |_, _, _| {},
        move |_, _, window, cx| {
            let own = (name.clone(), focus.clone());
            drawn(window, cx, |drawn| drawn.own.push(own));
        },
    )
    .absolute()
    .size_0()
}

/// The Tab stop `focus` is never a pane's first (a splitter: it stands on a pane's edge).
pub(super) fn not_first(focus: &FocusHandle) -> impl IntoElement {
    let focus = focus.clone();
    gpui::canvas(
        |_, _, _| {},
        move |_, _, window, cx| {
            let focus = focus.clone();
            drawn(window, cx, |drawn| drawn.not_first.push(focus));
        },
    )
    .absolute()
    .size_0()
}

/// The pane the keyboard is in: the innermost pane on its path.
fn keyboard_pane_of(window: &Window) -> Option<SharedString> {
    window.context_stack().iter().rev().find_map(|context| {
        super::undo_key::scope_named(context).or_else(|| {
            context
                .contains(STOP)
                .then(|| context.get(STOP_ID).cloned())
                .flatten()
        })
    })
}

/// The pane the keyboard is in, by its name: for tests.
#[cfg(test)]
pub(crate) fn keyboard_pane(window: &Window) -> Option<String> {
    keyboard_pane_of(window).map(|name| name.to_string())
}

/// The panes F6 keeps a control for, each with whether the last frame drew it: for tests.
#[cfg(test)]
pub(crate) fn kept(window: &Window, cx: &mut App) -> Vec<(String, bool)> {
    drawn(window, cx, |drawn| {
        drawn
            .left_at
            .keys()
            .map(|name| (name.to_string(), drawn.panes.contains(name)))
            .collect()
    })
}

/// Whether a splitter has the keyboard: for tests.
#[cfg(test)]
pub(crate) fn splitter_has_keyboard(window: &Window, cx: &mut App) -> bool {
    let focused = window.focused(cx);
    drawn(window, cx, |drawn| {
        focused.is_some_and(|focused| drawn.not_first.contains(&focused))
    })
}

/// Every Tab stop of the window in Tab order, each with its pane. The walk moves the keyboard and
/// puts it back where it was.
fn tab_map(window: &mut Window, cx: &mut App) -> Vec<(FocusHandle, Option<SharedString>)> {
    let start = window.focused(cx);
    window.blur(cx);
    let mut stops: Vec<(FocusHandle, Option<SharedString>)> = Vec::new();
    for _ in 0..WALK {
        window.focus_next(cx);
        let Some(now) = window.focused(cx) else {
            break;
        };
        if stops.first().is_some_and(|(first, _)| *first == now) {
            break;
        }
        stops.push((now, keyboard_pane_of(window)));
    }
    match start {
        Some(start) => window.focus(&start, cx),
        None => window.blur(cx),
    }
    stops
}

/// One pane as the step sees it: its name, its Tab stops, its first stop, and its own focus.
struct Pane {
    name: SharedString,
    stops: Vec<FocusHandle>,
    first: Option<FocusHandle>,
    own: Option<FocusHandle>,
}

/// The panes drawn in the last frame that can take the keyboard, in the order F6 takes them.
fn panes(window: &mut Window, cx: &mut App) -> Vec<Pane> {
    let (names, own, not_first) = drawn(window, cx, |drawn| {
        (
            drawn.panes.clone(),
            drawn.own.clone(),
            drawn.not_first.clone(),
        )
    });
    let stops = tab_map(window, cx);
    // Each pane with its place: its first stop's place in Tab order; else (a pane that takes the
    // keyboard itself) the place of the next pane drawn after it, so it keeps its place as drawn.
    let mut keyed: Vec<(usize, usize, Pane)> = Vec::new();
    for (drawn_at, name) in names.iter().enumerate() {
        let own_stops: Vec<(usize, FocusHandle)> = stops
            .iter()
            .enumerate()
            .filter(|(_, (_, pane))| pane.as_ref() == Some(name))
            .map(|(at, (focus, _))| (at, focus.clone()))
            .collect();
        let first = own_stops
            .iter()
            .find(|(_, focus)| !not_first.contains(focus))
            .cloned();
        let own = own
            .iter()
            .find(|(of, _)| of == name)
            .map(|(_, focus)| focus.clone());
        if first.is_none() && own.is_none() {
            continue;
        }
        keyed.push((
            first.as_ref().map_or(usize::MAX, |(at, _)| *at),
            drawn_at,
            Pane {
                name: name.clone(),
                stops: own_stops.into_iter().map(|(_, focus)| focus).collect(),
                first: first.map(|(_, focus)| focus),
                own,
            },
        ));
    }
    let mut next = usize::MAX;
    for (place, _, _) in keyed.iter_mut().rev() {
        if *place == usize::MAX {
            *place = next;
        } else {
            next = *place;
        }
    }
    keyed.sort_by_key(|(place, drawn_at, _)| (*place, *drawn_at));
    keyed.into_iter().map(|(_, _, pane)| pane).collect()
}

/// Move the keyboard one pane on (`forward`) or back, wrapping; from no pane, to the first or the
/// last. `page` is the page area's handle: with it focused, the pane of the last press on the
/// page is where the keyboard is.
pub fn step(forward: bool, page: &FocusHandle, window: &mut Window, cx: &mut App) {
    if super::layer::raised_drawn(window, cx) {
        return;
    }
    let here = keyboard_pane_of(window).or_else(|| {
        page.is_focused(window)
            .then(|| super::undo_key::pressed(window, cx).map(|scope| scope.name().clone()))
            .flatten()
    });
    let left = window.focused(cx);
    let panes = panes(window, cx);
    // Keep where the keyboard is now, and only the panes drawn.
    drawn(window, cx, |drawn| {
        drawn
            .left_at
            .retain(|name, _| panes.iter().any(|pane| pane.name == *name));
        if let Some((here, left)) = here.clone().zip(left) {
            drawn.left_at.insert(here, left.downgrade());
        }
    });
    if panes.is_empty() {
        return;
    }
    let count = panes.len();
    let at = here
        .as_ref()
        .and_then(|here| panes.iter().position(|pane| pane.name == *here));
    let next = match at {
        Some(at) if forward => (at + 1) % count,
        Some(at) => (at + count - 1) % count,
        None if forward => 0,
        None => count - 1,
    };
    if Some(next) == at {
        return;
    }
    let pane = &panes[next];
    let back = drawn(window, cx, |drawn| {
        drawn
            .left_at
            .get(&pane.name)
            .and_then(WeakFocusHandle::upgrade)
    })
    .filter(|back| pane.stops.contains(back) || pane.own.as_ref() == Some(back));
    if let Some(focus) = back
        .or_else(|| pane.own.clone())
        .or_else(|| pane.first.clone())
    {
        window.focus(&focus, cx);
    }
}
