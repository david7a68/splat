//! A modal viewer shared by Markdown figures and standalone thumbnails. Each opening owns
//! its zoom, pan and keyboard. The viewer goes away with its source.
use crate::gui::icons;
use crate::gui::kit;
use crate::gui::kit::{flex_row, v_flex};
use crate::gui::theme::TypeFace;
use crate::gui::theme::{Density, S, Type, XXL, colors};
use gpui::FocusHandle;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ObjectFit, ParentElement, Pixels, Size,
    StatefulInteractiveElement, Styled, StyledImage, Window, anchored, deferred, div, img, point,
    px, size,
};
use gpui::{MouseButton, Point, RenderOnce};
use gpui_component::FocusTrapElement;
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

/// The figure the DM opened, its name, and its size from the file's header.
#[derive(Clone, Debug)]
pub(super) struct Viewing<C = super::ControlId> {
    pub path: PathBuf,
    pub name: String,
    pub size: Option<Size<Pixels>>,
    /// The figure that opened it: the keyboard goes back to it when the viewer closes.
    pub opener: FocusHandle,
    /// That figure's identity in its document (`controls::Controls`).
    pub control: C,
    lens: Rc<Cell<Lens>>,
    /// The focus trap and Close belong to this opening of the picture.
    frame: FocusHandle,
    close: FocusHandle,
}

impl<C> Viewing<C> {
    pub fn open(
        path: PathBuf,
        name: String,
        opener: FocusHandle,
        control: C,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let size = image::image_dimensions(&path)
            .ok()
            .filter(|&(w, h)| w > 0 && h > 0)
            .map(|(width, height)| size(px(width as f32), px(height as f32)));
        let close = cx.focus_handle().tab_stop(true);
        window.focus(&close, cx);
        Self {
            path,
            name,
            size,
            opener,
            control,
            lens: Rc::default(),
            frame: cx.focus_handle(),
            close,
        }
    }

    pub fn has_focus(&self, window: &Window, cx: &App) -> bool {
        // Close has focus before the first layout registers the frame's children.
        self.close.is_focused(window) || self.frame.contains_focused(window, cx)
    }
}

/// The room the image may take: the window less `XXL` on each side, and less the Close line and
/// the name under the image.
fn room(viewport: Size<Pixels>) -> Size<Pixels> {
    size(
        (viewport.width - XXL * 2.0).max(px(1.0)),
        (viewport.height - XXL * 2.0 - Density::Scan.control() - Type::Small.line_px() - S * 2.)
            .max(px(1.0)),
    )
}

/// `image` shrunk to fit `room`, never grown.
pub(super) fn fitted(image: Size<Pixels>, room: Size<Pixels>) -> Size<Pixels> {
    let scale = (room.width / image.width)
        .min(room.height / image.height)
        .min(1.0);
    size(image.width * scale, image.height * scale)
}

/// Pan is relative to the centre. Keep the image against the edges when the window
/// grows. Fit follows a resize, an explicit zoom keeps the point in the middle.
#[derive(Clone, Copy, Debug, Default)]
struct Lens {
    scale: Option<f32>,
    pan: Point<Pixels>,
    hand: Option<Point<Pixels>>,
}

#[derive(Clone, Copy)]
enum Action {
    Fit,
    Actual,
    Zoom(f32),
    Pan(Point<Pixels>),
}

const MAX_ZOOM: f32 = 8.;

impl Lens {
    fn position(self, image: Size<Pixels>, room: Size<Pixels>) -> (f32, Point<Pixels>) {
        let fit = fitted(image, room).width / image.width;
        let scale = self.scale.unwrap_or(fit).clamp(fit, MAX_ZOOM);
        let limit = |extent: Pixels| (extent / 2.).max(px(0.));
        let x = limit(image.width * scale - room.width);
        let y = limit(image.height * scale - room.height);
        (
            scale,
            point(self.pan.x.clamp(-x, x), self.pan.y.clamp(-y, y)),
        )
    }

    fn apply(
        lens: &Cell<Self>,
        action: Action,
        image: Size<Pixels>,
        room: Size<Pixels>,
        window: &mut Window,
    ) {
        lens.set(lens.get().step(action, image, room));
        window.refresh();
    }

    fn step(self, action: Action, image: Size<Pixels>, room: Size<Pixels>) -> Self {
        let mut next = self;
        let (scale, pan) = next.position(image, room);
        next.pan = pan;
        match action {
            Action::Fit => next = Self::default(),
            Action::Pan(by) => next.pan += by,
            zoom => {
                next.scale = Some(if let Action::Zoom(by) = zoom {
                    scale * by
                } else {
                    1.
                });
                let zoomed = next.position(image, room).0;
                if zoomed == scale && matches!(zoom, Action::Zoom(_)) {
                    return self;
                }
                next.scale = Some(zoomed);
                next.pan = pan * (zoomed / scale);
            }
        }
        next.pan = next.position(image, room).1;
        next
    }
}

/// The harness's name for the open viewer's image.
pub(crate) const FULL_SIZE: &str = "Full-size image";

/// The viewer of `viewing`, drawn over the whole window. Close returns focus to its figure.
pub(super) fn viewer(
    id: ElementId,
    viewing: &Viewing<impl Sized>,
    close: super::super::OnAct,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let c = colors();
    let viewport = window.viewport_size();
    // A layer above the page: the root's Escape and Ctrl+S see it as they see a dialog.
    super::super::dialog::open_layer(window, cx, close.clone());
    let room = room(viewport);
    let child =
        |name: &'static str| ElementId::NamedChild(std::sync::Arc::new(id.clone()), name.into());
    let mut controls = flex_row().gap(S);
    let mut frame = v_flex().gap(S).w(room.width);
    let mut pane = div()
        .id(child("pane"))
        .relative()
        .w(room.width)
        .h(room.height)
        .overflow_hidden();
    let mut can_pan = false;
    if let Some(image) = viewing.size {
        let lens = &viewing.lens;
        let (scale, offset) = lens.get().position(image, room);
        let shown = size(image.width * scale, image.height * scale);
        let fit = fitted(image, room).width / image.width;
        can_pan = scale > fit;
        let picture = kit::target(
            div()
                .absolute()
                .left((room.width - shown.width) / 2. + offset.x)
                .top((room.height - shown.height) / 2. + offset.y)
                .w(shown.width)
                .h(shown.height)
                .child(
                    img(viewing.path.clone())
                        .size_full()
                        .object_fit(ObjectFit::Contain)
                        .with_fallback(|| {
                            kit::secondary_text("Cannot read image.").into_any_element()
                        }),
                ),
            FULL_SIZE,
        );
        let change = |action| {
            let lens = lens.clone();
            move |_: &gpui::ClickEvent, window: &mut Window, _: &mut App| {
                Lens::apply(&lens, action, image, room, window);
            }
        };
        controls = controls
            .child(kit::button::flush_line([
                kit::Button::quiet(child("fit"), "Fit")
                    .key("0")
                    .selected(lens.get().scale.is_none())
                    .on_click(change(Action::Fit)),
                kit::Button::quiet(child("actual"), "100%")
                    .key("1")
                    .on_click(change(Action::Actual)),
                kit::Button::quiet(child("out"), "Zoom out")
                    .key("−")
                    .blocked((scale <= fit).then_some("Already at Fit."))
                    .on_click(change(Action::Zoom(0.8))),
                kit::Button::quiet(child("in"), "Zoom in")
                    .key("+")
                    .blocked((scale >= MAX_ZOOM).then_some("Already at 800%."))
                    .on_click(change(Action::Zoom(1.25))),
            ]))
            .child(kit::secondary_text(format!("{:.0}%", scale * 100.)));
        let keys = lens.clone();
        frame = frame.on_key_down(move |event, window, cx| {
            let key = &event.keystroke;
            if key.modifiers.alt || key.modifiers.control || key.modifiers.platform {
                return;
            }
            let action = match key.key.as_str() {
                "0" => Action::Fit,
                "1" => Action::Actual,
                "-" => Action::Zoom(0.8),
                "+" | "=" => Action::Zoom(1.25),
                "left" => Action::Pan(point(XXL * 2., px(0.))),
                "right" => Action::Pan(point(-XXL * 2., px(0.))),
                "up" => Action::Pan(point(px(0.), XXL * 2.)),
                "down" => Action::Pan(point(px(0.), -XXL * 2.)),
                _ => return,
            };
            Lens::apply(&keys, action, image, room, window);
            cx.stop_propagation();
        });
        let wheel = lens.clone();
        let down = lens.clone();
        let drag = lens.clone();
        let up = lens.clone();
        pane = pane
            .when(can_pan, |pane| pane.cursor_grab())
            .child(picture)
            .on_scroll(move |event, window, cx| {
                let dy = f32::from(event.delta.pixel_delta(window.line_height()).y);
                Lens::apply(
                    &wheel,
                    Action::Zoom((dy / 100.).clamp(-1., 1.).exp()),
                    image,
                    room,
                    window,
                );
                cx.stop_propagation();
            })
            .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                down.set(Lens {
                    hand: Some(event.position),
                    ..down.get()
                });
                cx.stop_propagation();
            })
            .on_mouse_move(move |event, window, _| {
                let mut next = drag.get();
                if let Some(from) = next.hand
                    && event.pressed_button == Some(MouseButton::Left)
                {
                    next.hand = Some(event.position);
                    drag.set(next);
                    Lens::apply(
                        &drag,
                        Action::Pan(event.position - from),
                        image,
                        room,
                        window,
                    );
                }
            })
            .on_mouse_up(MouseButton::Left, move |_, _, _| {
                up.set(Lens {
                    hand: None,
                    ..up.get()
                })
            });
    } else {
        pane = pane.child(kit::secondary_text("Cannot read image."));
    }
    let frame = frame
        .child(
            flex_row().justify_between().child(controls).child(
                kit::Button::quiet(child("close"), "Close")
                    .focus_handle(&viewing.close)
                    .icon(icons::CLOSE)
                    .key("Esc")
                    .on_click(move |_, window, cx| close(window, cx)),
            ),
        )
        .child(pane)
        .child(
            flex_row()
                .gap(S)
                .justify_between()
                .child(
                    kit::text(Type::Small, c.text, viewing.name.clone())
                        .min_w_0()
                        .truncate(),
                )
                .child(
                    kit::secondary_text(if can_pan {
                        "Wheel to zoom · Drag or use arrows to pan"
                    } else {
                        "Wheel to zoom"
                    })
                    .flex_none(),
                ),
        )
        .id(child("frame"))
        .track_focus(&viewing.frame)
        .focus_trap(child("trap"), &viewing.frame);
    let backdrop = div()
        .id(child("backdrop"))
        .w(viewport.width)
        .h(viewport.height)
        .bg(c.rail)
        .occlude();
    // Tests: text painted before the backdrop is covered (`kit::covered`).
    #[cfg(test)]
    let backdrop = super::super::covered(backdrop);
    deferred(
        anchored().position(point(px(0.0), px(0.0))).child(
            backdrop
                // Ctrl+F finds only in the layer while it is open (`kit::find`).
                .child(super::super::find::layer_start())
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .child(frame),
        ),
    )
    .with_priority(2)
}

/// A standalone image with the same viewer as a figure in Markdown.
pub fn image_preview(id: ElementId, path: PathBuf, name: String, size: Pixels) -> impl IntoElement {
    Preview {
        id,
        path,
        name,
        size,
    }
}

#[derive(IntoElement)]
struct Preview {
    id: ElementId,
    path: PathBuf,
    name: String,
    size: Pixels,
}

impl RenderOnce for Preview {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            path,
            name,
            size,
        } = self;
        let focus = kit::focus::own_stop(&id, window, cx);
        let kept = window.use_keyed_state(id.clone(), cx, |_, _| None::<Viewing<()>>);
        let mut preview = div()
            .id(id.clone())
            .relative()
            .size(size)
            .max_w_full()
            .cursor_pointer()
            .role(gpui::Role::Button)
            .aria_label(gpui::SharedString::from(format!("{name}, open full size")))
            .child(
                img(path.clone())
                    .size_full()
                    .object_fit(ObjectFit::ScaleDown)
                    .with_fallback(|| kit::secondary_text("Cannot read image.").into_any_element()),
            );
        if let Some(open) = kept.read(cx).clone() {
            if open.path == path && open.has_focus(window, cx) {
                let back = kept.clone();
                let opener = focus.clone();
                let close: kit::OnAct = Rc::new(move |window, cx| {
                    back.update(cx, |state, _| *state = None);
                    window.focus(&opener, cx);
                    window.refresh();
                });
                preview = preview.child(viewer(id, &open, close, window, cx));
            } else {
                kept.update(cx, |state, _| *state = None);
            }
        }
        let preview = kit::focus::tab_stop(preview, &focus, kit::focus::Ring::Border, window, cx);
        kit::target(preview, name.clone()).on_click(move |_, window, cx| {
            let open = Viewing::open(path.clone(), name.clone(), focus.clone(), (), window, cx);
            kept.update(cx, |state, _| *state = Some(open));
            window.refresh();
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_shrinks_to_fit_and_never_grows() {
        let room = size(px(800.0), px(600.0));
        assert_eq!(
            fitted(size(px(1600.0), px(600.0)), room),
            size(px(800.0), px(300.0))
        );
        assert_eq!(
            fitted(size(px(400.0), px(300.0)), room),
            size(px(400.0), px(300.0))
        );
        let map = size(px(1600.), px(600.));
        let fit = Lens::default().step(Action::Zoom(0.8), map, room);
        let smaller = size(px(400.), px(300.));
        assert_eq!(
            fit.position(map, smaller).0,
            0.25,
            "a blocked zoom preserves Fit across resize"
        );
        let enlarged = fit.step(Action::Zoom(20.), map, room);
        assert_eq!(
            enlarged.position(map, smaller).0,
            8.,
            "the zoom limit survives resize"
        );
    }
}
