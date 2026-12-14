//! The surface a part lies on, which the layer frame sets and its rows read: a row's hover fill
//! stands apart from its own surface (`row_hover`), so a row in a menu, a picker's list or a
//! dialog takes `raised_hover`, and the same row on the page takes `hover`, with no call of its
//! own.
//!
//! A raised layer's frame (`menu::frame`, `Dialog`, the note editor's link picker, a DM screen
//! tile's `+` results) wraps itself in [`raised`];
//! while GPUI lays out, places and paints that frame's content, [`current`] is `Raised`. A
//! virtual list draws its rows as it places them, so the frame sets the surface in each of the
//! three passes.
use crate::gui::theme::colors;
use gpui::{
    AnyElement, App, Bounds, Div, Element, ElementId, Global, GlobalElementId, Hsla,
    InspectorElementId, InteractiveElement, IntoElement, LayoutId, ParentElement, Pixels, Stateful,
    Styled, Window,
};

/// The surface a row lies on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Surface {
    /// The page, a pane, the rail.
    #[default]
    Page,
    /// A menu, a drop-down's or a picker's list, a dialog, a popover.
    Raised,
}

/// A hovered row's fill on `surface`: `hover` on the page, `raised_hover` on the raised surface,
/// each 1.1:1 or more from its surface (`tokens::row_states_stand_apart`). The one place a
/// row's hover fill is chosen (`Row`, `MenuItem`, a filter's fact row).
pub fn row_hover(surface: Surface) -> Hsla {
    match surface {
        Surface::Page => colors().hover,
        Surface::Raised => colors().raised_hover,
    }
}

/// `row` with the hover fill of the surface it lies on, chosen as GPUI draws it, inside its
/// layer's frame: for a row built before its layer lays it out (a menu's item, a filter's fact
/// row). With `hovers` false (a blocked row), no hover fill.
pub fn hovered(row: Stateful<Div>, hovers: bool) -> Hovered {
    Hovered { row, hovers }
}

/// See [`hovered`].
#[derive(IntoElement)]
pub struct Hovered {
    row: Stateful<Div>,
    hovers: bool,
}

impl gpui::RenderOnce for Hovered {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        if !self.hovers {
            return self.row;
        }
        let surface = current(cx);
        let fill = row_hover(surface);
        let row = self.row.hover(move |s| s.bg(fill));
        if surface != Surface::Raised {
            return row;
        }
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
}

/// The surfaces of the frames GPUI is inside now, the nearest last. Each frame pushes its own
/// and takes it off before its pass returns, so the stack is empty between passes.
#[derive(Default)]
struct Surfaces(Vec<Surface>);

impl Global for Surfaces {}

/// The surface of the part being drawn now: the nearest raised frame's, else the page.
pub fn current(cx: &App) -> Surface {
    cx.try_global::<Surfaces>()
        .and_then(|surfaces| surfaces.0.last().copied())
        .unwrap_or_default()
}

/// `frame` (a raised layer's frame, drawn with `menu::raised()`) as the raised surface of the
/// parts inside it.
pub fn raised(frame: impl IntoElement) -> OnSurface {
    OnSurface {
        surface: Surface::Raised,
        child: frame.into_any_element(),
    }
}

/// See [`raised`].
pub struct OnSurface {
    surface: Surface,
    child: AnyElement,
}

/// `pass` with `surface` as the current one.
fn on<R>(surface: Surface, cx: &mut App, pass: impl FnOnce(&mut App) -> R) -> R {
    cx.default_global::<Surfaces>().0.push(surface);
    let result = pass(cx);
    cx.default_global::<Surfaces>().0.pop();
    result
}

impl Element for OnSurface {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let child = &mut self.child;
        (
            on(self.surface, cx, |cx| child.request_layout(window, cx)),
            (),
        )
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let child = &mut self.child;
        on(self.surface, cx, |cx| child.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let child = &mut self.child;
        on(self.surface, cx, |cx| child.paint(window, cx));
    }
}
