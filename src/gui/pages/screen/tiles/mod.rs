//! One module for each tile kind. A kind gives the tile contract (`super::tile`) its [`View`],
//! keeps what it needs from frame to frame in [`Kept`], and takes the keys its tile gets while
//! it holds the keyboard. A kind this Splat has not built shows `This tile needs a newer
//! Splat.` and keeps its JSON (`screen::Unknown`).
use super::tile::{Body, Room, View};
use crate::gui::SplatRoot;
use crate::screen::{Kind, Tile, TileKey};
use gpui::{Context, Window};

mod encounters;
pub(super) mod entries;
pub(super) mod lookup;
mod party;
mod run;
mod section;
#[cfg(test)]
pub(crate) mod test_rows;

#[cfg(test)]
pub(super) use section::editor_of;
pub(crate) use section::{Offered, session_editor};
pub(super) use section::{save_key, take_keyboard};

#[cfg(test)]
pub(crate) use encounters::{NAME_LEAST, NOTHING_LEFT};
#[cfg(test)]
pub(crate) use party::PARTY_WORK;

/// What each kind keeps from frame to frame, in its tile's window state (`TileState`).
#[derive(Default)]
pub(crate) struct Kept {
    pub(crate) party: party::Kept,
    pub(crate) encounters: encounters::Kept,
    pub(crate) section: section::Kept,
    /// The entry tile's tabs' scroll, its Reader's scroll place and its `+` search.
    pub(crate) entries: entries::Kept,
}

impl Kept {
    /// The Play view ends (Arrange starts): what lives only in a kind's view ends with it. A
    /// section tile keeps nothing of Play only: its editor and scroll place stay for the grid.
    pub(crate) fn end_play(&mut self) {
        let Self {
            party: _,
            encounters: _,
            section: _,
            entries,
        } = self;
        entries.end_play();
    }
}

/// A kind's settings in progress, kept by the page while its settings dialog is open
/// (`super::settings`): one variant for each kind that has settings, holding its own module's
/// draft type. A kind with no variant has no settings, and its tile has no `Settings`.
pub(crate) enum Draft {
    Section(section::Settings),
}

impl Draft {
    /// A draft of `kind`'s settings as they are now, or `None` for a kind with none.
    pub(super) fn of(kind: &Kind) -> Option<Self> {
        match kind {
            Kind::Section(section) => Some(Self::Section(section::Settings::of(section))),
            Kind::Party
            | Kind::Encounters
            | Kind::Run
            | Kind::Lookup
            | Kind::Entries(_)
            | Kind::Unknown(_) => None,
        }
    }

    /// The kind with the draft's settings, to write (`Arrange::Settings`), or why `Save` waits
    /// (a heading not chosen yet).
    pub(super) fn kind(&self) -> Result<Kind, &'static str> {
        match self {
            Self::Section(settings) => settings.kind(),
        }
    }
}

/// The form of the settings draft open (`super::settings::draft`): its fields edit that draft
/// and nothing else (`super::settings::draft_mut`, at the field's event), so `Cancel` leaves the
/// file as it was. Each kind draws its own fields from the kit.
pub(super) fn settings_form(
    root: &mut SplatRoot,
    _window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<gpui::AnyElement> {
    let form = match super::settings::draft(root)? {
        Draft::Section(_) => section::settings_form,
    };
    form(root, cx)
}

/// The lines of `tile`'s footer that its kind's data owner issued (`TileMessages`: a kept result
/// of the owner's store, or its typed answer). A section tile has none: its stops are its body,
/// and its note's draft answers in the note.
pub(super) fn footer<'f>(
    root: &SplatRoot,
    _key: &crate::screen::TileKey,
    tile: &Tile,
    frame: &'f crate::design::outcome::PaneFrame,
    lines: &mut super::tile::TileMessages<'f>,
) {
    match &tile.kind {
        Kind::Encounters => encounters::footer(root, frame, lines),
        #[cfg(test)]
        Kind::Unknown(unknown) if unknown.word() == Some(test_rows::WORD) => {
            test_rows::footer(&_key.tile().0, frame, lines);
        }
        // The entry tile's pin results are the DM screen file's own (`Footer::Tile`).
        Kind::Party
        | Kind::Run
        | Kind::Section(_)
        | Kind::Lookup
        | Kind::Entries(_)
        | Kind::Unknown(_) => {}
    }
}

/// A press of a footer line the kind's owner issued: back to that owner, by its ticket.
pub(super) fn press(
    root: &mut SplatRoot,
    key: &crate::screen::TileKey,
    tile: &Tile,
    press: crate::design::outcome::Press<super::tile::TileAct>,
    _cx: &mut Context<SplatRoot>,
) {
    match &tile.kind {
        Kind::Encounters => encounters::press(root, key, press),
        #[cfg(test)]
        Kind::Unknown(unknown) if unknown.word() == Some(test_rows::WORD) => {
            test_rows::footer_press(press);
        }
        // The entry tile's pin results are the DM screen file's own (`Footer::Tile`).
        Kind::Party
        | Kind::Run
        | Kind::Section(_)
        | Kind::Lookup
        | Kind::Entries(_)
        | Kind::Unknown(_) => {}
    }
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
        Kind::Encounters => encounters::view(root, room, window, cx),
        Kind::Run => run::view(root, room, cx),
        Kind::Section(section) => section::view(root, tile, section, room, window, cx),
        Kind::Lookup => lookup::view(root, room, window, cx),
        Kind::Entries(pins) => entries::view(root, pins, room, window, cx),
        #[cfg(test)]
        Kind::Unknown(unknown) if unknown.word() == Some(test_rows::WORD) => {
            test_rows::view(root, room, window, cx)
        }
        Kind::Unknown(unknown) => View::body(Body::Missing {
            words: unknown.words().into(),
            next: None,
        }),
    }
}

/// Show the tab of `pin` in the entry tile `tile` (an Undo put it back).
pub(super) fn show_tab(root: &mut SplatRoot, tile: &TileKey, pin: crate::screen::PinRef) {
    entries::show_tab(root, tile, pin);
}

/// Escape for the kind's own while `held` holds the keyboard (an open search closes), before the
/// shell's Escape closes a panel or a result (`SplatRoot::take_escape`). True when it took it.
pub(super) fn take_escape(
    root: &mut SplatRoot,
    held: &TileKey,
    tile: &Tile,
    window: &mut Window,
    cx: &mut gpui::App,
) -> bool {
    match &tile.kind {
        Kind::Entries(_) => entries::take_escape(root, held, window, cx),
        Kind::Party
        | Kind::Encounters
        | Kind::Run
        | Kind::Section(_)
        | Kind::Lookup
        | Kind::Unknown(_) => false,
    }
}

/// A key of the kind's own, as GPUI writes it (`ctrl-tab`, `alt-n`), while `tile` (named by
/// `held`) holds the keyboard; `own` when the tile itself has
/// it (not a row or a control in it, whose Enter is its own). Up and Down in rows are the
/// contract's (`tile::step_rows`). True when the kind took it.
pub(super) fn key(
    root: &mut SplatRoot,
    held: &TileKey,
    tile: &Tile,
    key: &str,
    own: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    match &tile.kind {
        Kind::Run => run::key(root, key, own, cx),
        Kind::Section(section) => section::key(root, held, section, key, own, window, cx),
        Kind::Entries(_) => entries::key(root, held, key, cx),
        // Lookup's own controls take their keys.
        Kind::Party | Kind::Encounters | Kind::Lookup | Kind::Unknown(_) => false,
    }
}
