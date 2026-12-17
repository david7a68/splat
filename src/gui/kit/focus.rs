//! The one place a control becomes a Tab stop with a focus ring (`tab_stop`), and the one rule
//! that brings a control into view as a key gives it the keyboard.
//!
//! GPUI keeps an element's bounds to itself, so the control that gets the keyboard measures
//! itself, and only that one: the window notes a focus change made by a key once per frame
//! (`note_focus`, from the root's render); in that frame the control with the keyboard, and no
//! other, carries one invisible canvas that asks the scroll column around it to show it
//! (`window.request_autoscroll`, taken by `kit::scroll`). Every other Tab stop costs GPUI's own
//! focus check and nothing more, and a frame where the focus did not move builds no canvas.
//!
//! Every kit control and every page control that the DM reaches by Tab goes through `tab_stop`,
//! so a new control gets the ring and the reveal with no call of its own. The design lint counts
//! a ring or a `.focusable()` written outside this file (`ring-by-hand`).
use super::reveal::Align;
use crate::gui::theme::{FOCUS_WIDTH, RADIUS_CONTROL, colors};
use gpui::{
    App, Bounds, Div, ElementId, FocusHandle, Global, InteractiveElement, IntoElement,
    ParentElement, Pixels, Stateful, Styled, WeakFocusHandle, Window, WindowId, canvas,
};
use std::collections::HashMap;

/// The first letter or digit of `words`, in lower case.
pub(crate) fn initial(words: &str) -> Option<char> {
    words
        .chars()
        .find(|c| c.is_alphanumeric())
        .and_then(|c| c.to_lowercase().next())
}

/// Cycle by first letter or digit. An unmatched letter belongs to the group
/// too. Keep focus in place so the page beneath cannot act on it.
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

/// How a Tab stop shows that it has the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ring {
    /// A `FOCUS_WIDTH` border in the focus colour (a button, a row, a tab).
    Border,
    /// A dark stroke against the accent fill of the primary button.
    OnAccent,
    /// Its own border, which it keeps at rest, turns the focus colour (a key list's frame, a
    /// dot): the ring takes no room it does not already have.
    Edge,
    /// No ring of its own: the part marks the keyboard otherwise (a key list whose active row
    /// shows the ring).
    None,
}

/// Each window's focus as its last frame saw it, and whether the control with the keyboard is
/// due to come into view in this frame (a key moved the keyboard to it). One entry per window;
/// the root's render writes it (`note_focus`).
#[derive(Default)]
struct Focus(HashMap<WindowId, Seen>);

#[derive(Default)]
struct Seen {
    last: Option<WeakFocusHandle>,
    due: bool,
    /// A key that left the keyboard where it was asks for it to come into view again in the
    /// next frame (`show_again`).
    again: bool,
    /// The page's ask in this frame (`reveal::ask`): shown on any input, with its own align.
    /// Cleared each frame, so an ask no column took does not outlast its frame.
    page_ask: Option<(Bounds<Pixels>, Align)>,
}

impl Global for Focus {}

/// The window closed (`kit::window_closed`): its entry goes.
pub(super) fn forget(id: WindowId, cx: &mut App) {
    if cx.has_global::<Focus>() {
        cx.global_mut::<Focus>().0.remove(&id);
    }
}

/// Whether the app keeps an entry for the window `id`: for tests.
#[cfg(test)]
pub(super) fn keeps(id: WindowId, cx: &App) -> bool {
    cx.try_global::<Focus>()
        .is_some_and(|map| map.0.contains_key(&id))
}

/// Once per frame, before anything draws (the root's render): the control with the keyboard is
/// due to come into view in this frame when the keyboard moved to it since the last frame, by
/// a key, or when a key asked for it again (`show_again`). A press that gives the keyboard moves
/// nothing, and a frame where the focus stayed builds no reveal.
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

/// A pane that restores its scroll on return has already chosen what to show.
/// Its focus ring comes back without asking the parent to scroll it again.
pub(super) fn restored(focus: &FocusHandle, window: &Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    cx.default_global::<Focus>().0.entry(id).or_default().last = Some(focus.downgrade());
}

/// The control with the keyboard comes into view in the next frame, though no key moved the
/// keyboard: a Tab in a layer whose only Tab stop its scroll took out of view (`kit::menu`).
pub(super) fn show_again(window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    cx.default_global::<Focus>().0.entry(id).or_default().again = true;
    window.refresh();
}

/// Keep `ask` as the page's ask in this frame (`reveal::ask`).
pub(super) fn note_page_ask(ask: (Bounds<Pixels>, Align), window: &Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    cx.default_global::<Focus>()
        .0
        .entry(id)
        .or_default()
        .page_ask = Some(ask);
}

/// The align of `target` when it is the page's ask in this frame, which it takes.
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

/// Whether the control on `focus` is due to come into view in this frame (`note_focus`).
pub fn due(focus: &FocusHandle, window: &Window, cx: &App) -> bool {
    focus.is_focused(window)
        && cx
            .try_global::<Focus>()
            .and_then(|focus| focus.0.get(&window.window_handle().window_id()))
            .is_some_and(|seen| seen.due)
}

/// A focus handle kept under `id` (its `focus` child), for a control whose caller gives none.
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

/// A control's own Tab stop, also available to a caller that jumps to it.
pub fn own_stop(id: &ElementId, window: &mut Window, cx: &mut App) -> FocusHandle {
    own_handle(id, window, cx).tab_stop(true)
}

/// `element` as a Tab stop on `focus`: the handle tracked, `ring` shown while the keyboard is on
/// it, and, in the frame a key gives it the keyboard, brought into view (`due`). The caller
/// sets the handle's `tab_stop` (a blocked menu item's is off).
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

/// Tests: an invisible child that notes its parent as the control with the keyboard
/// (`probe::focused`). A text field, whose focus is gpui-base's, draws it too.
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

/// `tab_stop` for a part made where no window is at hand (a key list's frame): the stop is
/// made when GPUI draws it. With no handle, it keeps its own under `id`.
pub fn stop(element: Stateful<Div>, id: ElementId, focus: Option<FocusHandle>, ring: Ring) -> Stop {
    Stop {
        element,
        id,
        focus,
        ring,
    }
}

/// See [`stop`].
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

/// A stroke over the control. Changing its border width would move the words
/// and change the available space when the keyboard arrives.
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

/// `tab_stop` where the caller already knows whether to show a ring and reveal the control.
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

/// A text field's frame, drawn after its text area: in the frame a key gives the field the
/// keyboard, the ask that shows the whole frame, in place of the text area's own ask for its caret
/// line (a later ask in a scroll wins).
pub fn field_ask(focus: &FocusHandle, window: &Window, cx: &App) -> Option<impl IntoElement> {
    due(focus, window, cx).then(|| {
        #[cfg(test)]
        super::probe::note_reveal();
        ask_to_be_seen()
    })
}

/// An invisible child as large as its parent that asks the scroll column around it to show the
/// parent whole (`kit::scroll` takes the ask), in the one frame it is drawn.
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
