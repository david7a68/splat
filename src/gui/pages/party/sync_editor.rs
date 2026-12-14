//! The combat sync sheet editor, drawn once for both places that show
//! it: the Party page's Sync tab and the run's Correct tab (`D&D Beyond combat
//! sync`). Its state words and Check now, each conflict with its two choices, then,
//! after a read, every value Splat can send with − and +: HP, temporary HP, the maximum HP
//! modifier, death saves and inspiration; rests and recovery; the sheet's conditions; spell
//! slots and limited uses spent; the purse; the inventory; companions and summons.
//!
//! The values and their acts are the sync's own (`combat_sync::view`): a change goes half a
//! second after the DM stops. In the run, the run's frame logic takes each change into the
//! participant with a named Undo step.
use crate::gui::kit::{self, Button, Checkbox, Link, Section, Stepper, stepper};
use crate::gui::theme::{Density, L, READER_MEASURE, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons};
use gpui::{
    AnyElement, Context, Div, ElementId, IntoElement, ParentElement, Pixels, SharedString, Styled,
    Window, div, prelude::*, px,
};
use splat_party::combat_sync::CombatSync;
use splat_party::combat_sync::view::{Editor, Field, Named, Rest, Row, Step};

/// Where the editor is, and so which sync its controls change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Host {
    /// The Party page's selected character (`Party::combat`).
    Party(splat_party::party::SheetOwner),
    /// The run's participant at this row (`Run::syncs`).
    Run(usize),
}

impl Host {
    /// Change this host's sync, when it has one.
    fn with(self, root: &mut SplatRoot, act: impl FnOnce(&mut CombatSync)) {
        match self {
            Host::Party(owner) => {
                if let Some(sync) = root.app.party.editor_mut(owner) {
                    act(sync);
                }
            }
            Host::Run(index) => {
                if let Some(run) = root.app.encounters.run_mut()
                    && let Some(sync) = run.syncs.get_mut(&index)
                {
                    act(sync);
                }
            }
        }
    }

    /// A control's id, apart from the other host's.
    fn id(self, part: impl std::fmt::Display) -> ElementId {
        ElementId::Name(SharedString::from(match self {
            Host::Party(owner) => {
                format!("party-sync-{}-{}-{part}", owner.campaign, owner.character)
            }
            Host::Run(index) => format!("run-sync-{index}-{part}"),
        }))
    }
}

/// Both switches stop the entire group. Do not let a request already on
/// its way read like an edit that is still safe to cancel.
pub(crate) fn stop_dialog(
    pending: &splat_party::combat_sync::StopSync,
    title: &'static str,
    answer: impl Fn(&mut SplatRoot, bool) + Copy + 'static,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let cancel = kit::on_edit(cx, move |root, _: &()| answer(root, false));
    let mut dialog =
        kit::Dialog::new("stop-sync", title).on_escape(move |window, cx| cancel(&(), window, cx));
    if !pending.changes.is_empty() {
        dialog = dialog.child(kit::body_text(format!(
            "D&D Beyond has not confirmed changes for {}. Splat keeps the edits here. When you start sync again, Splat reads each sheet and asks about differences.",
            pending.changes.join(", ")
        )));
    }
    if !pending.queued.is_empty() {
        dialog = dialog.child(kit::body_text(format!(
            "Splat will cancel these requests before sending them. {}.",
            pending.queued.join(", ")
        )));
    }
    if !pending.sent.is_empty() {
        dialog = dialog.child(kit::body_text(format!(
            "These requests may still finish. {}. Check the sheets before you try again.",
            pending.sent.join(", ")
        )));
    }
    dialog
        .action(
            Button::secondary("cancel-stop-sync", "Cancel")
                .on_click(kit::clicked(cx, move |root| answer(root, false))),
        )
        .action(
            Button::primary("confirm-stop-sync", "Stop sync")
                .on_click(kit::clicked(cx, move |root| answer(root, true))),
        )
        .present(window, cx)
}

/// This character's sync result (`CombatSync::footer_messages`: the last sheet action, taken,
/// failed or dropped by Stop sync), as its pane's footer lines: the one part for the Party
/// sheet and the run's Correct tab. Its Dismiss goes back to this host's sync, so another
/// character's pane never shows or ends it.
pub(crate) fn result(
    host: Host,
    sync: Option<&CombatSync>,
    scope: &kit::UndoScope,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let Some(sync) = sync else {
        return Vec::new();
    };
    let frame = crate::design::outcome::PaneFrame::new();
    let mut messages = crate::design::outcome::Messages::new();
    sync.footer_messages(&frame, &mut messages);
    kit::messages::lines(
        host.id("result"),
        scope,
        messages.into_plain(),
        kit::messages::handler(cx, move |root, press, _, cx| {
            host.with(root, |sync| sync.footer_press(Some(press)));
            cx.notify();
        }),
    )
}

/// The whole panel. `sync` is the host's sync, or `None` for a run row that has none yet.
pub(crate) fn panel(
    host: Host,
    sync: Option<&CombatSync>,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let unstarted = CombatSync::default();
    let sync = sync.unwrap_or(&unstarted);
    let mut column = kit::v_flex().gap(XS);
    if !sync.enabled {
        if let Some(error) = &sync.error {
            column = column.child(kit::text(Type::Body, c.result.error, error.clone()));
        }
        return column.child(kit::help(match host {
            Host::Party(_) => "Turn on Combat sync for the party to edit linked sheets. Each fight has its own sync setting.",
            Host::Run(_) => "Choose Sync party to read and update all linked sheets in this fight.",
        })).into_any_element();
    }
    if matches!(host, Host::Run(_)) {
        column = column.child(kit::status(&kit::Status::of(
            &crate::encounter_run::view::sync_status(sync.state()),
        )));
    }
    if let Some(error) = &sync.error {
        column = column.child(kit::text(Type::Body, c.result.error, error.clone()));
    }
    // A background read uses the existing line. Nothing above the steppers
    // can appear or disappear just because a request is in progress.
    let state = if sync.busy() {
        "Checking…"
    } else if sync.dirty() {
        "Local changes pending"
    } else {
        "Checks every 15 seconds"
    };
    column = column.child(
        kit::h_flex()
            .gap(S)
            .child(
                Button::secondary(host.id("check-now"), "Check now")
                    .density(Density::Read)
                    .blocked(sync.busy().then_some("Wait for the current sheet read."))
                    .on_click(kit::clicked(cx, move |root| {
                        host.with(root, CombatSync::check_now);
                    })),
            )
            .child(kit::secondary_text(state).whitespace_nowrap()),
    );
    column = column.child(conflicts(host, sync, None, true, cx));
    let Some(editor) = sync.editor() else {
        // The heading says the state (`Waiting for the first sheet read`); this says the next
        // step.
        return column
            .child(
                kit::wrapping_row()
                    .max_w(READER_MEASURE)
                    .child(kit::secondary_text(
                        "If the first sheet read does not come, check the connection in ",
                    ))
                    .child(Link::new(host.id("settings"), "Settings").small().on_click(
                        cx.listener(|root, _, _, cx| {
                            root.app.settings.focus_sign_in();
                            root.app.settings_tab = crate::SettingsTab::Account;
                            root.show_page(crate::Page::Settings, cx);
                        }),
                    ))
                    .child(kit::secondary_text(".")),
            )
            .into_any_element();
    };
    // Say once, at the top, which values can change and what a change does.
    let (icon, color, words) = if editor.writable {
        (
            icons::EDIT,
            c.accent,
            "Values with − and + are editable. Splat sends a change to D&D Beyond half a second after you stop, then reads the sheet to confirm it.",
        )
    } else {
        (
            icons::READ_ONLY,
            c.sync.read_only,
            "This sign-in can read the character but cannot change the sheet on D&D Beyond.",
        )
    };
    column = column.child(
        kit::flex_row()
            .items_start()
            .gap(XS)
            .child(kit::icon(icon, Type::Small, color))
            .child(div().flex_1().min_w_0().child(kit::help(words))),
    );
    let max_hp = sync.max_hp().unwrap_or(0);
    column
        .child(life(host, &editor, max_hp, window, cx))
        .child(rests(host, sync, editor.writable, window, cx))
        .child(sections(host, &editor, window, cx))
        .child(kit::help(
            "Concentration, custom effects, initiative and DM notes stay in Splat. D&D Beyond has no place for them.",
        ))
        .into_any_element()
}

/// Each conflict: its title as a warning status (after `name` in the run's form), the sheet's
/// words when `explanation`, both values, and Use and Keep (`CombatSync::conflicts`).
pub(crate) fn conflicts(
    host: Host,
    sync: &CombatSync,
    name: Option<&str>,
    explanation: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let mut block = kit::v_flex().gap(XS);
    for row in sync.conflict_rows() {
        let title = match name {
            Some(name) => format!("{name} · {}", row.title),
            None => row.title.clone(),
        };
        let (use_key, keep_key) = (row.key.clone(), row.key.clone());
        block = block
            .child(kit::status(&kit::Status::new(
                icons::WARN,
                title,
                c.sync.conflict,
            )))
            .when(explanation, |block| {
                block.child(
                    kit::text(Type::Small, c.text, row.message.clone()).max_w(READER_MEASURE),
                )
            })
            .child(
                kit::v_flex()
                    .gap(px(2.0))
                    .child(value_line("Splat", row.splat.clone()))
                    .child(value_line("D&D Beyond", row.beyond.clone())),
            )
            .child(
                kit::flex_row()
                    .flex_wrap()
                    .gap(XS)
                    .child(
                        Button::secondary(
                            host.id(format!("conflict-use-{}", row.key)),
                            row.use_label.clone(),
                        )
                        .name("Use D&D Beyond values")
                        .hint(row.use_label.clone())
                        .density(Density::Read)
                        .blocked(row.busy)
                        .on_click(kit::clicked(cx, move |root| {
                            host.with(root, |sync| sync.use_remote(&use_key));
                        })),
                    )
                    .child(
                        Button::secondary(
                            host.id(format!("conflict-keep-{}", row.key)),
                            row.keep_label.clone(),
                        )
                        .name("Keep Splat values and retry")
                        .hint(row.keep_label.clone())
                        .density(Density::Read)
                        .blocked(row.keep_blocked)
                        .on_click(kit::clicked(cx, move |root| {
                            host.with(root, |sync| sync.keep_local(&keep_key));
                        })),
                    ),
            );
    }
    block.into_any_element()
}

/// `Splat  58/62 HP, 0 temporary HP`: a muted label and its value.
fn value_line(label: &'static str, value: String) -> Div {
    let c = colors();
    kit::flex_row()
        .items_baseline()
        .gap(L)
        .child(
            div()
                .w(px(80.0))
                .flex_none()
                .child(kit::secondary_text(label)),
        )
        .child(kit::text(Type::Strong, c.text, value))
}

/// A muted capital label over a block.
fn block_label(words: &'static str) -> Div {
    div()
        .pt(L)
        .pb(XS)
        .child(kit::text(Type::Label, colors().muted, words))
}

/// The well that holds the widest of `values`.
fn well(window: &Window, values: impl IntoIterator<Item = i64>) -> Pixels {
    stepper::well_for(
        window,
        values.into_iter().map(stepper::digits).max().unwrap_or(1),
    )
}

/// The label column of a grid: its widest label in `ty`, then `L` before the value.
fn label_column(window: &Window, ty: Type, labels: impl IntoIterator<Item = String>) -> Pixels {
    labels
        .into_iter()
        .map(|label| kit::measure::width(window, ty, &label))
        .fold(px(0.0), Pixels::max)
        + L
}

/// One value's stepper, its change sent to the host's sync, then its small note.
fn stepper_and_note(
    host: Host,
    step: &Step,
    well: Pixels,
    writable: bool,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let changed = step.clone();
    kit::h_flex()
        .gap(S)
        .child(
            Stepper::new(
                host.id(format!("{}-{}", step.key, field_word(step.field))),
                step.name.clone(),
                step.value,
                step.range.clone(),
            )
            .well(well)
            .blocked((!writable).then_some("This sign-in cannot change the sheet on D&D Beyond."))
            .on_change(crate::gui::kit::on_edit(cx, move |root, value: &i64| {
                host.with(root, |sync| sync.step(&changed, *value));
            })),
        )
        .children(step.note.clone().map(kit::help))
}

/// A field's word in a control's id.
fn field_word(field: Field) -> &'static str {
    match field {
        Field::Value(field) => field,
        Field::CurrentHp => "current",
        Field::Exhaustion => "exhaustion",
    }
}

/// One grid row: its label in the label column, then the value.
fn grid_row(label_width: Pixels, label: Option<Div>, value: impl IntoElement) -> Div {
    kit::h_flex()
        .min_h(Density::Read.control())
        .child(
            div()
                .w(label_width)
                .flex_none()
                .children(label.map(IntoElement::into_any_element)),
        )
        .child(div().flex_1().min_w_0().child(value))
}

/// A grid of steps: a `Body` label, then the stepper, every well one width.
fn step_grid(
    host: Host,
    steps: &[Step],
    writable: bool,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let well = well(window, steps.iter().map(|step| step.value));
    let labels = label_column(window, Type::Body, steps.iter().map(|s| s.label.clone()));
    let mut grid = kit::v_flex().gap(XS);
    for step in steps {
        grid = grid.child(grid_row(
            labels,
            Some(kit::body_text(step.label.clone())),
            stepper_and_note(host, step, well, writable, cx),
        ));
    }
    grid
}

/// HP, temporary HP, the maximum HP modifier, death saves and inspiration.
fn life(
    host: Host,
    editor: &Editor,
    max_hp: i64,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let steps = editor.life.iter().filter_map(|row| match row {
        Row::Step(step) => Some(step),
        _ => None,
    });
    let well = well(
        window,
        steps
            .clone()
            .filter(|step| !matches!(step.field, Field::Value("successCount" | "failCount")))
            .map(|step| step.value)
            .chain([max_hp]),
    );
    let labels = label_column(
        window,
        Type::Body,
        editor.life.iter().filter_map(|row| match row {
            Row::Step(step) => Some(step.label.clone()),
            Row::Inspiration(_) => Some("Inspiration".to_owned()),
            Row::Help(_) => None,
        }),
    );
    let writable = editor.writable;
    let mut grid = kit::v_flex().gap(XS);
    for row in &editor.life {
        grid = grid.child(match row {
            Row::Step(step) => grid_row(
                labels,
                Some(kit::body_text(step.label.clone())),
                stepper_and_note(host, step, well, writable, cx),
            ),
            Row::Help(words) => grid_row(labels, None, kit::help(*words)),
            Row::Inspiration(on) => {
                let on = *on;
                let mut check = Checkbox::new(host.id("inspiration"), "Has inspiration", on);
                if writable {
                    check = check.on_click(kit::clicked(cx, move |root| {
                        host.with(root, |sync| sync.set_inspiration(!on));
                    }));
                } else {
                    check = check.blocked(Some(READ_ONLY));
                }
                grid_row(labels, Some(kit::body_text("Inspiration")), check)
            }
        });
    }
    kit::v_flex().child(block_label("Hit points")).child(grid)
}

/// Why a control of a read-only sheet does not change.
const READ_ONLY: &str = "This sign-in cannot edit this character on D&D Beyond.";

/// Short rest, long rest and restore to life. D&D Beyond applies each one itself.
fn rests(
    host: Host,
    sync: &CombatSync,
    writable: bool,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let mut block = kit::v_flex()
        .gap(XS)
        .child(block_label("Rests and recovery"));
    let (take_label, note, reset, long) = match sync.rest() {
        Rest::Choose { blocker, restore } => {
            let mut buttons = kit::flex_row()
                .flex_wrap()
                .gap(S)
                .child(
                    Button::secondary(host.id("short-rest"), "Short rest…")
                        .icon(icons::SHORT_REST)
                        .density(Density::Read)
                        .blocked(blocker)
                        .on_click(kit::clicked(cx, move |root| {
                            host.with(root, |sync| sync.open_rest(false));
                        })),
                )
                .child(
                    Button::secondary(host.id("long-rest"), "Long rest…")
                        .icon(icons::LONG_REST)
                        .density(Density::Read)
                        .blocked(blocker)
                        .on_click(kit::clicked(cx, move |root| {
                            host.with(root, |sync| sync.open_rest(true));
                        })),
                );
            // Restore to life is for a character at 0 HP, as on the sheet.
            if restore {
                for (full, label) in [
                    (true, "Restore to life with full HP"),
                    (false, "Restore to life with 1 HP"),
                ] {
                    buttons = buttons.child(
                        Button::secondary(host.id(format!("restore-{full}")), label)
                            .density(Density::Read)
                            .blocked(blocker)
                            .on_click(cx.listener(move |root, _, _, cx| {
                                host.with(root, |sync| {
                                    let _ = sync.restore_life(full);
                                });
                                cx.notify();
                            })),
                    );
                }
            }
            return block.child(buttons).child(kit::help(
                "A rest goes to D&D Beyond once, when you take it. D&D Beyond resets the resources by its own rules.",
            ));
        }
        Rest::Short {
            dice,
            reset_max_hp_bonus,
            blocker,
        } => {
            let spends = dice.iter().any(|(_, step)| step.value > 0);
            let well = stepper::well_for(window, 2);
            let labels = label_column(
                window,
                Type::Body,
                dice.iter().map(|(_, s)| s.label.clone()),
            );
            let mut grid = kit::v_flex().gap(XS);
            for (hit, step) in dice {
                let class = hit.class;
                grid = grid.child(grid_row(
                    labels,
                    Some(kit::body_text(step.label.clone())),
                    kit::h_flex()
                        .gap(S)
                        .child(
                            Stepper::new(
                                host.id(format!("rest-dice-{class}")),
                                step.name.clone(),
                                step.value,
                                step.range.clone(),
                            )
                            .well(well)
                            .blocked(
                                (!writable).then_some(
                                    "This sign-in cannot change the sheet on D&D Beyond.",
                                ),
                            )
                            .on_change(crate::gui::kit::on_edit(cx, move |root, value: &i64| {
                                host.with(root, |sync| sync.set_rest_dice(class, *value));
                            })),
                        )
                        .children(step.note.clone().map(kit::help)),
                ));
            }
            block = block
                .child(kit::heading(kit::Heading::Panel("Short rest"), true))
                .child(kit::secondary_text("Hit Dice to spend"))
                .child(grid);
            (
                "Take short rest",
                if spends {
                    "This marks the Hit Dice as spent. Add the HP that they give in Current HP."
                } else {
                    "This spends no Hit Dice."
                },
                (reset_max_hp_bonus, blocker),
                None,
            )
        }
        Rest::Long {
            reset_max_hp_bonus,
            reduce_exhaustion,
            blocker,
        } => {
            block = block.child(kit::heading(kit::Heading::Panel("Long rest"), true));
            (
                "Take long rest",
                "D&D Beyond restores HP, hit dice, spell slots and resources by its own rules.",
                (reset_max_hp_bonus, blocker),
                Some(reduce_exhaustion),
            )
        }
    };
    let (reset, blocker) = reset;
    block = block.child(
        Checkbox::new(
            host.id("rest-reset"),
            "Reset the maximum HP modifier to 0",
            reset,
        )
        .on_click(kit::clicked(cx, move |root| {
            host.with(root, |sync| sync.set_rest_reset(!reset));
        })),
    );
    if let Some(reduce) = long {
        block = block.child(
            Checkbox::new(
                host.id("rest-exhaustion"),
                "Reduce Exhaustion by one level",
                reduce,
            )
            .on_click(kit::clicked(cx, move |root| {
                host.with(root, |sync| sync.set_rest_exhaustion(!reduce));
            })),
        );
    }
    let target = sync.record().map_or_else(
        || "this character".to_owned(),
        |sheet| sheet.definition.splat_name.clone(),
    );
    block
        .child(kit::help(note))
        .child(kit::help(format!(
            "Send this rest for {target} to D&D Beyond? You cannot undo it."
        )))
        .child(
            kit::wrapping_row()
                .gap(L)
                .child(
                    Button::quiet(host.id("cancel-rest"), "Cancel")
                        .line_start()
                        .density(Density::Read)
                        .on_click(kit::clicked(cx, move |root| {
                            host.with(root, CombatSync::cancel_rest);
                        })),
                )
                .child(
                    Button::destructive(host.id("take-rest"), take_label)
                        .density(Density::Read)
                        .blocked(blocker)
                        .on_click(cx.listener(move |root, _, _, cx| {
                            host.with(root, |sync| {
                                let _ = sync.take_rest();
                            });
                            cx.notify();
                        })),
                ),
        )
        .relative()
        .child(kit::on_prepaint(move |bounds, window, cx| {
            // Reveal the whole form once when it opens, then let the DM scroll freely.
            let seen = window
                .use_keyed_state(host.id("rest-open"), cx, |_, _| std::cell::Cell::new(false));
            if !seen.read(cx).replace(true) {
                kit::reveal::ask(bounds, kit::reveal::Align::Least, window, cx);
            }
        }))
}

/// The caret sections: conditions, slots, limited uses, purse, inventory, companions. Each keeps
/// whether it is open under its id (closed at first).
fn sections(host: Host, editor: &Editor, window: &Window, cx: &mut Context<SplatRoot>) -> Div {
    let writable = editor.writable;
    let mut column = kit::v_flex().gap(XS).pt(S);
    // Sheet conditions: a box for each official condition, then the Exhaustion level on its own
    // line, so a stepper never runs off a narrow column.
    let mut conditions = Section::new(host.id("section-conditions"), "Sheet conditions", false);
    if let Some(present) = &editor.conditions {
        let mut boxes = kit::flex_row().flex_wrap().gap_x(L).gap_y(XS);
        for (id, name, on) in present.present.iter().copied() {
            let mut check = Checkbox::new(host.id(format!("condition-{id}")), name, on);
            if writable {
                check = check.on_click(kit::clicked(cx, move |root| {
                    host.with(root, |sync| sync.set_condition(id, !on));
                }));
            } else {
                check = check.blocked(Some(READ_ONLY));
            }
            boxes = boxes.child(check);
        }
        conditions = conditions.child(boxes);
        if let Some(step) = &present.exhaustion {
            let well = well(window, [step.value]);
            conditions = conditions.child(labelled(
                host,
                step,
                label_column(window, Type::Small, [step.label.clone()]),
                well,
                writable,
                cx,
            ));
        }
    }
    column = column.child(conditions);
    column = column.child(
        Section::new(host.id("section-slots"), "Spell slots spent", false).child(step_grid(
            host,
            &editor.slots,
            writable,
            window,
            cx,
        )),
    );
    column = column.child(
        Section::new(host.id("section-limited"), "Limited uses spent", false).child(step_grid(
            host,
            &editor.limited,
            writable,
            window,
            cx,
        )),
    );
    if let Some(coins) = &editor.currency {
        column = column.child(
            Section::new(host.id("section-currency"), "Currency", false)
                .child(step_grid(host, coins, writable, window, cx)),
        );
    }
    if editor.inventory_items > 0 {
        // The title holds the count, so the section keeps its own id as items come and go.
        column = column.child(
            Section::new(
                host.id("section-inventory"),
                format!("Inventory · {} items", editor.inventory_items),
                false,
            )
            .child(named_block(host, &editor.inventory, writable, window, cx))
            .child(kit::help(
                "Open Party inventory on the Party page for shared items. Manage coins in containers on D&D Beyond.",
            )),
        );
    }
    if !editor.companions.is_empty() {
        column = column.child(
            Section::new(
                host.id("section-companions"),
                "Companions and summons",
                false,
            )
            .child(named_block(host, &editor.companions, writable, window, cx)),
        );
    }
    column
}

/// A small label in the block's label column, then its stepper and note, on one line.
fn labelled(
    host: Host,
    step: &Step,
    label_width: Pixels,
    well: Pixels,
    writable: bool,
    cx: &mut Context<SplatRoot>,
) -> Div {
    grid_row(
        label_width,
        Some(kit::secondary_text(step.label.clone())),
        stepper_and_note(host, step, well, writable, cx),
    )
}

/// Items or companions: each one's name on its own line, and each value on a line under it,
/// with one label column and one well for the whole block, so every − and + share an x.
fn named_block(
    host: Host,
    named: &[Named],
    writable: bool,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let steps = named.iter().flat_map(|n| n.steps.iter());
    let well = well(window, steps.clone().map(|step| step.value));
    let labels = label_column(window, Type::Small, steps.map(|step| step.label.clone()));
    let mut block = kit::v_flex();
    for thing in named {
        let mut values = kit::v_flex().gap(XS).pl(L);
        for step in &thing.steps {
            values = values.child(labelled(host, step, labels, well, writable, cx));
        }
        block = block
            .child(kit::body_text(thing.name.clone()))
            .child(values)
            .child(kit::gap(XS));
    }
    block
}
