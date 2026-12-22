//! What each kind of tile shows, and its keys.
use super::tile::{self, Body, Room, View};
use crate::gui::{SplatRoot, kit};
use crate::screen::{Kind, Section, TabKey, Target, Why};
use gpui::{Context, IntoElement, Window};

mod due;
mod encounters;
pub(super) mod entries;
pub(super) mod lookup;
pub(super) mod party;
pub(super) mod quick;
mod run;
pub(super) mod section;
#[cfg(test)]
pub(crate) mod test_rows;

#[cfg(test)]
pub(crate) use due::NOTHING_DUE;
pub(super) use encounters::result as encounter_result;
#[cfg(test)]
pub(crate) use encounters::{NAME_LEAST, NOTHING_LEFT};
#[cfg(test)]
pub(crate) use quick::NONE_CHOSEN;
#[cfg(test)]
pub(super) use section::editor_of;
pub(crate) use section::{Composing, Offered, poll_editor};
pub(super) use section::{composing_in, save_key};

/// What a tab keeps from frame to frame.
#[derive(Default)]
pub(crate) struct Kept {
    rolls: splat_party::party_sync::live_rolls::Reading,
    pub(crate) section: section::Kept,
}

/// The name of a tab for the trackers, which keep what was pressed in it.
pub(super) fn asked_in(key: &TabKey) -> crate::trackers::view::AskedIn {
    crate::trackers::view::AskedIn::Tile {
        grid: key.tile.grid.clone(),
        tile: key.local_name(),
    }
}

/// The tile's fault when the trackers cannot be read.
fn trackers_fault(root: &SplatRoot) -> Option<View> {
    let fault = root.app.trackers.fault()?;
    Some(View::missing(
        fault,
        Some("Open Trackers (Ctrl+T) to mend it."),
    ))
}

/// Before play only the readers of the campaign and Lookup take input.
fn waits_for_play(root: &SplatRoot, kind: &Kind) -> bool {
    let reads = match kind {
        Kind::Entry(_) | Kind::Lookup => true,
        Kind::Section(Section { target, .. }) => *target != Target::ThisSession,
        _ => false,
    };
    super::rehearsing(root) && !reads
}

pub(super) fn view(
    root: &mut SplatRoot,
    kind: &Kind,
    room: &Room,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> View {
    if !room.arranging && waits_for_play(root, kind) {
        return View::empty("Play a session to use this tile.", None);
    }
    match kind {
        Kind::Party => party::view(root, room, window, cx),
        Kind::Encounters => encounters::view(root, room, window, cx),
        Kind::Run => run::view(root, room, window, cx),
        Kind::QuickActions(actions) => quick::view(root, actions, room, window, cx),
        Kind::Due => due::view(root, room, window, cx),
        Kind::Rolls => rolls(root, room, cx),
        Kind::CurrentScene => section::current_scene(root, room, cx),
        Kind::Section(section) => section::view(root, section, room, window, cx),
        Kind::Lookup => lookup::view(root, room, window, cx),
        Kind::Entry(pin) => entries::view(root, pin, room, cx),
        #[cfg(test)]
        Kind::Unknown { raw, .. } if test_rows::is(raw) => test_rows::view(root, room, window, cx),
        Kind::Unknown { why, .. } if !room.arranging && *why == Why::SecondLookup => {
            lookup::duplicate(root, room, why.words(), cx)
        }
        Kind::Unknown { why, .. } => View::missing(why.words(), None),
    }
}

/// The dice rolls that D&D Beyond sent.
fn rolls(root: &mut SplatRoot, room: &Room, cx: &mut Context<SplatRoot>) -> View {
    let connected = root.app.settings.account() == crate::settings::Account::Connected;
    let reader = &root.app.party.reader;
    if reader.rolls.entries().is_empty() {
        let (words, next) = crate::gui::live_rolls::empty(reader, connected);
        let action = next.filter(|_| !room.arranging).map(|page| {
            let account = page == crate::Page::Settings;
            let label = if account {
                "Open Settings"
            } else {
                "Open Campaign"
            };
            let open = tile::on(&room.key, cx, move |root, _, window, cx| {
                if account {
                    root.open_account(window, cx);
                } else {
                    root.app.set_campaign_tab(crate::CampaignTab::Link);
                    root.show_page(page, cx);
                }
            });
            let id = format!("rolls-{}", room.key.element_name());
            kit::Link::new(id, label).on_click(open).into_any_element()
        });
        return View::empty(words, action);
    }
    let tab = root.pages.screen.tab(&room.key, cx);
    let top = tab.body.offset().y >= gpui::px(0.0);
    let reading = (!room.arranging).then_some((&mut tab.kind.rolls, top));
    let reader = &root.app.party.reader;
    View::body(Body::Content(crate::gui::live_rolls::history(
        reader, connected, reading, cx,
    )))
}

/// A key that no field took. `own` says that the tile holds the keyboard and not a control in it.
pub(super) fn key(
    root: &mut SplatRoot,
    held: &TabKey,
    kind: &Kind,
    key: &str,
    own: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    if waits_for_play(root, kind) || matches!(kind, Kind::Lookup) {
        return false;
    }
    let lists = matches!(kind, Kind::Party | Kind::Encounters | Kind::Due);
    if own && !lists && kit::scroll::key_step(&root.pages.screen.tab(held, cx).body, key, window) {
        return true;
    }
    match kind {
        Kind::Run if key == "enter" && own => {
            let page = match root.app.encounters.has_run() {
                true => crate::Page::Run,
                false => crate::Page::Encounters,
            };
            root.show_page(page, cx);
            true
        }
        Kind::QuickActions(actions) => quick::key(root, held, actions, key),
        Kind::Section(section) => section::key(root, held, section, key, own, window, cx),
        _ => false,
    }
}
