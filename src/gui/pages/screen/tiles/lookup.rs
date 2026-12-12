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
use crate::gui::theme::{Density, L, XS};
use crate::gui::{SplatRoot, icons, kit};
use gpui::{Context, IntoElement, Window};

/// The tile.
pub(super) fn view(
    root: &mut SplatRoot,
    room: &Room,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> View {
    if root.app.lookup.on_trackers() {
        let scope = super::super::tile::scope(&room.key);
        let body = crate::gui::pages::lookup::in_tile(root, None, (room.width, scope), window, cx);
        return View::body(Body::Fills(body));
    }
    let lookup = &root.app.lookup;
    let mut actions = Vec::new();
    let mut left = room.actions;
    if lookup.can_go_back() || super::super::can_return(root) {
        // Back shows its word, as in the panel (`lookup::panel`); its key is in its hint.
        let back = kit::Button::quiet("lookup-tile-back", "Back")
            .icon(icons::HISTORY_BACK)
            .hint("Back (Alt+Left)")
            .density(Density::Read);
        left -= back.width(window) + XS;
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
                actions.insert(0, open.into_any_element());
            }
            false
        }
        Some(_) => true,
        None => false,
    };
    let body = crate::gui::pages::lookup::in_tile(
        root,
        Some(Host::Tile { open_line }),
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
/// keyboard, with Lookup's search selected unless Trackers is its view.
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
    if !super::super::mode(root, window, cx).arranging()
        && super::super::tabs::choose(root, &key, window, cx)
    {
        root.app.lookup.take_keyboard();
    }
    true
}
