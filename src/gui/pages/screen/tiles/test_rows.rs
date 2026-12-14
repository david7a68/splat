//! A tile kind for the tests of the rows contract (`tile::rows`) only: a file's tile of kind
//! `test-rows` shows the rows the test sets ([`set`]), each with the parts it declares. Every
//! press it takes is written down ([`pressed`]). Its state is the test thread's own.
use super::super::tile::{self, Aside, Body, Room, RowAct, RowContent, RowList, RowParts, View};
use crate::gui::theme::Density;
use crate::gui::{SplatRoot, kit};
use gpui::{Context, IntoElement, ParentElement, Styled, Window};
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
    Rc::new(move |_, _, _| PRESSED.with(|pressed| pressed.borrow_mut().push(words.clone())))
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
                .then(|| {
                    controls.link(
                        format!("Open {key}"),
                        None,
                        press(format!("link {key}")),
                        cx,
                    )
                })
                .flatten();
            RowContent {
                name: key.clone(),
                hover: None,
                content: kit::flex_row()
                    .gap(Density::Read.control())
                    .child(kit::body_text(key.clone()))
                    .children(link)
                    .into_any_element(),
                act: press(format!("act {key}")),
                button: parts.act.then(|| tile::RowButton {
                    place: tile::Placement::Beside,
                    label: "Go".into(),
                    icon: None,
                    hint: None,
                    name: format!("Go to {key}"),
                    act: press(format!("go {key}")),
                }),
                asides: (parts.asides > 0)
                    .then(|| Aside {
                        control: tile::AsideControl::Text {
                            label: "Drop",
                            name: format!("Drop: {key}"),
                        },
                        key: Some("delete"),
                        blocked: None,
                        act: press(format!("aside {key}")),
                    })
                    .into_iter()
                    .collect(),
                menu: None,
            }
        },
        window,
        cx,
    ))
}

/// The kind's data owner in the tests, one for each tile (by its id): one kept result at a
/// time, with its Undo.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Owner(String);

crate::design::results::result_scope!(Owner, ());

/// A result the kind's owner keeps: its tile, and the words of what was done.
pub(crate) struct Did(String, String);

impl crate::design::results::Kept for Did {
    type Owner = Owner;
    const ENDS: crate::design::results::Ends =
        crate::design::results::Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> Owner {
        Owner(self.0.clone())
    }
}

/// The kind's owner's kept results, in a plain field of the page's window state
/// (`screen::State::test_rows`).
#[derive(Default)]
pub(crate) struct Kept(crate::design::results::Results<Owner, Did>);

/// The owner of tile `tile` keeps a result of `words` (with its Undo), as a kind's own act
/// would.
pub(crate) fn did(root: &mut SplatRoot, tile: &str, words: &str) {
    root.pages
        .screen
        .test_rows
        .0
        .record(Did(tile.to_owned(), words.to_owned()));
}

/// The footer line of tile `tile`: its owner's kept result, with its Undo.
pub(super) fn footer<'f>(
    root: &SplatRoot,
    tile: &str,
    frame: &'f crate::design::outcome::PaneFrame,
    lines: &mut tile::TileMessages<'f>,
) {
    use crate::design::outcome::{Done, KeptOutcome, Verb};
    if let Some(shown) = root.pages.screen.test_rows.0.get(&Owner(tile.to_owned())) {
        lines.kept(shown.outcome(frame, |did| {
            KeptOutcome::Done(
                Done::new(Verb::Change, format!("“{}”", did.1)).undo(tile::TileAct::Undo),
            )
        }));
    }
}

/// A press of the kind's footer line: its Undo, by its ticket, written down as `undo <words>`.
pub(super) fn footer_press(
    root: &mut SplatRoot,
    press: crate::design::outcome::Press<tile::TileAct>,
) {
    let (tile::TileAct::Undo, Some(ticket)) = (press.id, press.ticket) else {
        return;
    };
    let undone = root
        .pages
        .screen
        .test_rows
        .0
        .undo_by(ticket, |_| Ok::<_, ()>(()));
    if let Ok((did, ())) = undone {
        PRESSED.with(|pressed| pressed.borrow_mut().push(format!("undo {}", did.1)));
    }
}
