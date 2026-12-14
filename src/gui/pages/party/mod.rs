//! The Party page and the party bar on the Session page (state: `src/party.rs` (`PartyPage`),
//! `src/party_support/sheets.rs`, `src/party_bar.rs`, `Splat::party_bar`).
pub(crate) mod bar;
mod by_hand;
mod inventory;
mod list;
mod pending;
use pending::Review;
pub(crate) mod sheet;
pub(crate) mod sync_editor;
#[cfg(test)]
pub(crate) mod tests;

use crate::gui::kit::{self, Button, Link};
use crate::gui::theme::colors;
use crate::gui::{SplatRoot, icons};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div, px};
use splat_party_page::PartyHeader;

pub(crate) use by_hand::save_key;
pub(crate) use inventory::escape;

/// This area's GPUI-only state, kept in `root.pages.party`.
#[derive(Default)]
pub struct State {
    review: Review,
    /// The sheet's page (`SHEET_PAGES`).
    pub(crate) page: usize,
    /// `Filter this page`.
    pub(crate) search: String,
    /// The linked member whose filter and editor are on screen.
    reading: Option<splat_party::party::SheetOwner>,
    /// Actual room for the shared overview, after its host and scroll bar take their space.
    sheet_width: std::rc::Rc<std::cell::Cell<gpui::Pixels>>,
    /// The open caret sections and entries of the sheet, by key.
    pub(crate) open: std::collections::HashSet<String>,
    /// The sheet's content entry and character check, for Technical details.
    pub(crate) checked: Option<sheet::Checked>,
    /// What the party bar holds through a fight (`party_bar::Hold`).
    pub(crate) bar_hold: Option<splat_party::party_bar::Hold>,
    /// The party bar's `N more`, a keyboard stop.
    pub(crate) more_focus: Option<gpui::FocusHandle>,
    /// A member was chosen: on a page too narrow for the sheet beside the list, the chosen
    /// sheet takes the list's place until `Back to the party`.
    pub(crate) sheet_open: bool,
    /// The member list's keys and scroll (`kit::KeyList`).
    pub(crate) members: crate::gui::kit::KeyList,
    inventory: kit::KeyList,
    catalog: kit::KeyList,
    stacks: kit::KeptIndex,
    stock_list: Option<gpui::ListState>,
    hovered_stack: Option<u64>,
    focus_inventory: bool,
}

/// Once per frame, before anything draws.
pub(crate) fn poll(root: &mut SplatRoot, _window: &mut Window, _cx: &mut Context<SplatRoot>) {
    // Follow the actual selection. A refresh can also replace the selected character.
    if root.app.page != crate::Page::Party || root.app.party.wants_combat_sync {
        inventory::close(root);
    }
    let party = &root.app.party;
    let selected = party.selected_sheet().and_then(|_| party.selected_owner());
    let state = &mut root.pages.party;
    if root.app.page != crate::Page::Party || !party.unconfirmed() {
        state.review = Review::Closed;
    } else if let Review::Discard(owner) = state.review
        && !party.can_discard(owner)
    {
        state.review = Review::Open;
    }
    if state.reading != selected {
        state.reading = selected;
        state.search.clear();
    }
}

/// The roster, Session bar and DM screen all open a member here. A blocked switch still
/// takes the DM to the form that needs saving, with its words and the previous sheet intact.
pub(crate) fn open_member(root: &mut SplatRoot, id: String, cx: &mut Context<SplatRoot>) {
    root.pages.party.review = Review::Closed;
    inventory::close(root);
    root.app.party.choose(id);
    root.pages.party.sheet_open = root.app.party.by_hand.form.is_none();
    if root.app.page == crate::Page::Party {
        cx.notify();
    } else {
        root.pages.party.members.reset();
        root.show_page(crate::Page::Party, cx);
    }
}

pub(crate) fn review_changes(root: &mut SplatRoot) {
    root.app.page = crate::Page::Party;
    inventory::close(root);
    root.pages.party.review = Review::Open;
}

/// The page.
pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    if root.pages.party.review != Review::Closed {
        return pending::pane(root, cx);
    }
    let (_, session) = root.app.settings.campaign_session();
    let connected = session.is_some();
    let campaign = root.app.campaigns.active_campaign();
    let linked = campaign
        .as_ref()
        .is_some_and(|campaign| campaign.dndbeyond_campaign_id.is_some());
    let widths = Widths::new(root.page_width(window, cx), cx);
    let header = PartyHeader::of(
        &root.app.party,
        connected,
        linked,
        !root.app.party.reader.inventory.open()
            && (!widths.narrow() || root.pages.party.sheet_open),
    );
    let words = header
        .context
        .split_once(' ')
        .map_or(header.context.as_str(), |(_, words)| words)
        .to_owned();
    let context = kit::status(&kit::Status::new(header.icon, words, c.muted)).into_any_element();
    let mut actions = Vec::new();
    if linked && !root.app.party.reader.members.is_empty() {
        let live = root.app.party.combat_sync();
        let local = root.app.party.reader.local_scope();
        actions.push(
            kit::Switch::new("party-combat-sync", "Combat sync", live)
                .blocked(
                    (!live && !connected).then_some("Connect to D&D Beyond in Settings to sync."),
                )
                .on_click(kit::clicked(cx, move |root| {
                    let party = &mut root.app.party;
                    if party.reader.local_scope() == local && party.combat_sync() == live {
                        party.request_combat_sync(!live);
                    }
                }))
                .into_any_element(),
        );
    }
    if header.refresh {
        if header.connect {
            actions.push(
                Link::new("party-connect-to-refresh", "Connect to refresh")
                    .on_click(kit::clicked(cx, |root| {
                        root.app.party_page.wants_settings = true;
                    }))
                    .into_any_element(),
            );
        }
        let refresh_session = session.clone();
        actions.push(
            Button::quiet("party-refresh", "Refresh party")
                .icon(icons::REFRESH)
                .blocked(header.refresh_reason.clone())
                .on_click(kit::clicked(cx, move |root| {
                    if let Some(session) = refresh_session.clone() {
                        let SplatRoot { app, ctx, .. } = root;
                        app.party.reader.refresh_by_hand(session, ctx);
                    }
                }))
                .into_any_element(),
        );
    }
    actions.push(
        Button::quiet("party-add", "Add a character")
            .icon(icons::ADD)
            .on_click(kit::clicked(cx, |root| {
                inventory::close(root);
                root.app.party.by_hand.add();
            }))
            .into_any_element(),
    );
    let mut page =
        kit::v_flex()
            .size_full()
            .child(kit::page_header_with("Party", Some(context), actions));
    if linked
        && connected
        && let Some(reason) = header.refresh_reason.clone()
    {
        page = page.child(kit::secondary_text(reason));
    }
    let lines = {
        let crate::Splat {
            party_page, party, ..
        } = &mut root.app;
        party_page.footer_lines(party, connected, linked)
    };
    // The page's results (an add, a removal) are the whole page's: list and sheet. A sheet or
    // form has a scope of its own inside it.
    let scope = kit::UndoScope::new("party-page");
    let footer = kit::messages::lines(
        "party-footer",
        &scope,
        lines,
        kit::messages::handler(cx, |root, press, _, cx| {
            let crate::Splat {
                party_page, party, ..
            } = &mut root.app;
            if let Some(path) = party_page.footer_press(party, press) {
                root.open_file(&kit::OpenFile::Show(path), cx);
            }
            cx.notify();
        }),
    );
    let body = body(root, connected, linked, widths, window, cx);
    // A note in the by-hand folder that Splat cannot read stops only itself: it is named here.
    let faults = root.app.party.by_hand.faults().iter().map(|fault| {
        let mut message = kit::Message::new(
            kit::Tone::Warning,
            format!("{}: {}", fault.path, fault.reason),
        );
        if let Some(campaign) = &campaign {
            let path = campaign.path.join(&fault.path);
            let id = gpui::ElementId::Path(path.clone().into());
            message = message.action(kit::OpenFile::Show(path).footer_link(id, &fault.path));
        }
        message.into_any_element()
    });
    page.child(
        scope
            .column()
            .flex_1()
            .min_h_0()
            .child(div().flex_1().min_h_0().child(body))
            .children(faults.collect::<Vec<_>>())
            .children(root.app.party.needs_sheet_review().then(|| {
                kit::h_flex().child(
                    Button::quiet("party-review", "Review sheet changes")
                        .line_start()
                        .on_click(kit::clicked(cx, review_changes)),
                )
            }))
            .children(inventory::footer(root, cx))
            .children(footer),
    )
    .children(root.app.party.stopping.as_ref().map(|pending| {
        sync_editor::stop_dialog(
            pending,
            "Stop sync for all linked sheets?",
            |root, stop| root.app.party.answer_stop(stop),
            window,
            cx,
        )
    }))
    .into_any_element()
}

const ROSTER: std::ops::Range<gpui::Pixels> = px(384.0)..px(694.0);

struct Widths {
    room: gpui::Pixels,
    list_width: gpui::Pixels,
    drawn: gpui::Pixels,
    sheet_room: gpui::Pixels,
}

impl Widths {
    fn new(room: gpui::Pixels, cx: &gpui::App) -> Self {
        // The roster takes about half the page unless the DM has dragged its edge.
        let list_width = (room * 0.4 + px(96.0)).clamp(ROSTER.start, ROSTER.end);
        let drawn = kit::edge::column_width(kit::edge::MEMBERS.key(), cx)
            .map_or(list_width, px)
            .clamp(ROSTER.start, ROSTER.end);
        Self {
            room,
            list_width,
            drawn,
            sheet_room: room - drawn - crate::gui::theme::M,
        }
    }

    fn narrow(&self) -> bool {
        self.sheet_room < FORM_LEAST
    }
}

/// The empty states, or the list and the sheet.
fn body(
    root: &mut SplatRoot,
    connected: bool,
    linked: bool,
    widths: Widths,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let narrow = widths.narrow();
    let inventory_open = root.app.party.reader.inventory.open();
    let by_hand = &mut root.app.party.by_hand;
    let hand_members = !by_hand.members().is_empty();
    let hand_open = by_hand.form.is_some();
    // With no linked sheet open, the first member made by hand opens, where it has room beside
    // the list.
    if !narrow
        && !inventory_open
        && !hand_open
        && hand_members
        && (root.app.party.reader.selected.is_none() || root.app.party.reader.members.is_empty())
    {
        let first = by_hand.members()[0].id;
        by_hand.select(first);
    }
    let hand = hand_members || hand_open;
    if !linked && !hand {
        let add = Button::primary("party-empty-add", "Add a character").on_click(kit::clicked(
            cx,
            |root| {
                root.app.party.by_hand.add();
            },
        ));
        let other = if !connected {
            Link::new("party-connect", "Connect D&D Beyond").on_click(kit::clicked(cx, |root| {
                root.app.party_page.wants_settings = true;
            }))
        } else {
            Link::new("party-link", "Link this campaign").on_click(kit::clicked(cx, |root| {
                root.app.party_page.wants_link_page = true;
            }))
        };
        let actions = kit::h_flex()
            .gap(crate::gui::theme::L)
            .child(add)
            .child(other);
        return super::page_empty(
            crate::Page::Party,
            icons::PARTY,
            "This campaign has no party yet",
            Some(if connected {
                "Add each character by hand, or link this campaign to D&D Beyond under Campaign → Link and folder to read their sheets."
            } else {
                "Add each character by hand, or connect your D&D Beyond account to read their sheets."
            }),
            Some(actions.into_any_element()),
        )
        .into_any_element();
    }
    let reader = &root.app.party.reader;
    let empty = reader.members.is_empty() && !hand;
    if empty && !inventory_open {
        if reader.loading() && !reader.loaded {
            return div().into_any_element();
        }
        // Connected, the header's Refresh party reads the party (again); no Connect is offered.
        // Not connected, Connect is the one next step.
        if connected {
            return super::page_empty(
                crate::Page::Party,
                icons::PARTY,
                if reader.loaded {
                    "This campaign has no party members"
                } else {
                    "No characters yet"
                },
                Some("Add characters to the campaign in D&D Beyond, then select Refresh party."),
                Some(
                    Button::secondary("party-empty-inventory", "Party inventory")
                        .on_click(kit::clicked(cx, inventory::open))
                        .into_any_element(),
                ),
            )
            .into_any_element();
        }
        if reader.loaded {
            return super::page_empty(
                crate::Page::Party,
                icons::PARTY,
                "This campaign has no party members",
                Some("Add characters to the campaign in D&D Beyond, then connect to read them."),
                Some(
                    Link::new("party-empty-connect", "Connect D&D Beyond")
                        .on_click(kit::clicked(cx, |root| {
                            root.app.party_page.wants_settings = true;
                        }))
                        .into_any_element(),
                ),
            )
            .into_any_element();
        }
        return super::page_empty(
            crate::Page::Party,
            icons::PARTY,
            "No characters yet",
            Some("Connect to D&D Beyond in Settings to load this party."),
            Some(
                Button::primary("party-none-connect", "Connect D&D Beyond")
                    .on_click(kit::clicked(cx, |root| {
                        root.app.party_page.wants_settings = true;
                    }))
                    .into_any_element(),
            ),
        )
        .into_any_element();
    }
    let tonight = splat_party_page::tonight_words(&root.app.party).map(kit::help);
    // Too narrow for a pane beside the list: the open form, or the chosen linked sheet, takes
    // the list's place.
    let alone = if inventory_open && (narrow || empty) {
        Some(inventory::pane(root, widths.room, window, cx))
    } else if narrow {
        by_hand::pane(root, cx).or_else(|| {
            (root.pages.party.sheet_open && root.app.party.selected_sheet().is_some())
                .then(|| sheet::view(root, connected, widths.room, window, cx))
        })
    } else {
        None
    };
    if let Some(pane) = alone {
        let back = kit::Button::quiet("party-hand-back", "Back to the party")
            .icon(icons::HISTORY_BACK)
            .on_click(kit::clicked(cx, |root| {
                inventory::close(root);
                root.app.party.by_hand.leave();
                if root.app.party.by_hand.form.is_none() {
                    root.pages.party.sheet_open = false;
                }
            }));
        return kit::v_flex()
            .size_full()
            .children(tonight)
            .child(back)
            .child(div().flex_1().min_h_0().child(pane))
            .into_any_element();
    }
    if narrow {
        // No room for a pane beside the list: the list alone, and a row opens its form or its
        // sheet in the list's place.
        let list = list::list(root, widths.room, window, cx);
        return kit::v_flex()
            .size_full()
            .children(tonight)
            .child(div().flex_1().min_h_0().child(list))
            .into_any_element();
    }
    let list = list::list(root, widths.drawn, window, cx);
    let sheet = if inventory_open {
        inventory::pane(root, widths.sheet_room, window, cx)
    } else {
        by_hand::pane(root, cx)
            .unwrap_or_else(|| sheet::view(root, connected, widths.sheet_room, window, cx))
    };
    kit::v_flex()
        .size_full()
        .children(tonight)
        .child(
            kit::Columns::new("party-columns")
                .column(widths.list_width, ROSTER, list)
                .saved(kit::edge::MEMBERS)
                .rest(div().size_full().pl(crate::gui::theme::M).child(sheet)),
        )
        .into_any_element()
}

/// The least room of the form made by hand beside the list: its widest line of numbers.
const FORM_LEAST: gpui::Pixels = px(320.0);

/// The party bar on the Session page while a session is played (`Splat::party_bar`), or `None`.
/// It also sets `sessions.party_hidden`.
pub(crate) fn render_bar(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let app = &mut root.app;
    let here = app.page == crate::Page::Sessions
        && app.campaigns.active_campaign().is_some()
        && app.party.has_members();
    let shows = here && app.sessions.party_bar_shows();
    app.sessions.party_hidden = here && !shows;
    if !shows {
        return None;
    }
    Some(bar::render(root, window, cx))
}
