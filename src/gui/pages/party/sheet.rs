//! The Party sheet: checks and saves beside the selected tab. Run shows the same pages with its
//! own actions (`page_body`).
mod stat_block;
mod stats;
use crate::design::memo::Revision;
use crate::gui::SplatRoot;
use crate::gui::kit::{self, FoldHeading, Link, Segmented, TextField};
use crate::gui::theme::{
    Density, HAIRLINE_WIDTH, ICON_SLOT, L, LIST_MEASURE, M, MIN_TARGET, READER_MEASURE, S,
    SCROLL_BAR_WIDTH, Type, XS, colors,
};
use crate::rolls::RollSource;
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, Styled, Window, div,
    prelude::*, px,
};
use splat::content::dice_text::{D20, RollLink};
use splat_character::character::{ABILITIES, EntitySnapshot, profile};
use splat_content::combat::Pool;
use splat_party::combat_sync::fraction;
use splat_party::party::{
    BACKGROUND_PAGE, LiveValues, SHEET_PAGES, SheetBody, SheetEntry, SpellFilter, array,
    definition_words, overview_death_saves, sheet_chips, sheet_entries, signed, skill_order,
    spell_dc, text, val,
};
use splat_party::party_bar::known;
use std::{collections::HashMap, sync::Arc};
use uuid::Uuid;

const SPELLS_PAGE: usize = 2;
const NONE: &str = "None on this sheet.";

/// Who draws a sheet. Its folds, its search and its Find belong to that place.
#[derive(Clone)]
pub(crate) enum Host {
    Party,
    Run,
    /// Lookup or a pin. `open` follows a link there.
    Reader {
        key: &'static str,
        find: kit::FindHandle,
        open: kit::markdown::OnNote,
    },
}

impl Host {
    pub(super) fn key(&self) -> &'static str {
        match self {
            Self::Party => "party",
            Self::Run => "run",
            Self::Reader { key, .. } => key,
        }
    }

    fn find(&self) -> Option<&kit::FindHandle> {
        match self {
            Self::Reader { find, .. } => Some(find),
            _ => None,
        }
    }

    /// Lets Find mark a line by its words.
    fn found(&self, id: ElementId, words: &str, line: gpui::Div) -> gpui::Div {
        let mark = kit::find::row_mark(self.find(), &id, || words.to_owned());
        line.relative().children(mark)
    }

    /// A line of words that Find can mark. `key` and the words name it in the reader.
    pub(super) fn words(
        &self,
        key: &str,
        words: impl Into<String>,
        draw: impl FnOnce(String) -> gpui::Div,
    ) -> gpui::Div {
        let words = words.into();
        let line = draw(words.clone());
        self.found(id(format!("{key}-{words}")), &words, line)
    }

    /// The text of a fold, None while it is closed. Find always knows its words, and opens it.
    fn fold(
        &self,
        key: &str,
        words: impl FnOnce() -> String,
        text: Option<gpui::Div>,
    ) -> Option<AnyElement> {
        let mark = kit::find::fold_mark(self.find(), &text_id(key), text.is_some(), words);
        match text {
            Some(text) => Some(text.relative().children(mark).into_any_element()),
            None => mark,
        }
    }

    /// Find holds a fold open while the current match has this mark.
    fn held(&self, mark: &ElementId) -> Held {
        self.find().filter(|find| find.holds(mark)).cloned()
    }
}

type Held = Option<kit::FindHandle>;

/// The mark of a fold's text.
fn text_id(key: &str) -> ElementId {
    id(format!("{key}-text"))
}

fn is_open(root: &SplatRoot, key: &str, held: &Held) -> bool {
    root.pages.party.open.contains(key) || held.is_some()
}

fn close(root: &mut SplatRoot, key: &str, held: &Held) {
    root.pages.party.open.remove(key);
    if let Some(find) = held {
        find.let_go();
    }
}

fn id(words: String) -> ElementId {
    ElementId::Name(words.into())
}

pub(super) type Kept<K, V> = std::cell::RefCell<Option<(K, Arc<[V]>)>>;

/// The prepared spells of each sheet, for one version of it. Two sheets can be on screen.
pub(super) type Spells = std::cell::RefCell<HashMap<Uuid, Kept<(Revision, String), SheetEntry>>>;

fn kept<K: PartialEq, V>(slot: &Kept<K, V>, of: K, make: impl FnOnce() -> Arc<[V]>) -> Arc<[V]> {
    let mut slot = slot.borrow_mut();
    if slot.as_ref().is_none_or(|(key, _)| *key != of) {
        *slot = Some((of, make()));
    }
    slot.as_ref().unwrap().1.clone()
}

pub(crate) fn entries(root: &SplatRoot, record: &EntitySnapshot, page: usize) -> Arc<[SheetEntry]> {
    let make = || sheet_entries(record, page).into();
    if page != SPELLS_PAGE {
        return make();
    }
    let version = (
        root.app.party.reader.revision.revision(),
        record.source.content_hash.clone(),
    );
    let mut spells = root.pages.party.spells.borrow_mut();
    let slot = spells.entry(record.definition.splat_id).or_default();
    kept(slot, version, make)
}

/// The place (`place`), the words in `Filter this page`, and the filter that the menu chose.
pub(crate) type Search = Option<(String, String, Option<SpellFilter>)>;

fn place(host: &str, record: &EntitySnapshot, page: usize) -> String {
    format!("{host}-search-{}-{page}", record.definition.splat_id)
}

fn searched<'a>(root: &'a SplatRoot, place: &str) -> (&'a str, Option<SpellFilter>) {
    let search = root.pages.party.search.as_ref();
    let search = search.filter(|(at, ..)| at == place);
    search.map_or(("", None), |(_, words, chosen)| (words, *chosen))
}

/// A filter's exact words also choose it, alone or before other words: `Ritual: fire`.
fn query((search, chosen): (&str, Option<SpellFilter>)) -> (&str, Option<SpellFilter>) {
    let (first, rest) = search.split_once(':').unwrap_or((search, ""));
    let named = |filter: &SpellFilter| filter.words().eq_ignore_ascii_case(first.trim());
    match SpellFilter::ALL.into_iter().find(named) {
        Some(filter) => (rest.trim(), Some(filter)),
        None => (search.trim(), chosen),
    }
}

fn spell_filters(root: &SplatRoot, place: &str, cx: &Context<SplatRoot>) -> kit::MenuButton {
    let (rest, selected) = query(searched(root, place));
    let label = selected.map_or("Filters", SpellFilter::words);
    let trigger = Link::new("sheet-spell-filter", label);
    let menu = trigger.small().name("Filter spells");
    let menu = kit::MenuButton::link("sheet-spell-filters", menu);
    let choices = std::iter::once(None).chain(SpellFilter::ALL.map(Some));
    choices.fold(menu, |menu, choice| {
        let words = choice.map_or("All spells", SpellFilter::words);
        let search = Some((place.to_owned(), rest.to_owned(), choice));
        let item = kit::MenuItem::new(words).checked(selected == choice);
        menu.item(item.on_click(kit::clicked(cx, move |root| {
            root.pages.party.search.clone_from(&search);
        })))
    })
}

fn search_field(
    root: &SplatRoot,
    place: String,
    hint: String,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let (words, chosen) = searched(root, &place);
    let field = TextField::search_for(
        id(place.clone()),
        words.to_owned(),
        "Filter this page",
        hint,
        cx,
        move |root, words| {
            root.pages.party.search = Some((place.clone(), words.to_owned(), chosen))
        },
    );
    let field = field.clearable("sheet-clear-text", "Clear sheet search");
    let field = div().flex_1().min_w_0().child(field);
    let row = kit::h_flex().gap(S).max_w(READER_MEASURE).pt(XS);
    row.child(field)
}

pub(super) fn view(
    root: &mut SplatRoot,
    connected: bool,
    whole: Pixels,
    inventory: Option<AnyElement>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let Some(selected) = root.app.party.selected_sheet().map(str::to_owned) else {
        let words = "Select a character to read their sheet.";
        return kit::text(Type::Body, c.muted, words).into_any_element();
    };
    let page = root.pages.party.page;
    let editing = page == SYNC_PAGE;
    let root: &SplatRoot = root;
    let state = &root.pages.party;
    let record = root.app.party.sheet(&selected);
    let separate = !super::narrow(whole) && (record.is_some() || inventory.is_some());
    let beside = super::stats_width(whole);
    let room = match separate {
        true => whole - beside - M - HAIRLINE_WIDTH,
        false => whole,
    };
    let inner = room - SCROLL_BAR_WIDTH - S;
    let place = record
        .map(|record| place("party", record, page))
        .unwrap_or_default();
    let no_search = query(searched(root, &place)) == ("", None);
    let mut side = inventory;
    let mut column = kit::v_flex().flex_1().min_w_0().h_full();
    let mut body = kit::v_flex().pt(XS).pr(S).pb(S);
    let mut spell_reader = None;
    if let Some(record) = record {
        let now = root.app.party.sheet_hp(&state.fight, record);
        let note = now.from.words();
        let note = note.map(|source| format!("HP from {source}. Sync shows the D&D Beyond sheet."));
        let panel = |room| {
            let id = record.definition.splat_id;
            let stats = stats::Stats {
                record,
                host: &Host::Party,
                roller: None,
                live: None,
                conditions: super::conditions(root, id, Some(record)),
                note: note.clone(),
                room,
                compact: window.viewport_size().height <= px(700.),
            };
            stats.panel()
        };
        let summary = identity(root, record, &selected, separate);
        if !separate {
            let name = record.definition.splat_name.clone();
            column = column
                .child(kit::text::one_line(Type::Name, c.text, name))
                .child(comparisons(
                    &Host::Party,
                    (now.hp, now.max, now.temp),
                    numbers(record),
                ))
                .child(summary);
            if page == 0 && no_search {
                body = body.child(panel(inner));
            }
        } else if side.is_some() {
            body = body.child(summary);
        } else {
            let panel = panel(beside - SCROLL_BAR_WIDTH - XS);
            let pane = kit::Pane::new(id(format!("party-stats-{selected}")))
                .flush()
                .header(summary)
                .child(div().pr(XS).child(panel));
            side = Some(pane.into_any_element());
        }
    }
    let chosen = PARTY_PAGES.iter().position(|(at, _)| *at == page);
    let pages = PARTY_PAGES.map(|(_, words)| words);
    let tabs = Segmented::new("party-sheet-pages", pages, chosen.unwrap_or(0));
    let tabs = tabs.on_select(kit::on_edit(cx, |root, index: &usize| {
        choose_page(root, PARTY_PAGES[*index].0);
    }));
    let tight = tabs.width(window) > room;
    let tabs = if tight { tabs.small() } else { tabs };
    let tabs = kit::h_flex().flex_none().child(tabs);
    column = column.child(tabs).child(kit::rule());
    let owner = root.app.party.selected_owner().filter(|_| connected);
    let sync = root.app.party.combat();
    if let (true, Some(_), Some(owner)) = (editing, record, owner) {
        let name = root.app.party.reader.member_name(&selected);
        let host = super::sync_editor::Host::Party(owner);
        let panel = super::sync_editor::panel(host, sync, name, Some(state), window, cx);
        body = body.child(panel);
    } else if let Some(record) = record.filter(|_| !editing) {
        let hint = match page {
            0 => "Find actions, spells or traits…".to_owned(),
            _ => format!("Find {}…", SHEET_PAGES[page].1.to_lowercase()),
        };
        if page != BACKGROUND_PAGE {
            let filters = (page == 0).then(|| spell_filters(root, &place, cx));
            column = column.child(search_field(root, place, hint, cx).children(filters));
        }
        if page == 0 {
            let (block, reader) = stat_block::body(root, record, &Host::Party, inner, cx);
            body = body.child(block);
            spell_reader = reader;
            if no_search {
                body = body
                    .child(kit::gap(M))
                    .child(technical(root, record, &selected, cx));
            }
        } else {
            body = body.child(page_body(root, record, page, None, cx));
        }
    } else if editing || !root.app.party.reader.loading() {
        body = body.child(kit::help(missing_sheet(connected)));
    }
    let scope = kit::UndoScope::new("party-sheet");
    let results = owner.map_or_else(Vec::new, |owner| {
        let host = super::sync_editor::Host::Party(owner);
        super::sync_editor::result(host, sync, cx)
    });
    let pane = kit::Pane::form(id(format!("party-sheet-{selected}-{page}")), &scope)
        .child(body)
        .messages(results);
    let pane = div().flex_1().min_h_0().child(pane);
    let column = column
        .child(kit::target(pane, "party-sheet-body"))
        .children(spell_reader);
    kit::tabs::scope(kit::flex_row(), "party-sheet-pages")
        .size_full()
        .when_some(side, |row, side| {
            row.child(div().w(beside).h_full().flex_none().child(side))
                .child(div().h_full().w(HAIRLINE_WIDTH).mr(M).bg(c.hairline))
        })
        .child(column)
        .into_any_element()
}

/// AC, passive Perception, passive Insight and the spell save DC.
type Numbers = [Option<i64>; 4];

fn numbers(record: &EntitySnapshot) -> Numbers {
    let stat = |key| record.stat(key);
    let (ac, dc) = (stat("armor_class"), spell_dc(record));
    [ac, stat("passive_perception"), stat("passive_insight"), dc]
}

pub(super) fn comparisons(
    host: &Host,
    (hp, max, temp): (Option<i64>, Option<i64>, i64),
    numbers: Numbers,
) -> gpui::Div {
    let [ac, pp, insight, dc] = numbers.map(known);
    let ac = format!("AC {ac}");
    let others = format!("PP {pp} · Ins {insight} · DC {dc}");
    let extra = Some(temp).filter(|temp| *temp > 0);
    let words = format!(
        "HP {}{}\n{ac}\n{others}",
        fraction(known(hp), known(max)),
        extra.map_or_else(String::new, |temp| format!(" +{temp}")),
    );
    let row = host.found(
        id(format!("{}-now", host.key())),
        &words,
        kit::wrapping_row(),
    );
    let row = row
        .gap_x(S)
        .child(kit::hp::readout(hp, max))
        .children(extra.map(kit::hp::temp))
        .child(kit::secondary_text(ac))
        .child(kit::secondary_text(others));
    kit::target(row, "Sheet comparisons")
}

fn identity(root: &SplatRoot, record: &EntitySnapshot, selected: &str, named: bool) -> gpui::Div {
    use kit::WithTooltip as _;
    let c = colors();
    let url = format!("https://www.dndbeyond.com/characters/{selected}");
    let summary = if let Some(roll) = RollSource::sheet_preview(&root.ctx, record) {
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
    let name = named.then(|| {
        let name = record.definition.splat_name.clone();
        let line = kit::text::one_line(Type::Strong, c.text, name.clone());
        let line = line.id("party-sheet-name").min_w_0().with_tooltip(name);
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

/// The run's row that shows a sheet's page: its numbers roll there.
pub(crate) struct RunRow<'a> {
    pub index: usize,
    pub live: &'a LiveValues,
    pub actions: Option<(usize, AnyElement)>,
}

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
            host: &Host::Run,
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
        let hp = (live.hp, live.max_hp, live.temporary_hp);
        let compared = comparisons(&Host::Run, hp, numbers(record));
        let page = kit::v_flex().relative().gap(S).child(measure);
        let page = page.child(compared).child(stats.panel());
        return page.into_any_element();
    }
    let host = run.as_ref().map_or(Host::Party, |_| Host::Run);
    let owner = format!("{}-{}-{page}", host.key(), record.definition.splat_id);
    let selection = id(format!("{owner}-{:?}", run.as_ref().map(|run| run.index)));
    let body = match page {
        BACKGROUND_PAGE => background(record),
        SPELLS_PAGE => {
            let place = place(host.key(), record, page);
            let field = search_field(root, place.clone(), "Find spells…".into(), cx);
            let field = field.child(spell_filters(root, &place, cx));
            let spells = stat_block::spells(root, record, &host, cx);
            let help = "Spell text leaves out higher levels and this character’s own bonuses.";
            kit::v_flex()
                .gap(S)
                .child(field)
                .child(kit::help(help))
                .child(spells)
                .into_any_element()
        }
        _ => details(root, record, page, run, (&host, &owner), cx),
    };
    kit::v_flex()
        .relative()
        .child(kit::markdown::select::entry(selection, None))
        .child(body)
        .child(kit::markdown::select::end())
        .into_any_element()
}

/// The sheet below a member's own line of numbers in a reader: what they can do, then every
/// check, save and fact.
pub(super) fn below(
    root: &SplatRoot,
    record: &EntitySnapshot,
    host: &Host,
    room: Pixels,
    cx: &Context<SplatRoot>,
) -> gpui::Div {
    let stats = stats::Stats {
        record,
        host,
        roller: None,
        live: None,
        conditions: Vec::new(),
        note: None,
        room,
        compact: false,
    };
    let (block, _) = stat_block::body(root, record, host, room, cx);
    kit::v_flex().gap(M).child(block).child(stats.panel())
}

fn section(title: &str, count: usize, first: bool) -> AnyElement {
    kit::group_heading(title, count, first).into_any_element()
}

fn fact(label: &str, values: impl IntoIterator<Item = impl std::fmt::Display>) -> AnyElement {
    kit::fact::fact_line(label, values).into_any_element()
}

fn prose(label: Option<&str>, words: &str) -> gpui::Div {
    let label = label.map(|label| kit::secondary_text(label.to_owned()).pt(S));
    let paragraphs = words.split("\n\n");
    let paragraphs =
        paragraphs.map(|words| kit::text(Type::ProseCompact, colors().text, words.to_owned()));
    let column = kit::v_flex().gap(XS).max_w(READER_MEASURE);
    column.children(label).children(paragraphs)
}

fn toggle(
    key: String,
    held: Held,
    cx: &Context<SplatRoot>,
) -> impl Fn(&bool, &mut Window, &mut gpui::App) + 'static {
    kit::on_edit(cx, move |root, open: &bool| {
        if !*open {
            return close(root, &key, &held);
        }
        let state = &mut root.pages.party;
        state.reveal.set(Some(key.clone()));
        state.open.insert(key.clone());
    })
}

fn background(record: &EntitySnapshot) -> AnyElement {
    let who = record.profile();
    let mut column = kit::v_flex().max_w(LIST_MEASURE);
    let background = who.background.as_ref();
    column = column.child(section("Background", 0, true));
    if let Some(background) = background {
        let custom = if background.custom { " (custom)" } else { "" };
        let name = format!("{}{custom}", background.name);
        let feature = who.background_feature.as_ref();
        let words = Some(&background.description).filter(|words| !words.is_empty());
        column = column
            .child(kit::text(Type::Strong, colors().text, name))
            .children(feature.map(|(_, feature)| fact("Feature", [&feature.name])))
            .children((!background.feats.is_empty()).then(|| fact("Feats", &background.feats)))
            .children(words.map(|words| prose(None, words)));
    } else {
        column = column.child(kit::help(NONE));
    }
    let details = profile::detail_rows(&who.details);
    if !details.is_empty() {
        let details = details.iter().map(|(label, value)| fact(label, [value]));
        column = column
            .child(section("Details", 0, false))
            .child(kit::wrapping_row().gap_x(L).children(details));
    }
    let characteristics = profile::characteristic_rows(&who.characteristics);
    let story = profile::story_rows(&who.story);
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
            .child(kit::text(Type::Strong, colors().text, companion.name.clone()).pt(S))
            .child(kit::secondary_text(profile::companion_line(companion)))
            .children((!words.is_empty()).then(|| prose(None, words)));
    }
    column.into_any_element()
}

/// The spell numbers. Several values of one kind name the class that each is for.
fn casting_facts(record: &EntitySnapshot) -> String {
    let facts = [
        ("Save DC", "saveDcs"),
        ("Spell attack", "spellAttacks"),
        ("Modifier", "modifiers"),
    ];
    let facts = facts.into_iter().filter_map(|(label, which)| {
        let values = array(&record.character.casting[which]);
        let words = values.iter().map(|value| {
            let number = value["value"].as_i64().filter(|_| which != "saveDcs");
            let number = number.map(crate::design::signed);
            let number = number.unwrap_or_else(|| value["value"].to_string());
            let sources = array(&value["sources"])
                .iter()
                .filter_map(|source| source.as_str());
            let sources: Vec<_> = sources.filter(|_| values.len() > 1).collect();
            match sources.as_slice() {
                [] => number,
                sources => format!("{number} ({})", sources.join(", ")),
            }
        });
        let words: Vec<_> = words.collect();
        (!words.is_empty()).then(|| format!("{label} {}", words.join(", ")))
    });
    facts.collect::<Vec<_>>().join(" · ")
}

fn uses_left(record: &EntitySnapshot, key: &str, pool: &Pool) -> String {
    let left = record.initial.resources.get(key).copied();
    format!("{} remaining", fraction(known(left), pool.max))
}

fn details(
    root: &SplatRoot,
    record: &EntitySnapshot,
    page: usize,
    run: Option<RunRow>,
    (host, owner): (&Host, &str),
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let search = run
        .is_none()
        .then(|| searched(root, &place("party", record, page)).0);
    let search = search.unwrap_or_default().trim().to_lowercase();
    let here = run.is_none();
    let actions = run.and_then(|run| run.actions);
    let mut column = kit::v_flex().max_w(LIST_MEASURE);
    let first = actions.is_none();
    if let Some((count, tiles)) = actions {
        column = column.child(section("Attacks", count, true)).child(tiles);
    }
    let entries = entries(root, record, page);
    let shown: Vec<_> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| {
            let words = format!("{} {}", entry.name, entry.meta).to_lowercase();
            search.is_empty() || words.contains(&search)
        })
        .collect();
    let title = match page {
        1 => "Action descriptions",
        3 => "Equipment & coins",
        _ => "Features & traits",
    };
    column = column.child(section(title, shown.len(), first));
    if page == 3 {
        if here {
            column = column.child(super::sync_editor::personal(cx));
        }
        let coins = profile::coins(&record.source.raw);
        let coins = coins.map_or_else(|| "None".into(), |coins| profile::coin_line(&coins));
        column = column.child(fact("Coins", [coins]));
    }
    if shown.is_empty() {
        column = column.child(kit::help(if search.is_empty() {
            NONE.to_owned()
        } else {
            crate::design::no_matches("entries")
        }));
    }
    let row = |(at, entry): (usize, &SheetEntry)| {
        entry_row(
            root,
            host,
            format!("{owner}-{at}-{:?}", entry.name),
            entry,
            cx,
        )
    };
    column
        .children(shown.into_iter().map(row))
        .into_any_element()
}

fn line_id(key: &str) -> ElementId {
    id(format!("{key}-found"))
}

fn entry_words(entry: &SheetEntry) -> String {
    let meta = Some(&entry.meta).filter(|meta| !meta.is_empty());
    let words = std::iter::once(&entry.name).chain(meta);
    words.cloned().collect::<Vec<_>>().join(" · ")
}

/// The marks of a row in a list that is closed: Find knows its words and opens the list.
fn folded_row(host: &Host, key: &str, entry: &SheetEntry) -> impl Iterator<Item = AnyElement> {
    let line = kit::find::fold_mark(host.find(), &line_id(key), false, || entry_words(entry));
    let text = host.fold(key, || entry.body.words().to_owned(), None);
    line.into_iter().chain(text)
}

fn entry_row(
    root: &SplatRoot,
    host: &Host,
    key: String,
    entry: &SheetEntry,
    cx: &Context<SplatRoot>,
) -> AnyElement {
    let held = host.held(&text_id(&key));
    let open = is_open(root, &key, &held);
    let (name, meta) = (&entry.name, &entry.meta);
    let words = entry_words(entry);
    let meta = Some(meta).filter(|meta| !meta.is_empty());
    let meta = meta.map(|meta| kit::fact::secondary_summary(meta.clone()).min_w_0());
    let line = host.found(line_id(&key), &words, kit::wrapping_row());
    let line = line
        .gap_x(S)
        .flex_1()
        .min_w_0()
        .min_h(Density::Read.row())
        .justify_between()
        .child(kit::body_text(name.clone()).min_w_0())
        .children(meta);
    let below = entry.body.words();
    let text = open.then(|| div().pl(ICON_SLOT).pb(S).child(prose(None, below)));
    let text = host.fold(&key, || below.to_owned(), text);
    let row = FoldHeading::new(id(format!("party-entry-{key}")), words, open)
        .child(line)
        .on_toggle(toggle(key, held, cx));
    kit::v_flex().child(row).children(text).into_any_element()
}

fn technical(
    root: &SplatRoot,
    record: &EntitySnapshot,
    selected: &str,
    cx: &Context<SplatRoot>,
) -> AnyElement {
    let key = format!("party-tech-{selected}");
    let open = root.pages.party.open.contains(&key);
    let section = kit::QuietSection::new(id(format!("party-quiet-{key}")), "Technical details")
        .open(open)
        .on_toggle(toggle(key, None, cx));
    if !open {
        return section.into_any_element();
    }
    let source = &record.source;
    let version = (source.content_hash.clone(), source.fetched_at);
    let make = || splat_party_page::technical(record).into();
    let checked = kept(&root.pages.party.technical, version, make);
    let copy = root.app.party.reader.campaign_path();
    let copy = copy.map(|root| record.campaign_path(root));
    let copy = copy.map(|path| format!("Campaign copy: {}", path.display()));
    let lines = checked.iter().cloned().chain(copy);
    section.children(lines.map(kit::help)).into_any_element()
}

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
