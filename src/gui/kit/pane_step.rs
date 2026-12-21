use gpui::{
    AnyElement, AnyWindowHandle, App, FocusHandle, InteractiveElement, IntoElement, KeyContext,
    ParentElement, SharedString, Styled, WeakFocusHandle, Window, div,
};
use std::collections::HashMap;

const STOP: &str = "PaneStop";
const STOP_ID: &str = "pane-stop";

const WALK: usize = 4096;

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
                if drawn(window, cx, |drawn| {
                    drawn.own.iter().any(|(_, focus)| *focus == target)
                }) {
                    super::focus::restored(&target, window, cx);
                }
            }
        });
    }
}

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

#[derive(Default)]
struct Drawn {
    writing: Option<Origin>,
    panes: Vec<SharedString>,
    own: Vec<(SharedString, FocusHandle)>,
    not_first: Vec<FocusHandle>,
    left_at: HashMap<SharedString, WeakFocusHandle>,
}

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

pub fn column(name: impl Into<SharedString>, content: impl IntoElement) -> AnyElement {
    stop(name, div().size_full())
        .child(content)
        .into_any_element()
}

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

#[cfg(test)]
pub(crate) fn keyboard_pane(window: &Window) -> Option<String> {
    keyboard_pane_of(window).map(|name| name.to_string())
}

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

#[cfg(test)]
pub(crate) fn splitter_has_keyboard(window: &Window, cx: &mut App) -> bool {
    let focused = window.focused(cx);
    drawn(window, cx, |drawn| {
        focused.is_some_and(|focused| drawn.not_first.contains(&focused))
    })
}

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

struct Pane {
    name: SharedString,
    stops: Vec<FocusHandle>,
    first: Option<FocusHandle>,
    own: Option<FocusHandle>,
}

fn panes(window: &mut Window, cx: &mut App) -> Vec<Pane> {
    let (names, own, not_first) = drawn(window, cx, |drawn| {
        (
            drawn.panes.clone(),
            drawn.own.clone(),
            drawn.not_first.clone(),
        )
    });
    let stops = tab_map(window, cx);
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
