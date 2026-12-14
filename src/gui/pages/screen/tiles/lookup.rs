//! The Lookup tile: the window's one Lookup (`crate::lookup::Lookup`), drawn in the grid in
//! place of the side panel. The tile and the side panel are two places for one object: one
//! search, one history, one entry, one Trackers view. The shell decides once a frame where Lookup
//! is drawn (`SplatRoot::place_lookup`, from `screen::lookup_tile`); while the grid shown has
//! this tile the side panel does not open, Ctrl+K and the rail's `Lookup` give this tile the
//! keyboard with its search selected ([`take_keyboard`]), Ctrl+T shows Trackers in it and goes
//! back, and a link pressed in any tile opens here. Escape does not close it.
//!
//! The title line holds Back and the open action (`Open in Library`, `Open in World`) while they
//! fit; else the open action stands on a line of its own above the entry, as in the panel. A
//! tile has no Close.
use super::super::tile::{Body, Room, View};
use crate::gui::pages::lookup::panel::{Host, open_action, open_action_width};
use crate::gui::theme::{Density, L, Type, TypeFace, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use gpui::{Context, IntoElement, ParentElement, Styled, Window};

/// The same selection and search results as the live host, without consuming
/// its focus request, changing its scroll position or opening an editor.
fn preview(root: &mut SplatRoot, room: &Room, window: &Window) -> View {
    use crate::lookup::panel_view::{Showing, search_hint};
    let limit = (f32::from(room.height) / f32::from(Type::Body.line_px())).ceil() as usize;
    let line = |words: String| kit::text::one_line(Type::Body, colors().text, words);
    let mut column = kit::v_flex().gap(XS).w_full();
    if root.app.lookup.tracker_view() {
        if let Some(words) = super::trackers_fault(&root.app.trackers) {
            return View::body(Body::Missing { words, next: None });
        }
        let values = crate::gui::pages::trackers::preview_data(root, window, limit);
        column = column.children(values.into_iter().map(line));
        return View::body(Body::Content(column.into_any_element()));
    }
    let lookup = &root.app.lookup;
    let query = if lookup.query().is_empty() {
        search_hint(f32::from(room.content_width()))
    } else {
        lookup.query()
    };
    column = column.child(kit::text::one_line(
        Type::Body,
        colors().muted,
        query.to_owned(),
    ));
    if lookup.results_shown() {
        let page = Host::tile_rows(lookup, room.body_height);
        let first = if page == 1 {
            lookup.highlighted().unwrap_or(0)
        } else {
            0
        };
        column = column.children(
            (first..lookup.result_count().min(first + page.min(limit)))
                .filter_map(|at| Some(line(lookup.result_row(at)?.title))),
        );
    }
    match lookup.showing() {
        Showing::Entry(at) => {
            if let Some(index) = lookup.index() {
                column = column.child(super::entries::preview(&index, at, room));
            }
        }
        Showing::Written(at) => {
            if let Some(written) = lookup.written_at(at) {
                column = column
                    .child(line(written.title.clone()))
                    .child(room.preview(&written.text));
            }
        }
        Showing::Generated => {
            if let Some(npc) = lookup.generated() {
                column = column
                    .child(line(npc.name.clone()))
                    .child(room.preview(&npc.details()));
            }
        }
        Showing::Choice => {
            if let Some(index) = lookup.index() {
                column = column.children(
                    lookup
                        .reader
                        .link_choices()
                        .iter()
                        .take(limit)
                        .map(|&at| line(index.shown_name(at))),
                );
            }
        }
        Showing::Nothing => {}
    }
    View::body(Body::Content(column.into_any_element()))
}

/// Keep every other tab. A tile holding only the duplicate can go as a whole.
/// The tab callback checks the presentation and the normal screen write owns Undo.
pub(super) fn duplicate(
    root: &SplatRoot,
    room: &Room,
    words: gpui::SharedString,
    cx: &Context<SplatRoot>,
) -> View {
    let key = room.key.clone();
    let alone = root
        .app
        .screen
        .tile(key.tile_key())
        .is_some_and(|tile| tile.tabs().as_slice().len() == 1);
    let name = if alone {
        "Remove this tile"
    } else {
        "Remove this tab"
    };
    let remove = kit::Button::secondary(
        gpui::ElementId::Name(format!("screen-extra-lookup-{}", key.element_name()).into()),
        name,
    )
    .density(Density::Read)
    .on_click(super::super::tile::on(
        root,
        &room.key,
        cx,
        move |root, _, window, cx| {
            if !alone {
                super::super::tabs::act(root, &key, crate::screen::OnTab::Remove, window, cx);
            } else if let Some(held) = root.app.screen.hold(key.tile_key().clone()) {
                if root
                    .app
                    .screen
                    .commit_as(
                        held,
                        crate::screen::OnTile::Remove,
                        Some("extra Lookup tile".into()),
                    )
                    .is_ok()
                {
                    window.focus(&root.focus, cx);
                }
                cx.notify();
            }
        },
    ));
    View {
        actions: Vec::new(),
        warning: Some(words.clone()),
        body: Body::Empty {
            words,
            action: Some(remove.into_any_element()),
        },
    }
}

/// The tile.
pub(super) fn view(
    root: &mut SplatRoot,
    room: &Room,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> View {
    if room.arranging {
        return preview(root, room, window);
    }
    if root.app.lookup.on_trackers() {
        let scope = super::super::tile::scope(&room.key);
        let body = crate::gui::pages::lookup::in_tile(root, None, (room.width, scope), window, cx);
        return View::body(Body::Fills(body));
    }
    let lookup = &root.app.lookup;
    let mut actions = Vec::new();
    // Reserve Back before deciding whether the open action fits, even on the first item.
    let mut left = room.actions;
    let back = kit::Button::quiet("lookup-tile-back", "Back")
        .icon(icons::HISTORY_BACK)
        .hint(
            if crate::gui::pages::lookup::has_keyboard(root, window, cx) {
                "Back (Alt+Left)"
            } else {
                "Back in Lookup"
            },
        )
        .density(Density::Read);
    left -= back.width(window) + XS;
    if lookup.can_go_back() || super::super::can_return(root) {
        actions.push(
            back.on_click(super::super::tile::on(
                root,
                &room.key,
                cx,
                |root, _, window, cx| {
                    if !super::super::return_to_tab(root, window, cx) {
                        root.app.lookup.go(crate::history::Step::Back);
                    }
                    cx.notify();
                },
            ))
            .into_any_element(),
        );
    }
    // The open action always shows its words: in the title line while it fits there with an
    // `L` gap, else on a line of its own above the entry.
    let open_line = match lookup.open_action_label() {
        Some(words) if open_action_width(window, words) + L <= left => {
            if let Some(open) = open_action(lookup, false, cx) {
                actions.push(open.into_any_element());
            }
            false
        }
        Some(_) => true,
        None => false,
    };
    let rows = Host::tile_rows(lookup, room.body_height);
    let body = crate::gui::pages::lookup::in_tile(
        root,
        Some(Host::Tile { open_line, rows }),
        (room.width, super::super::tile::scope(&room.key)),
        window,
        cx,
    );
    View {
        actions,
        warning: None,
        body: Body::Fills(body),
    }
}

/// Ctrl+K and the rail's `Lookup` while the grid shown has this tile: the tile takes the
/// keyboard with Lookup's search selected.
pub(crate) fn take_keyboard(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    if root.app.page != crate::Page::Screen {
        return false;
    }
    let Some(crate::screen::View::Grid(shown)) = super::super::view(root) else {
        return false;
    };
    let Some(key) = shown.lookup_tab() else {
        return false;
    };
    if super::super::mode(root, window, cx).arranging() {
        root.pages.screen.arrange.hint = Some(super::super::arrange::Hint::Lookup);
        return true;
    }
    if super::super::tabs::choose(root, &key, window, cx) {
        root.pages.screen.grid(key.grid()).reveal = Some(key.tile().clone());
        root.app.lookup.take_keyboard();
    }
    true
}
