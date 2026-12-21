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

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px, size};

    fn at(top: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(0.0), px(top)), size(px(100.0), px(height)))
    }

    #[test]
    fn a_reveal_scrolls_least_or_to_the_top() {
        let view = at(100.0, 200.0);
        // In view: no scroll.
        assert_eq!(
            offset_for(at(150.0, 20.0), view, px(0.0), px(500.0), Align::Least),
            px(0.0)
        );
        // Below: down by what is hidden.
        assert_eq!(
            offset_for(at(290.0, 20.0), view, px(0.0), px(500.0), Align::Least),
            px(-10.0)
        );
        // Above: up by what is hidden, never past the top.
        assert_eq!(
            offset_for(at(90.0, 20.0), view, px(-40.0), px(500.0), Align::Least),
            px(-30.0)
        );
        assert_eq!(
            offset_for(at(0.0, 20.0), view, px(-40.0), px(500.0), Align::Least),
            px(0.0)
        );
        // Top: its top at the column's top, as far as the column scrolls.
        assert_eq!(
            offset_for(at(250.0, 20.0), view, px(0.0), px(500.0), Align::Top),
            px(-150.0)
        );
        assert_eq!(
            offset_for(at(250.0, 20.0), view, px(0.0), px(60.0), Align::Top),
            px(-60.0)
        );
    }
}
