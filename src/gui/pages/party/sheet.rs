//! The Party sheet: checks and saves beside the selected tab. Run shows the same pages with its
//! own actions (`page_body`).
mod stat_block;
mod stats;
use super::{FightRow, values::Values};
use crate::design::memo::{self, Revision};
use crate::gui::SplatRoot;
use crate::gui::kit::{self, FoldHeading, Link, Segmented, TextField};
use crate::gui::theme::{
    CONTROL_HEIGHT, Density, HAIRLINE_WIDTH, ICON_SLOT, L, LIST_MEASURE, M, MIN_TARGET,
    READER_MEASURE, S, SCROLL_BAR_WIDTH, Type, XS, colors,
};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, SharedString, Styled,
    Window, div, prelude::*, px,
};
use splat::content::dice_text::{D20, RollLink};
use splat_character::character::{ABILITIES, EntitySnapshot, profile};
use splat_content::combat::Pool;
use splat_party::combat_sync::editor::{SheetValue, Step};
use splat_party::combat_sync::fraction;
use splat_party::party::{
    BACKGROUND_PAGE, SHEET_PAGES, SheetBody, SheetEntry, SpellFilter, array, casts_from_slots,
    definition_words, has_spells, hit_dice, overview_death_saves, plain_words, sheet_chips,
    sheet_entries, signed, skill_order, spell_dc, text, val,
};
use splat_party::party_bar::known;
use std::{collections::HashMap, sync::Arc};
use uuid::Uuid;

const ACTIONS_PAGE: usize = 1;
const SPELLS_PAGE: usize = 2;
const TRAITS_PAGE: usize = 4;
const EQUIPMENT_PAGE: usize = 3;
const NONE: &str = "None on this sheet.";

/// Who draws a sheet. Its folds, its search and its Find belong to that place.
#[derive(Clone)]
pub(crate) enum Host {
    Party,
    Run,
    /// A reader. `open` follows a sheet link in its host.
    Reader {
        key: SharedString,
        find: kit::FindHandle,
        open: kit::markdown::OnNote,
    },
}

impl Host {
    pub(super) fn key(&self) -> SharedString {
        match self {
            Self::Party => "party".into(),
            Self::Run => "run".into(),
            Self::Reader { key, .. } => key.clone(),
        }
    }

    fn find(&self) -> Option<&kit::FindHandle> {
        match self {
            Self::Reader { find, .. } => Some(find),
            _ => None,
        }
    }

    /// The text of a fold, which shows while it is `open`. Find reads what `text` draws also
    /// while it is closed.
    fn fold(&self, key: &str, open: bool, text: impl FnOnce() -> gpui::Div) -> Option<AnyElement> {
        match self.find().filter(|find| find.searches()) {
            Some(find) => Some(kit::find::fold(find, id(key.to_owned()), open, text())),
            None => open.then(|| text().into_any_element()),
        }
    }

    /// Find holds a fold open while the current match is in its text.
    fn held(&self, key: &str) -> Held {
        let find = self.find().filter(|find| find.holds(&id(key.to_owned())));
        find.cloned()
    }
}

type Held = Option<kit::FindHandle>;

fn close(root: &mut SplatRoot, key: &str, held: &Held) {
    root.pages.party.open.remove(key);
    if let Some(find) = held {
        find.let_go();
    }
}

fn id(words: String) -> ElementId {
    ElementId::Name(words.into())
}

/// The entries of each page of a sheet, for one read of it. Two sheets can be on screen.
type Page = memo::Kept<(Revision, String), Arc<[SheetEntry]>>;
pub(super) type Entries = std::cell::RefCell<HashMap<(Uuid, usize), Page>>;

pub(crate) fn entries(root: &SplatRoot, record: &EntitySnapshot, page: usize) -> Arc<[SheetEntry]> {
    let revision = root.app.party.reader.revision.revision();
    let version = (revision, record.source.content_hash.clone());
    let mut entries = root.pages.party.entries.borrow_mut();
    let slot = entries.entry((record.definition.splat_id, page));
    let make = |_: &_| sheet_entries(record, page).into();
    memo::kept(slot.or_default(), version, make).clone()
}

/// The host of a sheet, and whose sheet it is. A sheet has one search for all its tabs and widths.
type Place = (SharedString, Uuid);

/// The words in `Filter this page` of each sheet, and the filter that its menu chose.
pub(crate) type Searches = HashMap<Place, (String, Option<SpellFilter>)>;

fn place(host: &Host, record: &EntitySnapshot) -> Place {
    (host.key(), record.definition.splat_id)
}

fn searched<'a>(root: &'a SplatRoot, place: &Place) -> (&'a str, Option<SpellFilter>) {
    let search = root.pages.party.searches.get(place);
    search.map_or(("", None), |(words, chosen)| (words, *chosen))
}

fn search_id(place: &Place) -> gpui::ElementId {
    id(format!("{}-search-{}", place.0, place.1))
}

/// The search or the filter of a sheet left nothing.
fn none_found(root: &SplatRoot, record: &EntitySnapshot, host: &Host, things: &str) -> AnyElement {
    let place = place(host, record);
    match searched(root, &place).0 {
        words if words.trim().is_empty() => {
            kit::secondary_text(format!("No {things} have this filter.")).into_any_element()
        }
        words => kit::NoMatches::new(search_id(&place), things, words).into_any_element(),
    }
}

/// The filters that the sheet offers.
fn offered(record: &EntitySnapshot) -> &'static [SpellFilter] {
    match has_spells(record) {
        true => &SpellFilter::ALL,
        false => &[],
    }
}

/// Drops a chosen filter that its sheet does not offer now.
pub(super) fn poll(root: &mut SplatRoot) {
    for ((_, sheet), (_, chosen)) in &mut root.pages.party.searches {
        if chosen.is_some() {
            let party = &root.app.party;
            let sheet = party.member_of(*sheet).and_then(|(_, id)| party.sheet(&id));
            let offered = sheet.map_or(&[][..], |record| offered(record));
            *chosen = chosen.filter(|filter| offered.contains(filter));
        }
    }
}

/// The words to find, and the filter. A filter's exact words also choose it, alone or before other
/// words: `Ritual: fire`.
fn asked<'a>(
    root: &'a SplatRoot,
    record: &EntitySnapshot,
    place: &Place,
) -> (&'a str, Option<SpellFilter>) {
    let (search, chosen) = searched(root, place);
    let (first, rest) = search.split_once(':').unwrap_or((search, ""));
    let named = |filter: &SpellFilter| filter.words().eq_ignore_ascii_case(first.trim());
    match offered(record).iter().copied().find(named) {
        Some(filter) => (rest.trim(), Some(filter)),
        None => (search.trim(), chosen),
    }
}

fn spell_filters(
    root: &SplatRoot,
    record: &EntitySnapshot,
    place: &Place,
    cx: &Context<SplatRoot>,
) -> Option<kit::MenuButton> {
    let (rest, selected) = asked(root, record, place);
    let label = selected.map_or("Filters", SpellFilter::words);
    let trigger = Link::new("sheet-spell-filter", label);
    let menu = trigger.small().name("Filter spells");
    let menu = kit::MenuButton::link("sheet-spell-filters", menu);
    let offered = offered(record);
    let choices = std::iter::once(None).chain(offered.iter().copied().map(Some));
    let menu = choices.fold(menu, |menu, choice| {
        let words = choice.map_or("All spells", SpellFilter::words);
        let (place, search) = (place.clone(), (rest.to_owned(), choice));
        let item = kit::MenuItem::new(words).checked(selected == choice);
        menu.item(item.on_click(kit::clicked(cx, move |root| {
            let searches = &mut root.pages.party.searches;
            searches.insert(place.clone(), search.clone());
        })))
    });
    (!offered.is_empty()).then_some(menu)
}

/// `shown` is the page that has the field. It becomes the chosen page when the DM types, so the
/// field stays when the width changes.
fn search_field(
    root: &SplatRoot,
    place: Place,
    shown: Option<usize>,
    hint: String,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let (words, chosen) = searched(root, &place);
    let field = TextField::search_for(
        search_id(&place),
        words.to_owned(),
        "Filter this page",
        hint,
        cx,
        move |root, words| {
            let state = &mut root.pages.party;
            let search = (words.to_owned(), chosen);
            state.searches.insert(place.clone(), search);
            state.page = shown.unwrap_or(state.page);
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
    let root: &SplatRoot = root;
    let state = &root.pages.party;
    let record = root.app.party.sheet(&selected);
    let separate = !super::narrow(whole) && (record.is_some() || inventory.is_some());
    let beside = super::stats_width(whole);
    let room = match separate {
        true => whole - beside - M - HAIRLINE_WIDTH,
        false => whole,
    };
    let columns = stat_block::columns(room - SCROLL_BAR_WIDTH - S);
    // A page that stands beside the stat block needs no tab. It keeps its tab in a smaller window.
    let page = Some(state.page).filter(|page| !stat_block::beside(*page, columns));
    let page = page.unwrap_or(0);
    let values = Values::new(root, cx);
    let mut side = inventory;
    let mut column = kit::v_flex().flex_1().min_w_0().h_full();
    let mut body = kit::v_flex().pt(XS).pr(S).pb(S);
    if let Some(record) = record {
        let now = root.app.party.sheet_hp(&state.fight, record);
        let member = record.definition.splat_id;
        let fight = state.fight.get(&member);
        let panel = |room| {
            let stats = stats::Stats {
                record,
                host: &Host::Party,
                fight,
                roller: None,
                death_saves: root.app.party.death_saves(&state.fight, record),
                conditions: super::conditions(root, member, Some(record)),
                rest_note: root.app.party.rest_note(&state.fight, record),
                values: values.as_ref(),
                other_pools: root.app.party.other_pools(&selected),
                hp: separate.then_some((now.hp, now.max, now.temp)),
                room,
                compact: window.viewport_size().height <= px(700.),
            };
            stats.panel()
        };
        let summary = identity(root, record, &selected, separate, cx);
        if !separate {
            let name = record.definition.splat_name.clone();
            column = column
                .child(kit::text::one_line(Type::Name, c.text, name))
                .child(comparisons(
                    (now.hp, now.max, now.temp),
                    numbers(record, fight),
                    values.as_ref(),
                ))
                .children(super::hp_source(root, member).map(super::source_line))
                .child(summary);
            if page == 0 && asked(root, record, &place(&Host::Party, record)) == ("", None) {
                body = body.child(panel(room - SCROLL_BAR_WIDTH - S));
            }
        } else if side.is_some() {
            body = body.child(summary);
        } else {
            let panel = panel(beside - SCROLL_BAR_WIDTH - XS);
            let pane = kit::Pane::new(id(format!("party-stats-{selected}")))
                .header(summary)
                .child(div().pr(XS).child(panel));
            side = Some(pane.into_any_element());
        }
    } else {
        let name = root.app.party.reader.member_name(&selected).to_owned();
        let title = kit::text::one_line(Type::Name, c.text, name.clone()).id("party-unread");
        column = column.child(kit::named_target(title, gpui::Role::Heading, name));
    }
    let pages = PARTY_PAGES.into_iter();
    let pages: Vec<_> = pages
        .filter(|(at, _)| !stat_block::beside(*at, columns))
        .collect();
    let chosen = pages.iter().position(|(at, _)| *at == page);
    let words: Vec<_> = pages.iter().map(|(_, words)| *words).collect();
    // Everything stands on one page in a large window.
    let alone = words.len() == 1;
    let tabs = Segmented::new("party-sheet-pages", words, chosen.unwrap_or(0));
    let tabs = tabs.on_select(kit::on_edit(cx, move |root, index: &usize| {
        root.pages.party.page = pages[*index].0;
    }));
    let state = super::values::state(root, cx).filter(|_| connected);
    let left = state.as_ref().map_or(room, |_| room - STATE_ROOM);
    let tight = tabs.width(window) > left;
    let tabs = if tight { tabs.small() } else { tabs };
    let tabs = kit::h_flex()
        .when(!alone, kit::pane_step::reader)
        .flex_none()
        .min_h(CONTROL_HEIGHT)
        .justify_between()
        .gap(S)
        .child(kit::h_flex().children((!alone).then_some(tabs)))
        .children(state);
    column = column.child(tabs).child(kit::rule());
    let owner = root.app.party.selected_owner().filter(|_| connected);
    let sync = root.app.party.combat();
    if let Some(record) = record {
        let hint = match page {
            0 => format!("Find {}…", stat_block::searches(columns)),
            _ => format!("Find {}…", SHEET_PAGES[page].1.to_lowercase()),
        };
        if page != BACKGROUND_PAGE {
            let place = place(&Host::Party, record);
            let filters = spell_filters(root, record, &place, cx).filter(|_| page == 0);
            column =
                column.child(search_field(root, place, Some(page), hint, cx).children(filters));
        }
        if page == 0 {
            body = body.child(stat_block::body(root, record, &Host::Party, columns, cx));
        } else {
            body = body.child(page_body(root, record, page, None, cx));
        }
    } else {
        // The header of a narrow page can have this step in `⋯`. It stays during a read, when it
        // says why it waits.
        let step = super::read_sheets(root, connected, super::linked(root), cx);
        body = body.child(
            kit::h_flex()
                .gap(S)
                .child(kit::secondary_text("Not read yet."))
                .child(kit::button::inline_line([step])),
        );
    }
    let results = owner.map_or_else(Vec::new, |owner| {
        let host = super::sync_editor::Host::Party(owner);
        super::sync_editor::result(host, sync, cx)
    });
    let form = owner.zip(sync.filter(|sync| sync.enabled));
    let form = form.and_then(|(owner, sync)| {
        let host = super::sync_editor::Host::Party(owner);
        let name = root.app.party.reader.member_name(&selected);
        super::sync_editor::form(host, sync, name, window, cx)
    });
    let pane = kit::Pane::new(id(format!("party-sheet-{selected}-{page}")))
        .scroll(&root.pages.party.sheet_scroll(&selected, page))
        .child(body)
        .messages(results);
    // A sheet on one page has no tabs, so Enter in the list goes to its text.
    let pane = kit::pane_step::reader(div().flex_1().min_h_0()).child(pane);
    let column = column.child(kit::target(pane, "party-sheet-body"));
    kit::tabs::scope(kit::flex_row(), "party-sheet-pages")
        .size_full()
        .when_some(side, |row, side| {
            row.child(div().w(beside).h_full().flex_none().child(side))
                .child(div().h_full().w(HAIRLINE_WIDTH).mr(M).bg(c.hairline))
        })
        .child(column)
        .children(form)
        .into_any_element()
}

/// AC, passive Perception, passive Insight and the spell save DC.
type Numbers = [Option<i64>; 4];

fn numbers(record: &EntitySnapshot, fight: Option<&FightRow>) -> Numbers {
    let stat = |key| record.stat(key);
    let ac = fight.map_or_else(|| stat("armor_class"), |row| row.armor_class);
    let dc = spell_dc(record);
    [ac, stat("passive_perception"), stat("passive_insight"), dc]
}

/// Current HP, maximum HP and temporary HP.
type Hp = (Option<i64>, Option<i64>, i64);

pub(super) fn numbers_of((hp, max, temp): Hp) -> gpui::Div {
    div().child(kit::hp::readout(hp, max).temp(temp, true))
}

fn life(hp: Hp, values: Option<&Values<'_>>) -> AnyElement {
    let shown = numbers_of(hp);
    match values {
        Some(values) => values.on(SheetValue::Life, "Change HP", shown),
        None => shown.into_any_element(),
    }
}

pub(super) fn comparisons(hp: Hp, numbers: Numbers, values: Option<&Values<'_>>) -> gpui::Div {
    let ac = known(numbers[0]);
    let row = kit::wrapping_row()
        .gap_x(S)
        .child(life(hp, values))
        .child(kit::secondary_text(format!("AC {ac}")))
        .child(passives(numbers));
    kit::target(row, "Sheet comparisons")
}

/// The numbers that the head of a fight's card does not show.
fn passives(numbers: Numbers) -> gpui::Div {
    let [_, pp, insight, dc] = numbers.map(known);
    kit::secondary_text(format!("PP {pp} · Ins {insight} · DC {dc}"))
}

fn identity(
    root: &SplatRoot,
    record: &EntitySnapshot,
    selected: &str,
    named: bool,
    cx: &Context<SplatRoot>,
) -> gpui::Div {
    let c = colors();
    let url = format!("https://www.dndbeyond.com/characters/{selected}");
    let line = splat_party_page::class_line(record);
    let summary = kit::text::one_line(Type::Small, c.muted, line);
    let name = named.then(|| {
        let name = record.definition.splat_name.clone();
        let line = kit::text::one_line(Type::Strong, c.text, name);
        kit::target(line.min_w_0(), "Selected sheet name")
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
        .child(super::notes(
            root,
            record.definition.splat_id,
            &record.definition.splat_name,
            cx,
        ))
        .child(site)
}

/// The run's row that shows a sheet's page: its numbers roll there.
pub(crate) struct RunRow<'a> {
    pub index: usize,
    pub live: &'a FightRow,
    pub shows_death_saves: bool,
    pub actions: Option<(usize, AnyElement)>,
}

pub(crate) fn page_body(
    root: &SplatRoot,
    record: &EntitySnapshot,
    page: usize,
    run: Option<RunRow>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    if let (0, Some(row)) = (page, &run) {
        let live = row.live;
        let room = root.pages.party.run_room.clone();
        let stats = stats::Stats {
            record,
            host: &Host::Run,
            fight: Some(live),
            roller: Some(row.index),
            death_saves: (!row.shows_death_saves)
                .then(|| overview_death_saves(live.hp, live.death_saves))
                .flatten(),
            conditions: super::condition_lines(
                Some(&live.conditions),
                "Sheet",
                splat_party::party::sheet_conditions(record),
            ),
            rest_note: None,
            values: None,
            other_pools: Vec::new(),
            hp: None,
            room: room.get(),
            compact: false,
        };
        let measure = kit::on_prepaint(move |bounds, window, _| {
            if room.replace(bounds.size.width) != bounds.size.width {
                window.refresh();
            }
        });
        let page = kit::v_flex().relative().gap(S).child(measure);
        let page = page
            .child(passives(numbers(record, Some(live))))
            .child(stats.panel());
        return page.into_any_element();
    }
    let host = run.as_ref().map_or(Host::Party, |_| Host::Run);
    let owner = format!("{}-{}-{page}", host.key(), record.definition.splat_id);
    let selection = id(format!("{owner}-{:?}", run.as_ref().map(|run| run.index)));
    let body = match page {
        BACKGROUND_PAGE => background(record),
        SPELLS_PAGE => {
            let place = place(&host, record);
            let filters = spell_filters(root, record, &place, cx);
            let field = search_field(root, place, None, "Find spells…".into(), cx);
            let field = field.children(filters);
            let spells = stat_block::spells(root, record, &host, cx);
            let help = "Spell text leaves out higher levels and this character’s own bonuses.";
            kit::v_flex()
                .gap(S)
                .child(field)
                .child(kit::help(help))
                .child(spells)
                .into_any_element()
        }
        EQUIPMENT_PAGE => {
            // The run's equipment has no search field.
            let search = searched(root, &place(&Host::Party, record)).0;
            let search = if run.is_none() { search } else { "" };
            let values = run.is_none().then(|| Values::new(root, cx)).flatten();
            equipment(root, record, (&host, values.as_ref()), search, cx).into_any_element()
        }
        _ => printed(root, record, page, run, (&host, &owner), cx),
    };
    kit::v_flex()
        .relative()
        .child(kit::markdown::select::entry(selection, None))
        .child(body)
        .child(kit::markdown::select::end())
        .into_any_element()
}

/// The sheet below a member's own line of numbers in a reader, in the order of a narrow Party page.
pub(super) fn below(
    root: &SplatRoot,
    record: &EntitySnapshot,
    host: &Host,
    room: Pixels,
    cx: &Context<SplatRoot>,
) -> gpui::Div {
    let party = &root.app.party;
    let stats = stats::Stats {
        record,
        host,
        fight: root.pages.party.fight.get(&record.definition.splat_id),
        roller: None,
        death_saves: party.death_saves(&root.pages.party.fight, record),
        conditions: Vec::new(),
        rest_note: party.rest_note(&root.pages.party.fight, record),
        values: None,
        other_pools: Vec::new(),
        hp: None,
        room,
        compact: false,
    };
    let block = stat_block::body(root, record, host, 1, cx);
    kit::v_flex().gap(M).child(stats.panel()).child(block)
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

/// The actions or the features, each with its words.
fn printed(
    root: &SplatRoot,
    record: &EntitySnapshot,
    page: usize,
    run: Option<RunRow>,
    (host, owner): (&Host, &str),
    cx: &Context<SplatRoot>,
) -> AnyElement {
    let actions = run.and_then(|run| run.actions);
    let mut column = kit::v_flex().max_w(LIST_MEASURE).gap(XS);
    let first = actions.is_none();
    if let Some((count, tiles)) = actions {
        column = column.child(section("Attacks", count, true)).child(tiles);
    }
    let title = match page {
        ACTIONS_PAGE => "Actions",
        _ => "Traits",
    };
    let entries = entries(root, record, page);
    let rows = entries.iter().enumerate().map(|(at, entry)| {
        let key = format!("{owner}-{at}-{:?}", entry.name);
        entry_words(root, host, key, entry, false, cx)
    });
    column
        .child(section(title, entries.len(), first))
        .children(entries.is_empty().then(|| kit::help(NONE)))
        .children(rows)
        .into_any_element()
}

/// Longer words show their start until the DM asks for the rest. A reader has Find, so it shows
/// all of them.
const LONG: usize = 420;

fn entry_words(
    root: &SplatRoot,
    host: &Host,
    key: String,
    entry: &SheetEntry,
    whole: bool,
    cx: &Context<SplatRoot>,
) -> gpui::Div {
    let words = entry.body.words();
    let cut = words
        .char_indices()
        .nth(LONG)
        .filter(|_| !whole && host.find().is_none());
    let open = root.pages.party.open.contains(&key);
    let shown = match cut {
        Some((end, _)) if !open => {
            let end = words[..end].rfind(char::is_whitespace).unwrap_or(end);
            format!("{}…", words[..end].trim_end())
        }
        _ => words.to_owned(),
    };
    let more = cut.map(|_| {
        let words = if open { "Less" } else { "More" };
        let show = toggle(key.clone(), None, cx);
        let link = Link::new(id(key.clone()), words).small();
        link.name(format!("{words} about {}", entry.name))
            .on_click(move |_, window, cx| show(&!open, window, cx))
    });
    let (first, rest) = shown.split_once("\n\n").unwrap_or((&shown, ""));
    let first = kit::text::run_in(&entry.name, &entry.meta, first);
    let rest = rest.split("\n\n").filter(|words| !words.is_empty());
    let rest = rest.map(|words| prose(None, words));
    kit::v_flex()
        .max_w(READER_MEASURE)
        .child(first)
        .child(kit::v_flex().gap(XS).children(rest))
        .children(more.map(|more| kit::h_flex().child(more)))
}

fn holds(entry: &SheetEntry, search: &str) -> bool {
    let mut words = [&entry.name, &entry.meta, entry.body.words()].into_iter();
    search.is_empty() || words.any(|words| plain_words(words).contains(search))
}

fn equipment(
    root: &SplatRoot,
    record: &EntitySnapshot,
    (host, values): (&Host, Option<&Values<'_>>),
    search: &str,
    cx: &Context<SplatRoot>,
) -> gpui::Div {
    let search = plain_words(search);
    let entries = entries(root, record, EQUIPMENT_PAGE);
    let shown = entries.iter().enumerate();
    let shown = shown.filter(|(_, entry)| holds(entry, &search));
    let shown: Vec<_> = shown.collect();
    let coins = profile::coins(&record.source.raw);
    let coins = coins.map_or_else(|| "None".into(), |coins| profile::coin_line(&coins));
    let coins = match values {
        Some(values) => {
            let coins = values.on(SheetValue::Coins, "Change coins", kit::body_text(coins));
            let label = kit::text(Type::Body, colors().muted, "Coins:");
            let row = kit::h_flex().gap(XS).child(label).child(coins);
            row.into_any_element()
        }
        None => fact("Coins", [coins]),
    };
    let none = shown.is_empty().then(|| match search.is_empty() {
        true => kit::help(NONE).into_any_element(),
        false => none_found(root, record, host, "entries"),
    });
    let rows = shown.iter().map(|(at, entry)| {
        let owner = record.definition.splat_id;
        let key = format!(
            "{}-{owner}-{EQUIPMENT_PAGE}-{at}-{:?}",
            host.key(),
            entry.name
        );
        entry_row(root, key, entry, values, cx)
    });
    kit::v_flex()
        .max_w(LIST_MEASURE)
        .child(coins)
        .children(none)
        .children(rows)
}

fn entry_row(
    root: &SplatRoot,
    key: String,
    entry: &SheetEntry,
    values: Option<&Values<'_>>,
    cx: &Context<SplatRoot>,
) -> AnyElement {
    let open = root.pages.party.open.contains(&key);
    let (name, meta) = (&entry.name, &entry.meta);
    // The quantity stands beside the row's own press, because it has a press too.
    let (count, meta) = match (values, entry.item, meta.split_once(" · ")) {
        (Some(values), Some(item), Some((count, rest))) => {
            let shown = kit::fact::secondary_summary(count.to_owned());
            let count = values.on(SheetValue::Item(item), format!("Change {name}"), shown);
            (Some(count), rest)
        }
        _ => (None, meta.as_str()),
    };
    let meta = Some(meta).filter(|meta| !meta.is_empty());
    let words = meta.map_or_else(|| name.clone(), |meta| format!("{name} · {meta}"));
    let meta = meta.map(|meta| kit::fact::secondary_summary(meta.to_owned()).min_w_0());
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
        .on_toggle(toggle(key, None, cx));
    let text = open.then(|| prose(None, entry.body.words()));
    let text = text.map(|text| div().pl(ICON_SLOT).pb(S).child(text));
    // Keep the full heading and quantity together. The open description can use more room.
    let row = kit::h_flex()
        .max_w(stat_block::COLUMN)
        .gap(S)
        .child(div().flex_1().min_w_0().child(row))
        .children(count);
    kit::v_flex().child(row).children(text).into_any_element()
}

const PARTY_PAGES: [(usize, &str); 3] = [
    SHEET_PAGES[0],
    SHEET_PAGES[EQUIPMENT_PAGE],
    SHEET_PAGES[BACKGROUND_PAGE],
];
/// The words of the longest state of a sheet's sync.
const STATE_ROOM: Pixels = px(190.);
