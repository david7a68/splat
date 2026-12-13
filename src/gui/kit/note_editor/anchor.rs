//! Keep the caret still on the first frame of a mode change. A table, list or
//! new paragraph can place the input below the top of its enclosing block.
use super::NoteState;
use gpui::{
    App, Bounds, Canvas, Element, ElementId, Entity, GlobalElementId, InspectorElementId, LayoutId,
    Pixels, Position, Style, Window, px,
};
use std::{cell::Cell, rc::Rc};

/// An invisible line across the input's top. Its layout ID belongs to this frame only.
#[derive(Clone, Default)]
pub(super) struct Input(Rc<Cell<Option<LayoutId>>>);

impl Input {
    pub(super) fn track(state: &Entity<NoteState>, top: Pixels) -> (Self, Canvas<()>) {
        let input = Self::default();
        let node = input.0.clone();
        let state = state.clone();
        // This sibling runs before the scrolling column clamps its offset and
        // places the rows. Layout already knows the unscrolled input position.
        let before = crate::gui::kit::on_prepaint(move |_, window, cx| {
            if let Some(id) = node.get() {
                let bounds = window.layout_bounds(id);
                state.update(cx, |state, cx| state.keep_caret(top, bounds, cx));
            }
        });
        (input, before)
    }
}

impl Element for Input {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style {
            position: Position::Absolute,
            ..Default::default()
        };
        style.inset.top = px(0.).into();
        let side = gpui_component::Size::XSmall.input_px();
        style.inset.left = side.into();
        style.inset.right = side.into();
        let id = window.request_layout(style, [], cx);
        self.0.set(Some(id));
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }
}
