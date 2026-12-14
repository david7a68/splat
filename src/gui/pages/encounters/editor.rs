//! The encounter editor: the toolbar, title and save state, the
//! roster column (its rows with their Changes and replacement, notes, options, loot and the
//! encounter's own groups), Add participants or the creature made yours, and the footer. Below
//! 760 px the roster and Add participants take turns under tabs. While the encounter's file (or
//! one of its groups') changed on disk, the conflict takes the editor's place.
use super::changes;
use super::common::{editor_frame, narrow_panes, on_page, reason, row_menu, small_icon, with_page};
use super::loot::{self, LootOwner};
use crate::gui::kit::RowIds as _;
use crate::gui::theme::TypeFace;
use crate::gui::theme::{
    Density, FORM_WIDTH, HAIRLINE_WIDTH, L, LIST_MEASURE, M, PANEL_MIN_WIDTH, READER_MEASURE, S,
    SCROLL_BAR_WIDTH, Type, TypeExt, XS, XXL, colors,
};
use crate::gui::{SplatRoot, icons, kit};
use crate::state_context::{Slot, StateContext};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, AppContext as _, Context, Div, ElementId, InteractiveElement, IntoElement,
    ParentElement, Pixels, StatefulInteractiveElement, Styled, Window, div, px,
};
use splat_encounters_ui::encounters::ResultSort;
use splat_encounters_ui::encounters::model::DuplicateRepair;
use splat_encounters_ui::encounters::model::{
    AddView, ChangesOf, EditorView, GroupAt, HeadAct, OwnedAct, PartyButton, ResultRow, Roster,
    RosterAct, RosterRow, RosterView, SaveTarget, UnusedCreature, encounter_loot_key,
};

/// What the search offers besides its results: creatures of unused packages (`Use it`) and the
/// repairs of copied notes.
pub(super) type Offers<'a> = (&'a [UnusedCreature], &'a [DuplicateRepair]);
use std::sync::Arc;

/// The page's creature filter, shared by the roster and a group.
pub(super) const FILTER: Slot<splat_content::content::creature_filter::Filter> =
    Slot::new("creature_search_filter");
/// Add participants' column, by the id its dragged width is saved under (`ADD_PANE`).
pub(super) const ADD_PANE: &str = kit::edge::ADD.key();
/// The widest Add participants takes by itself (`ADD_PANE_MAX_WIDTH`).
pub(super) const ADD_PANE_MAX_WIDTH: Pixels = px(640.0);
/// Below this the roster and Add participants take turns under tabs.
pub(super) const NARROW: Pixels = px(760.0);
/// Leave room for the writing column at 1920 px without narrowing Lookup's stat blocks.
const LOOKUP_DEFAULT_MAX: Pixels = px(440.0);

fn beside_lookup(root: &SplatRoot) -> bool {
    root.app.page == crate::Page::Encounters
        && root.app.lookup.place() == crate::lookup::Place::Panel
        && !root.app.lookup.on_trackers()
        && root.app.encounters.builder_open()
}

/// Both searches take the same share of the room they are given. Leave the editor
/// enough room to show both panes. With tabs, Lookup keeps its usual width.
pub(crate) fn lookup_width(root: &SplatRoot, room: Pixels) -> Option<Pixels> {
    if root.app.page == crate::Page::Encounters && !root.app.encounters.builder_open() {
        let natural = px(crate::design::side_panel_width(f32::from(room)));
        let beside_ledger = room - M * 2.0 - super::list::LEDGER_COLUMNS;
        return Some(
            if beside_ledger >= PANEL_MIN_WIDTH && natural > beside_ledger {
                PANEL_MIN_WIDTH
            } else {
                natural
            },
        );
    }
    let available = room - M * 2.0 - NARROW;
    (beside_lookup(root) && available >= PANEL_MIN_WIDTH)
        .then(|| search_share(room).min(available).min(LOOKUP_DEFAULT_MAX))
}

fn search_share(room: Pixels) -> Pixels {
    (room * 0.30).clamp(PANEL_MIN_WIDTH, READER_MEASURE).round()
}

/// Measure the editor in its actual pane, which can also be a session plan.
pub(super) fn widths(root: &SplatRoot, window: &Window, cx: &gpui::App) -> (Pixels, Pixels) {
    let page = root.page_width(window, cx);
    let content = root.pages.encounters.room.get().unwrap_or(page).min(page);
    let search = if beside_lookup(root) {
        search_share(content)
    } else {
        px(crate::design::side_panel_width(f32::from(
            window.viewport_size().width,
        )))
        .min(READER_MEASURE)
    };
    (
        content,
        search.min((content - PANEL_MIN_WIDTH).max(PANEL_MIN_WIDTH)),
    )
}

/// The encounter editor.
pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let Some(active) = root.app.campaigns.active_campaign() else {
        return div().into_any_element();
    };
    // The file (or a group's) changed on disk: the conflict in the editor's place.
    if let Some(disk) = root.app.encounters.encounter_disk() {
        return super::disk::view(
            "encounter-disk",
            &disk,
            |root: &mut SplatRoot, keep| {
                with_page(root, |page, ctx, active, campaigns| {
                    page.encounter_disk_choice(ctx, active, campaigns.modules(), keep)
                });
            },
            cx,
        );
    }
    super::common::guard_group_choices(root);
    let Some(view) = root.app.encounters.editor_frame(&active) else {
        return div().into_any_element();
    };
    let ctx = root.ctx.clone();
    let linked = active.dndbeyond_campaign_id.is_some();
    let roster = root
        .app
        .encounters
        .roster_view(&ctx, &root.app.party, linked);
    let filter = filter(&ctx);
    let add = root.app.encounters.add_view(Roster::Encounter, filter);
    let unused = root.app.encounters.unused_creatures(&ctx);
    let repairs = root.app.encounters.duplicate_repairs(&ctx);
    let creature = root.app.encounters.creature_view();
    let owned = root.app.encounters.owned_groups(&ctx);
    let lines = root.app.encounters.editor_footer(&active.path);
    let choices = kit::menu::is_open(&super::filter::menu_id(), window, cx)
        .then(|| root.app.encounters.filter_choices(Roster::Encounter));
    let focus_name = root.app.encounters.take_focus_name();
    let focus_search = root.app.encounters.take_focus_search();

    let (content, natural) = widths(root, window, cx);
    let search = kit::EdgeColumn::new(
        kit::edge::ADD,
        kit::edge::Side::Right,
        natural,
        PANEL_MIN_WIDTH..=ADD_PANE_MAX_WIDTH,
    )
    .page_keeps(PANEL_MIN_WIDTH);
    let add_width = search.width(content, cx);
    let layout = Layout::new(content, add_width, window);
    let narrow = matches!(layout, Layout::Tabs(_));
    let side_visible = !narrow
        || root.app.encounters.narrow_pane()
            == splat_encounters_ui::encounters::model::NarrowPane::Add;
    root.pages.encounters.saves = Some(
        if side_visible
            && !view.reading
            && roster.is_some()
            && add.is_some()
            && creature.as_ref().is_some_and(|view| view.disk.is_none())
        {
            super::SaveForms::WithCreature
        } else {
            super::SaveForms::Encounter
        },
    );
    let head = head(root, &view, layout, focus_name, cx)
        .key_context(super::super::save::scope(super::ROSTER));
    let mut receipt = None;
    let body: AnyElement = match (roster, add, view.reading) {
        (Some(roster), Some(add), false) => {
            super::common::scroll_owner(root, false, view.draft.as_u128(), narrow);
            let roster_scroll = root.pages.encounters.roster_scroll.clone();
            let key = encounter_loot_key(roster.loot.owner);
            let new_group = owned
                .as_ref()
                .is_some_and(|groups| groups.cards.iter().any(|card| card.focus));
            if (focus_search || new_group)
                && let Some(state) = root.pages.encounters.loot.get_mut(&key)
            {
                state.close_picker();
            }
            let loot::LootList {
                rows: loot,
                picker,
                receipt: result,
            } = loot_block(root, key, &roster, !narrow && creature.is_none(), cx);
            receipt = result;
            let roster_column =
                roster_column(root, &view, &roster, owned, (layout, loot), window, cx)
                    .key_context(super::super::save::scope(super::ROSTER));
            let roster_pane = kit::Pane::new(("encounter-roster", view.draft.as_u128() as u64))
                .flush()
                .scroll(&roster_scroll)
                .child(roster_column);
            let roster_pane =
                roster_drop("encounter-roster-drop", Roster::Encounter, roster_pane, cx);
            let side: AnyElement = match (&creature, picker) {
                (Some(creature), _) => super::creature::pane(root, creature, cx),
                (_, Some(picker)) => picker.into_any_element(),
                (None, None) => {
                    let room = if narrow { content } else { add_width - M };
                    let columns = results_columns(root, &add, room, window);
                    add_column_with(
                        &add,
                        (&unused, &repairs),
                        choices.as_ref(),
                        (focus_search, !narrow, None),
                        (root, columns),
                        window,
                        cx,
                    )
                    .into_any_element()
                }
            };
            if narrow {
                narrow_body(root, &roster, creature.is_some(), roster_pane, side, cx)
            } else {
                let side = kit::target(
                    div().size_full().child(search_pane(side)),
                    format!("column {ADD_PANE}"),
                );
                panes(roster_pane, search.render(content, side, window, cx))
            }
        }
        _ => reading(),
    };
    editor_frame(
        ("encounter-editor", "encounter-editor-footer"),
        root,
        head,
        body,
        (lines, receipt),
        add_width,
        cx,
    )
}

/// `Reading this campaign…` while the campaign is read.
pub(super) fn reading() -> AnyElement {
    kit::flex_row()
        .gap(S)
        .child(small_icon(icons::BUSY, colors().muted))
        .child(kit::text(
            Type::Body,
            colors().muted,
            "Reading this campaign…",
        ))
        .into_any_element()
}

/// The narrow editor: the roster's tab with its count, then Add participants' (or the open
/// creature's), the roster's difficulty at the row's end, and the chosen pane under them.
fn narrow_body(
    root: &SplatRoot,
    roster: &RosterView,
    creature: bool,
    roster_pane: AnyElement,
    side: AnyElement,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let other = if creature {
        "This creature"
    } else {
        "Add participants"
    };
    let mut difficulty = kit::flex_row().items_baseline().gap(XS);
    for (words, word) in &roster.difficulty {
        difficulty = difficulty.child(
            div()
                .ty(Type::Small)
                .text_color(if *word { c.text } else { c.muted })
                .child(words.clone()),
        );
    }
    narrow_panes(
        root,
        ("encounter-narrow-tabs", "Roster", other),
        roster.count,
        (roster_pane, side),
        Some(difficulty),
        cx,
    )
}

/// The page's creature filter, kept in the state context so the roster and a group share it.
pub(super) fn filter(ctx: &StateContext) -> splat_content::content::creature_filter::Filter {
    ctx.get(FILTER).unwrap_or_default()
}

/// Back explains a blocked return on hover and keyboard focus.
pub(super) fn back_line(
    id: &'static str,
    word: &'static str,
    name: &'static str,
    held: Option<(&'static str, &'static str)>,
    on_back: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> Div {
    let link = kit::Button::quiet(id, word)
        .icon(icons::HISTORY_BACK)
        .line_start()
        .name(name)
        .blocked(held.map(|(long, _)| long))
        .on_click(on_back);
    kit::wrapping_row()
        .items_center()
        .pl(crate::gui::theme::ICON_SLOT + S)
        .gap_x(L)
        .min_h(Density::Read.control())
        .child(link)
}

/// A wide editor puts the writing beside the roster. Use the room left by the
/// actual search pane, including a dragged width and any open side panel.
#[derive(Clone, Copy)]
pub(super) enum Layout {
    Tabs(Pixels),
    Stacked(Pixels),
    Beside(Writing),
}

#[derive(Clone, Copy)]
pub(super) struct Writing {
    width: Pixels,
    rows: usize,
}

impl Layout {
    pub(super) fn new(content: Pixels, search: Pixels, window: &Window) -> Self {
        if content < NARROW {
            return Self::Tabs(content);
        }
        let room = content - search - S - SCROLL_BAR_WIDTH;
        let columns = room - XXL;
        if columns >= READER_MEASURE + PANEL_MIN_WIDTH {
            let writing = (columns * 0.45)
                .min(columns - READER_MEASURE)
                .min(FORM_WIDTH);
            // Keep roughly a quarter of the window available for notes on tall screens.
            let rows = (window.viewport_size().height / Type::Prose.line_px() / 4.0) as usize;
            Self::Beside(Writing {
                width: writing,
                rows: rows.max(10),
            })
        } else {
            Self::Stacked(room)
        }
    }

    pub(super) fn writing(self) -> Option<Writing> {
        match self {
            Self::Beside(writing) => Some(writing),
            _ => None,
        }
    }

    pub(super) fn header(
        self,
        back: Div,
        name: kit::TextField,
        state: Div,
        actions: impl IntoElement,
    ) -> Div {
        let width = match self {
            Self::Beside(_) => READER_MEASURE,
            Self::Stacked(width) | Self::Tabs(width) => width,
        };
        let title = kit::wrapping_row()
            .gap_x(L)
            .gap_y(XS)
            .child(
                div()
                    .flex_1()
                    .min_w(px(crate::design::save_row::NAME_LEAST))
                    .max_w(width)
                    .child(name),
            )
            .child(state);
        let head = kit::v_flex().gap(XS).pb(S);
        let toolbar = kit::wrapping_row().gap_y(XS).child(back);
        if matches!(self, Self::Beside(_)) {
            head.child(
                toolbar
                    .gap_x(L)
                    .child(title.flex_1().min_w_0())
                    .child(actions),
            )
        } else {
            head.child(toolbar.justify_between().gap_x(S).child(actions))
                .child(title)
        }
    }
}

pub(super) fn panes(roster: AnyElement, search: impl IntoElement) -> AnyElement {
    kit::flex_row()
        .size_full()
        .child(div().flex_1().min_w_0().h_full().pr(S).child(roster))
        .child(search)
        .into_any_element()
}

pub(super) fn search_pane(side: impl IntoElement) -> Div {
    div()
        .size_full()
        .border_l(HAIRLINE_WIDTH)
        .border_color(colors().hairline)
        .pl(M - HAIRLINE_WIDTH)
        .child(side)
}

/// Keep the roster next to search. Both columns share a scroll pane, and anonymous containers keep
/// the text editors' identities when the notes move under the roster.
impl Writing {
    pub(super) fn columns(self, writing: Div, list: Div) -> Div {
        kit::flex_row()
            .w_full()
            .child(
                writing
                    .w(self.width + L)
                    .flex_none()
                    .border_r(HAIRLINE_WIDTH)
                    .border_color(colors().hairline)
                    .pr(L - HAIRLINE_WIDTH),
            )
            .child(kit::target(
                list.flex_1().min_w_0().max_w(LIST_MEASURE).ml(L),
                "Roster column",
            ))
    }
}

pub(super) fn notes_field(
    label: &'static str,
    editor: kit::NoteEditor,
    writing: Option<Writing>,
) -> Div {
    if let Some(writing) = writing {
        kit::v_flex()
            .child(section_title(label))
            .child(editor.rows(writing.rows))
    } else {
        kit::field(label, None, None, editor).mt(M)
    }
}

/// The writing and search headings share a baseline, with or without New creature.
fn section_title(label: &'static str) -> Div {
    kit::h_flex()
        .min_h(Density::Read.control())
        .child(kit::text(Type::Section, colors().text, label))
}

/// A button's width in its wider form, as the head measures it.
pub(super) fn button_width(window: &mut Window, words: &str) -> Pixels {
    kit::measure::width(window, Type::Strong, words) + M * 2.0 + px(2.0)
}

/// The toolbar, title with save state, and any note about the run.
fn head(
    root: &SplatRoot,
    view: &EditorView,
    layout: Layout,
    focus: bool,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let c = colors();
    let back = back_line(
        "encounter-back",
        view.back.word,
        view.back.name,
        view.back.held,
        on_page(cx, |page, ctx, active, campaigns| {
            page.editor_head_act(ctx, active, campaigns.modules(), HeadAct::Back);
        }),
    );
    let save = super::common::save_button(root, SaveTarget::Encounter, view.save_primary)
        .blocked(view.save_blocked.clone())
        .on_click(on_page(cx, |page, ctx, active, campaigns| {
            page.editor_head_act(ctx, active, campaigns.modules(), HeadAct::Save);
        }));
    let start = kit::Button::primary_when(
        view.start_primary && super::save_target(root) != Some(SaveTarget::Creature),
        "encounter-start",
        view.start_word,
    )
    .icon(icons::RUN)
    .reserve_label(view.start_reserve)
    .blocked(view.start_blocked.clone())
    .hint(view.start_hint)
    .on_click(on_page(cx, |page, ctx, active, campaigns| {
        let save = page.encounter_dirty();
        page.editor_head_act(ctx, active, campaigns.modules(), HeadAct::Start { save });
    }));
    let mut actions = kit::wrapping_row().items_center().gap(S).child(save);
    if view.run_open {
        actions = actions.child(
            reason(splat_encounters_ui::encounters::BLOCKED_BY_RUN)
                .whitespace_nowrap()
                .mr(S),
        );
    }
    if let Some(key) = view.replace_missing.clone() {
        actions = actions.child(
            kit::Button::secondary("encounter-replace-missing", "Replace missing creature")
                .on_click(kit::clicked(cx, move |root| {
                    root.app.encounters.show_narrow_pane(
                        splat_encounters_ui::encounters::model::NarrowPane::Roster,
                    );
                    root.app.encounters.close_form();
                    super::common::toggle_row(root, &key);
                })),
        );
    }
    actions = actions.child(start);
    if let Some(blocked) = view.start_another.clone() {
        let label = if root.app.encounters.encounter_dirty() {
            "Save and start another fight"
        } else {
            "Start another fight"
        };
        actions = actions.child(
            kit::Button::quiet("encounter-start-another", label)
                .reserve_label("Save and start another fight")
                .blocked(blocked)
                .on_click(on_page(cx, |page, ctx, active, campaigns| {
                    let save = page.encounter_dirty();
                    page.editor_head_act(
                        ctx,
                        active,
                        campaigns.modules(),
                        HeadAct::StartAnother { save },
                    );
                })),
        );
    }
    let name = kit::TextField::new(
        ElementId::Name(format!("encounter-name:{}", view.draft).into()),
        view.name.clone(),
    )
    .name("Encounter name")
    .placeholder("Encounter name")
    .text_type(Type::Title)
    .focus_selected(focus)
    .on_change(kit::on_edit(cx, |root, words: &str| {
        root.app.encounters.edit_draft(|draft| draft.name(words));
    }))
    .on_enter(on_key(cx, |root: &mut SplatRoot| {
        super::filter::reset(root);
        root.app.encounters.ask_focus_search();
    }));

    let mut row = super::common::editor_state(root, &view.state, cx);
    if let Some(blocked) = view.discard {
        row = row.child(
            kit::Button::quiet("encounter-discard", "Discard")
                .density(Density::Read)
                .blocked(blocked)
                .on_click(on_page(cx, |page, ctx, active, campaigns| {
                    page.editor_head_act(ctx, active, campaigns.modules(), HeadAct::Discard);
                })),
        );
    }
    if let Some(state) = &view.run_state {
        row = row
            .child(div().flex_1())
            .child(kit::status(&kit::Status::new(
                icons::RUN,
                state.clone(),
                c.muted,
            )));
    }
    layout
        .header(back, name, row, actions)
        .children(view.unfinished_note.map(reason))
}

pub(super) const PARTY_OPEN: Slot<bool> = Slot::new("encounter_party_open");

/// Keep the saved order, including a party row moved between two creatures. A fault or a
/// change to a party member stays visible even while the party is folded.
fn party_label(rows: &[&RosterRow]) -> String {
    let mut words = format!(
        "Party · {}",
        crate::design::count(rows.len(), "member", "members")
    );
    if let Some(levels) = rows.iter().map(|row| row.level).collect::<Option<Vec<_>>>()
        && let (Some(low), Some(high)) = (levels.iter().min(), levels.iter().max())
    {
        words.push_str(&if low == high {
            format!(" · Level {low}")
        } else {
            format!(" · Levels {low}–{high}")
        });
    }
    words
}

fn composition(roster: &RosterView, heading_shown: bool) -> Div {
    let c = colors();
    let mut cost = kit::wrapping_row().items_baseline().gap_x(XS);
    if heading_shown {
        for (at, (words, word)) in roster.difficulty.iter().enumerate() {
            let ty = if at == 0 && !roster.unknown_xp {
                Type::NumeralLarge
            } else if *word {
                Type::Heading
            } else {
                Type::Small
            };
            cost = cost.child(kit::text(
                ty,
                if at == 0 || *word { c.text } else { c.muted },
                words.clone(),
            ));
        }
    }
    let others = roster.rows.iter().filter(|row| !row.party());
    let count = others.clone().map(|row| row.count as usize).sum();
    let label = if others.clone().all(|row| row.side == "enemies") {
        "Enemies"
    } else {
        "Other participants"
    };
    kit::v_flex()
        .child(super::common::composition_heading(label, count, cost))
        .children(
            roster
                .budgets
                .as_ref()
                .filter(|_| roster.difficulty.iter().any(|(_, rated)| *rated))
                .map(|words| reason(words.clone()).pb(XS)),
        )
        .child(kit::rule())
}

/// The roster column, with one independent count and one form per saved row.
fn roster_column(
    root: &mut SplatRoot,
    view: &EditorView,
    roster: &RosterView,
    owned: Option<splat_encounters_ui::encounters::model::OwnedGroups>,
    (layout, loot): (Layout, Div),
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let c = colors();
    let mut column = kit::v_flex().w_full();
    let party: Vec<_> = roster
        .rows
        .iter()
        .filter(|row| row.party() && !row.extra_character)
        .collect();
    let state = &root.pages.encounters;
    if let Some(key) = state.focus_row.as_ref().or(state.added_row.as_ref())
        && roster.rows.iter().any(|row| row.key == *key && row.party())
    {
        root.ctx.set(PARTY_OPEN, true);
    }
    let open = root.ctx.get(PARTY_OPEN).unwrap_or_default();
    let pending = super::common::pending(root);
    if !party.is_empty() {
        let label = party_label(&party);
        column = column.child(
            kit::h_flex().pl(crate::gui::theme::ICON_SLOT + S).child(
                kit::Button::quiet("roster-party", label.clone())
                    .line_start()
                    .icon(if open {
                        icons::DOWN
                    } else {
                        icons::phosphor::CARET_RIGHT
                    })
                    .name(format!(
                        "{} {label}",
                        if open { "Collapse" } else { "Expand" }
                    ))
                    .on_click(kit::clicked(cx, move |root| {
                        root.ctx.set(PARTY_OPEN, !open);
                    })),
            ),
        );
    }
    // Let facts fill the remaining width. Only the aligned action needs measuring.
    let key = roster_columns_key(&roster.rows);
    let action = match root.pages.encounters.roster_columns {
        Some((kept, action)) if kept == key => action,
        _ => {
            let width = measure_roster_actions(window, &roster.rows);
            root.pages.encounters.roster_columns = Some((key, width));
            width
        }
    };
    let mut heading = Some(composition(roster, !matches!(layout, Layout::Tabs(_))));
    for row in &roster.rows {
        if !row.party() {
            column = column.children(heading.take());
        } else if !open
            && row.missing.is_none()
            && row.faults_before.is_empty()
            && row.changed.is_none()
            && !pending.as_ref().is_some_and(
                |(target, _, _)| matches!(target, Some(ChangesOf::Row(key)) if *key == row.key),
            )
            && !row.open
        {
            continue;
        }
        column = column.child(roster_row(root, view, row, action, window, cx));
    }
    if let Some(heading) = heading {
        column = column
            .child(heading)
            .child(reason("Add a creature or a saved group to the roster.").py(S));
    }
    for fault in &roster.faults_after {
        column = column.child(kit::Message::new(kit::Tone::Warning, fault.clone()).small());
    }
    let notes = super::common::notes(
        root,
        &roster.notes,
        "Read-aloud and notes",
        "What you read to the table, then your tactics. The run shows this before the first turn.",
        window,
        cx,
    )
    .rows(3);
    let notes = notes_field("Read-aloud and notes", notes, layout.writing());
    let mut options = kit::v_flex().child(kit::group_heading("Fight options", 0, false));
    if let Some(sync) = &roster.sync {
        options = options.child(
            kit::Checkbox::new("encounter-sync", "Sync party with D&D Beyond", sync.on)
                .hint(sync.help)
                .on_click(kit::clicked(cx, |root| {
                    root.app.encounters.edit_draft(|draft| draft.toggle_sync());
                })),
        );
        if let Some(line) = &sync.line {
            let mut line_row = kit::flex_row()
                .flex_wrap()
                .items_baseline()
                .gap(S)
                .child(kit::text(Type::Small, c.text, line.clone()));
            if sync.connect {
                line_row = line_row.child(
                    kit::Link::new("encounter-connect", "Open Settings")
                        .small()
                        .on_click(kit::clicked(cx, |root| {
                            root.ctx.set(crate::requests::OPEN_ACCOUNT_SETTINGS, true);
                        })),
                );
            }
            options = options.child(line_row);
        }
    }
    options = options.child(
        kit::Checkbox::new(
            "encounter-repeatable",
            "Keep in Ready when played",
            roster.repeatable,
        )
        .hint("Keep this encounter ready for another fight. History keeps each fight.")
        .on_click(kit::clicked(cx, |root| {
            root.app
                .encounters
                .edit_draft(|draft| draft.toggle_repeatable());
        })),
    );
    let groups = owned.map(|owned| owned_groups(root, owned, window, cx));
    super::common::reveal_drawn(root);
    match layout {
        Layout::Beside(writing) => writing.columns(
            kit::v_flex().child(notes).child(options),
            column.children(groups).child(loot),
        ),
        _ => column
            .children(groups)
            .child(loot)
            .child(notes)
            .child(options),
    }
}

/// The encounter's loot (`loot_field`): its heading, then the loot list, or why the note's
/// Loot section stays in the notes.
fn loot_block(
    root: &SplatRoot,
    key: String,
    roster: &RosterView,
    beside: bool,
    cx: &mut Context<SplatRoot>,
) -> loot::LootList {
    if !roster.loot.owned {
        let block = kit::v_flex().child(kit::group_heading("Loot", roster.loot.lines.len(), false));
        return loot::LootList { rows: block.child(reason(
            "The Loot section of this note has more than a list. Edit it in Read-aloud and notes.",
        )), picker: None, receipt: None };
    }
    let list = loot::list(
        root,
        key,
        "the encounter".to_owned(),
        roster.loot.lines.clone(),
        LootOwner::Encounter,
        beside,
        cx,
    );
    loot::LootList {
        rows: list.rows.pt(L),
        ..list
    }
}

/// Groups for this encounter (`groups::of_encounter`): each in a card of its own with its name,
/// `Add here` and its `⋯` (Move to another encounter…, Make available to any encounter, Delete group), and its
/// fields; then `New group for this encounter`.
fn owned_groups(
    root: &mut SplatRoot,
    owned: splat_encounters_ui::encounters::model::OwnedGroups,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let c = colors();
    let mut block = kit::v_flex().child(kit::group_heading(
        "Groups for this encounter",
        owned.count,
        false,
    ));
    if !owned.cards.is_empty() {
        block = block.child(kit::gap(XS));
    }
    let moving = owned.cards.len() - owned.count;
    for (position, card) in owned.cards.into_iter().enumerate() {
        if position == owned.count {
            block = block.child(kit::group_heading("Moving on save", moving, false));
        }
        let index = card.index;
        let at = GroupAt::Owned(index);
        // Move to: the card's own Belongs to picker, which searches the campaign's encounters
        // by their index; nothing is listed here.
        let belongs = super::group::belongs_picker(at, card.fields.id);
        let mut items = vec![kit::MenuItem::new("Move to another encounter…").on_click(
            move |_, window, cx| {
                kit::picker::open(belongs.clone(), window, cx);
            },
        )];
        items.push(
            kit::MenuItem::new("Make available to any encounter").on_click(owned_act(
                cx,
                index,
                OwnedAct::Move(None),
            )),
        );
        items.push(
            kit::MenuItem::new("Delete group")
                .rule_before()
                .removal()
                .on_click(owned_act(cx, index, OwnedAct::Delete)),
        );
        let adding = card.adding;
        let name = kit::TextField::new(
            ElementId::Name(format!("owned-group-name:{}", card.fields.id).into()),
            card.name.clone(),
        )
        .name(format!("Group name: {}", card.name))
        .text_type(Type::Heading)
        .focus_selected(card.focus)
        .on_change(kit::on_edit(cx, move |root, words: &str| {
            root.app
                .encounters
                .owned_act(index, OwnedAct::Name(words.to_owned()));
        }));
        let top = kit::h_flex()
            .gap(S)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .max_w(crate::gui::theme::FORM_WIDTH)
                    .child(name),
            )
            .child(
                kit::Button::quiet(
                    ElementId::Name(format!("owned-group-add:{}", card.fields.id).into()),
                    "Add here",
                )
                .icon(if adding { icons::OK } else { icons::ADD })
                .density(Density::Read)
                .selected(adding)
                .name(format!("Add creatures to {}", card.name))
                .on_click(kit::clicked(cx, move |root| {
                    super::filter::reset(root);
                    root.app.encounters.owned_act(index, OwnedAct::AddHere);
                })),
            )
            .child(row_menu(
                ElementId::Name(format!("owned-group-menu:{}", card.fields.id).into()),
                &card.name,
                items,
            ));
        let fields = super::group::fields(root, at, &card.fields, None, window, cx);
        block = block
            .child(
                kit::v_flex()
                    .gap(XS)
                    .p(S + crate::gui::theme::FOCUS_WIDTH
                        - if adding {
                            crate::gui::theme::FOCUS_WIDTH
                        } else {
                            HAIRLINE_WIDTH
                        })
                    .rounded(crate::gui::theme::RADIUS_CONTROL)
                    .border(if adding {
                        crate::gui::theme::FOCUS_WIDTH
                    } else {
                        HAIRLINE_WIDTH
                    })
                    .border_color(if adding { c.accent } else { c.rule })
                    .child(top)
                    .child(fields)
                    .when(card.focus, |card| {
                        card.child(kit::reveal::reveal(kit::reveal::Align::Top))
                    }),
            )
            .child(kit::gap(S));
    }
    block.child(
        div().flex().child(
            kit::Button::secondary("owned-group-new", "New group for this encounter")
                .icon(icons::ADD)
                .density(Density::Read)
                .hint("Save the group with this encounter. Add it during the fight.")
                .on_click(kit::clicked(cx, |root| {
                    super::filter::reset(root);
                    root.app.encounters.new_owned_group();
                })),
        ),
    )
}

fn owned_act(
    cx: &mut Context<SplatRoot>,
    index: usize,
    act: OwnedAct,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    cx.listener(move |root: &mut SplatRoot, _, _, cx| {
        root.app.encounters.owned_act(index, act.clone());
        cx.notify();
    })
}

#[cfg(test)]
thread_local! {
    /// How many times the roster's columns were measured (a test of `roster_columns`).
    pub(super) static COLUMNS_MEASURED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Reuse the measured action width while the same rows have the same actions.
fn roster_columns_key(rows: &[RosterRow]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    for row in rows {
        (
            &row.key,
            row.edit_word,
            row.repair.as_ref().map(|(label, _)| *label),
        )
            .hash(&mut hash);
    }
    hash.finish()
}

fn measure_roster_actions(window: &Window, rows: &[RosterRow]) -> Pixels {
    #[cfg(test)]
    COLUMNS_MEASURED.with(|made| made.set(made.get() + 1));
    // Every row reserves the widest action's slot, its action at the slot's end, so each ⋯
    // stands at one x: `Edit` and `Replace…` end together.
    rows.iter()
        .map(|row| {
            let words = row
                .repair
                .as_ref()
                .map_or(row.edit_word, |(label, _)| *label);
            kit::measure::width(window, Type::Strong, words) + S * 2.0
        })
        .fold(px(0.0), Pixels::max)
}

/// A row's facts as drawn: its name line, or its second line (its parts with their dots, the
/// fault's mark before its words, Bloodied's mark, `XP not known · Set CR` with its mark, the
/// change's mark and words).
#[cfg(test)]
pub(super) fn facts_width(window: &Window, row: &RosterRow) -> Pixels {
    // An icon glyph in the words (the side's mark) is drawn by the icon font: it is measured
    // in it, the words around it in the text font.
    let small = |words: &str| {
        let icon_glyph = |c: char| ('\u{E000}'..='\u{F8FF}').contains(&c);
        let mut width = px(0.0);
        let mut run = String::new();
        let mut in_icon = false;
        let mut flush = |run: &mut String, icon: bool| {
            if !run.is_empty() {
                width += if icon {
                    kit::measure::icon_width(window, Type::Small, run)
                } else {
                    kit::measure::width(window, Type::Small, run)
                };
                run.clear();
            }
        };
        for c in words.chars() {
            if icon_glyph(c) != in_icon {
                flush(&mut run, in_icon);
                in_icon = icon_glyph(c);
            }
            run.push(c);
        }
        flush(&mut run, in_icon);
        width
    };
    let icon = |glyph: &str| kit::measure::icon_width(window, Type::Small, glyph) + XS;
    let name = kit::measure::width(window, Type::Strong, &row.title());
    // Each part as it is drawn: its words, a dot between two, Bloodied's mark.
    let mut line = px(0.0);
    for (at, (words, _, bloodied)) in row.parts.iter().enumerate() {
        if at > 0 {
            line += small(" · ");
        }
        line += small(words);
        if *bloodied {
            line += icon(icons::BLOODIED);
        }
    }
    if let Some((glyph, ..)) = &row.missing {
        line += icon(glyph);
    }
    if row.set_cr.is_some() {
        line += small(" · ") + icon(icons::WARN) + small("XP not known · Set CR");
    }
    if let Some(word) = &row.changed {
        line += small(" · ") + icon(icons::CHANGED) + small(word);
    }
    let count = if row.party() || row.missing.is_some() {
        px(0.0)
    } else {
        kit::stepper::MIN_WELL + Density::Read.control() * 2.0 + XS + S
    };
    name.max(line) + count + px(1.0)
}

/// One roster row: its name and second line, Edit and its menu, and while open its fields and
/// its Changes, or a missing creature's replacement picker.
fn roster_row(
    root: &mut SplatRoot,
    view: &EditorView,
    row: &RosterRow,
    action_slot: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let key = row.key.clone();
    let mut block = kit::v_flex();
    for fault in &row.faults_before {
        block = block.child(kit::Message::new(kit::Tone::Warning, fault.clone()).small());
    }
    let mut line = kit::flex_row()
        .flex_wrap()
        .items_baseline()
        .min_w_0()
        .ty(Type::Small)
        .text_color(c.muted);
    let fault_at = row
        .missing
        .as_ref()
        .map(|_| row.parts.len().saturating_sub(1));
    for (at, (words, color, bloodied)) in row.parts.iter().enumerate() {
        let mut part_line = kit::flex_row().items_baseline().min_w_0();
        // A missing creature's fault: its mark before its words (`⚠ Not found. …`).
        if let (Some(fault), Some((icon, fault_color, _))) = (fault_at, &row.missing)
            && fault == at
        {
            part_line =
                part_line.child(small_icon(icon, crate::gui::theme::color(*fault_color)).mr(XS));
        }
        if *bloodied {
            part_line = part_line.child(kit::status(&kit::Status::new(
                icons::BLOODIED,
                words.clone(),
                c.hp.bloodied,
            )));
        } else {
            let part = div().text_color(crate::gui::theme::color(*color));
            #[cfg(test)]
            let part = kit::shown_text(part, words);
            part_line = part_line.child(part.child(words.clone()));
        }
        if at + 1 < row.parts.len() || row.set_cr.is_some() || row.changed.is_some() {
            part_line = part_line.child(div().child(" · ").flex_none());
        }
        line = line.child(part_line);
    }
    if let Some(hint) = &row.set_cr {
        // "XP not known" with the control that fixes it, in its place on the row: one part, so
        // a wrap never parts the mark from its words.
        let index = row.index;
        line = line.child(
            kit::flex_row()
                .items_baseline()
                .whitespace_nowrap()
                .child(small_icon(icons::WARN, c.result.warning).mr(XS))
                .child(div().text_color(c.result.warning).child("XP not known"))
                .child(div().child(" · "))
                .child(
                    kit::Link::new(
                        ElementId::Name(format!("roster-set-cr:{key}").into()),
                        "Set CR",
                    )
                    .small()
                    .name(format!("Set the CR of {}", row.name))
                    .hint(hint.clone())
                    .on_click(on_page(cx, move |page, _, active, _| {
                        page.set_cr(index, active)
                    })),
                ),
        );
    }
    if let Some(word) = &row.changed {
        let open = key.clone();
        line = line
            .child(small_icon(icons::CHANGED, c.muted).mr(XS))
            .child(
                kit::Link::new(
                    ElementId::Name(format!("roster-change:{key}").into()),
                    word.clone(),
                )
                .small()
                .on_click(kit::clicked(cx, move |root| {
                    super::common::toggle_row(root, &open);
                })),
            );
    }
    let description = kit::v_flex()
        .flex_1()
        .min_w_0()
        .child(kit::text::one_line(Type::Strong, c.text, row.title()))
        .child(line);
    let facts = kit::h_flex()
        .flex_1()
        .min_w_0()
        .gap(S)
        .when(!row.party() && (row.can_repeat || row.count > 1), |facts| {
            let count_key = row.key.clone();
            facts.child(super::common::count_stepper(
                ElementId::Name(format!("roster-count:{key}").into()),
                &row.name,
                row.count,
                cx,
                move |root, number| {
                    root.app
                        .encounters
                        .edit_draft(|draft| draft.count(&count_key, number))
                },
            ))
        })
        .child(description);
    let index = row.index;
    let mut items = vec![
        kit::MenuItem::new("Edit").on_click({
            let key = key.clone();
            cx.listener(move |root: &mut SplatRoot, _, _, cx| {
                super::common::toggle_row(root, &key);
                cx.notify();
            })
        }),
        kit::key_list::move_at_edge(true, row.first).on_click(roster_act(cx, RosterAct::Up(index))),
        kit::key_list::move_at_edge(false, row.last)
            .on_click(roster_act(cx, RosterAct::Down(index))),
    ];
    if row.can_repeat {
        items.push(
            kit::MenuItem::new("Duplicate").on_click(roster_act(cx, RosterAct::Duplicate(index))),
        );
    }
    if let Some(label) = row.make_yours {
        items.push(
            kit::MenuItem::new(label).on_click(on_page(cx, move |page, _, active, _| {
                page.make_yours(index, active)
            })),
        );
    }
    items.push(
        kit::MenuItem::new("Remove")
            .removal()
            .on_click(roster_act(cx, RosterAct::Remove(index))),
    );
    let action: AnyElement = match &row.repair {
        Some((label, path)) => {
            let repair = crate::requests::LibraryRepair::file(path.clone());
            kit::Button::quiet(
                ElementId::Name(format!("roster-repair:{key}").into()),
                *label,
            )
            .density(Density::Read)
            .on_click(kit::clicked(cx, move |root| {
                root.ctx
                    .set(crate::requests::OPEN_LIBRARY_REPAIR, repair.clone());
            }))
            .into_any_element()
        }
        None => {
            let toggle = key.clone();
            super::common::edit_button(
                root,
                ElementId::Name(format!("roster-edit:{key}").into()),
                &key,
                row.edit_word,
                row.open,
                window,
                cx,
            )
            .name(format!(
                "{} {}",
                if row.open {
                    "Done editing"
                } else {
                    row.edit_word
                },
                row.name
            ))
            .on_click(kit::clicked(cx, move |root| {
                super::common::toggle_row(root, &toggle);
            }))
            .into_any_element()
        }
    };
    block = block.child(
        kit::h_flex()
            .gap(L)
            .min_h(Density::Scan.row())
            .py(XS)
            .child(kit::target(
                facts,
                format!("Facts of row {}", row.index + 1),
            ))
            .child(
                kit::flex_row()
                    .flex_none()
                    .items_center()
                    .gap(S)
                    .child(
                        kit::flex_row()
                            .justify_end()
                            .min_w(action_slot)
                            .child(action),
                    )
                    .child(row_menu(
                        ElementId::Name(format!("roster-menu:{key}").into()),
                        &row.name,
                        items,
                    )),
            ),
    );
    let this = ChangesOf::Row(key.clone());
    if let Some(form) = &row.form {
        let mut fields = kit::v_flex().child(row_form(root, view, row, form, cx));
        if let Some(changes) = root.app.encounters.changes_form(&this) {
            fields = fields.child(changes::form(
                root,
                this.clone(),
                changes,
                Some(starting_values(&key, form, cx)),
                cx,
            ));
        }
        block = block.child(fields);
    } else if row.open && row.missing.is_some() && row.repair.is_none() {
        let count = root.app.encounters.missing_rows(&key);
        let replaced = key.clone();
        let picker = changes::replacement(
            root,
            &key,
            count,
            &row.name,
            move |root: &mut SplatRoot, creature, all| {
                root.app.encounters.replace_row(&replaced, creature, all);
                root.pages.encounters.replacing.remove(&replaced);
            },
            cx,
        );
        block = block.child(super::common::revealed_form(root, &this, picker));
    }
    let block = super::common::row_block(
        root,
        block.child(kit::rule()),
        &key,
        this.clone(),
        index,
        row.open,
        cx,
    );
    if row.form.is_some() {
        super::common::revealed_form(root, &this, block)
    } else {
        block
    }
}

/// An open row's fields: its side, its initiative group, its starting values.
fn row_form(
    root: &mut SplatRoot,
    view: &EditorView,
    row: &RosterRow,
    form: &splat_encounters_ui::encounters::model::RowForm,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let key = row.key.clone();
    let side_key = key.clone();
    let side_row =
        kit::h_flex()
            .gap(S)
            .child(changes::label("Side"))
            .child(super::common::side_choice(
                root,
                (format!("roster-side:{key}"), "Side"),
                &form.side,
                &form.sides,
                move |root: &mut SplatRoot, side: &str| {
                    root.app
                        .encounters
                        .edit_draft(|draft| draft.side(&side_key, side));
                },
                cx,
            ));
    let group_key = key.clone();
    let values = kit::wrapping_row()
        .gap(S)
        .child(changes::label("Initiative group"))
        .child(
            kit::TextField::new(
                ElementId::Name(format!("roster-group:{}:{key}", view.draft).into()),
                form.group.clone(),
            )
            .name("Initiative group (optional)")
            .placeholder("Optional")
            .width(px(120.0))
            .on_change(kit::on_edit(cx, move |root, words: &str| {
                root.app
                    .encounters
                    .edit_draft(|draft| draft.initiative_group(&group_key, words));
            })),
        );
    kit::v_flex()
        .gap(XS)
        .pb(S)
        .child(side_row)
        .children(super::common::hostility(
            root,
            format!("roster-side:{key}"),
            None,
            &form.side,
            cx,
        ))
        .child(values)
}

fn starting_values(
    key: &str,
    form: &splat_encounters_ui::encounters::model::RowForm,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let key = key.to_owned();
    let mut values = kit::v_flex().gap(XS);
    for (field, label, value) in form.values.iter().copied() {
        let toggle_key = key.clone();
        let mut pair = kit::h_flex().gap(S).child(
            div().w(px(120.0)).flex_none().child(
                kit::Checkbox::new(
                    ElementId::Name(format!("roster-value:{field}:{key}").into()),
                    label,
                    value.is_some(),
                )
                .on_click(kit::clicked(cx, move |root| {
                    let next = if value.is_some() { None } else { Some(0) };
                    root.app
                        .encounters
                        .edit_draft(|draft| draft.value(&toggle_key, field, next));
                })),
            ),
        );
        if let Some(value) = value {
            let value_key = key.clone();
            // The shared stepper (0 and up): the well keeps the DM's words while they type.
            pair = pair.child(
                kit::Stepper::new(
                    ElementId::Name(format!("roster-number:{field}:{key}").into()),
                    label,
                    value,
                    0..=i64::MAX,
                )
                .well(px(64.0))
                .on_change(kit::on_edit(cx, move |root, number: &i64| {
                    root.app
                        .encounters
                        .edit_draft(|draft| draft.value(&value_key, field, Some(*number)));
                })),
            );
        }
        values = values.child(pair);
    }
    values.child(kit::help(form.help))
}

/// A handler with no event (Enter in a field) that changes the root and draws again.
pub(super) fn on_key(
    cx: &mut Context<SplatRoot>,
    act: impl Fn(&mut SplatRoot) + 'static,
) -> impl Fn(&mut Window, &mut gpui::App) + 'static {
    let root = cx.entity().downgrade();
    move |_, cx| {
        let _ = root.update(cx, |root, cx| {
            act(root);
            cx.notify();
        });
    }
}

fn roster_act(
    cx: &mut Context<SplatRoot>,
    act: RosterAct,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    cx.listener(move |root: &mut SplatRoot, _, _, cx| {
        root.app.encounters.roster_act(act);
        cx.notify();
    })
}

/// Add participants' head: its heading, the party's line, the target and the search.
pub(super) fn add_head(
    add: &AddView,
    (unused, repairs): Offers<'_>,
    choices: Option<&super::filter::Choices>,
    (focus, summary): (bool, Option<&str>),
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let c = colors();
    let group = matches!(add.party, PartyButton::None);
    let mut head = kit::v_flex().gap(XS);
    if let Some(target) = &add.adding_to {
        let mut menu = kit::MenuButton::new(
            "add-destination",
            kit::Button::secondary("add-destination-button", format!("Adding to {target}"))
                .density(Density::Read)
                .fit()
                .icon_after(icons::DOWN)
                .name("Choose where to add creatures"),
        )
        .item(
            kit::MenuItem::new("Starting roster")
                .checked(!add.targets.iter().any(|(_, _, selected)| *selected))
                .on_click(kit::clicked(cx, |root| {
                    root.app.encounters.choose_destination(None)
                })),
        );
        for (id, name, selected) in &add.targets {
            let id = *id;
            menu = menu.item(
                kit::MenuItem::keyed(id.to_string(), name.clone())
                    .checked(*selected)
                    .on_click(kit::clicked(cx, move |root| {
                        root.app.encounters.choose_destination(Some(id))
                    })),
            );
        }
        head = head.child(kit::h_flex().child(menu));
    }
    let name = if group {
        "Find a creature"
    } else {
        "Find a creature or party member"
    };
    head = head.child(search(add, choices, focus, name, window, cx));
    if let Some(summary) = summary.filter(|summary| !summary.is_empty()) {
        head = head.child(kit::WithTooltip::with_tooltip(
            kit::text::one_line(Type::Small, c.muted, summary.to_owned())
                .id("group-member-summary"),
            summary.to_owned(),
        ));
    }
    for (at, repair) in repairs.iter().enumerate() {
        head = head.child(duplicate_repair(at, repair, cx));
    }
    if add.close_names {
        head = head.child(kit::secondary_text(crate::library::model::CLOSE_NAMES));
    }
    for (at, unused) in unused.iter().enumerate() {
        let (package, entry) = (unused.package, unused.entry);
        head = head.child(
            kit::flex_row()
                .flex_wrap()
                .items_baseline()
                .gap(S)
                // The words wrap at the column's edge; they never run past it.
                .child(kit::secondary_text(unused.words.clone()).min_w_0())
                .child(
                    kit::Link::new(ElementId::Name(format!("use-it:{at}").into()), "Use it")
                        .small()
                        .name(format!("Use it: {}", unused.words))
                        .on_click(kit::clicked(cx, move |root| {
                            root.ctx
                                .set(crate::requests::USE_PACKAGE_ENTRY, (package, entry));
                        })),
                ),
        );
    }
    head
}

/// A copied note the search found (`duplicate_creature_results`): the warning, then each
/// file's repair, a framed button with what it leaves under it. A press gives the file an
/// identity of its own; the editor's footer keeps the result with its Undo.
fn duplicate_repair(at: usize, repair: &DuplicateRepair, cx: &mut Context<SplatRoot>) -> Div {
    let mut files = kit::v_flex().gap(XS);
    for (position, (path, words, help)) in repair.files.iter().enumerate() {
        let path = path.clone();
        files = files.child(
            kit::v_flex()
                .items_start()
                .gap(XS)
                .child(
                    kit::Button::secondary(
                        ElementId::Name(format!("separate-copy:{at}:{position}").into()),
                        words.clone(),
                    )
                    .density(Density::Read)
                    .on_click(kit::clicked(cx, move |root| {
                        let ctx = root.ctx.clone();
                        root.app.encounters.separate_copy(&ctx, &path);
                    })),
                )
                .children(help.clone().map(kit::help)),
        );
    }
    div().child(
        kit::Message::new(kit::Tone::Warning, repair.warning.clone())
            .small()
            .detail(files),
    )
}

/// The search field and the filter's words.
pub(super) fn search(
    add: &AddView,
    choices: Option<&super::filter::Choices>,
    focus: bool,
    name: &'static str,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let results = add.results.clone();
    let (close_names, roster) = (add.close_names, add.roster);
    let keys = result_keys(add);
    let field = kit::TextField::search_for(
        "encounter-search",
        add.search.clone(),
        name,
        "Find a creature by name or detail…",
        cx,
        |root: &mut SplatRoot, words| {
            root.app.encounters.set_search(words);
            root.pages.encounters.results.reset();
        },
    )
    .focus_selected(focus)
    .on_enter(on_key(cx, move |root| {
        root.app
            .encounters
            .add_best_match(roster, &results, close_names);
    }));
    let field = keys.field(
        field.clearable("encounter-search-clear", "Clear creature search"),
        cx,
    );
    let sorts = [ResultSort::Name, ResultSort::Cr, ResultSort::Recent];
    let sort = kit::Segmented::new(
        "encounter-result-sort",
        ["Name", "CR", "Recent"],
        sorts.iter().position(|sort| *sort == add.sort).unwrap_or(0),
    )
    .small()
    .on_select(kit::on_edit(cx, move |root, at: &usize| {
        root.app.encounters.set_result_sort(sorts[*at]);
        root.pages.encounters.results.reset();
    }));
    kit::v_flex().gap(XS).child(field).child(
        kit::flex_row()
            .items_start()
            .gap(S)
            .child(div().flex_1().min_w_0().child(super::filter::bar(
                &add.filter,
                choices,
                window,
                cx,
            )))
            .child(sort),
    )
}

/// Align Add at the right edge. Wrap below the facts when both cannot fit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ResultColumns {
    /// Space up to the action column, or the whole room when the actions wrap.
    pub facts: Pixels,
    /// Whether each row's action is on a line of its own under its facts.
    pub wrapped: bool,
}

/// Each stat cell's width in `Small`: its widest value (`CR 1/8`, `XP 10,000`, `HP 999`, `AC 25`)
/// and the gap after it, `M` after the challenge rating and `S` after the others
/// (`detail_columns`).
const STAT_CELLS: [(&str, Pixels); 4] = [
    ("CR ", px(49.0)),
    ("XP ", px(64.0)),
    ("HP ", px(49.0)),
    ("AC ", px(41.0)),
];

/// An NPC's `NPC · as Guard`, which follows the stat cells (`detail_columns`).
fn npc_words(detail: &str) -> Option<String> {
    let parts: Vec<&str> = detail.split(" · ").collect();
    (detail.starts_with("NPC · as ") && parts.len() >= 2).then(|| parts[..2].join(" · "))
}

/// The width of a result's stats line without its package: the cells and an NPC's words.
fn stats_width(window: &Window, detail: &str, hp_missing: bool) -> Pixels {
    let small = |words: &str| kit::measure::width(window, Type::Small, words);
    // Each cell as `stat_cells` draws it: its widest value and gap, or its words and `S` when
    // they are longer; a status its mark, `XS` and its word.
    let status =
        kit::measure::icon_width(window, Type::Small, icons::WARN) + XS + small(HP_NOT_SET);
    let cells = stat_parts(detail, hp_missing)
        .into_iter()
        .map(|(cell, least)| match cell {
            StatCell::Empty => least,
            StatCell::Words(words) => least.max(small(words) + S),
            StatCell::HpNotSet => least.max(status),
        })
        .fold(px(0.0), |sum, width| sum + width);
    let extra = if hp_missing && !detail.contains(HP_NOT_SET) {
        status
    } else {
        px(0.0)
    };
    cells
        + extra
        + npc_words(detail).map_or(px(0.0), |npc| {
            XS + kit::measure::width(window, Type::Small, &npc)
        })
}

/// The results' columns in `room` (the column's whole width). The widest facts are measured
/// once per ranking (kept in the page's state); whether the actions wrap follows the room.
pub(super) fn results_columns(
    root: &mut SplatRoot,
    add: &AddView,
    room: Pixels,
    window: &mut Window,
) -> ResultColumns {
    // The ranking's list, while the page keeps it (`add_view`), with its length.
    let key = (Arc::as_ptr(&add.results) as usize, add.results.len());
    let widest = match root.pages.encounters.results_facts {
        Some((kept, width)) if kept == key => width,
        _ => {
            let width = add
                .results
                .iter()
                .map(|row| {
                    // The name line holds the package after the name (`result_row`).
                    let name = kit::measure::width(window, Type::Body, &row.name)
                        + row.source.as_deref().map_or(px(0.0), |source| {
                            XS + kit::measure::width(window, Type::Small, source)
                        });
                    let detail = match &row.unavailable {
                        Some(why) => {
                            kit::measure::width(window, Type::Small, why)
                                + Type::Small.size_px()
                                + XS
                        }
                        None => stats_width(window, &row.detail, row.hp_missing),
                    };
                    name.max(detail)
                })
                .fold(px(0.0), Pixels::max);
            root.pages.encounters.results_facts = Some((key, width));
            width
        }
    };
    // Adding a named NPC changes Add to In roster. Keep room for either, but reserve
    // the repair button only while the ranking includes an unavailable NPC.
    let button = button_width(window, "Add");
    let action = if add.has_unavailable {
        button + S + kit::measure::width(window, Type::Strong, "Open in World") + S * 2.0
    } else {
        button.max(
            kit::measure::icon_width(window, Type::Small, icons::OK)
                + XS
                + kit::measure::width(window, Type::Small, "In roster"),
        )
    };
    // The list keeps its focus border and scroll lane even while neither shows.
    let room = room - crate::gui::theme::SCROLL_BAR_WIDTH - crate::gui::theme::FOCUS_WIDTH * 2.0;
    let facts = room - L - action;
    let wrapped = widest > facts + px(0.5);
    ResultColumns {
        facts: if wrapped { room.max(px(0.0)) } else { facts },
        wrapped,
    }
}

/// `pane` (a roster on screen: `roster`) as the place an entry dragged from a list drops onto
/// (`kit::drag::Entry`): it takes what the roster's Add list offers (`Encounters::drop_adds`,
/// asked during the drag; one that does not land shows no mark) and adds it by that Add
/// (`Encounters::add_dropped`), to this roster and no other. `id` names the place for a test.
pub(super) fn roster_drop(
    id: &'static str,
    roster: Roster,
    pane: impl IntoElement,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let page = cx.entity().downgrade();
    let place = kit::target(div().id(id).size_full().child(pane), format!("id:{id}"));
    kit::drag::target_with_feedback(
        place,
        move |entry: &kit::drag::Entry, cx: &gpui::App| {
            page.upgrade()?
                .read(cx)
                .app
                .encounters
                .drop_adds(roster, entry)?;
            Some(kit::drag::Mark::Into)
        },
        cx.listener(
            move |root: &mut SplatRoot, entry: &kit::drag::Entry, _, cx| {
                root.app.encounters.add_dropped(roster, entry);
                cx.notify();
            },
        ),
    )
    .into_any_element()
}

/// Add participants (or Add creatures, with the members' summary in the narrow group editor).
pub(super) fn add_column_with(
    add: &AddView,
    offers: Offers<'_>,
    choices: Option<&super::filter::Choices>,
    (focus, heading, summary): (bool, bool, Option<&str>),
    (root, columns): (&mut SplatRoot, ResultColumns),
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let group = matches!(add.party, PartyButton::None);
    let mut pane = kit::v_flex().size_full().gap(XS);
    let mut title = kit::h_flex().justify_end();
    if heading {
        title = title.justify_between().child(section_title(if group {
            "Add creatures"
        } else {
            "Add participants"
        }));
    }
    if !group {
        title = title.child(
            kit::Button::quiet("encounter-new-creature", "New creature…")
                .name("New creature")
                .icon(icons::ADD)
                .density(Density::Read)
                .hint("Make up a creature for this campaign, then add it")
                .on_click(kit::clicked(cx, |root| root.app.encounters.new_creature())),
        );
    }
    if heading || !group {
        pane = pane.child(title);
    }
    if !group {
        let (tabs, other) = super::filter::sources(root, &add.party, focus, cx);
        pane = kit::tabs::scope(pane, "participant").child(div().flex().child(tabs));
        if let Some(other) = other {
            return pane.child(div().flex_1().min_h_0().child(other));
        }
    }
    pane.child(div().flex_none().child(add_head(
        add,
        offers,
        choices,
        (focus, summary),
        window,
        cx,
    )))
    .child(kit::rule())
    .child(div().flex_1().min_h_0().child(results(
        add,
        !offers.1.is_empty() || !offers.0.is_empty(),
        (root, columns),
        cx,
    )))
}

/// The search's results: a virtual list of rows with its scroll bar, or the empty state.
/// `offered`: the head already says what the search found instead (a copied note's repairs,
/// or an unused package's creature with `Use it`), so no empty state says nothing matched.
pub(super) fn results(
    add: &AddView,
    offered: bool,
    (root, columns): (&mut SplatRoot, ResultColumns),
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    // A copied note's repairs, or `Use it`, are said instead: the search found it.
    if add.results.is_empty() && offered {
        return div().into_any_element();
    }
    if add.results.is_empty() {
        let words = if add.filter.is_empty() {
            "Check the spelling, or check"
        } else {
            "Remove a filter, or check"
        };
        // One sentence in one size: the link is a Body link inside it, and the full stop
        // follows its last word.
        let body = kit::flex_row()
            .flex_wrap()
            .justify_center()
            .items_baseline()
            .gap(XS)
            .child(kit::text(Type::Body, c.muted, words))
            .child(
                kit::flex_row()
                    .items_baseline()
                    .child(
                        kit::Link::new("encounter-packages", "Open Campaign packages").on_click(
                            kit::clicked(cx, |root| {
                                root.ctx.set(crate::requests::OPEN_CAMPAIGN_PACKAGES, true);
                            }),
                        ),
                    )
                    .child(kit::text(Type::Body, c.muted, ".")),
            );
        return kit::target(
            kit::empty_state(
                icons::SEARCH,
                crate::design::no_matches!("creatures"),
                "",
                Some(body),
            ),
            "No creatures match",
        )
        .into_any_element();
    }
    let rows: Arc<Vec<ResultRow>> = add.results.clone();
    let status = add.has_unavailable;
    let roster = add.roster;
    let list = result_keys(add).fill(
        "encounter-results",
        "Results",
        root,
        kit::virtual_list::visible_rows(cx, move |root, at, window, cx| {
            rows.get(at)
                .map(|row| result_row(root, row, (status, columns, roster), window, cx))
        }),
        cx,
    );
    kit::v_flex()
        .size_full()
        .child(div().flex_1().min_h_0().child(list))
        .into_any_element()
}

/// How many results Page Up and Page Down move by.
const RESULTS_PAGE: usize = 8;

/// The results' keys (`kit::Keys`), the same for the search field and the list: Down from the
/// field goes into the results, and Enter adds the active result (with none active, the
/// field's Enter adds the best match). A result is known by its creature; its menu holds Add,
/// Open in Lookup (Ctrl+click or a middle click on the row too) and Open in World.
fn result_keys(add: &AddView) -> kit::Keys<SplatRoot> {
    let roster = add.roster;
    kit::Keys::new(
        add.results.len(),
        RESULTS_PAGE,
        |root: &mut SplatRoot| &mut root.pages.encounters.results,
        move |root: &mut SplatRoot, row, _, cx| {
            let Some(results) = current_results(root, roster) else {
                return;
            };
            if let Some(result) = results.get(row)
                && !result.in_roster
                && result.unavailable.is_none()
            {
                root.app.encounters.add_result(roster, result.id);
                cx.notify();
            }
        },
    )
    .rows(
        move |root: &mut SplatRoot| results_index(root, roster),
        move |root: &mut SplatRoot, id| result_commands(root, roster, id),
    )
}

/// The result's menu also lets a DM prepare another row for different changes.
fn result_commands(
    root: &mut SplatRoot,
    roster: Roster,
    id: &str,
) -> Vec<kit::RowCommand<SplatRoot>> {
    let Some(row) = results_index(root, roster).row_of(id) else {
        return Vec::new();
    };
    let Some(result) = current_results(root, roster).and_then(|results| results.get(row).cloned())
    else {
        return Vec::new();
    };
    let id = result.id;
    let mut commands = Vec::new();
    if !result.in_roster {
        commands.push(
            kit::RowCommand::menu("Add", move |root: &mut SplatRoot, _, cx| {
                root.app.encounters.add_result(roster, id);
                cx.notify();
            })
            .blocked(result.unavailable.clone()),
        );
        if result.can_repeat {
            commands.push(kit::RowCommand::menu(
                "Add as a separate row",
                move |root: &mut SplatRoot, _, cx| {
                    root.app.encounters.add_separate_row(roster, id);
                    cx.notify();
                },
            ));
        }
    }
    commands.push(kit::RowCommand::keyed(
        kit::RowAction::Beside,
        "Open in Lookup",
        move |root: &mut SplatRoot, _, cx| {
            root.app.encounters.peek = Some(id);
            cx.notify();
        },
    ));
    if result.unavailable.is_some() {
        commands.push(kit::RowCommand::menu(
            "Open in World",
            move |root: &mut SplatRoot, _, cx| {
                root.ctx.set(crate::requests::REVEAL_ENCOUNTER_NPC, id);
                cx.notify();
            },
        ));
    }
    commands
}

/// The search's results now (the page keeps them until the search or the roster changes).
fn current_results(root: &mut SplatRoot, roster: Roster) -> Option<Arc<Vec<ResultRow>>> {
    let filter = filter(&root.ctx);
    root.app
        .encounters
        .add_view(roster, filter)
        .map(|add| add.results)
}

/// The results by their creatures, built again only when the results are.
fn results_index(root: &mut SplatRoot, roster: Roster) -> std::rc::Rc<kit::RowIndex> {
    let results = current_results(root, roster).unwrap_or_default();
    root.pages.encounters.results_index.of(&results, |results| {
        results
            .iter()
            .map(|result| Some(result_id(result).into()))
            .collect()
    })
}

/// A result's id among the results: its creature, and whether it is the party's copy.
fn result_id(result: &ResultRow) -> String {
    format!("{}:{}", result.id, result.party)
}

/// Keep the delayed tooltip clear of Add and the buttons in the rows above and below it.
struct FightPreview {
    add: gpui::Bounds<Pixels>,
    words: gpui::SharedString,
}

impl gpui::Render for FightPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        gpui::anchored()
            .anchor(gpui::Anchor::TopRight)
            .attach(self.add, gpui::Anchor::BottomLeft)
            .offset(gpui::point(-XS, XS))
            .child(kit::tooltip::tip_box(self.words.clone()))
    }
}

/// One result: its name (it opens the entry in Lookup) and stats, or why it cannot be added,
/// then Add (with `Open in World` when it cannot), or `In roster`. All Add buttons line up,
/// including when the actions wrap under the facts.
fn result_row(
    root: &SplatRoot,
    row: &ResultRow,
    (status, columns, roster): (bool, ResultColumns, Roster),
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let detail: AnyElement = match &row.unavailable {
        // The warning wraps in the two lines its row keeps; it is never cut short in one.
        Some(why) => kit::flex_row()
            .items_start()
            .gap(XS)
            .max_h(Type::Small.line_px() * 2.0)
            .overflow_hidden()
            .child(small_icon(icons::WARN, c.result.warning))
            .child(div().flex_1().min_w_0().child(kit::text(
                Type::Small,
                c.result.warning,
                why.clone(),
            )))
            .into_any_element(),
        None => kit::flex_row()
            .items_baseline()
            .ty(Type::Small)
            .text_color(c.muted)
            .whitespace_nowrap()
            .min_w_0()
            .overflow_hidden()
            .children(stat_cells(&row.detail, row.hp_missing))
            .into_any_element(),
    };
    // The package follows the name, only whole: a cut name says nothing, and Read always shows
    // it. The stats line keeps its room for CR, XP, HP and AC.
    let source = row.source.clone().filter(|source| {
        !columns.wrapped
            || kit::measure::width(window, Type::Body, &row.name)
                + XS
                + kit::measure::width(window, Type::Small, source)
                <= columns.facts
    });
    let action: AnyElement = if row.in_roster {
        kit::status(&kit::Status::new(icons::OK, "In roster", c.muted)).into_any_element()
    } else {
        let (id, party) = (row.id, row.party);
        let button_id = ElementId::Name(format!("add:{}", row.id).into());
        let focus = kit::focus::own_handle(&button_id, window, cx);
        let add = kit::Button::secondary(button_id, "Add")
            .focus_handle(&focus)
            .name(format!("Add {}", row.name))
            .density(Density::Read)
            .blocked(row.unavailable.clone())
            .on_click(kit::clicked(cx, move |root| {
                root.app.encounters.add_result(roster, id);
            }));
        let add = div()
            .id(ElementId::Name(format!("xp:{id}").into()))
            .child(add)
            .when(
                roster == Roster::Encounter && !party && row.unavailable.is_none(),
                |button| {
                    let name = row.name.clone();
                    let words = move |root: &SplatRoot| {
                        root.app.encounters.starting_fight_after(id).map_or_else(
                            || format!("Add {name} to the group"),
                            |after| format!("After adding {name} · {after}"),
                        )
                    };
                    let button = if focus.is_focused(window) && window.last_input_was_keyboard() {
                        button.child(kit::tooltip::anchored("fight-preview", words(root).into()))
                    } else {
                        button
                    };
                    let root = cx.weak_entity();
                    let bounds = std::rc::Rc::new(std::cell::Cell::default());
                    let measured = bounds.clone();
                    button
                        .relative()
                        .child(kit::on_prepaint(move |add, _, _| measured.set(add)))
                        .tooltip(move |_, cx| {
                            let words = root
                                .upgrade()
                                .map(|root| words(root.read(cx)))
                                .unwrap_or_default();
                            cx.new(|_| FightPreview {
                                add: bounds.get(),
                                words: words.into(),
                            })
                            .into()
                        })
                },
            );
        let mut action = kit::h_flex().gap(S).child(add);
        if row.unavailable.is_some() {
            let creature = row.id;
            action = action.child(
                kit::Button::quiet(
                    ElementId::Name(format!("open-in-world:{}", row.id).into()),
                    "Open in World",
                )
                .density(Density::Read)
                .on_click(kit::clicked(cx, move |root| {
                    root.ctx
                        .set(crate::requests::REVEAL_ENCOUNTER_NPC, creature);
                })),
            );
        }
        action.into_any_element()
    };
    // Never wider than the row: a long name ends in `…` at the list's edge.
    let facts = kit::v_flex()
        .flex_none()
        .w(columns.facts)
        .max_w_full()
        .min_w_0()
        .child(
            kit::flex_row()
                .items_baseline()
                .min_w_0()
                .child(div().flex().min_w_0().child(name_link(row, cx)))
                .children(source.map(|source| {
                    kit::target(
                        div()
                            .flex_none()
                            .ml(XS)
                            .ty(Type::Small)
                            .text_color(c.muted)
                            .whitespace_nowrap()
                            .child(source.clone()),
                        source,
                    )
                })),
        )
        .child(detail);
    let row_box = div()
        .id(ElementId::Name(format!("result:{}", row.id).into()))
        .flex()
        .h(result_height(status, columns.wrapped));
    if columns.wrapped {
        row_box
            .flex_col()
            .justify_center()
            .child(facts)
            .child(kit::flex_row().child(action))
            .into_any_element()
    } else {
        row_box
            .flex_row()
            .items_center()
            .gap(L)
            // The repair slot, when present, follows Add even on rows that leave it empty.
            .when(!status, |row| row.justify_between())
            .child(facts)
            .child(div().flex_none().child(action))
            .into_any_element()
    }
}

/// A creature's name that opens its entry in Lookup (`creature_name_link`): an object link,
/// cut with `…`, with the creature's card.
fn name_link(row: &ResultRow, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    let peek = row.id;
    let to = kit::markdown::link_index_of(cx).and_then(|index| index.destination_of(peek));
    kit::Link::object(
        ElementId::Name(format!("result-read:{}", row.id).into()),
        row.name.clone(),
        to,
    )
    .cut()
    .on_click(cx.listener(move |root: &mut SplatRoot, _, _, cx| {
        root.app.encounters.peek = Some(peek);
        cx.notify();
    }))
}

/// A result row's height: its two lines and its Add, with room between rows; a third line while
/// a result's warning can take two (`Row::Action { status }`); and the action's own line when
/// the columns wrap (`row_height`).
fn result_height(status: bool, wrapped: bool) -> Pixels {
    let mut height = Density::Scan.row() + S;
    if status {
        height += Type::Small.line_px();
    }
    if wrapped {
        height += Density::Read.control();
    }
    height
}

const HP_NOT_SET: &str = "HP not set";

/// What one stat cell shows.
enum StatCell<'a> {
    Empty,
    Words(&'a str),
    HpNotSet,
}

/// A result's stat cells (`detail_columns`): CR (or a party copy's word), XP, HP and AC, each with
/// the least width it keeps. Drawing (`stat_cells`) and fitting (`stats_width`) read them.
fn stat_parts(detail: &str, hp_missing: bool) -> Vec<(StatCell<'_>, Pixels)> {
    let parts: Vec<&str> = detail.split(" · ").collect();
    let other = parts
        .iter()
        .find(|part| {
            !STAT_CELLS
                .iter()
                .any(|(prefix, _)| part.starts_with(prefix))
        })
        .copied();
    STAT_CELLS
        .iter()
        .map(|(prefix, width)| {
            let part = parts
                .iter()
                .find(|part| part.starts_with(prefix))
                .copied()
                .or(other.filter(|_| *prefix == "CR "));
            let cell = match part {
                Some(part) if hp_missing && part.contains(HP_NOT_SET) => StatCell::HpNotSet,
                Some(part) => StatCell::Words(part),
                None => StatCell::Empty,
            };
            (cell, *width)
        })
        .collect()
}

/// A result's stats, each in its own cell (`detail_columns`): CR, XP, HP and AC.
pub(super) fn stat_cells(detail: &str, hp_missing: bool) -> Vec<Div> {
    let c = colors();
    let mut cells = Vec::new();
    for (part, least) in stat_parts(detail, hp_missing) {
        // At least its widest value and gap: a longer word (a party copy's) widens it, `S`
        // before the next cell (`stats_width` fits the same).
        let cell = div().min_w(least).flex_none();
        cells.push(match part {
            StatCell::HpNotSet => cell.child(kit::status(&kit::Status::new(
                icons::WARN,
                HP_NOT_SET,
                c.result.warning,
            ))),
            StatCell::Words(part) => {
                let words = div().pr(S).child(part.to_owned());
                // Tests read each cell's words where they are laid out (`Shell::texts`).
                #[cfg(test)]
                let words = kit::shown_text(words, part);
                cell.child(words)
            }
            StatCell::Empty => cell,
        });
    }
    if hp_missing && !detail.contains(HP_NOT_SET) {
        cells.push(div().child(kit::status(&kit::Status::new(
            icons::WARN,
            HP_NOT_SET,
            c.result.warning,
        ))));
    }
    // An NPC's `NPC · as Guard` follows the cells, so the DM sees that the result is an NPC.
    if let Some(npc) = npc_words(detail) {
        cells.push(kit::target(div().ml(XS).child(npc.clone()), npc));
    }
    cells
}
