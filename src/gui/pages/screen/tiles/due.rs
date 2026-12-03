//! The Due tile, `Due`: the trackers' Due list (`trackers::view::due_rows`), the notices Trackers
//! shows, in its order. Each notice is one of the contract's rows (`tile::rows`): its words, then
//! its proposed changes in muted `Small`. Enter and a press on the row are `Done`, with the
//! changes as the DM ticked them on Trackers; `Dismiss` is the row's second act (`tile::Aside`),
//! a quiet button that Tab reaches, and Delete while the row has the keyboard. Both go through the
//! trackers' own presses (`Trackers::press_done`, `press_dismiss`), so their result and its Undo
//! are the trackers' one kept result, in this tile's footer (`super::trackers_footer`). With
//! nothing due: `Nothing is due`.
//!
//! **Cost.** The list is worked out once for each trackers revision (`Kept`); a frame with no
//! change works out nothing, and only the rows in view are built.
use super::super::tile::{self, Aside, Body, Room, RowContent, View};
use crate::design::memo::{Memo, Revision};
use crate::gui::theme::{Density, Type, colors};
use crate::gui::{SplatRoot, kit};
use crate::trackers::view::DueRow;
use gpui::{Context, IntoElement, ParentElement, Styled, div};
use std::rc::Rc;
use std::sync::Arc;

/// The words of a Due tile with nothing due.
pub(crate) const NOTHING_DUE: &str = "Nothing is due";

/// What the Due tile keeps from frame to frame: the Due list, by the trackers' revision.
#[derive(Default)]
pub(crate) struct Kept {
    rows: Memo<Revision, Arc<Vec<DueRow>>>,
}

/// The tile.
pub(super) fn view(root: &mut SplatRoot, room: &Room, cx: &mut Context<SplatRoot>) -> View {
    if let Some(fault) = super::trackers_fault(&root.app.trackers) {
        return View::body(Body::Missing(fault));
    }
    let revision = root.app.trackers.revision();
    let state = root.pages.screen.tile(&room.key, cx);
    let trackers = &root.app.trackers;
    let rows = state
        .kind
        .due
        .rows
        .get_or(revision, || {
            Arc::new(crate::trackers::view::due_rows(trackers))
        })
        .clone();
    if rows.is_empty() {
        return View::body(Body::Empty {
            words: NOTHING_DUE.into(),
            action: None,
        });
    }
    let count = rows.len();
    View::body(tile::rows(
        root,
        &room.key,
        count,
        Density::Glance.row(),
        move |_, at, _, _| row(&rows, at),
        cx,
    ))
}

/// One notice: its words over its proposed changes, `Done` as the row's act and `Dismiss` as its
/// second.
fn row(rows: &[DueRow], at: usize) -> RowContent {
    let c = colors();
    let Some(due) = rows.get(at) else {
        return RowContent {
            name: String::new(),
            hover: None,
            content: div().into_any_element(),
            act: Rc::new(|_, _| {}),
            aside: None,
        };
    };
    let parts = &due.parts;
    let changes = parts.checks.join(" · ");
    let content = div()
        .flex()
        .flex_col()
        .min_w_0()
        .w_full()
        .child(kit::text::one_line(Type::Body, c.text, parts.words.clone()))
        .when(!changes.is_empty(), |content| {
            content.child(kit::text::one_line(Type::Small, c.muted, changes))
        });
    let (done, ticks) = (due.notice.clone(), parts.ticks.clone());
    let dismissed = due.notice.clone();
    RowContent {
        name: parts.done_name.clone(),
        hover: Some(parts.words.clone()),
        content: content.into_any_element(),
        act: Rc::new(move |root, cx| {
            root.app.trackers.press_done(&done, &ticks);
            cx.notify();
        }),
        aside: Some(Aside {
            label: "Dismiss",
            name: format!("Dismiss: {}", parts.short),
            key: "delete",
            act: Rc::new(move |root, cx| {
                root.app.trackers.press_dismiss(&dismissed);
                cx.notify();
            }),
        }),
    }
}

use gpui::prelude::FluentBuilder as _;
