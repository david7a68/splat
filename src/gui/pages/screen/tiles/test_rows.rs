//! A tile kind for the tests of the rows: a file's tile of kind `test-rows` shows the rows
//! that the test sets, and keeps every press on them.
use super::super::tile::{self, Aside, Room, RowAct, RowButton, RowContent, View};
use crate::gui::theme::Density;
use crate::gui::{SplatRoot, kit};
use gpui::{Context, ParentElement, Styled, Window};
use std::cell::RefCell;
use std::rc::Rc;

/// The parts that a test row draws.
#[derive(Clone, Copy, Default)]
pub(crate) struct Parts {
    pub act: bool,
    pub link: bool,
    pub aside: bool,
}

thread_local! {
    static ROWS: RefCell<Vec<(String, Parts)>> = const { RefCell::new(Vec::new()) };
    static PRESSED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn is(raw: &serde_json::Map<String, serde_json::Value>) -> bool {
    raw.get("kind").is_some_and(|kind| kind == "test-rows")
}

pub(crate) fn set(rows: &[(&str, Parts)]) {
    let rows = rows
        .iter()
        .map(|(key, parts)| (key.to_string(), *parts))
        .collect();
    ROWS.with(|now| *now.borrow_mut() = rows);
}

/// Every press since the last call, in order (`act a`, `link a`, `go a`, `aside a`).
pub(crate) fn pressed() -> Vec<String> {
    PRESSED.with(|pressed| std::mem::take(&mut *pressed.borrow_mut()))
}

fn press(words: String) -> RowAct {
    Rc::new(move |_, _, _| PRESSED.with(|pressed| pressed.borrow_mut().push(words.clone())))
}

pub(super) fn view(
    root: &mut SplatRoot,
    room: &Room,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> View {
    let rows = ROWS.with(|now| now.borrow().clone());
    if rows.is_empty() {
        return View::empty("No rows", None);
    }
    let items = rows
        .iter()
        .map(|(key, _)| (key.clone(), Density::Read.row()))
        .collect();
    let row = |_: &mut SplatRoot,
               at: usize,
               controls: &tile::RowControls,
               _: &mut Window,
               cx: &mut Context<SplatRoot>| {
        let (key, parts) = &rows[at];
        let link = press(format!("link {key}"));
        let link = parts
            .link
            .then(|| controls.link(format!("Open {key}"), None, link, cx));
        let words = kit::flex_row().gap(Density::Read.control());
        let words = words
            .child(kit::body_text(key.clone()))
            .children(link.flatten());
        RowContent {
            button: parts.act.then(|| RowButton {
                below: false,
                link: None,
                label: "Go".into(),
                icon: None,
                hint: None,
                name: format!("Go to {key}"),
                act: press(format!("go {key}")),
            }),
            asides: Vec::from_iter(parts.aside.then(|| Aside {
                icon: None,
                label: "Drop",
                name: format!("Drop: {key}"),
                key: Some("delete"),
                blocked: None,
                act: press(format!("aside {key}")),
            })),
            ..RowContent::new(key.clone(), words, press(format!("act {key}")))
        }
    };
    View::body(tile::rows(root, room, items, None, row, window, cx))
}
