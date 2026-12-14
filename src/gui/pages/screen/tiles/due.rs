//! The Due tile, `Due`: the trackers' Due list (`trackers::view::due_rows`), the notices Trackers
//! shows, in its order. Each notice is one of the contract's rows (`tile::rows`), by its
//! reference (`NoticeRef`): its words, up to three lines, then its proposed changes in muted
//! `Small`. Enter or a press on the row opens that notice in Trackers. Only its `Done` button
//! applies the changes the DM ticked in Trackers. `Dismiss` is the row's second act
//! (`tile::Aside`), outside the row's ring, and Delete while the row has the keyboard. Both go
//! through the trackers' own presses (`Trackers::press_done`, `press_dismiss`), so their result
//! and its Undo are the trackers' one kept result, in the shared footer while the newest act is
//! on a notice (`super::trackers_footer`). With nothing due: `Nothing is due`.
//!
//! **Cost.** The list, its rows' identities and the result's owner are worked out once for each
//! trackers revision (`Kept`); a frame with no change works out nothing, and only the rows in
//! view are built.
use super::super::tile::{
    self, Aside, Body, Room, RowContent, RowControls, RowList, RowParts, View,
};
use crate::design::memo::{Memo, Revision};
use crate::gui::theme::TypeFace;
use crate::gui::theme::{S, Type, colors};
use crate::gui::{SplatRoot, kit};
use crate::trackers::ledger::NoticeRef;
use crate::trackers::view::{ActOn, Asker, DueRow};
use gpui::{Context, IntoElement, ParentElement, Pixels, Styled, Window, div};
use std::rc::Rc;
use std::sync::Arc;

/// The words of a Due tile with nothing due.
pub(crate) const NOTHING_DUE: &str = "Nothing is due";

/// A notice's words show on at most this many lines; the rest is in its hover.
const WORD_LINES: usize = 3;

crate::view_state! {
    /// What the Due tile keeps from frame to frame: the Due list, by the trackers' revision.
    #[derive(Default)]
    pub(crate) struct Kept {
        list: Memo<Revision, Arc<DueList>>,
    }
}

/// The Due list as it resolves, by revision.
impl super::super::ViewState for Memo<Revision, Arc<DueList>> {}

/// The Due list as the tile shows it: its rows, the contract's list of them (each by its
/// notice's reference, with an act and a second act), and whether the trackers' newest act is on a notice (then its result is in this tile).
pub(crate) struct DueList {
    rows: Vec<DueRow>,
    list: RowList,
    has_changes: bool,
    owns_newest: bool,
}

/// A notice's reference as a row's key.
fn row_key(notice: &NoticeRef) -> String {
    match notice {
        NoticeRef::Value { change, at } => format!("value:{change}:{at}"),
        NoticeRef::Day { mark, day } => format!("day:{mark}:{day}"),
    }
}

/// Each notice opens for reading. Done and Dismiss are separate controls.
const PARTS: RowParts = RowParts {
    act: true,
    link: true,
    asides: 1,
    menu: false,
};

/// The Due list, from the tile's kept work while the trackers did not change.
fn list(
    root: &mut SplatRoot,
    key: &crate::screen::TabKey,
    cx: &mut Context<SplatRoot>,
) -> Arc<DueList> {
    let revision = root.app.trackers.revision();
    let trackers = &root.app.trackers;
    root.pages
        .screen
        .tab(key, cx)
        .kind
        .due
        .list
        .get_or(revision, || {
            let rows = crate::trackers::view::due_rows(trackers);
            Arc::new(DueList {
                list: RowList::new(rows.iter().map(|row| (row_key(&row.notice.id), PARTS))),
                has_changes: rows.iter().any(|row| !row.parts.checks.is_empty()),
                rows,
                owns_newest: trackers.newest_on() == Some(ActOn::Notice),
            })
        })
        .clone()
}

/// Whether the trackers' newest act is on a notice of the Due list.
pub(super) fn owns_newest(
    root: &mut SplatRoot,
    key: &crate::screen::TabKey,
    cx: &mut Context<SplatRoot>,
) -> bool {
    list(root, key, cx).owns_newest
}

/// Fit as much of the message as possible above its actions. A very short
/// tile keeps one line of text and can scroll to its last control.
fn row_height(room: &Room, has_changes: bool) -> (Pixels, usize) {
    let mut fixed = S + crate::gui::theme::Density::Read.control();
    if has_changes {
        fixed += Type::Small.line_px();
    }
    let available = room.body_height - fixed - room.aside_height().unwrap_or_default();
    let line = Type::Body.line_px();
    let lines = (1..=WORD_LINES)
        .rev()
        .find(|&lines| line * lines as f32 <= available)
        .unwrap_or(1);
    (fixed + line * lines as f32, lines)
}

/// The tile.
pub(super) fn view(
    root: &mut SplatRoot,
    room: &Room,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> View {
    if let Some(fault) = super::trackers_fault(&root.app.trackers) {
        return View::body(Body::Missing {
            words: fault,
            next: None,
        });
    }
    let list = list(root, &room.key, cx);
    if list.rows.is_empty() {
        return View::body(Body::Empty {
            words: NOTHING_DUE.into(),
            action: None,
        });
    }
    let rows = list.list.clone();
    // Each press carries the owner the rows were drawn for (`trackers::view::Asker`).
    let from = root.app.trackers.asker(super::asked_in(&room.key));
    let revision = root.app.trackers.revision();
    let (height, lines) = row_height(room, list.has_changes);
    View::body(tile::rows(
        root,
        room,
        rows,
        height,
        move |root, at, controls, _, cx| {
            row(
                &root.app.trackers,
                list.rows.get(at),
                &from,
                controls,
                revision,
                lines,
                cx,
            )
        },
        window,
        cx,
    ))
}

/// The row and its link open the same notice with its rolls and checks.
fn row(
    trackers: &crate::trackers::Trackers,
    due: Option<&DueRow>,
    from: &Asker,
    controls: &RowControls,
    revision: Revision,
    lines: usize,
    cx: &mut Context<SplatRoot>,
) -> RowContent {
    let c = colors();
    let Some(due) = due else {
        return RowContent {
            name: String::new(),
            hover: None,
            content: div().into_any_element(),
            act: Rc::new(|_, _, _| {}),
            button: None,
            asides: Vec::new(),
            menu: None,
        };
    };
    let parts = &due.parts;
    // Ticks can change without a new ledger revision. Read them when drawing
    // the visible row, just as Done does when pressed.
    let mut selected = Vec::new();
    for (change, tick) in parts.checks.iter().zip(&parts.ticks) {
        if trackers.ticked(tick) {
            selected.push(change.as_str());
        }
    }
    let changes = if parts.checks.is_empty() {
        None
    } else if selected.is_empty() {
        Some("Done applies no changes".to_owned())
    } else {
        Some(format!("Done applies {}", selected.join(" · ")))
    };
    let notice = due.notice.id.clone();
    let open: tile::RowAct = Rc::new(move |root, _, cx| {
        if root.app.trackers.revision() == revision {
            crate::gui::pages::trackers::show(root, Some(notice.clone()));
            cx.notify();
        }
    });
    let read = controls.link("Read notice", None, open.clone(), cx);
    let content = kit::v_flex()
        .min_w_0()
        .w_full()
        .child(kit::text::lines(
            Type::Body,
            c.text,
            parts.words.clone(),
            lines,
        ))
        .when_some(changes, |content, changes| {
            content.child(kit::text::one_line(Type::Small, c.muted, changes))
        })
        .children(read);
    let (done, ticks) = (due.notice.clone(), parts.ticks.clone());
    let dismissed = due.notice.clone();
    let (done_in, dismissed_in) = (from.clone(), from.clone());
    RowContent {
        name: format!("Read notice: {}", parts.short),
        hover: Some(parts.words.clone()),
        content: content.into_any_element(),
        act: open,
        button: Some(tile::RowButton {
            label: parts.finish.clone().into(),
            name: parts.done_name.clone(),
            act: Rc::new(move |root, _, cx| {
                root.app.trackers.press_done(&done, &ticks, done_in.clone());
                cx.notify();
            }),
        }),
        menu: None,
        asides: vec![Aside {
            label: "Dismiss",
            icon: None,
            name: format!("Dismiss: {}", parts.short),
            key: Some("delete"),
            blocked: None,
            act: Rc::new(move |root, _, cx| {
                root.app
                    .trackers
                    .press_dismiss(&dismissed, dismissed_in.clone());
                cx.notify();
            }),
        }],
    }
}

use gpui::prelude::FluentBuilder as _;
