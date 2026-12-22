//! GPUI cannot scale scroll events, so the root takes each touchpad scroll before any element sees
//! it and sends it again at the DM's speed. A wheel, a touchscreen and a zoom keep their distance.
use crate::touchpad::TouchpadSpeed;
use gpui::{
    App, DispatchPhase, IntoElement, PlatformInput, ScrollDelta, ScrollEvent, ScrollSource, Styled,
    Window, canvas,
};
use std::cell::Cell;

thread_local! {
    /// The scaled scroll passes through.
    static RESENT: Cell<bool> = const { Cell::new(false) };
}

/// Puts the listener first in the window's scroll listeners: draw it as the root's first child.
pub(super) fn listener(speed: TouchpadSpeed) -> impl IntoElement {
    let listen =
        move |event: &ScrollEvent, phase: DispatchPhase, window: &mut Window, cx: &mut App| {
            let ScrollDelta::Pixels(delta) = event.delta else {
                return;
            };
            if phase != DispatchPhase::Capture
                || RESENT.get()
                || speed == TouchpadSpeed::One
                || event.source != ScrollSource::Pointer
                || event.modifiers.control
                || event.modifiers.platform
            {
                return;
            }
            cx.stop_propagation();
            let mut event = event.clone();
            event.delta = ScrollDelta::Pixels(delta * speed.factor());
            window.defer(cx, move |window, cx| {
                RESENT.set(true);
                window.dispatch_event(PlatformInput::Scroll(event), cx);
                RESENT.set(false);
            });
        };
    canvas(
        |_, _, _| {},
        move |_, _, window, _| window.on_mouse_event(listen),
    )
    .absolute()
    .size_0()
}
