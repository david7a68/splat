//! The window's Back and Forward (`crate::places`): Alt+Left, Alt+Right and the mouse's side
//! buttons, on every page. The app's key table binds the two keys (`gui::keys`): while the
//! keyboard is inside Lookup, to Lookup's own Back and Forward (its deeper context), and the side
//! buttons over it are its own; everywhere else they step the window.
use crate::gui::SplatRoot;
use crate::history::Step;
use gpui::{Context, Window, actions};

actions!(
    window_history,
    [
        /// Alt+Left: back to the place the DM was before, in this window.
        Back,
        /// Alt+Right: forward to the place Back left.
        Forward,
    ]
);

/// Alt+Left at the root.
pub(crate) fn back(
    root: &mut SplatRoot,
    _: &Back,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    step(root, Step::Back, window, cx);
}

/// Alt+Right at the root.
pub(crate) fn forward(
    root: &mut SplatRoot,
    _: &Forward,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    step(root, Step::Forward, window, cx);
}

/// One step of the window's history, by key, side button or the Library's Back button. Nothing
/// while a dialog or a menu is open, except the Library reader’s own actions.
pub(crate) fn step(
    root: &mut SplatRoot,
    step: Step,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    crate::gui::pages::library::dismiss_more(root, window, cx);
    if root.modal_open(window, cx) {
        return;
    }
    if root.places.step(step, &mut root.app) {
        cx.notify();
    }
}

/// After the root drew the page: the place the window shows now.
pub(crate) fn observe(root: &mut SplatRoot) {
    root.places.observe(&root.app);
}
