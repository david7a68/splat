//! The Party page and the party bar on the Session page.
pub(crate) mod bar;
mod by_hand;
mod inventory;
mod list;
mod pending;
mod rest;
pub(crate) mod sheet;
pub(crate) mod sync_editor;
#[cfg(test)]
pub(crate) mod tests;

use crate::design::Tone;
use crate::design::memo::{Memo, Revised, Revision};
use crate::gui::kit::{self, Button, Link, Message};
use crate::gui::theme::{L, LIST_MEASURE, READER_MEASURE, S, Type, TypeFace, colors};
use crate::gui::{SplatRoot, icons};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, Styled, Window, div, px,
};
use splat_campaign::encounter_run::FightRow;
use splat_party::party::{SheetOwner, SyncStopped};
use splat_party::party_bar::Glance;
use splat_party_page::PartyHeader;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use uuid::Uuid;

pub(crate) use by_hand::save_key;
pub(crate) use inventory::escape;
pub(crate) use rest::lines as rest_lines;

#[derive(Default)]
pub struct State {
    /// The unsent sheet changes take the page.
    reviewing: bool,
    fight: Revised<FightParty>,
    glances: std::cell::RefCell<Memo<Stamp, Arc<Vec<Glance>>>>,
    /// The new character form gives its name the keyboard once.
    focus_name: bool,
    /// The sheet's page (`SHEET_PAGES`, or `sheet::SYNC_PAGE`).
    pub(crate) page: usize,
    pub(crate) search: sheet::Search,
    run_search: sheet::Search,
    overview_scroll: gpui::ScrollHandle,
    run_reader: Option<(Uuid, Uuid)>,
    /// The part to bring into view once.
    reveal: std::cell::Cell<Option<String>>,
    /// The sheet whose filter and editor are on screen.
    reading: Option<SheetOwner>,
    /// The DM screen asked for this sheet's short rest, and whether another open form holds it.
    choose_dice: Option<(SheetOwner, bool)>,
    /// The room of the run's sheet, measured as it draws.
    run_room: std::rc::Rc<std::cell::Cell<Pixels>>,
    /// The open sections and entries of the sheet.
    pub(crate) open: HashSet<String>,
    /// The spell in each character's reader.
    spell: HashMap<Uuid, String>,
    pub(crate) checked: Option<sheet::Checked>,
    spells: std::cell::RefCell<Option<sheet::Spellbook>>,
    hovered_bar: Option<ElementId>,
    pub(crate) members: list::Ribbon,
    filter: sheet::Filter,
    pub(crate) inventory: inventory::State,
}

impl State {
    fn reveals(&self, part: &str) -> bool {
        let asked = self.reveal.take();
        let here = asked.as_deref() == Some(part);
        self.reveal.set(asked.filter(|_| !here));
        here
    }
}

/// Once per frame, before anything draws.
pub(crate) fn poll(root: &mut SplatRoot, _window: &mut Window, _cx: &mut Context<SplatRoot>) {
    inventory::poll(root);
    let here = root.app.page == crate::Page::Party;
    let state = &mut root.pages.party;
    if root.app.party.wants_combat_sync {
        root.app.party_sheet_open = true;
        state.inventory.focus = false;
    }
    let party = &root.app.party;
    let selected = party.selected_sheet().and_then(|_| party.selected_owner());
    if !here || state.choose_dice.map(|(owner, _)| owner) != selected {
        state.choose_dice = None;
    }
    state.reviewing &= here && party.unconfirmed();
    let run = root.app.encounters.run();
    let run =
        run.filter(|run| run.page.sheet_page() == 2 && run.sheet_for == Some(run.panel_row()));
    let run_reader = run.and_then(|run| Some((run.id(), run.sheet.as_ref()?.definition.splat_id)));
    if state.run_reader != run_reader {
        state.run_reader = run_reader;
        state.run_search.clear();
    }
    if state.reading != selected {
        state.reading = selected;
        state.reveal.take();
        state.overview_scroll = gpui::ScrollHandle::new();
        state.search.clear();
        state.filter = sheet::Filter::Closed;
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

/// A row and a history step reveal the same sheet, including in a narrow window.
pub(crate) fn show_selected(root: &mut SplatRoot) {
    root.pages.party.reviewing = false;
    root.pages.party.inventory.focus = false;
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
    if !root.pages.party.reviewing
        && party.stopping.is_none()
        && (party.has_members() || (party.by_hand.form.is_none() && !party.reader.loading()))
    {
        by_hand::add(root);
    }
}

pub(crate) fn review_changes(root: &mut SplatRoot) {
    root.app.page = crate::Page::Party;
    root.pages.party.inventory.focus = false;
    root.pages.party.reviewing = true;
}

/// Keep the sign-in action recognisable and name its destination before leaving Party.
fn connect(id: &'static str, cx: &Context<SplatRoot>) -> Link {
    Link::new(id, "Connect D&D Beyond")
        .hint("Open Settings to connect. Press Alt+Left to return to Party.")
        .on_click(kit::clicked(cx, |root| {
            root.app.party_page.wants_settings = true
        }))
}

fn link_campaign(cx: &Context<SplatRoot>) -> Link {
    Link::new("party-link", "Open Link and folder")
        .hint("Open Campaign to link this party. Press Alt+Left to return.")
        .on_click(kit::clicked(cx, |root| {
            root.app.party_page.wants_link_page = true
        }))
}

/// The same read, lock and reason in the header, in an empty party and in review.
fn refresh_party(header: &PartyHeader, cx: &mut Context<SplatRoot>) -> Button {
    Button::quiet("party-refresh", "Refresh party")
        .icon(icons::REFRESH)
        .blocked(header.refresh_reason.clone())
        .on_click(kit::clicked(cx, |root| {
            if let Some(session) = root.app.settings.campaign_session().1 {
                root.app.party.reader.refresh_by_hand(session, &root.ctx);
            }
        }))
}

type FightParty = BTreeMap<Uuid, FightRow>;

pub(crate) fn open_fight(app: &crate::Splat) -> FightParty {
    app.encounters
        .run()
        .filter(|run| !run.ended())
        .map(crate::encounter_run::Run::party_now)
        .unwrap_or_default()
}

/// The sheets, tonight's fights, the members made by hand, and the open fight.
type Stamp = (Revision, Revision, Revision, Revision);

fn stamp(root: &SplatRoot) -> Stamp {
    let (sheets, tonight, by_hand) = root.app.party.glance_revisions();
    (sheets, tonight, by_hand, root.pages.party.fight.revision())
}

/// Every member's numbers, for the ribbon and the bar.
fn glances(root: &SplatRoot) -> Arc<Vec<Glance>> {
    let state = &root.pages.party;
    let make = || root.app.party.glances(&state.fight).into();
    state.glances.borrow_mut().get_or(stamp(root), make).clone()
}

/// The conditions of the fight, then those of the sheet.
fn conditions(
    root: &SplatRoot,
    id: Uuid,
    sheet: Option<&splat_character::character::EntitySnapshot>,
) -> Vec<String> {
    let row = root.pages.party.fight.get(&id);
    condition_lines(row.map(|row| row.conditions.as_slice()), sheet)
}

fn condition_lines(
    fight: Option<&[splat_campaign::encounter_run::effect::Condition]>,
    sheet: Option<&splat_character::character::EntitySnapshot>,
) -> Vec<String> {
    let saved = sheet.map_or_else(Vec::new, splat_party::party::sheet_conditions);
    let fight = match fight {
        Some([]) if !saved.is_empty() => Some(kit::fact::words("Fight", ["No conditions"])),
        Some([]) | None => None,
        Some(fight) => Some(kit::fact::words("Fight", fight.iter().map(|c| c.words()))),
    };
    let sheet = (!saved.is_empty()).then(|| kit::fact::words("Sheet", saved));
    fight.into_iter().chain(sheet).collect()
}

/// What went wrong with the linked party, the files that need an answer, and the results.
fn footer(
    root: &SplatRoot,
    connected: bool,
    linked: bool,
    scope: &kit::UndoScope,
    cx: &Context<SplatRoot>,
) -> Vec<AnyElement> {
    let party = &root.app.party;
    let reader = &party.reader;
    let show = |part: &str, id: &str, path: &std::path::Path| {
        let id = ElementId::Name(format!("party-{part}-{id}").into());
        kit::OpenFile::Show(path.to_owned()).link(id)
    };
    let mut lines = Vec::new();
    // The empty page says a failed read itself.
    let says_error = !connected
        || party.has_members()
        || reader.inventory.open
        || party.by_hand.form.is_some()
        || party.unconfirmed();
    let error = reader.error.as_ref().filter(|_| linked && says_error);
    lines.extend(error.map(|error| Message::new(Tone::Error, error.clone())));
    for (id, error) in &reader.errors {
        if party.selected_sheet() == Some(id.as_str()) || reader.conflicts.contains_key(id) {
            let words = format!("{}: {error}", reader.member_name(id));
            lines.push(Message::new(Tone::Error, words));
        }
    }
    for (id, path) in &reader.conflicts {
        let name = reader.member_name(id);
        let next = if connected {
            "Replacing"
        } else {
            "Connect, then replace it. Replacing"
        };
        let words = format!(
            "{name}’s sheet file has your own edits, so Splat stopped updating it. {next} keeps your version as a copy."
        );
        let mut message = Message::new(Tone::Warning, words);
        if !connected {
            message = message.action(connect("party-connect-to-replace", cx));
        }
        message = message.action(show("conflict-show", id, path));
        if connected {
            let (key, shown) = (id.clone(), path.clone());
            let button = ElementId::Name(format!("party-replace-{id}").into());
            let button = Button::destructive(button, "Replace with D&D Beyond sheet")
                .blocked(reader.force_waiting().then_some("Waiting for D&D Beyond."));
            message = message.action(button.on_click(kit::clicked(cx, move |root| {
                root.app.party.reader.replace_conflict(&key, &shown);
            })));
        }
        lines.push(message);
    }
    for (id, path) in &reader.archived {
        let words = format!(
            "{}’s sheet now matches D&D Beyond. Your edited version is kept.",
            reader.member_name(id)
        );
        let key = id.clone();
        let button = ElementId::Name(format!("party-kept-dismiss-{id}").into());
        let dismiss = kit::IconButton::new(button, icons::CLOSE, "Dismiss this message").on_click(
            kit::clicked(cx, move |root| {
                root.app.party.reader.archived.remove(&key);
            }),
        );
        let message = Message::new(Tone::Success, words);
        lines.push(message.action(show("kept-show", id, path)).dismiss(dismiss));
    }
    let warnings: std::collections::BTreeSet<_> = reader.warnings.values().collect();
    let warnings = warnings
        .into_iter()
        .map(|words| format!("Local storage: {words}"));
    lines.extend(warnings.map(|words| Message::new(Tone::Warning, words)));
    if party.sync_stopped {
        let dismiss =
            kit::IconButton::new("party-sync-stopped", icons::CLOSE, "Dismiss this message")
                .on_click(kit::clicked(cx, |root| root.app.party.sync_stopped = false));
        lines.push(Message::new(Tone::Warning, SyncStopped::NOTICE).dismiss(dismiss));
    }
    let mut lines: Vec<_> = lines
        .into_iter()
        .map(IntoElement::into_any_element)
        .collect();
    let acts = party.acts.newest_first();
    lines.extend(kit::acts(
        "party-acts",
        scope,
        acts,
        cx,
        |root| &mut root.app.party,
        |party| &mut party.acts,
    ));
    let acts = party.by_hand.acts.newest_first();
    lines.extend(kit::acts(
        "party-hand-acts",
        scope,
        acts,
        cx,
        |root| &mut root.app.party.by_hand,
        |by_hand| &mut by_hand.acts,
    ));
    lines
}

/// The page.
pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    root.pages.party.fight.set(open_fight(&root.app));
    let reviewing = root.pages.party.reviewing;
    let (_, session) = root.app.settings.campaign_session();
    let connected = session.is_some();
    let campaign = root.app.campaigns.active_campaign();
    let linked = campaign
        .as_ref()
        .is_some_and(|campaign| campaign.dndbeyond_campaign_id.is_some());
    let widths = Widths::new(root.page_width(window, cx));
    inventory::show(root, !widths.narrow(), window, cx);
    let showing_sheet = !reviewing
        && (!widths.narrow()
            || (root.app.party_sheet_open && !root.pages.party.inventory.visible()));
    let header = PartyHeader::of(&root.app.party, connected, linked, showing_sheet);
    let color = match header.icon {
        icons::BUSY => c.connection.busy,
        icons::ERROR => c.result.error,
        _ => c.muted,
    };
    let context = kit::status(&kit::Status::new(
        header.icon,
        header.context.clone(),
        color,
    ));
    // A background reply must not wrap the whole action group onto another row
    // and move a different HP stepper under the pointer. Let the status wrap instead.
    let context = if linked && showing_sheet && root.app.party.selected_sheet().is_some() {
        let slot = (widths.room * 0.3).clamp(READER_MEASURE / 2., READER_MEASURE);
        kit::v_flex()
            .w(slot)
            .flex_none()
            .min_h(Type::Small.line_px() * 2.)
            .justify_center()
            .child(context)
    } else {
        context
    };
    let empty = !root.app.party.has_members()
        && !root.app.party.reader.inventory.open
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
            .into(),
        );
    }
    if !reviewing && !empty {
        if header.connect {
            actions.push(connect("party-connect-to-refresh", cx).into());
        } else if connected && !linked {
            actions.push(link_campaign(cx).into());
        } else if header.refresh {
            actions.push(refresh_party(&header, cx).into());
        }
        if root.app.party.has_members() {
            actions.push(new_character("party-add", false, cx).into());
        }
    }
    actions.push(context.into());
    let jump = (!reviewing && root.app.party.has_members()).then(|| list::jump(root, window, cx));
    let page = kit::v_flex()
        .size_full()
        .child(kit::page_header_with("Party", jump, actions));
    // The page's results are the whole page's. A sheet or form has a scope inside it.
    let scope = kit::UndoScope::new("party-page");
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
            Some(kit::empty::steps([
                refresh_party(&header, cx),
                new_character("party-retry-add", false, cx),
            ])),
        )
        .into_any_element()
    } else {
        body(root, connected, linked, widths, window, cx)
    };
    // A note that Splat cannot read stops only itself.
    let faults = root.app.party.by_hand.faults().iter().map(|fault| {
        let mut message = Message::new(Tone::Warning, format!("{}: {}", fault.path, fault.reason));
        if let Some(campaign) = &campaign {
            let path = campaign.path.join(&fault.path);
            let id = ElementId::Path(path.clone().into());
            message = message.action(kit::OpenFile::Show(path).footer_link(id, &fault.path));
        }
        message.into_any_element()
    });
    let mut results: Vec<_> = faults.collect();
    if !reviewing && root.app.party.needs_sheet_review() {
        let review = Button::quiet(
            "party-review",
            splat_party::combat_sync::UNSENT_SHEET_CHANGES,
        )
        .icon(icons::DRAFT)
        .on_click(kit::clicked(cx, review_changes));
        results.push(kit::button::flush_line([review]).into_any_element());
    }
    results.extend(inventory::footer(root, cx));
    results.extend(footer(root, connected, linked, &scope, cx));
    page.child(
        scope
            .column()
            .flex_1()
            .min_h_0()
            .child(div().flex_1().min_h_0().child(body))
            .children(kit::panes::message_footer("party-page", results)),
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

/// Measure the room left by the rail and any open side panel. The ribbon never
/// participates in this calculation, even when it has more members than fit.
#[derive(Clone, Copy)]
struct Widths {
    room: Pixels,
}

impl Widths {
    fn new(room: Pixels) -> Self {
        Self { room }
    }

    fn narrow(&self) -> bool {
        self.room < px(720.)
    }

    /// Reserve one stats column. Keep the tab strip at the same x when the
    /// inventory replaces this column. Wide layouts keep all three panes.
    fn stats(&self) -> Pixels {
        (self.room * 0.45).clamp(px(384.), px(608.))
    }

    fn inventory_right(&self, count: usize) -> Option<Pixels> {
        (self.room >= px(1400.)).then(|| {
            let fraction = if count >= 12 { 0.46 } else { 0.25 };
            (self.room * fraction).clamp(px(400.), LIST_MEASURE)
        })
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
    let inventory_open = root.pages.party.inventory.visible();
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
        let add = new_character("party-empty-add", true, cx);
        let (help, actions) = if !connected {
            (
                "Add a character by hand, or connect to D&D Beyond to read the party’s sheets.",
                kit::empty::steps([add]).child(connect("party-connect", cx)),
            )
        } else if !linked {
            (
                "Add a character by hand, or link this campaign to D&D Beyond to read the party’s sheets.",
                kit::empty::steps([add]).child(link_campaign(cx)),
            )
        } else {
            let header = PartyHeader::of(&root.app.party, connected, linked, false);
            let inventory = Button::secondary("party-empty-inventory", "Party inventory")
                .on_click(kit::clicked(cx, inventory::open));
            (
                "Add a character by hand, or add one on D&D Beyond and choose Refresh party.",
                kit::empty::steps([add, refresh_party(&header, cx), inventory]),
            )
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
                .then(|| sheet::view(root, connected, widths, None, window, cx))
        })
    } else {
        None
    };
    if let Some(pane) = alone {
        let back = kit::Button::quiet("party-hand-back", "Party")
            .name("Back to the party")
            .icon(icons::HISTORY_BACK)
            .on_click(kit::clicked(cx, |root| {
                if root.pages.party.inventory.visible() {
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
            .child(kit::button::flush_line([back]).pb(crate::gui::theme::M))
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
    let ribbon = list::list(root, widths.room, window, cx);
    let content = if let Some(form) = by_hand::pane(root, cx) {
        form
    } else if inventory_open && root.app.party.selected_sheet().is_none() {
        inventory::pane(root, widths.room, window, cx)
    } else if inventory_open
        && let Some(bag) =
            widths.inventory_right(root.app.party.reader.inventory.count().unwrap_or(0))
    {
        // Keep stock fixed while switching sheets. Two attack tiles or a
        // spell column beside actions use at most two reading measures.
        let sheet_limit = widths.stats() + READER_MEASURE * 2. + L * 3.;
        let rest = Widths::new((widths.room - bag - L).min(sheet_limit));
        kit::flex_row()
            .size_full()
            .gap(L)
            .child(
                div()
                    .w(rest.room)
                    .flex_none()
                    .h_full()
                    .child(sheet::view(root, connected, rest, None, window, cx)),
            )
            .child(
                div()
                    .w(bag)
                    .flex_none()
                    .h_full()
                    .child(inventory::pane(root, bag, window, cx)),
            )
            .into_any_element()
    } else {
        let bag = inventory_open.then(|| inventory::pane(root, widths.stats(), window, cx));
        sheet::view(root, connected, widths, bag, window, cx)
    };
    kit::v_flex()
        .size_full()
        .children(tonight)
        .child(ribbon)
        .child(kit::rule())
        .child(div().flex_1().min_h_0().pt(S).child(content))
        .into_any_element()
}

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
