//! The Lookup tile: the window's one Lookup, drawn in the grid in place of the side panel.
use super::super::tile::{self, Body, Room, View};
use super::super::{arrange, tabs};
use crate::gui::pages::lookup::panel::{
    Host, history_button, open_action, open_action_width, opens,
};
use crate::gui::pages::{lookup, trackers};
use crate::gui::theme::{Density, L, Type, TypeFace as _, XS, colors};
use crate::gui::{SplatRoot, kit};
use crate::history::Step;
use crate::lookup::panel_view::{SEARCH_HINT, Showing};
use gpui::{Context, IntoElement, ParentElement, Styled, Window};

fn preview(room: &Room) -> View {
    let root = &*room.root;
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
        "" => SEARCH_HINT,
        query => query,
    };
    let mut column = column.child(kit::text::one_line(
        Type::Body,
        colors().muted,
        query.to_owned(),
    ));
    if lookup.results_shown() {
        let page = Host::tile_rows(lookup, room.body_height);
        let first = lookup.here.highlight.filter(|_| page == 1).unwrap_or(0);
        let rows = first..lookup.result_count().min(first + page.min(limit));
        column = column.children(rows.filter_map(|at| Some(line(lookup.result_row(at)?.title))));
    }
    let index = lookup.index();
    match (lookup.showing(), index) {
        (Showing::Entry(at), Some(index)) => {
            column = column.child(super::entries::preview(&index, at, true, room));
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

pub(super) fn duplicate(room: &Room, words: String) -> View {
    let key = room.key.clone();
    let tile = room.root.app.screen.tile(&key.tile);
    let alone = tile.is_some_and(|tile| tile.tabs.len() == 1);
    let label = if alone {
        "Remove this tile"
    } else {
        "Remove this tab"
    };
    let id = room.id("extra-lookup");
    let remove = room.on(move |root, _, window, cx| {
        tabs::remove(root, &key, window, cx);
    });
    let button = kit::Button::secondary(id, label);
    let button = button.density(Density::Read).on_click(remove);
    View::empty(words.clone(), Some(button.into_any_element())).warned(words)
}

pub(super) fn view(room: &mut Room) -> View {
    if room.arranging {
        return preview(room);
    }
    let place = room.width;
    let (root, window) = (&mut *room.root, &mut *room.window);
    if root.app.lookup.on_trackers() {
        return View::body(Body::Fills(lookup::in_tile(
            root, None, place, window, room.cx,
        )));
    }
    let owns_keys = lookup::has_keyboard(root, window, room.cx);
    let mut actions = Vec::new();
    for step in [Step::Back, Step::Forward] {
        let returns = step == Step::Back && super::super::can_return(root);
        let available = returns || root.app.lookup.can_step(step);
        let press = tile::on(&room.key, room.cx, move |root, _, window, cx| {
            lookup::press_step(root, step, window, cx);
        });
        let button = history_button(step, true, owns_keys, available).on_click(press);
        actions.push(button.into_any_element());
    }
    let found = &root.app.lookup;
    let left = room.actions - (Density::Read.control() + XS) * 2.0;
    let label = opens(&root.app).map(|(words, _)| words);
    let fits = label.is_some_and(|words| open_action_width(window, words) + L <= left);
    if fits {
        actions.extend(open_action(&root.app, false, room.cx));
    }
    let rows = Host::tile_rows(found, room.body_height);
    let host = Host::Tile {
        open_line: label.is_some() && !fits,
        rows,
    };
    let body = lookup::in_tile(root, Some(host), place, window, room.cx);
    View {
        actions,
        ..View::body(Body::Fills(body))
    }
}

pub(crate) fn take_keyboard(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    if root.app.page != crate::Page::Screen {
        return false;
    }
    let Some(grid) = super::super::shown(root) else {
        return false;
    };
    let Some(key) = grid.lookup_tab() else {
        return false;
    };
    if root.pages.screen.arranging {
        root.pages.screen.arrange.hint = Some(arrange::Hint::Lookup);
    } else {
        let from = (!lookup::has_keyboard(root, window, cx))
            .then(|| kit::pane_step::Origin::here(window, cx))
            .flatten()
            .map(|origin| {
                let here = grid.tiles().into_iter().find(|(tile, _)| {
                    root.pages
                        .screen
                        .tile_if(tile)
                        .is_some_and(|t| t.focus.contains_focused(window, cx))
                });
                (
                    here.and_then(|(tile, _)| super::super::current_tab(root, &tile)),
                    origin,
                )
            });
        if !tabs::choose(root, &key, window, cx) {
            return true;
        }
        if let Some((tab, origin)) = from {
            root.pages.screen.lookup_trip = super::super::LookupTrip::Searching(tab, origin);
        }
        root.pages.screen.grid(&key.tile.grid).reveal = Some(key.tile.tile);
        root.app.lookup.take_keyboard();
    }
    true
}
