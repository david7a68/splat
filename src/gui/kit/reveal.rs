use gpui::{App, Bounds, IntoElement, ParentElement, Pixels, Styled, Window, div};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Least,
    Top,
}

pub fn offset_for(
    target: Bounds<Pixels>,
    view: Bounds<Pixels>,
    offset: Pixels,
    max: Pixels,
    align: Align,
) -> Pixels {
    along(target, view, offset, max, align, gpui::Axis::Vertical)
}

pub(super) fn along(
    target: Bounds<Pixels>,
    view: Bounds<Pixels>,
    offset: Pixels,
    max: Pixels,
    align: Align,
    axis: gpui::Axis,
) -> Pixels {
    use gpui::Along;
    let delta = (target.origin - view.origin).along(axis);
    let extra = target.size.along(axis) - view.size.along(axis);
    let wanted = if align == Align::Top || delta < Pixels::ZERO || extra > Pixels::ZERO {
        offset - delta
    } else {
        offset - (delta + extra).max(Pixels::ZERO)
    };
    wanted.clamp(-max, gpui::px(0.0))
}

pub fn ask(bounds: Bounds<Pixels>, align: Align, window: &mut Window, cx: &mut App) {
    window.request_autoscroll(bounds);
    super::focus::note_page_ask((bounds, align), window, cx);
}

pub fn reveal(align: Align) -> impl IntoElement {
    super::on_prepaint(move |bounds, window, cx| ask(bounds, align, window, cx))
}

pub fn revealed(element: impl IntoElement, align: Option<Align>) -> gpui::AnyElement {
    match align {
        Some(align) => div()
            .w_full()
            .child(element)
            .child(reveal(align))
            .into_any_element(),
        None => element.into_any_element(),
    }
}
