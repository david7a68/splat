//! The editor of one sheet's combat values, for the Party page's Sync tab and the run's
//! Correct tab.
use crate::gui::kit::{self, Button, Checkbox, Link, Stepper, stepper};
use crate::gui::theme::{Density, L, READER_MEASURE, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons};
use gpui::{
    AnyElement, Context, Div, ElementId, IntoElement, ParentElement, Pixels, Styled, Window, div,
    prelude::*, px,
};
use splat_party::combat_sync::editor::{Editor, Step};
use splat_party::combat_sync::{CombatSync, READ_ONLY, SheetAction, UNSENT_SHEET_CHANGES};

/// Whose sync the controls change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Host {
    Party(splat_party::party::SheetOwner),
    /// The participant at this row.
    Run(usize),
}

impl Host {
    fn with(self, root: &mut SplatRoot, act: impl FnOnce(&mut CombatSync)) {
        let sync = match self {
            Host::Party(owner) => root.app.party.editor_mut(owner),
            Host::Run(index) => (root.app.encounters.run_mut()).and_then(|r| r.sync_editor(index)),
        };
        if let Some(sync) = sync {
            act(sync);
        }
    }

    fn id(self, part: impl std::fmt::Display) -> ElementId {
        let host = match self {
            Host::Party(owner) => format!("party-sync-{}-{}", owner.campaign, owner.character),
            Host::Run(index) => format!("run-sync-{index}"),
        };
        ElementId::Name(format!("{host}-{part}").into())
    }

    fn press(
        self,
        cx: &Context<SplatRoot>,
        act: impl Fn(&mut CombatSync) + 'static,
    ) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
        kit::clicked(cx, move |root| self.with(root, &act))
    }

    fn check(self, part: impl std::fmt::Display, label: &'static str, on: bool) -> Checkbox {
        Checkbox::new(self.id(part), label, on)
    }
}

/// Both switches stop the whole group. A request already on its way does not read like an edit
/// that is still safe to cancel.
pub(crate) fn stop_dialog(
    pending: &splat_party::combat_sync::StopSync,
    title: &'static str,
    answer: impl Fn(&mut SplatRoot, bool) + Copy + 'static,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let lines = [
        (
            &pending.changes,
            "D&D Beyond has not confirmed changes for #. Splat keeps the edits here. When you start sync again, Splat reads each sheet and asks about differences.",
        ),
        (
            &pending.queued,
            "Splat will cancel these requests before sending them. #.",
        ),
        (
            &pending.sent,
            "These requests may still finish. #. Check the sheets before you try again.",
        ),
    ];
    let lines = lines.into_iter().filter(|(names, _)| !names.is_empty());
    lines
        .fold(
            kit::Dialog::new("stop-sync", title)
                .on_escape(kit::on_act(cx, move |root| answer(root, false))),
            |dialog, (names, words)| {
                dialog.child(kit::body_text(words.replace('#', &names.join(", "))))
            },
        )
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

/// How the last rest or revival ended, and a failed read beside it, for the pane's footer.
pub(crate) fn result(
    host: Host,
    sync: Option<&CombatSync>,
    _: &kit::UndoScope,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let Some(sync) = sync else {
        return Vec::new();
    };
    let ended = sync.notice.as_ref().map(|notice| {
        match notice {
            Ok(name) => kit::Message::new(
                kit::Tone::Success,
                format!("D&D Beyond took the {name}. The values are the sheet’s new values."),
            ),
            Err(words) => kit::Message::new(kit::Tone::Error, words.clone()),
        }
        .dismiss(
            kit::IconButton::new(
                host.id("dismiss-result"),
                icons::CLOSE,
                "Dismiss this message",
            )
            .on_click(host.press(cx, |sync| sync.notice = None)),
        )
    });
    let read = sync.separate_error();
    let read = read.map(|error| kit::Message::new(kit::Tone::Error, error.to_owned()));
    let lines = ended.into_iter().chain(read);
    lines.map(IntoElement::into_any_element).collect()
}

fn state(sync: &CombatSync) -> kit::Status {
    let c = colors();
    if let Some(progress) = sync.progress() {
        kit::Status::new(icons::BUSY, progress, c.connection.busy)
    } else if let Some(seconds) = sync.retry_in() {
        let words = if sync.failed_action() {
            format!("Next read in {seconds} s")
        } else {
            format!("Retry in {seconds} s")
        };
        kit::Status::new(icons::REFRESH, words, c.result.warning)
    } else if sync.dirty() {
        kit::Status::new(icons::DRAFT, UNSENT_SHEET_CHANGES, c.document.unsaved)
    } else if sync.error.is_some() {
        kit::Status::new(icons::REFRESH, "Read again", c.muted)
    } else {
        kit::Status::new(icons::REFRESH, "Reads every 15 seconds", c.muted)
    }
}

/// The whole panel. `party` is the Party page's state, for its requests and open sections.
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
    let other_form = party.and_then(|state| state.choose_dice).map(|(_, o)| o);
    let mut column = kit::v_flex().gap(XS).children(
        sync.action_blocker()
            .filter(|_| other_form == Some(false))
            .map(|reason| kit::help(format!("Cannot open the short rest. {reason}"))),
    );
    if !sync.enabled {
        return column.child(kit::help(match host {
            Host::Party(_) => "Turn on Combat sync for the party to edit linked sheets. Each fight has its own sync setting.",
            Host::Run(_) => "Choose Start combat sync to read and update all linked sheets in this fight.",
        })).into_any_element();
    }
    let in_party = matches!(host, Host::Party(_));
    if !in_party {
        column = column.child(kit::status(&kit::Status::of(
            &crate::encounter_run::view::sync_status(sync.state()),
        )));
    }
    column = column.child(
        kit::h_flex()
            .gap(S)
            .child(
                Button::secondary(host.id("check-now"), "Read now")
                    .density(Density::Read)
                    .blocked(sync.busy().then_some("Wait for the current request."))
                    .on_click(host.press(cx, CombatSync::check_now)),
            )
            .child(kit::status(&state(sync)).whitespace_nowrap()),
    );
    // In a fight the participant's panel shows the conflict at its top.
    if in_party {
        column = column.child(conflicts(host, sync, name, true, cx));
    }
    let Some(editor) = sync.editor() else {
        let settings = Link::new(host.id("settings"), "Settings").small();
        let settings = settings.on_click(cx.listener(|root, _, _, cx| {
            root.app.settings.focus_sign_in();
            root.app.settings_tab = crate::SettingsTab::Account;
            root.show_page(crate::Page::Settings, cx);
        }));
        return column
            .child(
                kit::wrapping_row()
                    .max_w(READER_MEASURE)
                    .child(kit::secondary_text(
                        "If the first sheet read does not come, check the connection in ",
                    ))
                    .child(settings)
                    .child(kit::secondary_text(".")),
            )
            .into_any_element();
    };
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
    let help = kit::flex_row()
        .items_start()
        .gap(XS)
        .child(kit::icon(icon, Type::Small, color))
        .child(div().flex_1().min_w_0().child(kit::help(words)));
    column = column.child(help);
    if in_party {
        column = column
            .child(block_label("Hit points"))
            .child(life(host, sync, &editor, None, window, cx));
    }
    let form = form(host, sync, name, other_form == Some(true), window, cx);
    column
        .child(block_label("Rests and recovery"))
        .child(recovery(host, sync, cx))
        .children(form)
        .child(sections(host, &editor, party, window, cx))
        .into_any_element()
}

/// Each conflict with both values, Use and Keep. The run puts `name` in the title.
pub(crate) fn conflicts(
    host: Host,
    sync: &CombatSync,
    name: &str,
    explanation: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let value = |label: &'static str, value: String| {
        let label = kit::secondary_text(label).w(px(80.)).flex_none();
        kit::flex_row()
            .items_baseline()
            .gap(L)
            .child(label)
            .child(kit::text(Type::Strong, c.text, value))
    };
    let mut block = kit::v_flex().gap(XS);
    for row in sync.conflict_rows() {
        let title = match host {
            Host::Run(_) => format!("{name} · {}", row.title),
            Host::Party(_) => row.title.clone(),
        };
        let button = |part: &str, label: &str| {
            Button::secondary(
                host.id(format!("conflict-{part}-{}", row.key)),
                label.to_owned(),
            )
            .name(format!("{name} · {} · {label}", row.title))
            .hint(label.to_owned())
            .fit()
            .density(Density::Read)
        };
        let (used, kept) = (row.key.clone(), row.key.clone());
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
            .child(value("Splat", row.splat.clone()))
            .child(value("D&D Beyond", row.beyond.clone()))
            .child(kit::button::line([
                button("use", &row.use_label)
                    .blocked(row.busy)
                    .on_click(host.press(cx, move |sync| sync.use_remote(&used))),
                button("keep", &row.keep_label)
                    .blocked(row.keep_blocked)
                    .on_click(host.press(cx, move |sync| sync.keep_local(&kept))),
            ]));
    }
    block.into_any_element()
}

fn block_label(words: &'static str) -> Div {
    let words = kit::text(Type::Label, colors().muted, words);
    div().pt(L).pb(XS).child(words)
}

/// The widths that a grid's labels and wells share, so every − and + have one x.
#[derive(Clone, Copy)]
struct Columns {
    label: Pixels,
    well: Pixels,
    small: bool,
}

impl Columns {
    fn of<'a>(window: &Window, small: bool, steps: impl Iterator<Item = &'a Step>) -> Self {
        let ty = if small { Type::Small } else { Type::Body };
        let (label, digits) = steps.fold((px(0.), 1), |(width, digits), step| {
            (
                width.max(kit::measure::width(window, ty, &step.label)),
                digits.max(stepper::digits(step.value)),
            )
        });
        Self {
            label: label + L,
            well: stepper::well_for(window, digits),
            small,
        }
    }

    fn row(self, label: &str, value: impl IntoElement) -> Div {
        let label = if self.small {
            kit::secondary_text(label.to_owned())
        } else {
            kit::body_text(label.to_owned())
        };
        kit::h_flex()
            .min_h(Density::Read.control())
            .child(
                kit::h_flex()
                    .h(Density::Read.control())
                    .w(self.label)
                    .flex_none()
                    .child(label),
            )
            .child(div().flex_1().min_w_0().child(value))
    }

    fn step(self, host: Host, step: &Step, writable: bool, cx: &mut Context<SplatRoot>) -> Div {
        // The element ids of the two numbers that the sheet stores in another form.
        let part = match step.field {
            "removedHitPoints" if step.key == "hp" => "current",
            "4" => "exhaustion",
            field => field,
        };
        let changed = step.clone();
        let stepper = Stepper::new(
            host.id(format!("{}-{part}", step.key)),
            step.name.clone(),
            step.value,
            step.range.clone(),
        )
        .well(self.well)
        .inline_note(step.note.clone())
        .blocked((!writable).then_some(READ_ONLY))
        .on_enter_or_leave(kit::on_edit(cx, move |root, value: &i64| {
            host.with(root, |sync| sync.step(&changed, *value));
        }));
        self.row(&step.label, kit::h_flex().child(stepper))
    }
}

/// The linked fields beside the participant's own HP, in the columns of the run's form.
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
        sync,
        &editor,
        Some(columns),
        window,
        cx,
    ))
}

fn life(
    host: Host,
    sync: &CombatSync,
    editor: &Editor,
    given: Option<(Pixels, Pixels)>,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    // The run edits current HP itself, with its own Undo.
    let steps = editor.life.iter().filter(|step| {
        given.is_none() || (step.key.as_str(), step.field) != ("hp", "removedHitPoints")
    });
    let mut columns = Columns::of(window, given.is_some(), steps.clone());
    let widest = stepper::digits(sync.max_hp().unwrap_or(0));
    columns.well = columns.well.max(stepper::well_for(window, widest));
    if let Some((label, well)) = given {
        columns.label = label;
        columns.well = columns.well.max(well);
    }
    let mut grid = kit::v_flex().gap(XS);
    for step in steps {
        grid = grid.child(columns.step(host, step, editor.writable, cx));
    }
    grid.children(editor.inspiration.map(|on| {
        kit::h_flex().child(
            host.check("inspiration", "Inspiration", on)
                .blocked((!editor.writable).then_some(READ_ONLY))
                .on_click(host.press(cx, move |sync| sync.set_inspiration(!on))),
        )
    }))
}

/// D&D Beyond applies each of these itself. Restore to life is for a character at 0 HP.
fn recovery(host: Host, sync: &CombatSync, cx: &mut Context<SplatRoot>) -> gpui::AnyElement {
    let button = |part: &str, label: &'static str| {
        Button::secondary(host.id(part), label)
            .density(Density::Read)
            .blocked(sync.action_blocker())
    };
    let rest = |part, label, icon, long| {
        button(part, label)
            .icon(icon)
            .on_click(host.press(cx, move |sync| {
                sync.open_rest(long);
            }))
    };
    let mut buttons = vec![
        rest("short-rest", "Short rest…", icons::SHORT_REST, false),
        rest("long-rest", "Long rest…", icons::LONG_REST, true),
    ];
    if sync.at_zero_hp() {
        buttons.push(
            button("open-restore", "Restore to life…")
                .on_click(host.press(cx, CombatSync::open_restore)),
        );
    }
    kit::button::line(buttons).into_any_element()
}

/// The dialog of the rest or revival being set up.
fn form(
    host: Host,
    sync: &CombatSync,
    name: &str,
    holds_rest: bool,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let form = sync.form.as_ref()?;
    let target = sync.record();
    let target = target.map_or(name, |sheet| &sheet.definition.splat_name);
    let blocker = sync.form_blocker();
    let held = "Finish or cancel this form before choosing Hit Dice for a short rest.";
    let mut fields = kit::v_flex()
        .gap(XS)
        .children(holds_rest.then(|| kit::help(held)));
    let mut question = format!("Send this rest for {target} to D&D Beyond? You cannot undo it.");
    let edit =
        |act: fn(&mut SheetAction)| host.press(cx, move |sync| sync.form.iter_mut().for_each(act));
    let (title, take, note) = match form {
        SheetAction::RestoreLife { full } => {
            question = format!("Restore {target} to life on D&D Beyond? You cannot undo it.");
            let amounts = kit::Segmented::new(
                host.id("restore-amount"),
                ["1 HP", "Full HP"],
                usize::from(*full),
            );
            fields = fields.child(amounts.on_select(kit::on_edit(
                cx,
                move |root, choice: &usize| {
                    host.with(root, |sync| {
                        if let Some(SheetAction::RestoreLife { full }) = &mut sync.form {
                            *full = *choice == 1;
                        }
                    });
                },
            )));
            let take = if *full {
                "Restore full HP"
            } else {
                "Restore 1 HP"
            };
            ("Restore to life?", take, "Choose how many HP to restore.")
        }
        SheetAction::ShortRest {
            hit_dice,
            rejected,
            reset_max_hp_bonus,
        } => {
            let label = |class: &str, die: i64| format!("{class} (d{die})");
            let dice = sync.hit_dice();
            let widths = dice
                .iter()
                .map(|hit| kit::measure::width(window, Type::Body, &label(&hit.name, hit.die)));
            let columns = Columns {
                label: widths.fold(px(0.), Pixels::max) + L,
                well: stepper::well_for(window, 2),
                small: false,
            };
            fields = fields.child(kit::secondary_text("Hit Dice to spend"));
            for hit in dice {
                let (class, left) = (hit.class, (hit.level - hit.used).max(0));
                let label = label(&hit.name, hit.die);
                let spend = hit_dice.get(&class).copied().unwrap_or(0);
                let stepper = Stepper::new(
                    host.id(format!("rest-dice-{class}")),
                    label.clone(),
                    spend,
                    0..=left,
                )
                .well(columns.well)
                .review(
                    rejected.get(&class).map(String::as_str),
                    kit::on_edit(cx, move |root, amount| {
                        host.with(root, |sync| sync.set_rest_dice(class, amount));
                    }),
                );
                let left = kit::help(format!("{left} of {} left", hit.level));
                let left = kit::h_flex().h(Density::Read.control()).child(left);
                let value = kit::h_flex().items_start().gap(S);
                fields = fields.child(
                    columns
                        .row(&label, value.child(stepper).child(left))
                        .items_start()
                        .min_h(Density::Read.control() + px(Type::Small.line())),
                );
            }
            fields = fields.child(reset(host, *reset_max_hp_bonus).on_click(edit(toggle_reset)));
            let note = if hit_dice.values().any(|spend| *spend > 0) {
                "This spends Hit Dice. Add the HP you gain in Current HP."
            } else {
                "This spends no Hit Dice."
            };
            ("Short rest", "Take short rest", note)
        }
        SheetAction::LongRest {
            reset_max_hp_bonus,
            reduce_exhaustion,
        } => {
            fields = fields
                .child(reset(host, *reset_max_hp_bonus).on_click(edit(toggle_reset)))
                .child(
                    host.check(
                        "rest-exhaustion",
                        "Reduce Exhaustion by one level",
                        *reduce_exhaustion,
                    )
                    .on_click(edit(|form| {
                        if let SheetAction::LongRest {
                            reduce_exhaustion, ..
                        } = form
                        {
                            *reduce_exhaustion ^= true;
                        }
                    })),
                );
            (
                "Long rest",
                "Take long rest",
                "D&D Beyond restores HP, hit dice, spell slots and resources by its own rules.",
            )
        }
    };
    let close = kit::on_act(cx, move |root| host.with(root, CombatSync::cancel_rest));
    // A refused amount says so beside its own well.
    let shown = blocker.filter(|_| {
        !matches!(form, SheetAction::ShortRest { rejected, .. } if !rejected.is_empty())
    });
    let dialog = kit::Dialog::new(host.id("recovery"), title)
        .on_escape(close)
        .child(fields)
        .child(kit::help(shown.unwrap_or(note)))
        .children(shown.is_none().then(|| kit::help(question)))
        .action(
            Button::secondary(host.id("cancel-rest"), "Cancel")
                .on_click(host.press(cx, CombatSync::cancel_rest)),
        )
        .action(
            Button::destructive(host.id("take-rest"), take)
                .blocked(blocker)
                .on_click(host.press(cx, |sync| {
                    let _ = sync.take_rest();
                })),
        );
    Some(dialog.present(window, cx))
}

fn reset(host: Host, on: bool) -> Checkbox {
    host.check("rest-reset", "Reset the maximum HP modifier to 0", on)
}

fn toggle_reset(form: &mut SheetAction) {
    if let SheetAction::ShortRest {
        reset_max_hp_bonus, ..
    }
    | SheetAction::LongRest {
        reset_max_hp_bonus, ..
    } = form
    {
        *reset_max_hp_bonus ^= true;
    }
}

const COINS: &str = "section-currency";
const INVENTORY: &str = "section-inventory";

/// The links from Equipment to this sheet's own coins and items.
pub(super) fn personal(root: &SplatRoot, cx: &Context<SplatRoot>) -> Div {
    let party = &root.app.party;
    let owner = party.selected_owner();
    let editor = (party.combat().filter(|sync| sync.ready())).and_then(CombatSync::editor);
    let jump = |part: Option<&'static str>, title: &'static str| {
        let link = Link::new(title, title).small();
        link.on_click(kit::clicked(cx, move |root| {
            if root.app.party.selected_owner() == owner {
                super::sheet::choose_page(root, super::sheet::SYNC_PAGE);
                root.pages.party.open.extend(part.map(str::to_owned));
                root.pages.party.reveal.set(part.map(str::to_owned));
            }
        }))
    };
    let row = kit::wrapping_row().gap_x(S);
    let Some(editor) = editor else {
        let help = "Check access to this character’s coins and items.";
        return row
            .child(jump(None, "Open Sync"))
            .child(kit::secondary_text(help));
    };
    let has = |id| editor.sections.iter().any(|section| section.id == id);
    let access = if editor.writable {
        "On D&D Beyond"
    } else {
        "Read only"
    };
    row.children((has(COINS) || has(INVENTORY)).then(|| kit::secondary_text(access)))
        .children(has(COINS).then(|| jump(Some(COINS), "Sheet coins")))
        .children(has(INVENTORY).then(|| jump(Some(INVENTORY), "Sheet items")))
}

/// On Party a section stays open across members. In the run it stays with its participant.
fn sections(
    host: Host,
    editor: &Editor,
    party: Option<&super::State>,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let section = |part: &'static str, title: &str, cx: &mut Context<SplatRoot>| {
        let open = party.is_some_and(|state| state.open.contains(part));
        let section = kit::Section::new(host.id(part), title.to_owned(), open);
        if party.is_none() {
            return section;
        }
        section
            .focus(party.is_some_and(|state| state.reveals(part)))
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
    if let Some(present) = &editor.conditions {
        let boxes = present.iter().map(|(id, name, on)| {
            let (id, on) = (*id, *on);
            host.check(format!("condition-{id}"), name, on)
                .blocked((!writable).then_some(READ_ONLY))
                .on_click(host.press(cx, move |sync| sync.set_condition(id, !on)))
        });
        let boxes = kit::flex_row()
            .flex_wrap()
            .gap_x(L)
            .gap_y(XS)
            .children(boxes);
        let exhaustion = editor.exhaustion.as_ref().map(|step| {
            Columns::of(window, true, std::iter::once(step)).step(host, step, writable, cx)
        });
        column = column.child(
            section("section-conditions", "Sheet conditions", cx)
                .child(boxes)
                .children(exhaustion),
        );
    }
    for part in &editor.sections {
        let named = part.things.iter().any(|(name, _)| !name.is_empty());
        let steps = part.things.iter().flat_map(|(_, steps)| steps);
        let columns = Columns::of(window, named, steps);
        let mut block = kit::v_flex().gap(XS);
        for (name, steps) in &part.things {
            let rows = steps
                .iter()
                .map(|step| columns.step(host, step, writable, cx));
            let rows = kit::v_flex()
                .gap(XS)
                .when(named, |rows| rows.pl(L))
                .children(rows);
            block = block
                .children(named.then(|| kit::body_text(name.clone())))
                .child(rows);
        }
        let help = "Open Party inventory on the Party page for shared items. Manage coins in containers on D&D Beyond.";
        let help = (part.id == INVENTORY).then(|| kit::help(help));
        column = column.child(
            section(part.id, &part.title, cx)
                .child(block)
                .children(help),
        );
    }
    column
}
