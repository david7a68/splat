//! The Party page and the party bar on the Session page.
pub(crate) mod bar;
mod by_hand;
mod compare;
mod inventory;
mod list;
mod member;
mod pending;
mod rest;
pub(crate) mod sheet;
pub(crate) mod sync_editor;
#[cfg(test)]
pub(crate) mod tests;
mod values;

use crate::design::Tone;
use crate::design::memo::{Memo, Revised, Revision};
use crate::gui::kit::{self, Button, Link, Message};
use crate::gui::theme::{
    L, LIST_MEASURE, PARTY_SMALL, PARTY_TIGHT, RUN_COMPACT, RUN_LARGE, RUN_REGULAR, RunScale, S,
    colors,
};
use crate::gui::{SplatRoot, icons};
use crate::rests::AskedIn;
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, Styled, Window, div, px,
};
use splat_combat::encounter_run::FightRow;
use splat_party::party::{Member as PartyMember, sheet_conditions};
use splat_party::party_bar::{Glance, Measured, Source, Sources};
use splat_party::party_sync::{Choice, Conflict};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use uuid::Uuid;

pub(crate) use by_hand::save_key;
pub(crate) use inventory::escape;
pub(crate) use member::{
    armor as member_armor, line as member_line, preview as member_preview, result as member_result,
    shown as shown_member,
};
pub(crate) use rest::{lines as rest_lines, menu as rest_menu};
pub(super) use splat_party::members::NEW_CHARACTER;

#[derive(Default)]
pub struct State {
    reviewing: bool,
    comparing: bool,
    compared: std::cell::RefCell<Memo<Stamp, gpui::SharedString>>,
    fight: Revised<FightParty>,
    glances: std::cell::RefCell<Memo<Stamp, Read>>,
    measured: Memo<Stamp, Arc<Widths>>,
    focus_name: bool,
    new_open: bool,
    /// The state of the open sheet's sync opens with the page.
    open_state: bool,
    /// The sheet whose Hit Dice open after its read.
    dice_for: Option<splat_party::party::SheetOwner>,
    pub(crate) page: usize,
    pub(crate) searches: sheet::Searches,
    reveal: std::cell::Cell<Option<String>>,
    run_room: std::rc::Rc<std::cell::Cell<Pixels>>,
    pub(crate) open: HashSet<String>,
    /// The spell whose text the page drew.
    reading: std::cell::RefCell<Option<String>>,
    entries: sheet::Entries,
    /// The place in the sheet that shows: its member, its page and the scroll.
    sheet_scroll: std::cell::RefCell<(String, usize, gpui::ScrollHandle)>,
    pub(crate) members: list::Ribbon,
    pub(crate) inventory: inventory::State,
}

impl State {
    pub(crate) fn has_fighters(&self) -> bool {
        !self.fight.is_empty()
    }

    fn reveals(&self, part: &str) -> bool {
        let asked = self.reveal.take();
        let here = asked.as_deref() == Some(part);
        self.reveal.set(asked.filter(|_| !here));
        here
    }

    /// Another member or page starts at the top.
    fn sheet_scroll(&self, member: &str, page: usize) -> gpui::ScrollHandle {
        let mut kept = self.sheet_scroll.borrow_mut();
        if (kept.0.as_str(), kept.1) != (member, page) {
            *kept = (member.to_owned(), page, Default::default());
        }
        kept.2.clone()
    }

    /// Closes a spell's text. The keyboard goes back to its tile.
    fn close_spell(&mut self, key: String) {
        self.open.remove(&key);
        self.reveal.set(Some(key));
    }
}

pub(crate) fn poll(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    if !kit::menu::any_open(window, cx) {
        root.app.party.end_edit();
    }
    values::open_state(root, window, cx);
    inventory::poll(root);
    sheet::poll(root);
    rest::open_dice(root);
    let here = root.app.page == crate::Page::Party;
    root.pages.party.open_state &= here;
    root.pages.party.reviewing &= here && root.app.party.unconfirmed();
}

/// Escape closes the spell on the page, except from the inventory, which closes itself first.
pub(crate) fn escape_spell(root: &mut SplatRoot, window: &Window, cx: &gpui::App) -> bool {
    let in_bag = kit::field::in_context(inventory::PANE, window);
    if root.app.page != crate::Page::Party || in_bag || !root.focus.contains_focused(window, cx) {
        return false;
    }
    let state = &mut root.pages.party;
    let reading = state.reading.take();
    let closes = reading.is_some();
    reading.into_iter().for_each(|key| state.close_spell(key));
    closes
}

/// False when another member keeps the page ([`splat_party::party::Party::choose`]).
pub(crate) fn open_member(root: &mut SplatRoot, id: String, cx: &mut Context<SplatRoot>) -> bool {
    let taken = root.app.party.choose(id);
    show_selected(root);
    if root.app.page == crate::Page::Party {
        cx.notify();
    } else {
        root.pages.party.members.reset();
        root.show_page(crate::Page::Party, cx);
    }
    taken
}

/// The page shows its members or their sheet, not the review or the inventory's keyboard.
pub(crate) fn uncover(root: &mut SplatRoot) {
    root.pages.party.reviewing = false;
    root.pages.party.comparing = false;
    root.pages.party.inventory.focus = false;
}

pub(crate) fn show_selected(root: &mut SplatRoot) {
    uncover(root);
    root.app.party_sheet_requested = root.app.party.by_hand.form.is_none();
}

/// The way back to the members, from everything that takes their place.
fn show_members(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let party = &mut root.app.party;
    let comparing = std::mem::take(&mut root.pages.party.comparing);
    if comparing || party.by_hand.leave() {
        party.reader.inventory.close();
        root.app.party_sheet_requested = false;
        root.pages.party.members.reset();
        root.pages.party.members.focus(window, cx);
    }
    cx.notify();
}

/// The open sheet, with the state of its sync open.
pub(crate) fn show_sync(root: &mut SplatRoot) {
    show_selected(root);
    root.pages.party.open_state = root.app.party_sheet_open();
}

fn new_character(
    id: &'static str,
    primary: bool,
    focus: &gpui::FocusHandle,
    cx: &Context<SplatRoot>,
) -> Button {
    Button::primary_when(primary, id, NEW_CHARACTER)
        .opens_form()
        .icon(icons::ADD)
        .focus_handle(focus)
        .on_click(kit::clicked(cx, by_hand::add))
}

pub(super) fn new_item(root: &mut SplatRoot) {
    let party = &root.app.party;
    if !root.pages.party.reviewing
        && party.stopping.is_none()
        && (party.has_members() || (party.by_hand.form.is_none() && !party.reader.loading()))
    {
        by_hand::add(root);
    }
}

pub(crate) fn show_held(root: &mut SplatRoot) {
    if root.app.party.by_hand.held_name().is_some() {
        by_hand::add(root);
    }
}

pub(crate) fn review_changes(root: &mut SplatRoot) {
    root.app.page = crate::Page::Party;
    root.pages.party.inventory.focus = false;
    root.pages.party.reviewing = true;
}

const CONNECT: &str = "Connect D&D Beyond";
const CONNECT_HINT: &str = "Open Settings to connect. Press Alt+Left to return to Party.";

fn connect(id: &'static str, cx: &Context<SplatRoot>) -> Link {
    Link::new(id, CONNECT)
        .hint(CONNECT_HINT)
        .on_click(kit::clicked(cx, |root| root.app.open_sign_in()))
}

/// `Combat sync`, when the party has members on D&D Beyond.
fn sync_switch(root: &SplatRoot, cx: &Context<SplatRoot>) -> Option<kit::Switch> {
    let party = &root.app.party;
    if !linked(root) || party.reader.members.is_empty() {
        return None;
    }
    let live = party.combat_sync();
    let words = splat_party::combat_sync::COMBAT_SYNC;
    let switch = kit::Switch::new("party-combat-sync", words, live);
    Some(switch.on_click(kit::clicked(cx, move |root| {
        root.app.party.request_combat_sync(!live);
    })))
}

fn linked(root: &SplatRoot) -> bool {
    let campaign = root.app.campaigns.active_campaign();
    campaign.is_some_and(|campaign| campaign.dndbeyond_campaign_id.is_some())
}

/// The step that brings the sheets: connect, then link, then read.
fn read_sheets(root: &SplatRoot, connected: bool, linked: bool, cx: &Context<SplatRoot>) -> Button {
    if !connected {
        return Button::quiet("party-connect", CONNECT)
            .hint(CONNECT_HINT)
            .on_click(kit::clicked(cx, |root| root.app.open_sign_in()));
    }
    if !linked {
        return Button::quiet("party-link", "Open Link and folder")
            .hint("Open Campaign to link this party. Press Alt+Left to return.")
            .on_click(kit::clicked(cx, |root| {
                root.app.open_campaign(crate::CampaignTab::Link)
            }));
    }
    refresh(root, false, cx)
}

fn refresh(root: &SplatRoot, primary: bool, cx: &Context<SplatRoot>) -> Button {
    let button = if primary {
        Button::primary("party-refresh", "Refresh party")
    } else {
        Button::quiet("party-refresh", "Refresh party")
    };
    button
        .icon(icons::REFRESH)
        .blocked(root.app.party.reader.refresh_wait())
        .on_click(kit::clicked(cx, |root| {
            if let Some(session) = root.app.settings.campaign_session().1 {
                root.app.party.reader.refresh_by_hand(session, &root.ctx);
                root.app.party.check_current();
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

/// Before each draw, so that every page and reader has the same HP and conditions of a member.
pub(crate) fn begin_draw(root: &mut SplatRoot) {
    root.pages.party.fight.set(open_fight(&root.app));
    root.app.party.follow_fight(&root.pages.party.fight);
}

pub(crate) type Stamp = (Revision, Revision, Revision, Revision);

pub(crate) fn stamp(root: &SplatRoot) -> Stamp {
    let (sheets, tonight, by_hand) = root.app.party.glance_revisions();
    (sheets, tonight, by_hand, root.pages.party.fight.revision())
}

/// The members, and where most of their HP comes from.
type Read = (Arc<Vec<Glance>>, Arc<Sources>);

fn read(root: &SplatRoot) -> Read {
    let state = &root.pages.party;
    let make = || {
        let members = root.app.party.glances(&state.fight);
        let sources = Sources::of(&members);
        (members.into(), sources.into())
    };
    state.glances.borrow_mut().get_or(stamp(root), make).clone()
}

pub(crate) fn source(root: &SplatRoot) -> Source {
    root.app.party.glance_source(&read(root).1)
}

fn glances(root: &SplatRoot) -> Arc<Vec<Glance>> {
    read(root).0
}

/// The same source in the header and under a member's HP when there is no card.
fn hp_source(root: &SplatRoot, member: Uuid) -> Option<String> {
    let (at, _) = root.app.party.member_of(member)?;
    glances(root).get(at)?.source_label(true)
}

fn delete_member(root: &mut SplatRoot, id: Uuid) {
    if let Some(plan) = root.app.party.by_hand.deletion(id) {
        root.delete_note(plan, move |root, plan| {
            root.app.party.by_hand.delete(id, plan)
        });
    }
}

fn source_line(from: String) -> gpui::Div {
    kit::text::one_line(crate::gui::theme::Type::Small, colors().muted, from)
}

/// The sizes that the members are drawn in. Only the tight tile uses the shortest HP slot.
pub(crate) const SCALES: [RunScale; 5] = [
    RUN_LARGE,
    RUN_REGULAR,
    RUN_COMPACT,
    PARTY_SMALL,
    PARTY_TIGHT,
];

/// The widths of the members' words in each of [`SCALES`].
pub(crate) type Widths = [Vec<Measured>; SCALES.len()];

pub(crate) fn widths_at(widths: &Widths, scale: RunScale) -> &[Measured] {
    let at = SCALES.iter().position(|size| *size == scale);
    &widths[at.expect("a size of the party")]
}

/// The members and the widths of their words, for the bar and the tile.
pub(crate) fn measured(root: &mut SplatRoot, window: &Window) -> (Arc<Vec<Glance>>, Arc<Widths>) {
    let (stamp, glances) = (stamp(root), glances(root));
    let at = |scale: RunScale| {
        let rows = glances.iter();
        Vec::from_iter(rows.map(|glance| bar::measure(window, glance, &scale)))
    };
    let widths = || SCALES.map(at).into();
    let widths = root.pages.party.measured.get_or(stamp, widths).clone();
    (glances, widths)
}

fn conditions(
    root: &SplatRoot,
    id: Uuid,
    sheet: Option<&splat_character::character::EntitySnapshot>,
) -> Vec<String> {
    let row = root.pages.party.fight.get(&id);
    let fight = row.map(|row| row.conditions.as_slice());
    match root.app.party.by_hand.member(id) {
        Some(member) => condition_lines(fight, "Party", member.facts.conditions.clone()),
        None => condition_lines(
            fight,
            "Sheet",
            sheet.map_or_else(Vec::new, sheet_conditions),
        ),
    }
}

fn condition_lines(
    fight: Option<&[splat_combat::encounter_run::effect::Condition]>,
    from: &str,
    saved: Vec<String>,
) -> Vec<String> {
    let fight = match fight {
        Some([]) if !saved.is_empty() => Some(kit::fact::words("Fight", ["No conditions"])),
        Some([]) | None => None,
        Some(fight) => Some(kit::fact::words("Fight", fight.iter().map(|c| c.words()))),
    };
    let sheet = (!saved.is_empty()).then(|| kit::fact::words(from, saved));
    fight.into_iter().chain(sheet).collect()
}

fn conflict_words(name: &str, conflict: &Conflict) -> String {
    let (files, have, version) = match conflict.files.len() {
        1 => ("1 file".to_owned(), "has", "your version"),
        many => (format!("{many} files"), "have", "your version of each file"),
    };
    let stopped = match conflict.choice {
        Choice::AskAgain => format!(
            "{name}’s files changed after you chose Replace, so nothing was replaced. {files} {have} your own edits."
        ),
        Choice::Ask | Choice::Replace => {
            format!("{name}’s sheet has {files} with your own edits, so Splat stopped updating it.")
        }
    };
    format!("{stopped} Replacing keeps {version} as a copy.")
}

/// Each file has its path and its own link. One file shares the line of the choices. Several stand
/// under the words.
fn with_files(message: Message, part: &str, campaign: Option<&Path>, paths: &[&Path]) -> Message {
    let file = |at: usize, path: &Path| {
        let shown = campaign.and_then(|root| path.strip_prefix(root).ok());
        let shown = shown.unwrap_or(path).display().to_string();
        let id = ElementId::Name(format!("party-{part}-{at}").into());
        kit::OpenFile::Show(path.to_owned()).named_link(id, shown)
    };
    if let [path] = paths {
        return message.action(file(0, path));
    }
    let rows = paths.iter().enumerate().map(|(at, path)| file(at, path));
    message.detail(kit::v_flex().children(rows))
}

fn footer(
    root: &SplatRoot,
    connected: bool,
    show_roster_error: bool,
    cx: &Context<SplatRoot>,
) -> Vec<AnyElement> {
    let party = &root.app.party;
    let reader = &party.reader;
    let campaign = reader.campaign_path();
    let mut lines = Vec::new();
    let error = reader.error.as_ref().filter(|_| show_roster_error);
    lines.extend(error.map(|error| Message::new(Tone::Error, error.clone())));
    for (id, error) in &reader.errors {
        if party.selected_sheet() == Some(id.as_str()) || reader.conflicts.contains_key(id) {
            let words = format!("{}: {error}", reader.member_name(id));
            lines.push(Message::new(Tone::Error, words));
        }
    }
    for (id, conflict) in &reader.conflicts {
        let waits = if connected {
            (conflict.choice == Choice::Replace).then_some("Waiting for D&D Beyond.")
        } else {
            Some("Connect to D&D Beyond in Settings first.")
        };
        let (key, shown) = (id.clone(), conflict.files.clone());
        let replace = ElementId::Name(format!("party-replace-{id}").into());
        let replace = Button::destructive(replace, "Replace with D&D Beyond sheet")
            .blocked(waits)
            .on_click(kit::clicked(cx, move |root| {
                root.app.party.reader.replace_conflict(&key, &shown);
            }));
        let words = conflict_words(reader.member_name(id), conflict);
        let message = Message::new(Tone::Warning, words);
        let files: Vec<_> = conflict.files.iter().map(|file| &*file.path).collect();
        let part = format!("conflict-show-{id}");
        lines.push(with_files(message, &part, campaign, &files).action(replace));
    }
    for (id, kept) in &reader.archived {
        let name = reader.member_name(id);
        let words = match kept.len() {
            1 => format!("{name}’s sheet now matches D&D Beyond. Your edited version is kept."),
            _ => format!("{name}’s files now match D&D Beyond. Your edited versions are kept."),
        };
        let key = id.clone();
        let button = ElementId::Name(format!("party-kept-dismiss-{id}").into());
        let dismiss = kit::IconButton::new(button, icons::CLOSE, "Dismiss this message").on_click(
            kit::clicked(cx, move |root| {
                root.app.party.reader.archived.remove(&key);
            }),
        );
        let message = Message::new(Tone::Success, words);
        let kept: Vec<_> = kept.iter().map(|path| &**path).collect();
        let part = format!("kept-show-{id}");
        lines.push(with_files(message, &part, campaign, &kept).dismiss(dismiss));
    }
    let warnings: std::collections::BTreeSet<_> = reader.warnings.values().collect();
    let warnings = warnings
        .into_iter()
        .map(|words| format!("Local storage: {words}"));
    lines.extend(warnings.map(|words| Message::new(Tone::Warning, words)));
    let mut lines: Vec<_> = lines
        .into_iter()
        .map(IntoElement::into_any_element)
        .collect();
    let acts = party.acts.newest_first();
    lines.extend(kit::acts(
        "party-acts",
        acts,
        cx,
        |root| &mut root.app.party,
        |party| &mut party.acts,
    ));
    let acts = party.by_hand.acts.newest_first();
    lines.extend(kit::acts(
        "party-hand-acts",
        acts,
        cx,
        |root| &mut root.app.party.by_hand,
        |by_hand| &mut by_hand.acts,
    ));
    lines
}

pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    root.pages.party.reading.take();
    let reviewing = root.pages.party.reviewing;
    let (_, session) = root.app.settings.campaign_session();
    let connected = session.is_some();
    let campaign = root.app.campaigns.active_campaign();
    let linked = linked(root);
    // Each act that opens the form gives its name the keyboard. An Undo opens it too.
    let new = root.app.party.by_hand.opened_new();
    root.pages.party.focus_name |= new && !root.pages.party.new_open;
    root.pages.party.new_open = new;
    let add = kit::focus::own_handle(&"party-new-character".into(), window, cx);
    let room = root.page_width(window, cx);
    inventory::show(root, !narrow(room), window, cx);
    let party = &root.app.party;
    let compact_members = narrow(room)
        && !reviewing
        && !root.pages.party.comparing
        && root.pages.party.inventory.shown.is_none();
    let single = compact_members && root.app.party_member_open();
    let showing_sheet = !reviewing && (!narrow(room) || single);
    let (members, sources) = read(root);
    // Keep the open sheet's full status in the header hint. The narrow list
    // has its own line for the common source, clear of connection news.
    let from = if single {
        party
            .selected_sheet()
            .and_then(|id| party.sheet(id))
            .and_then(|sheet| hp_source(root, sheet.definition.splat_id))
    } else if compact_members {
        None
    } else {
        sources.common.label()
    };
    let run = root.app.encounters.run();
    let apart = run.is_some_and(|run| !run.ended() && run.party_sync_off());
    let (icon, words) =
        splat_party_page::page_status(party, (connected, linked, apart), showing_sheet, from);
    let empty = !root.app.party.has_members()
        && root.pages.party.inventory.shown.is_none()
        && root.app.party.by_hand.form.is_none();
    let has_members = root.app.party.has_members();
    // A narrow page has the switch and the picker above its list or its sheet.
    let sync = (reviewing || !narrow(room)).then(|| sync_switch(root, cx));
    let hides = !narrow(room) && list::Fit::of(root, room).hides(members.len());
    // Beside every other control there is room for the number alone.
    let named = room >= px(960.);
    let jump = (hides && has_members && !reviewing).then(|| list::jump(root, named, window, cx));
    let (jump, jump_width) = jump.unzip();
    let mut header = kit::Header::new("Party")
        .picker(jump, jump_width.unwrap_or_default())
        .switch(sync.flatten())
        .news(kit::Status::new(icon, words, c.muted));
    if has_members {
        header = header.quiet(rest::button(root, window, cx));
    }
    if reviewing || !empty {
        header = header.quiet(read_sheets(root, connected, linked, cx));
    }
    if !reviewing && has_members {
        header = header.main(new_character("party-add", false, &add, cx));
    }
    let held = root.app.party.by_hand.held_name().filter(|_| !reviewing);
    let held = held.map(|name| {
        kit::pane_step::held_form("party-held", "character", name, kit::clicked(cx, show_held))
    });
    let page = kit::v_flex()
        .size_full()
        .child(header.held(held).draw(room, window, cx));
    let scope = kit::PaneStop::new("party-page");
    let reader = &root.app.party.reader;
    let failure = reader
        .error
        .as_deref()
        .filter(|_| empty && !reviewing && linked && !reader.loading());
    let show_roster_error = linked && failure.is_none();
    let body = if reviewing {
        pending::pane(root, cx)
    } else if empty {
        kit::pane_step::home(add.clone(), window, cx);
        empty_page(root, &add, (connected, linked), failure, window, cx)
    } else {
        body(root, connected, room, window, cx)
    };
    let faults = root.app.party.by_hand.faults().iter().map(|fault| {
        let mut message = Message::new(Tone::Warning, format!("{}: {}", fault.path, fault.reason));
        if let Some(campaign) = &campaign {
            let path = campaign.path.join(&fault.path);
            let id = ElementId::Path(path.clone().into());
            let open = if fault.is_folder() {
                kit::OpenFile::Folder(path)
            } else {
                kit::OpenFile::Show(path)
            };
            message = message.action(open.footer_link(id, &fault.path));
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
    results.extend(rest_lines(root, &AskedIn::Party, &scope, cx));
    results.extend(inventory::footer(root, cx));
    results.extend(footer(root, connected, show_roster_error, cx));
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

/// The DM's own World note about a character, beside the page. The first press makes it.
fn notes(root: &SplatRoot, member: Uuid, name: &str, cx: &Context<SplatRoot>) -> kit::Link {
    let there = root.app.lookup.member_note(member).is_some();
    let words = if there { "Notes" } else { "Add notes" };
    let title = name.to_owned();
    kit::Link::new("party-notes", words)
        .name(format!("{words} about {name}"))
        .small()
        .hint("Your own World note about this character")
        .on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
            let app = &mut root.app;
            app.notes_give_way();
            app.lookup
                .open_member_note(member, &title, &mut app.world_page.files);
        }))
}

fn narrow(room: Pixels) -> bool {
    room < px(720.)
}

/// Enough for the full ability names and the skills with their marks.
const STATS_MAX: Pixels = px(608.);

fn stats_width(room: Pixels) -> Pixels {
    (room * 0.45).clamp(px(384.), STATS_MAX)
}

const NO_CHARACTERS: &str = "No characters yet";

fn empty_page(
    root: &SplatRoot,
    add: &gpui::FocusHandle,
    (connected, linked): (bool, bool),
    failure: Option<&str>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let reader = &root.app.party.reader;
    let new = new_character("party-empty-add", failure.is_none(), add, cx).new_key(window, cx);
    let read = if failure.is_some() && connected {
        refresh(root, true, cx)
    } else {
        read_sheets(root, connected, linked, cx)
    };
    let inventory = (connected && linked).then(|| {
        Button::secondary("party-empty-inventory", "Party inventory")
            .on_click(kit::clicked(cx, |root| _ = root.app.open_party_inventory()))
    });
    if let Some(error) = failure {
        let wait = connected.then(|| reader.refresh_wait()).flatten();
        let actions = kit::empty::steps([read, new]).children(inventory);
        let steps = kit::v_flex()
            .gap(crate::gui::theme::XS)
            .children(wait.map(kit::secondary_text))
            .child(actions);
        return kit::empty_state(
            icons::PARTY,
            "Could not read the party",
            error.to_owned(),
            Some(steps),
        )
        .into_any_element();
    }
    let title = if linked && reader.loading() {
        "Reading the party…"
    } else {
        NO_CHARACTERS
    };
    let steps = kit::empty::steps([new]).child(read).children(inventory);
    let help = "Add a character by hand, or read the party’s sheets from D&D Beyond.";
    let page = crate::Page::Party;
    super::page_empty(page, icons::PARTY, title, Some(help), steps).into_any_element()
}

fn body(
    root: &mut SplatRoot,
    connected: bool,
    room: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let narrow = narrow(room);
    let inventory_open = root.pages.party.inventory.shown.is_some();
    let empty = !root.app.party.has_members();
    let comparing = root.pages.party.comparing && !inventory_open && !empty;
    let party = &mut root.app.party;
    if let Some(PartyMember::ByHand(id)) = party.current()
        && !(narrow || inventory_open || party.by_hand.form.is_some())
    {
        party.by_hand.open(id);
    }
    let missing = splat_party_page::missing_runs(&root.app.party).map(kit::help);
    let page = kit::v_flex().size_full().children(missing);
    let rest = || div().flex_1().min_h_0();
    let alone = if inventory_open && (narrow || empty) {
        Some(inventory::pane(root, room, window, cx))
    } else if narrow && comparing {
        Some(compare::pane(root))
    } else if narrow {
        by_hand::pane(root, room, window, cx).or_else(|| {
            root.app
                .party_sheet_open()
                .then(|| sheet::view(root, connected, room, None, window, cx))
        })
    } else {
        None
    };
    if let Some(pane) = alone {
        let back = kit::Button::quiet("party-hand-back", "Party")
            .name("Back to the party")
            .icon(icons::HISTORY_BACK)
            .on_click(cx.listener(|root, _, window, cx| show_members(root, window, cx)));
        let line = list::line(vec![back], root, room, window, cx);
        return page
            .child(line.pb(crate::gui::theme::M))
            .child(rest().child(pane))
            .into_any_element();
    }
    let ribbon = list::list(root, room, window, cx);
    if narrow {
        return page.child(rest().child(ribbon)).into_any_element();
    }
    let content = if comparing {
        compare::pane(root)
    } else if let Some(form) = by_hand::pane(root, room, window, cx) {
        form
    } else if inventory_open && root.app.party.selected_sheet().is_none() {
        inventory::pane(root, room, window, cx)
    } else if inventory_open && room >= px(1400.) {
        let bag = (room * 0.46).clamp(px(400.), LIST_MEASURE);
        let left = room - bag - L;
        let sheet = sheet::view(root, connected, left, None, window, cx);
        let sheet = div().w(left).flex_none().child(sheet);
        let pane = inventory::pane(root, bag, window, cx);
        let bag = div().w(bag).flex_none().child(pane);
        let row = kit::flex_row().size_full().gap(L);
        row.child(sheet).child(bag).into_any_element()
    } else {
        let bag = inventory_open.then(|| inventory::pane(root, stats_width(room), window, cx));
        sheet::view(root, connected, room, bag, window, cx)
    };
    page.child(ribbon)
        .child(kit::rule())
        .child(rest().pt(S).child(content))
        .into_any_element()
}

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
    shows.then(|| bar::render(root, window, cx))
}
