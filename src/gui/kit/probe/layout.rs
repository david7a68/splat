use gpui::{Bounds, Pixels, TextAlign, TextLayout, Window, px};
use std::cell::{Cell, RefCell};
use std::sync::Mutex;

#[derive(serde::Serialize)]
pub(crate) struct Finding {
    kind: &'static str,
    pub(crate) name: String,
    bounds: [f32; 4],
    room: [f32; 4],
}

thread_local! {
    static REVIEW: RefCell<Option<Vec<Finding>>> = const { RefCell::new(None) };
    static MENU: Cell<Option<Bounds<Pixels>>> = const { Cell::new(None) };
    static WORDS: RefCell<Option<Vec<Drawn>>> = const { RefCell::new(None) };
}

type Drawn = (String, Bounds<Pixels>);

/// The words of each label that `draw` paints in view, as they are drawn: cut words end with `…`.
pub(crate) fn drawn_words(draw: impl FnOnce()) -> Vec<Drawn> {
    WORDS.set(Some(Vec::new()));
    draw();
    WORDS.take().unwrap_or_default()
}

pub(crate) fn begin() {
    REVIEW.set(Some(Vec::new()));
}

#[track_caller]
pub(crate) fn reserve(name: &str) {
    static NAMES: std::sync::LazyLock<Mutex<std::collections::HashSet<String>>> =
        std::sync::LazyLock::new(Mutex::default);
    let first = NAMES.lock().unwrap().insert(name.to_owned());
    assert!(first, "duplicate capture {name:?}");
}

pub(crate) fn take() -> Vec<Finding> {
    REVIEW.take().expect("capture started")
}

pub(crate) fn clear() {
    MENU.set(None);
    REVIEW.with_borrow_mut(|review| review.iter_mut().for_each(Vec::clear));
}

fn rect(bounds: Bounds<Pixels>) -> [f32; 4] {
    [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()].map(f32::from)
}

pub(crate) fn overflow(bounds: Bounds<Pixels>, room: Bounds<Pixels>) -> [f32; 4] {
    [
        room.left() - bounds.left(),
        room.top() - bounds.top(),
        bounds.right() - room.right(),
        bounds.bottom() - room.bottom(),
    ]
    .map(|n| f32::from(n).max(0.))
}

pub(crate) fn unclipped(bounds: Bounds<Pixels>, room: Bounds<Pixels>) -> bool {
    !bounds.is_empty() && overflow(bounds, room) == [0.; 4]
}

pub(crate) fn menu_bounds() -> Option<Bounds<Pixels>> {
    MENU.get()
}

pub(crate) fn menu(id: &gpui::ElementId, bounds: Bounds<Pixels>, room: Bounds<Pixels>) {
    MENU.set(Some(bounds));
    REVIEW.with_borrow_mut(|review| {
        if let Some(issues) = review
            && overflow(bounds, room).into_iter().any(|n| n > 1.)
        {
            issues.push(Finding {
                kind: "menu",
                name: format!("{id:?}"),
                bounds: rect(bounds),
                room: rect(room),
            });
        }
    });
}

pub(crate) fn label(layout: &TextLayout, window: &Window) {
    WORDS.with_borrow_mut(|words| {
        let seen = layout.bounds().intersects(&window.content_mask().bounds);
        if let Some(words) = words.as_mut().filter(|_| seen) {
            let read = super::as_read(layout.text().into());
            words.push((read.into(), layout.bounds()));
        }
    });
    REVIEW.with_borrow_mut(|review| {
        let Some(issues) = review else { return };
        let room = window.content_mask().bounds;
        let mut bounds = layout.bounds();
        if !bounds.intersects(&room) {
            return;
        }
        let lines = layout.line_layouts();
        let [line] = &lines[..] else { return };
        if !line.wrap_boundaries.is_empty() {
            return;
        }
        let width = line.unwrapped_layout.width;
        let spare = bounds.size.width - width;
        bounds.origin.x += match window.text_style().text_align {
            TextAlign::Left => px(0.),
            TextAlign::Center => spare / 2.,
            TextAlign::Right => spare,
        };
        bounds.size.width = width;
        let [left, _, right, _] = overflow(bounds, room);
        if bounds.intersects(&room) && left.max(right) > 1. {
            issues.push(Finding {
                kind: "label",
                name: super::as_read(layout.text().into())
                    .chars()
                    .take(80)
                    .collect(),
                bounds: rect(bounds),
                room: rect(room),
            });
        }
    });
}
