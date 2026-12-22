//! The Party sheet: checks and saves beside the selected tab. Run shows the same pages with its
//! own actions (`page_body`).
mod stat_block;
mod stats;
use crate::gui::kit::{self, FoldHeading, Link, Segmented, TextField};
use crate::gui::theme::{
    Density, HAIRLINE_WIDTH, ICON_SLOT, L, LIST_MEASURE, M, MIN_TARGET, READER_MEASURE, S,
    SCROLL_BAR_WIDTH, Type, XS, colors,
};
use crate::gui::{SplatRoot, icons};
use crate::rolls::RollSource;
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, SharedString, Styled,
    Window, div, prelude::*, px,
};
use splat::content::dice_text::{D20, RollLink};
use splat_character::character::{ABILITIES, EntitySnapshot, profile};
use splat_content::combat::Pool;
use splat_party::combat_sync::{SyncState, fraction};
use splat_party::party::{
    BACKGROUND_PAGE, LiveValues, SHEET_PAGES, SheetBody, SheetEntry, SpellFilter, array,
    overview_death_saves, record_age, sheet_chips, sheet_entries, signed, skill_order, text, val,
};
use splat_party::party_bar::known;
use std::sync::Arc;

const SPELLS_PAGE: usize = 2;

fn id(words: String) -> ElementId {
    ElementId::Name(words.into())
}

/// The last value made, with what it was made from.
pub(super) type Kept<K, V> = std::cell::RefCell<Option<(K, Arc<[V]>)>>;

fn kept<K: PartialEq, V>(slot: &Kept<K, V>, of: K, make: impl FnOnce() -> Arc<[V]>) -> Arc<[V]> {
    let mut slot = slot.borrow_mut();
    if slot.as_ref().is_none_or(|(key, _)| *key != of) {
        *slot = Some((of, make()));
    }
    slot.as_ref().unwrap().1.clone()
}

/// The entries of a page. Its spells are parsed once for each version of the sheet.
pub(crate) fn entries(root: &SplatRoot, record: &EntitySnapshot, page: usize) -> Arc<[SheetEntry]> {
    let make = || sheet_entries(record, page).into();
    if page != SPELLS_PAGE {
        return make();
    }
    let version = (
        record.definition.splat_id,
        record.source.content_hash.clone(),
    );
    kept(&root.pages.party.spells, version, make)
}

/// The words in `Filter this page`, and the place they are for (`place`).
pub(crate) type Search = Option<(String, String)>;

fn place(host: &str, record: &EntitySnapshot, page: usize) -> String {
    format!("{host}-search-{}-{page}", record.definition.splat_id)
}

fn searched<'a>(root: &'a SplatRoot, place: &str) -> Option<&'a str> {
    let (at, words) = root.pages.party.search.as_ref()?;
    (at == place).then_some(&**words)
}

/// A filter's exact words choose it, alone or before other words: `Ritual: fire`.
fn query(search: &str) -> (&str, Option<SpellFilter>) {
    let (first, rest) = search.split_once(':').unwrap_or((search, ""));
    match SpellFilter::parse(&first.trim().to_lowercase()) {
        Some(filter) => (rest.trim(), Some(filter)),
        None => (search.trim(), None),
    }
}

fn spell_filters(root: &SplatRoot, place: &str, cx: &Context<SplatRoot>) -> kit::MenuButton {
    let (rest, selected) = query(searched(root, place).unwrap_or_default());
    let label = selected.map_or("Filters", SpellFilter::words);
    let trigger = Link::new("sheet-spell-filter", label);
    let menu = trigger.small().name("Filter spells");
    let menu = kit::MenuButton::link("sheet-spell-filters", menu);
    let choices = std::iter::once(None).chain(SpellFilter::ALL.map(Some));
    choices.fold(menu, |menu, choice| {
        let words = choice.map_or("All spells", SpellFilter::words);
        let search = choice.map_or_else(|| rest.to_owned(), |_| format!("{words}: {rest}"));
        let search = Some((place.to_owned(), search));
        let item = kit::MenuItem::new(words)
            .checked(selected == choice)
            .on_click(kit::clicked(cx, move |root| {
                root.pages.party.search.clone_from(&search);
            }));
        menu.item(match choice {
            Some(SpellFilter::Prepared) => {
                item.detail("Includes always prepared spells. Cantrips need no preparation.")
            }
            _ => item,
        })
    })
}

fn search_field(
    root: &SplatRoot,
    place: String,
    hint: String,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let words = searched(root, &place).unwrap_or_default().to_owned();
    let focus = root.pages.party.focus_search.take();
    let field = TextField::search_for(
        id(place.clone()),
        words,
        "Filter this page",
        hint,
        cx,
        move |root, words| root.pages.party.search = Some((place.clone(), words.to_owned())),
    );
    let field = field.clearable("sheet-clear-text", "Clear sheet search");
    let field = div().flex_1().min_w_0().child(field.focus(focus));
    let row = kit::h_flex().gap(S).max_w(READER_MEASURE).pt(XS);
    row.child(field)
}

/// Open the short rest that the DM screen asked for, once no other form holds the sheet.
fn follow_rest_request(root: &mut SplatRoot) {
    let editing = root.pages.party.page == SYNC_PAGE;
    let asked = root.pages.party.choose_dice.filter(|_| editing);
    let asked = asked.and_then(|(owner, held)| {
        let sync = root.app.party.editor_mut(owner)?;
        // The end of the form that held the request also ends the request.
        let open = sync.recovery_open();
        let ended = (held && !open) || sync.open_rest(false);
        (!ended).then_some((owner, open))
    });
    root.pages.party.choose_dice = asked;
}

/// The sheet of the selected character, with an optional inventory in place of the stats.
pub(super) fn view(
    root: &mut SplatRoot,
    connected: bool,
    widths: super::Widths,
    inventory: Option<AnyElement>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let Some(selected) = root.app.party.selected_sheet().map(str::to_owned) else {
        let words = "Select a character to read their sheet.";
        return kit::text(Type::Body, c.muted, words).into_any_element();
    };
    if std::mem::take(&mut root.app.party.wants_combat_sync) {
        choose_page(root, SYNC_PAGE);
    }
    follow_rest_request(root);
    let page = root.pages.party.page;
    let editing = page == SYNC_PAGE;
    let root: &SplatRoot = root;
    let state = &root.pages.party;
    let record = root.app.party.sheet(&selected);
    let separate = !widths.narrow() && (record.is_some() || inventory.is_some());
    let beside = widths.stats() + M + HAIRLINE_WIDTH;
    let room = widths.room - if separate { beside } else { Pixels::ZERO };
    let inner = room - SCROLL_BAR_WIDTH - S;
    let place = record
        .map(|record| place("party", record, page))
        .unwrap_or_default();
    let search = searched(root, &place);
    let no_search = search.is_none_or(|words| words.trim().is_empty());
    let mut side = inventory;
    let mut column = kit::v_flex().flex_1().min_w_0().h_full();
    let mut body = kit::v_flex().pt(XS).pr(S).pb(S);
    let mut stat_search = None;
    let mut spell_reader = None;
    if let Some(record) = record {
        let now = root.app.party.sheet_hp(&state.fight, record);
        let note = now.from.words();
        let note = note.map(|source| format!("HP from {source}. Sync shows the D&D Beyond sheet."));
        let panel = |room| {
            let id = record.definition.splat_id;
            let stats = stats::Stats {
                record,
                key: "party",
                roller: None,
                live: None,
                conditions: super::conditions(root, id, Some(record)),
                note: note.clone(),
                room,
                compact: window.viewport_size().height <= px(700.),
            };
            stats.panel(root, cx)
        };
        let away = separate && !state.members.selected_in_view;
        let summary = identity(root, record, &selected, away);
        if !separate {
            let name = record.definition.splat_name.clone();
            column = column
                .child(kit::text::one_line(Type::Name, c.text, name))
                .child(comparisons(record, now.hp, now.max, now.temp))
                .child(summary);
            if page == 0 && no_search {
                body = body.child(panel(inner));
            }
        } else if side.is_some() {
            body = body.child(summary);
        } else {
            let panel = panel(widths.stats() - SCROLL_BAR_WIDTH - XS);
            let pane = kit::Pane::new(id(format!("party-stats-{selected}")))
                .flush()
                .header(summary)
                .child(div().pr(XS).child(panel));
            side = Some(pane.into_any_element());
        }
        stat_search = (page == 0).then(|| {
            let next = search.is_none().then(|| (place.clone(), String::new()));
            kit::IconButton::new("party-stat-search", icons::SEARCH, "Filter stat block")
                .toggled(search.is_some())
                .on_click(kit::clicked(cx, move |root| {
                    let state = &mut root.pages.party;
                    state.focus_search.set(next.is_some());
                    state.search.clone_from(&next);
                }))
        });
    }
    let search_width = stat_search
        .as_ref()
        .map_or(Pixels::ZERO, |_| kit::IconButton::SIZE);
    let chosen = PARTY_PAGES.iter().position(|(at, _)| *at == page);
    let pages = PARTY_PAGES.map(|(_, words)| words);
    let tabs = Segmented::new("party-sheet-pages", pages, chosen.unwrap_or(0));
    let tabs = tabs.on_select(kit::on_edit(cx, |root, index: &usize| {
        choose_page(root, PARTY_PAGES[*index].0);
    }));
    let tight = tabs.width(window) > room - search_width;
    let tabs = if tight { tabs.small() } else { tabs };
    let tabs = kit::h_flex()
        .justify_between()
        .flex_none()
        .child(div().flex_1().min_w_0().child(tabs))
        .children(stat_search);
    column = column.child(tabs).child(kit::rule());
    if editing {
        let fights = |r: &EntitySnapshot| state.fight.contains_key(&r.definition.splat_id);
        let fight = "Sync edits the D&D Beyond sheet. The ribbon shows fight HP.";
        column = column.child(sync_heading(root, record, window)).children(
            record
                .is_some_and(fights)
                .then(|| kit::secondary_text(fight)),
        );
        body = body.child(sync_body(root, connected, window, cx));
    } else if let Some(record) = record {
        if page == 0 {
            if search.is_some() {
                let hint = "Find actions, spells or traits…".to_owned();
                let field = search_field(root, place.clone(), hint, cx);
                column = column.child(field.child(spell_filters(root, &place, cx)));
            }
            let (block, reader) = stat_block::body(root, record, inner, cx);
            body = body.child(block);
            spell_reader = reader;
            if no_search {
                body = body
                    .child(kit::gap(M))
                    .child(technical(root, record, &selected, cx));
            }
        } else {
            if entries(root, record, page).len() > 8 {
                let hint = format!("Find {}…", SHEET_PAGES[page].1.to_lowercase());
                column = column.child(search_field(root, place, hint, cx));
            }
            body = body.child(page_body(root, record, page, None, cx));
        }
    } else if !root.app.party.reader.loading() {
        body = body.child(kit::text(Type::Body, c.muted, missing_sheet(connected)));
    }
    let scope = kit::UndoScope::new("party-sheet");
    let owner = root.app.party.selected_owner().filter(|_| connected);
    let results = owner.map_or_else(Vec::new, |owner| {
        let host = super::sync_editor::Host::Party(owner);
        super::sync_editor::result(host, root.app.party.combat(), &scope, cx)
    });
    let mut pane = kit::Pane::form(id(format!("party-sheet-{selected}-{page}")), &scope)
        .child(body)
        .messages(results);
    if !separate && page == 0 && no_search {
        pane = pane.scroll(&state.overview_scroll);
    }
    let frame = if spell_reader.is_some() && !no_search {
        pane = pane.fit();
        kit::v_flex().min_h_0()
    } else {
        div().flex_1().min_h_0()
    };
    let column = column
        .child(kit::target(frame.child(pane), "party-sheet-body"))
        .children(spell_reader);
    kit::tabs::scope(kit::flex_row(), "party-sheet-pages")
        .size_full()
        .when_some(side, |row, side| {
            row.child(div().w(widths.stats()).h_full().flex_none().child(side))
                .child(div().h_full().w(HAIRLINE_WIDTH).mr(M).bg(c.hairline))
        })
        .child(column)
        .into_any_element()
}

/// HP and the comparisons, for a sheet whose ribbon can be out of view.
fn comparisons(record: &EntitySnapshot, hp: Option<i64>, max: Option<i64>, temp: i64) -> gpui::Div {
    let [pp, insight, dc] = splat_party_page::compare_values(Some(record));
    let ac = format!("AC {}", val(record, "armor_class"));
    let row = kit::wrapping_row()
        .gap_x(S)
        .child(kit::hp::readout(hp, max, Type::Small))
        .children((temp > 0).then(|| kit::hp::temp(temp, Type::Small)))
        .child(kit::secondary_text(ac))
        .child(kit::secondary_text(format!(
            "PP {pp} · Ins {insight} · DC {dc}"
        )));
    kit::target(row, "Sheet comparisons")
}

/// A preview of a roll replaces the class line in the same space, so its target stays.
fn identity(root: &SplatRoot, record: &EntitySnapshot, selected: &str, away: bool) -> gpui::Div {
    use kit::WithTooltip as _;
    let c = colors();
    let url = format!("https://www.dndbeyond.com/characters/{selected}");
    let summary = if let Some(roll) = root.app.sheet_preview(&root.ctx) {
        let total = kit::text::one_line(Type::Strong, c.accent, roll.total).id("party-sheet-roll");
        let total = kit::named_target(total, gpui::Role::Label, roll.detail.clone());
        kit::target(total.with_tooltip(roll.detail), "Sheet roll").into_any_element()
    } else {
        let line = splat_party_page::class_line(record);
        kit::text::one_line(Type::Small, c.muted, line.clone())
            .id("party-class")
            .with_tooltip(line)
            .into_any_element()
    };
    let name = away.then(|| {
        let name = record.definition.splat_name.clone();
        let line = kit::text::one_line(Type::Strong, c.text, name.clone());
        let line = line.id("party-away-name").min_w_0().with_tooltip(name);
        kit::target(line, "Selected sheet name")
    });
    let site = Link::new("party-sheet-ddb", "D&D Beyond ↗")
        .small()
        .on_click(move |_, _, cx| cx.open_url(&url));
    kit::h_flex()
        .flex_none()
        .min_h(MIN_TARGET)
        .gap(S)
        .pr(S)
        .children(name)
        .child(div().flex_1().min_w_0().child(summary))
        .child(site)
}

pub(super) fn missing_sheet(connected: bool) -> &'static str {
    if connected {
        "Not read yet. Select Refresh party."
    } else {
        "Connect to read this sheet."
    }
}

fn sync_heading(root: &SplatRoot, record: Option<&EntitySnapshot>, window: &Window) -> gpui::Div {
    use crate::encounter_run::view::sync_status;
    let sync = root.app.party.combat();
    let mut shown = sync_status(sync.map_or(SyncState::Off, |sync| sync.state()));
    if sync.is_some_and(|sync| sync.read_failed()) {
        shown.word = "Read failed";
    }
    // A change in progress does not move the read time.
    let saved = kit::text::width(window, Type::Small, sync_status(SyncState::Matching).word);
    let age = record.map_or_else(
        || "No successful read yet".to_owned(),
        |record| format!("Last read {}", record_age(record)),
    );
    let ready = sync.filter(|sync| sync.ready());
    let writes = ready.map(|sync| !sync.read_only());
    let access = match writes.or_else(|| record?.source.raw["canEdit"].as_bool()) {
        Some(true) => "Can edit",
        Some(false) => "Read only",
        None => "Permissions unknown",
    };
    kit::wrapping_row()
        .gap_x(M)
        .pt(XS)
        .child(kit::status(&kit::Status::of(&shown)).min_w(ICON_SLOT + XS + saved))
        .child(kit::secondary_text(format!("{age} · {access}")))
}

fn sync_body(
    root: &SplatRoot,
    connected: bool,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let party = &root.app.party;
    let help = |words: &'static str| kit::help(words).into_any_element();
    let Some(owner) = party.selected_owner() else {
        return help("Link this campaign to D&D Beyond to read the sheet.");
    };
    if !connected {
        return help("Connect D&D Beyond to read this sheet.");
    }
    if party.combat().is_some_and(|sync| sync.enabled) {
        let name = party
            .reader
            .member_name(&owner.character.to_string())
            .to_owned();
        let host = super::sync_editor::Host::Party(owner);
        let state = Some(&root.pages.party);
        return super::sync_editor::panel(host, party.combat(), &name, state, window, cx);
    }
    let read = move |root: &mut SplatRoot| {
        if root.app.party.selected_owner() == Some(owner)
            && let Some(session) = root.app.settings.campaign_session().1
        {
            root.app.party.reader.refresh(session, &root.ctx, false);
        }
    };
    let read = kit::Button::secondary("party-check-sheet", "Read now")
        .blocked(party.reader.refresh_wait())
        .on_click(kit::clicked(cx, read));
    let words = if party.combat_sync() {
        "Select Read now to read this sheet."
    } else {
        "Read now leaves sync off. Turn on Combat sync to edit linked sheets. Each fight has its own sync setting."
    };
    kit::v_flex()
        .gap(S)
        .child(read)
        .child(help(words))
        .into_any_element()
}

/// The run's row that shows a sheet's page: its numbers roll there.
pub(crate) struct RunRow<'a> {
    pub index: usize,
    pub live: &'a LiveValues,
    /// The count and tiles of the Actions page.
    pub actions: Option<(usize, AnyElement)>,
}

/// One page of a sheet.
pub(crate) fn page_body(
    root: &SplatRoot,
    record: &EntitySnapshot,
    page: usize,
    run: Option<RunRow>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    if let (0, Some(RunRow { index, live, .. })) = (page, &run) {
        let room = root.pages.party.run_room.clone();
        let stats = stats::Stats {
            record,
            key: "run",
            roller: Some(*index),
            live: Some(live),
            conditions: super::condition_lines(Some(&live.conditions), Some(record)),
            note: None,
            room: room.get(),
            compact: false,
        };
        let measure = kit::on_prepaint(move |bounds, window, _| {
            if room.replace(bounds.size.width) != bounds.size.width {
                window.refresh();
            }
        });
        let compared = comparisons(record, live.hp, live.max_hp, live.temporary_hp);
        let page = kit::v_flex().relative().gap(S).child(measure);
        let page = page.child(compared).child(stats.panel(root, cx));
        return page.into_any_element();
    }
    let host = run.as_ref().map_or("party", |_| "run");
    let owner = format!("{host}-{}-{page}", record.definition.splat_id);
    let selection = id(format!("{owner}-{:?}", run.as_ref().map(|run| run.index)));
    let body = match page {
        BACKGROUND_PAGE => background(root, record, &owner, cx),
        SPELLS_PAGE => {
            let place = place(host, record, page);
            let field = search_field(root, place.clone(), "Find spells…".into(), cx);
            let field = field.child(spell_filters(root, &place, cx));
            let spells = stat_block::spells(root, record, &place, cx);
            kit::v_flex()
                .gap(S)
                .child(field)
                .child(spells)
                .into_any_element()
        }
        _ => details(root, record, page, run, &owner, cx),
    };
    kit::v_flex()
        .relative()
        .child(kit::markdown::select::entry(selection, None))
        .child(body)
        .child(kit::markdown::select::end())
        .into_any_element()
}

fn section(title: &str, count: usize, first: bool) -> AnyElement {
    kit::group_heading(title, count, first).into_any_element()
}

fn fact(label: &str, values: impl IntoIterator<Item = impl std::fmt::Display>) -> AnyElement {
    kit::fact::fact_line(label, values).into_any_element()
}

/// Prose in the reader's measure, a paragraph at a time.
fn prose(label: Option<&str>, words: &str) -> AnyElement {
    let label = label.map(|label| kit::secondary_text(label.to_owned()).pt(S));
    let paragraphs = words.split("\n\n");
    let paragraphs =
        paragraphs.map(|words| kit::text(Type::ProseCompact, colors().text, words.to_owned()));
    let column = kit::v_flex().gap(XS).max_w(READER_MEASURE);
    column
        .children(label)
        .children(paragraphs)
        .into_any_element()
}

fn toggle(
    key: String,
    cx: &Context<SplatRoot>,
) -> impl Fn(&bool, &mut Window, &mut gpui::App) + 'static {
    kit::on_edit(cx, move |root, open: &bool| {
        let state = &mut root.pages.party;
        if *open {
            state.reveal.set(Some(key.clone()));
            state.open.insert(key.clone());
        } else {
            state.open.remove(&key);
        }
    })
}

/// A quiet caret section that stays open under `key`.
fn quiet(
    root: &SplatRoot,
    key: String,
    title: &str,
    cx: &Context<SplatRoot>,
    body: impl FnOnce() -> Vec<AnyElement>,
) -> AnyElement {
    let open = root.pages.party.open.contains(&key);
    let section = kit::QuietSection::new(id(format!("party-quiet-{key}")), title.to_owned())
        .open(open)
        .on_toggle(toggle(key, cx));
    let body = if open { body() } else { Vec::new() };
    section.children(body).into_any_element()
}

fn background(
    root: &SplatRoot,
    record: &EntitySnapshot,
    key: &str,
    cx: &Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let who = record.profile();
    let details = profile::detail_rows(&who.details);
    let characteristics = profile::characteristic_rows(&who.characteristics);
    let story = profile::story_rows(&who.story);
    let mut column = kit::v_flex().max_w(LIST_MEASURE);
    let rows = details.len() + characteristics.len() + story.len() + who.companions.len();
    if who.background.is_none() && rows == 0 {
        let words = "This sheet has no background, details or notes.";
        return column
            .child(section("Background", 0, true))
            .child(kit::text(Type::Body, c.muted, words))
            .into_any_element();
    }
    if let Some(background) = &who.background {
        let custom = if background.custom { " (custom)" } else { "" };
        let name = format!("{}{custom}", background.name);
        let feature = who.background_feature.as_ref().map(|(_, feature)| feature);
        let feats = &background.feats;
        column = column
            .child(section("Background", 0, true))
            .child(kit::text(Type::Strong, c.text, name))
            .children(feature.map(|feature| fact("Feature", [&feature.name])))
            .children((!feats.is_empty()).then(|| fact("Feats", feats)));
        let words = &background.description;
        if !words.is_empty() || feature.is_some() {
            let texts = || {
                let own = (!words.is_empty()).then(|| prose(None, words));
                let feature =
                    feature.map(|feature| prose(Some(&feature.name), &feature.description));
                own.into_iter().chain(feature).collect()
            };
            let key = format!("{key}-background-text");
            column = column.child(quiet(root, key, "Background text", cx, texts));
        }
    }
    if !details.is_empty() {
        let details = details.iter().map(|(label, value)| fact(label, [value]));
        column = column
            .child(section("Details", 0, false))
            .child(kit::wrapping_row().gap_x(L).children(details));
    }
    for (title, rows) in [("Characteristics", characteristics), ("Notes", story)] {
        if !rows.is_empty() {
            column = column
                .child(section(title, 0, false))
                .children(rows.iter().map(|(label, words)| prose(Some(label), words)));
        }
    }
    if !who.companions.is_empty() {
        let help = "Stat blocks are not imported. HP is the printed value.";
        column = column
            .child(section("Companions", who.companions.len(), false))
            .child(kit::help(help));
    }
    for companion in who.companions.values() {
        let words = &companion.description;
        column = column
            .child(kit::text(Type::Strong, c.text, companion.name.clone()).pt(S))
            .child(kit::secondary_text(profile::companion_line(companion)))
            .children((!words.is_empty()).then(|| prose(None, words)));
    }
    column.into_any_element()
}

fn casting_facts(record: &EntitySnapshot) -> gpui::Div {
    let help = "Spell text shows the printed numbers. Splat does not work out upcasting or this character’s own bonuses.";
    let facts = [
        ("Spell save DC", "saveDcs"),
        ("Spell attack", "spellAttacks"),
        ("Casting modifier", "modifiers"),
    ];
    let lines = facts.into_iter().flat_map(|(label, which)| {
        let values = array(&record.character.casting[which]).iter();
        values.map(move |value| {
            let number = value["value"].as_i64().filter(|_| which == "spellAttacks");
            let number = number.map(crate::design::signed);
            let number = number.unwrap_or_else(|| value["value"].to_string());
            let sources = array(&value["sources"])
                .iter()
                .filter_map(|source| source.as_str());
            fact(label, std::iter::once(number.as_str()).chain(sources))
        })
    });
    kit::v_flex().child(kit::help(help)).children(lines)
}

fn uses_left(record: &EntitySnapshot, key: &str, pool: &Pool) -> String {
    let left = record.initial.resources.get(key).copied();
    format!("{} remaining", fraction(known(left), pool.max))
}

/// The entries of one page, with the page's own facts first.
fn details(
    root: &SplatRoot,
    record: &EntitySnapshot,
    page: usize,
    run: Option<RunRow>,
    owner: &str,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let search = searched(root, &place("party", record, page)).filter(|_| run.is_none());
    let search = search.unwrap_or_default().trim().to_lowercase();
    let here = run.is_none();
    let actions = run.and_then(|run| run.actions);
    let mut column = kit::v_flex().max_w(LIST_MEASURE);
    let first = actions.is_none();
    if let Some((count, tiles)) = actions {
        column = column.child(section("Attacks", count, true)).child(tiles);
    }
    // Number the entries before the filter hides any of them.
    let entries = entries(root, record, page);
    let shown: Vec<_> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| {
            let words = format!("{} {}", entry.name, entry.meta).to_lowercase();
            search.is_empty() || words.contains(&search)
        })
        .collect();
    let (title, none) = match page {
        1 => (
            "Action descriptions",
            "No action descriptions for this character.",
        ),
        3 => ("Equipment & coins", "This character has none."),
        _ => ("Features & traits", "This character has none."),
    };
    column = column.child(section(title, shown.len(), first));
    if page == 3 {
        if here {
            column = column.child(super::sync_editor::personal(root, cx));
        }
        let coins = profile::coins(&record.source.raw);
        let coins = coins.map_or_else(|| "None".into(), |coins| profile::coin_line(&coins));
        column = column.child(fact("Coins", [coins]));
    }
    if shown.is_empty() {
        let words = if search.is_empty() {
            none.to_owned()
        } else {
            crate::design::no_matches("entries")
        };
        column = column.child(kit::text(Type::Body, colors().muted, words));
    }
    let row = |(at, entry): (usize, &SheetEntry)| {
        entry_row(root, format!("{owner}-{at}-{:?}", entry.name), entry, cx)
    };
    column
        .children(shown.into_iter().map(row))
        .into_any_element()
}

/// An entry's name and source, and its words while it is open.
fn entry_row(
    root: &SplatRoot,
    key: String,
    entry: &SheetEntry,
    cx: &Context<SplatRoot>,
) -> AnyElement {
    let open = root.pages.party.open.contains(&key);
    let (name, meta) = (&entry.name, &entry.meta);
    let meta = Some(meta).filter(|meta| !meta.is_empty());
    let words = meta.map_or_else(|| name.clone(), |meta| format!("{name} · {meta}"));
    let meta = meta.map(|meta| kit::fact::secondary_summary(meta.clone()).min_w_0());
    let line = kit::wrapping_row()
        .gap_x(S)
        .flex_1()
        .min_w_0()
        .min_h(Density::Read.row())
        .justify_between()
        .child(kit::body_text(name.clone()).min_w_0())
        .children(meta);
    let row = FoldHeading::new(id(format!("party-entry-{key}")), words, open)
        .child(line)
        .on_toggle(toggle(key, cx));
    let text = open.then(|| prose(None, entry.body.words()));
    let text = text.map(|text| div().pl(ICON_SLOT).pb(S).child(text));
    kit::v_flex().child(row).children(text).into_any_element()
}

/// The words behind `Technical details`, made once for each version of the sheet.
fn technical(
    root: &SplatRoot,
    record: &EntitySnapshot,
    selected: &str,
    cx: &Context<SplatRoot>,
) -> AnyElement {
    let body = || {
        let version = record.source.content_hash.clone();
        let make = || splat_party_page::technical(record).into();
        let checked: Arc<[String]> = kept(&root.pages.party.technical, version, make);
        let reader = &root.app.party.reader;
        let source = &record.source;
        let copy = reader.campaign_path();
        let copy = copy.map(|root| record.campaign_path(root));
        let copy = copy.map(|path| format!("Campaign copy: {}", path.display()));
        let cache = reader.local_scope().and_then(|scope| {
            let cache = crate::hermetic::character_cache().ok()?;
            cache
                .path(scope, &source.campaign_id, &source.character_id)
                .ok()
        });
        let cache = cache.map(|path| format!("Local copy: {}", path.display()));
        let lines = checked.iter().cloned().chain(copy).chain(cache);
        lines
            .map(|line| kit::help(line).into_any_element())
            .collect()
    };
    let key = format!("party-tech-{selected}");
    quiet(root, key, "Technical details", cx, body)
}

/// Party combines three pages, without changing the numbers that Run uses.
pub(super) const SYNC_PAGE: usize = SHEET_PAGES.len();
const PARTY_PAGES: [(usize, &str); 5] = [
    (0, "Stat block"),
    SHEET_PAGES[3],
    SHEET_PAGES[4],
    SHEET_PAGES[5],
    (SYNC_PAGE, "Sync"),
];

pub(super) fn choose_page(root: &mut SplatRoot, page: usize) {
    let state = &mut root.pages.party;
    if state.page != page {
        state.page = page;
        state.search = None;
    }
}
