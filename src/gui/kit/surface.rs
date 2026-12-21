use crate::gui::theme::colors;
use gpui::{
    AnyElement, App, Bounds, Div, Element, ElementId, Global, GlobalElementId, Hsla,
    InspectorElementId, InteractiveElement, IntoElement, LayoutId, ParentElement, Pixels, Stateful,
    Styled, Window,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Surface {
    #[default]
    Page,
    Raised,
}

pub fn row_hover(surface: Surface) -> Hsla {
    match surface {
        Surface::Page => colors().hover,
        Surface::Raised => colors().raised_hover,
    }
}

pub fn hovered(row: Stateful<Div>, hovers: bool) -> Hovered {
    Hovered { row, hovers }
}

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

#[derive(Default)]
struct Surfaces(Vec<Surface>);

impl Global for Surfaces {}

pub fn current(cx: &App) -> Surface {
    cx.try_global::<Surfaces>()
        .and_then(|surfaces| surfaces.0.last().copied())
        .unwrap_or_default()
}

pub fn raised(frame: impl IntoElement) -> OnSurface {
    OnSurface {
        surface: Surface::Raised,
        child: frame.into_any_element(),
    }
}

pub struct OnSurface {
    surface: Surface,
    child: AnyElement,
}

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
