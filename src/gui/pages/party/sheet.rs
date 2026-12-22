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
use splat_character::character::{ABILITIES, EntitySnapshot, check, profile};
use splat_content::combat::Pool;
use splat_party::combat_sync::{SyncState, fraction};
use splat_party::party::{
    BACKGROUND_PAGE, LiveValues, SHEET_PAGES, SheetBody, SheetEntry, SpellFilter, array,
    calendar_time, overview_death_saves, record_age, sheet_chips, sheet_entries, signed,
    skill_order, text, val,
};
use splat_party::party_bar::known;
use splat_party_page::Technical;
use std::sync::Arc;

fn id(words: String) -> ElementId {
    ElementId::Name(words.into())
}

/// The parsed spells of one sheet, by its content and the reader's revision.
pub(super) struct Spellbook {
    of: (uuid::Uuid, String, crate::design::memo::Revision),
    entries: Arc<[SheetEntry]>,
}

pub(crate) fn entries(root: &SplatRoot, record: &EntitySnapshot, page: usize) -> Arc<[SheetEntry]> {
    if page != 2 {
        return sheet_entries(record, page).into();
    }
    let revision = root.app.party.reader.revision.revision();
    let of = (
        record.definition.splat_id,
        record.source.content_hash.clone(),
        revision,
    );
    let mut kept = root.pages.party.spells.borrow_mut();
    if kept.as_ref().is_none_or(|kept| kept.of != of) {
        let entries = sheet_entries(record, page).into();
        *kept = Some(Spellbook { of, entries });
    }
    kept.as_ref().unwrap().entries.clone()
}

/// A filter's exact words in the field choose it. A choice of the menu narrows another search.
#[derive(Default)]
pub(crate) struct Search {
    text: String,
    picked: Option<SpellFilter>,
}

impl Search {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn is_empty(&self) -> bool {
        self.text.is_empty() && self.picked.is_none()
    }

    fn typed(&self) -> Option<SpellFilter> {
        let typed = SpellFilter::parse(&self.text.to_lowercase());
        typed.filter(|_| self.picked.is_none())
    }

    fn choose(&mut self, filter: Option<SpellFilter>) {
        if self.typed().is_some() {
            self.text.clear();
        }
        self.picked = filter;
    }

    fn filter(&self) -> Option<SpellFilter> {
        self.picked.or_else(|| self.typed())
    }

    fn query(&self) -> (String, Option<SpellFilter>) {
        match self.typed() {
            Some(filter) => (String::new(), Some(filter)),
            None => (self.text.trim().to_lowercase(), self.picked),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum SpellHost {
    Party,
    Run,
}

impl SpellHost {
    fn search(self, state: &super::State) -> &Search {
        match self {
            Self::Party => &state.search,
            Self::Run => &state.run_search,
        }
    }

    fn edit(self, state: &mut super::State) -> &mut Search {
        match self {
            Self::Party => &mut state.search,
            Self::Run => &mut state.run_search,
        }
    }

    fn filters(self, root: &SplatRoot, cx: &Context<SplatRoot>) -> kit::MenuButton {
        let selected = self.search(&root.pages.party).filter();
        let mut choices = SpellFilter::CHOICES.into_iter();
        let label = choices.find(|(_, choice)| choice.is_some() && *choice == selected);
        let trigger = Link::new(
            "sheet-spell-filter",
            label.map_or("Filters", |(label, _)| label),
        )
        .small()
        .name("Filter spells");
        let items = SpellFilter::CHOICES.into_iter().map(|(words, choice)| {
            let choose = move |root: &mut SplatRoot| {
                let state = &mut root.pages.party;
                self.edit(state).choose(choice);
                if self == Self::Party {
                    state.filter = Filter::Open;
                }
            };
            let item = kit::MenuItem::new(words)
                .checked(selected == choice)
                .on_click(kit::clicked(cx, choose));
            if choice == Some(SpellFilter::Prepared) {
                item.detail("Includes always prepared spells. Cantrips need no preparation.")
            } else {
                item
            }
        });
        let menu = kit::MenuButton::link("sheet-spell-filters", trigger);
        items.fold(menu, kit::MenuButton::item)
    }

    pub(crate) fn field(
        self,
        root: &SplatRoot,
        record: &EntitySnapshot,
        focus: bool,
        cx: &mut Context<SplatRoot>,
    ) -> gpui::Div {
        let search = self.search(&root.pages.party);
        let (host, hint) = match self {
            Self::Party => ("party", "Find actions, spells or traits…"),
            Self::Run => ("run", "Find spells…"),
        };
        let field = TextField::search_for(
            id(format!(
                "{host}-spell-search-{}",
                record.definition.splat_id
            )),
            search.text.clone(),
            "Filter this page",
            hint,
            cx,
            move |root, words| words.clone_into(&mut self.edit(&mut root.pages.party).text),
        )
        .clearable("sheet-clear-text", "Clear sheet search")
        .focus(focus);
        let clear = search.picked.map(|_| {
            let clear = move |root: &mut SplatRoot| self.edit(&mut root.pages.party).choose(None);
            kit::IconButton::new("sheet-clear-choice", icons::CLOSE, "Clear spell filter")
                .on_click(kit::clicked(cx, clear))
        });
        kit::h_flex()
            .gap(S)
            .max_w(READER_MEASURE)
            .pt(XS)
            .child(div().flex_1().min_w_0().child(field))
            .child(self.filters(root, cx))
            .children(clear)
    }
}

/// The search icon gives its field the keyboard once.
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Filter {
    #[default]
    Closed,
    Focus,
    Open,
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
    let tech = format!("party-tech-{selected}");
    if page == 0
        && root.pages.party.open.contains(&tech)
        && let Some(record) = root.app.party.sheet(&selected)
        && !Checked::is_of(root.pages.party.checked.as_ref(), record)
    {
        root.pages.party.checked = Some(Checked::of(record));
    }
    let focus = root.pages.party.filter == Filter::Focus;
    if focus {
        root.pages.party.filter = Filter::Open;
    }
    let root: &SplatRoot = root;
    let state = &root.pages.party;
    let record = root.app.party.sheet(&selected);
    let separate = !widths.narrow() && (record.is_some() || inventory.is_some());
    let beside = widths.stats() + M + HAIRLINE_WIDTH;
    let room = widths.room - if separate { beside } else { Pixels::ZERO };
    let inner = room - SCROLL_BAR_WIDTH - S;
    let no_search = state.search.is_empty();
    let searching = state.filter != Filter::Closed || !no_search;
    let mut side = inventory;
    let mut column = kit::v_flex().flex_1().min_w_0().h_full();
    let mut body = kit::v_flex().pt(XS).pr(S).pb(S);
    let mut stat_search = None;
    let mut spell_reader = None;
    if let Some(record) = record {
        let now = root.app.party.sheet_hp(&state.fight, record);
        let note = now.source;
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
            kit::IconButton::new("party-stat-search", icons::SEARCH, "Filter stat block")
                .toggled(searching)
                .on_click(kit::clicked(cx, move |root| {
                    let state = &mut root.pages.party;
                    state.search.clear();
                    state.filter = if searching {
                        Filter::Closed
                    } else {
                        Filter::Focus
                    };
                }))
        });
    }
    let search_width = stat_search
        .as_ref()
        .map_or(Pixels::ZERO, |_| kit::IconButton::SIZE);
    let tabs = kit::h_flex()
        .justify_between()
        .flex_none()
        .child(page_tabs(page, room - search_width, window, cx))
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
            if searching {
                column = column.child(SpellHost::Party.field(root, record, focus, cx));
            }
            let (block, reader) = stat_block::body(root, record, inner, cx);
            body = body.child(block);
            spell_reader = reader;
            if no_search {
                body = body
                    .child(kit::gap(M))
                    .child(technical(root, record, tech, cx));
            }
        } else {
            let entries = entries(root, record, page);
            let mut search = String::new();
            if entries.len() > 8 {
                search = state.search.text.to_lowercase();
                let field = TextField::search_for(
                    id(format!("party-filter-{selected}-{page}")),
                    state.search.text.clone(),
                    "Filter this page",
                    format!("Find {}…", SHEET_PAGES[page].1.to_lowercase()),
                    cx,
                    |root, words| words.clone_into(&mut root.pages.party.search.text),
                );
                let field = field.clearable("party-sheet-clear", "Clear sheet filter");
                column = column.child(div().pt(XS).max_w(READER_MEASURE).child(field));
            }
            let reader = Reader {
                key: "party",
                actions: None,
                entries,
                search,
                roller: None,
            };
            body = body.child(page_body(root, record, page, None, reader, cx));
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

/// Who reads a sheet's page: the Party page, or the run's Sheet tab.
pub(crate) struct Reader {
    /// Keeps one host's open entries apart from another's.
    pub key: &'static str,
    pub entries: Arc<[SheetEntry]>,
    /// The lowercase text of `Filter this page`.
    pub search: String,
    /// The run's row whose numbers roll, or `None`: a press is then a preview.
    pub roller: Option<usize>,
    /// The count and tiles on Run’s Actions page.
    pub actions: Option<(usize, AnyElement)>,
}

/// One page of a sheet.
pub(crate) fn page_body(
    root: &SplatRoot,
    record: &EntitySnapshot,
    page: usize,
    live: Option<&LiveValues>,
    reader: Reader,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let owner = format!("{}-{}-{page}", reader.key, record.definition.splat_id);
    if page == 0 {
        let room = root.pages.party.run_room.clone();
        let (hp, max, temp) = live.map_or_else(
            || {
                let start = &record.initial;
                (Some(start.hp), record.stat("max_hp"), start.temporary_hp)
            },
            |live| (live.hp, live.max_hp, live.temporary_hp),
        );
        let stats = stats::Stats {
            record,
            key: reader.key,
            roller: reader.roller,
            live,
            conditions: super::condition_lines(live.map(|v| v.conditions.as_slice()), Some(record)),
            note: None,
            room: room.get(),
            compact: false,
        };
        let measure = kit::on_prepaint(move |bounds, window, _| {
            if room.replace(bounds.size.width) != bounds.size.width {
                window.refresh();
            }
        });
        return kit::v_flex()
            .relative()
            .gap(S)
            .child(measure)
            .child(comparisons(record, hp, max, temp))
            .child(stats.panel(root, cx))
            .into_any_element();
    }
    let selection = id(format!("{owner}-{:?}", reader.roller));
    let body = if page == BACKGROUND_PAGE {
        background(root, record, &owner, cx)
    } else {
        details(root, record, page, reader, &owner, cx)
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
    reader: Reader,
    owner: &str,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let (search, filter) = if page == 2 {
        root.pages.party.run_search.query()
    } else {
        (reader.search, None)
    };
    let mut column = kit::v_flex().max_w(LIST_MEASURE);
    let first = reader.actions.is_none();
    let attacks = reader.actions.as_ref().map_or(0, |(count, _)| *count);
    let headed = |title: &str, none: &str, count: usize, first| {
        let title = if count == 0 && !search.is_empty() {
            none
        } else {
            title
        };
        section(title, count, first)
    };
    if let Some((count, actions)) = reader.actions {
        column = column
            .child(headed("Attacks", "Attacks 0", count, true))
            .child(actions);
    } else if page == 2 {
        let pools = record.definition.splat_resources.iter();
        let slots = pools.filter(|(_, pool)| stat_block::is_slot(pool));
        column = column
            .child(section("Spellcasting", 0, true))
            .child(casting_facts(record))
            .children(slots.map(|(key, pool)| fact(&pool.name, [uses_left(record, key, pool)])));
    }
    let mut copies = std::collections::HashMap::new();
    let mut shown = Vec::new();
    for entry in &*reader.entries {
        // Number equal names before the filter hides any of them.
        let copy = copies.entry((&entry.name, entry.level)).or_insert(0usize);
        *copy += 1;
        let matched = entry.matching_fact(&search);
        let words = || format!("{} {}", entry.name, entry.meta).to_lowercase();
        if filter.is_none_or(|filter| filter.matches(entry))
            && (search.is_empty() || matched.is_some() || words().contains(&search))
        {
            shown.push((entry, *copy, matched));
        }
    }
    let title = match page {
        1 => "Action descriptions",
        3 => "Equipment & coins",
        _ => "Features & traits",
    };
    if page != 2 {
        let none = if page == 1 {
            "Action descriptions 0"
        } else {
            title
        };
        column = column.child(headed(title, none, shown.len(), first));
    }
    if page == 3 {
        if reader.roller.is_none() {
            column = column.child(super::sync_editor::personal(root, cx));
        }
        let coins = profile::coins(&record.source.raw);
        let coins = coins.map_or_else(|| "None".into(), |coins| profile::coin_line(&coins));
        column = column.child(fact("Coins", [coins]));
    }
    if shown.is_empty() && (search.is_empty() || attacks == 0) {
        let words = match (page, search.is_empty() && filter.is_none()) {
            (1, true) => "No action descriptions for this character.".to_owned(),
            (1, false) => crate::design::no_matches("attacks or action descriptions"),
            (_, true) => "This character has none.".to_owned(),
            (_, false) => crate::design::no_matches("entries"),
        };
        column = column.child(kit::text(Type::Body, colors().muted, words));
    }
    let levels: Vec<_> = shown.iter().map(|(entry, ..)| entry.level).collect();
    for (at, (entry, copy, matched)) in shown.into_iter().enumerate() {
        let (name, level) = (&entry.name, entry.level);
        if page == 2 && (at == 0 || levels[at - 1] != level) {
            let title = match level {
                Some(0) => "Cantrips".to_owned(),
                Some(n) => format!("Level {n} spells"),
                None => "Other spells".to_owned(),
            };
            let count = levels.iter().filter(|other| **other == level).count();
            column = column.child(section(&title, count, false));
        }
        let key = format!("{owner}-{name:?}-{level:?}-{copy}");
        let open = root.pages.party.open.contains(&key);
        let heading = entry.heading(open, matched);
        column = column.child(entry_row(key.clone(), name, heading, open, cx));
        if open {
            let detail = match &entry.body {
                SheetBody::Prose(words) => prose(None, words),
                SheetBody::Spell(spell) => {
                    let mode = kit::spell::Mode::Reference;
                    kit::spell::compact(id(format!("party-spell-{key}")), spell, mode)
                        .max_w(READER_MEASURE)
                        .into_any_element()
                }
            };
            let reveal = page == 2 && root.pages.party.reveals(&key);
            let reveal = reveal.then_some(kit::reveal::Align::Least);
            let detail = kit::reveal::revealed(detail, reveal);
            column = column.child(div().pl(ICON_SLOT).pb(S).child(detail));
        }
    }
    column.into_any_element()
}

fn entry_row(
    key: String,
    name: &str,
    heading: Option<String>,
    open: bool,
    cx: &Context<SplatRoot>,
) -> FoldHeading {
    let meta = heading.as_ref().map(|meta| format!(" · {meta}"));
    let words = format!("{name}{}", meta.unwrap_or_default());
    let line = kit::wrapping_row()
        .gap_x(S)
        .flex_1()
        .min_w_0()
        .min_h(Density::Read.row())
        .justify_between()
        .child(kit::body_text(name.to_owned()).min_w_0())
        .children(heading.map(|words| kit::fact::secondary_summary(words).min_w_0()));
    FoldHeading::new(id(format!("party-entry-{key}")), words, open)
        .child(line)
        .on_toggle(toggle(key, cx))
}

/// The words behind `Technical details`, made once for each version of the sheet.
pub(crate) struct Checked {
    hash: String,
    words: Technical,
}

impl Checked {
    fn is_of(checked: Option<&Self>, record: &EntitySnapshot) -> bool {
        checked.is_some_and(|checked| checked.hash == record.source.content_hash)
    }

    fn of(record: &EntitySnapshot) -> Self {
        let entry = record.entry();
        let words = entry.map(|entry| Technical::of(&entry, &check::review(record, &entry)));
        Self {
            hash: record.source.content_hash.clone(),
            words: words.unwrap_or_default(),
        }
    }
}

fn technical(
    root: &SplatRoot,
    record: &EntitySnapshot,
    tech: String,
    cx: &Context<SplatRoot>,
) -> AnyElement {
    let help = |words: String| kit::help(words).into_any_element();
    let source = &record.source;
    let checked = root.pages.party.checked.as_ref();
    let checked = checked.filter(|_| Checked::is_of(checked, record));
    let body = || {
        let mut body = vec![help("D&D Beyond supplies these totals.".into())];
        // The first two source notes repeat the totals sentence and internal schema details.
        body.extend(record.coverage.iter().skip(2).cloned().map(help));
        if let Some(Checked { words, .. }) = checked {
            body.extend(words.lines.iter().cloned().map(help));
            for (title, lines) in &words.lists {
                let line = |words: &String| {
                    let line = kit::body_text(words.clone()).max_w(READER_MEASURE);
                    line.into_any_element()
                };
                let lines = || lines.iter().map(line).collect();
                body.push(quiet(root, format!("{tech}-{title}"), title, cx, lines));
            }
        }
        body.push(help(format!(
            "Last read {} UTC. Source details {} UTC.",
            calendar_time(source.fetched_at),
            calendar_time(source.raw_fetched_at),
        )));
        let modified = source.raw["dateModified"].as_str();
        body.extend(modified.map(|at| help(format!("Beyond source modification: {at}"))));
        body.push(help(
            "D&D Beyond can take time to show a change in every service. Splat checks again for delayed changes.".into(),
        ));
        let files = || file_lines(root, record).into_iter().map(help).collect();
        body.push(quiet(
            root,
            format!("{tech}-files"),
            "File details",
            cx,
            files,
        ));
        body
    };
    quiet(root, tech.clone(), "Technical details", cx, body)
}

fn file_lines(root: &SplatRoot, record: &EntitySnapshot) -> Vec<String> {
    let source = &record.source;
    let reader = &root.app.party.reader;
    let fields = |value: &serde_json::Value| value.as_object().map_or(0, |fields| fields.len());
    let mut lines = vec![
        format!(
            "Preserved {} source fields and {} computed fields.",
            fields(&source.raw),
            fields(&source.computed)
        ),
        format!("Local creature UUID: {}", record.definition.splat_id),
        format!(
            "Source character: {} · Campaign: {}",
            source.character_id, source.campaign_id
        ),
    ];
    let copy = reader
        .campaign_path()
        .map(|root| record.campaign_path(root));
    lines.extend(copy.map(|path| format!("Campaign copy: {}", path.display())));
    let cache = reader.local_scope().and_then(|scope| {
        let cache = crate::hermetic::character_cache().ok()?;
        cache
            .path(scope, &source.campaign_id, &source.character_id)
            .ok()
    });
    lines.extend(cache.map(|path| format!("Local copy: {}", path.display())));
    lines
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

/// The pages on one line: the tabs that fit, then a menu with the rest. The menu shows the
/// chosen page's name while it holds that page.
fn page_tabs(
    page: usize,
    room: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let more = |words: &'static str| {
        kit::Button::quiet("party-sheet-more-button", words)
            .icon_after(icons::DOWN)
            .density(Density::Read)
    };
    let width = |ty, words: &str| kit::text::width(window, ty, words) + S * 2.0;
    let whole = |ty| {
        PARTY_PAGES
            .iter()
            .fold(px(0.0), |sum, (_, words)| sum + width(ty, words))
    };
    let small = whole(Type::Strong) > room && whole(Type::Small) <= room;
    let mut count = PARTY_PAGES.len();
    if !small && whole(Type::Strong) > room {
        let widths = PARTY_PAGES.map(|(_, words)| width(Type::Strong, words));
        let menus = PARTY_PAGES.map(|(_, words)| more(words).width(window));
        let menu = menus
            .into_iter()
            .fold(more("More").width(window), Pixels::max);
        let mut used = menu + L;
        let fits = widths.iter().take_while(|width| {
            used += **width;
            used <= room
        });
        count = fits.count();
    }
    let (shown, rest) = PARTY_PAGES.split_at(count);
    let chosen = shown.iter().position(|(at, _)| *at == page);
    let tabs = Segmented::new(
        "party-sheet-pages",
        shown.iter().map(|(_, words)| *words),
        chosen.unwrap_or(usize::MAX),
    )
    .on_select(kit::on_edit(cx, |root, index: &usize| {
        choose_page(root, PARTY_PAGES[*index].0)
    }));
    let tabs = if small { tabs.small() } else { tabs };
    if rest.is_empty() {
        return tabs.into_any_element();
    }
    let held = rest
        .iter()
        .find(|(at, _)| *at == page)
        .map(|(_, words)| *words);
    let name = held.map_or_else(
        || "More sheet pages".to_owned(),
        |words| format!("More sheet pages, {words} chosen"),
    );
    let menu = kit::MenuButton::new("party-sheet-more", more(held.unwrap_or("More")).name(name));
    let menu = rest.iter().fold(menu, |menu, (at, words)| {
        let at = *at;
        let item = kit::MenuItem::new(*words).checked(at == page);
        menu.item(item.on_click(kit::clicked(cx, move |root| choose_page(root, at))))
    });
    let underline = held.map(|_| {
        div()
            .absolute()
            .bottom_0()
            .left(px(2.0))
            .right(px(2.0))
            .h(crate::gui::theme::UNDERLINE_WIDTH)
            .bg(colors().accent)
    });
    let menu = div().relative().child(menu).children(underline);
    kit::h_flex().child(tabs).child(menu).into_any_element()
}

pub(super) fn choose_page(root: &mut SplatRoot, page: usize) {
    let state = &mut root.pages.party;
    if state.page != page {
        state.page = page;
        state.search.clear();
        state.filter = Filter::Closed;
    }
}
