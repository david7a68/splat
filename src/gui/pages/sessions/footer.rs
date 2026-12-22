//! The Session page's pane footers: the page's own footer lines (`Messages::into_plain`)
//! drawn by `kit::messages`, each press handed to the page's own press method
use crate::gui::{SplatRoot, kit};
use crate::sessions::page::gpui_facade::{FooterLine, FooterPress};
use gpui::{AnyElement, Context, Window};
use std::rc::Rc;

pub(super) type OnPress =
    Rc<dyn Fn(&mut SplatRoot, FooterPress, &mut Window, &mut Context<SplatRoot>)>;

pub(super) fn lines(
    id: impl Into<kit::messages::Footer>,
    scope: &kit::UndoScope,
    lines: Vec<FooterLine>,
    on_press: OnPress,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    kit::messages::lines(
        id,
        scope,
        lines,
        kit::messages::handler(cx, move |root, press, window, cx| {
            on_press(root, press, window, cx);
            cx.notify();
        }),
    )
}
