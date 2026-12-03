//! One module for each tile kind. A kind gives the tile contract (`super::tile`) its [`View`],
//! keeps what it needs from frame to frame in [`Kept`], and takes the keys its tile gets while
//! it holds the keyboard. A kind this Splat has not built shows `This tile needs a newer
//! Splat.` and keeps its JSON (`screen::Unknown`).
use super::tile::{Body, Room, View};
use crate::gui::SplatRoot;
use crate::screen::{Kind, Tile};
use gpui::{Context, Window};

mod due;
mod party;
mod quick;
mod run;

#[cfg(test)]
pub(crate) use due::NOTHING_DUE;
#[cfg(test)]
pub(crate) use party::PARTY_WORK;
#[cfg(test)]
pub(crate) use quick::NONE_CHOSEN;

/// The words of a tile whose kind this Splat cannot show.
pub(super) const NEEDS_NEWER: &str = "This tile needs a newer Splat.";

/// What each kind keeps from frame to frame, in its tile's window state (`TileState`).
#[derive(Default)]
pub(crate) struct Kept {
    pub(crate) party: party::Kept,
    pub(crate) quick: quick::Kept,
    pub(crate) due: due::Kept,
}

/// A kind's settings in progress, kept by the page while its settings dialog is open
/// (`super::settings`): one variant for each kind that has settings, holding its own module's
/// draft type. A kind with no variant has no settings, and its tile has no `Settings`.
pub(crate) enum Draft {
    QuickActions(quick::Draft),
}

impl Draft {
    /// A draft of `kind`'s settings as they are now, or `None` for a kind with none.
    pub(super) fn of(kind: &Kind) -> Option<Self> {
        match kind {
            Kind::QuickActions(quick) => Some(Self::QuickActions(quick::Draft::of(quick))),
            Kind::Party | Kind::Run | Kind::Due | Kind::Unknown(_) => None,
        }
    }

    /// The kind with the draft's settings, to write (`Arrange::Settings`), or why `Save` waits
    /// (a heading not chosen yet).
    pub(super) fn kind(&self) -> Result<Kind, &'static str> {
        match self {
            Self::QuickActions(draft) => Ok(draft.kind()),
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
    let draft = super::settings::draft(root)?;
    match draft {
        Draft::QuickActions(draft) => Some(quick::form(root, draft, cx)),
    }
}

/// The lines of `tile`'s footer that its kind's data owner issued (`TileMessages`: a kept result
/// of the owner's store, or its typed answer).
pub(super) fn footer<'f>(
    root: &SplatRoot,
    _key: &crate::screen::TileKey,
    tile: &Tile,
    frame: &'f crate::design::outcome::PaneFrame,
    lines: &mut super::tile::TileMessages<'f>,
) {
    use crate::trackers::view::ActOn;
    match &tile.kind {
        Kind::QuickActions(quick) if !quick.actions.is_empty() => {
            trackers_footer(root, frame, lines, |on| match on {
                ActOn::Action(label) => quick.actions.iter().any(|chosen| chosen.label == *label),
                ActOn::Notice => false,
            })
        }
        Kind::Due => trackers_footer(root, frame, lines, |on| *on == ActOn::Notice),
        Kind::QuickActions(_) | Kind::Party | Kind::Run | Kind::Unknown(_) => {}
    }
}

/// The trackers' lines in a tile that offers some of their acts: why their last act recorded
/// nothing, and their one kept result while its act is one this tile offers (`offers`). Each
/// line is the trackers' own (`trackers::view::reason`, `kept`), so Trackers and the tile show
/// one result, and its press comes back to the trackers.
fn trackers_footer<'f>(
    root: &SplatRoot,
    frame: &'f crate::design::outcome::PaneFrame,
    lines: &mut super::tile::TileMessages<'f>,
    offers: impl Fn(&crate::trackers::view::ActOn) -> bool,
) {
    use crate::trackers::view;
    let trackers = &root.app.trackers;
    if let Some(fault) = view::reason(trackers) {
        lines.answer(crate::design::outcome::FaultMessage::new(&fault));
    }
    if trackers.newest_on().is_some_and(|on| offers(&on))
        && let Some(line) = view::kept(frame, trackers, view::Room::Short)
    {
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

/// A press of a footer line the kind's owner issued: back to that owner, by its ticket.
pub(super) fn press(
    root: &mut SplatRoot,
    _key: &crate::screen::TileKey,
    tile: &Tile,
    press: crate::design::outcome::Press<super::tile::TileAct>,
    _cx: &mut Context<SplatRoot>,
) {
    match &tile.kind {
        Kind::QuickActions(_) | Kind::Due => {
            use crate::trackers::view::{TrackerPress, footer_press};
            let super::tile::TileAct::Choice(at) = press.id else {
                return;
            };
            let mut act = None;
            footer_press(
                &root.app.trackers,
                TrackerPress::ALL.get(at).copied(),
                &mut act,
            );
            if let Some(act) = act {
                root.app.trackers.press_in_view(act);
            }
        }
        Kind::Party | Kind::Run | Kind::Unknown(_) => {}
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
        Kind::Run => run::view(root, room, cx),
        Kind::QuickActions(quick) => quick::view(root, quick, room, window, cx),
        Kind::Due => due::view(root, room, cx),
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
        Kind::Party | Kind::Due | Kind::Unknown(_) => false,
        Kind::Run => run::key(root, key, own, cx),
        Kind::QuickActions(quick) => quick::key(root, quick, key),
    }
}
