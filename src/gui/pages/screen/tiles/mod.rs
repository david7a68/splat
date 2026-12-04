//! One module for each tile kind. A kind gives the tile contract (`super::tile`) its [`View`],
//! keeps what it needs from frame to frame in [`Kept`], and takes the keys its tile gets while
//! it holds the keyboard. A kind this Splat has not built shows `This tile needs a newer
//! Splat.` and keeps its JSON (`screen::Unknown`).
use super::tile::{Body, Room, View};
use crate::gui::SplatRoot;
use crate::screen::{Kind, Tile, TileKey};
use gpui::{Context, Window};

mod due;
mod encounters;
pub(super) mod entries;
pub(super) mod lookup;
mod party;
mod quick;
mod run;
mod section;
#[cfg(test)]
pub(crate) mod test_rows;

#[cfg(test)]
pub(super) use section::editor_of;
pub(crate) use section::{Composing, Offered, composing, session_editor};
pub(super) use section::{save_key, take_keyboard};

#[cfg(test)]
pub(crate) use due::NOTHING_DUE;
#[cfg(test)]
pub(crate) use encounters::{NAME_LEAST, NOTHING_LEFT};
#[cfg(test)]
pub(crate) use party::PARTY_WORK;
#[cfg(test)]
pub(crate) use quick::NONE_CHOSEN;

/// What each kind keeps from frame to frame, in its tile's window state (`TileState`).
#[derive(Default)]
pub(crate) struct Kept {
    pub(crate) party: party::Kept,
    pub(crate) quick: quick::Kept,
    pub(crate) due: due::Kept,
    pub(crate) encounters: encounters::Kept,
    pub(crate) section: section::Kept,
    /// The entry tile's tabs' scroll, its Reader's scroll place and its `+` search.
    pub(crate) entries: entries::Kept,
}

impl Kept {
    /// The tile left the screen (`screen::tiles_hidden`: another grid, Arrange, another page):
    /// what lives only while a kind's view shows ends with it. Each kind is named here, so a new
    /// one decides. A section tile keeps nothing of that kind: its editor and scroll place stay
    /// for the grid, and its `/` menu is the Sessions note's, which ends in its owner.
    pub(crate) fn hidden(&mut self) {
        // The quick-action and Due tiles keep only caches by revision.
        let Self {
            party: _,
            quick: _,
            due: _,
            encounters: _,
            section: _,
            entries,
        } = self;
        entries.hidden();
    }
}

/// A kind's settings in progress, kept by the page while its settings dialog is open
/// (`super::settings`): one variant for each kind that has settings, holding its own module's
/// draft type. A kind with no variant has no settings, and its tile has no `Settings`.
pub(crate) enum Draft {
    QuickActions(quick::Draft),
    Section(section::Settings),
}

impl Draft {
    /// A draft of `kind`'s settings as they are now, or `None` for a kind with none.
    pub(super) fn of(kind: &Kind) -> Option<Self> {
        match kind {
            Kind::QuickActions(quick) => Some(Self::QuickActions(quick::Draft::of(quick))),
            Kind::Section(section) => Some(Self::Section(section::Settings::of(section))),
            Kind::Party
            | Kind::Encounters
            | Kind::Run
            | Kind::Due
            | Kind::Lookup
            | Kind::Entries(_)
            | Kind::Unknown(_) => None,
        }
    }

    /// The kind with the draft's settings, to write (`Arrange::Settings`), or why `Save` waits
    /// (a heading not chosen yet).
    pub(super) fn kind(&self) -> Result<Kind, &'static str> {
        match self {
            Self::QuickActions(draft) => Ok(draft.kind()),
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
    match super::settings::draft(root)? {
        Draft::QuickActions(draft) => Some(quick::form(root, draft, cx)),
        Draft::Section(_) => section::settings_form(root, cx),
    }
}

/// The lines of `tile`'s footer that its kind's data owner issued (`TileMessages`: a kept result
/// of the owner's store, or its typed answer). A section tile has none: its stops are its body,
/// and its note's draft answers in the note.
pub(super) fn footer<'f>(
    root: &mut SplatRoot,
    key: &crate::screen::TileKey,
    tile: &Tile,
    frame: &'f crate::design::outcome::PaneFrame,
    lines: &mut super::tile::TileMessages<'f>,
    cx: &mut Context<SplatRoot>,
) {
    match &tile.kind {
        Kind::Encounters => encounters::footer(root, frame, lines),
        Kind::QuickActions(quick) if !quick.is_empty() => {
            let owns = quick::owns_newest(root, quick, key, cx);
            trackers_footer(root, key, frame, lines, owns);
        }
        Kind::Due => {
            let owns = due::owns_newest(root, key, cx);
            trackers_footer(root, key, frame, lines, owns);
        }
        #[cfg(test)]
        Kind::Unknown(unknown) if unknown.word() == Some(test_rows::WORD) => {
            test_rows::footer(root, &key.tile().0, frame, lines);
        }
        // The entry tile's pin results are the DM screen file's own (`Footer::Tile`).
        Kind::QuickActions(_)
        | Kind::Party
        | Kind::Run
        | Kind::Section(_)
        | Kind::Lookup
        | Kind::Entries(_)
        | Kind::Unknown(_) => {}
    }
}

/// The view of tile `key` as the trackers name it: a press in the tile is asked in it, and only
/// the tile shows why that act recorded nothing (`trackers::view::reason`).
fn asked_in(key: &TileKey) -> crate::trackers::view::AskedIn {
    crate::trackers::view::AskedIn::Tile {
        grid: key.grid().0.clone(),
        tile: key.tile().0.clone(),
    }
}

/// The trackers' lines in tile `key`, which offers some of their acts: why the act pressed in
/// this tile recorded nothing, and their one kept result while its act is one this tile offers
/// (`owns`, from the kind's kept work). Each line is the trackers' own
/// (`trackers::view::reason`, `kept`), so Trackers and the tile show one result, and its press
/// comes back to the trackers by its ticket.
fn trackers_footer<'f>(
    root: &SplatRoot,
    key: &TileKey,
    frame: &'f crate::design::outcome::PaneFrame,
    lines: &mut super::tile::TileMessages<'f>,
    owns: bool,
) {
    use crate::trackers::view;
    let trackers = &root.app.trackers;
    if let Some(fault) = view::reason(trackers, &asked_in(key)) {
        lines.answer(crate::design::outcome::FaultMessage::new(&fault));
    }
    if owns && let Some(line) = view::kept(frame, trackers, view::Room::Short) {
        lines.kept(line.map(|press| super::tile::TileAct::Choice(press.at())));
    }
}

/// Why the trackers show nothing: `Trackers.md` or a house rule note cannot be read, in the
/// trackers' words.
fn trackers_fault(trackers: &crate::trackers::Trackers) -> Option<gpui::SharedString> {
    use crate::trackers::TrackerFault;
    let fault = match (&trackers.unreadable, &trackers.rules.unreadable) {
        (Some(error), _) => TrackerFault::LedgerUnreadable(error.clone()),
        (None, Some(error)) => TrackerFault::NotesUnreadable(error.clone()),
        (None, None) => return None,
    };
    Some(
        crate::design::outcome::fault_words(&fault)
            .to_string()
            .into(),
    )
}

/// A press of a footer line the kind's owner issued: back to that owner, with the ticket of the
/// line it was made on (a press with none does nothing).
pub(super) fn press(
    root: &mut SplatRoot,
    key: &crate::screen::TileKey,
    tile: &Tile,
    press: crate::design::outcome::Press<super::tile::TileAct>,
    _cx: &mut Context<SplatRoot>,
) {
    match &tile.kind {
        Kind::Encounters => encounters::press(root, key, press),
        Kind::QuickActions(_) | Kind::Due => {
            use crate::trackers::view::TrackerPress;
            let (super::tile::TileAct::Choice(at), Some(ticket)) = (press.id, &press.ticket) else {
                return;
            };
            if let Some(pressed) = TrackerPress::ALL.get(at).copied() {
                // The ticket says the line is the one drawn; the press carries its owner.
                let asker = root.app.trackers.asker(asked_in(key));
                root.app.trackers.press_footer(pressed, ticket, asker);
            }
        }
        #[cfg(test)]
        Kind::Unknown(unknown) if unknown.word() == Some(test_rows::WORD) => {
            test_rows::footer_press(root, press);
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
        Kind::QuickActions(quick) => quick::view(root, quick, room, window, cx),
        Kind::Due => due::view(root, room, window, cx),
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
        | Kind::QuickActions(_)
        | Kind::Due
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
        Kind::QuickActions(quick) => quick::key(root, held, quick, key, cx),
        Kind::Section(section) => section::key(root, held, section, key, own, window, cx),
        Kind::Entries(_) => entries::key(root, held, key, cx),
        // Lookup's own controls take their keys.
        Kind::Party | Kind::Encounters | Kind::Due | Kind::Lookup | Kind::Unknown(_) => false,
    }
}
