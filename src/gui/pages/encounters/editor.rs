//! The encounter editor.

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
    AnyElement, Context, Div, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use splat_encounters_ui::encounters::ResultSort;
use splat_encounters_ui::encounters::model::DuplicateRepair;
use splat_encounters_ui::encounters::model::{
    AddView, ChangesOf, EditorView, GroupAt, HeadAct, OwnedAct, PartyButton, ResultRow, Roster,
    RosterAct, RosterRow, RosterView, SaveTarget, UnusedCreature, encounter_loot_key,
};

pub(super) type Offers<'a> = (&'a [UnusedCreature], &'a [DuplicateRepair]);
use std::sync::Arc;

pub(super) const FILTER: Slot<splat_content::content::creature_filter::Filter> =
    Slot::new("creature_search_filter");
pub(super) const ADD_PANE: &str = kit::edge::ADD.key();
pub(super) const ADD_PANE_MAX_WIDTH: Pixels = px(640.0);
pub(super) const NARROW: Pixels = px(760.0);
const LOOKUP_DEFAULT_MAX: Pixels = px(440.0);

fn beside_lookup(root: &SplatRoot) -> bool {
    root.app.page == crate::Page::Encounters
        && root.app.lookup.place() == crate::lookup::Place::Panel
        && !root.app.lookup.on_trackers()
        && root.app.encounters.builder_open()
}

pub(crate) fn work_limit(root: &SplatRoot) -> Option<Pixels> {
    beside_lookup(root)
        .then(|| super::common::editor_limit(PANEL_MIN_WIDTH) + M * 2.0 + PANEL_MIN_WIDTH)
}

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

pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let Some(active) = root.app.campaigns.active_campaign() else {
        return div().into_any_element();
    };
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
    let history = kit::messages::Footer::new("encounter-editor-footer", window, cx);
    let lines = root
        .app
        .encounters
        .editor_footer(&history.frame, &active.path);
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
        .key_context(super::super::save::scope(SaveTarget::Encounter));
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
                    .key_context(super::super::save::scope(SaveTarget::Encounter));
            let roster_pane = kit::Pane::new(("encounter-roster", view.draft.as_u128() as u64))
                .flush()
                .scroll(&roster_scroll)
                .child(roster_column);
            let roster_pane = if narrow {
                roster_pane
            } else {
                let cost = kit::target(composition(&roster, true), "Pinned difficulty");
                let heading = match layout.writing() {
                    Some(writing) => writing
                        .columns(section_title("Read-aloud and notes"), cost)
                        .pr(SCROLL_BAR_WIDTH),
                    None => cost,
                };
                roster_pane.header(heading)
            };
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
        ("encounter-editor", history),
        root,
        head,
        body,
        (lines, receipt),
        add_width,
        cx,
    )
}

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

pub(super) fn filter(ctx: &StateContext) -> splat_content::content::creature_filter::Filter {
    ctx.get(FILTER).unwrap_or_default()
}

pub(super) fn back_line(
    id: &'static str,
    word: &'static str,
    name: &'static str,
    held: Option<(&'static str, &'static str)>,
    on_back: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> Div {
    let link = kit::Button::quiet(id, word)
        .icon(icons::HISTORY_BACK)
        .name(name)
        .blocked(held.map(|(long, _)| long))
        .on_click(on_back);
    kit::button::inset_toolbar(link)
        .flex_wrap()
        .gap_x(L)
        .min_h(Density::Read.control())
}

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
        let room = content.min(super::common::editor_limit(search)) - search - S - SCROLL_BAR_WIDTH;
        let columns = room - XXL;
        if columns >= READER_MEASURE + PANEL_MIN_WIDTH {
            let writing = (columns * 0.45)
                .min(columns - READER_MEASURE)
                .min(FORM_WIDTH);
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
        let name = div().min_w_0().child(name);
        let save = super::common::pinned_save_row(state, actions);
        let toolbar = kit::wrapping_row()
            .items_center()
            .gap_x(S)
            .gap_y(XS)
            .child(back);
        let head = kit::v_flex().gap(XS);
        if matches!(self, Self::Beside(_)) {
            head.pb(S)
                .child(toolbar.child(name.w(width)).child(save.flex_1().min_w_0()))
        } else {
            head.pb(XS)
                .child(toolbar.child(save.flex_1().min_w_0()))
                .child(name.max_w(width.max(PANEL_MIN_WIDTH)))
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
            .child(list.flex_1().min_w_0().max_w(LIST_MEASURE).ml(L))
    }
}

pub(super) fn notes_field(
    label: Option<&'static str>,
    editor: kit::NoteEditor,
    writing: Option<Writing>,
    words: &str,
) -> Div {
    let section = kit::v_flex().children(label.map(section_title));
    if let Some(writing) = writing {
        let minimum = 7 + writing.rows / 10;
        let columns = (writing.width / (Type::Prose.line_px() / 2.0)) as usize;
        let needed = words
            .chars()
            .take(writing.rows * columns)
            .fold((1, 0), |(rows, column), c| {
                if c == '\n' {
                    (rows + 1, 0)
                } else if column >= columns {
                    (rows + 1, 1)
                } else {
                    (rows, column + 1)
                }
            })
            .0;
        section.child(editor.rows(needed.clamp(minimum, writing.rows)))
    } else {
        section.mt(S).child(editor)
    }
}

fn section_title(label: &'static str) -> Div {
    kit::h_flex()
        .min_h(Density::Read.control())
        .child(kit::text(Type::Section, colors().text, label))
}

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
    let start = kit::Button::secondary("encounter-start", view.start_word)
        .icon(icons::RUN)
        .reserve_label(view.start_reserve)
        .blocked(view.start_blocked.clone())
        .hint(view.start_hint)
        .on_click(on_page(cx, |page, ctx, active, campaigns| {
            let save = page.encounter_dirty();
            page.editor_head_act(ctx, active, campaigns.modules(), HeadAct::Start { save });
        }));
    let mut actions = vec![save, start];
    if let Some(blocked) = view.start_another.clone() {
        let label = if root.app.encounters.encounter_dirty() {
            "Save and start another fight"
        } else {
            crate::encounters::START_ANOTHER_FIGHT
        };
        actions.push(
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
    .on_enter(kit::on_act(cx, |root: &mut SplatRoot| {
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
        .header(back, name, row, kit::button::inline_line(actions))
        .children(view.resume_help.map(kit::help))
}

pub(super) const PARTY_OPEN: Slot<bool> = Slot::new("encounter_party_open");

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
        column = column.child(kit::button::inset_toolbar(
            kit::Button::quiet("roster-party", label.clone())
                .icon(kit::fold::caret(open))
                .name(format!(
                    "{} {label}",
                    if open { "Collapse" } else { "Expand" }
                ))
                .on_click(kit::clicked(cx, move |root| {
                    root.ctx.set(PARTY_OPEN, !open);
                })),
        ));
    }
    let key = roster_columns_key(&roster.rows);
    let action = match root.pages.encounters.roster_columns {
        Some((kept, action)) if kept == key => action,
        _ => {
            let width = measure_roster_actions(window, &roster.rows);
            root.pages.encounters.roster_columns = Some((key, width));
            width
        }
    };
    let mut heading = matches!(layout, Layout::Tabs(_)).then(|| composition(roster, false));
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
        column = column.child(roster_row(
            root,
            view,
            row,
            (action, roster.notes.owner),
            window,
            cx,
        ));
    }
    if roster.rows.iter().all(RosterRow::party) {
        column = column
            .children(heading)
            .child(super::common::empty_roster(true).py(S));
    }
    for fault in &roster.faults_after {
        column = column.child(kit::Message::new(kit::Tone::Warning, fault.clone()).small());
    }
    let notes = super::common::notes(
        root,
        &roster.notes,
        "Read-aloud and notes",
        "What you read to the table, then your tactics. The fight shows this before the first turn.",
        window,
        cx,
    )
    .rows(3);
    let notes = notes_field(
        layout.writing().is_none().then_some("Read-aloud and notes"),
        notes,
        layout.writing(),
        &roster.notes.snapshot.words,
    );
    let mut options = kit::v_flex().child(kit::group_heading("Fight options", 0, false));
    if let Some(sync) = &roster.sync {
        options = options.child(
            kit::Checkbox::new(
                "encounter-sync",
                splat_party::combat_sync::COMBAT_SYNC,
                sync.on,
            )
            .hint(sync.help)
            .on_click(kit::clicked(cx, |root| {
                root.app.encounters.edit_draft(|draft| draft.toggle_sync());
            })),
        );
        if let Some(line) = &sync.line {
            let mut line_row = kit::flex_row().items_baseline().gap(S).child(
                kit::text(Type::Small, c.text, line.clone())
                    .min_w_0()
                    .flex_1(),
            );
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
            kit::target(column.children(groups).child(loot), "Roster column"),
        ),
        _ => column
            .children(groups)
            .child(loot)
            .child(notes)
            .child(options),
    }
}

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
    pub(super) static COLUMNS_MEASURED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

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
    rows.iter()
        .map(|row| {
            let words = row
                .repair
                .as_ref()
                .map_or(row.edit_word, |(label, _)| *label);
            kit::Button::quiet("measure", words)
                .density(Density::Read)
                .width(window)
        })
        .fold(px(0.0), Pixels::max)
}

#[cfg(test)]
pub(super) fn facts_width(window: &Window, row: &RosterRow) -> Pixels {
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
        super::common::count_well(window) + Density::Read.control() * 2.0 + XS + S
    };
    name.max(line) + count + px(1.0)
}

fn roster_row(
    root: &mut SplatRoot,
    view: &EditorView,
    row: &RosterRow,
    (action_slot, owner): (Pixels, uuid::Uuid),
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let key = row.key.clone();
    let mut block = kit::v_flex();
    for fault in &row.faults_before {
        block = block.child(kit::Message::new(kit::Tone::Warning, fault.clone()).small());
    }
    let mut line = super::common::facts_line(
        &row.parts,
        row.missing.as_ref(),
        row.set_cr.is_some() || row.changed.is_some(),
    );
    if let Some(hint) = &row.set_cr {
        let target = key.clone();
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
                        page.set_cr(&target, active)
                    })),
                ),
        );
    }
    let this = ChangesOf::Row(key.clone());
    let order = super::common::RowOrder::new(owner, row.index, this.clone(), row.open);
    let description = order.description(
        &row.title(),
        line,
        row.changed.as_deref(),
        ElementId::Name(format!("roster-change:{key}").into()),
        cx,
    );
    let facts = kit::h_flex()
        .flex_1()
        .min_w_0()
        .gap(S)
        .when(!row.party() && (row.can_repeat || row.count > 1), |facts| {
            let count_key = row.key.clone();
            facts.child(super::common::count_stepper(
                ElementId::Name(format!("roster-count:{key}").into()),
                &row.name,
                (row.count, row.rejected_count.as_deref()),
                row.max_count(),
                window,
                cx,
                move |root, number| {
                    root.app
                        .encounters
                        .edit_draft(|draft| draft.review_count(&count_key, number))
                },
            ))
        })
        .child(description);
    let mut items = order.menu(
        row.repair.is_none().then_some(row.edit_word),
        row.creature,
        row.first,
        row.last,
        cx,
    );
    if row.can_repeat {
        items.push(kit::MenuItem::new("Duplicate").on_click(roster_act(
            cx,
            key.clone(),
            RosterAct::Duplicate,
        )));
    }
    if let Some(label) = row.make_yours {
        let target = key.clone();
        items.push(
            kit::MenuItem::new(label).on_click(on_page(cx, move |page, _, active, _| {
                page.make_yours(&target, active)
            })),
        );
    }
    items.push(kit::MenuItem::new("Remove").removal().on_click(roster_act(
        cx,
        key.clone(),
        RosterAct::Remove,
    )));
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
        None => order
            .edit_button(
                root,
                ElementId::Name(format!("roster-edit:{key}").into()),
                &key,
                (row.edit_word, format!("{} {}", row.edit_word, row.name)),
                window,
                cx,
            )
            .into_any_element(),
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
    let block = super::common::row_block(root, block, &key, order, cx);
    if row.form.is_some() {
        super::common::revealed_form(root, &this, block)
    } else {
        block
    }
}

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
    for input in &form.values {
        let (field, label, value) = (input.field, input.label, input.value);
        let next = if value.is_some() { None } else { input.initial };
        let toggle_key = key.clone();
        let mut pair = kit::h_flex().gap(S).child(
            div().w(px(120.0)).flex_none().child(
                kit::Checkbox::new(
                    ElementId::Name(format!("roster-value:{field}:{key}").into()),
                    label,
                    value.is_some(),
                )
                .blocked((value.is_none() && next.is_none()).then_some("Set Maximum HP first."))
                .on_click(kit::clicked(cx, move |root| {
                    root.app
                        .encounters
                        .edit_draft(|draft| draft.value(&toggle_key, field, next.map(Ok).as_ref()));
                })),
            ),
        );
        if let Some(value) = value {
            let value_key = key.clone();
            pair = pair.child(
                kit::Stepper::new(
                    ElementId::Name(format!("roster-number:{field}:{key}").into()),
                    label,
                    value,
                    0..=i64::MAX,
                )
                .well(px(64.0))
                .review(
                    input.rejected.as_deref(),
                    kit::on_edit(cx, move |root, number| {
                        root.app
                            .encounters
                            .edit_draft(|draft| draft.value(&value_key, field, Some(number)));
                    }),
                ),
            );
        }
        values = values.child(pair);
    }
    values.child(kit::help(form.help))
}

fn roster_act(
    cx: &mut Context<SplatRoot>,
    key: String,
    act: RosterAct,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    cx.listener(move |root: &mut SplatRoot, _, _, cx| {
        root.app.encounters.roster_act(&key, act.clone());
        cx.notify();
    })
}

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
                .child(kit::secondary_text(unused.words.clone()).min_w_0())
                .child(
                    kit::Button::quiet(
                        ElementId::Name(format!("choose-creature:{at}").into()),
                        "Choose for this campaign",
                    )
                    .density(Density::Read)
                    .name(format!("Choose for this campaign: {}", unused.name))
                    .on_click(kit::clicked(cx, move |root| {
                        root.ctx
                            .set(crate::requests::USE_PACKAGE_ENTRY, (package, entry));
                    })),
                ),
        );
    }
    head
}

fn duplicate_repair(at: usize, repair: &DuplicateRepair, cx: &mut Context<SplatRoot>) -> Div {
    let mut files = kit::v_flex().gap(XS);
    for (position, (copy, words, help)) in repair.files.iter().enumerate() {
        let copy = copy.clone();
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
                        if let Some(active) = root.app.campaigns.active_campaign() {
                            root.app.encounters.separate_copy(&root.ctx, &active, &copy);
                        }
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
    .on_enter(kit::on_act(cx, move |root| {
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
        [
            if add.search.trim().is_empty() {
                "Name"
            } else {
                "Best match"
            },
            "CR",
            "Recent",
        ],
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ResultColumns {
    pub facts: Pixels,
    pub wrapped: bool,
}

const STAT_CELLS: [(&str, Pixels); 4] = [
    ("CR ", px(49.0)),
    ("XP ", px(64.0)),
    ("HP ", px(49.0)),
    ("AC ", px(41.0)),
];

fn npc_words(detail: &str) -> Option<String> {
    let parts: Vec<&str> = detail.split(" · ").collect();
    (detail.starts_with("NPC · as ") && parts.len() >= 2).then(|| parts[..2].join(" · "))
}

fn stats_width(window: &Window, detail: &str, hp_missing: bool) -> Pixels {
    let small = |words: &str| kit::measure::width(window, Type::Small, words);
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

pub(super) fn results_columns(
    root: &mut SplatRoot,
    add: &AddView,
    room: Pixels,
    window: &mut Window,
) -> ResultColumns {
    let key = (Arc::as_ptr(&add.results) as usize, add.results.len());
    let widest = match root.pages.encounters.results_facts {
        Some((kept, width)) if kept == key => width,
        _ => {
            let width = add
                .results
                .iter()
                .map(|row| {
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
    let button = kit::Button::row_add("measure").width(window);
    let action = if add.has_unavailable {
        button + S + open_in_world("measure").width(window)
    } else {
        button.max(
            kit::measure::icon_width(window, Type::Small, icons::OK)
                + XS
                + kit::measure::width(window, Type::Small, "In roster"),
        )
    };
    let room = room - crate::gui::theme::SCROLL_BAR_WIDTH - crate::gui::theme::FOCUS_WIDTH * 2.0;
    let facts = room - L - action;
    let wrapped = widest > facts + px(0.5);
    ResultColumns {
        facts: if wrapped { room.max(px(0.0)) } else { facts },
        wrapped,
    }
}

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

pub(super) fn results(
    add: &AddView,
    offered: bool,
    (root, columns): (&mut SplatRoot, ResultColumns),
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    if add.results.is_empty() && offered {
        return div().into_any_element();
    }
    if add.results.is_empty() {
        let title = crate::design::no_matches!(heading "creatures");
        let words = if add.filter.is_empty() {
            concat!(
                crate::design::no_matches!(advice),
                " Check the spelling or choose"
            )
        } else {
            concat!(
                crate::design::no_matches!(advice),
                " Remove a filter or choose"
            )
        };
        let link = kit::Link::new("encounter-packages", "Open Campaign packages").on_click(
            kit::clicked(cx, |root| {
                root.ctx.set(crate::requests::OPEN_CAMPAIGN_PACKAGES, true);
            }),
        );
        return kit::target(
            kit::empty::with_link(icons::SEARCH, title, (words, link, "."), None::<AnyElement>),
            title,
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

const RESULTS_PAGE: usize = 8;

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
    .rows_with_controls(
        move |root: &mut SplatRoot| results_index(root, roster),
        move |root: &mut SplatRoot, id| result_commands(root, roster, id),
    )
}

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

fn current_results(root: &mut SplatRoot, roster: Roster) -> Option<Arc<Vec<ResultRow>>> {
    let filter = filter(&root.ctx);
    root.app
        .encounters
        .add_view(roster, filter)
        .map(|add| add.results)
}

fn results_index(root: &mut SplatRoot, roster: Roster) -> std::rc::Rc<kit::RowIndex> {
    let results = current_results(root, roster).unwrap_or_default();
    root.pages.encounters.results_index.of(&results, |results| {
        results
            .iter()
            .map(|result| Some(result_id(result).into()))
            .collect()
    })
}

fn result_id(result: &ResultRow) -> String {
    format!("{}:{}", result.id, result.party)
}

fn open_in_world(id: impl Into<ElementId>) -> kit::Button {
    kit::Button::quiet(id, "Open in World").density(Density::Read)
}

fn result_row(
    root: &SplatRoot,
    row: &ResultRow,
    (status, columns, roster): (bool, ResultColumns, Roster),
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let detail: AnyElement = match &row.unavailable {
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
        let add = kit::Button::row_add(button_id)
            .focus_handle(&focus)
            .name(format!("Add {}", row.name))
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
                            kit::tooltip::beside(bounds.get(), words.into(), cx)
                        })
                },
            );
        let mut action = kit::h_flex().gap(S).child(add);
        if row.unavailable.is_some() {
            let creature = row.id;
            action = action.child(
                open_in_world(ElementId::Name(format!("open-in-world:{}", row.id).into()))
                    .on_click(kit::clicked(cx, move |root| {
                        root.ctx
                            .set(crate::requests::REVEAL_ENCOUNTER_NPC, creature);
                    })),
            );
        }
        action.into_any_element()
    };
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
            .when(!status, |row| row.justify_between())
            .child(facts)
            .child(div().flex_none().child(action))
            .into_any_element()
    }
}

fn name_link(row: &ResultRow, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    creature_link(
        ElementId::Name(format!("result-read:{}", row.id).into()),
        row.name.clone(),
        row.id,
        cx,
    )
    .cut()
}

pub(super) fn creature_link(
    id: ElementId,
    name: String,
    peek: uuid::Uuid,
    cx: &mut Context<SplatRoot>,
) -> kit::Link {
    let to = kit::markdown::link_index_of(cx).and_then(|index| index.destination_of(peek));
    kit::Link::object(id, name, to).on_click(cx.listener(move |root: &mut SplatRoot, _, _, cx| {
        root.app.encounters.peek = Some(peek);
        cx.notify();
    }))
}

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

enum StatCell<'a> {
    Empty,
    Words(&'a str),
    HpNotSet,
}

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

pub(super) fn stat_cells(detail: &str, hp_missing: bool) -> Vec<Div> {
    let c = colors();
    let mut cells = Vec::new();
    for (part, least) in stat_parts(detail, hp_missing) {
        let cell = div().min_w(least).flex_none();
        cells.push(match part {
            StatCell::HpNotSet => cell.child(kit::status(&kit::Status::new(
                icons::WARN,
                HP_NOT_SET,
                c.result.warning,
            ))),
            StatCell::Words(part) => {
                let words = div().pr(S).child(part.to_owned());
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
    if let Some(npc) = npc_words(detail) {
        cells.push(kit::target(div().ml(XS).child(npc.clone()), npc));
    }
    cells
}
