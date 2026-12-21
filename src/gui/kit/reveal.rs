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
    let wanted = match align {
        Align::Top => offset - (target.top() - view.top()),
        Align::Least if target.top() < view.top() || target.size.height > view.size.height => {
            offset + (view.top() - target.top())
        }
        Align::Least if target.bottom() > view.bottom() => {
            offset - (target.bottom() - view.bottom())
        }
        Align::Least => offset,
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
