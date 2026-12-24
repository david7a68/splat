use crate::gui::theme::{self, Density, Type, colors};
use gpui::{
    App, AppContext as _, Context, InteractiveElement, IntoElement, ParentElement, Pixels, Point,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Window, div,
};

#[derive(Clone)]
pub struct Ghost {
    icon: &'static str,
    name: SharedString,
    /// Where the press took hold of the source. The window draws the ghost at the source's corner.
    held: Point<Pixels>,
}

impl Ghost {
    pub fn new(icon: &'static str, name: impl Into<SharedString>) -> Self {
        Self {
            icon,
            name: name.into(),
            held: Point::default(),
        }
    }
}

impl gpui::Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let c = colors();
        let label = super::h_flex()
            .gap(theme::XS)
            .px(theme::S)
            .h(Density::Read.control())
            .rounded(theme::RADIUS_CONTROL)
            .bg(c.raised)
            .border(theme::HAIRLINE_WIDTH)
            .border_color(c.rule)
            .child(super::icon(self.icon, Type::Body, c.text))
            .child(super::text(Type::Strong, c.text, self.name.clone()).truncate());
        div()
            .pl(self.held.x + theme::S)
            .pt(self.held.y + theme::S)
            .child(label)
    }
}

pub fn source<E, T>(element: Stateful<E>, drag: Option<(T, Ghost)>) -> Stateful<E>
where
    Stateful<E>: StatefulInteractiveElement + Styled,
    T: 'static,
{
    match drag {
        Some((payload, ghost)) => element
            .cursor_grab()
            .on_drag(payload, move |_, held, _, cx| {
                let ghost = ghost.clone();
                cx.new(|_| Ghost { held, ..ghost })
            }),
        None => element,
    }
}

pub fn in_place<E, T: 'static>(
    element: Stateful<E>,
    payload: T,
    start: impl Fn(&T, &mut Window, &mut App) + 'static,
) -> Stateful<E>
where
    Stateful<E>: StatefulInteractiveElement,
{
    element.on_drag(payload, move |drag, _, window, cx| {
        start(drag, window, cx);
        cx.new(|_| gpui::Empty)
    })
}

pub type Entry = crate::lookup::EntryFile;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Into,
    Before,
    After,
}

pub fn target<E, T>(
    element: Stateful<E>,
    accepts: impl Fn(&T, &App) -> bool + 'static,
    mark: impl Fn(&T) -> Mark + 'static,
    on_drop: impl Fn(&T, &mut Window, &mut App) + 'static,
) -> Stateful<E>
where
    Stateful<E>: StatefulInteractiveElement + Styled,
    T: 'static,
{
    let target = element.can_drop(move |drag, _, cx| {
        drag.downcast_ref::<T>()
            .is_some_and(|drag| accepts(drag, cx))
    });
    target_with_feedback(target, move |drag, _| Some(mark(drag)), on_drop)
}

pub fn target_with_feedback<E, T>(
    element: Stateful<E>,
    mark: impl Fn(&T, &App) -> Option<Mark> + 'static,
    on_drop: impl Fn(&T, &mut Window, &mut App) + 'static,
) -> Stateful<E>
where
    Stateful<E>: StatefulInteractiveElement + Styled,
    T: 'static,
{
    let c = colors();
    let line = theme::FOCUS_WIDTH;
    element
        .drag_over::<T>(move |style, drag, _, cx| match mark(drag, cx) {
            None => style,
            Some(Mark::Into) => style.border(line).border_color(c.accent),
            // A line over the row's edge, with a margin that takes its room back.
            Some(Mark::Before) => style.border_t(line).mt(-line).border_color(c.accent),
            Some(Mark::After) => style.border_b(line).mb(-line).border_color(c.accent),
        })
        .on_drop(move |drag: &T, window, cx| on_drop(drag, window, cx))
}

pub fn escape(window: &mut Window, cx: &mut App) -> bool {
    cx.stop_active_drag(window)
}
