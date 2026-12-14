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
use splat_party::combat_sync::view::RestOpen;
use splat_party_page::PartyHeader;

pub(crate) use by_hand::save_key;
pub(crate) use inventory::escape;

/// This area's GPUI-only state, kept in `root.pages.party`.
#[derive(Default)]
pub struct State {
    review: Review,
    /// One request from either Add control, consumed by the new character form.
    focus_name: bool,
    /// The sheet's page (`SHEET_PAGES`).
    pub(crate) page: usize,
    /// `Filter this page`.
    pub(crate) search: String,
    /// The linked member whose filter and editor are on screen.
    reading: Option<splat_party::party::SheetOwner>,
    /// A DM screen request follows only this sheet, through a pending read
    /// or until the DM closes the form which prevented opening the short rest.
    choose_dice: Option<(splat_party::party::SheetOwner, RestOpen)>,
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
    hovered_bar: Option<gpui::ElementId>,
    /// The member list's keys and scroll (`kit::KeyList`).
    pub(crate) members: crate::gui::kit::KeyList,
    inventory: kit::KeyList,
    catalog: kit::KeyList,
    stacks: kit::KeptIndex,
    stock_list: Option<gpui::ListState>,
    hovered_stack: Option<u64>,
    focus_inventory: bool,
    /// A narrower window can temporarily replace inventory with a member, without
    /// abandoning a stack count or the current catalogue search.
    inventory_visible: bool,
}

/// Once per frame, before anything draws.
pub(crate) fn poll(root: &mut SplatRoot, _window: &mut Window, _cx: &mut Context<SplatRoot>) {
    // Follow the actual selection. A refresh can also replace the selected character.
    // A page change leaves the inventory, its filter and its scroll with this
    // party. A new campaign or sign-in replaces the reader and its inventory.
    if root.app.party.wants_combat_sync {
        root.app.party_sheet_open = true;
        root.pages.party.focus_inventory = false;
    } else if root.app.page != crate::Page::Party {
        root.pages.party.hovered_stack = None;
        root.pages.party.focus_inventory = false;
    }
    let party = &root.app.party;
    let selected = party.selected_sheet().and_then(|_| party.selected_owner());
    let state = &mut root.pages.party;
    if root.app.page != crate::Page::Party || state.choose_dice.map(|(owner, _)| owner) != selected
    {
        state.choose_dice = None;
    }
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
    root.app.party.choose(id);
    show_selected(root);
    if root.app.page == crate::Page::Party {
        cx.notify();
    } else {
        root.pages.party.members.reset();
        root.show_page(crate::Page::Party, cx);
    }
}

/// Rest answers in both the plan and the DM screen go to their owner. A request to
/// choose dice opens the sheet's own editor, leaving Combat sync up to the DM.
pub(crate) fn press_rest(
    root: &mut SplatRoot,
    pressed: crate::rests::RestPress,
    ticket: Option<crate::design::results::Ticket>,
    cx: &mut Context<SplatRoot>,
) {
    let ctx = root.ctx.clone();
    let Some(id) = root.app.rest_press(pressed, ticket, &ctx) else {
        return;
    };
    open_member(root, id.clone(), cx);
    let party = &mut root.app.party;
    if party.selected_sheet() == Some(id.as_str()) {
        root.pages.party.choose_dice = party
            .selected_owner()
            .map(|owner| (owner, RestOpen::Waiting));
        party.wants_combat_sync = true;
    }
}

/// A row and a history step reveal the same sheet, including in a narrow window.
pub(crate) fn show_selected(root: &mut SplatRoot) {
    root.pages.party.review = Review::Closed;
    root.pages.party.focus_inventory = false;
    root.app.party_sheet_open = root.app.party.by_hand.form.is_none();
}

pub(super) const NEW_CHARACTER: &str = "New character";

fn new_character(id: &'static str, primary: bool, cx: &Context<SplatRoot>) -> Button {
    Button::primary_when(primary, id, NEW_CHARACTER)
        .opens_form()
        .on_click(kit::clicked(cx, by_hand::add))
}

/// Ctrl+N and the buttons on the roster or empty page open the same guarded form.
pub(super) fn new_item(root: &mut SplatRoot) {
    let party = &root.app.party;
    if root.pages.party.review == Review::Closed
        && party.stopping.is_none()
        && (party.has_members() || (party.by_hand.form.is_none() && !party.reader.loading()))
    {
        by_hand::add(root);
    }
}

pub(crate) fn review_changes(root: &mut SplatRoot) {
    root.app.page = crate::Page::Party;
    root.pages.party.focus_inventory = false;
    root.pages.party.review = Review::Open;
}

/// Keep the sign-in action recognisable and name its destination before leaving Party.
fn connect(id: &'static str, cx: &Context<SplatRoot>) -> Link {
    Link::new(id, "Connect D&D Beyond")
        .hint("Open Settings to connect. Press Alt+Left to return to Party.")
        .on_click(kit::clicked(cx, |root| {
            root.app.party_page.wants_settings = true
        }))
}

/// The same read, lock and reason in the header, in an empty party and in review.
fn refresh_party(header: &PartyHeader, cx: &mut Context<SplatRoot>) -> AnyElement {
    if header.connect {
        return connect("party-connect-to-refresh", cx).into_any_element();
    }
    Button::quiet("party-refresh", "Refresh party")
        .icon(icons::REFRESH)
        .blocked(header.refresh_reason.clone())
        .on_click(kit::clicked(cx, |root| {
            if let Some(session) = root.app.settings.campaign_session().1 {
                root.app.party.reader.refresh_by_hand(session, &root.ctx);
            }
        }))
        .into_any_element()
}

/// The page.
pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let reviewing = root.pages.party.review != Review::Closed;
    let (_, session) = root.app.settings.campaign_session();
    let connected = session.is_some();
    let campaign = root.app.campaigns.active_campaign();
    let linked = campaign
        .as_ref()
        .is_some_and(|campaign| campaign.dndbeyond_campaign_id.is_some());
    let widths = Widths::new(root.page_width(window, cx), cx);
    root.pages.party.inventory_visible = root.app.party.reader.inventory.open()
        && !reviewing
        && root.app.party.by_hand.form.is_none()
        && (!root.app.party_sheet_open || widths.beside_inventory());
    let header = PartyHeader::of(
        &root.app.party,
        connected,
        linked,
        !reviewing
            && (!root.pages.party.inventory_visible || widths.beside_inventory())
            && (!widths.narrow() || root.app.party_sheet_open),
    );
    let color = match header.icon {
        icons::BUSY => c.connection.busy,
        icons::ERROR => c.result.error,
        _ => c.muted,
    };
    let context = kit::status(&kit::Status::new(
        header.icon,
        header.context.clone(),
        color,
    ))
    .into_any_element();
    let empty = !root.app.party.has_members()
        && !root.app.party.reader.inventory.open()
        && root.app.party.by_hand.form.is_none();
    let mut actions = Vec::new();
    if linked
        && !root.app.party.reader.members.is_empty()
        && (!reviewing || root.app.party.combat_sync())
    {
        let live = root.app.party.combat_sync();
        let local = root.app.party.reader.local_scope();
        actions.push(
            kit::Switch::new(
                "party-combat-sync",
                splat_party::combat_sync::COMBAT_SYNC,
                live,
            )
            .blocked((!live && !connected).then_some("Connect to D&D Beyond in Settings to sync."))
            .on_click(kit::clicked(cx, move |root| {
                let party = &mut root.app.party;
                if party.reader.local_scope() == local && party.combat_sync() == live {
                    party.request_combat_sync(!live);
                }
            }))
            .into_any_element(),
        );
    }
    if !reviewing && !empty {
        if header.refresh || header.connect {
            actions.push(refresh_party(&header, cx));
        }
        if root.app.party.has_members() {
            actions.push(
                new_character("party-add", false, cx)
                    .icon(icons::ADD)
                    .into_any_element(),
            );
        }
    }
    actions.push(div().flex_1().min_w_0().child(context).into_any_element());
    let page = kit::v_flex()
        .size_full()
        .child(kit::page_header("Party", None, actions));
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
    let reader = &root.app.party.reader;
    let body = if reviewing {
        pending::pane(root, &header, cx)
    } else if empty && linked && reader.loading() {
        kit::status(&kit::Status::new(
            icons::BUSY,
            "Reading the party…",
            c.connection.busy,
        ))
        .into_any_element()
    } else if empty
        && linked
        && connected
        && let Some(error) = &reader.error
    {
        let retry = header
            .refresh_reason
            .as_deref()
            .unwrap_or("Select Refresh party to try again.");
        kit::empty_state(
            icons::ERROR,
            "Could not read the party",
            format!("{error} {retry}"),
            Some(
                kit::wrapping_row()
                    .gap(crate::gui::theme::L)
                    .child(refresh_party(&header, cx))
                    .child(new_character("party-retry-add", false, cx))
                    .into_any_element(),
            ),
        )
        .into_any_element()
    } else {
        body(root, connected, linked, widths, window, cx)
    };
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
            .children(
                (!reviewing && root.app.party.needs_sheet_review()).then(|| {
                    kit::h_flex().child(
                        Button::quiet(
                            "party-review",
                            splat_party::combat_sync::UNSENT_SHEET_CHANGES,
                        )
                        .icon(icons::DRAFT)
                        .on_click(kit::clicked(cx, review_changes)),
                    )
                }),
            )
            .children(inventory::footer(root, cx))
            .children(by_hand::discarded(root, cx))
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
    limit: gpui::Pixels,
    list_width: gpui::Pixels,
    drawn: gpui::Pixels,
    sheet_room: gpui::Pixels,
}

impl Widths {
    fn new(room: gpui::Pixels, cx: &gpui::App) -> Self {
        // The roster takes about half the page unless the DM has dragged its edge.
        let limit = (room - crate::gui::theme::M - FORM_LEAST).clamp(ROSTER.start, ROSTER.end);
        let list_width = (room * 0.4 + px(96.0)).clamp(ROSTER.start, limit);
        let drawn = kit::edge::column_width(kit::edge::MEMBERS.key(), cx)
            .map_or(list_width, px)
            .clamp(ROSTER.start, limit);
        Self {
            room,
            limit,
            list_width,
            drawn,
            sheet_room: room - drawn - crate::gui::theme::M,
        }
    }

    fn narrow(&self) -> bool {
        self.sheet_room < FORM_LEAST
    }

    fn beside_inventory(&self) -> bool {
        self.sheet_room >= crate::gui::theme::LIST_MEASURE * 2. + crate::gui::theme::L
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
    let inventory_open = root.pages.party.inventory_visible;
    let by_hand = &mut root.app.party.by_hand;
    let hand_members = !by_hand.members().is_empty();
    let hand_open = by_hand.form.is_some();
    // With no linked sheet open, the first member made by hand opens, where it has room beside
    // the list.
    if !narrow
        && !inventory_open
        && !hand_open
        && hand_members
        && !(linked && root.app.party.reader.loading() && !root.app.party.reader.loaded)
        && (root.app.party.reader.selected.is_none() || root.app.party.reader.members.is_empty())
    {
        let first = by_hand.members()[0].id;
        by_hand.select(first);
    }
    let empty = !root.app.party.has_members();
    if empty && !inventory_open {
        if let Some(form) = by_hand::pane(root, cx) {
            return form;
        }
        let mut actions = kit::wrapping_row()
            .gap(crate::gui::theme::L)
            .child(new_character("party-empty-add", true, cx));
        let help = if !connected {
            actions = actions.child(connect("party-connect", cx));
            "Add a character by hand, or connect to D&D Beyond to read the party’s sheets."
        } else if !linked {
            actions = actions.child(
                Link::new("party-link", "Open Link and folder")
                    .hint("Open Campaign to link this party. Press Alt+Left to return.")
                    .on_click(kit::clicked(cx, |root| {
                        root.app.party_page.wants_link_page = true
                    })),
            );
            "Add a character by hand, or link this campaign to D&D Beyond to read the party’s sheets."
        } else {
            let header = PartyHeader::of(&root.app.party, connected, linked, false);
            actions = actions.child(refresh_party(&header, cx)).child(
                Button::secondary("party-empty-inventory", "Party inventory")
                    .on_click(kit::clicked(cx, inventory::open)),
            );
            "Add a character by hand, or add one on D&D Beyond and choose Refresh party."
        };
        return super::page_empty(
            crate::Page::Party,
            icons::PARTY,
            "No characters yet",
            Some(help),
            actions,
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
            (root.app.party_sheet_open && root.app.party.selected_sheet().is_some())
                .then(|| sheet::view(root, connected, widths.room, window, cx))
        })
    } else {
        None
    };
    if let Some(pane) = alone {
        let back = kit::Button::quiet("party-hand-back", "Party")
            .name("Back to the party")
            .icon(icons::HISTORY_BACK)
            .on_click(kit::clicked(cx, |root| {
                if root.pages.party.inventory_visible {
                    inventory::close(root);
                }
                root.app.party.by_hand.leave();
                if root.app.party.by_hand.form.is_none() {
                    root.app.party_sheet_open = false;
                }
            }));
        return kit::v_flex()
            .size_full()
            .children(tonight)
            .child(div().pb(crate::gui::theme::M).child(back))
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
        if widths.beside_inventory() && root.app.party.selected_sheet().is_some() {
            use crate::gui::theme::{L, LIST_MEASURE};
            kit::flex_row()
                .size_full()
                .gap(L)
                .child(div().w(LIST_MEASURE).h_full().child(inventory::pane(
                    root,
                    LIST_MEASURE,
                    window,
                    cx,
                )))
                .child(div().flex_1().min_w_0().h_full().child(sheet::view(
                    root,
                    connected,
                    widths.sheet_room - LIST_MEASURE - L,
                    window,
                    cx,
                )))
                .into_any_element()
        } else {
            inventory::pane(root, widths.sheet_room, window, cx)
        }
    } else {
        by_hand::pane(root, cx)
            .unwrap_or_else(|| sheet::view(root, connected, widths.sheet_room, window, cx))
    };
    kit::v_flex()
        .size_full()
        .children(tonight)
        .child(
            kit::Columns::new("party-columns")
                .column(widths.list_width, ROSTER.start..widths.limit, list)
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
        root.pages.party.hovered_bar = None;
        return None;
    }
    Some(bar::render(root, window, cx))
}
