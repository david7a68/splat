//! A member's history and the problems list in the reader of a house rule note in play (state:
//! `src/trackers/history.rs`). World's reader calls `render` under the note and `footer` in its
//! pane's footer. Each tracker and each day mark of the note has a folded section with its entries
//! in the ledger's order (a tracker's says its start value first); a row with another session's
//! stamp has `Delete tracker change` in its menu, whose result and one Undo stand in the footer.
#![allow(dead_code, reason = "World’s reader of a house rule note calls these")]
use super::{TrackerFault, fault_message, focused_heading, measure};
use crate::design::outcome::{Messages, PaneFrame};
use crate::gui::pages::world::reader::Host;
use crate::gui::theme::{Density, S, Type, TypeExt, XS, colors};
use crate::gui::{SplatRoot, kit};
use crate::trackers::history::{Deletion, Row};
use crate::trackers::history::{REMOVE_PLAYED, in_play, start_words};
use gpui::{
    AnyElement, Bounds, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    Styled, Window, div, prelude::*, px,
};
use splat_content::content::Entry;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

pub(super) type Previews = crate::design::memo::Memos<
    String,
    super::Revision,
    Option<Arc<crate::trackers::history::Deletion>>,
>;

/// The rows of each open history that its last frame found in or near its reader's view, by
/// reader, note and member key: World's reader and Lookup's can show one history at two
/// scroll places.
pub(crate) type Shown = Rc<RefCell<HashMap<ShownKey, Range<usize>>>>;

/// Whose history a visible range is: the reader, the note and the member key.
pub(crate) type ShownKey = (Host, uuid::Uuid, String);

/// A reader shows `note` now: its visible ranges of other notes' histories end (World's reader
/// and Lookup's call this for every note they draw).
pub(crate) fn reader_shows(root: &mut SplatRoot, host: Host, note: uuid::Uuid) {
    root.pages
        .trackers
        .history_shown
        .borrow_mut()
        .retain(|(reader, shown, _), _| *reader != host || *shown == note);
}

/// The rows a history builds before its first frame has seen where it lands: a tall window's
/// worth.
const FIRST_ROWS: usize = 48;

#[cfg(test)]
thread_local! {
    /// The history rows built in the last frame that drew a history (tests).
    pub(crate) static ROWS_BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What a press in the history's footer asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HistoryPress {
    /// `Undo delete …`: the last deletion, by its line's ticket.
    UndoRemove,
}

/// The problems list and each member's folded history, under the note in its reader, or `None`
/// when the note is no house rule note in play. A file that cannot be read shows its fault and
/// no history or value.
pub(crate) fn render(
    root: &mut SplatRoot,
    host: Host,
    note: &Entry,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let jump = if host == Host::Lookup {
        root.app.lookup.take_tracker_focus()
    } else {
        None
    };
    let trackers = &root.app.trackers;
    if !crate::trackers::is_house_rule_note(note) || !trackers.in_play() {
        return None;
    }
    let id = note.id;
    if let Some(error) = &trackers.rules.unreadable {
        let fault = TrackerFault::NotesUnreadable(error.clone());
        return Some(
            div()
                .pt(S)
                .child(fault_message(&fault, false))
                .into_any_element(),
        );
    }
    if !in_play(&trackers.rules, id) {
        return None;
    }
    if let Some(error) = &trackers.unreadable {
        let fault = TrackerFault::LedgerUnreadable(error.clone());
        return Some(
            div()
                .pt(S)
                .child(fault_message(&fault, false))
                .into_any_element(),
        );
    }
    #[cfg(test)]
    ROWS_BUILT.set(0);
    let mut column = kit::v_flex().pt(S);
    for (_, problem) in trackers
        .problems()
        .iter()
        .filter(|(owner, _)| *owner == Some(id))
    {
        column = column.child(
            div()
                .pt(XS)
                .child(fault_message(&TrackerFault::Problem(problem.clone()), true)),
        );
    }
    let rules = &trackers.rules;
    let sections: Vec<(String, String, Option<String>)> = rules
        .trackers
        .iter()
        .filter(|t| t.note == id)
        .filter_map(|t| {
            let def = t.def.as_ref().ok()?;
            Some((t.key.clone(), def.name.clone(), Some(start_words(def))))
        })
        .chain(
            rules
                .day_marks
                .iter()
                .filter(|m| m.note == id)
                .filter_map(|m| {
                    Some((m.key.clone(), m.def.as_ref().ok()?.title().to_owned(), None))
                }),
        )
        .collect();
    let played = trackers.played;
    let stamp_width = measure::width(window, Type::Small, "Missing session").ceil();
    for (key, name, start) in sections {
        let rows = trackers.history_rows(&key);
        let toggle = (host, id, key.clone());
        let heading = host.id(ElementId::Name(
            format!("tracker-history-{id}-{key}").into(),
        ));
        let focus = kit::focus::own_stop(&heading, window, cx);
        let reveal = (jump
            .as_ref()
            .is_some_and(|(note, member)| *note == id && member == &key))
        .then(|| {
            root.pages.trackers.history_open.insert(toggle.clone());
            window.focus(&focus, cx);
            kit::reveal::Align::Top
        });
        let open = root.pages.trackers.history_open.contains(&toggle);
        let title = format!("{name} history");
        let header = focused_heading(
            heading,
            &title,
            rows.len(),
            open,
            Some(focus),
            cx.listener(move |root, _, _, cx| {
                let open = &mut root.pages.trackers.history_open;
                if open.remove(&toggle) {
                    root.pages
                        .trackers
                        .history_shown
                        .borrow_mut()
                        .remove(&toggle);
                } else {
                    open.insert(toggle.clone());
                }
                cx.notify();
            }),
        );
        column = column.child(kit::reveal::revealed(header, reveal));
        if !open {
            continue;
        }
        if let Some(start) = start {
            column = column.child(kit::secondary_text(start));
        }
        let shown = root
            .pages
            .trackers
            .history_shown
            .borrow()
            .get(&(host, id, key.clone()))
            .cloned()
            .unwrap_or(0..FIRST_ROWS);
        let shown = shown.start.min(rows.len())..shown.end.min(rows.len());
        let built: Vec<AnyElement> = rows[shown.clone()]
            .iter()
            .enumerate()
            .map(|(offset, row)| {
                let stamp = row.entry.session;
                let start = offset == 0 || rows[shown.start + offset - 1].entry.session != stamp;
                let session = start.then(|| match stamp {
                    Some(_) if stamp == played => "This session".to_owned(),
                    Some(session) => root.app.sessions.gv_note_of(session).map_or_else(
                        || "Missing session".to_owned(),
                        |note| format!("Session {}", note.number),
                    ),
                    None => "No session".to_owned(),
                });
                let menu_id =
                    ElementId::Name(format!("tracker-history-{}-menu", row.entry.id).into());
                let mut menu = kit::MenuButton::more(
                    menu_id.clone(),
                    ElementId::Name(format!("tracker-history-{}-more", row.entry.id).into()),
                    &row.words,
                );
                if kit::menu::is_open(&menu_id, window, cx) {
                    let cache = &mut root.pages.trackers.history_menu;
                    cache.retain(|entry| entry == &row.entry.id);
                    let preview = cache
                        .get_or(row.entry.id.as_str(), trackers.revision(), || {
                            trackers.deletion(row).map(Arc::new)
                        })
                        .clone();
                    let item = match preview {
                        None => {
                            kit::MenuItem::new("Delete tracker change").blocked(Some(REMOVE_PLAYED))
                        }
                        Some(preview) => {
                            let label = if preview.has_related() {
                                format!("{}…", preview.label)
                            } else {
                                preview.label.clone()
                            };
                            kit::MenuItem::new(label)
                                .detail(preview.detail.clone())
                                .on_click(kit::clicked(cx, move |root| {
                                    let trackers = &mut root.app.trackers;
                                    if preview.has_related() {
                                        let sessions = &mut root.app.sessions;
                                        let words = trackers.deletion_review(&preview, |id| {
                                            sessions.gv_note_of(id).map(|note| note.number)
                                        });
                                        root.pages.trackers.deleting = Some(Review {
                                            revision: trackers.revision(),
                                            deletion: preview.clone(),
                                            words: words.to_string().into(),
                                        });
                                    } else {
                                        trackers.remove_shown(&preview)
                                    }
                                }))
                        }
                    };
                    menu = menu.item(item.removal());
                }
                history_row(row, session, stamp_width, menu, window)
            })
            .collect();
        column = column.child(rows_in_view(
            rows.len(),
            (shown.start, built),
            root.pages.trackers.history_shown.clone(),
            (host, id, key),
        ));
    }
    Some(column.into_any_element())
}

pub(super) struct Review {
    revision: super::Revision,
    deletion: Arc<Deletion>,
    words: gpui::SharedString,
}

pub(crate) fn dialog(
    root: &mut SplatRoot,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let pending = &mut root.pages.trackers.deleting;
    let review = pending.as_ref()?;
    if review.revision != root.app.trackers.revision() {
        *pending = None;
        return None;
    }
    let cancel = |root: &mut SplatRoot| root.pages.trackers.deleting = None;
    let deletion = review.deletion.clone();
    Some(
        kit::Dialog::new("tracker-delete", format!("{}?", deletion.label))
            .child(kit::body_text(review.words.clone()))
            .action(
                kit::Button::secondary("tracker-cancel-delete", "Cancel")
                    .on_click(kit::clicked(cx, cancel)),
            )
            .action(
                kit::Button::destructive("tracker-confirm-delete", "Delete together").on_click(
                    kit::clicked(cx, move |root| {
                        if let Some(review) = root.pages.trackers.deleting.take()
                            && review.deletion == deletion
                            && review.revision == root.app.trackers.revision()
                        {
                            root.app.trackers.remove_shown(&deletion);
                        }
                    }),
                ),
            )
            .on_escape(kit::on_act(cx, cancel))
            .present(window, cx),
    )
}

/// The list of `count` rows, each one line of one control's height: the whole list takes its
/// height, and only `built`, the rows from `first` on, are made, at their places. As it is laid
/// out, it finds the rows inside the reader's view and one view's height above and below it; when
/// those change, it keeps them for the next frame and asks for one. So a long history costs a frame
/// no more than a short one, and a scroll of less than a view shows rows already built.
fn rows_in_view(
    count: usize,
    (first, built): (usize, Vec<AnyElement>),
    shown: Shown,
    owner: ShownKey,
) -> AnyElement {
    let pitch = Density::Read.control();
    div()
        .relative()
        .w_full()
        .h(pitch * count as f32)
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(pitch * first as f32)
                .flex()
                .flex_col()
                .children(built),
        )
        .child(kit::on_prepaint(
            move |area: Bounds<Pixels>, window: &mut Window, _| {
                let view = window.content_mask().bounds;
                let range = near_view(area, view, pitch, count);
                let mut kept = shown.borrow_mut();
                if kept.get(&owner) != Some(&range) {
                    kept.insert(owner.clone(), range);
                    window.refresh();
                }
            },
        ))
        .into_any_element()
}

/// The rows of a list at `area`, `pitch` apart, that lie within `view` or one view's height
/// above or below it.
fn near_view(
    area: Bounds<Pixels>,
    view: Bounds<Pixels>,
    pitch: Pixels,
    count: usize,
) -> Range<usize> {
    let reach = view.size.height;
    let (top, bottom) = (
        view.top() - reach - area.top(),
        view.bottom() + reach - area.top(),
    );
    if bottom <= px(0.0) || top >= area.size.height || pitch <= px(0.0) {
        return 0..0;
    }
    let first = (top / pitch).floor().max(0.0) as usize;
    let last = ((bottom / pitch).ceil().max(0.0) as usize).min(count);
    first.min(last)..last
}

/// One history row: its words, its value, and its menu with `Delete tracker change` (off for a row of the
/// session being played).
fn history_row(
    row: &Row,
    session: Option<String>,
    stamp_width: Pixels,
    menu: kit::MenuButton,
    window: &mut Window,
) -> AnyElement {
    #[cfg(test)]
    ROWS_BUILT.with(|built| built.set(built.get() + 1));
    let c = colors();
    let row_id =
        |part: &str| ElementId::Name(format!("tracker-history-{}-{part}", row.entry.id).into());
    let words = kit::text(Type::Body, c.text, row.words.clone())
        .id(row_id("words"))
        .flex_1()
        .min_w_0()
        .truncate()
        .tooltip(kit::tooltip::tip(row.words.clone().into()));
    kit::h_flex()
        .gap(S)
        .h(Density::Read.control())
        .child(
            div()
                .w(stamp_width)
                .flex_none()
                .children(session.map(|session| {
                    let hint = row
                        .entry
                        .session
                        .map_or_else(|| session.clone(), |id| format!("{session} · {id}"));
                    kit::secondary_text(session)
                        .id(row_id("session"))
                        .truncate()
                        .tooltip(kit::tooltip::tip(hint.into()))
                })),
        )
        .child(words)
        .children(row.value.map(|value| {
            let value = value.to_string();
            div()
                .w(measure::width(window, Type::Numeral, &value))
                .flex_none()
                .ty(Type::Numeral)
                .text_color(c.text)
                .child(value)
        }))
        .child(menu)
        .into_any_element()
}

/// The reader's footer messages of the history of `note` (`history::footer`): why the last
/// Delete or its Undo wrote nothing, and the last deletion with `Undo delete`.
pub(crate) fn footer(
    root: &mut SplatRoot,
    note: uuid::Uuid,
    scope: &kit::UndoScope,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let frame = PaneFrame::new();
    let mut messages = Messages::new();
    crate::trackers::history::footer(
        &root.app.trackers,
        note,
        &frame,
        &mut messages,
        crate::world::said,
        HistoryPress::UndoRemove,
    );
    kit::messages::lines(
        ElementId::Name(format!("tracker-history-footer-{note}").into()),
        scope,
        messages.into_plain(),
        kit::messages::handler(cx, |root, press, _, cx| {
            match press.id {
                HistoryPress::UndoRemove => root.app.trackers.undo_remove(press.ticket),
            }
            cx.notify();
        }),
    )
}
