use crate::gui::theme::colors;
use gpui::{
    Div, InteractiveElement, IntoElement, ParentElement, Stateful, StatefulInteractiveElement,
    Styled,
};

pub fn raised(frame: impl IntoElement) -> impl IntoElement {
    frame
}

pub fn hovered(row: Stateful<Div>, hovers: bool) -> Stateful<Div> {
    if !hovers {
        return row;
    }
    let row = row.hover(|s| s.bg(colors().raised_hover));
    const GROUP: &str = "raised-hover";
    row.group(GROUP).child(
        gpui::div()
            .absolute()
            .left_0()
            .top_0()
            .h_full()
            .w(crate::gui::theme::FOCUS_WIDTH)
            .bg(colors().selected_mark)
            .invisible()
            .group_hover(GROUP, |s| s.visible()),
    )
}
