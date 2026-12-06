//! The encounter editor: the back line, the name and its actions, the save row, the
//! roster column (its rows with their Changes and replacement, options, loot, notes and the
//! encounter's own groups), Add participants or the creature made yours, and the footer. Below
//! 760 px the roster and Add participants take turns under tabs. While the encounter's file (or
//! one of its groups') changed on disk, the conflict takes the editor's place.
use super::changes;
use super::common::{footer, on_page, reason, row_menu, small_icon, with_page};
use super::loot::{self, LootOwner};
use crate::gui::kit::RowIds as _;
use crate::gui::theme::{
    Density, HAIRLINE_WIDTH, L, LIST_MEASURE, M, PANEL_MIN_WIDTH, S, Type, TypeExt, XS, colors,
};
use crate::gui::{SplatRoot, icons, kit};
use crate::state_context::{Slot, StateContext};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, Div, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    Styled, Window, div, px,
};
use splat_encounters_ui::encounters::ResultSort;
use splat_encounters_ui::encounters::model::DuplicateRepair;
use splat_encounters_ui::encounters::model::{
    AddView, ChangesOf, EditorView, GroupAt, HeadAct, NarrowPane, OwnedAct, PartyButton, ResultRow,
    Roster, RosterAct, RosterRow, RosterView, UnusedCreature,
};

/// What the search offers besides its results: creatures of unused packages (`Use it`) and the
/// repairs of copied notes.
pub(super) type Offers<'a> = (&'a [UnusedCreature], &'a [DuplicateRepair]);
use std::sync::Arc;

/// The page's creature filter, shared by the roster and a group.
pub(super) const FILTER: Slot<splat_content::content::creature_filter::Filter> =
    Slot::new("creature_search_filter");
/// Add participants' column, by the id its dragged width is saved under (`ADD_PANE`).
pub(super) const ADD_PANE: &str = "encounter_add";
/// The widest Add participants takes by itself (`ADD_PANE_MAX_WIDTH`).
pub(super) const ADD_PANE_MAX_WIDTH: Pixels = px(640.0);
/// Below this the roster and Add participants take turns under tabs.
pub(super) const NARROW: Pixels = px(760.0);

/// Add participants' width: the DM's dragged width, else its own (`editor_columns`).
pub(super) fn add_width(content: Pixels, window: &Window, cx: &gpui::App) -> Pixels {
    match kit::edge::column_width(ADD_PANE, cx) {
        Some(width) => px(width).clamp(PANEL_MIN_WIDTH, ADD_PANE_MAX_WIDTH),
        None => natural_add_width(content, window),
    }
}

/// Add participants' (and Add creatures') own width: the window's side panel share, or all
/// that the roster's measure leaves, at most `ADD_PANE_MAX_WIDTH`. The share is of the window,
/// so the column is as wide beside a narrower page.
pub(super) fn natural_add_width(content: Pixels, window: &Window) -> Pixels {
    px(crate::design::side_panel_width(f32::from(
        window.viewport_size().width,
    )))
    .max(content - LIST_MEASURE)
    .min(ADD_PANE_MAX_WIDTH)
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

    // The room the editor is laid out in (beside Lookup, in the session plan), never more than
    // the window gives the page: content wider than the room must not widen it.
    let page = root.page_width(window, cx);
    let content = root
        .pages
        .encounters
        .room
        .get()
        .map_or(page, |room| room.min(page));
    let narrow = content < NARROW;
    let add_width = add_width(content, window, cx);
    let roster_width = (content - add_width).clamp(PANEL_MIN_WIDTH, LIST_MEASURE);
    let head = head(&view, (roster_width, content, narrow), focus_name, cx);
    let body: AnyElement = match (roster, add, view.reading) {
        (Some(roster), Some(add), false) => {
            super::common::scroll_owner(root, false, view.draft.as_u128());
            let roster_scroll = root.pages.encounters.roster_scroll.clone();
            let roster_column = roster_column(root, &view, &roster, owned, !narrow, window, cx);
            let roster_pane = kit::Pane::new(("encounter-roster", view.draft.as_u128() as u64))
                .flush()
                .scroll(&roster_scroll)
                .child(roster_column);
            let roster_pane =
                roster_drop("encounter-roster-drop", Roster::Encounter, roster_pane, cx);
            let side: AnyElement = match &creature {
                Some(creature) => super::creature::pane(creature, cx),
                None => {
                    let room = if narrow { content } else { add_width - M };
                    let columns = results_columns(root, &add, room, window);
                    add_column(
                        &add,
                        (&unused, &repairs),
                        choices.as_ref(),
                        (focus_search, !narrow),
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
                // The two panes stay together at the left: the roster at most the list
                // measure, then Add participants at its own or dragged width.
                div()
                    .size_full()
                    .max_w(LIST_MEASURE + add_width + S)
                    .child(
                        kit::Columns::new("encounter-editor-columns")
                            .rest(
                                div()
                                    .size_full()
                                    .max_w(LIST_MEASURE)
                                    .pr(S)
                                    .child(roster_pane),
                            )
                            // Its default is its own width: Home on the splitter goes back to
                            // it (the kit reads the dragged width itself).
                            .column(
                                natural_add_width(content, window),
                                PANEL_MIN_WIDTH..ADD_PANE_MAX_WIDTH,
                                div().size_full().pl(M).child(side),
                            )
                            .saved(ADD_PANE),
                    )
                    .into_any_element()
            }
        }
        _ => reading(),
    };
    // The editor's head, both panes and its footer share one scope: its results are the
    // whole editor's.
    let scope = kit::UndoScope::new("encounter-editor");
    let footer_lines = footer("encounter-editor-footer", &scope, lines, cx);
    scope
        .surface(div())
        .flex()
        .flex_col()
        .size_full()
        .min_w_0()
        .overflow_hidden()
        .child(super::common::room_probe(
            root.pages.encounters.room.clone(),
        ))
        .child(head)
        .child(kit::rule())
        .child(div().flex_1().min_h_0().pt(S).child(body))
        .when(!footer_lines.is_empty(), |editor| {
            editor.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(S)
                    .pt(S)
                    .border_t(HAIRLINE_WIDTH)
                    .border_color(colors().hairline)
                    .children(footer_lines),
            )
        })
        .into_any_element()
}

/// `Reading this campaign…` while the campaign is read.
pub(super) fn reading() -> AnyElement {
    div()
        .flex()
        .flex_row()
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
    let pane = root.app.encounters.narrow_pane();
    let count = if roster.count == 0 {
        "Roster".to_owned()
    } else {
        format!("Roster {}", crate::design::count(roster.count, "", ""))
    };
    let other = if creature {
        "This creature"
    } else {
        "Add participants"
    };
    let tabs = kit::Segmented::new(
        "encounter-narrow-tabs",
        [count, other.to_owned()],
        usize::from(pane == NarrowPane::Add),
    )
    .on_select(cx.listener(|root: &mut SplatRoot, at: &usize, _, cx| {
        root.app.encounters.show_narrow_pane(if *at == 0 {
            NarrowPane::Roster
        } else {
            NarrowPane::Add
        });
        cx.notify();
    }));
    let mut difficulty = div().flex().flex_row().items_baseline().gap(XS);
    for (words, word) in &roster.difficulty {
        difficulty = difficulty.child(
            div()
                .ty(Type::Small)
                .text_color(if *word { c.text } else { c.muted })
                .child(words.clone()),
        );
    }
    kit::tabs::scope(div(), "encounter-narrow-tabs")
        .flex()
        .flex_col()
        .size_full()
        .gap(S)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(L)
                .child(tabs)
                .child(div().flex_1())
                .child(difficulty),
        )
        .child(div().flex_1().min_h_0().child(match pane {
            NarrowPane::Roster => roster_pane,
            NarrowPane::Add => side,
        }))
        .into_any_element()
}

/// The page's creature filter, kept in the state context so the roster and a group share it.
pub(super) fn filter(ctx: &StateContext) -> splat_content::content::creature_filter::Filter {
    ctx.get(FILTER).unwrap_or_default()
}

/// The back line: the destination's link and, while a draft holds it, that draft's reason.
pub(super) fn back_line(
    id: &'static str,
    word: &'static str,
    name: &'static str,
    held: Option<(&'static str, &'static str)>,
    on_back: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> Div {
    let link = kit::Button::quiet(id, format!("{word} {}", icons::HISTORY_BACK))
        .line_start()
        .name(name)
        .blocked(held.map(|(long, _)| long))
        .on_click(on_back);
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(L)
        .min_h(Density::Read.control())
        .child(link)
        .children(held.map(|(long, _)| reason(long).whitespace_nowrap()))
}

/// The name field's place in the head (`save_row::head_plan`): it ends at the roster column's
/// edge, and gives way to its actions down to `NAME_LEAST`.
pub(super) fn head_name(column: Pixels) -> Div {
    div()
        .flex_1()
        .min_w(px(crate::design::save_row::NAME_LEAST))
        .max_w((column - S * 2.0).max(Density::Scan.control()))
}

/// The name and its actions: the actions stand `L` after the name while the name keeps at least
/// `NAME_LEAST`, else they take a line of their own at the text edge. Widths alone decide it, so
/// nothing moves while the DM types.
pub(super) fn head_row(name: Div, actions: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_x(L)
        .gap_y(XS)
        .child(name)
        .child(actions)
}

/// A button's width in its wider form, as the head measures it.
pub(super) fn button_width(window: &mut Window, words: &str) -> Pixels {
    kit::measure::width(window, Type::Strong, words) + M * 2.0 + px(2.0)
}

/// The head: the back line, the name with Save and Start, the save row, the run's note.
fn head(
    view: &EditorView,
    (roster_width, content, narrow): (Pixels, Pixels, bool),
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
    let save = if view.save_primary {
        kit::Button::primary("encounter-save", "Save encounter")
    } else {
        kit::Button::secondary("encounter-save", "Save encounter")
    }
    .blocked(view.save_blocked.clone())
    .key("Ctrl+S")
    .on_click(on_page(cx, |page, ctx, active, campaigns| {
        page.editor_head_act(ctx, active, campaigns.modules(), HeadAct::Save);
    }));
    let start = if view.start_primary {
        kit::Button::primary("encounter-start", view.start_word)
    } else {
        kit::Button::secondary("encounter-start", view.start_word)
    }
    .blocked(view.start_blocked.clone())
    .hint(view.start_hint)
    .on_click(on_page(cx, |page, ctx, active, campaigns| {
        let save = page.encounter_dirty();
        page.editor_head_act(ctx, active, campaigns.modules(), HeadAct::Start { save });
    }));
    let mut actions = div()
        .flex()
        .flex_row()
        .flex_none()
        .items_center()
        .gap(S)
        .child(save);
    if view.run_open {
        actions = actions.child(
            reason("Close the open run first.")
                .whitespace_nowrap()
                .mr(S),
        );
    }
    actions = actions.child(start);
    if let Some(blocked) = view.start_another.clone() {
        actions = actions.child(row_menu(
            "encounter-start-another",
            &view.name,
            vec![
                kit::MenuItem::new("Start another fight")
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
            ],
        ));
    }
    let column = if narrow { content } else { roster_width };
    let name = head_name(column).child(
        kit::TextField::new(
            ElementId::Name(format!("encounter-name:{}", view.draft).into()),
            view.name.clone(),
        )
        .name("Encounter name")
        .placeholder("Encounter name")
        .text_type(Type::Heading)
        .focus_selected(focus)
        .on_change(cx.listener(|root: &mut SplatRoot, words: &str, _, cx| {
            root.app.encounters.edit_draft(|draft| draft.name(words));
            cx.notify();
        }))
        .on_enter(on_key(cx, |root: &mut SplatRoot| {
            root.app.encounters.ask_focus_search();
        })),
    );
    let name_row = head_row(name, actions);
    let (icon, word, color) = &view.state;
    let mut row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(S)
        .min_h(Density::Read.control())
        .child(kit::status(&kit::Status::new(
            icon.clone(),
            word.clone(),
            crate::gui::theme::color(*color),
        )));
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
    for words in [view.lock_reason, view.other_reason].into_iter().flatten() {
        row = row.child(reason(words).whitespace_nowrap().ml(S));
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
    div()
        .flex()
        .flex_col()
        .gap(XS)
        .pb(S)
        .child(back)
        .child(name_row)
        .child(row)
        .children(view.unfinished_note.map(reason))
}

/// The roster column: its heading, rows, options, loot, notes and the encounter's own groups.
fn roster_column(
    root: &mut SplatRoot,
    view: &EditorView,
    roster: &RosterView,
    owned: Option<splat_encounters_ui::encounters::model::OwnedGroups>,
    heading_shown: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let c = colors();
    let mut column = div().flex().flex_col().w_full();
    if heading_shown {
        let mut heading = kit::label("Roster", roster.count);
        if !roster.difficulty.is_empty() {
            heading = heading.child(kit::text(Type::Label, c.muted, "·"));
            for (words, word) in &roster.difficulty {
                heading = heading.child(
                    div()
                        .ty(Type::Label)
                        .text_color(if *word { c.text } else { c.muted })
                        .child(words.clone()),
                );
            }
        }
        column = column.child(
            div()
                .id("encounter-roster-heading")
                .pb(XS)
                .child(heading)
                .when_some(roster.budgets.clone(), |heading, budgets| {
                    kit::WithTooltip::with_tooltip(heading, budgets)
                }),
        );
    }
    if roster.rows.is_empty() {
        column = column.child(kit::gap(S)).child(reason(
            "No participants yet. Add the party and creatures from Add participants.",
        ));
    }
    // The actions stand `L` after the widest row's facts (a measured column); spare width lies
    // after them. Where they do not fit, the facts give way. Measured again only when the words
    // they are measured from change (a row's name, facts, mark, change or action), not on every
    // frame (`roster_columns`).
    let key = roster_columns_key(&roster.rows);
    let (widest, action) = match root.pages.encounters.roster_columns {
        Some((kept, widest, action)) if kept == key => (widest, action),
        _ => {
            let columns = measure_roster_columns(window, &roster.rows);
            root.pages.encounters.roster_columns = Some((key, columns.0, columns.1));
            columns
        }
    };
    for row in &roster.rows {
        column = column.child(roster_row(root, view, row, (widest, action), cx));
    }
    for fault in &roster.faults_after {
        column = column.child(kit::Message::new(kit::Tone::Warning, fault.clone()).small());
    }
    column = column.child(kit::gap(M));
    if let Some(sync) = &roster.sync {
        column = column.child(
            kit::Checkbox::new("encounter-sync", "Sync party with D&D Beyond", sync.on).on_click(
                cx.listener(|root: &mut SplatRoot, _, _, cx| {
                    root.app.encounters.edit_draft(|draft| draft.toggle_sync());
                    cx.notify();
                }),
            ),
        );
        if let Some(line) = &sync.line {
            let mut line_row = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_baseline()
                .gap(S)
                .child(kit::text(Type::Small, c.text, line.clone()));
            if sync.connect {
                line_row = line_row.child(
                    kit::Link::new("encounter-connect", "Connect to sync")
                        .small()
                        .on_click(cx.listener(|root: &mut SplatRoot, _, _, cx| {
                            root.ctx.set(crate::requests::OPEN_ACCOUNT_SETTINGS, true);
                            cx.notify();
                        })),
                );
            }
            column = column.child(line_row);
        }
        column = column.child(kit::help(sync.help));
    }
    column = column
        .child(
            kit::Checkbox::new(
                "encounter-repeatable",
                "Keep in Ready when played",
                roster.repeatable,
            )
            .on_click(cx.listener(|root: &mut SplatRoot, _, _, cx| {
                root.app.encounters.edit_draft(|draft| draft.toggle_repeatable());
                cx.notify();
            })),
        )
        .child(kit::help(
            "Lists this encounter under Ready to run while a fight from it is unfinished, and after it ends. Without it, a played encounter leaves Ready; History keeps it. Start fight waits while another fight goes on; an ended one closes first.",
        ))
        .child(loot_block(root, view, roster, cx))
        .child(kit::gap(M))
        .child(kit::field(
            "Read-aloud and notes",
            None,
            None,
            kit::TextEditor::new(
                ElementId::Name(format!("encounter-notes:{}", view.draft).into()),
                roster.notes.clone(),
            )
            .name("Read-aloud and notes")
            .follow_links(None)
            .placeholder(
                "What you read to the table, then your tactics. The run shows this before the first turn.",
            )
            .rows(5)
            .on_change(cx.listener(|root: &mut SplatRoot, words: &str, _, cx| {
                root.app.encounters.edit_draft(|draft| draft.notes(words));
                cx.notify();
            })),
        ));
    if let Some(owned) = owned {
        column = column.child(owned_groups(root, owned, cx));
    }
    super::common::reveal_drawn(root);
    kit::scroll_column(
        ElementId::Name(format!("encounter-roster-scroll:{}", view.draft).into()),
        column.max_w(LIST_MEASURE),
    )
}

/// The encounter's loot (`loot_field`): its heading, then the loot list, or why the note's
/// Loot section stays in the notes.
fn loot_block(
    root: &SplatRoot,
    view: &EditorView,
    roster: &RosterView,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let block = div().flex().flex_col().child(kit::heading(
        kit::Heading::Group {
            title: "Loot",
            count: roster.loot.lines.len(),
        },
        false,
    ));
    if !roster.loot.owned {
        return block.child(reason(
            "The Loot section of this note has more than a list. Edit it in Read-aloud and notes.",
        ));
    }
    block
        .child(kit::help(
            "What the party finds when this fight ends. A creature’s own loot is in its Changes.",
        ))
        .child(loot::list(
            root,
            format!("encounter:{}", view.draft),
            "the encounter".to_owned(),
            roster.loot.lines.clone(),
            LootOwner::Encounter,
            cx,
        ))
}

/// Groups for this encounter (`groups::of_encounter`): each in a card of its own with its name,
/// `Add here` and its `⋯` (Move to another encounter…, Make available to any encounter, Delete group), and its
/// fields; then `New group for this encounter`.
fn owned_groups(
    root: &SplatRoot,
    owned: splat_encounters_ui::encounters::model::OwnedGroups,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let c = colors();
    let mut block = div()
        .flex()
        .flex_col()
        .child(kit::heading(
            kit::Heading::Group {
                title: "Groups for this encounter",
                count: owned.count,
            },
            false,
        ))
        .child(kit::help(
            "They arrive when you add them to a run of this encounter. Save encounter saves them too.",
        ));
    if !owned.cards.is_empty() {
        block = block.child(kit::gap(XS));
    }
    for card in owned.cards {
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
                OwnedAct::AnyEncounter,
            )),
        );
        items.push(
            kit::MenuItem::new("Delete group")
                .icon(icons::REMOVE)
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
        .on_change(
            cx.listener(move |root: &mut SplatRoot, words: &str, _, cx| {
                root.app
                    .encounters
                    .owned_act(index, OwnedAct::Name(words.to_owned()));
                cx.notify();
            }),
        );
        let top = div()
            .flex()
            .flex_row()
            .items_center()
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
                    if adding { "Adding here" } else { "Add here" },
                )
                .icon(if adding { icons::OK } else { icons::ADD })
                .density(Density::Read)
                .selected(adding)
                .name(format!("Add creatures to {}", card.name))
                .on_click(owned_act(cx, index, OwnedAct::AddHere)),
            )
            .child(row_menu(
                ElementId::Name(format!("owned-group-menu:{}", card.fields.id).into()),
                &card.name,
                items,
            ));
        let fields = super::group::fields(root, at, &card.fields, cx);
        block = block
            .child(
                div()
                    .flex()
                    .flex_col()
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
                    .child(fields),
            )
            .child(kit::gap(S));
    }
    block.child(
        div().flex().child(
            kit::Button::secondary("owned-group-new", "New group for this encounter")
                .icon(icons::ADD)
                .density(Density::Read)
                .on_click(cx.listener(|root: &mut SplatRoot, _, _, cx| {
                    root.app.encounters.new_owned_group();
                    cx.notify();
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

/// Every word the roster's two columns are measured from, hashed.
fn roster_columns_key(rows: &[RosterRow]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    for row in rows {
        (row.title(), row.edit_word).hash(&mut hash);
        for (words, _, bloodied) in &row.parts {
            (words, bloodied).hash(&mut hash);
        }
        row.missing
            .as_ref()
            .map(|(glyph, ..)| *glyph)
            .hash(&mut hash);
        row.changed.hash(&mut hash);
        row.set_cr.is_some().hash(&mut hash);
        row.repair.as_ref().map(|(label, _)| *label).hash(&mut hash);
    }
    hash.finish()
}

/// The widest row's facts and the widest action's slot (a quiet button: its words and `S`
/// each side, `kit::Button`).
fn measure_roster_columns(window: &Window, rows: &[RosterRow]) -> (Pixels, Pixels) {
    #[cfg(test)]
    COLUMNS_MEASURED.with(|made| made.set(made.get() + 1));
    let widest = rows
        .iter()
        .map(|row| facts_width(window, row))
        .fold(px(0.0), Pixels::max);
    // Every row reserves the widest action's slot, its action at the slot's end, so each ⋯
    // stands at one x: `Edit` and `Replace…` end together.
    let action = rows
        .iter()
        .map(|row| {
            let words = row
                .repair
                .as_ref()
                .map_or(row.edit_word, |(label, _)| *label);
            kit::measure::width(window, Type::Strong, words) + S * 2.0
        })
        .fold(px(0.0), Pixels::max);
    (widest, action)
}

/// A row's facts as drawn: its name line, or its second line (its parts with their dots, the
/// fault's mark before its words, Bloodied's mark, `XP not known · Set CR` with its mark, the
/// change's mark and words).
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
    name.max(line) + px(1.0)
}

/// One roster row: its name and second line, Edit and its menu, and while open its fields and
/// its Changes, or a missing creature's replacement picker.
fn roster_row(
    root: &mut SplatRoot,
    view: &EditorView,
    row: &RosterRow,
    (widest, action_slot): (Pixels, Pixels),
    cx: &mut Context<SplatRoot>,
) -> Div {
    let c = colors();
    let key = row.key.clone();
    let mut block = div().flex().flex_col();
    for fault in &row.faults_before {
        block = block.child(kit::Message::new(kit::Tone::Warning, fault.clone()).small());
    }
    let mut line = div()
        .flex()
        .flex_row()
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
        if at > 0 {
            line = line.child(div().child(" · "));
        }
        // A missing creature's fault: its mark before its words (`⚠ Not found. …`).
        if let (Some(fault), Some((icon, fault_color, _))) = (fault_at, &row.missing)
            && fault == at
        {
            line = line.child(small_icon(icon, crate::gui::theme::color(*fault_color)).mr(XS));
        }
        if *bloodied {
            line = line.child(kit::status(&kit::Status::new(
                icons::BLOODIED,
                words.clone(),
                c.hp.bloodied,
            )));
        } else {
            let part = div().text_color(crate::gui::theme::color(*color));
            #[cfg(test)]
            let part = kit::shown_text(part, words);
            line = line.child(part.child(words.clone()));
        }
    }
    if let Some(hint) = &row.set_cr {
        // "XP not known" with the control that fixes it, in its place on the row: one part, so
        // a wrap never parts the mark from its words.
        let index = row.index;
        line = line.child(div().child(" · ")).child(
            div()
                .flex()
                .flex_row()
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
            .child(div().child(" · "))
            .child(small_icon(icons::CHANGED, c.muted).mr(XS))
            .child(
                kit::Link::new(
                    ElementId::Name(format!("roster-change:{key}").into()),
                    word.clone(),
                )
                .small()
                .on_click(cx.listener(move |root: &mut SplatRoot, _, _, cx| {
                    super::common::toggle_row(root, &open);
                    cx.notify();
                })),
            );
    }
    let facts = div()
        .flex()
        .flex_col()
        .flex_1()
        .max_w(widest)
        .min_w_0()
        .child(kit::text::one_line(Type::Strong, c.text, row.title()))
        .child(line);
    let index = row.index;
    let mut items = vec![
        kit::MenuItem::new("Edit").on_click({
            let key = key.clone();
            cx.listener(move |root: &mut SplatRoot, _, _, cx| {
                super::common::toggle_row(root, &key);
                cx.notify();
            })
        }),
        kit::MenuItem::new("Move up")
            .icon(icons::MOVE_UP)
            .blocked(row.first.then_some("Already first."))
            .on_click(roster_act(cx, RosterAct::Up(index))),
        kit::MenuItem::new("Move down")
            .icon(icons::MOVE_DOWN)
            .blocked(row.last.then_some("Already last."))
            .on_click(roster_act(cx, RosterAct::Down(index))),
        kit::MenuItem::new("Duplicate").on_click(roster_act(cx, RosterAct::Duplicate(index))),
    ];
    if let Some(label) = row.make_yours {
        items.push(
            kit::MenuItem::new(label).on_click(on_page(cx, move |page, _, active, _| {
                page.make_yours(index, active)
            })),
        );
    }
    items.push(
        kit::MenuItem::new("Remove")
            .icon(icons::REMOVE)
            .on_click(roster_act(cx, RosterAct::Remove(index))),
    );
    let action: AnyElement = match &row.repair {
        Some((label, path)) => {
            let path = path.clone();
            kit::Button::quiet(
                ElementId::Name(format!("roster-repair:{key}").into()),
                *label,
            )
            .density(Density::Read)
            .on_click(cx.listener(move |root: &mut SplatRoot, _, _, cx| {
                root.ctx
                    .set(crate::requests::OPEN_LIBRARY_REPAIR, path.clone());
                cx.notify();
            }))
            .into_any_element()
        }
        None => {
            let toggle = key.clone();
            kit::Button::quiet(
                ElementId::Name(format!("roster-edit:{key}").into()),
                row.edit_word,
            )
            .name(format!("{} {}", row.edit_word, row.name))
            .density(Density::Read)
            .selected(row.open)
            .on_click(cx.listener(move |root: &mut SplatRoot, _, _, cx| {
                super::common::toggle_row(root, &toggle);
                cx.notify();
            }))
            .into_any_element()
        }
    };
    block = block.child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(L)
            .min_h(Density::Glance.row())
            .py(XS)
            .child(kit::target(
                facts,
                format!("Facts of row {}", row.index + 1),
            ))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_none()
                    .items_center()
                    .gap(S)
                    .child(
                        div()
                            .flex()
                            .flex_row()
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
        let mut fields = div()
            .flex()
            .flex_col()
            .child(row_form(root, view, row, form, cx));
        if let Some(changes) = root.app.encounters.changes_form(&this) {
            fields = fields.child(changes::form(root, this.clone(), changes, cx));
        }
        block = block.child(super::common::revealed_form(root, &this, fields));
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
    block.child(kit::rule())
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
    let side_row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(S)
        .child(reason("Side"))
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
    // How many of the creature come to the fight: the shared stepper for a count, as a group's
    // member has it. A party member counts once, and has none.
    let side_row = match form.count {
        Some(count) => {
            let count_key = key.clone();
            side_row.child(reason("Count")).child(
                kit::Stepper::new(
                    ElementId::Name(format!("roster-count:{key}").into()),
                    format!("How many of {}", row.name),
                    i64::try_from(count).unwrap_or(i64::MAX),
                    1..=i64::try_from(splat_content::content::encounter_group::MAX_COUNT)
                        .unwrap_or(i64::MAX),
                )
                .grouped()
                .on_change(cx.listener(
                    move |root: &mut SplatRoot, number: &i64, _, cx| {
                        let number = u64::try_from(*number).unwrap_or(1);
                        root.app
                            .encounters
                            .edit_draft(|draft| draft.count(&count_key, number));
                        cx.notify();
                    },
                )),
            )
        }
        None => side_row,
    };
    let group_key = key.clone();
    let mut values = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(S)
        .child(
            kit::TextField::new(
                ElementId::Name(format!("roster-group:{}:{key}", view.draft).into()),
                form.group.clone(),
            )
            .name("Initiative group (optional)")
            .placeholder("Initiative group")
            .width(px(120.0))
            .on_change(
                cx.listener(move |root: &mut SplatRoot, words: &str, _, cx| {
                    root.app
                        .encounters
                        .edit_draft(|draft| draft.initiative_group(&group_key, words));
                    cx.notify();
                }),
            ),
        );
    for (field, label, value) in form.values.iter().copied() {
        let toggle_key = key.clone();
        values = values.child(
            kit::Checkbox::new(
                ElementId::Name(format!("roster-value:{field}:{key}").into()),
                label,
                value.is_some(),
            )
            .on_click(cx.listener(move |root: &mut SplatRoot, _, _, cx| {
                let next = if value.is_some() { None } else { Some(0) };
                root.app
                    .encounters
                    .edit_draft(|draft| draft.value(&toggle_key, field, next));
                cx.notify();
            })),
        );
        if let Some(value) = value {
            let value_key = key.clone();
            // The shared stepper (0 and up): the well keeps the DM's words while they type.
            values = values.child(
                kit::Stepper::new(
                    ElementId::Name(format!("roster-number:{field}:{key}").into()),
                    label,
                    value,
                    0..=i64::MAX,
                )
                .well(px(64.0))
                .on_change(cx.listener(
                    move |root: &mut SplatRoot, number: &i64, _, cx| {
                        root.app
                            .encounters
                            .edit_draft(|draft| draft.value(&value_key, field, Some(*number)));
                        cx.notify();
                    },
                )),
            );
        }
    }
    div()
        .flex()
        .flex_col()
        .gap(XS)
        .pb(S)
        .child(side_row)
        .child(values)
        .child(kit::help(form.help))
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
    (focus, heading, summary): (bool, bool, Option<&str>),
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let c = colors();
    let group = matches!(add.party, PartyButton::None);
    let mut head = div().flex().flex_col().gap(XS);
    if heading {
        head = head.child(div().pb(XS).child(kit::label(
            if group {
                "Add creatures"
            } else {
                "Add participants"
            },
            0,
        )));
    }
    head = head.child(kit::help(if group {
        "From this campaign and the packages it uses. Party members go on an encounter’s roster."
    } else {
        splat_encounters_ui::encounters::PARTY_SOURCE
    }));
    head = match add.party {
        PartyButton::None => head,
        PartyButton::InRoster => head.child(kit::status(&kit::Status::new(
            icons::OK,
            "Party in roster",
            c.muted,
        ))),
        PartyButton::Add { blocked } => head
            .child(
                div().flex().child(
                    kit::Button::secondary("encounter-add-party", "Add party")
                        .icon(icons::PARTY)
                        .blocked(blocked)
                        .on_click(cx.listener(|root: &mut SplatRoot, _, _, cx| {
                            root.app.encounters.add_party();
                            cx.notify();
                        })),
                ),
            )
            .children(blocked.map(reason)),
    };
    if let Some(target) = &add.adding_to {
        head = head.child(reason(format!("Adding to {target}")));
    }
    let name = if group {
        "Find a creature"
    } else {
        "Find a creature or party member"
    };
    head = head.child(search(add, choices, focus, name, window, cx));
    if !group {
        // T8: a creature that is in no package, made up here without leaving the encounter.
        head = head.child(
            div().flex().child(
                kit::Button::quiet("encounter-new-creature", "New creature")
                    .line_start()
                    .hint("Make up a creature for this campaign, then add it")
                    .on_click(cx.listener(|root: &mut SplatRoot, _, _, cx| {
                        root.app.encounters.new_creature();
                        cx.notify();
                    })),
            ),
        );
    }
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
        head = head.child(kit::text(
            Type::Small,
            c.muted,
            "No exact match. These names are close.",
        ));
    }
    for (at, unused) in unused.iter().enumerate() {
        let (package, entry) = (unused.package, unused.entry);
        head = head.child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_baseline()
                .gap(S)
                // The words wrap at the column's edge; they never run past it.
                .child(kit::text(Type::Small, c.muted, unused.words.clone()).min_w_0())
                .child(
                    kit::Link::new(ElementId::Name(format!("use-it:{at}").into()), "Use it")
                        .small()
                        .name(format!("Use it: {}", unused.words))
                        .on_click(cx.listener(move |root: &mut SplatRoot, _, _, cx| {
                            root.ctx
                                .set(crate::requests::USE_PACKAGE_ENTRY, (package, entry));
                            cx.notify();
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
    let mut files = div().flex().flex_col().gap(XS);
    for (position, (path, words, help)) in repair.files.iter().enumerate() {
        let path = path.clone();
        files = files.child(
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(XS)
                .child(
                    kit::Button::secondary(
                        ElementId::Name(format!("separate-copy:{at}:{position}").into()),
                        words.clone(),
                    )
                    .density(Density::Read)
                    .on_click(cx.listener(
                        move |root: &mut SplatRoot, _, _, cx| {
                            let ctx = root.ctx.clone();
                            root.app.encounters.separate_copy(&ctx, &path);
                            cx.notify();
                        },
                    )),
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
    let mut field = div().flex().flex_row().items_center().gap(S).child(
        div().flex_1().child(
            keys.field(
                kit::TextField::new("encounter-search", add.search.clone())
                    .search()
                    .name(name)
                    .placeholder("Find a creature by name or detail…")
                    .focus_selected(focus)
                    .on_change(cx.listener(|root: &mut SplatRoot, words: &str, _, cx| {
                        root.app.encounters.set_search(words);
                        root.pages.encounters.results.reset();
                        cx.notify();
                    }))
                    .on_enter(on_key(cx, move |root: &mut SplatRoot| {
                        root.app
                            .encounters
                            .add_best_match(roster, &results, close_names);
                    })),
                cx,
            ),
        ),
    );
    if !add.search.is_empty() {
        field = field.child(
            kit::Button::quiet("encounter-search-clear", "Clear")
                .density(Density::Read)
                .on_click(cx.listener(|root: &mut SplatRoot, _, _, cx| {
                    root.app.encounters.set_search("");
                    cx.notify();
                })),
        );
    }
    // The results' order: by name (the search's ranking) or by challenge rating.
    let sorts = [ResultSort::Name, ResultSort::Cr];
    let sort = kit::Segmented::new(
        "encounter-result-sort",
        ["Name", "CR"],
        sorts.iter().position(|sort| *sort == add.sort).unwrap_or(0),
    )
    .small()
    .on_select(cx.listener(move |root: &mut SplatRoot, at: &usize, _, cx| {
        root.app.encounters.set_result_sort(sorts[*at]);
        cx.notify();
    }));
    div().flex().flex_col().gap(XS).child(field).child(
        div()
            .flex()
            .flex_row()
            .items_start()
            .gap(S)
            .child(div().flex_1().min_w_0().child(super::filter::bar(
                &add.filter,
                choices,
                window,
                cx,
            )))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(XS)
                    .child(kit::text(Type::Small, colors().muted, "Sort"))
                    .child(sort),
            ),
    )
}

/// Add participants: its head, then the results in a virtual list that fills the column.
pub(super) fn add_column(
    add: &AddView,
    offers: Offers<'_>,
    choices: Option<&super::filter::Choices>,
    (focus, heading): (bool, bool),
    (root, columns): (&mut SplatRoot, ResultColumns),
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    add_column_with(
        add,
        offers,
        choices,
        (focus, heading, None),
        (root, columns),
        window,
        cx,
    )
}

/// The results' columns (layout PR 4, `design::Columns`): the actions start `L` after the widest
/// facts of every result, so each `Add` keeps its x as the DM scrolls. When the widest facts, `L`
/// and the widest action do not fit the room, every row's action wraps under its facts instead,
/// so no fact is ever cut under a button.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ResultColumns {
    /// The facts' width: the widest facts, or the whole room when the actions wrap.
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
                            kit::measure::width(window, Type::Small, why) + Type::Small.size() + XS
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
    // The widest action: `Add`, blocked, with the quiet `Open in World` beside it
    // (`creature_actions_width`), so a row whose action changes keeps the column where it was.
    let action = button_width(window, "Add")
        + S
        + kit::measure::width(window, Type::Strong, "Open in World")
        + S * 2.0;
    // The results keep the scroll bar's lane whether or not the bar shows.
    let room = room - crate::gui::theme::SCROLL_BAR_WIDTH;
    if widest + L + action > room + px(0.5) {
        ResultColumns {
            facts: room.max(px(0.0)),
            wrapped: true,
        }
    } else {
        ResultColumns {
            facts: widest,
            wrapped: false,
        }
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
    kit::drag::target(
        place,
        move |entry: &kit::drag::Entry, cx: &gpui::App| {
            page.upgrade().is_some_and(|page| {
                page.read(cx)
                    .app
                    .encounters
                    .drop_adds(roster, entry)
                    .is_some()
            })
        },
        |_| kit::drag::Mark::Into,
        cx.listener(
            move |root: &mut SplatRoot, entry: &kit::drag::Entry, _, cx| {
                if root.app.encounters.add_dropped(roster, entry) {
                    cx.notify();
                }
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
    div()
        .flex()
        .flex_col()
        .size_full()
        .child(div().flex_none().child(add_head(
            add,
            offers,
            choices,
            (focus, heading, summary),
            window,
            cx,
        )))
        .child(div().flex_1().min_h_0().pt(S).child(results(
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
        let body = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .justify_center()
            .items_baseline()
            .gap(XS)
            .child(kit::text(Type::Body, c.muted, words))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_baseline()
                    .child(
                        kit::Link::new("encounter-packages", "Campaign → Packages").on_click(
                            cx.listener(|root: &mut SplatRoot, _, _, cx| {
                                root.ctx.set(crate::requests::OPEN_CAMPAIGN_PACKAGES, true);
                                cx.notify();
                            }),
                        ),
                    )
                    .child(kit::text(Type::Body, c.muted, ".")),
            );
        return kit::target(
            kit::empty_state(icons::SEARCH, "No creatures match", "", Some(body)),
            "No creatures match",
        )
        .into_any_element();
    }
    let rows: Arc<Vec<ResultRow>> = add.results.clone();
    let status = rows.iter().any(|row| row.unavailable.is_some());
    let roster = add.roster;
    let list = result_keys(add).fill(
        "encounter-results",
        "Results",
        root,
        cx.processor(
            move |_root: &mut SplatRoot, range: std::ops::Range<usize>, window, cx| {
                range
                    .filter_map(|at| {
                        rows.get(at)
                            .map(|row| result_row(row, (status, columns, roster), window, cx))
                    })
                    .collect::<Vec<_>>()
            },
        ),
        cx,
    );
    div()
        .flex()
        .flex_col()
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
                root.app
                    .encounters
                    .add_result(roster, result.id, result.party);
                cx.notify();
            }
        },
    )
    .rows(
        move |root: &mut SplatRoot| results_index(root, roster),
        move |root: &mut SplatRoot, id| result_commands(root, roster, id),
    )
}

/// A result's menu: Add, Open in Lookup, and Open in World for one that cannot be added.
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
    let (id, party) = (result.id, result.party);
    let mut commands = Vec::new();
    if !result.in_roster {
        commands.push(
            kit::RowCommand::menu("Add", move |root: &mut SplatRoot, _, cx| {
                root.app.encounters.add_result(roster, id, party);
                cx.notify();
            })
            .blocked(result.unavailable.clone()),
        );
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

/// One result: its name (it opens the entry in Lookup) and stats, or why it cannot be added,
/// then Add (with `Open in World` when it cannot), or `In roster`. The action starts `L` after
/// the widest facts, or on a line of its own under the facts when the columns wrap.
fn result_row(
    row: &ResultRow,
    (status, columns, roster): (bool, ResultColumns, Roster),
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let detail: AnyElement = match &row.unavailable {
        // The warning wraps in the two lines its row keeps; it is never cut short in one.
        Some(why) => div()
            .flex()
            .flex_row()
            .items_start()
            .gap(XS)
            .max_h(Type::Small.line() * 2.0)
            .overflow_hidden()
            .child(small_icon(icons::WARN, c.result.warning))
            .child(div().flex_1().min_w_0().child(kit::text(
                Type::Small,
                c.result.warning,
                why.clone(),
            )))
            .into_any_element(),
        None => div()
            .flex()
            .flex_row()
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
        let add = kit::Button::secondary(ElementId::Name(format!("add:{}", row.id).into()), "Add")
            .name(format!("Add {}", row.name))
            .density(Density::Read)
            .blocked(row.unavailable.clone())
            .on_click(cx.listener(move |root: &mut SplatRoot, _, _, cx| {
                root.app.encounters.add_result(roster, id, party);
                cx.notify();
            }));
        let mut action = div().flex().flex_row().items_center().gap(S).child(add);
        if row.unavailable.is_some() {
            let creature = row.id;
            action = action.child(
                kit::Button::quiet(
                    ElementId::Name(format!("open-in-world:{}", row.id).into()),
                    "Open in World",
                )
                .density(Density::Read)
                .on_click(cx.listener(move |root: &mut SplatRoot, _, _, cx| {
                    root.ctx
                        .set(crate::requests::REVEAL_ENCOUNTER_NPC, creature);
                    cx.notify();
                })),
            );
        }
        action.into_any_element()
    };
    // Never wider than the row: a long name ends in `…` at the list's edge.
    let facts = div()
        .flex()
        .flex_col()
        .flex_none()
        .w(columns.facts)
        .max_w_full()
        .min_w_0()
        .child(
            div()
                .flex()
                .flex_row()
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
            .child(div().flex().flex_row().child(action))
            .into_any_element()
    } else {
        row_box
            .flex_row()
            .items_center()
            .gap(L)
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
        height += Type::Small.line();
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
