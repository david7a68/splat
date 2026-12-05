//! The Session page's pane footers: the page's own footer lines (`Messages::into_plain`)
//! drawn by `kit::messages`, each press handed to the page's own press method
//! (`gv_session_press`, `gv_draft_press`, …) with its ticket.
use crate::gui::{SplatRoot, kit, theme};
use crate::sessions::page::gpui_facade::{FooterLine, FooterPress};
use gpui::{AnyElement, Context, Div, ParentElement, Styled, Window};
use std::rc::Rc;

/// What a press in this footer does: the page's own `gv_session_press`, `gv_draft_press`, …
pub(super) type OnPress =
    Rc<dyn Fn(&mut SplatRoot, FooterPress, &mut Window, &mut Context<SplatRoot>)>;

/// Each line as a kit message, in the footer's order. `id` keeps the controls' ids apart from
/// another footer's.
pub(super) fn lines(
    id: &str,
    scope: &kit::UndoScope,
    lines: Vec<FooterLine>,
    on_press: OnPress,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    kit::messages::lines(
        gpui::ElementId::Name(id.to_owned().into()),
        scope,
        lines,
        kit::messages::handler(cx, move |root, press, window, cx| {
            on_press(root, press, window, cx);
            cx.notify();
        }),
    )
}

/// A pane's messages sit below a rule only when the pane has messages.
pub(super) fn section(lines: Vec<AnyElement>) -> Option<Div> {
    (!lines.is_empty()).then(|| {
        kit::v_flex()
            .gap(theme::S)
            .pt(theme::S)
            .border_t(theme::HAIRLINE_WIDTH)
            .border_color(theme::colors().hairline)
            .children(lines)
    })
}
