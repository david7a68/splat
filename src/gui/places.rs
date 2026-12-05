//! The window's Back and Forward (`crate::places`): Alt+Left, Alt+Right and the mouse's side
//! buttons, on every page. While the keyboard is inside Lookup, Lookup binds the two keys in its
//! own, deeper context (`pages::lookup`), and the side buttons over it are its own; everywhere
//! else they step the window.
use crate::gui::SplatRoot;
use crate::history::Step;
use gpui::{Context, KeyBinding, Window, actions};

actions!(
    window_history,
    [
        /// Alt+Left: back to the place the DM was before, in this window.
        Back,
        /// Alt+Right: forward to the place Back left.
        Forward,
    ]
);

/// Once, when the root is built.
pub(crate) fn init(cx: &mut Context<SplatRoot>) {
    cx.bind_keys([
        KeyBinding::new("alt-left", Back, Some("SplatRoot")),
        KeyBinding::new("alt-right", Forward, Some("SplatRoot")),
    ]);
}

/// Alt+Left at the root.
pub(crate) fn back(root: &mut SplatRoot, _: &Back, _: &mut Window, cx: &mut Context<SplatRoot>) {
    step(root, Step::Back, cx);
}

/// Alt+Right at the root.
pub(crate) fn forward(
    root: &mut SplatRoot,
    _: &Forward,
    _: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    step(root, Step::Forward, cx);
}

/// One step of the window's history, by key, side button or the Library's Back button. Nothing
/// while a dialog or a menu is open.
pub(crate) fn step(root: &mut SplatRoot, step: Step, cx: &mut Context<SplatRoot>) {
    if root.modal_open(cx) {
        return;
    }
    if root.places.step(step, &mut root.app) {
        cx.notify();
    }
}

/// Once a frame, after the frame logic moved: the place the window shows now.
pub(crate) fn observe(root: &mut SplatRoot) {
    let now = root.app.place();
    root.places.observe(now);
}
