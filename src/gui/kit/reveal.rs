//! A reveal: an ask that the scroll column around a part shows it, made in the frame the part
//! is laid out. Give it for one frame: the frame after an add or an act whose result the DM must
//! see (a plan row after an add, a check's result after a roll).
//!
//! Every ask to show something, a reveal's or a control's that a key gave the keyboard
//! (`kit::focus`), goes to the one ask slot of the window, and the nearest column around it takes
//! it once, after its content is placed (`kit::scroll`): one resolve per column per frame, from
//! the bounds of that layout. A later ask in the same column takes the place of an earlier one,
//! so a form's reveal, drawn after the control in it, wins over the control's ask. No scroll the
//! app makes is animated (R43).
use gpui::{App, Bounds, IntoElement, ParentElement, Pixels, Styled, Window, canvas, div};

/// How a reveal places its parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    /// The least scroll that brings it whole into view (or its top, when it is taller than the
    /// column).
    Least,
    /// Its top at the column's top.
    Top,
}

/// The scroll offset that shows `target` in a column of `view` scrolled to `offset` (negative
/// down, as GPUI keeps it), at most `max` down.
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

/// Ask the column around `bounds` to show them, in this frame, whatever the last input was
/// (the page's ask; a control's ask by a key is `kit::focus`'s). Call it while GPUI places the
/// part (a canvas's prepaint).
pub fn ask(bounds: Bounds<Pixels>, align: Align, window: &mut Window, cx: &mut App) {
    window.request_autoscroll(bounds);
    super::focus::note_page_ask((bounds, align), window, cx);
}

/// Put in a parent: asks the column around it to show the parent, once per frame it is drawn.
pub fn reveal(align: Align) -> impl IntoElement {
    canvas(
        move |bounds, window: &mut Window, cx: &mut App| ask(bounds, align, window, cx),
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// `element` with a reveal over it while `align` is given.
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
