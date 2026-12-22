//! The Lookup tile: the window's one Lookup, drawn in the grid in place of the side panel.
use super::super::tile::{self, Body, Room, View};
use super::super::{arrange, tabs};
use crate::gui::pages::lookup::panel::{Host, history_button, open_action, open_action_width};
use crate::gui::pages::{lookup, trackers};
use crate::gui::theme::{Density, L, Type, TypeFace as _, XS, colors};
use crate::gui::{SplatRoot, kit};
use crate::history::Step;
use crate::lookup::panel_view::{Showing, search_hint};
use gpui::{Context, IntoElement, ParentElement, Styled, Window};

/// What Lookup shows now, in still words for Arrange.
fn preview(root: &mut SplatRoot, room: &Room) -> View {
    let limit = (f32::from(room.height) / f32::from(Type::Body.line_px())).ceil() as usize;
    let line = |words: String| kit::text::one_line(Type::Body, colors().text, words);
    let column = kit::v_flex().gap(XS).w_full();
    if root.app.lookup.tracker_view() {
        if let Some(fault) = root.app.trackers.fault() {
            return View::missing(fault, None);
        }
        let values = trackers::preview_data(root, limit).into_iter().map(line);
        return View::body(Body::Content(column.children(values).into_any_element()));
    }
    let lookup = &root.app.lookup;
    let query = match lookup.query() {
        "" => search_hint(f32::from(room.content_width())),
        query => query,
    };
    let mut column = column.child(kit::text::one_line(
        Type::Body,
        colors().muted,
        query.to_owned(),
    ));
    if lookup.results_shown() {
        let page = Host::tile_rows(lookup, room.body_height);
        let first = lookup.highlighted().filter(|_| page == 1).unwrap_or(0);
        let rows = first..lookup.result_count().min(first + page.min(limit));
        column = column.children(rows.filter_map(|at| Some(line(lookup.result_row(at)?.title))));
    }
    let index = lookup.index();
    match (lookup.showing(), index) {
        (Showing::Entry(at), Some(index)) => {
            column = column.child(super::entries::preview(&index, at, room));
        }
        (Showing::Choice, Some(index)) => {
            let choices = lookup.reader.link_choices().iter().take(limit);
            column = column.children(choices.map(|&at| line(index.shown_name(at))));
        }
        (Showing::Written(at), _) => {
            if let Some(written) = lookup.written_at(at) {
                let title = line(written.title.clone());
                column = column.child(title).child(room.preview(&written.text));
            }
        }
        (Showing::Generated, _) => {
            if let Some(npc) = lookup.generated() {
                column = column
                    .child(line(npc.name.clone()))
                    .child(room.preview(&npc.details()));
            }
        }
        _ => {}
    }
    View::body(Body::Content(column.into_any_element()))
}

/// A second Lookup in the file. The DM can remove it here.
pub(super) fn duplicate(
    root: &SplatRoot,
    room: &Room,
    words: String,
    cx: &Context<SplatRoot>,
) -> View {
    let key = room.key.clone();
    let alone = root
        .app
        .screen
        .tile(&key.tile)
        .is_some_and(|tile| tile.tabs.len() == 1);
    let label = if alone {
        "Remove this tile"
    } else {
        "Remove this tab"
    };
    let id = format!("screen-extra-lookup-{}", key.element_name());
    let remove = tile::on(&room.key, cx, move |root, _, window, cx| {
        if alone {
            let done = root.app.screen.remove_tile(&key.tile);
            if super::super::taken(root, done).is_some() {
                window.focus(&root.focus, cx);
            }
        } else {
            tabs::remove(root, &key, window, cx);
        }
    });
    let button = kit::Button::secondary(gpui::ElementId::Name(id.into()), label);
    let button = button.density(Density::Read).on_click(remove);
    View {
        warning: Some(words.clone()),
        ..View::empty(words, Some(button.into_any_element()))
    }
}

pub(super) fn view(
    root: &mut SplatRoot,
    room: &Room,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> View {
    if room.arranging {
        return preview(root, room);
    }
    let place = (room.width, tile::scope(&room.key));
    if root.app.lookup.on_trackers() {
        return View::body(Body::Fills(lookup::in_tile(root, None, place, window, cx)));
    }
    let owns_keys = lookup::has_keyboard(root, window, cx);
    let mut actions = Vec::new();
    for step in [Step::Back, Step::Forward] {
        let returns = step == Step::Back && super::super::can_return(root);
        let available = returns || root.app.lookup.can_step(step);
        let press = tile::on(&room.key, cx, move |root, _, window, cx| {
            lookup::press_step(root, step, window, cx);
        });
        let button = history_button(step, true, owns_keys, available).on_click(press);
        actions.push(button.into_any_element());
    }
    // The words of the open action take a line of their own when the title line has no room.
    let found = &root.app.lookup;
    let left = room.actions - (Density::Read.control() + XS) * 2.0;
    let label = found.open_action_label();
    let fits = label.is_some_and(|words| open_action_width(window, words) + L <= left);
    if fits {
        actions.extend(open_action(found, false, cx));
    }
    let rows = Host::tile_rows(found, room.body_height);
    let host = Host::Tile {
        open_line: label.is_some() && !fits,
        rows,
    };
    let body = lookup::in_tile(root, Some(host), place, window, cx);
    View {
        actions,
        ..View::body(Body::Fills(body))
    }
}

/// Give the Lookup tile the keyboard with its search selected. False when the grid has none.
pub(crate) fn take_keyboard(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    if root.app.page != crate::Page::Screen {
        return false;
    }
    let Some(key) = super::super::shown(root).and_then(|shown| shown.lookup_tab()) else {
        return false;
    };
    if root.pages.screen.arranging {
        root.pages.screen.arrange.hint = Some(arrange::Hint::Lookup);
    } else if tabs::choose(root, &key, window, cx) {
        root.pages.screen.grid(&key.tile.grid).reveal = Some(key.tile.tile);
        root.app.lookup.take_keyboard();
    }
    true
}
