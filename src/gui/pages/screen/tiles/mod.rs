//! One module for each tile kind. A kind gives the tile contract (`super::tile`) its [`View`],
//! keeps what it needs from frame to frame in [`Kept`], and takes the keys its tile gets while
//! it holds the keyboard. A kind this Splat has not built shows `This tile needs a newer
//! Splat.` and keeps its JSON (`screen::Unknown`).
use super::tile::{Body, Room, View};
use crate::gui::SplatRoot;
use crate::screen::{Kind, Tile};
use gpui::{Context, Window};

mod party;
mod run;

#[cfg(test)]
pub(crate) use party::PARTY_WORK;

/// The words of a tile whose kind this Splat cannot show.
pub(super) const NEEDS_NEWER: &str = "This tile needs a newer Splat.";

/// What each kind keeps from frame to frame, in its tile's window state (`TileState`).
#[derive(Default)]
pub(crate) struct Kept {
    pub(crate) party: party::Kept,
}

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
        Kind::Unknown(_) => View::body(Body::Missing(NEEDS_NEWER.into())),
    }
}

/// A plain key of the kind's own while `tile` holds the keyboard; `own` when the tile itself has
/// it (not a row or a control in it, whose Enter is its own). Up and Down in rows are the
/// contract's (`tile::step_rows`). True when the kind took it.
pub(super) fn key(
    root: &mut SplatRoot,
    tile: &Tile,
    key: &str,
    own: bool,
    cx: &mut Context<SplatRoot>,
) -> bool {
    match &tile.kind {
        Kind::Party | Kind::Unknown(_) => false,
        Kind::Run => run::key(root, key, own, cx),
    }
}
