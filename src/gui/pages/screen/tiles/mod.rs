//! What each kind of tile shows, and its keys.
#[cfg(test)]
use super::tests::rows;
use super::tile::{Body, Room, View};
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

#[derive(Default)]
pub(crate) struct Kept {
    rolls: splat_party::party_sync::live_rolls::Reading,
    pub(crate) section: section::Kept,
}

pub(super) fn asked_in(key: &TabKey) -> crate::trackers::view::AskedIn {
    crate::trackers::view::AskedIn::Tile {
        grid: key.tile.grid.clone(),
        tile: key.local_name(),
    }
}

fn trackers_fault(root: &SplatRoot) -> Option<View> {
    let fault = root.app.trackers.fault()?;
    Some(View::missing(
        fault,
        Some("Open Trackers (Ctrl+T) to mend it."),
    ))
}

fn waits_for_play(root: &SplatRoot, kind: &Kind) -> bool {
    let reads = match kind {
        Kind::Entry(_) | Kind::Lookup => true,
        Kind::Section(Section { target, .. }) => *target != Target::ThisSession,
        _ => false,
    };
    super::rehearsing(root) && !reads
}

pub(super) fn view(room: &mut Room, kind: &Kind) -> View {
    if !room.arranging && waits_for_play(room.root, kind) {
        return View::empty("Play a session to use this tile.", None);
    }
    match kind {
        Kind::Party => party::view(room),
        Kind::Encounters => encounters::view(room),
        Kind::Run => run::view(room),
        Kind::QuickActions(actions) => quick::view(room, actions),
        Kind::Due => due::view(room),
        Kind::Rolls => rolls(room),
        Kind::CurrentScene => section::current_scene(room),
        Kind::Section(section) => section::view(room, section),
        Kind::Lookup => lookup::view(room),
        Kind::Entry(pin) => entries::view(room, pin),
        #[cfg(test)]
        Kind::Unknown { raw, .. } if rows::is(raw) => rows::view(room),
        Kind::Unknown { why, .. } if !room.arranging && *why == Why::SecondLookup => {
            lookup::duplicate(room, why.words())
        }
        Kind::Unknown { why, .. } => View::missing(why.words(), None),
    }
}

fn rolls(room: &mut Room) -> View {
    let connected = room.root.app.settings.account() == crate::settings::Account::Connected;
    let reader = &room.root.app.party.reader;
    if reader.rolls.entries().is_empty() {
        let (words, next) = crate::gui::live_rolls::empty(reader, connected);
        let action = next.filter(|_| !room.arranging).map(|page| {
            let account = page == crate::Page::Settings;
            let label = if account {
                "Open Settings"
            } else {
                "Open Campaign"
            };
            let link = room.link("rolls", label, move |root, window, cx| {
                if account {
                    root.open_account(window, cx);
                } else {
                    root.app.set_campaign_tab(crate::CampaignTab::Link);
                    root.show_page(page, cx);
                }
            });
            link.into_any_element()
        });
        return View::empty(words, action);
    }
    let tab = room.root.pages.screen.tab(&room.key, room.cx);
    let top = tab.body.offset().y >= gpui::px(0.0);
    let reading = (!room.arranging).then_some((&mut tab.kind.rolls, top));
    let reader = &room.root.app.party.reader;
    let history = crate::gui::live_rolls::history(reader, connected, reading, room.cx);
    View::body(Body::Content(history))
}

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
