//! The combat sync sheet editor, drawn once for both places that show
//! it: the Party page's Sync tab and the run's Correct tab (`D&D Beyond combat
//! sync`). Its state words and Read now, each conflict with its two choices, then,
//! after a read, every value Splat can send with − and +: HP, temporary HP, the maximum HP
//! modifier, death saves and inspiration; rests and recovery; the sheet's conditions; spell
//! slots and limited uses spent; the purse; the inventory; companions and summons.
//!
//! The values and their acts are the sync's own (`combat_sync::view`): a change goes half a
//! second after the DM stops. In the run, the run's frame logic takes each change into the
//! participant with a named Undo step.
use crate::gui::kit::{self, Button, Checkbox, Link, Section, Stepper, stepper};
use crate::gui::theme::{Density, L, READER_MEASURE, S, Type, TypeFace, XS, colors};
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
                    && let Some(sync) = run.sync_editor(index)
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
    let cancel = kit::on_act(cx, move |root| answer(root, false));
    let mut dialog = kit::Dialog::new("stop-sync", title).on_escape(cancel);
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
    let mut lines = kit::messages::lines(
        host.id("result"),
        scope,
        messages.into_plain(),
        kit::messages::handler(cx, move |root, press, _, cx| {
            host.with(root, |sync| sync.footer_press(Some(press)));
            cx.notify();
        }),
    );
    if let Some(error) = sync.separate_error() {
        lines.push(kit::Message::new(kit::Tone::Error, error.to_owned()).into_any_element());
    }
    lines
}

/// The whole panel. `sync` is the host's sync, or `None` for a run row that has none yet.
pub(crate) fn panel(
    host: Host,
    sync: Option<&CombatSync>,
    name: &str,
    party: Option<&super::State>,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let unstarted = CombatSync::default();
    let sync = sync.unwrap_or(&unstarted);
    let mut column = kit::v_flex().gap(XS);
    let request = party
        .and_then(|state| state.choose_dice)
        .map(|(_, state)| state);
    if let Some(super::RestOpen::Blocked(reason)) = request {
        column = column.child(kit::help(format!("Cannot open the short rest. {reason}")));
    }
    if !sync.enabled {
        return column.child(kit::help(match host {
            Host::Party(_) => "Turn on Combat sync for the party to edit linked sheets. Each fight has its own sync setting.",
            Host::Run(_) => "Choose Start combat sync to read and update all linked sheets in this fight.",
        })).into_any_element();
    }
    if matches!(host, Host::Run(_)) {
        column = column.child(kit::status(&kit::Status::of(
            &crate::encounter_run::view::sync_status(sync.state()),
        )));
    }
    // A background read uses the existing line. Nothing above the steppers
    // can appear or disappear just because a request is in progress.
    let state = if let Some(progress) = sync.progress() {
        kit::Status::new(icons::BUSY, progress, c.connection.busy)
    } else if let Some(seconds) = sync.retry_in() {
        kit::Status::new(
            icons::REFRESH,
            if sync.failed_action() {
                format!("Next read in {seconds} s")
            } else {
                format!("Retry in {seconds} s")
            },
            c.result.warning,
        )
    } else if sync.dirty() {
        kit::Status::new(
            icons::DRAFT,
            splat_party::combat_sync::UNSENT_SHEET_CHANGES,
            c.document.unsaved,
        )
    } else if sync.error.is_some() {
        kit::Status::new(icons::REFRESH, "Read again", c.muted)
    } else {
        kit::Status::new(icons::REFRESH, "Reads every 15 seconds", c.muted)
    };
    column = column.child(
        kit::h_flex()
            .gap(S)
            .child(
                Button::secondary(host.id("check-now"), "Read now")
                    .density(Density::Read)
                    .blocked(sync.busy().then_some("Wait for the current request."))
                    .on_click(kit::clicked(cx, move |root| {
                        host.with(root, CombatSync::check_now);
                    })),
            )
            .child(kit::status(&state).whitespace_nowrap()),
    );
    // In a fight the participant panel keeps its conflict at the top of the scroll area.
    if matches!(host, Host::Party(_)) {
        column = column.child(conflicts(host, sync, name, true, cx));
    }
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
            "Press Enter or leave the field to send a valid number to D&D Beyond.",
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
    if matches!(host, Host::Party(_)) {
        column = column.child(kit::v_flex().child(block_label("Hit points")).child(life(
            host,
            &editor,
            sync.max_hp().unwrap_or(0),
            None,
            window,
            cx,
        )));
    }
    column
        .child(rests(
            host,
            sync,
            name,
            editor.writable,
            request == Some(super::RestOpen::OtherForm),
            window,
            cx,
        ))
        .child(sections(host, &editor, party, window, cx))
        .into_any_element()
}

/// Each conflict: its title as a warning status (after `name` in the run's form), the sheet's
/// words when `explanation`, both values, and Use and Keep (`CombatSync::conflicts`).
pub(crate) fn conflicts(
    host: Host,
    sync: &CombatSync,
    name: &str,
    explanation: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let mut block = kit::v_flex().gap(XS);
    for row in sync.conflict_rows() {
        let title = match host {
            Host::Run(_) => format!("{name} · {}", row.title),
            Host::Party(_) => row.title.clone(),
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
            .child(kit::button::line([
                Button::secondary(
                    host.id(format!("conflict-use-{}", row.key)),
                    row.use_label.clone(),
                )
                .name(format!("{name} · {} · {}", row.title, row.use_label))
                .hint(row.use_label.clone())
                .fit()
                .density(Density::Read)
                .blocked(row.busy)
                .on_click(kit::clicked(cx, move |root| {
                    host.with(root, |sync| sync.use_remote(&use_key));
                })),
                Button::secondary(
                    host.id(format!("conflict-keep-{}", row.key)),
                    row.keep_label.clone(),
                )
                .name(format!("{name} · {} · {}", row.title, row.keep_label))
                .hint(row.keep_label.clone())
                .fit()
                .density(Density::Read)
                .blocked(row.keep_blocked)
                .on_click(kit::clicked(cx, move |root| {
                    host.with(root, |sync| sync.keep_local(&keep_key));
                })),
            ]));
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
    kit::h_flex().gap(S).child(
        Stepper::new(
            host.id(format!("{}-{}", step.key, field_word(step.field))),
            step.name.clone(),
            step.value,
            step.range.clone(),
        )
        .well(well)
        .inline_note(step.note.clone())
        .blocked((!writable).then_some("This sign-in cannot change the sheet on D&D Beyond."))
        .on_enter_or_leave(crate::gui::kit::on_edit(cx, move |root, value: &i64| {
            host.with(root, |sync| sync.step(&changed, *value));
        })),
    )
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

/// Correct puts the linked fields with the participant's HP and maximum.
pub(crate) fn run_life(
    index: usize,
    sync: &CombatSync,
    columns: (Pixels, Pixels),
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<Div> {
    let editor = sync.editor()?;
    Some(life(
        Host::Run(index),
        &editor,
        sync.max_hp().unwrap_or(0),
        Some(columns),
        window,
        cx,
    ))
}

/// HP, temporary HP, the maximum HP modifier, death saves and inspiration.
fn life(
    host: Host,
    editor: &Editor,
    max_hp: i64,
    columns: Option<(Pixels, Pixels)>,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    // Correct already edits current HP through the run, including its Undo step.
    let rows = editor.life.iter().filter(|row| {
        !matches!((host, row), (Host::Run(_), Row::Step(step)) if matches!(step.field, Field::CurrentHp))
    });
    let steps = rows.clone().filter_map(|row| match row {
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
    let (labels, well) = match columns {
        Some((label_width, value_width)) => (label_width, well.max(value_width)),
        None => (
            label_column(window, Type::Body, steps.map(|step| step.label.clone())),
            well,
        ),
    };
    let writable = editor.writable;
    let mut grid = kit::v_flex().gap(XS);
    for row in rows {
        grid = grid.child(match row {
            Row::Step(step) => grid_row(
                labels,
                Some(if columns.is_some() {
                    kit::secondary_text(step.label.clone())
                } else {
                    kit::body_text(step.label.clone())
                }),
                stepper_and_note(host, step, well, writable, cx),
            ),
            Row::Inspiration(on) => {
                let on = *on;
                let mut check = Checkbox::new(host.id("inspiration"), "Inspiration", on);
                if writable {
                    check = check.on_click(kit::clicked(cx, move |root| {
                        host.with(root, |sync| sync.set_inspiration(!on));
                    }));
                } else {
                    check = check.blocked(Some(READ_ONLY));
                }
                kit::h_flex().child(check)
            }
        });
    }
    grid
}

/// Why a control of a read-only sheet does not change.
const READ_ONLY: &str = "This sign-in cannot edit this character on D&D Beyond.";

/// Short rest, long rest and restore to life. D&D Beyond applies each one itself.
fn rests(
    host: Host,
    sync: &CombatSync,
    name: &str,
    writable: bool,
    other_form: bool,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let block = kit::v_flex()
        .gap(XS)
        .child(block_label("Rests and recovery"));
    let target = sync
        .record()
        .map_or(name, |sheet| &sheet.definition.splat_name);
    let choices = |blocker: Option<&'static str>, restore: bool, cx: &mut Context<SplatRoot>| {
        let mut buttons = vec![
            Button::secondary(host.id("short-rest"), "Short rest…")
                .icon(icons::SHORT_REST)
                .density(Density::Read)
                .blocked(blocker)
                .on_click(kit::clicked(cx, move |root| {
                    host.with(root, |sync| {
                        sync.open_rest(false);
                    });
                })),
            Button::secondary(host.id("long-rest"), "Long rest…")
                .icon(icons::LONG_REST)
                .density(Density::Read)
                .blocked(blocker)
                .on_click(kit::clicked(cx, move |root| {
                    host.with(root, |sync| {
                        sync.open_rest(true);
                    });
                })),
        ];
        // Restore to life is for a character at 0 HP, as on the sheet.
        if restore {
            buttons.push(
                Button::secondary(host.id("open-restore"), "Restore to life…")
                    .density(Density::Read)
                    .blocked(blocker)
                    .on_click(kit::clicked(cx, move |root| {
                        host.with(root, CombatSync::open_restore)
                    })),
            );
        }
        kit::button::line(buttons)
    };
    let form = sync.rest();
    let question = if matches!(form, Rest::Restore { .. }) {
        format!("Restore {target} to life on D&D Beyond? You cannot undo it.")
    } else {
        format!("Send this rest for {target} to D&D Beyond? You cannot undo it.")
    };
    let choices = choices(sync.action_blocker(), sync.at_zero_hp(), cx);
    let mut invalid_dice = false;
    let mut fields = kit::v_flex().gap(XS);
    if other_form {
        fields = fields.child(kit::help(
            "Finish or cancel this form before choosing Hit Dice for a short rest.",
        ));
    }
    let (title, take_label, note, blocker, reset, long) = match form {
        Rest::Choose { .. } => return block.child(choices),
        Rest::Restore { full, blocker } => {
            fields = fields.child(
                kit::Segmented::new(
                    host.id("restore-amount"),
                    ["1 HP", "Full HP"],
                    usize::from(full),
                )
                .on_select(kit::on_edit(cx, move |root, choice: &usize| {
                    host.with(root, |sync| sync.set_restore_full(*choice == 1));
                })),
            );
            (
                "Restore to life?",
                if full {
                    "Restore full HP"
                } else {
                    "Restore 1 HP"
                },
                blocker.unwrap_or("Choose how many HP to restore."),
                blocker,
                None,
                None,
            )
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
            // Leave a line for the range
            // and keep the class and remaining dice level with the controls.
            let beside = |text: Div| kit::h_flex().min_h(Density::Read.control()).child(text);
            for (hit, step) in dice {
                let class = hit.class;
                invalid_dice |= sync.rejected_dice(class).is_some();
                grid = grid.child(
                    grid_row(
                        labels,
                        Some(beside(kit::body_text(step.label.clone()))),
                        kit::h_flex()
                            .items_start()
                            .min_h(Density::Read.control() + Type::Small.line_px())
                            .gap(S)
                            .child(
                                Stepper::new(
                                    host.id(format!("rest-dice-{class}")),
                                    step.name.clone(),
                                    step.value,
                                    step.range.clone(),
                                )
                                .well(well)
                                .blocked((!writable).then_some(
                                    "This sign-in cannot change the sheet on D&D Beyond.",
                                ))
                                .review(
                                    sync.rejected_dice(class),
                                    kit::on_edit(cx, move |root, amount| {
                                        host.with(root, |sync| {
                                            sync.review_rest_dice(class, amount)
                                        });
                                    }),
                                ),
                            )
                            .children(step.note.clone().map(kit::help).map(beside)),
                    )
                    .items_start(),
                );
            }

            fields = fields
                .child(kit::secondary_text("Hit Dice to spend"))
                .child(grid);
            (
                "Short rest",
                "Take short rest",
                if let Some(reason) = blocker {
                    reason
                } else if spends {
                    "This spends Hit Dice. Add the HP you gain in Current HP."
                } else {
                    "This spends no Hit Dice."
                },
                blocker,
                Some(reset_max_hp_bonus),
                None,
            )
        }
        Rest::Long {
            reset_max_hp_bonus,
            reduce_exhaustion,
            blocker,
        } => (
            "Long rest",
            "Take long rest",
            blocker.unwrap_or(
                "D&D Beyond restores HP, hit dice, spell slots and resources by its own rules.",
            ),
            blocker,
            Some(reset_max_hp_bonus),
            Some(reduce_exhaustion),
        ),
    };
    if let Some(reset) = reset {
        fields = fields.child(
            Checkbox::new(
                host.id("rest-reset"),
                "Reset the maximum HP modifier to 0",
                reset,
            )
            .on_click(kit::clicked(cx, move |root| {
                host.with(root, |sync| sync.set_rest_reset(!reset));
            })),
        );
    }
    if let Some(reduce) = long {
        fields = fields.child(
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
    let shown = sync.review_rest();
    let close = kit::on_act(cx, move |root| host.with(root, CombatSync::cancel_rest));
    let review = kit::Dialog::new(host.id("recovery"), title)
        .on_escape(close)
        .child(fields)
        .child(kit::help(if invalid_dice { " " } else { note }))
        .child(if blocker.is_none() {
            kit::help(question)
        } else {
            kit::help(question).invisible()
        })
        .action(
            Button::secondary(host.id("cancel-rest"), "Cancel")
                .on_click(kit::clicked(cx, move |root| {
                    host.with(root, CombatSync::cancel_rest)
                })),
        )
        .action(
            Button::destructive(host.id("take-rest"), take_label)
                .blocked(blocker)
                .on_click(kit::clicked(cx, move |root| {
                    if let Ok(shown) = &shown {
                        host.with(root, |sync| {
                            let _ = sync.confirm_rest(shown);
                        });
                    }
                })),
        );
    block.child(choices).child(review.present(window, cx))
}

const COINS: &str = "section-currency";
const INVENTORY: &str = "section-inventory";

/// Jump to this sheet without changing the party's write permissions.
pub(super) fn personal(root: &SplatRoot, cx: &Context<SplatRoot>) -> gpui::Div {
    let party = &root.app.party;
    let owner = party.selected_owner();
    let editor = party
        .combat()
        .filter(|sync| sync.ready())
        .and_then(CombatSync::editor);
    let jump = |part: Option<&'static str>, title: &'static str| {
        Link::new(title, title)
            .small()
            .on_click(kit::clicked(cx, move |root| {
                if root.app.party.selected_owner() == owner {
                    super::sheet::choose_page(root, super::sheet::SYNC_PAGE);
                    if let Some(part) = part {
                        root.pages.party.open.insert(part.to_owned());
                        root.pages.party.reveal_sync.set(Some(part));
                    }
                }
            }))
    };
    let row = kit::wrapping_row().gap_x(S);
    let Some(editor) = editor else {
        return row
            .child(jump(None, "Open Sync"))
            .child(kit::secondary_text(
                "Check access to this character’s coins and items.",
            ));
    };
    let coins = editor.currency.is_some();
    let items = editor.inventory_items > 0;
    row.when(coins || items, |row| {
        row.child(kit::secondary_text(if editor.writable {
            "On D&D Beyond"
        } else {
            "Read only"
        }))
    })
    .when(coins, |row| row.child(jump(Some(COINS), "Sheet coins")))
    .when(items, |row| row.child(jump(Some(INVENTORY), "Sheet items")))
}

/// On Party, a section stays open across members. Each control inside still belongs
/// to its own sheet. In Correct the sections stay with their participant.
fn sections(
    host: Host,
    editor: &Editor,
    party: Option<&super::State>,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let requested = party.and_then(|state| state.reveal_sync.take());
    let section = |part: &'static str, title: SharedString, cx: &mut Context<SplatRoot>| {
        let id = host.id(part);
        let Some(open) = party.map(|state| &state.open) else {
            return Section::new(id, title, false);
        };
        Section::new(id, title, open.contains(part))
            .focus(requested == Some(part))
            .on_toggle(kit::on_edit(cx, move |root, expanded: &bool| {
                let open = &mut root.pages.party.open;
                if *expanded {
                    open.insert(part.into());
                } else {
                    open.remove(part);
                }
            }))
    };
    let writable = editor.writable;
    let mut column = kit::v_flex().gap(XS).pt(S);
    // Sheet conditions: a box for each official condition, then the Exhaustion level on its own
    // line, so a stepper never runs off a narrow column.
    if let Some(present) = &editor.conditions
        && (!present.present.is_empty() || present.exhaustion.is_some())
    {
        let mut conditions = section("section-conditions", "Sheet conditions".into(), cx);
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
        column = column.child(conditions);
    }
    for (part, title, steps) in [
        (
            "section-slots",
            "Spell slots spent",
            editor.slots.as_slice(),
        ),
        (
            "section-limited",
            "Limited uses spent",
            editor.limited.as_slice(),
        ),
        (
            COINS,
            "Coins",
            editor.currency.as_deref().unwrap_or_default(),
        ),
    ] {
        if !steps.is_empty() {
            column = column.child(
                section(part, title.into(), cx).child(step_grid(host, steps, writable, window, cx)),
            );
        }
    }
    if editor.inventory_items > 0 {
        // The title holds the count, so the section keeps its own id as items come and go.
        column = column.child(
            section(
                INVENTORY,
                format!("Inventory · {} items", editor.inventory_items).into(),
                cx,
            )
            .child(named_block(host, &editor.inventory, writable, window, cx))
            .child(kit::help(
                "Open Party inventory on the Party page for shared items. Manage coins in containers on D&D Beyond.",
            )),
        );
    }
    if !editor.companions.is_empty() {
        column =
            column.child(
                section("section-companions", "Companions and summons".into(), cx)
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
