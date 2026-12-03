//! One module for each tile kind. A kind gives the tile contract (`super::tile`) its [`View`] and
//! takes the keys its tile gets while it holds the keyboard. A kind this Splat has not built shows
//! `This tile needs a newer Splat.` and keeps its JSON (`screen::Unknown`).
use super::tile::{Body, Room, View};
use crate::gui::SplatRoot;
use crate::screen::{Kind, Tile};
use gpui::{Context, Window};

mod party;
mod run;
mod section;

pub(super) use section::Editor as SectionEditor;
pub(super) use section::{save_key, take_keyboard};

/// The words of a tile whose kind this Splat cannot show.
pub(super) const NEEDS_NEWER: &str = "This tile needs a newer Splat.";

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
        Kind::Section(section) => section::view(root, tile, section, room, window, cx),
        Kind::Unknown(_) => View::body(Body::Missing(NEEDS_NEWER.into())),
    }
}

/// A plain key while `tile` holds the keyboard; `own` when the tile itself has it (not a
/// control in it, which takes Enter itself). True when the kind took it.
pub(super) fn key(
    root: &mut SplatRoot,
    tile: &Tile,
    key: &str,
    own: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    match &tile.kind {
        Kind::Party => party::key(root, tile, key, own, cx),
        Kind::Run => run::key(root, key, own, cx),
        Kind::Section(section) => section::key(root, tile, section, key, own, window, cx),
        Kind::Unknown(_) => false,
    }
}
