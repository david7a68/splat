//! The full-size view of an image, over the whole window.
use crate::gui::icons;
use crate::gui::kit::{self, Button, OnAct, WithTooltip, flex_row, v_flex};
use crate::gui::theme::{Density, RADIUS_CONTROL, S, Type, TypeFace, XXL, colors};
use gpui::{
    App, ClickEvent, ElementId, FocusHandle, Img, IntoElement, MouseButton, ObjectFit,
    ParentElement, Pixels, Point, RenderOnce, SharedString, Size, Styled, StyledImage, Window,
    anchored, deferred, div, point, prelude::*, px, size,
};
use gpui_component::FocusTrapElement;
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone)]
pub(super) struct Viewing {
    pub path: PathBuf,
    name: String,
    pub opener: FocusHandle,
    lens: Rc<Cell<Lens>>,
    frame: FocusHandle,
    close: FocusHandle,
}

impl Viewing {
    pub fn open(
        path: PathBuf,
        name: String,
        opener: FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let (frame, close) = (cx.focus_handle(), cx.focus_handle().tab_stop(true));
        window.focus(&close, cx);
        Self {
            path,
            name,
            opener,
            lens: Rc::default(),
            frame,
            close,
        }
    }

    pub fn has_focus(&self, window: &Window, cx: &App) -> bool {
        // The frame does not hold Close before its first layout.
        self.close.is_focused(window) || self.frame.contains_focused(window, cx)
    }
}

#[derive(Clone, Copy, Default)]
struct Lens {
    /// None fits the image to the window.
    scale: Option<f32>,
    pan: Point<Pixels>,
    hand: Option<Point<Pixels>>,
}

#[derive(Clone, Copy)]
enum Act {
    Fit,
    Actual,
    Zoom(f32),
    Pan(Point<Pixels>),
}

const MAX_ZOOM: f32 = 8.0;

fn fit(image: Size<Pixels>, room: Size<Pixels>) -> f32 {
    (room.width / image.width)
        .min(room.height / image.height)
        .min(1.0)
}

impl Lens {
    fn position(self, image: Size<Pixels>, room: Size<Pixels>) -> (f32, Point<Pixels>) {
        let fit = fit(image, room);
        let scale = self.scale.unwrap_or(fit).clamp(fit, MAX_ZOOM);
        let keep = |pan: Pixels, image: Pixels, room: Pixels| {
            let most = ((image * scale - room) / 2.0).max(px(0.0));
            pan.clamp(-most, most)
        };
        let x = keep(self.pan.x, image.width, room.width);
        (scale, point(x, keep(self.pan.y, image.height, room.height)))
    }

    fn step(mut self, act: Act, image: Size<Pixels>, room: Size<Pixels>) -> Self {
        let (scale, pan) = self.position(image, room);
        let to = match act {
            Act::Fit => return Self::default(),
            Act::Pan(by) => {
                self.pan = pan + by;
                self.pan = self.position(image, room).1;
                return self;
            }
            Act::Actual => 1.0,
            Act::Zoom(by) => scale * by,
        };
        let to = to.clamp(fit(image, room), MAX_ZOOM);
        if to != scale || matches!(act, Act::Actual) {
            self.scale = Some(to);
            self.pan = pan * (to / scale);
            self.pan = self.position(image, room).1;
        }
        self
    }
}

pub(crate) const FULL_SIZE: &str = "Full-size image";

const CANNOT_READ: &str = "Cannot read image";

fn unreadable(path: &Path, retry: &str) -> String {
    let file = path.file_name().unwrap_or_default().to_string_lossy();
    format!("{CANNOT_READ} “{file}”. {retry}")
}

pub(crate) fn image_error(path: &Path) -> String {
    unreadable(path, "Repair the file, then press F5 to try again.")
}

/// A thumbnail or background cannot grow to hold the file name and retry instructions.
pub(crate) fn framed_error(path: &Path) -> impl IntoElement + use<> {
    kit::secondary_text(CANNOT_READ)
        .id("image-error")
        .size_full()
        .overflow_hidden()
        .with_tooltip(image_error(path))
}

/// The whole picture, or words that say why there is none.
pub(super) fn whole(path: PathBuf) -> Img {
    kit::portrait::image(path.clone(), |_| None)
        .with_fallback(move || kit::secondary_text(image_error(&path)).into_any_element())
}

pub(crate) fn picture(path: PathBuf, fit: ObjectFit) -> Img {
    kit::portrait::image(path.clone(), |_| None)
        .size_full()
        .object_fit(fit)
        .with_fallback(move || framed_error(&path).into_any_element())
}

pub(super) fn viewer(
    id: ElementId,
    viewing: &Viewing,
    close: OnAct,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let c = colors();
    let viewport = window.viewport_size();
    kit::dialog::open_layer(window, cx, close.clone());
    let below = Density::Scan.control() + Type::Small.line_px() + S * 2.0;
    let room = size(
        (viewport.width - XXL * 2.0).max(px(1.0)),
        (viewport.height - XXL * 2.0 - below).max(px(1.0)),
    );
    let child = |name: &'static str| ElementId::NamedChild(Arc::new(id.clone()), name.into());
    let mut controls = flex_row().gap(S);
    let mut frame = v_flex().gap(S).w(room.width);
    let pane = div()
        .id(child("pane"))
        .relative()
        .w(room.width)
        .h(room.height)
        .overflow_hidden();
    let mut hint = None;
    let loaded = kit::portrait::size(&viewing.path, window, cx);
    let pane = if let Some(Ok(image)) = loaded {
        let lens = viewing.lens.clone();
        let apply = Rc::new({
            let lens = lens.clone();
            move |act: Act, window: &mut Window| {
                lens.set(lens.get().step(act, image, room));
                window.refresh();
            }
        });
        let (scale, pan) = lens.get().position(image, room);
        let shown = image.map(|side| side * scale);
        let fit = fit(image, room);
        hint = Some(if scale > fit {
            "Wheel to zoom · Drag or use arrows to pan"
        } else {
            "Wheel to zoom"
        });
        let button = |name, words, key, act| {
            let apply = apply.clone();
            Button::quiet(child(name), words)
                .key(key)
                .on_click(move |_: &ClickEvent, window, _| apply(act, window))
        };
        let least = (scale <= fit).then_some("Already at Fit.");
        let most = (scale >= MAX_ZOOM).then_some("Already at 800%.");
        controls = controls
            .child(kit::button::flush_line([
                button("fit", "Fit", "0", Act::Fit).selected(lens.get().scale.is_none()),
                button("actual", "100%", "1", Act::Actual),
                button("out", "Zoom out", "−", Act::Zoom(0.8)).blocked(least),
                button("in", "Zoom in", "+", Act::Zoom(1.25)).blocked(most),
            ]))
            .child(kit::secondary_text(format!("{:.0}%", scale * 100.0)));
        let keys = apply.clone();
        frame = frame.on_key_down(move |event, window, cx| {
            let key = &event.keystroke;
            let (step, zero) = (XXL * 2.0, px(0.0));
            let act = match key.key.as_str() {
                _ if key.modifiers.alt || key.modifiers.control || key.modifiers.platform => return,
                "0" => Act::Fit,
                "1" => Act::Actual,
                "-" => Act::Zoom(0.8),
                "+" | "=" => Act::Zoom(1.25),
                "left" => Act::Pan(point(step, zero)),
                "right" => Act::Pan(point(-step, zero)),
                "up" => Act::Pan(point(zero, step)),
                "down" => Act::Pan(point(zero, -step)),
                _ => return,
            };
            keys(act, window);
            cx.stop_propagation();
        });
        let hold = {
            let lens = lens.clone();
            move |hand| {
                let now = lens.get();
                lens.set(Lens { hand, ..now });
            }
        };
        let (down, held, up, wheel) = (hold.clone(), hold.clone(), hold, apply.clone());
        let picture = div()
            .absolute()
            .left((room.width - shown.width) / 2.0 + pan.x)
            .top((room.height - shown.height) / 2.0 + pan.y)
            .w(shown.width)
            .h(shown.height)
            .child(picture(viewing.path.clone(), ObjectFit::Contain));
        pane.when(scale > fit, |pane| pane.cursor_grab())
            .child(kit::target(picture, FULL_SIZE))
            .on_scroll(move |event, window, cx| {
                let by = f32::from(event.delta.pixel_delta(window.line_height()).y) / 100.0;
                wheel(Act::Zoom(by.clamp(-1.0, 1.0).exp()), window);
                cx.stop_propagation();
            })
            .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                down(Some(event.position));
                cx.stop_propagation();
            })
            .on_mouse_move(move |event, window, _| {
                let hand = lens.get().hand;
                let dragged = event.pressed_button == Some(MouseButton::Left);
                if let Some(from) = hand.filter(|_| dragged) {
                    held(Some(event.position));
                    apply(Act::Pan(event.position - from), window);
                }
            })
            .on_mouse_up(MouseButton::Left, move |_, _, _| up(None))
    } else if loaded.is_none() {
        pane.child(kit::secondary_text("Loading image…"))
    } else {
        pane.child(kit::secondary_text(unreadable(
            &viewing.path,
            "Press Esc, repair the file, then press F5 to try again.",
        )))
    };
    let close = Button::quiet(child("close"), "Close")
        .focus_handle(&viewing.close)
        .icon(icons::CLOSE)
        .key("Esc")
        .on_click(move |_, window, cx| close(window, cx));
    let name = kit::text(Type::Small, c.text, viewing.name.clone())
        .min_w_0()
        .truncate();
    let hint = hint.map(|words| kit::secondary_text(words).flex_none());
    let footer = flex_row().gap(S).justify_between().child(name);
    let frame = frame
        .child(flex_row().justify_between().child(controls).child(close))
        .child(pane)
        .child(footer.children(hint))
        .id(child("frame"))
        .track_focus(&viewing.frame)
        .focus_trap(child("trap"), &viewing.frame);
    let backdrop = v_flex()
        .id(child("backdrop"))
        .w(viewport.width)
        .h(viewport.height)
        .bg(c.rail)
        .occlude();
    #[cfg(test)]
    let backdrop = kit::covered(backdrop);
    let backdrop = backdrop
        .child(kit::find::layer_start())
        .items_center()
        .justify_center()
        .child(frame);
    let over = anchored().position(point(px(0.0), px(0.0))).child(backdrop);
    deferred(over).with_priority(2)
}

/// How a picture stands in its place. A press on it opens it at full size.
#[derive(Clone, Copy, PartialEq)]
pub enum PictureForm {
    /// Whole, in a square of this side.
    Whole(Pixels),
    /// A round portrait of this width.
    Portrait(Pixels),
    /// Cut to the full width at this height.
    Banner(Pixels),
    /// Whole, in the room of its host. A press opens it only if `opens`.
    Framed { opens: bool },
}

pub fn image_preview(
    id: ElementId,
    path: PathBuf,
    name: String,
    form: PictureForm,
) -> impl IntoElement {
    Preview(id, path, name, form)
}

/// A picture whose frame, including its aspect ratio, comes from the document. `opens` is false while
/// a click only selects its host. The element stays, so the second click of a pair can open it.
/// A click with Shift or Ctrl always goes to the host.
pub(crate) fn framed_image(
    id: ElementId,
    path: PathBuf,
    name: String,
    opens: bool,
) -> impl IntoElement {
    Preview(id, path, name, PictureForm::Framed { opens })
}

#[derive(IntoElement)]
struct Preview(ElementId, PathBuf, String, PictureForm);

impl RenderOnce for Preview {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self(id, path, name, form) = self;
        let focus = kit::focus::own_stop(&id, window, cx);
        let kept = window.use_keyed_state(id.clone(), cx, |_, _| None::<Viewing>);
        let shown = |fit| picture(path.clone(), fit).into_any_element();
        let (frame, shown) = match form {
            PictureForm::Whole(side) => {
                (div().size(side).max_w_full(), shown(ObjectFit::ScaleDown))
            }
            PictureForm::Portrait(side) => (
                div().size(side).rounded_full(),
                kit::portrait(Some(&path), &name, side).into_any_element(),
            ),
            PictureForm::Banner(tall) => (
                div()
                    .w_full()
                    .h(tall)
                    .rounded(RADIUS_CONTROL)
                    .overflow_hidden(),
                shown(ObjectFit::Cover),
            ),
            PictureForm::Framed { .. } => (div().size_full(), shown(ObjectFit::Contain)),
        };
        let framed = matches!(form, PictureForm::Framed { .. });
        let preview = frame.id(id.clone()).relative();
        if matches!(form, PictureForm::Framed { opens: false }) {
            // It keeps the first press of a pair.
            let preview = preview.child(shown).on_click(|_, _, _| ());
            return preview.into_any_element();
        }
        let preview = preview
            .cursor_pointer()
            .role(gpui::Role::Button)
            .aria_label(SharedString::from(format!("{name}, open full size")))
            .child(shown);
        let open = kept.read(cx).clone();
        let open = open.filter(|open| open.path == path && open.has_focus(window, cx));
        if open.is_none() {
            kept.update(cx, |kept, _| *kept = None);
        }
        let view = open.map(|open| {
            let (kept, opener) = (kept.clone(), focus.clone());
            let close: OnAct = Rc::new(move |window, cx| {
                kept.update(cx, |kept, _| *kept = None);
                window.focus(&opener, cx);
                window.refresh();
            });
            viewer(id, &open, close, window, cx).into_any_element()
        });
        let preview = preview.children(view);
        let preview = kit::focus::tab_stop(preview, &focus, kit::focus::Ring::Border, window, cx);
        let preview = kit::target_as(preview, name.clone(), Some(gpui::Role::Button));
        let preview = preview.on_click(move |event, window, cx| {
            let held = event.modifiers();
            if framed && (held.shift || held.secondary(cx)) {
                return;
            }
            if framed {
                // The host would take the keyboard back, and the picture would close.
                cx.stop_propagation();
            }
            let open = Viewing::open(path.clone(), name.clone(), focus.clone(), window, cx);
            kept.update(cx, |kept, _| *kept = Some(open));
            window.refresh();
        });
        preview.into_any_element()
    }
}
