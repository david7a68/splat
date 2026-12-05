//! F6 and Shift+F6: the keyboard to the next or the previous pane, on every page.
//!
//! **The panes are the ones the frame drew.** Every `kit::Pane` is a pane, and so is every
//! focus surface of an [`UndoScope`](super::UndoScope) (a column, a side panel, a tile, a form,
//! the run strip): a surface is a pane by its scope's name, a pane with no scope by its own id
//! ([`stop`]). Their order is the order of the tree: siblings in the order they are drawn
//! (columns left to right, the DM screen's tiles in reading order, a side panel after the page),
//! and the panes inside a pane before that pane's own controls (the DM screen's tiles, then its
//! band).
//!
//! **Where the keyboard goes in a pane**, in this order: the control it had when F6 left it (a
//! pane keeps its place); the pane itself when it takes the keyboard ([`takes_keyboard`]: a DM
//! screen tile's box); else its first control that Tab reaches. A pane where none of these is
//! drawn is passed over.
//!
//! The panes are kept per window, by its handle. The step runs on the key press, over the panes
//! of the last frame (a page's few) and the window's Tab stops; each frame only lists the panes
//! it paints.
use gpui::{
    AnyWindowHandle, App, Bounds, FocusHandle, InteractiveElement, IntoElement, KeyContext,
    ParentElement, Pixels, SharedString, Styled, Window,
};
use std::collections::HashMap;

/// The key context of a pane with no Undo scope, with its name under [`STOP_ID`].
const STOP: &str = "PaneStop";
const STOP_ID: &str = "pane-stop";

/// The most Tab stops a step walks to find a pane's first control.
const WALK: usize = 4096;

/// A pane: its name, where it was painted.
type Pane = (SharedString, Bounds<Pixels>);

/// What one window painted in its last frame, and where F6 left each pane.
#[derive(Default)]
struct Drawn {
    /// Each pane, in paint order (a pane before the panes inside it).
    panes: Vec<Pane>,
    /// The panes that take the keyboard themselves (`takes_keyboard`).
    own: Vec<(SharedString, FocusHandle)>,
    /// The control each pane had when F6 left it, until the session ends.
    left_at: HashMap<SharedString, FocusHandle>,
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
        drawn.panes.clear();
        drawn.own.clear();
    });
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

/// A pane tells the window where it was painted (a child of the pane).
pub(super) fn region(name: SharedString) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        move |at, _, window, cx| {
            let pane = (name.clone(), at);
            drawn(window, cx, |drawn| drawn.panes.push(pane));
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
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

/// The panes in the order F6 takes them: the panes inside a pane, then the pane itself.
/// `drawn` is in paint order, where a pane comes before the panes inside it.
fn order(drawn: &[Pane]) -> Vec<Pane> {
    let mut panes = Vec::new();
    let mut at = 0;
    while at < drawn.len() {
        let outer = &drawn[at];
        let mut end = at + 1;
        while end < drawn.len() && contains(&outer.1, &drawn[end].1) {
            end += 1;
        }
        panes.extend(order(&drawn[at + 1..end]));
        if !panes.iter().any(|(name, _)| *name == outer.0) {
            panes.push(outer.clone());
        }
        at = end;
    }
    panes
}

/// Whether `inner` lies inside `outer` (an edge on the edge counts).
fn contains(outer: &Bounds<Pixels>, inner: &Bounds<Pixels>) -> bool {
    let (o, i) = (outer, inner);
    o.origin.x <= i.origin.x
        && o.origin.y <= i.origin.y
        && i.origin.x + i.size.width <= o.origin.x + o.size.width
        && i.origin.y + i.size.height <= o.origin.y + o.size.height
}

/// Move the keyboard one pane on (`forward`) or back, wrapping; from no pane, to the first or the
/// last. `page` is the page area's handle: with it focused, the pane of the last press on the
/// page is where the keyboard is.
pub fn step(forward: bool, page: &FocusHandle, window: &mut Window, cx: &mut App) {
    // In a menu, a dialog or another raised layer, the keyboard stays there.
    if super::undo_key::layer_open(window, cx) {
        return;
    }
    let panes = order(&drawn(window, cx, |drawn| drawn.panes.clone()));
    if panes.is_empty() {
        return;
    }
    let here = keyboard_pane_of(window).or_else(|| {
        page.is_focused(window)
            .then(|| super::undo_key::pressed(window, cx).map(|scope| scope.name().clone()))
            .flatten()
    });
    let at = here
        .as_ref()
        .and_then(|here| panes.iter().position(|(name, _)| name == here));
    if let Some((here, focus)) = here.zip(window.focused(cx)) {
        drawn(window, cx, |drawn| drawn.left_at.insert(here, focus));
    }
    let count = panes.len();
    for n in 1..=count {
        let next = match at {
            Some(at) if forward => (at + n) % count,
            Some(at) => (at + count - n % count) % count,
            None if forward => n - 1,
            None => count - n,
        };
        if Some(next) == at {
            return;
        }
        if enter(&panes[next].0, window, cx) {
            return;
        }
    }
}

/// Give pane `name` the keyboard; false when it has nothing to take it.
fn enter(name: &SharedString, window: &mut Window, cx: &mut App) -> bool {
    let start = window.focused(cx);
    let (back, own) = drawn(window, cx, |drawn| {
        let own = drawn
            .own
            .iter()
            .find(|(of, _)| of == name)
            .map(|(_, focus)| focus.clone());
        (drawn.left_at.get(name).cloned(), own)
    });
    for focus in back.iter().chain(&own) {
        window.focus(focus, cx);
        if keyboard_pane_of(window).as_ref() == Some(name) {
            return true;
        }
    }
    // Its first control that Tab reaches, walking the Tab stops on from here (they wrap).
    let mut first = None;
    for _ in 0..WALK {
        window.focus_next(cx);
        let now = window.focused(cx);
        if now.is_none() || now == first {
            break;
        }
        if first.is_none() {
            first = now;
        }
        if keyboard_pane_of(window).as_ref() == Some(name) {
            return true;
        }
    }
    match start {
        Some(start) => window.focus(&start, cx),
        None => window.blur(cx),
    }
    false
}
