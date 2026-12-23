use gpui::{
    AnyElement, App, Bounds, ElementId, FocusHandle, GlobalElementId, InteractiveElement,
    IntoElement, KeyContext, ParentElement, Pixels, SharedString, Styled, WeakFocusHandle, Window,
    div,
};
use std::collections::HashMap;

const STOP_ID: &str = "pane-stop";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PaneStop(SharedString);

impl PaneStop {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self(id.into().to_string().into())
    }

    pub fn name(&self) -> &SharedString {
        &self.0
    }

    pub fn surface<E: InteractiveElement + ParentElement + Styled>(&self, surface: E) -> E {
        self.surface_in(surface, "")
    }

    pub(crate) fn column(&self) -> gpui::Div {
        self.surface(super::v_flex())
    }

    pub fn surface_in<E: InteractiveElement + ParentElement + Styled>(
        &self,
        surface: E,
        own: &str,
    ) -> E {
        let mut context = KeyContext::default();
        context.set(STOP_ID, self.0.clone());
        context.extend(&KeyContext::parse(own).unwrap_or_default());
        let scope = self.clone();
        let region = super::on_paint(move |at, window, cx| {
            drawn(window, cx, |drawn| {
                drawn.regions.push((scope.0.clone(), at))
            });
        });
        surface.key_context(context).relative().child(region)
    }
}

const WALK: usize = 4096;

#[derive(Clone)]
pub(crate) struct Origin {
    focus: WeakFocusHandle,
    field: Option<ElementId>,
    writing: bool,
}

impl Origin {
    pub(crate) fn here(window: &Window, cx: &App) -> Option<Self> {
        window.focused(cx).map(|focus| Self {
            field: super::field::name_of(&focus, window, cx),
            ..Self::at(&focus)
        })
    }

    fn at(focus: &FocusHandle) -> Self {
        Self {
            focus: focus.downgrade(),
            field: None,
            writing: false,
        }
    }

    fn trigger(window: &Window, cx: &mut App) -> Option<Self> {
        if !window.last_input_was_keyboard()
            && let Some(origin) = drawn(window, cx, |drawn| drawn.writing.take())
        {
            return Some(Self {
                writing: true,
                ..origin
            });
        }
        Self::here(window, cx)
    }

    pub(crate) fn resume(self, page: &FocusHandle, window: &mut Window, cx: &mut App) {
        let page = page.clone();
        let old = self.focus.upgrade();
        if !old.is_some_and(|focus| focus.is_rendered(window)) && page.is_focused(window) {
            let names = super::field::names(window, cx);
            names.wanted = names.wanted.take().or(self.field);
        }
        window.defer(cx, move |window, cx| {
            let names = super::field::names(window, cx);
            names.wanted = None;
            let anew = names.anew.take();
            let now = window.focused(cx);
            if now.is_some_and(|now| now != page && now.is_rendered(window)) {
                return;
            }
            match self.focus.upgrade() {
                Some(target) if target.is_rendered(window) => window.focus(&target, cx),
                _ => anew.into_iter().for_each(|take| take(window, cx)),
            }
        });
    }
}

/// A form that takes the keyboard for a while.
#[derive(Default)]
pub(crate) struct Detour<K> {
    open: Option<(K, Option<Origin>)>,
    control: Option<Origin>,
    /// The form closed in the last draw: where the keyboard goes, the first choice first.
    back: Vec<Origin>,
}

impl<K: PartialEq> Detour<K> {
    /// The control that the form stands in for. The keyboard comes back to it, but a DM who was
    /// writing before goes back to the words.
    pub(crate) fn stands_for(&mut self, control: &FocusHandle) {
        self.control = Some(Origin::at(control));
    }

    /// The control for a keyboard that went away with the form.
    pub(crate) fn back(&self, window: &Window) -> Option<FocusHandle> {
        let mut controls = self.back.iter().filter_map(|to| to.focus.upgrade());
        controls.find(|control| control.is_rendered(window))
    }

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
        self.back.clear();
        if open {
            self.open
                .get_or_insert_with(|| (owner, Origin::trigger(window, cx)));
        } else if let Some((_, origin)) = self.open.take() {
            let mut back = [self.control.take(), origin];
            back.sort_by_key(|to| !to.as_ref().is_some_and(|to| to.writing));
            self.back.extend(back.into_iter().flatten());
            for to in self.back.clone() {
                to.resume(page, window, cx);
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Drawn {
    writing: Option<Origin>,
    regions: Vec<(SharedString, Bounds<Pixels>)>,
    pressed: Option<SharedString>,
    left_at: HashMap<SharedString, WeakFocusHandle>,
}

pub(crate) fn begin_frame(window: &Window, cx: &mut App) {
    drawn(window, cx, |d| d.regions.clear());
    super::field::names(window, cx).anew = None;
}

pub(crate) fn before_press(event: &gpui::MouseDownEvent, window: &mut Window, cx: &mut App) {
    if !super::layer::open(window, cx) {
        drawn(window, cx, |d| {
            let area = |b: &Bounds<Pixels>| f32::from(b.size.width) * f32::from(b.size.height);
            d.pressed = d
                .regions
                .iter()
                .filter(|(_, b)| b.contains(&event.position))
                .min_by(|(_, a), (_, b)| area(a).total_cmp(&area(b)))
                .map(|(id, _)| id.clone());
        });
    }
    if !super::menu::any_open(window, cx) {
        let writing = super::field::typing(window)
            .then(|| Origin::here(window, cx))
            .flatten();
        drawn(window, cx, |drawn| drawn.writing = writing);
    }
}

fn drawn<R>(window: &Window, cx: &mut App, act: impl FnOnce(&mut Drawn) -> R) -> R {
    act(&mut super::layer::of(window, cx).panes)
}

pub fn stop<E: InteractiveElement>(name: impl Into<SharedString>, element: E) -> E {
    let mut context = KeyContext::default();
    context.set(STOP_ID, name.into());
    element.key_context(context)
}

pub fn column(name: impl Into<SharedString>, content: impl IntoElement) -> AnyElement {
    stop(name, div().size_full())
        .child(content)
        .into_any_element()
}

/// A control between two panes, which a step passes by.
pub(super) fn between<E: InteractiveElement>(control: E) -> E {
    stop("", control)
}

fn keyboard_pane_of(window: &Window) -> Option<SharedString> {
    window
        .context_stack()
        .iter()
        .rev()
        .find_map(|context| context.get(STOP_ID).cloned())
}

#[cfg(test)]
pub(crate) fn keyboard_pane(window: &Window) -> Option<String> {
    keyboard_pane_of(window).map(|name| name.to_string())
}

/// The panes in the order of Tab, each with its first stop.
fn panes(window: &mut Window, cx: &mut App) -> Vec<(SharedString, FocusHandle)> {
    let start = window.focused(cx);
    window.blur(cx);
    let (mut first, mut panes) = (None, Vec::new());
    for _ in 0..WALK {
        window.focus_next(cx);
        let Some(now) = window.focused(cx).filter(|now| first.as_ref() != Some(now)) else {
            break;
        };
        first.get_or_insert_with(|| now.clone());
        if let Some(name) = keyboard_pane_of(window).filter(|name| !name.is_empty())
            && !panes.iter().any(|(pane, _)| *pane == name)
        {
            panes.push((name, now));
        }
    }
    match start {
        Some(start) => window.focus(&start, cx),
        None => window.blur(cx),
    }
    panes
}

/// Moves the keyboard to the next pane, to the control that last had it there.
pub fn step(forward: bool, page: &FocusHandle, window: &mut Window, cx: &mut App) {
    if super::layer::raised_drawn(window, cx) {
        return;
    }
    let here = keyboard_pane_of(window).or_else(|| {
        page.is_focused(window)
            .then(|| drawn(window, cx, |d| d.pressed.clone()))
            .flatten()
    });
    let left = here.clone().zip(window.focused(cx));
    let panes = panes(window, cx);
    let count = panes.len();
    let at = panes
        .iter()
        .position(|(name, _)| Some(name) == here.as_ref());
    let next = match at {
        Some(at) if forward => at + 1,
        Some(at) => at + count - 1,
        None if forward => 0,
        None => count.saturating_sub(1),
    };
    let Some((name, first)) = panes.get(next % count.max(1)) else {
        return;
    };
    if at == Some(next % count) {
        return;
    }
    let back = drawn(window, cx, |drawn| {
        if let Some((here, left)) = left {
            drawn.left_at.insert(here, left.downgrade());
        }
        drawn.left_at.get(name).and_then(WeakFocusHandle::upgrade)
    });
    let back = back.filter(|back| back.is_rendered(window));
    window.focus(back.as_ref().unwrap_or(first), cx);
}
