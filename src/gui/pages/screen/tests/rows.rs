//! A tile kind for the tests of the rows: a file's tile of kind `test-rows` shows the rows
//! that the test sets, and keeps every press on them.
use super::super::tile::{Control, Room, RowAct, RowContent, View};
use crate::gui::kit;
use crate::gui::theme::Density;
use gpui::{ParentElement, Styled};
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
    /// The rows whose id and height were worked out.
    pub(crate) static PLACED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static PRESSED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

pub(in crate::gui::pages::screen) fn is(raw: &serde_json::Map<String, serde_json::Value>) -> bool {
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

pub(in crate::gui::pages::screen) fn view(room: &mut Room) -> View {
    let rows = ROWS.with(|now| now.borrow().clone());
    if rows.is_empty() {
        return View::empty("No rows", None);
    }
    let row = |(key, _): &(String, Parts)| (key.clone(), Density::Read.row());
    let items = |_: &Room| rows.iter().map(row).collect();
    View::body(room.rows(None, items, None, |room, at, controls| {
        let (key, parts) = &rows[at];
        let act = |words: &str| press(format!("{words} {key}"));
        let link = parts
            .link
            .then(|| controls.link(format!("Open {key}"), None, act("link"), room));
        let words = kit::flex_row().gap(Density::Read.control());
        let words = words
            .child(kit::body_text(key.clone()))
            .children(link.flatten());
        let drop = || Control {
            key: Some("delete"),
            ..Control::new("Drop", format!("Drop: {key}"), act("aside"))
        };
        RowContent {
            button: parts
                .act
                .then(|| Control::new("Go", format!("Go to {key}"), act("go"))),
            asides: Vec::from_iter(parts.aside.then(drop)),
            ..RowContent::new(key.clone(), words, act("act"))
        }
    }))
}
