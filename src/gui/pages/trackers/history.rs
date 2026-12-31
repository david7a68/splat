//! The history of each member of a house rule note, under the note in its reader.
use super::{focused_heading, name_id, warning};
use crate::design::{Tone, memo::Revision};
use crate::gui::pages::world::reader::Host;
use crate::gui::theme::{Density, S, Type, TypeExt, XS, colors};
use crate::gui::{SplatRoot, kit};
use crate::trackers::history::{Deletion, Place, Row, in_play, owner, start_words};
use gpui::{AnyElement, Bounds, Context, IntoElement, ParentElement, Pixels, Styled, Window, div};
use splat_content::content::Entry;
use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;
use uuid::Uuid;

#[derive(Default)]
pub(super) struct State {
    open: HashSet<(Uuid, String)>,
    /// What the open row menu would delete.
    menu: Option<(Revision, String, Rc<Deletion>)>,
    /// The deletion that waits for the DM's answer.
    deleting: Option<(Revision, Rc<Deletion>)>,
}

/// The problems and the histories of `note`, while it is a house rule note in play.
pub(crate) fn render(
    root: &mut SplatRoot,
    host: Host,
    note: &Entry,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let jump = (host == Host::Lookup)
        .then(|| root.app.lookup.take_tracker_focus())
        .flatten();
    let trackers = &root.app.trackers;
    let id = note.id;
    if !crate::trackers::is_house_rule_note(note) || !trackers.in_play() {
        return None;
    }
    if let Some(fault) = trackers.fault() {
        let message = kit::Message::new(Tone::Error, fault);
        return Some(div().pt(S).child(message).into_any_element());
    }
    if !in_play(&trackers.rules, id) {
        return None;
    }
    let mut column = kit::v_flex().pt(S);
    for (owner, problem) in &trackers.problems {
        if *owner == Some(id) {
            column = column.child(div().pt(XS).child(warning(problem.clone())));
        }
    }
    let members = trackers.rules.trackers.iter().filter(|t| t.note == id);
    let members = members.filter_map(|t| {
        let def = t.def.as_ref().ok()?;
        Some((t.key.clone(), def.name.clone(), Some(start_words(def))))
    });
    let days = trackers.rules.day_marks.iter().filter(|m| m.note == id);
    let days = days.filter_map(|m| {
        let title = m.def.as_ref().ok()?.title().to_owned();
        Some((m.key.clone(), title, None))
    });
    let members: Vec<_> = members.chain(days).collect();
    for (key, name, start) in members {
        let count = root.app.trackers.history.get(&key).map_or(0, Vec::len);
        let heading = host.id(name_id(format!("tracker-history-{id}-{key}")));
        let focus = kit::focus::own_stop(&heading, window, cx);
        let owner = (id, key.clone());
        let jumped = jump.as_ref() == Some(&owner);
        let sections = &mut root.pages.trackers.history.open;
        if jumped {
            sections.insert(owner.clone());
            window.focus(&focus, cx);
        }
        let open = sections.contains(&owner);
        let toggle = kit::on_edit(cx, move |root, open| {
            let sections = &mut root.pages.trackers.history.open;
            if *open {
                sections.insert(owner.clone());
            } else {
                sections.remove(&owner);
            }
        });
        let title = format!("{name} history");
        let header = focused_heading(heading.clone(), &title, count, open, Some(focus), toggle);
        let reveal = jumped.then_some(kit::reveal::Align::Top);
        column = column.child(kit::reveal::revealed(header, reveal));
        if open {
            column = column
                .children(start.map(kit::secondary_text))
                .child(rows_in_view(root, (id, &key), heading, count, window, cx));
        }
    }
    Some(column.into_any_element())
}

/// The whole height of the list, with only the rows near the reader's view built. The rows in
/// view are found as the list is laid out, for the next frame.
fn rows_in_view(
    root: &mut SplatRoot,
    (note, key): (Uuid, &str),
    id: gpui::ElementId,
    count: usize,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let pitch = Density::Read.control();
    let shown = window.use_keyed_state(id, cx, |_, _| 0..48usize);
    let range = shown.read(cx).clone();
    let range = range.start.min(count)..range.end.min(count);
    let first = range.start;
    let rows: Vec<_> = range
        .map(|at| history_row(root, note, key, at, at == first, window, cx))
        .collect();
    let list = div()
        .absolute()
        .left_0()
        .right_0()
        .top(pitch * first as f32)
        .children(rows);
    let measured = kit::on_prepaint(move |area: Bounds<Pixels>, window: &mut Window, cx| {
        let near = near_view(area, window.content_mask().bounds, pitch, count);
        shown.update(cx, |shown, _| {
            if *shown != near {
                *shown = near;
                window.refresh();
            }
        });
    });
    div()
        .relative()
        .w_full()
        .h(pitch * count as f32)
        .child(list)
        .child(measured)
        .into_any_element()
}

fn near_view(
    area: Bounds<Pixels>,
    view: Bounds<Pixels>,
    pitch: Pixels,
    count: usize,
) -> Range<usize> {
    let reach = view.size.height;
    let first = ((view.top() - reach - area.top()) / pitch).floor().max(0.0) as usize;
    let last = ((view.bottom() + reach - area.top()) / pitch)
        .ceil()
        .max(0.0) as usize;
    first.min(count)..last.min(count)
}

fn session_words(root: &SplatRoot, session: Option<Uuid>) -> String {
    match session {
        None => "No session".into(),
        Some(_) if session == root.app.trackers.played => "This session".into(),
        Some(id) => root
            .app
            .sessions
            .added_to_name(Some(id))
            .unwrap_or_else(|| "Missing session".into()),
    }
}

/// One row: its session where that changes, its words, its value, and its menu.
fn history_row(
    root: &mut SplatRoot,
    note: Uuid,
    key: &str,
    at: usize,
    first: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let rows = &root.app.trackers.history[key];
    let session = rows[at].entry.session;
    let starts = first || rows[at - 1].entry.session != session;
    let session = starts.then(|| session_words(root, session));
    let trackers = &root.app.trackers;
    let Row {
        entry,
        words,
        value,
    } = &trackers.history[key][at];
    let id = |part: &str| name_id(format!("tracker-history-{}-{part}", entry.id));
    let mut menu = kit::MenuButton::more(id("menu"), id("more"), words);
    if kit::menu::is_open(&id("menu"), window, cx) {
        let now = trackers.revision();
        let state = &mut root.pages.trackers.history.menu;
        let deletion = match state {
            Some((made, of, deletion)) if *made == now && *of == entry.id => deletion.clone(),
            _ => Rc::new(trackers.deletion(Place::History(note), entry)),
        };
        *state = Some((now, entry.id.clone(), deletion.clone()));
        let mut label = deletion.label.clone();
        if deletion.together() {
            label.push('…');
        }
        // A stamp can be cut short or shared with an earlier row. Give the
        // complete session to the keyboard and the spoken menu item too.
        let owner = session_words(root, entry.session);
        let item = kit::MenuItem::new(label)
            .detail(format!("{owner} · {}", deletion.detail))
            .on_click(kit::clicked(cx, move |root| {
                if deletion.together() {
                    root.pages.trackers.history.deleting = Some((now, deletion.clone()));
                } else {
                    root.app.trackers.delete(&deletion);
                }
            }));
        menu = menu.item(item.removal());
    }
    let session = session.map(|words| kit::secondary_text(words).truncate());
    let c = colors();
    let stamp_width = kit::measure::width(window, Type::Small, "Missing session");
    let shown = kit::text(Type::Body, c.text, words.clone())
        .flex_1()
        .min_w_0()
        .truncate();
    let value = value.map(|value| {
        div()
            .flex_none()
            .ty(Type::Numeral)
            .text_color(c.text)
            .child(crate::design::whole(value))
    });
    kit::h_flex()
        .gap(S)
        .h(Density::Read.control())
        .child(div().w(stamp_width).flex_none().children(session))
        .child(shown)
        .children(value)
        .child(menu)
        .into_any_element()
}

pub(crate) fn dialog(
    root: &mut SplatRoot,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let now = root.app.trackers.revision();
    let pending = &mut root.pages.trackers.history.deleting;
    if let Some(review) = root.app.trackers.wants_review.take() {
        *pending = Some((now, review));
    }
    pending.take_if(|(made, _)| *made != now);
    let deletion = pending.as_ref()?.1.clone();
    let describe = |words: &mut String, entries: &[(Option<Uuid>, String)]| {
        let mut last = None;
        for (session, change) in entries {
            if last != Some(session) {
                let session = session_words(root, *session);
                words.push_str(&format!(" {session}:"));
            }
            last = Some(session);
            words.push_str(&format!(" {change}"));
        }
    };
    let act = if deletion.together() {
        "Delete together"
    } else {
        "Delete"
    };
    let mut words = format!("You selected “{}”.", deletion.name);
    describe(&mut words, &deletion.press);
    if !deletion.related.is_empty() {
        words.push_str(" Deleting it also removes these changes.");
        describe(&mut words, &deletion.related);
    } else if !deletion.together() {
        words.push_str(" Deleting it keeps the later changes. Splat counts their values again.");
    }
    let cancel = |root: &mut SplatRoot| root.pages.trackers.history.deleting = None;
    let delete = kit::clicked(cx, |root| {
        if let Some((_, deletion)) = root.pages.trackers.history.deleting.take() {
            root.app.trackers.delete(&deletion);
        }
    });
    Some(
        kit::Dialog::new("tracker-delete", format!("{}?", deletion.label))
            .child(kit::body_text(words))
            .action(
                kit::Button::secondary("tracker-cancel-delete", "Cancel")
                    .on_click(kit::clicked(cx, cancel)),
            )
            .action(kit::Button::destructive("tracker-confirm-delete", act).on_click(delete))
            .on_escape(kit::on_act(cx, cancel))
            .present(window, cx),
    )
}

pub(crate) fn undo_place(root: &SplatRoot, object: &str) -> Option<String> {
    let index = root.app.lookup.index()?;
    let note = &index.items[index.position(owner(object)?)?];
    Some(format!("Lookup · {}", index.reader_title(note)))
}

pub(crate) fn results(root: &SplatRoot, note: Uuid, cx: &Context<SplatRoot>) -> Vec<AnyElement> {
    let trackers = &root.app.trackers;
    kit::acts(
        "tracker-history-acts",
        trackers.deleted.shown(|object| owner(object) == Some(note)),
        cx,
        |root| &mut root.app.trackers,
        |trackers| &mut trackers.deleted,
    )
}
