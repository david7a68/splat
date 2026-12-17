//! The Party sheet keeps checks and saves beside the selected tab. Run uses
//! the underlying six page IDs and its own armed actions (`page_body`).
mod stat_block;
mod stats;
use crate::gui::kit::{self, FoldHeading, Link, Segmented, TextField};
use crate::gui::theme::{
    Density, ICON_SLOT, L, LIST_MEASURE, M, MIN_TARGET, READER_MEASURE, S, Type, XS, colors,
};
use crate::gui::{SplatRoot, icons};
use crate::rolls::RollSource;
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, SharedString, Styled, Window, div,
    prelude::*, px,
};
use splat::content::dice_text::{D20, RollLink};
use splat_character::character::{ABILITIES, EntitySnapshot};
use splat_party::party::{
    BACKGROUND_PAGE, LiveValues, SHEET_PAGES, SheetBody, SheetEntry, SpellFilter, array,
    calendar_time, overview_death_saves, sheet_chips, sheet_entries, signed, skill_order, text,
    val,
};

pub(super) struct Spellbook {
    owner: uuid::Uuid,
    hash: String,
    revision: crate::design::memo::Revision,
    entries: std::sync::Arc<[SheetEntry]>,
}

/// A replacement sheet changes the content hash or the party reader's revision.
/// Keep the parsed HTML and casting facts with the sheet, never with a spell name.
pub(crate) fn entries(
    root: &SplatRoot,
    record: &EntitySnapshot,
    page: usize,
) -> std::sync::Arc<[SheetEntry]> {
    if page != 2 {
        return sheet_entries(record, page).into();
    }
    let owner = record.definition.splat_id;
    let revision = root.app.party.reader.revision.revision();
    let mut cache = root.pages.party.spells.borrow_mut();
    if let Some(saved) = cache.as_ref()
        && saved.owner == owner
        && saved.hash == record.source.content_hash
        && saved.revision == revision
    {
        return saved.entries.clone();
    }
    let entries = std::sync::Arc::<[SheetEntry]>::from(sheet_entries(record, page));
    *cache = Some(Spellbook {
        owner,
        hash: record.source.content_hash.clone(),
        revision,
        entries: entries.clone(),
    });
    entries
}

fn id(words: String) -> ElementId {
    ElementId::Name(SharedString::from(words))
}

/// A typed filter uses the search field. A menu choice can narrow a separate text search.
#[derive(Clone, Copy, Default)]
enum SpellChoice {
    #[default]
    All,
    Typed(SpellFilter),
    Picked(SpellFilter),
}

#[derive(Default)]
pub(crate) struct Search {
    text: String,
    choice: SpellChoice,
}

impl Search {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn is_empty(&self) -> bool {
        self.text.is_empty() && self.filter().is_none()
    }

    fn type_words(&mut self, words: &str) {
        words.clone_into(&mut self.text);
        if !matches!(self.choice, SpellChoice::Picked(_)) {
            self.choice = SpellFilter::parse(&words.to_lowercase())
                .map_or(SpellChoice::All, SpellChoice::Typed);
        }
    }

    fn choose(&mut self, filter: Option<SpellFilter>) {
        if matches!(self.choice, SpellChoice::Typed(_)) {
            self.text.clear();
        }
        self.choice = filter.map_or(SpellChoice::All, SpellChoice::Picked);
    }

    fn filter(&self) -> Option<SpellFilter> {
        match self.choice {
            SpellChoice::All => None,
            SpellChoice::Typed(filter) | SpellChoice::Picked(filter) => Some(filter),
        }
    }

    fn query(&self) -> (String, Option<SpellFilter>) {
        let words = if matches!(self.choice, SpellChoice::Typed(_)) {
            String::new()
        } else {
            self.text.trim().to_lowercase()
        };
        (words, self.filter())
    }
}

#[derive(Clone, Copy)]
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
        let label = SpellFilter::CHOICES
            .into_iter()
            .find(|(_, choice)| selected.is_some() && *choice == selected)
            .map_or("Filters", |(label, _)| label);
        let trigger = Link::new("sheet-spell-filter", label)
            .small()
            .name("Filter spells");
        let mut menu = kit::MenuButton::link("sheet-spell-filters", trigger);
        for (words, choice) in SpellFilter::CHOICES {
            let item = kit::MenuItem::new(words)
                .checked(selected == choice)
                .on_click(kit::clicked(cx, move |root| {
                    let state = &mut root.pages.party;
                    self.edit(state).choose(choice);
                    if matches!(self, Self::Party) {
                        state.filter = Filter::Open;
                    }
                }));
            menu = menu.item(if choice == Some(SpellFilter::Prepared) {
                item.detail("Includes always prepared spells. Cantrips need no preparation.")
            } else {
                item
            });
        }
        menu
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
            move |root, words| self.edit(&mut root.pages.party).type_words(words),
        )
        .clearable("sheet-clear-text", "Clear sheet search")
        .focus(focus);
        kit::h_flex()
            .gap(S)
            .max_w(READER_MEASURE)
            .pt(XS)
            .child(div().flex_1().min_w_0().child(field))
            .child(self.filters(root, cx))
            .when(matches!(search.choice, SpellChoice::Picked(_)), |row| {
                row.child(
                    kit::IconButton::new("sheet-clear-choice", icons::CLOSE, "Clear spell filter")
                        .on_click(kit::clicked(cx, move |root| {
                            self.edit(&mut root.pages.party).choose(None)
                        })),
                )
            })
    }
}

/// The search icon requests focus once, then the field owns its typing.
#[derive(Default, PartialEq)]
pub(super) enum Filter {
    #[default]
    Closed,
    Focus,
    Open,
}

/// The sheet of the selected character, with an optional inventory in place of stats.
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
        return kit::text(
            Type::Body,
            c.muted,
            "Select a character to read their sheet.",
        )
        .into_any_element();
    };
    let mut column = kit::v_flex().flex_1().min_w_0().h_full();
    if std::mem::take(&mut root.app.party.wants_combat_sync) {
        choose_page(root, SYNC_PAGE);
    }
    let editing = root.pages.party.page == SYNC_PAGE;
    if !editing {
        root.pages.party.choose_dice = None;
    } else if let Some((owner, state)) = root.pages.party.choose_dice
        && let Some(sync) = root.app.party.editor_mut(owner)
    {
        use super::RestOpen;
        // A conflicting draft is already on screen. Finishing or cancelling
        // it ends the explanation without starting another rest.
        let next = match state {
            RestOpen::Waiting => sync.open_rest(false),
            RestOpen::OtherForm if sync.recovery_open() => state,
            RestOpen::Blocked(reason) if sync.action_blocker() == Some(reason) => state,
            _ => RestOpen::Showing,
        };
        root.pages.party.choose_dice = (next != RestOpen::Showing).then_some((owner, next));
    }
    let tech = format!("party-tech-{selected}");
    if root.pages.party.page == 0
        && root.pages.party.open.contains(&tech)
        && let Some(checked) = splat_party_page::most_recent_sheet(&root.app.party, &selected)
            .and_then(|record| review(root.pages.party.checked.as_ref(), record))
    {
        root.pages.party.checked = Some(checked);
    }
    use crate::gui::theme::{HAIRLINE_WIDTH, SCROLL_BAR_WIDTH};
    let focus = root.pages.party.filter == Filter::Focus;
    if focus {
        root.pages.party.filter = Filter::Open;
    }
    let root: &SplatRoot = root;
    let record = splat_party_page::most_recent_sheet(&root.app.party, &selected);
    let page = root.pages.party.page;
    let separate = !widths.narrow() && (record.is_some() || inventory.is_some());
    let room = if separate {
        widths.room - widths.stats() - M - HAIRLINE_WIDTH
    } else {
        widths.room
    };
    let inner = room - SCROLL_BAR_WIDTH - S;
    let compact = window.viewport_size().height <= px(700.);
    let mut side = inventory;
    let mut body = kit::v_flex().pt(XS).pr(S).pb(S);
    let searching =
        root.pages.party.filter != Filter::Closed || !root.pages.party.search.is_empty();
    let mut stat_search = None;
    let mut spell_reader = None;
    if let Some(record) = record {
        let current = root.app.party.sheet_hp(&root.pages.party.fight, record);
        let live = current.source.map(|_| LiveValues {
            hp: current.hp,
            max_hp: current.max,
            temporary_hp: current.temp,
            death_saves: record.initial.death_saves.clone(),
            death_saves_shown: false,
            conditions: splat_party::party::sheet_labels(record),
        });
        let summary = identity(
            root,
            record,
            &selected,
            separate && !root.pages.party.members.selected_in_view,
        );
        if separate && side.is_none() {
            let panel = stats::panel(
                root,
                record,
                live.as_ref(),
                widths.stats() - SCROLL_BAR_WIDTH - XS,
                compact,
                cx,
            );
            side = Some(
                kit::Pane::new(id(format!("party-stats-{selected}")))
                    .flush()
                    .header(summary)
                    .child(div().pr(XS).child(panel))
                    .into_any_element(),
            );
        } else {
            // With Lookup open there may only be room for one column.
            if !separate {
                column = column
                    .child(kit::text::one_line(
                        Type::Name,
                        c.text,
                        record.definition.splat_name.clone(),
                    ))
                    .child(comparisons(record, live.as_ref()));
                if page == 0 && root.pages.party.search.is_empty() {
                    body = body.child(stats::panel(
                        root,
                        record,
                        live.as_ref(),
                        inner,
                        compact,
                        cx,
                    ));
                }
            }
            if separate {
                body = body.child(summary);
            } else {
                column = column.child(summary);
            }
        }
        if page == 0 {
            stat_search = Some(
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
                    })),
            );
        }
    }
    let available = if stat_search.is_some() {
        room - kit::IconButton::SIZE
    } else {
        room
    };
    column = column
        .child(
            kit::h_flex()
                .justify_between()
                .flex_none()
                .child(page_tabs(page, available, window, cx))
                .children(stat_search),
        )
        .child(kit::rule());
    if editing {
        column = column.child(sync_heading(root, record, window));
        if record.is_some_and(|r| root.pages.party.fight.contains_key(&r.definition.splat_id)) {
            column = column.child(kit::secondary_text(
                "Sync edits the D&D Beyond sheet. The ribbon shows fight HP.",
            ));
        }
        body = body.child(sync_body(root, connected, window, cx));
    } else if let Some(record) = record {
        let entries = entries(root, record, page);
        if page == 0 {
            if searching {
                column = column.child(SpellHost::Party.field(root, record, focus, cx));
            }
            let (block, reader) = stat_block::body(root, record, inner, cx);
            body = body.child(block);
            spell_reader = reader;
            if root.pages.party.search.is_empty() {
                body = body
                    .child(kit::gap(M))
                    .child(technical(root, record, tech, cx));
            }
        } else {
            let search = if entries.len() > 8 {
                column = column.child(
                    div().pt(XS).max_w(READER_MEASURE).child(
                        TextField::search_for(
                            id(format!("party-filter-{selected}-{page}")),
                            root.pages.party.search.text.clone(),
                            "Filter this page",
                            format!("Find {}…", SHEET_PAGES[page].1.to_lowercase()),
                            cx,
                            |root, words| root.pages.party.search.text = words.to_owned(),
                        )
                        .clearable("party-sheet-clear", "Clear sheet filter"),
                    ),
                );
                root.pages.party.search.text.to_lowercase()
            } else {
                String::new()
            };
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
    let mut pane = kit::Pane::form(id(format!("party-sheet-{selected}-{page}")), &scope())
        .child(body)
        .messages(sync_footer(root, connected, cx));
    if !separate && page == 0 && root.pages.party.search.is_empty() {
        pane = pane.scroll(&root.pages.party.overview_scroll);
    }
    let frame = if spell_reader.is_some() && !root.pages.party.search.is_empty() {
        pane = pane.fit();
        kit::v_flex().min_h_0()
    } else {
        div().flex_1().min_h_0()
    };
    column = column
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

/// Lookup can hide the entire ribbon. Keep the selected member's vitals
/// with their name, including HP carried from tonight's fight.
fn comparisons(record: &EntitySnapshot, live: Option<&LiveValues>) -> gpui::Div {
    let hp = live.map_or(Some(record.initial.hp), |v| v.hp);
    let temp = live.map_or(record.initial.temporary_hp, |v| v.temporary_hp);
    let [pp, insight, dc] = splat_party_page::compare_values(Some(record));
    kit::target(
        kit::wrapping_row()
            .gap_x(S)
            .child(kit::hp::readout(
                hp,
                live.map_or_else(|| record.stat("max_hp"), |v| v.max_hp),
                Type::Small,
            ))
            .when(temp > 0, |row| row.child(kit::hp::temp(temp, Type::Small)))
            .child(kit::secondary_text(format!(
                "AC {}",
                val(record, "armor_class")
            )))
            .child(kit::secondary_text(format!(
                "PP {pp} · Ins {insight} · DC {dc}"
            ))),
        "Sheet comparisons",
    )
}

/// A preview replaces the class line in the same space. A roll never moves its target.
fn identity(
    root: &SplatRoot,
    record: &EntitySnapshot,
    selected: &str,
    show_name: bool,
) -> gpui::Div {
    use kit::WithTooltip as _;
    let c = colors();
    let url = format!("https://www.dndbeyond.com/characters/{selected}");
    let summary = if let Some(roll) = root.app.sheet_preview(&root.ctx) {
        kit::target(
            kit::named_target(
                kit::text::one_line(Type::Strong, c.accent, roll.total).id("party-sheet-roll"),
                gpui::Role::Label,
                roll.detail.clone(),
            )
            .with_tooltip(roll.detail),
            "Sheet roll",
        )
        .into_any_element()
    } else {
        let line = splat_party_page::class_line(record);
        kit::text::one_line(Type::Small, c.muted, line.clone())
            .id("party-class")
            .with_tooltip(line)
            .into_any_element()
    };
    kit::h_flex()
        .flex_none()
        .min_h(MIN_TARGET)
        .gap(S)
        .pr(S)
        .when(show_name, |line| {
            let name = record.definition.splat_name.clone();
            line.child(kit::target(
                kit::text::one_line(Type::Strong, c.text, name.clone())
                    .id("party-away-name")
                    .min_w_0()
                    .with_tooltip(name),
                "Selected sheet name",
            ))
        })
        .child(div().flex_1().min_w_0().child(summary))
        .child(
            Link::new("party-sheet-ddb", "D&D Beyond ↗")
                .small()
                .on_click(move |_, _, cx| cx.open_url(&url)),
        )
}

pub(super) fn missing_sheet(connected: bool) -> &'static str {
    if connected {
        "Not read yet. Select Refresh party."
    } else {
        "Connect to read this sheet."
    }
}

/// The Undo scope of the sheet pane, whichever view it shows.
fn scope() -> kit::UndoScope {
    kit::UndoScope::new("party-sheet")
}

fn sync_footer(root: &SplatRoot, connected: bool, cx: &mut Context<SplatRoot>) -> Vec<AnyElement> {
    let Some(owner) = root.app.party.selected_owner().filter(|_| connected) else {
        return Vec::new();
    };
    super::sync_editor::result(
        super::sync_editor::Host::Party(owner),
        root.app.party.combat(),
        &scope(),
        cx,
    )
}

/// The name stays above the tabs. These facts stay beside it as the editor scrolls.
fn sync_heading(root: &SplatRoot, record: Option<&EntitySnapshot>, window: &Window) -> gpui::Div {
    use splat_party::combat_sync::SyncState;
    let sync = root.app.party.combat();
    let state = sync.map_or(SyncState::Off, |sync| sync.state());
    let mut shown = crate::encounter_run::view::sync_status(state);
    if sync.is_some_and(|s| s.read_failed()) {
        shown.word = "Read failed";
    }
    let status = kit::Status::of(&shown);
    // Reserve the matched status width so a change in progress does not move the read time.
    let saved = crate::encounter_run::view::sync_status(SyncState::Matching);
    let minimum = ICON_SLOT + XS + kit::text::width(window, Type::Small, saved.word);
    let age = record.map_or_else(
        || "No successful read yet".to_owned(),
        |record| format!("Last read {}", splat_party::party::record_age(record)),
    );
    let permission = sync
        .filter(|s| s.ready())
        .and_then(|s| s.remote_writable())
        .or_else(|| record?.source.raw["canEdit"].as_bool());
    let access = match permission {
        Some(true) => "Can edit",
        Some(false) => "Read only",
        None => "Permissions unknown",
    };
    kit::wrapping_row()
        .gap_x(M)
        .pt(XS)
        .child(kit::status(&status).min_w(minimum))
        .child(kit::secondary_text(format!("{age} · {access}")))
}

fn sync_body(
    root: &SplatRoot,
    connected: bool,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let party = &root.app.party;
    let Some(owner) = party.selected_owner() else {
        return kit::help("Link this campaign to D&D Beyond to read the sheet.").into_any_element();
    };
    if !connected {
        return kit::help("Connect D&D Beyond to read this sheet.").into_any_element();
    }
    if !party.combat().is_some_and(|sync| sync.enabled) {
        // A read with sync off goes through the read-only party reader. It has
        // no access to pending writes, even if the selection changes mid-read.
        return kit::v_flex().gap(S)
            .child(kit::Button::secondary("party-check-sheet", "Read now")
                .blocked(party.reader.refresh_wait())
                .on_click(kit::clicked(cx, move |root| {
                    if root.app.party.selected_owner() == Some(owner)
                        && let Some(session) = root.app.settings.campaign_session().1
                    {
                        root.app.party.reader.refresh(session, &root.ctx, false);
                    }
                })))
            .child(kit::help(if party.combat_sync() {
                "Select Read now to read this sheet."
            } else {
                "Read now leaves sync off. Turn on Combat sync to edit linked sheets. Each fight has its own sync setting."
            })).into_any_element();
    }
    super::sync_editor::panel(
        super::sync_editor::Host::Party(owner),
        party.combat(),
        party.reader.member_name(&owner.character.to_string()),
        Some(&root.pages.party),
        window,
        cx,
    )
}

/// Who reads a sheet's page: the Party page, or the run's Sheet tab.
pub(crate) struct Reader {
    /// Keeps one host's open entries apart from another's (`party`, `run`).
    pub key: &'static str,
    /// The page's entries before filtering, including repeated names.
    pub entries: std::sync::Arc<[SheetEntry]>,
    /// The lowercase text of `Filter this page`.
    pub search: String,
    /// The run's row whose numbers roll for it, or `None`: a press is then a preview.
    pub roller: Option<usize>,
    /// The count and tiles on Run’s Actions page.
    pub actions: Option<(usize, AnyElement)>,
}

/// One page of a sheet. `key` keeps one host's open entries apart from another's.
pub(crate) fn page_body(
    root: &SplatRoot,
    record: &EntitySnapshot,
    page: usize,
    live: Option<&LiveValues>,
    reader: Reader,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let owner = format!("{}-{}-{page}", reader.key, record.definition.splat_id);
    let selection = id(format!("{owner}-{:?}", reader.roller));
    let width = root.pages.party.sheet_width.clone();
    let body = match page {
        0 => overview(record, live, &reader, width.get()),
        BACKGROUND_PAGE => background(root, record, &owner, cx),
        _ => details(root, record, page, reader, &owner, cx),
    };
    kit::v_flex()
        .relative()
        .child(kit::on_prepaint(move |bounds, window, _| {
            if (page == 0 || page == BACKGROUND_PAGE)
                && width.replace(bounds.size.width) != bounds.size.width
            {
                window.refresh();
            }
        }))
        .child(kit::markdown::select::entry(selection, None))
        .child(body)
        .child(kit::markdown::select::end())
        .into_any_element()
}

fn section(title: &str, count: usize, first: bool) -> AnyElement {
    kit::group_heading(title, count, first).into_any_element()
}

/// Every score reads label first, then the value, then any proficiency marks.
fn score(
    label: impl Into<SharedString>,
    value: impl IntoElement,
    marks: Option<String>,
    label_width: gpui::Pixels,
) -> AnyElement {
    let label: SharedString = label.into();
    kit::wrapping_row()
        .min_h(MIN_TARGET)
        .gap_x(S)
        .child(kit::fact::score_line(
            &format!("{label}:"),
            value,
            label_width,
        ))
        .children(marks.map(|mark| kit::secondary_text(mark).min_w_0()))
        .into_any_element()
}

/// Keep the value near its own label, even when six stats fit across the sheet.
fn tile(label: impl Into<SharedString>, value: impl Into<SharedString>) -> AnyElement {
    score(
        label,
        kit::text(Type::Numeral, colors().text, value).flex_none(),
        None,
        kit::fact::SCORE_LABEL,
    )
}

/// Equal columns with shared row heights. Read the short stat groups across, the longer
/// alphabetic lists down. Missing cells leave their space on the last line.
fn grid(items: Vec<AnyElement>, across: usize, down: bool) -> AnyElement {
    let rows = items.len().div_ceil(across);
    let mut items: Vec<_> = items.into_iter().map(Some).collect();
    let mut grid = kit::v_flex();
    for line in 0..rows {
        let mut row = kit::flex_row().gap(L);
        for col in 0..across {
            let at = if down {
                col * rows + line
            } else {
                line * across + col
            };
            row = row.child(
                div()
                    .min_w_0()
                    .flex_1()
                    .children(items.get_mut(at).and_then(Option::take)),
            );
        }
        grid = grid.child(row);
    }
    grid.into_any_element()
}

fn fact(label: &str, values: impl IntoIterator<Item = impl std::fmt::Display>) -> AnyElement {
    kit::fact::fact_line(label, values).into_any_element()
}

/// Two compact stats take the same room as one skill with a proficiency mark.
fn fits(room: gpui::Pixels, count: usize) -> bool {
    (px(104.0) + L) * count as f32 - L <= room
}

pub(super) fn columns(items: Vec<AnyElement>, room: gpui::Pixels) -> AnyElement {
    let across = if fits(room, 6) { 3 } else { 2 };
    grid(items, across, true)
}

/// A save or skill and its bonus that rolls.
fn bonus_line(
    bonus: AnyElement,
    words: impl Into<SharedString>,
    marks: Option<String>,
) -> AnyElement {
    score(words, bonus, marks, px(96.0))
}

/// A d20 roll for an ability, a save or a skill, named in book case.
fn d20(what: D20, bonus: i64, name: &str) -> RollLink {
    RollLink::d20(what, bonus, crate::design::reader::human_label(name))
}

/// A bonus that rolls for the sheet's character, or a dash when the sheet
/// has none.
fn numeral(
    id: String,
    bonus: Option<i64>,
    record: &EntitySnapshot,
    reader: &Reader,
    link: impl FnOnce(i64) -> RollLink,
) -> AnyElement {
    match bonus {
        Some(bonus) => kit::RollNumber::new(
            ElementId::Name(SharedString::from(format!("{}-{id}", reader.key))),
            crate::design::signed(bonus),
            Type::Numeral,
            link(bonus),
            RollSource::sheet(record),
        )
        .roller(reader.roller)
        .into_any_element(),
        None => kit::text(Type::Numeral, colors().text, "—")
            .min_w(MIN_TARGET)
            .into_any_element(),
    }
}

fn overview(
    record: &EntitySnapshot,
    live: Option<&LiveValues>,
    reader: &Reader,
    room: gpui::Pixels,
) -> AnyElement {
    let c = colors();
    let across = if fits(room, 6) {
        6
    } else if fits(room, 3) {
        3
    } else {
        2
    };
    let mut column = kit::v_flex().max_w(LIST_MEASURE);
    let (hp, max, temp) = live.map_or_else(
        || {
            (
                record.initial.hp.to_string(),
                val(record, "max_hp"),
                record.initial.temporary_hp,
            )
        },
        |live| {
            let known = splat_party::party_bar::known;
            (known(live.hp), known(live.max_hp), live.temporary_hp)
        },
    );
    column = column.child(section("Combat", 0, true)).child(grid(
        vec![
            tile("Hit points", splat_party::combat_sync::fraction(hp, max)),
            tile("Armor class", val(record, "armor_class")),
            tile("Temp HP", temp.to_string()),
            tile("Proficiency", signed(record, "proficiency_bonus")),
            tile("Initiative", signed(record, "initiative")),
            tile(
                "Inspiration",
                if record.initial.inspiration {
                    "Yes"
                } else {
                    "No"
                },
            ),
        ],
        across,
        false,
    ));
    let abilities = ABILITIES
        .iter()
        .map(|ability| {
            let label = crate::design::fact::tile_label(
                &format!("{}{}", ability[..1].to_uppercase(), &ability[1..3]),
                val(record, ability),
            );
            let key = format!("{ability}_modifier");
            let value = signed(record, &key);
            match record.stat(&key) {
                Some(bonus) => kit::RollNumber::new(
                    id(format!("{}-check-{ability}", reader.key)),
                    value,
                    Type::Numeral,
                    d20(D20::Check, bonus, ability),
                    RollSource::sheet(record),
                )
                .score(label)
                .roller(reader.roller)
                .into_any_element(),
                None => kit::fact::roll_tile(&label, kit::text(Type::Numeral, c.text, value))
                    .into_any_element(),
            }
        })
        .collect();
    column = column
        .child(section("Ability scores", 0, false))
        .child(grid(abilities, across, false));
    let mut passive: Vec<AnyElement> = [
        ("Perception", "passive_perception"),
        ("Insight", "passive_insight"),
        ("Investigation", "passive_investigation"),
    ]
    .into_iter()
    .map(|(label, key)| tile(label, val(record, key)))
    .collect();
    for (key, stat) in &record.definition.splat_stats {
        if let Some(mode) = key.strip_prefix("speed_") {
            passive.push(tile(
                crate::design::reader::human_label(mode),
                format!("{} ft", stat.value),
            ));
        }
    }
    let passive_across = if passive.len() == 4 && across == 3 {
        2
    } else {
        across
    };
    column = column
        .child(section("Passive scores & movement", 0, false))
        .child(grid(passive, passive_across, false));
    let saves = ABILITIES
        .iter()
        .map(|ability| {
            let mut name = ability.to_string();
            name[..1].make_ascii_uppercase();
            bonus_line(
                numeral(
                    format!("save-{ability}"),
                    record.stat(&format!("{ability}_save")),
                    record,
                    reader,
                    |bonus| d20(D20::Save, bonus, ability),
                ),
                name,
                None,
            )
        })
        .collect();
    column = column
        .child(section("Saving throws", 0, false))
        .child(columns(saves, room));
    let skills = skill_order(record)
        .into_iter()
        .map(|at| {
            let skill = &record.character.skills[at];
            bonus_line(
                numeral(
                    format!("skill-{at}"),
                    record.stat(&skill.stat),
                    record,
                    reader,
                    |bonus| d20(D20::Skill, bonus, &skill.name),
                ),
                skill.name.clone(),
                stats::run_marks(skill),
            )
        })
        .collect();
    column = column
        .child(section("Skills", 0, false))
        .child(columns(skills, room));
    column = column.child(section("Resources", 0, false));
    if record.definition.splat_resources.is_empty() {
        column = column.child(kit::text(Type::Body, c.muted, "No limited uses."));
    }
    for (key, pool) in &record.definition.splat_resources {
        column = column.child(fact(
            &pool.name,
            [format!(
                "{} remaining",
                splat_party::combat_sync::fraction(
                    record
                        .initial
                        .resources
                        .get(key)
                        .map(|v| v.to_string())
                        .unwrap_or("—".into()),
                    pool.max
                )
            )],
        ));
    }
    let mut proficiencies =
        kit::v_flex()
            .flex_1()
            .min_w_0()
            .child(section("Proficiencies & languages", 0, false));
    for group in &record.character.proficiencies {
        let values = text(&group["values"]);
        if !values.is_empty() {
            proficiencies = proficiencies.child(fact(text(&group["group"]), [values]));
        }
    }
    let mut defenses =
        kit::v_flex()
            .flex_1()
            .min_w_0()
            .child(section("Defenses & senses", 0, false));
    for (label, values) in [
        ("Resistance", &record.character.resistances),
        ("Immunity", &record.character.immunities),
        ("Vulnerability", &record.character.vulnerabilities),
    ] {
        if !values.is_empty() {
            defenses = defenses.child(fact(
                label,
                [values
                    .iter()
                    .map(|value| text(&value["name"]))
                    .collect::<Vec<_>>()
                    .join(", ")],
            ));
        }
    }
    for sense in &record.character.senses {
        let distance = text(&sense["distance"]);
        let distance = if distance.ends_with(" ft.") {
            distance.trim_end_matches('.')
        } else {
            distance
        };
        defenses = defenses.child(fact(text(&sense["name"]), [distance]));
    }
    if let Some(words) = overview_death_saves(record, live) {
        defenses = defenses
            .child(section("Death saves", 0, false))
            .child(kit::body_text(words));
    }
    defenses = defenses.child(section("Conditions", 0, false));
    let names = super::condition_lines(live.map(|v| v.conditions.as_slice()), Some(record));
    if names.is_empty() {
        defenses = defenses.child(kit::body_text("None"));
    }
    for name in names {
        defenses = defenses.child(kit::body_text(name));
    }
    let wide = fits(room, 6);
    column
        .child(
            kit::flex_row()
                .flex_wrap()
                .gap_x(L)
                .child(
                    proficiencies
                        .min_w(px(240.0))
                        .when(wide, |left| left.flex_grow(2.).flex_basis(L)),
                )
                .child(defenses.min_w(px(240.0))),
        )
        .into_any_element()
}

/// Prose in the reader's measure, a paragraph at a time.
fn prose(label: Option<&str>, words: &str) -> AnyElement {
    let c = colors();
    let mut column = kit::v_flex().gap(XS).max_w(READER_MEASURE);
    if let Some(label) = label {
        column = column
            .child(kit::gap(S))
            .child(kit::secondary_text(label.to_owned()));
    }
    for paragraph in words.split("\n\n") {
        column = column.child(kit::text(Type::ProseCompact, c.text, paragraph.to_owned()));
    }
    column.into_any_element()
}

fn toggle(
    key: String,
    cx: &Context<SplatRoot>,
) -> impl Fn(&bool, &mut Window, &mut gpui::App) + 'static {
    toggle_entry(key, false, cx)
}

fn toggle_entry(
    key: String,
    spell: bool,
    cx: &Context<SplatRoot>,
) -> impl Fn(&bool, &mut Window, &mut gpui::App) + 'static {
    kit::on_edit(cx, move |root, open: &bool| {
        if spell {
            root.pages
                .party
                .reveal_spell
                .set((*open).then(|| key.clone()));
        }
        if *open {
            root.pages.party.open.insert(key.clone());
        } else {
            root.pages.party.open.remove(&key);
        }
    })
}

/// A quiet caret section whose open state is kept under `key` in the page's state.
fn quiet(
    root: &SplatRoot,
    key: String,
    title: &str,
    cx: &mut Context<SplatRoot>,
    body: impl FnOnce() -> Vec<AnyElement>,
) -> AnyElement {
    let open = root.pages.party.open.contains(&key);
    let mut section = kit::QuietSection::new(id(format!("party-quiet-{key}")), title.to_owned())
        .open(open)
        .on_toggle(toggle(key, cx));
    if open {
        section = section.children(body());
    }
    section.into_any_element()
}

fn background(
    root: &SplatRoot,
    record: &EntitySnapshot,
    key: &str,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    use splat_character::character::profile::{
        characteristic_rows, companion_line, detail_rows, story_rows,
    };
    let c = colors();
    let profile = record.profile();
    let details = detail_rows(&profile.details);
    let characteristics = characteristic_rows(&profile.characteristics);
    let story = story_rows(&profile.story);
    let mut column = kit::v_flex().max_w(LIST_MEASURE);
    if profile.background.is_none()
        && details.is_empty()
        && characteristics.is_empty()
        && story.is_empty()
        && profile.companions.is_empty()
    {
        return column
            .child(section("Background", 0, true))
            .child(kit::text(
                Type::Body,
                c.muted,
                "This sheet has no background, details or notes.",
            ))
            .into_any_element();
    }
    if let Some(background) = &profile.background {
        column = column
            .child(section("Background", 0, true))
            .child(kit::text(
                Type::Strong,
                c.text,
                if background.custom {
                    format!("{} (custom)", background.name)
                } else {
                    background.name.clone()
                },
            ));
        if let Some((_, feature)) = &profile.background_feature {
            column = column.child(fact("Feature", [&feature.name]));
        }
        if !background.feats.is_empty() {
            column = column.child(fact("Feats", &background.feats));
        }
        if !background.description.is_empty() || profile.background_feature.is_some() {
            let description = background.description.clone();
            let feature = profile.background_feature.clone();
            column = column.child(quiet(
                root,
                format!("{key}-background-text"),
                "Background text",
                cx,
                move || {
                    let mut body = Vec::new();
                    if !description.is_empty() {
                        body.push(prose(None, &description));
                    }
                    if let Some((_, feature)) = &feature {
                        body.push(prose(Some(&feature.name), &feature.description));
                    }
                    body
                },
            ));
        }
    }
    if !details.is_empty() {
        column = column.child(section("Details", 0, false)).child(columns(
            details
                .iter()
                .map(|(label, value)| fact(label, [value]))
                .collect(),
            root.pages.party.sheet_width.get(),
        ));
    }
    for (title, rows) in [("Characteristics", characteristics), ("Notes", story)] {
        if rows.is_empty() {
            continue;
        }
        column = column.child(section(title, 0, false));
        for (label, words) in rows {
            column = column.child(prose(Some(label), words));
        }
    }
    if !profile.companions.is_empty() {
        column = column
            .child(section("Companions", profile.companions.len(), false))
            .child(kit::help(
                "Stat blocks are not imported. HP is the printed value.",
            ));
        for companion in profile.companions.values() {
            column = column
                .child(kit::gap(S))
                .child(kit::text(Type::Strong, c.text, companion.name.clone()))
                .child(kit::secondary_text(companion_line(companion)));
            if !companion.description.is_empty() {
                column = column.child(prose(None, &companion.description));
            }
        }
    }
    column.into_any_element()
}

fn casting_facts(record: &EntitySnapshot) -> gpui::Div {
    let mut column = kit::v_flex().child(kit::help(
                "Spell text shows the printed numbers. Splat does not work out upcasting or this character’s own bonuses.",
            ));
    for (label, which) in [
        ("Spell save DC", "saveDcs"),
        ("Spell attack", "spellAttacks"),
        ("Casting modifier", "modifiers"),
    ] {
        for value in array(&record.character.casting[which]) {
            let number = if which == "spellAttacks" {
                value["value"]
                    .as_i64()
                    .map_or_else(|| value["value"].to_string(), crate::design::signed)
            } else {
                value["value"].to_string()
            };
            let sources: Vec<String> = std::iter::once(number)
                .chain(
                    array(&value["sources"])
                        .iter()
                        .filter_map(serde_json::Value::as_str)
                        .map(str::to_owned),
                )
                .collect();
            column = column.child(fact(label, sources));
        }
    }
    column
}

fn details(
    root: &SplatRoot,
    record: &EntitySnapshot,
    page: usize,
    reader: Reader,
    owner: &str,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let (search, filter) = if page == 2 {
        root.pages.party.run_search.query()
    } else {
        (reader.search, None)
    };
    let mut column = kit::v_flex().max_w(LIST_MEASURE);
    let attack_count = reader.actions.as_ref().map_or(0, |(count, _)| *count);
    let first_section = reader.actions.is_none();
    match (page, reader.actions) {
        (_, Some((count, actions))) => {
            column = column
                .child(section(
                    if count == 0 && !search.is_empty() {
                        "Attacks 0"
                    } else {
                        "Attacks"
                    },
                    count,
                    true,
                ))
                .child(actions);
        }
        (2, None) => {
            column = column
                .child(section("Spellcasting", 0, true))
                .child(casting_facts(record));
            for (pool_key, pool) in &record.definition.splat_resources {
                if !stat_block::is_slot(pool) {
                    continue;
                }
                column = column.child(fact(
                    &pool.name,
                    [format!(
                        "{} remaining",
                        splat_party::combat_sync::fraction(
                            record
                                .initial
                                .resources
                                .get(pool_key)
                                .map(|v| v.to_string())
                                .unwrap_or("—".into()),
                            pool.max
                        )
                    )],
                ));
            }
        }
        _ => {}
    }
    let entries = reader.entries;
    let reveal = (page == 2)
        .then(|| root.pages.party.reveal_spell.take())
        .flatten();
    let mut copies = std::collections::HashMap::new();
    let filtered: Vec<_> = entries
        .iter()
        .map(|entry| {
            // Occurrences distinguish matching names before the filter hides any of them.
            let copy = copies.entry((&entry.name, entry.level)).or_insert(0usize);
            *copy += 1;
            (entry, *copy, entry.matching_fact(&search))
        })
        .filter(|(entry, _, matched)| {
            if filter.is_some_and(|filter| !filter.matches(entry)) {
                return false;
            }
            search.is_empty()
                || matched.is_some()
                || format!("{} {}", entry.name, entry.meta)
                    .to_lowercase()
                    .contains(&search)
        })
        .collect();
    if page != 2 {
        column = column.child(section(
            match page {
                1 if filtered.is_empty() && !search.is_empty() => "Action descriptions 0",
                1 => "Action descriptions",
                3 => "Equipment & coins",
                _ => "Features & traits",
            },
            filtered.len(),
            first_section,
        ));
    }
    if page == 3 {
        use splat_character::character::profile;
        if reader.roller.is_none() {
            column = column.child(super::sync_editor::personal(root, cx));
        }
        column = column.child(fact(
            "Coins",
            [profile::coins(&record.source.raw)
                .map_or_else(|| "None".into(), |coins| profile::coin_line(&coins))],
        ));
    }
    let mut level_counts = std::collections::BTreeMap::new();
    for (row, _, _) in &filtered {
        *level_counts.entry(row.level).or_insert(0) += 1;
    }
    if filtered.is_empty() && (search.is_empty() || attack_count == 0) {
        column = column.child(kit::text(
            Type::Body,
            c.muted,
            match (page, search.is_empty() && filter.is_none()) {
                (1, true) => "No action descriptions for this character.".to_owned(),
                (1, false) => crate::design::no_matches("attacks or action descriptions"),
                (_, true) => "This character has none.".to_owned(),
                (_, false) => crate::design::no_matches("entries"),
            },
        ));
    }
    let mut last_level = None;
    for (at, (entry, copy, matched)) in filtered.into_iter().enumerate() {
        let SheetEntry {
            name, level, body, ..
        } = entry;
        if page == 2 && (at == 0 || last_level != *level) {
            column = column.child(section(
                &match level {
                    Some(0) => "Cantrips".to_owned(),
                    Some(n) => format!("Level {n} spells"),
                    None => "Other spells".to_owned(),
                },
                level_counts.get(level).copied().unwrap_or(0),
                false,
            ));
            last_level = *level;
        }
        let open_key = format!("{owner}-{name:?}-{level:?}-{copy}");
        let open = root.pages.party.open.contains(&open_key);
        let heading = entry.heading(open, matched);
        let words = heading
            .as_deref()
            .map_or_else(|| name.clone(), |meta| format!("{name} · {meta}"));
        let line = kit::wrapping_row()
            .gap_x(S)
            .flex_1()
            .min_w_0()
            .min_h(Density::Read.row())
            .justify_between()
            .child(kit::body_text(name.clone()).min_w_0())
            .children(heading.map(|words| kit::fact::secondary_summary(words).min_w_0()));
        let row = FoldHeading::new(id(format!("party-entry-{open_key}")), words, open)
            .child(line)
            .on_toggle(toggle_entry(open_key.clone(), page == 2, cx));
        column = column.child(row);
        if open {
            let detail = match body {
                SheetBody::Prose(description) => prose(None, description),
                SheetBody::Spell(spell) => kit::spell::compact(
                    id(format!("party-spell-{open_key}")),
                    spell,
                    kit::spell::Mode::Reference,
                )
                .max_w(READER_MEASURE)
                .into_any_element(),
            };
            let align = (reveal.as_ref() == Some(&open_key)).then_some(kit::reveal::Align::Least);
            // The gap to the next spell may stay below the viewport.
            column = column.child(
                div()
                    .pl(ICON_SLOT)
                    .pb(S)
                    .child(kit::reveal::revealed(detail, align)),
            );
        }
    }
    column.into_any_element()
}

/// The sheet's campaign content entry and its character check, made once for each content
/// version: the page draws every frame.
pub(crate) struct Checked {
    hash: String,
    entry: Result<splat_content::content::Entry, String>,
    review: Option<Result<splat_character::character::check::Review, String>>,
}

/// The check of this sheet's content version, when `checked` is not of it yet.
fn review(checked: Option<&Checked>, record: &EntitySnapshot) -> Option<Checked> {
    if checked.is_some_and(|checked| checked.hash == record.source.content_hash) {
        return None;
    }
    let entry = record.entry();
    let review = entry
        .as_ref()
        .ok()
        .map(|entry| splat_character::character::check::review(record, entry));
    Some(Checked {
        hash: record.source.content_hash.clone(),
        entry,
        review,
    })
}

/// `Technical details`: the record behind the sheet (`source_and_parity`): its source notes, the
/// optional character rules, the character check, the campaign content counts and what the
/// import left, when the sheet was fetched, and its files.
fn technical(
    root: &SplatRoot,
    record: &EntitySnapshot,
    tech: String,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    use splat_party_page::technical as words;
    let c = colors();
    let campaign = root
        .app
        .party
        .reader
        .campaign_path()
        .map(std::path::Path::to_path_buf);
    let scope = root.app.party.reader.local_scope();
    // The content's parts, each made only while the section is open.
    let mut content: Vec<AnyElement> = Vec::new();
    let quiet_lines = |key: &str, title: &str, lines, cx: &mut Context<SplatRoot>| {
        quiet(root, format!("{tech}-{key}"), title, cx, move || lines)
    };
    if root.pages.party.open.contains(&tech)
        && let Some(Checked {
            entry: Ok(entry),
            review,
            ..
        }) = root
            .pages
            .party
            .checked
            .as_ref()
            .filter(|checked| checked.hash == record.source.content_hash)
    {
        if let Some(options) = words::options(entry) {
            let mut lines: Vec<AnyElement> = options
                .into_iter()
                .map(|line| kit::body_text(line).into_any_element())
                .collect();
            lines.push(kit::help(words::OPTIONS_HELP).into_any_element());
            content.push(quiet_lines(
                "options",
                "Optional character rules",
                lines,
                cx,
            ));
        }
        if let Some(review) = review {
            let lines = words::check(review)
                .into_iter()
                .map(|line| match line {
                    words::CheckLine::Title(title) => {
                        kit::text(Type::Strong, c.text, title).into_any_element()
                    }
                    words::CheckLine::Words(words) => kit::body_text(words)
                        .max_w(READER_MEASURE)
                        .into_any_element(),
                })
                .collect();
            content.push(quiet_lines("check", "Character check", lines, cx));
        }
        content.push(kit::help(words::content_counts(entry)).into_any_element());
        if let Some(import) = words::import(entry) {
            content.push(kit::help(import.summary).into_any_element());
            for (at, (title, reasons)) in import.lists.into_iter().enumerate() {
                let lines = reasons
                    .into_iter()
                    .map(|reason| {
                        kit::body_text(reason)
                            .max_w(READER_MEASURE)
                            .into_any_element()
                    })
                    .collect();
                content.push(quiet_lines(&format!("import-{at}"), title, lines, cx));
            }
        }
    }
    let files_key = format!("{tech}-files");
    let files_open = root.pages.party.open.contains(&files_key);
    let files = kit::QuietSection::new("party-file-details", "File details")
        .open(files_open)
        .on_toggle(toggle(files_key, cx));
    let files = if files_open {
        let mut lines = vec![
            format!(
                "Preserved {} source fields and {} computed fields.",
                record.source.raw.as_object().map_or(0, |o| o.len()),
                record.source.computed.as_object().map_or(0, |o| o.len())
            ),
            format!("Local creature UUID: {}", record.definition.splat_id),
            format!(
                "Source character: {} · Campaign: {}",
                record.source.character_id, record.source.campaign_id
            ),
        ];
        if let Some(root) = &campaign {
            lines.push(format!(
                "Campaign copy: {}",
                record.campaign_path(root).display()
            ));
        }
        if let Some(scope) = scope
            && let Ok(cache) = crate::hermetic::character_cache()
            && let Ok(path) = cache.path(
                scope,
                &record.source.campaign_id,
                &record.source.character_id,
            )
        {
            lines.push(format!("Local copy: {}", path.display()));
        }
        files.children(lines.into_iter().map(kit::help))
    } else {
        files
    };
    quiet(root, tech, "Technical details", cx, move || {
        let mut body: Vec<AnyElement> =
            vec![kit::help("D&D Beyond supplies these totals.").into_any_element()];
        // The first two source notes repeat the totals sentence and internal schema details.
        // Keep later notices, such as two services returning different names.
        for message in record.coverage.iter().skip(2) {
            body.push(kit::help(message.clone()).into_any_element());
        }
        body.extend(content);
        body.push(
            kit::help(format!(
                "Last read {} UTC. Source details {} UTC.",
                calendar_time(record.source.fetched_at),
                calendar_time(record.source.raw_fetched_at),
            ))
            .into_any_element(),
        );
        if let Some(modified) = &record.source.source_modified {
            body.push(
                kit::help(format!("Beyond source modification: {modified}")).into_any_element(),
            );
        }
        body.push(
            kit::help(
                "D&D Beyond can take time to show a change in every service. Splat checks again for delayed changes.",
            )
            .into_any_element(),
        );
        body.push(files.into_any_element());
        body
    })
}

/// A sheet page's tab: its words' width in their widest state (`Strong`), and its sides.
fn tab_width(window: &mut Window, words: &str) -> gpui::Pixels {
    kit::text::width(window, Type::Strong, words) + S * 2.0
}

/// Party combines three pages, without changing the IDs used by Run.
pub(super) const SYNC_PAGE: usize = SHEET_PAGES.len();
const PARTY_PAGES: [(usize, &str); 5] = [
    (0, "Stat block"),
    SHEET_PAGES[3],
    SHEET_PAGES[4],
    SHEET_PAGES[5],
    (SYNC_PAGE, "Sync"),
];

fn more_button(words: &'static str) -> kit::Button {
    kit::Button::quiet("party-sheet-more-button", words)
        .icon_after(icons::DOWN)
        .density(Density::Read)
}

/// How many of the sheet's pages keep a tab when `menu` (the menu button's words) takes room
/// at the line's end in `room`.
fn tabs_that_fit(window: &mut Window, room: gpui::Pixels, menu: &'static str) -> usize {
    let mut used = more_button(menu).width(window) + L;
    let mut count = 0;
    for (_, words) in PARTY_PAGES {
        let width = tab_width(window, words);
        if used + width > room {
            break;
        }
        used += width;
        count += 1;
    }
    count
}

/// The sheet's pages keep one line: the tabs that fit, then a quiet menu with the rest, named `More
/// sheet pages`. While the chosen page is in the menu, the menu shows its name and the accent
/// underline, so the chosen page always shows in the line.
fn page_tabs(
    page: usize,
    room: gpui::Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let all: gpui::Pixels = PARTY_PAGES
        .iter()
        .map(|(_, words)| tab_width(window, words))
        .fold(px(0.0), |sum, width| sum + width);
    let small = all > room;
    let fits_small = small
        && PARTY_PAGES.iter().fold(px(0.), |sum, (_, words)| {
            sum + kit::text::width(window, Type::Small, words) + S * 2.
        }) <= room;
    let count = if !small || fits_small {
        PARTY_PAGES.len()
    } else {
        let more = tabs_that_fit(window, room, "More");
        match PARTY_PAGES[more..].iter().find(|(at, _)| *at == page) {
            // The menu names the chosen page: room for the wider of its words and More.
            Some((_, words)) => {
                let wider = if tab_width(window, words) > tab_width(window, "More") {
                    words
                } else {
                    "More"
                };
                tabs_that_fit(window, room, wider)
            }
            None => more,
        }
    };
    let in_menu = PARTY_PAGES[count..].iter().any(|(at, _)| *at == page);
    let tabs = Segmented::new(
        "party-sheet-pages",
        PARTY_PAGES[..count].iter().map(|(_, words)| *words),
        // The chosen page is in the menu: no tab is chosen.
        PARTY_PAGES[..count]
            .iter()
            .position(|(at, _)| *at == page)
            .unwrap_or(usize::MAX),
    )
    .on_select(crate::gui::kit::on_edit(cx, |root, index: &usize| {
        choose_page(root, PARTY_PAGES[*index].0);
    }));
    let tabs = if fits_small { tabs.small() } else { tabs };
    if count == PARTY_PAGES.len() {
        return tabs.into_any_element();
    }
    let menu_words = PARTY_PAGES[count..]
        .iter()
        .find(|(at, _)| *at == page)
        .map_or("More", |(_, words)| *words);
    let mut menu = kit::MenuButton::new(
        "party-sheet-more",
        more_button(menu_words)
            // Its accessible name says the chosen page while it is in the menu.
            .name(if in_menu {
                format!("More sheet pages, {menu_words} chosen")
            } else {
                "More sheet pages".to_owned()
            }),
    );
    for (at, words) in &PARTY_PAGES[count..] {
        let at = *at;
        menu = menu.item(
            kit::MenuItem::new(*words)
                .checked(at == page)
                .on_click(kit::clicked(cx, move |root| {
                    choose_page(root, at);
                })),
        );
    }
    let c = colors();
    let menu = div().relative().child(menu).when(in_menu, |menu| {
        menu.child(
            div()
                .absolute()
                .bottom_0()
                .left(px(2.0))
                .right(px(2.0))
                .h(crate::gui::theme::UNDERLINE_WIDTH)
                .bg(c.accent),
        )
    });
    kit::h_flex().child(tabs).child(menu).into_any_element()
}

/// A sheet page chosen from its tab or the menu: one rule for both.
pub(super) fn choose_page(root: &mut SplatRoot, page: usize) {
    let state = &mut root.pages.party;
    if state.page != page {
        state.page = page;
        state.search.clear();
        state.filter = Filter::Closed;
    }
}
