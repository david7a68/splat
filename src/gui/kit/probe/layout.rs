//! Review the same frame as the PNG. Only collect findings while preparing a capture.
//! A clipped label or a popup outside its room gets a closer look during review.
use gpui::{Bounds, Pixels, TextAlign, TextLayout, Window, px};
use std::cell::{Cell, RefCell};
use std::io::Write;
use std::sync::{Mutex, OnceLock};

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
}

pub(crate) fn begin() {
    REVIEW.set(Some(Vec::new()));
}

/// One shared output directory per test process. Reject the second writer before
/// it opens the first test's PNG, even when the tests run on different threads.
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
    REVIEW.with_borrow_mut(|review| {
        if let Some(issues) = review {
            issues.clear();
        }
    });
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

/// The open menu's whole frame, including its border and padding.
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

/// Compare the width GPUI actually shaped (including an ellipsis) with the mask.
/// A vertical scroll may show part of a row, so check horizontal edges only.
pub(crate) fn label(layout: &TextLayout, window: &Window) {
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
                name: layout.text().chars().take(80).collect(),
                bounds: rect(bounds),
                room: rect(room),
            });
        }
    });
}

#[allow(
    clippy::disallowed_methods,
    reason = "a review report beside the test captures"
)]
pub(crate) fn finish(path: &std::path::Path) {
    static FILE: OnceLock<Mutex<std::fs::File>> = OnceLock::new();
    let file = FILE.get_or_init(|| {
        Mutex::new(
            std::fs::File::create(path.with_file_name("captures.jsonl"))
                .expect("create the capture report"),
        )
    });
    let row = serde_json::json!({
        "capture": path.file_name().unwrap().to_str().unwrap(),
        "test": std::thread::current().name(),
        "findings": take()
    });
    writeln!(file.lock().unwrap(), "{row}").expect("write the capture report");
}
