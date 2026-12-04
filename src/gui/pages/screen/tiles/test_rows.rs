//! A tile kind for the tests of the rows contract (`tile::rows`) only: a file's tile of kind
//! `test-rows` shows the rows the test sets ([`set`]), each with the parts it declares. Every
//! press it takes is written down ([`pressed`]). Its state is the test thread's own.
use super::super::tile::{self, Aside, Body, Room, RowAct, RowContent, RowList, RowParts, View};
use crate::gui::theme::{Density, Type, colors};
use crate::gui::{SplatRoot, kit};
use gpui::{Context, IntoElement, ParentElement, Styled, Window, div};
use std::cell::RefCell;
use std::rc::Rc;

/// The tile's `kind` in the file.
pub(crate) const WORD: &str = "test-rows";

thread_local! {
    /// The rows the test set, each item's key with its parts, and the list made from them.
    static ROWS: RefCell<(Vec<(String, RowParts)>, RowList)> =
        RefCell::new((Vec::new(), RowList::new(Vec::<(String, RowParts)>::new())));
    static PRESSED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// The rows the tile shows from now: a new list, as a kind makes one at a change.
pub(crate) fn set(rows: &[(&str, RowParts)]) {
    let rows: Vec<(String, RowParts)> = rows
        .iter()
        .map(|(key, parts)| (key.to_string(), *parts))
        .collect();
    let list = RowList::new(rows.iter().map(|(key, parts)| (key.clone(), *parts)));
    ROWS.with(|now| *now.borrow_mut() = (rows, list));
}

/// Every press the tile took since the last call, in order (`act a`, `link a`, `aside a`).
pub(crate) fn pressed() -> Vec<String> {
    PRESSED.with(|pressed| std::mem::take(&mut *pressed.borrow_mut()))
}

fn press(words: String) -> RowAct {
    Rc::new(move |_, _| PRESSED.with(|pressed| pressed.borrow_mut().push(words.clone())))
}

pub(super) fn view(
    root: &mut SplatRoot,
    room: &Room,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> View {
    let (rows, list) = ROWS.with(|now| now.borrow().clone());
    if rows.is_empty() {
        return View::body(Body::Empty {
            words: "No rows".into(),
            action: None,
        });
    }
    View::body(tile::rows(
        root,
        room,
        list,
        Density::Read.row(),
        move |_, at, controls, _, cx| {
            let (key, parts) = rows[at].clone();
            let link = parts
                .link
                .then(|| controls.link(format!("Open {key}"), press(format!("link {key}")), cx))
                .flatten();
            RowContent {
                name: key.clone(),
                hover: None,
                content: div()
                    .flex()
                    .flex_row()
                    .gap(Density::Read.control())
                    .child(kit::text(Type::Body, colors().text, key.clone()))
                    .children(link)
                    .into_any_element(),
                act: press(format!("act {key}")),
                act_words: parts.act.then(|| "Go".into()),
                aside: parts.aside.then(|| Aside {
                    label: "Drop",
                    name: format!("Drop: {key}"),
                    key: "delete",
                    act: press(format!("aside {key}")),
                }),
            }
        },
        window,
        cx,
    ))
}
