use super::reveal::Align;
use crate::gui::theme::{FOCUS_WIDTH, RADIUS_CONTROL, colors};
use gpui::{
    App, Bounds, Div, ElementId, FocusHandle, Global, InteractiveElement, IntoElement,
    ParentElement, Pixels, Stateful, Styled, WeakFocusHandle, Window, WindowId, canvas,
};
use std::collections::HashMap;

pub(crate) fn initial(words: &str) -> Option<char> {
    words
        .chars()
        .find(|c| c.is_alphanumeric())
        .and_then(|c| c.to_lowercase().next())
}

pub(crate) fn type_ahead(
    key: &gpui::Keystroke,
    at: usize,
    count: usize,
    first: impl Fn(usize) -> Option<char>,
) -> Option<usize> {
    let mut chars = key.key_char.as_deref().unwrap_or(&key.key).chars();
    let typed = chars
        .next()
        .filter(|c| c.is_alphanumeric() && chars.next().is_none())?;
    let typed = typed.to_lowercase().next()?;
    Some(
        (1..=count)
            .map(|step| (at + step) % count)
            .find(|&index| first(index) == Some(typed))
            .unwrap_or(at),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ring {
    Border,
    OnAccent,
    Edge,
    None,
}

#[derive(Default)]
struct Focus(HashMap<WindowId, Seen>);

#[derive(Default)]
struct Seen {
    last: Option<WeakFocusHandle>,
    due: bool,
    again: bool,
    page_ask: Option<(Bounds<Pixels>, Align)>,
}

impl Global for Focus {}

pub(super) fn forget(id: WindowId, cx: &mut App) {
    if cx.has_global::<Focus>() {
        cx.global_mut::<Focus>().0.remove(&id);
    }
}

#[cfg(test)]
pub(super) fn keeps(id: WindowId, cx: &App) -> bool {
    cx.try_global::<Focus>()
        .is_some_and(|map| map.0.contains_key(&id))
}

pub fn note_focus(window: &Window, cx: &mut App) {
    let now = window.focused(cx);
    let id = window.window_handle().window_id();
    let seen = cx.default_global::<Focus>().0.entry(id).or_default();
    let moved = match (&seen.last, &now) {
        (Some(last), Some(now)) => last != now,
        (None, None) => false,
        _ => true,
    };
    let again = std::mem::take(&mut seen.again);
    seen.due = (moved || again) && now.is_some() && window.last_input_was_keyboard();
    seen.last = now.as_ref().map(FocusHandle::downgrade);
    seen.page_ask = None;
}

pub(super) fn restored(focus: &FocusHandle, window: &Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    cx.default_global::<Focus>().0.entry(id).or_default().last = Some(focus.downgrade());
}

pub(super) fn show_again(window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    cx.default_global::<Focus>().0.entry(id).or_default().again = true;
    window.refresh();
}

pub(super) fn note_page_ask(ask: (Bounds<Pixels>, Align), window: &Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    cx.default_global::<Focus>()
        .0
        .entry(id)
        .or_default()
        .page_ask = Some(ask);
}

pub(super) fn take_page_ask(
    target: Bounds<Pixels>,
    window: &Window,
    cx: &mut App,
) -> Option<Align> {
    let id = window.window_handle().window_id();
    let seen = cx.default_global::<Focus>().0.get_mut(&id)?;
    let (_, align) = seen.page_ask.filter(|(bounds, _)| *bounds == target)?;
    seen.page_ask = None;
    Some(align)
}

pub fn due(focus: &FocusHandle, window: &Window, cx: &App) -> bool {
    focus.is_focused(window)
        && cx
            .try_global::<Focus>()
            .and_then(|focus| focus.0.get(&window.window_handle().window_id()))
            .is_some_and(|seen| seen.due)
}

pub fn own_handle(id: &ElementId, window: &mut Window, cx: &mut App) -> FocusHandle {
    window
        .use_keyed_state(
            ElementId::NamedChild(std::sync::Arc::new(id.clone()), "focus".into()),
            cx,
            |_, cx| cx.focus_handle(),
        )
        .read(cx)
        .clone()
}

pub fn own_stop(id: &ElementId, window: &mut Window, cx: &mut App) -> FocusHandle {
    own_handle(id, window, cx).tab_stop(true)
}

pub fn tab_stop<E>(element: E, focus: &FocusHandle, ring: Ring, window: &Window, cx: &App) -> E
where
    E: InteractiveElement + Styled + ParentElement,
{
    let shown = focus.is_focused(window) && window.last_input_was_keyboard();
    let element = tab_stop_due(
        element,
        focus,
        if shown { ring } else { Ring::None },
        due(focus, window, cx),
    );
    // Tests: where the control with the keyboard is, each frame (`probe::focused`).
    #[cfg(test)]
    let element = if focus.is_focused(window) {
        element.child(probe_focused())
    } else {
        element
    };
    element
}

#[cfg(test)]
pub(crate) fn probe_focused() -> impl IntoElement {
    canvas(
        |bounds, window, _| super::probe::note_focused(bounds, window.content_mask().bounds),
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

pub fn stop(element: Stateful<Div>, id: ElementId, focus: Option<FocusHandle>, ring: Ring) -> Stop {
    Stop {
        element,
        id,
        focus,
        ring,
    }
}

#[derive(IntoElement)]
pub struct Stop {
    element: Stateful<Div>,
    id: ElementId,
    focus: Option<FocusHandle>,
    ring: Ring,
}

impl gpui::RenderOnce for Stop {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = match self.focus {
            Some(focus) => focus,
            None => own_stop(&self.id, window, cx),
        };
        tab_stop(self.element, &focus, self.ring, window, cx)
    }
}

pub(super) fn stroke(color: gpui::Hsla) -> Div {
    gpui::div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .rounded(RADIUS_CONTROL)
        .border(FOCUS_WIDTH)
        .border_color(color)
}

pub fn tab_stop_due<E>(element: E, focus: &FocusHandle, ring: Ring, due: bool) -> E
where
    E: InteractiveElement + Styled + ParentElement,
{
    let c = colors();
    let mut element = element.track_focus(focus);
    if due {
        #[cfg(test)]
        super::probe::note_reveal();
        element = element.child(ask_to_be_seen());
    }
    match ring {
        Ring::Border => element.child(stroke(c.focus)),
        Ring::OnAccent => element.child(stroke(c.on_accent)),
        Ring::Edge => element.focus_visible(|s| s.border_color(c.focus)),
        Ring::None => element,
    }
}

pub fn field_ask(focus: &FocusHandle, window: &Window, cx: &App) -> Option<impl IntoElement> {
    due(focus, window, cx).then(|| {
        #[cfg(test)]
        super::probe::note_reveal();
        ask_to_be_seen()
    })
}

fn ask_to_be_seen() -> impl IntoElement {
    canvas(
        |bounds, window, _| window.request_autoscroll(bounds),
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}
