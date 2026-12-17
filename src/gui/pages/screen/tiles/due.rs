//! The Due tile, `Due`: the trackers' Due list (`trackers::view::due_rows`), the notices Trackers
//! shows, in its order. Each notice is one of the contract's rows (`tile::rows`), by its
//! reference (`NoticeRef`): its words, wrapped to the available height, then its proposed changes in muted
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
use crate::gui::theme::{Density, S, Type, XS, colors};
use crate::gui::{SplatRoot, kit};
use crate::trackers::ledger::NoticeRef;
use crate::trackers::view::{Asker, DueRow};
use gpui::{Context, IntoElement, ParentElement, Pixels, Styled, Window, px};
use std::rc::Rc;
use std::sync::Arc;

/// The words of a Due tile with nothing due.
pub(crate) const NOTHING_DUE: &str = "Nothing is due";

crate::view_state! {
    /// What the Due tile keeps from frame to frame: the Due list, by the trackers' revision.
    #[derive(Default)]
    pub(crate) struct Kept {
        list: Memo<Revision, Arc<DueList>>,
    }
}

/// The Due list as it resolves, by revision and available room.
impl super::super::ViewState for Memo<Revision, Arc<DueList>> {}

/// The Due list as the tile shows it: its rows, the contract's list of them (each by its
/// notice's reference, with an act and a second act), and their measured heights.
pub(crate) struct DueList {
    rows: Vec<DueRow>,
    room: (Pixels, Pixels),
    list: RowList,
    layouts: Vec<Layout>,
    warning: Option<&'static str>,
    owns_newest: bool,
}

pub(super) fn owns_newest(
    root: &mut SplatRoot,
    key: &crate::screen::TabKey,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let trackers = &root.app.trackers;
    root.pages
        .screen
        .tab(key, cx)
        .kind
        .due
        .list
        .get(trackers.revision())
        .map_or_else(
            || trackers.newest_on() == Some(crate::trackers::view::ActOn::Notice),
            |list| list.owns_newest,
        )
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
        link: true,
        asides: u8::from(group || checks),
        menu: group || (checks && narrow),
    }
}

/// A paused clock adds a warning row. Measure each notice only when its
/// available room or the ledger changes. Checkbox state cannot move a row.
fn list(
    root: &mut SplatRoot,
    room: &Room,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Arc<DueList> {
    let trackers = &root.app.trackers;
    let revision = trackers.revision();
    let memo = &mut root.pages.screen.tab(&room.key, cx).kind.due.list;
    let size = (room.content_width(), room.body_height);
    if memo.get(revision).is_some_and(|list| list.room != size) {
        memo.forget();
    }
    memo.get_or(revision, || {
        let rows = crate::trackers::view::due_rows(trackers);
        let warning = match (
            trackers.state.clock_not_read.is_some(),
            trackers.due_incomplete(),
        ) {
            (false, false) => None,
            (true, false) => Some("Day notices paused"),
            (false, true) => Some("Some notices may be missing"),
            (true, true) => Some("Check rules and day count"),
        };
        let alert = warning.map(|_| {
            (
                "clock".to_owned(),
                RowParts {
                    link: true,
                    ..RowParts::default()
                },
                S + Density::Read.control() + Type::Body.line_px(),
            )
        });
        let layouts = rows
            .iter()
            .map(|row| Layout::fit(room, row, window))
            .collect::<Vec<_>>();
        let list = RowList::inside(alert.into_iter().chain(rows.iter().zip(&layouts).map(
            |(row, layout)| {
                (
                    row_key(&row.notice.id),
                    parts(row, layout.below),
                    layout.height(),
                )
            },
        )));
        let owns_newest = trackers.newest_on() == Some(crate::trackers::view::ActOn::Notice);
        Arc::new(DueList {
            rows,
            room: size,
            list,
            layouts,
            warning,
            owns_newest,
        })
    })
    .clone()
}

/// Leave room for the action, link and any proposed changes. A notice
/// longer than the tile still has its own controls in view.
#[derive(Clone, Copy)]
struct Layout {
    below: bool,
    width: Pixels,
    free: Pixels,
    aside: Pixels,
    lines: usize,
    summary: bool,
}

fn control(window: &Window, label: &str) -> Pixels {
    kit::Button::quiet("measure", label.to_owned())
        .density(Density::Read)
        .width(window)
}

impl Layout {
    fn height(self) -> Pixels {
        S + Density::Read.control()
            + Type::Body.line_px() * self.lines as f32
            + if self.summary {
                Type::Small.line_px()
            } else {
                px(0.)
            }
    }

    fn fit(room: &Room, due: &DueRow, window: &Window) -> Self {
        let below = room.narrow();
        let shown = parts(due, below);
        let width = room.content_width() - S * 2.0 - XS;
        let aside = if shown.menu {
            kit::IconButton::SIZE + XS
        } else if shown.asides > 0 {
            control(window, "Dismiss") + crate::gui::theme::L
        } else {
            px(0.)
        };
        let free = if below {
            width
        } else {
            width - control(window, &due.parts.finish).max(control(window, "Review")) - aside
        };
        let ty = Type::Body;
        let words = &due.parts.words;
        let run = gpui::TextRun {
            len: words.len(),
            font: ty.font(),
            color: colors().text,
            ..Default::default()
        };
        let wrapped = kit::measure::lines(words, ty, &[run], free, window);
        let mut layout = Self {
            below,
            width,
            free,
            aside,
            lines: 1,
            summary: false,
        };
        layout.summary = !due.parts.checks.is_empty()
            && room.body_height >= layout.height() + Type::Small.line_px();
        let spare = (room.body_height - layout.height()).max(px(0.));
        let available = 1 + (f32::from(spare) / f32::from(ty.line_px())) as usize;
        layout.lines = wrapped.min(available);
        layout
    }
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
    let list = list(root, room, window, cx);
    if list.rows.is_empty() && list.warning.is_none() {
        return View::body(Body::Empty {
            words: NOTHING_DUE.into(),
            action: None,
        });
    }
    // Each press carries the owner the rows were drawn for (`trackers::view::Asker`).
    let from = root.app.trackers.asker(super::asked_in(&room.key));
    let revision = root.app.trackers.revision();
    View::body(tile::rows(
        root,
        room,
        list.list.clone(),
        S + Density::Read.control() + Type::Body.line_px(),
        move |root, at, controls, window, cx| {
            let Some(index) = at.checked_sub(usize::from(list.warning.is_some())) else {
                let warning = list.warning.unwrap_or_default();
                let open: tile::RowAct = Rc::new(move |root, _, cx| {
                    crate::gui::pages::trackers::show(root, None);
                    cx.notify();
                });
                return RowContent {
                    name: warning.into(),
                    hover: root.app.trackers.state.clock_not_read.clone(),
                    content: kit::v_flex()
                        .w_full()
                        .child(kit::body_text(warning))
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
                list.layouts[index],
                (window, cx),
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
    layout: Layout,
    (window, cx): (&Window, &mut Context<SplatRoot>),
) -> RowContent {
    let c = colors();
    let controls_shown = parts(due, layout.below);
    let parts = &due.parts;
    // Ticks can change without a new ledger revision. Read them when drawing
    // the visible row, just as Done does when pressed.
    let mut selected = Vec::new();
    for (change, tick) in parts.checks.iter().zip(&parts.ticks) {
        if trackers.ticked(tick) {
            selected.push(change.as_str());
        }
    }
    let control = |label: &str| control(window, label);
    let Layout { free, aside, .. } = layout;
    let all = if selected.is_empty() {
        "no changes".to_owned()
    } else {
        selected.join(" · ")
    };
    let full = format!("Done applies {all}");
    let fits = |words: &str| kit::measure::width(window, Type::Small, words) <= free;
    let changes = (layout.summary && !parts.checks.is_empty()).then(|| {
        if fits(&full) {
            full.clone()
        } else {
            all.clone()
        }
    });
    // Never apply changes that the DM cannot read in this row.
    let review = (!selected.is_empty() && (!layout.summary || !fits(&all)))
        || (layout.below && control(&parts.finish) + aside + control("Open") > layout.width);
    let label = if review { "Review" } else { &parts.finish };
    let notice = due.notice.id.clone();
    let open: tile::RowAct = Rc::new(move |root, _, cx| {
        if root.app.trackers.revision() == revision {
            crate::gui::pages::trackers::show(root, Some(notice.clone()));
            cx.notify();
        }
    });
    let link_room = if layout.below {
        free - control(label) - aside - XS
    } else {
        free
    };
    let link = if kit::measure::width(window, Type::Body, "Open in Trackers") <= link_room {
        "Open in Trackers"
    } else {
        "Open"
    };
    let mut read = controls.link(link, None, open.clone(), cx);
    let place = if layout.below {
        tile::Placement::Below(read.take())
    } else {
        tile::Placement::Beside
    };
    let content = kit::v_flex()
        .min_w_0()
        .w_full()
        .child(kit::text::lines(
            Type::Body,
            c.text,
            parts.words.clone(),
            layout.lines,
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
        if let Some(label) = &parts.dismiss_series {
            let (all, by) = (due.notice.clone(), from.clone());
            choices.push(tile::MenuChoice {
                label: label.clone(),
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
        tile::RowMenu {
            choices,
            shortcut_width: None,
        }
    });
    let asides = (controls_shown.asides > 0)
        .then(|| Aside {
            control: if menu.is_some() {
                tile::AsideControl::More(parts.short.clone())
            } else {
                tile::AsideControl::Text {
                    label: "Dismiss",
                    name: format!("Dismiss {} without applying changes", parts.short),
                }
            },
            key: checks.then_some("delete"),
            blocked: None,
            act: dismiss,
        })
        .into_iter()
        .collect();
    RowContent {
        name: format!("Open in Trackers: {}", parts.short),
        hover: Some(if parts.checks.is_empty() {
            parts.words.clone()
        } else {
            format!("{}\n{full}", parts.words)
        }),
        content: content.into_any_element(),
        act: open.clone(),
        button: Some(tile::RowButton {
            place,
            label: label.to_owned().into(),
            icon: None,
            hint: None,
            name: if review {
                format!("Review in Trackers: {}", parts.short)
            } else {
                parts.done_name.clone()
            },
            act: if review {
                open
            } else {
                Rc::new(move |root, _, cx| {
                    root.app.trackers.press_done(&done, &ticks, done_in.clone());
                    cx.notify();
                })
            },
        }),
        menu,
        asides,
    }
}

use gpui::prelude::FluentBuilder as _;
