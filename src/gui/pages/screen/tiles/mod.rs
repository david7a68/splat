//! One module for each tile kind. A kind gives the tile contract (`super::tile`) its [`View`] and
//! takes the keys its tile gets while it holds the keyboard. A kind this Splat has not built shows
//! `This tile needs a newer Splat.` and keeps its JSON (`screen::Unknown`).
use super::tile::{Body, Room, View};
use crate::gui::SplatRoot;
use crate::screen::{Kind, Tile};
use gpui::{Context, Window};

pub(super) mod entries;
pub(super) mod lookup;
mod party;
mod run;

/// What `tile`'s kind shows in `room`.
pub(super) fn view(
    root: &mut SplatRoot,
    tile: &Tile,
    room: &Room,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> View {
    match &tile.kind {
        Kind::Party => party::view(root, room, window, cx),
        Kind::Run => run::view(root, room, cx),
        Kind::Lookup => lookup::view(root, room, window, cx),
        Kind::Entries(pins) => entries::view(root, pins, room, window, cx),
        Kind::Unknown(unknown) => View::body(Body::Missing(unknown.words().into())),
    }
}

/// A key while `tile` holds the keyboard, as GPUI writes it (`down`, `ctrl-tab`, `alt-n`); `own`
/// when the tile itself has it (not a control in it, which takes Enter itself). True when the
/// kind took it.
pub(super) fn key(
    root: &mut SplatRoot,
    tile: &Tile,
    key: &str,
    own: bool,
    cx: &mut Context<SplatRoot>,
) -> bool {
    match &tile.kind {
        Kind::Party => party::key(root, tile, key, own, cx),
        Kind::Run => run::key(root, key, own, cx),
        Kind::Entries(_) => entries::key(root, &tile.id, key, cx),
        // Lookup's own controls take their keys.
        Kind::Lookup | Kind::Unknown(_) => false,
    }
}
