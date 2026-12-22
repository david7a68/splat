//! One module for each tile kind. A kind gives the tile contract (`super::tile`) its [`View`],
//! keeps what it needs from frame to frame in [`Kept`], and takes the keys its tile gets while
//! it holds the keyboard. A kind this Splat has not built shows `This tile needs a newer
//! Splat.` and keeps its JSON (`screen::Unknown`).
use super::tile::{Body, Room, View};
use crate::gui::SplatRoot;
use crate::screen::{Kind, TabKey};
use gpui::{Context, IntoElement, Window};

mod due;
mod encounters;
pub(super) use encounters::result as encounter_result;
pub(super) mod entries;
pub(super) mod lookup;
pub(super) mod party;
pub(super) mod quick;
mod run;
pub(super) mod section;
#[cfg(test)]
pub(crate) mod test_rows;

#[cfg(test)]
pub(super) use section::editor_of;
pub(crate) use section::{Composing, Offered, poll_editor};
pub(super) use section::{composing_in, save_key};

#[cfg(test)]
pub(crate) use due::NOTHING_DUE;
#[cfg(test)]
pub(crate) use encounters::{NAME_LEAST, NOTHING_LEFT};
#[cfg(test)]
pub(crate) use party::PARTY_WORK;
#[cfg(test)]
pub(crate) use quick::NONE_CHOSEN;

// Each scrolled tab pins its own read-only list. A change of campaign, account or played
// session invalidates that snapshot by revision. Only the reader can receive or clear a roll.
impl super::ViewState for splat_party::party_sync::live_rolls::Reading {}

crate::view_state! {
    /// What each kind keeps from frame to frame, in its tab's window state (`TabState`). Each
    /// kind declares its own with `view_state!`, so one declared another way does not fit here.
    #[derive(Default)]
    pub(crate) struct Kept {
        pub(crate) party: party::Kept,
        pub(crate) rolls: splat_party::party_sync::live_rolls::Reading,
        pub(crate) quick: quick::Kept,
        pub(crate) due: due::Kept,
        pub(crate) encounters: encounters::Kept,
        pub(crate) section: section::Kept,
    }
}

/// The form of the settings draft open (`super::settings::draft`): its fields edit that draft
/// and nothing else (`super::settings::draft_mut`, at the field's event), so `Cancel` leaves the
/// file as it was. Each kind draws its own fields from the kit.
pub(super) fn settings_form(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<gpui::AnyElement> {
    match super::settings::draft(root)? {
        super::settings::DraftRef::QuickActions(draft) => {
            Some(quick::form(root, draft, window, cx))
        }
        super::settings::DraftRef::Section(settings) => {
            let settings = settings.clone();
            section::settings_form(root, &settings, cx)
        }
    }
}

/// The lines the tab sends to the page footer that its kind's data owner issued (`TileMessages`: a kept result
/// of the owner's store, or its typed answer). A section tile has none: its stops are its body,
/// and its note's draft answers in the note.
pub(super) fn footer<'f>(
    root: &mut SplatRoot,
    key: &crate::screen::TabKey,
    kind: &Kind,
    frame: &'f crate::design::outcome::PaneFrame,
    lines: &mut super::tile::TileMessages<'f>,
) {
    if waits_for_play(root, kind) {
        return;
    }
    match kind {
        Kind::Party => party::footer(root, key, frame, lines),
        #[cfg(test)]
        Kind::Unknown(unknown) if unknown.word() == Some(test_rows::WORD) => {
            test_rows::footer(root, &key.tile().0, frame, lines);
        }
        // The entry tile's pin results are the DM screen file's own (`screen::DmScreen::footer`).
        Kind::QuickActions(_)
        | Kind::Due
        | Kind::Encounters
        | Kind::Run
        | Kind::Rolls
        | Kind::CurrentScene
        | Kind::Section(_)
        | Kind::Lookup
        | Kind::Entry(_)
        | Kind::Unknown(_) => {}
    }
}

/// The view of tile `key` as the trackers name it: a press in the tile is asked in it.
pub(super) fn asked_in(key: &TabKey) -> crate::trackers::view::AskedIn {
    crate::trackers::view::AskedIn::Tile {
        grid: key.grid().0.clone(),
        tile: key.local_name(),
    }
}

const TRACKERS_REPAIR: &str = "Open Trackers (Ctrl+T) to mend it.";

/// A press of a footer line the kind's owner issued: back to that owner, with the ticket of the
/// line it was made on (a press with none does nothing).
pub(super) fn press(
    root: &mut SplatRoot,
    kind: &Kind,
    press: crate::design::outcome::Press<super::tile::TileAct>,
    cx: &mut Context<SplatRoot>,
) {
    if waits_for_play(root, kind) {
        return;
    }
    match kind {
        Kind::Party => party::press(root, press, cx),
        #[cfg(test)]
        Kind::Unknown(unknown) if unknown.word() == Some(test_rows::WORD) => {
            test_rows::footer_press(root, press);
        }
        // The entry tile's pin results are the DM screen file's own (`screen::DmScreen::footer`).
        Kind::QuickActions(_)
        | Kind::Due
        | Kind::Encounters
        | Kind::Run
        | Kind::Rolls
        | Kind::CurrentScene
        | Kind::Section(_)
        | Kind::Lookup
        | Kind::Entry(_)
        | Kind::Unknown(_) => {}
    }
}

/// Before play only the campaign readers and Lookup take input.
fn waits_for_play(root: &SplatRoot, kind: &Kind) -> bool {
    super::rehearsing(root)
        && !matches!(
            kind,
            Kind::Entry(_)
                | Kind::Lookup
                | Kind::Section(crate::screen::Section {
                    target: crate::screen::Target::Note(_),
                    ..
                })
        )
}

/// What `tile`'s kind shows in `room`.
pub(super) fn view(
    root: &mut SplatRoot,
    kind: &Kind,
    room: &Room,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> View {
    if !room.arranging && waits_for_play(root, kind) {
        return View::body(Body::Empty {
            words: "Play a session to use this tile.".into(),
            action: None,
        });
    }
    match kind {
        Kind::Party => party::view(root, room, window, cx),
        Kind::Encounters => encounters::view(root, room, window, cx),
        Kind::Run => run::view(root, room, window, cx),
        Kind::QuickActions(quick) => quick::view(root, quick, room, window, cx),
        Kind::Due => due::view(root, room, window, cx),
        Kind::Rolls => {
            let reader = &root.app.party.reader;
            // An unlinked campaign has no reader scope even if the account is connected.
            let connected = root.app.settings.account() == crate::settings::Account::Connected;
            if reader.rolls.entries().is_empty() {
                let (words, next) = crate::gui::live_rolls::empty(reader, connected);
                let action = next.filter(|_| !room.arranging).map(|page| {
                    let label = if page == crate::Page::Settings {
                        "Open Settings"
                    } else {
                        "Open Campaign"
                    };
                    crate::gui::kit::Link::new(format!("rolls-{}", room.key.element_name()), label)
                        .on_click(super::tile::on(
                            root,
                            &room.key,
                            cx,
                            move |root, _, window, cx| {
                                if page == crate::Page::Settings {
                                    root.open_account(window, cx);
                                } else {
                                    root.app.set_campaign_tab(crate::CampaignTab::Link);
                                    root.show_page(page, cx);
                                }
                            },
                        ))
                        .into_any_element()
                });
                return View::body(Body::Empty {
                    words: words.into(),
                    action,
                });
            }
            let tab = root.pages.screen.tab(&room.key, cx);
            let top = tab.body.offset().y >= gpui::px(0.0);
            View::body(Body::Content(crate::gui::live_rolls::history(
                &root.app.party.reader,
                connected,
                (!room.arranging).then_some((&mut tab.kind.rolls, top)),
                cx,
            )))
        }
        Kind::CurrentScene => section::current_scene(root, room, cx),
        Kind::Section(section) => section::view(root, section, room, window, cx),
        Kind::Lookup => lookup::view(root, room, window, cx),
        Kind::Entry(pin) => entries::view(root, pin, room, cx),
        #[cfg(test)]
        Kind::Unknown(unknown) if unknown.word() == Some(test_rows::WORD) => {
            test_rows::view(root, room, window, cx)
        }
        Kind::Unknown(unknown)
            if !room.arranging && unknown.why() == &crate::screen::CannotShow::SecondLookup =>
        {
            lookup::duplicate(root, room, unknown.words().into(), cx)
        }
        Kind::Unknown(unknown) => View::body(Body::Missing {
            words: unknown.words().into(),
            next: None,
        }),
    }
}

/// A key of the kind's own, as GPUI writes it (`ctrl-tab`, `alt-n`), while `tile` (named by
/// `held`) holds the keyboard; `own` when the tile itself has
/// it (not a row or a control in it, whose Enter is its own). Up and Down in rows are the
/// contract's (`tile::step_rows`). True when the kind took it.
pub(super) fn key(
    root: &mut SplatRoot,
    held: &TabKey,
    kind: &Kind,
    key: &str,
    own: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    if waits_for_play(root, kind) {
        return false;
    }
    match kind {
        // Lists and Lookup own their navigation. Every other body scrolls
        // with the tile focused, without taking keys from a field or button.
        Kind::Party | Kind::Encounters | Kind::Due | Kind::Lookup => false,
        _ if own
            && crate::gui::kit::scroll::key_step(
                &root.pages.screen.tab(held, cx).body,
                key,
                window,
            ) =>
        {
            true
        }
        Kind::Run => run::key(root, key, own, cx),
        Kind::QuickActions(quick) => quick::key(root, held, quick, key, cx),
        Kind::Section(section) => section::key(root, held, section, key, own, window, cx),
        Kind::CurrentScene | Kind::Rolls | Kind::Entry(_) | Kind::Unknown(_) => false,
    }
}
