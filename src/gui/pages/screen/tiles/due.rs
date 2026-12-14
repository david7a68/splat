//! The Due tile, `Due`: the trackers' Due list (`trackers::view::due_rows`), the notices Trackers
//! shows, in its order. Each notice is one of the contract's rows (`tile::rows`), by its
//! reference (`NoticeRef`): its words, up to two lines, then its proposed changes in muted
//! `Small`. Enter or a press on the row opens that notice in Trackers. Only its `Done` button
//! applies the changes the DM ticked in Trackers. `Dismiss` is inside its row or in the row menu
//! in a narrow tile. Delete does the same while the row has the keyboard. Both go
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
use gpui::{Context, IntoElement, ParentElement, Pixels, Styled, Window};
use std::rc::Rc;
use std::sync::Arc;

/// The words of a Due tile with nothing due.
pub(crate) const NOTHING_DUE: &str = "Nothing is due";

/// A notice's words show on at most this many lines; the rest is in its hover.
const WORD_LINES: usize = 2;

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
    wide: RowList,
    narrow: RowList,
    paused: bool,
    has_details: bool,
    owns_newest: bool,
}

/// A notice's reference as a row's key.
fn row_key(notice: &NoticeRef) -> String {
    match notice {
        NoticeRef::Value { change, at } => format!("value:{change}:{at}"),
        NoticeRef::Day { mark, day } => format!("day:{mark}:{day}"),
    }
}

fn parts(row: &DueRow, narrow: bool) -> RowParts {
    let checks = !row.parts.checks.is_empty();
    let group = row.notice.days.len() > 1;
    RowParts {
        act: true,
        link: checks || !row.parts.rolls.is_empty() || !row.parts.other_results.is_empty(),
        asides: u8::from(group || checks),
        menu: group || (checks && narrow),
    }
}

/// A paused clock adds a warning row. Other notices keep their own stable identities.
fn row_list(rows: &[DueRow], paused: bool, narrow: bool) -> RowList {
    let warning = paused.then(|| {
        (
            "clock".to_owned(),
            RowParts {
                link: true,
                ..RowParts::default()
            },
        )
    });
    RowList::inside(
        warning.into_iter().chain(
            rows.iter()
                .map(|row| (row_key(&row.notice.id), parts(row, narrow))),
        ),
    )
}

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
            let paused = trackers.state.clock_not_read.is_some();
            Arc::new(DueList {
                wide: row_list(&rows, paused, false),
                narrow: row_list(&rows, paused, true),
                paused,
                has_details: paused || rows.iter().any(|row| parts(row, false).link),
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

/// The uniform list holds two lines of text (the summary counts as one)
/// and one link when needed. A short tile can still scroll to every control.
fn row_height(room: &Room, has_details: bool) -> (Pixels, usize) {
    let fixed = S + if has_details {
        crate::gui::theme::Density::Read.control()
    } else {
        gpui::px(0.)
    };
    let line = Type::Body.line_px();
    let lines = if room.body_height >= fixed + line * WORD_LINES as f32 {
        WORD_LINES
    } else {
        1
    };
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
            next: Some(super::TRACKERS_REPAIR.into()),
        });
    }
    let list = list(root, &room.key, cx);
    if list.rows.is_empty() && !list.paused {
        return View::body(Body::Empty {
            words: NOTHING_DUE.into(),
            action: None,
        });
    }
    let narrow = room.narrow();
    let rows = if narrow {
        list.narrow.clone()
    } else {
        list.wide.clone()
    };
    // Each press carries the owner the rows were drawn for (`trackers::view::Asker`).
    let from = root.app.trackers.asker(super::asked_in(&room.key));
    let revision = root.app.trackers.revision();
    let (height, lines) = row_height(room, list.has_details);
    View::body(tile::rows(
        root,
        room,
        rows,
        height,
        move |root, at, controls, _, cx| {
            let Some(index) = at.checked_sub(usize::from(list.paused)) else {
                let open: tile::RowAct = Rc::new(move |root, _, cx| {
                    crate::gui::pages::trackers::show(root, None);
                    cx.notify();
                });
                return RowContent {
                    name: "Day notices paused".into(),
                    hover: root.app.trackers.state.clock_not_read.clone(),
                    content: kit::v_flex()
                        .w_full()
                        .child(kit::body_text("Day notices paused"))
                        .children(controls.link("Open Trackers", None, open.clone(), cx))
                        .into_any_element(),
                    act: open,
                    button: None,
                    menu: None,
                    asides: Vec::new(),
                };
            };
            row(
                &root.app.trackers,
                &list.rows[index],
                &from,
                controls,
                revision,
                (narrow, lines),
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
    due: &DueRow,
    from: &Asker,
    controls: &RowControls,
    revision: Revision,
    (narrow, lines): (bool, usize),
    cx: &mut Context<SplatRoot>,
) -> RowContent {
    let c = colors();
    let controls_shown = parts(due, narrow);
    let parts = &due.parts;
    // Ticks can change without a new ledger revision. Read them when drawing
    // the visible row, just as Done does when pressed.
    let mut selected = Vec::new();
    for (change, tick) in parts.checks.iter().zip(&parts.ticks) {
        if trackers.ticked(tick) {
            selected.push(change.as_str());
        }
    }
    // In a short tile keep the notice and its link whole. The link opens
    // the complete changes and lets the DM adjust them before pressing Done.
    let changes = if parts.checks.is_empty() || lines < 2 {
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
    let read = controls_shown
        .link
        .then(|| controls.link("Open in Trackers", None, open.clone(), cx))
        .flatten();
    let content = kit::v_flex()
        .min_w_0()
        .w_full()
        .child(kit::text::lines(
            Type::Body,
            c.text,
            parts.words.clone(),
            lines.saturating_sub(usize::from(changes.is_some())).max(1),
        ))
        .when_some(changes, |content, changes| {
            content.child(kit::text::one_line(Type::Small, c.muted, changes))
        })
        .children(read);
    let (done, ticks) = (due.notice.clone(), parts.ticks.clone());
    let dismissed = due.notice.clone();
    let (done_in, dismissed_in) = (from.clone(), from.clone());
    let dismiss: tile::RowAct = Rc::new(move |root, _, cx| {
        root.app
            .trackers
            .press_dismiss(&dismissed, dismissed_in.clone());
        cx.notify();
    });
    let checks = !parts.checks.is_empty();
    let menu = controls_shown.menu.then(|| {
        let mut choices = Vec::new();
        if checks {
            choices.push(tile::MenuChoice {
                label: "Dismiss".to_owned(),
                blocked: None,
                rule_before: false,
                act: dismiss.clone(),
            });
        }
        if due.notice.days.len() > 1 {
            let (all, by) = (due.notice.clone(), from.clone());
            choices.push(tile::MenuChoice {
                label: "Dismiss all".to_owned(),
                blocked: None,
                rule_before: false,
                act: Rc::new(move |root, _, cx| {
                    root.app.trackers.press_in_view(
                        crate::trackers::view::Act::DismissAll(all.clone()),
                        by.clone(),
                    );
                    cx.notify();
                }),
            });
        }
        tile::RowMenu { choices }
    });
    let asides = (controls_shown.asides > 0)
        .then(|| Aside {
            label: if menu.is_some() { "" } else { "Dismiss" },
            icon: menu.is_some().then_some(crate::gui::icons::EXPAND),
            name: if menu.is_some() {
                format!("More actions for {}", parts.short)
            } else {
                format!("Dismiss {} without applying changes", parts.short)
            },
            key: checks.then_some("delete"),
            blocked: None,
            act: dismiss,
        })
        .into_iter()
        .collect();
    RowContent {
        name: format!("Read notice: {}", parts.short),
        hover: Some(parts.words.clone()),
        content: content.into_any_element(),
        act: open,
        button: Some(tile::RowButton {
            label: parts.finish.clone().into(),
            icon: None,
            hint: None,
            name: parts.done_name.clone(),
            act: Rc::new(move |root, _, cx| {
                root.app.trackers.press_done(&done, &ticks, done_in.clone());
                cx.notify();
            }),
        }),
        menu,
        asides,
    }
}

use gpui::prelude::FluentBuilder as _;
